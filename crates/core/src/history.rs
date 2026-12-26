//! The pages that were visited, and what the address bar suggests while typing.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::engine::TabId;
use crate::store::Bookmark;
use crate::tabs::Tabs;

/// Keeps the file and the memory for it small. The pages visited longest ago go first.
const LIMIT: usize = 1000;
const SUGGESTIONS: usize = 6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub visits: u32,
    /// In seconds since 1970.
    #[serde(default)]
    pub last: u64,
}

/// Visited pages, with the latest at the end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History {
    pages: Vec<Page>,
}

impl History {
    pub fn iter(&self) -> impl Iterator<Item = &Page> {
        self.pages.iter()
    }

    pub fn visit(&mut self, url: &str) {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return;
        }
        let mut page = match self.pages.iter().position(|page| page.url == url) {
            Some(index) => self.pages.remove(index),
            None => Page {
                url: url.to_owned(),
                title: String::new(),
                visits: 0,
                last: 0,
            },
        };
        page.visits = page.visits.saturating_add(1);
        page.last = now();
        self.pages.push(page);
        if self.pages.len() > LIMIT {
            self.pages.remove(0);
        }
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(page) = self.pages.iter_mut().rfind(|page| page.url == url) {
            title.clone_into(&mut page.title);
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub title: String,
    pub url: String,
    /// The tab that already shows this page.
    pub tab: Option<TabId>,
    pub saved: bool,
}

/// A site that starts with what was typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// What was typed, with the rest of the site's name.
    pub text: String,
    pub url: String,
}

/// Open tabs, bookmarks and visited pages that contain every typed word, best first.
pub fn suggest(
    typed: &str,
    tabs: &Tabs,
    bookmarks: &[Bookmark],
    history: &History,
) -> Vec<Suggestion> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }

    #[derive(Default)]
    struct Found<'a> {
        title: &'a str,
        tab: Option<TabId>,
        saved: bool,
        visits: u32,
        last: u64,
    }
    let mut found: HashMap<&str, Found> = HashMap::new();
    for page in history.iter() {
        let entry = found.entry(&page.url).or_default();
        entry.title = &page.title;
        entry.visits = page.visits;
        entry.last = page.last;
    }
    for bookmark in bookmarks {
        let entry = found.entry(&bookmark.url).or_default();
        entry.title = &bookmark.title;
        entry.saved = true;
    }
    let active = tabs.active();
    for tab in tabs.iter() {
        if tab.id != active.id && !tab.is_blank() {
            let entry = found.entry(&tab.url).or_default();
            if entry.title.is_empty() {
                entry.title = &tab.title;
            }
            entry.tab = Some(tab.id);
        }
    }
    // The page on screen is no use as a suggestion.
    found.remove(active.url.as_str());

    let mut ranked: Vec<_> = found
        .into_iter()
        .filter_map(|(url, page)| {
            let title = page.title.to_lowercase();
            let address = short(url).to_lowercase();
            if !words
                .iter()
                .all(|word| title.contains(word) || address.contains(word))
            {
                return None;
            }
            let mut score = page.visits.min(50) * 4;
            if address.starts_with(words[0]) {
                score += 200;
            }
            if title.split_whitespace().any(|w| w.starts_with(words[0])) {
                score += 100;
            }
            score += 60 * u32::from(page.saved) + 80 * u32::from(page.tab.is_some());
            Some((score, page.last, url, page))
        })
        .collect();
    ranked.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then(a.2.cmp(b.2)));
    ranked
        .into_iter()
        .take(SUGGESTIONS)
        .map(|(_, _, url, page)| Suggestion {
            title: page.title.to_owned(),
            url: url.to_owned(),
            tab: page.tab,
            saved: page.saved,
        })
        .collect()
}

/// Finishes the name of the most visited site that starts with `typed`.
pub fn complete(typed: &str, bookmarks: &[Bookmark], history: &History) -> Option<Completion> {
    let start = typed.to_ascii_lowercase();
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
    if start.is_empty() || !start.chars().all(is_name) {
        return None;
    }
    let mut sites: HashMap<String, u32> = HashMap::new();
    let visited = history.iter().map(|page| (&page.url, page.visits));
    let saved = bookmarks.iter().map(|bookmark| (&bookmark.url, 3));
    for (url, weight) in visited.chain(saved) {
        // Reading an address takes longer than finding out that it cannot match.
        let near = url.strip_prefix("https://").is_some_and(|rest| {
            rest.starts_with(&start)
                || rest
                    .strip_prefix("www.")
                    .is_some_and(|rest| rest.starts_with(&start))
        });
        if near
            && let Ok(url) = Url::parse(url)
            && url.port().is_none()
            && let Some(host) = url.host_str()
        {
            let total = sites.entry(host.to_owned()).or_default();
            *total = total.saturating_add(weight);
        }
    }
    let (host, _) = sites
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
    let name = if host.starts_with(&start) {
        host.as_str()
    } else {
        host.strip_prefix("www.")?
    };
    Some(Completion {
        text: format!("{typed}{}", name.get(typed.len()..)?),
        url: format!("https://{host}/"),
    })
}

/// An address without the parts that every address has.
pub fn short(url: &str) -> &str {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    rest.strip_prefix("www.")
        .unwrap_or(rest)
        .trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{SavedTab, Session};

    fn history(pages: &[(&str, &str, u32)]) -> History {
        let mut history = History::default();
        for (url, title, visits) in pages {
            for _ in 0..*visits {
                history.visit(url);
            }
            history.set_title(url, title);
        }
        history
    }

    fn urls(typed: &str, tabs: &Tabs, history: &History) -> Vec<String> {
        let found = suggest(typed, tabs, &[], history);
        found.into_iter().map(|found| found.url).collect()
    }

    #[test]
    fn keeps_the_latest_pages() {
        let mut history = History::default();
        for number in 0..LIMIT + 5 {
            history.visit(&format!("https://example.com/{number}"));
        }
        history.visit("https://example.com/7");
        history.visit("about:blank");
        assert_eq!(history.pages.len(), LIMIT);
        let last = history.pages.last().unwrap();
        assert_eq!(
            (last.url.as_str(), last.visits),
            ("https://example.com/7", 2)
        );
    }

    #[test]
    fn every_word_has_to_match() {
        let tabs = Tabs::restore(Session::default());
        let history = history(&[
            ("https://www.rust-lang.org/learn", "Learn Rust", 1),
            ("https://example.com/rust", "Metal care", 9),
            ("https://news.example/", "News", 9),
        ]);
        assert_eq!(
            urls("rust", &tabs, &history),
            [
                "https://www.rust-lang.org/learn",
                "https://example.com/rust"
            ]
        );
        assert_eq!(
            urls("METAL rust", &tabs, &history),
            ["https://example.com/rust"]
        );
        assert!(urls("https", &tabs, &history).is_empty());
        assert!(urls("  ", &tabs, &history).is_empty());
    }

    #[test]
    fn finds_open_tabs_but_not_the_active_one() {
        let tab = |url: &str| SavedTab {
            title: "Mail".into(),
            url: url.into(),
            pinned: false,
        };
        let tabs = Tabs::restore(Session {
            tabs: vec![tab("https://a.example/"), tab("https://b.example/")],
            active: 0,
        });
        let found = suggest(
            "mail",
            &tabs,
            &[],
            &history(&[("https://b.example/", "", 1)]),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Mail");
        assert_eq!(found[0].tab, tabs.iter().nth(1).map(|tab| tab.id));
    }

    #[test]
    fn completes_the_most_visited_site() {
        let history = history(&[
            ("https://www.youtube.com/watch?v=1", "", 3),
            ("https://you.example/", "", 1),
            ("http://yonder.example/", "", 9),
        ]);
        let completion = complete("You", &[], &history).unwrap();
        assert_eq!(completion.text, "Youtube.com");
        assert_eq!(completion.url, "https://www.youtube.com/");
        assert_eq!(
            complete("www.y", &[], &history).unwrap().text,
            "www.youtube.com"
        );
        assert_eq!(complete("yon", &[], &history), None);
        assert_eq!(complete("you tube", &[], &history), None);
        assert_eq!(complete("", &[], &history), None);
    }
}
