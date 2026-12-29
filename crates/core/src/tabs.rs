use std::sync::atomic::{AtomicU64, Ordering};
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
    /// Whether the page has played sound at all. It may only be between two songs.
    pub sounded: bool,
    pub muted: bool,
    /// Whether only the article of the page is shown.
    pub reading: bool,
    /// Pinned tabs come first, show only their icon, and always come back.
    pub pinned: bool,
    /// Whether the engine holds a live page for this tab.
    pub awake: bool,
    /// Whether that page stands still until the tab is looked at again.
    pub paused: bool,
    /// Closing the page would end its downloads.
    pub downloading: bool,
    pub crashed: bool,
    /// The tab whose page opened this one.
    opener: Option<TabId>,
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

/// Tabs move between windows, so no two of them share an id.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The open tabs of a window. There is always at least one.
pub struct Tabs {
    list: Vec<Tab>,
    active: usize,
    closed: Vec<SavedTab>,
    /// Whether the window is minimised, so that nobody sees the active tab either.
    minimized: bool,
}

/// How long a tab stays in the background before its page stands still.
const PAUSE: Duration = Duration::from_secs(15);
/// The same for a page that still loads, for one that played sound, which can have silent parts, and for
/// the one that opened the tab in front: a sign-in window answers to that.
const PATIENT_PAUSE: Duration = Duration::from_secs(60);
/// The same for the active tab of a minimised window, which may be busy with something for its user.
const MINIMIZED_PAUSE: Duration = Duration::from_secs(5 * 60);

const REMEMBERED_CLOSED_TABS: usize = 20;

impl Tabs {
    pub fn restore(session: Session) -> Self {
        let mut tabs = Self {
            list: Vec::new(),
            active: 0,
            closed: Vec::new(),
            minimized: false,
        };
        for saved in session.tabs {
            let id = tabs.insert(usize::MAX, saved.url, None);
            let tab = tabs.get_mut(id).expect("just added");
            tab.title = saved.title;
            tab.pinned = saved.pinned;
        }
        if tabs.list.is_empty() {
            tabs.insert(usize::MAX, String::new(), None);
        }
        tabs.active = session.active.min(tabs.list.len() - 1);
        tabs
    }

    /// The tabs of a new window that starts with this one.
    pub fn of(tab: Tab) -> Self {
        Self {
            list: vec![tab],
            active: 0,
            closed: Vec::new(),
            minimized: false,
        }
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
                    pinned: tab.pinned,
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
        let id = self.insert(usize::MAX, url, None);
        if foreground {
            self.select(id);
        }
        id
    }

    /// Adds a tab that came from `opener`, next to it and to the others it opened.
    pub fn open_from(&mut self, opener: TabId, url: String, foreground: bool) -> TabId {
        let index = match self.list.iter().position(|tab| tab.id == opener) {
            Some(index) => {
                let next = (index + 1).max(self.pinned());
                let others = self.list[next..].iter();
                next + others.take_while(|tab| tab.opener == Some(opener)).count()
            }
            None => usize::MAX,
        };
        let id = self.insert(index, url, Some(opener));
        if foreground {
            self.select(id);
        }
        id
    }

    fn insert(&mut self, index: usize, url: String, opener: Option<TabId>) -> TabId {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let index = index.min(self.list.len());
        if index <= self.active && !self.list.is_empty() {
            self.active += 1;
        }
        self.list.insert(
            index,
            Tab {
                id,
                url,
                title: String::new(),
                loading: false,
                back: false,
                forward: false,
                audio: false,
                sounded: false,
                muted: false,
                reading: false,
                pinned: false,
                opener,
                awake: false,
                paused: false,
                downloading: false,
                crashed: false,
                hidden_since: Instant::now(),
            },
        );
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

    /// How many tabs are pinned.
    pub fn pinned(&self) -> usize {
        self.list.iter().take_while(|tab| tab.pinned).count()
    }

    /// Puts a tab at a new position, among the tabs that are pinned if it is, and else after them.
    /// The active tab stays the same one.
    pub fn move_to(&mut self, id: TabId, index: usize) {
        let Some(from) = self.list.iter().position(|tab| tab.id == id) else {
            return;
        };
        let active = self.active().id;
        let tab = self.list.remove(from);
        let pinned = self.pinned();
        let index = if tab.pinned {
            index.min(pinned)
        } else {
            index.clamp(pinned, self.list.len())
        };
        self.list.insert(index, tab);
        self.active = self
            .list
            .iter()
            .position(|tab| tab.id == active)
            .expect("moving keeps every tab");
    }

    /// Pins a tab, which puts it after the others that are, or lets it go again.
    pub fn set_pinned(&mut self, id: TabId, pinned: bool) {
        if let Some(tab) = self.get_mut(id) {
            tab.pinned = pinned;
            let end = if pinned { usize::MAX } else { 0 };
            self.move_to(id, end);
        }
    }

    /// Closes a tab, which can be reopened. Closing the last one leaves an empty new tab.
    pub fn close(&mut self, id: TabId) {
        if let Some(tab) = self.take(id) {
            self.remember(tab);
        }
    }

    fn remember(&mut self, tab: Tab) {
        if tab.is_blank() {
            return;
        }
        self.closed.push(SavedTab {
            title: tab.title,
            url: tab.url,
            pinned: tab.pinned,
        });
        if self.closed.len() > REMEMBERED_CLOSED_TABS {
            self.closed.remove(0);
        }
    }

    /// Puts a tab of another window at a position, and in front.
    pub fn adopt(&mut self, mut tab: Tab, index: usize) {
        let id = tab.id;
        tab.opener = None;
        self.list.push(tab);
        self.move_to(id, index);
        self.select(id);
    }

    /// Takes over what is left of a window that closes. Its tabs can be reopened here, and the pinned
    /// ones stay open.
    pub fn inherit(&mut self, other: Self) {
        self.closed.extend(other.closed);
        for tab in other.list {
            if tab.pinned {
                let id = tab.id;
                self.list.push(tab);
                self.move_to(id, usize::MAX);
            } else {
                self.remember(tab);
            }
        }
        let extra = self.closed.len().saturating_sub(REMEMBERED_CLOSED_TABS);
        self.closed.drain(..extra);
    }

    /// Takes a tab out. Taking the last one leaves an empty new tab.
    pub fn take(&mut self, id: TabId) -> Option<Tab> {
        let index = self.list.iter().position(|tab| tab.id == id)?;
        let tab = self.list.remove(index);
        let opener = tab.opener;
        if self.list.is_empty() {
            self.active = 0;
            self.insert(usize::MAX, String::new(), None);
        } else if index == self.active
            && opener.is_some()
            && self
                .list
                .get(index)
                .is_none_or(|next| next.opener != opener)
            && let Some(back) = self.list.iter().position(|tab| Some(tab.id) == opener)
        {
            // The last of the tabs that a page opened goes back to that page.
            self.active = back;
        } else if index < self.active || self.active == self.list.len() {
            self.active -= 1;
        }
        Some(tab)
    }

    pub fn has_closed(&self) -> bool {
        !self.closed.is_empty()
    }

    pub fn take_closed(&mut self) -> Option<SavedTab> {
        self.closed.pop()
    }

    /// Background tabs that have been idle for `after`. Tabs that play sound or download something are
    /// left alone.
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

    /// The background tab that has been idle the longest, and since when.
    pub fn quietest(&self) -> Option<(Instant, TabId)> {
        self.candidates()
            .map(|tab| (tab.hidden_since, tab.id))
            .min()
    }

    /// Tells whether the window is minimised, which hides the active tab too.
    pub fn set_minimized(&mut self, minimized: bool) {
        self.minimized = minimized;
        self.active_mut().hidden_since = Instant::now();
    }

    /// Pages that nobody has seen for long enough to make them stand still.
    pub fn restless(&self, now: Instant) -> Vec<TabId> {
        self.pauses()
            .filter(|(at, _)| *at <= now)
            .map(|(_, id)| id)
            .collect()
    }

    /// When the next page will be due to stand still.
    pub fn next_pause(&self) -> Option<Instant> {
        self.pauses().map(|(at, _)| at).min()
    }

    /// When each page that still runs is due to stand still.
    fn pauses(&self) -> impl Iterator<Item = (Instant, TabId)> {
        let active = self.active();
        self.quiet()
            .filter(|tab| !tab.paused && (self.minimized || tab.id != active.id))
            .map(|tab| {
                let after = if tab.id == active.id {
                    MINIMIZED_PAUSE
                } else if tab.loading || tab.sounded || active.opener == Some(tab.id) {
                    PATIENT_PAUSE
                } else {
                    PAUSE
                };
                (tab.hidden_since + after, tab.id)
            })
    }

    fn candidates(&self) -> impl Iterator<Item = &Tab> {
        let active = self.active().id;
        self.quiet().filter(move |tab| tab.id != active)
    }

    fn quiet(&self) -> impl Iterator<Item = &Tab> {
        self.list
            .iter()
            .filter(|tab| tab.awake && !tab.audio && !tab.downloading)
    }

    /// Restarts the idle clock, for a tab that has just gone quiet or finished a download.
    pub fn touch(&mut self, id: TabId) {
        if let Some(tab) = self.get_mut(id) {
            tab.hidden_since = Instant::now();
            tab.paused = false;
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
            pinned: false,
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
    fn opened_tabs_stay_next_to_their_page() {
        let mut tabs = three();
        let b = tabs.active().id;
        tabs.open_from(b, "b1".into(), false);
        tabs.open_from(b, "b2".into(), false);
        assert_eq!(urls(&tabs), ["a", "b", "b1", "b2", "c"]);
        assert_eq!(tabs.active().url, "b");

        // Closing them goes through all of them, and then back to where they came from.
        tabs.select_index(2);
        tabs.close(tabs.active().id);
        assert_eq!(tabs.active().url, "b2");
        tabs.close(tabs.active().id);
        assert_eq!(tabs.active().url, "b");

        let first = tabs.iter().next().unwrap().id;
        tabs.open_from(first, "a1".into(), false);
        assert_eq!(
            tabs.active().url,
            "b",
            "a tab before the active one keeps it"
        );
    }

    #[test]
    fn pinned_tabs_stay_in_front() {
        let mut tabs = three();
        let ids: Vec<_> = tabs.iter().map(|tab| tab.id).collect();
        tabs.set_pinned(ids[2], true);
        tabs.set_pinned(ids[1], true);
        assert_eq!(urls(&tabs), ["c", "b", "a"]);
        assert_eq!(tabs.active().url, "b");

        tabs.move_to(ids[0], 0);
        assert_eq!(urls(&tabs), ["c", "b", "a"]);
        tabs.move_to(ids[2], usize::MAX);
        assert_eq!(urls(&tabs), ["b", "c", "a"]);
        tabs.open_from(ids[1], "b1".into(), false);
        tabs.open_from(ids[1], "b2".into(), false);
        assert_eq!(urls(&tabs), ["b", "c", "b1", "b2", "a"]);

        let tabs = Tabs::restore(tabs.session());
        assert_eq!(tabs.pinned(), 2);
        assert_eq!(tabs.active().url, "b");
    }

    #[test]
    fn letting_go_of_a_pinned_tab_puts_it_after_the_others() {
        let mut tabs = three();
        let ids: Vec<_> = tabs.iter().map(|tab| tab.id).collect();
        tabs.set_pinned(ids[0], true);
        tabs.set_pinned(ids[1], true);
        tabs.set_pinned(ids[0], false);
        assert_eq!(urls(&tabs), ["b", "a", "c"]);
        tabs.close(ids[1]);
        assert!(tabs.take_closed().unwrap().pinned);
    }

    #[test]
    fn tabs_move_between_windows() {
        let mut first = three();
        let b = first.active().id;
        let mut second = Tabs::of(first.take(b).unwrap());
        assert_eq!(urls(&first), ["a", "c"]);
        assert_eq!(first.active().url, "c");
        assert!(!first.has_closed(), "moving a tab does not close it");
        assert_eq!(second.active().id, b);

        first.adopt(second.take(b).unwrap(), 0);
        assert_eq!(urls(&first), ["b", "a", "c"]);
        assert_eq!(first.active().url, "b");
        assert_eq!(urls(&second), [""]);

        // A tab from elsewhere still cannot come before the pinned ones.
        let pinned = first.iter().next().unwrap().id;
        first.set_pinned(pinned, true);
        let tab = three().take(second.active().id);
        assert!(tab.is_none());
        let mut other = three();
        let c = other.iter().last().unwrap().id;
        first.adopt(other.take(c).unwrap(), 0);
        assert_eq!(urls(&first), ["b", "c", "a", "c"]);
        assert_eq!(first.active().id, c);
    }

    #[test]
    fn a_closed_window_leaves_its_tabs_to_another() {
        let mut first = three();
        let mut second = three();
        let ids: Vec<_> = second.iter().map(|tab| tab.id).collect();
        second.set_pinned(ids[0], true);
        first.inherit(second);
        assert_eq!(urls(&first), ["a", "a", "b", "c"]);
        assert_eq!(first.pinned(), 1);
        assert_eq!(first.active().url, "b");
        assert_eq!(first.take_closed().unwrap().url, "c");
        assert_eq!(first.take_closed().unwrap().url, "b");
        assert!(!first.has_closed());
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
        tabs.list[0].downloading = true;
        assert!(tabs.sleepy(later, Duration::from_secs(30)).is_empty());
    }

    #[test]
    fn the_tab_left_first_is_the_quietest() {
        let mut tabs = three();
        assert_eq!(tabs.quietest(), None, "no tab has a page");
        let start = Instant::now();
        for (tab, seconds) in tabs.list.iter_mut().zip([20, 0, 10]) {
            tab.awake = true;
            tab.hidden_since = start + Duration::from_secs(seconds);
        }
        // The second tab is the active one.
        tabs.active = 1;
        assert_eq!(tabs.quietest().map(|(_, id)| id), Some(tabs.list[2].id));
        tabs.list[2].audio = true;
        assert_eq!(tabs.quietest().map(|(_, id)| id), Some(tabs.list[0].id));
    }

    #[test]
    fn a_page_is_paused_once() {
        let mut tabs = three();
        let first = tabs.list[0].id;
        tabs.list[0].awake = true;
        let later = Instant::now() + PAUSE;
        assert_eq!(tabs.restless(later), [first]);
        tabs.list[0].paused = true;
        assert!(tabs.restless(later).is_empty());
        assert_eq!(tabs.next_pause(), None);
        assert_eq!(tabs.sleepy(later, PAUSE), [first], "it still goes to sleep");
        tabs.touch(first);
        assert_eq!(tabs.restless(later + PAUSE), [first]);
    }

    #[test]
    fn a_page_that_is_needed_is_paused_later() {
        let mut tabs = three();
        let first = tabs.list[0].id;
        tabs.list[0].awake = true;
        tabs.list[0].loading = true;
        let start = Instant::now();
        assert!(tabs.restless(start + PAUSE).is_empty(), "it loads");
        assert_eq!(tabs.restless(start + PATIENT_PAUSE), [first]);
        tabs.list[0].loading = false;
        tabs.list[0].sounded = true;
        assert!(tabs.restless(start + PAUSE).is_empty(), "it played sound");
        tabs.list[0].sounded = false;
        tabs.open_from(first, "sign-in".into(), true);
        let start = Instant::now();
        assert!(tabs.restless(start + PAUSE).is_empty(), "it waits for one");
        assert_eq!(tabs.restless(start + PATIENT_PAUSE), [first]);
    }

    #[test]
    fn the_active_page_is_paused_in_a_minimised_window() {
        let mut tabs = three();
        let active = tabs.active().id;
        tabs.active_mut().awake = true;
        let later = Instant::now() + 2 * MINIMIZED_PAUSE;
        assert_eq!(tabs.next_pause(), None);
        tabs.set_minimized(true);
        assert!(tabs.restless(Instant::now() + PATIENT_PAUSE).is_empty());
        assert_eq!(tabs.restless(later), [active]);
        assert!(tabs.sleepy(later, PAUSE).is_empty(), "it keeps its page");
        tabs.set_minimized(false);
        assert_eq!(tabs.next_pause(), None);
    }

    #[test]
    fn blank_tabs_are_not_saved() {
        let mut tabs = three();
        tabs.open(String::new(), true);
        assert_eq!(tabs.session().tabs.len(), 3);
        assert_eq!(tabs.session().active, 0);
    }
}
