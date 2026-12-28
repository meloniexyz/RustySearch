//! Settings, bookmarks and the tab list, kept as small JSON files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::app_icon::AppIcon;
use crate::engine::EngineKind;
use crate::history::History;
use crate::zoom::Zoom;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

/// The colour of highlights and buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
}

impl Accent {
    pub const ALL: [Self; 5] = [
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Green,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Orange => "Orange",
            Self::Green => "Green",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchEngine {
    #[default]
    Google,
    DuckDuckGo,
    Bing,
    Brave,
}

impl SearchEngine {
    pub const ALL: [Self; 4] = [Self::Google, Self::DuckDuckGo, Self::Bing, Self::Brave];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Brave => "Brave",
        }
    }

    pub fn query_url(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search",
            Self::DuckDuckGo => "https://duckduckgo.com/",
            Self::Bing => "https://www.bing.com/search",
            Self::Brave => "https://search.brave.com/search",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub default_engine: EngineKind,
    pub theme: Theme,
    pub accent: Accent,
    /// Lists the tabs at the side instead of across the top.
    pub vertical_tabs: bool,
    pub app_icon: AppIcon,
    pub search: SearchEngine,
    pub block_ads: bool,
    /// Minutes before a background tab is put to sleep. Zero means never.
    pub sleep_after: u32,
    /// Megabytes that RustySearch may take before the oldest background tabs sleep early. Zero means no
    /// limit.
    pub memory_limit: u32,
    /// Trades comfort for less work, for weaker PCs.
    pub low_end: bool,
    pub restore_tabs: bool,
    pub bookmarks_sidebar: bool,
    pub auto_update: bool,
    /// Whether to keep the visited pages, for suggestions in the address bar.
    pub history: bool,
    /// Whether to warn when another browser is the default. Dismissing the warning turns it off, until
    /// RustySearch has been the default for once.
    pub default_warning: bool,
    /// Whether the setup has been finished or skipped.
    pub welcomed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_engine: EngineKind::default(),
            theme: Theme::default(),
            accent: Accent::default(),
            vertical_tabs: false,
            app_icon: AppIcon::default(),
            search: SearchEngine::default(),
            block_ads: true,
            sleep_after: 15,
            memory_limit: 2000,
            low_end: false,
            restore_tabs: true,
            bookmarks_sidebar: false,
            auto_update: true,
            history: true,
            default_warning: true,
            welcomed: false,
        }
    }
}

/// The longest time before a background tab sleeps in low-end mode, in minutes.
pub const LOW_END_SLEEP: u32 = 2;

impl Settings {
    /// How long a tab stays in the background before its page is closed. `None` means forever.
    pub fn sleep_delay(&self) -> Option<Duration> {
        let minutes = match (self.low_end, self.sleep_after) {
            (false, 0) => return None,
            (true, 0) => LOW_END_SLEEP,
            (true, minutes) => minutes.min(LOW_END_SLEEP),
            (false, minutes) => minutes,
        };
        Some(Duration::from_secs(u64::from(minutes) * 60))
    }

    /// How many bytes RustySearch may take before background tabs sleep early. `None` means any number,
    /// which people who want their tabs to go on get too.
    pub fn memory_limit(&self) -> Option<u64> {
        self.sleep_delay()?;
        (self.memory_limit > 0).then(|| u64::from(self.memory_limit) * 1024 * 1024)
    }

    /// How long a tab stays in the background before its page stands still. `None` means forever, for
    /// people who want their tabs to go on.
    pub fn pause_delay(&self) -> Option<Duration> {
        let seconds = if self.low_end { 15 } else { 60 };
        self.sleep_delay().map(|_| Duration::from_secs(seconds))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    /// Empty for a bookmark that is in no folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

/// The tabs of every window. The first window is written the way older versions know.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindows {
    #[serde(flatten)]
    pub first: Session,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<SavedWindow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedWindow {
    #[serde(flatten)]
    pub session: Session,
    pub place: Option<WindowPlace>,
}

/// Where the window was, in the coordinates that Windows uses for this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    /// The rest is then where it goes when it is restored.
    pub maximized: bool,
}

/// The folder that holds everything RustySearch saves.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// `RUSTYSEARCH_DATA` overrides the location, which tests and portable installs use.
    pub fn open() -> io::Result<Self> {
        let root = match std::env::var_os("RUSTYSEARCH_DATA") {
            Some(path) => PathBuf::from(path),
            None => default_root().ok_or_else(|| io::Error::other("no user data folder"))?,
        };
        Self::at(root)
    }

    pub fn at(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn settings(&self) -> Settings {
        read(&self.path("settings.json"))
    }

    pub fn save_settings(&self, settings: &Settings) {
        self.write("settings.json", settings);
    }

    pub fn bookmarks(&self) -> Vec<Bookmark> {
        read(&self.path("bookmarks.json"))
    }

    pub fn save_bookmarks(&self, bookmarks: &[Bookmark]) {
        self.write("bookmarks.json", bookmarks);
    }

    pub fn history(&self) -> History {
        read(&self.path("history.json"))
    }

    pub fn save_history(&self, history: &History) {
        self.write("history.json", history);
    }

    pub fn zoom(&self) -> Zoom {
        read(&self.path("zoom.json"))
    }

    pub fn save_zoom(&self, zoom: &Zoom) {
        self.write("zoom.json", zoom);
    }

    pub fn session(&self) -> SavedWindows {
        read(&self.path("session.json"))
    }

    pub fn save_session(&self, windows: &SavedWindows) {
        self.write("session.json", windows);
    }

    pub fn window(&self) -> Option<WindowPlace> {
        read(&self.path("window.json"))
    }

    pub fn save_window(&self, place: WindowPlace) {
        self.write("window.json", &place);
    }

    fn write<T: Serialize + ?Sized>(&self, name: &str, value: &T) {
        let result = serde_json::to_vec_pretty(value)
            .map_err(io::Error::from)
            .and_then(|bytes| write_atomic(&self.path(name), &bytes));
        if let Err(error) = result {
            log::error!("could not save {name}: {error}");
        }
    }
}

/// Writes through a temporary file, so a crash never leaves half a file behind.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return T::default(),
        Err(error) => {
            log::error!("could not read {}: {error}", path.display());
            return T::default();
        }
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        log::error!("{} is damaged: {error}", path.display());
        // Keep the damaged file, because the next save would otherwise overwrite it.
        let _ = fs::rename(path, path.with_extension("damaged"));
        T::default()
    })
}

fn default_root() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".local/share")
    };
    Some(base.join("RustySearch"))
}

#[cfg(test)]
pub(crate) fn temporary_store(name: &str) -> Store {
    let root = std::env::temp_dir().join(format!("rustysearch-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    Store::at(root).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_dark_and_webview2() {
        let settings = temporary_store("defaults").settings();
        assert_eq!(settings.theme, Theme::Dark);
        assert_eq!(settings.default_engine, EngineKind::WebView2);
    }

    #[test]
    fn low_end_mode_only_makes_tabs_sleep_sooner() {
        let delay = |low_end, sleep_after| {
            let settings = Settings {
                low_end,
                sleep_after,
                ..Settings::default()
            };
            settings.sleep_delay().map(|delay| delay.as_secs() / 60)
        };
        assert_eq!(delay(false, 0), None);
        assert_eq!(delay(false, 15), Some(15));
        assert_eq!(delay(true, 0), Some(2));
        assert_eq!(delay(true, 15), Some(2));
        assert_eq!(delay(true, 1), Some(1));

        let awake = Settings {
            sleep_after: 0,
            ..Settings::default()
        };
        assert_eq!(awake.pause_delay(), None);
        assert!(Settings::default().pause_delay().is_some());
    }

    #[test]
    fn the_memory_limit_leaves_tabs_alone_that_never_sleep() {
        let limit = |memory_limit, sleep_after| {
            let settings = Settings {
                memory_limit,
                sleep_after,
                ..Settings::default()
            };
            settings.memory_limit()
        };
        assert_eq!(limit(1000, 15), Some(1000 * 1024 * 1024));
        assert_eq!(limit(0, 15), None);
        assert_eq!(limit(1000, 0), None);
    }

    #[test]
    fn settings_survive_a_round_trip_and_missing_fields() {
        let store = temporary_store("settings");
        let settings = Settings {
            default_engine: EngineKind::Servo,
            sleep_after: 0,
            ..Settings::default()
        };
        store.save_settings(&settings);
        assert_eq!(store.settings(), settings);

        fs::write(store.path("settings.json"), r#"{"theme":"light"}"#).unwrap();
        assert_eq!(store.settings().theme, Theme::Light);
        assert!(store.settings().block_ads);
    }

    #[test]
    fn the_window_goes_back_to_its_place() {
        let store = temporary_store("window");
        assert_eq!(store.window(), None);
        let place = WindowPlace {
            left: -1900,
            top: 40,
            right: -600,
            bottom: 900,
            maximized: true,
        };
        store.save_window(place);
        assert_eq!(store.window(), Some(place));
    }

    #[test]
    fn sessions_of_older_versions_still_open() {
        let store = temporary_store("session");
        let old = r#"{"tabs":[{"title":"One","url":"https://example.com/"}],"active":0}"#;
        fs::write(store.path("session.json"), old).unwrap();
        let mut windows = store.session();
        assert_eq!(windows.first.tabs.len(), 1);
        assert!(windows.others.is_empty());

        windows.others.push(SavedWindow {
            session: windows.first.clone(),
            place: None,
        });
        store.save_session(&windows);
        assert_eq!(store.session(), windows);
    }

    #[test]
    fn a_damaged_file_is_kept_aside() {
        let store = temporary_store("damaged");
        fs::write(store.path("bookmarks.json"), "[{").unwrap();
        assert!(store.bookmarks().is_empty());
        assert!(store.path("bookmarks.damaged").exists());
    }
}
