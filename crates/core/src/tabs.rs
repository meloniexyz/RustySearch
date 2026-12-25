use std::time::{Duration, Instant};

use crate::engine::TabId;
use crate::omnibox;
use crate::store::{SavedTab, Session};

pub struct Tab {
    pub id: TabId,
    /// Empty for a new tab that has not gone anywhere yet.
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub back: bool,
    pub forward: bool,
    pub audio: bool,
    /// Whether the engine holds a live page for this tab.
    pub awake: bool,
    pub crashed: bool,
    hidden_since: Instant,
}

impl Tab {
    pub fn label(&self) -> String {
        if !self.title.trim().is_empty() {
            self.title.clone()
        } else if self.url.is_empty() {
            "New tab".into()
        } else {
            omnibox::site(&self.url).unwrap_or_else(|| self.url.clone())
        }
    }

    pub fn is_blank(&self) -> bool {
        self.url.is_empty()
    }
}

/// The open tabs. There is always at least one.
pub struct Tabs {
    list: Vec<Tab>,
    active: usize,
    next_id: TabId,
    closed: Vec<SavedTab>,
}

const REMEMBERED_CLOSED_TABS: usize = 20;

impl Tabs {
    pub fn restore(session: Session) -> Self {
        let mut tabs = Self {
            list: Vec::new(),
            active: 0,
            next_id: 1,
            closed: Vec::new(),
        };
        for saved in session.tabs {
            let id = tabs.push(saved.url, false);
            tabs.get_mut(id).expect("just added").title = saved.title;
        }
        if tabs.list.is_empty() {
            tabs.push(String::new(), false);
        }
        tabs.active = session.active.min(tabs.list.len() - 1);
        tabs
    }

    pub fn session(&self) -> Session {
        // New tabs with nothing in them are not worth restoring.
        let kept = || self.list.iter().filter(|tab| !tab.is_blank());
        let active = self.active().id;
        Session {
            active: kept().position(|tab| tab.id == active).unwrap_or(0),
            tabs: kept()
                .map(|tab| SavedTab {
                    title: tab.title.clone(),
                    url: tab.url.clone(),
                })
                .collect(),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter()
    }

    pub fn active(&self) -> &Tab {
        &self.list[self.active]
    }

    pub fn active_mut(&mut self) -> &mut Tab {
        &mut self.list[self.active]
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|tab| tab.id == id)
    }

    /// Adds a tab at the end, and returns its id.
    pub fn open(&mut self, url: String, foreground: bool) -> TabId {
        self.push(url, foreground)
    }

    fn push(&mut self, url: String, foreground: bool) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        self.list.push(Tab {
            id,
            url,
            title: String::new(),
            loading: false,
            back: false,
            forward: false,
            audio: false,
            awake: false,
            crashed: false,
            hidden_since: Instant::now(),
        });
        if foreground {
            self.select(id);
        }
        id
    }

    pub fn select(&mut self, id: TabId) {
        if let Some(index) = self.list.iter().position(|tab| tab.id == id) {
            self.list[self.active].hidden_since = Instant::now();
            self.active = index;
        }
    }

    pub fn select_index(&mut self, index: usize) {
        let index = if index == usize::MAX {
            self.list.len() - 1
        } else {
            index
        };
        if let Some(tab) = self.list.get(index) {
            self.select(tab.id);
        }
    }

    pub fn step(&mut self, forward: bool) {
        let count = self.list.len();
        let offset = if forward { 1 } else { count - 1 };
        self.select_index((self.active + offset) % count);
    }

    /// Puts a tab at a new position. The active tab stays the same one.
    pub fn move_to(&mut self, id: TabId, index: usize) {
        let Some(from) = self.list.iter().position(|tab| tab.id == id) else {
            return;
        };
        let active = self.active().id;
        let tab = self.list.remove(from);
        self.list.insert(index.min(self.list.len()), tab);
        self.active = self
            .list
            .iter()
            .position(|tab| tab.id == active)
            .expect("moving keeps every tab");
    }

    /// Removes a tab. Closing the last one leaves an empty new tab.
    pub fn close(&mut self, id: TabId) {
        let Some(index) = self.list.iter().position(|tab| tab.id == id) else {
            return;
        };
        let tab = self.list.remove(index);
        if !tab.is_blank() {
            self.closed.push(SavedTab {
                title: tab.title,
                url: tab.url,
            });
            if self.closed.len() > REMEMBERED_CLOSED_TABS {
                self.closed.remove(0);
            }
        }
        if self.list.is_empty() {
            self.active = 0;
            self.push(String::new(), false);
        } else if index < self.active || self.active == self.list.len() {
            self.active -= 1;
        }
    }

    pub fn take_closed(&mut self) -> Option<SavedTab> {
        self.closed.pop()
    }

    /// Background tabs that have been idle for `after`. Tabs playing sound are left alone.
    pub fn sleepy(&self, now: Instant, after: Duration) -> Vec<TabId> {
        self.candidates()
            .filter(|tab| now.duration_since(tab.hidden_since) >= after)
            .map(|tab| tab.id)
            .collect()
    }

    /// When the next tab will be due for sleep.
    pub fn next_sleep(&self, after: Duration) -> Option<Instant> {
        self.candidates().map(|tab| tab.hidden_since + after).min()
    }

    fn candidates(&self) -> impl Iterator<Item = &Tab> {
        let active = self.active().id;
        self.list
            .iter()
            .filter(move |tab| tab.awake && !tab.audio && tab.id != active)
    }

    /// Restarts the idle clock, for a tab that has just gone quiet.
    pub fn touch(&mut self, id: TabId) {
        if let Some(tab) = self.get_mut(id) {
            tab.hidden_since = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Tabs {
        let tabs = ["a", "b", "c"].map(|url| SavedTab {
            title: String::new(),
            url: url.into(),
        });
        Tabs::restore(Session {
            tabs: tabs.into(),
            active: 1,
        })
    }

    fn urls(tabs: &Tabs) -> Vec<&str> {
        tabs.iter().map(|tab| tab.url.as_str()).collect()
    }

    #[test]
    fn restores_the_active_tab_asleep() {
        let tabs = three();
        assert_eq!(tabs.active().url, "b");
        assert!(tabs.iter().all(|tab| !tab.awake));
        assert_eq!(tabs.session().active, 1);
        assert_eq!(Tabs::restore(Session::default()).iter().count(), 1);
    }

    #[test]
    fn closing_keeps_a_sensible_active_tab() {
        let mut tabs = three();
        let first = tabs.iter().next().unwrap().id;
        tabs.close(first);
        assert_eq!(tabs.active().url, "b");
        tabs.close(tabs.active().id);
        assert_eq!(tabs.active().url, "c");
        tabs.close(tabs.active().id);
        assert_eq!(urls(&tabs), [""]);
        assert_eq!(tabs.take_closed().unwrap().url, "c");
    }

    #[test]
    fn closing_the_last_position_moves_left() {
        let mut tabs = three();
        tabs.select_index(usize::MAX);
        tabs.close(tabs.active().id);
        assert_eq!(tabs.active().url, "b");
    }

    #[test]
    fn moving_keeps_the_active_tab() {
        let mut tabs = three();
        let first = tabs.iter().next().unwrap().id;
        tabs.move_to(first, 2);
        assert_eq!(urls(&tabs), ["b", "c", "a"]);
        assert_eq!(tabs.active().url, "b");
        tabs.move_to(tabs.active().id, usize::MAX);
        assert_eq!(urls(&tabs), ["c", "a", "b"]);
        assert_eq!(tabs.active().url, "b");
        assert_eq!(tabs.session().active, 2);
    }

    #[test]
    fn stepping_wraps() {
        let mut tabs = three();
        tabs.step(true);
        tabs.step(true);
        assert_eq!(tabs.active().url, "a");
        tabs.step(false);
        assert_eq!(tabs.active().url, "c");
    }

    #[test]
    fn only_quiet_background_tabs_sleep() {
        let mut tabs = three();
        for tab in &mut tabs.list {
            tab.awake = true;
        }
        tabs.list[2].audio = true;
        let later = Instant::now() + Duration::from_secs(60);
        let sleepy = tabs.sleepy(later, Duration::from_secs(30));
        assert_eq!(sleepy, [tabs.list[0].id]);
        assert!(tabs.sleepy(later, Duration::from_secs(120)).is_empty());
    }

    #[test]
    fn blank_tabs_are_not_saved() {
        let mut tabs = three();
        tabs.open(String::new(), true);
        assert_eq!(tabs.session().tabs.len(), 3);
        assert_eq!(tabs.session().active, 0);
    }
}
