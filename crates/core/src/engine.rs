use std::sync::Arc;

use serde::{Deserialize, Serialize};
use winit::event::WindowEvent;
use winit::event_loop::EventLoopProxy;

use crate::cookies::Cookie;
use crate::reading::Shown;

pub type TabId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    #[default]
    WebView2,
    Servo,
}

impl EngineKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::WebView2 => "WebView2",
            Self::Servo => "Servo",
        }
    }

    /// Servo has no way to silence a page.
    pub fn can_mute(self) -> bool {
        self == Self::WebView2
    }

    pub fn blocking_note(self) -> &'static str {
        match self {
            Self::WebView2 => "Uses uBlock Origin Lite, on YouTube too.",
            Self::Servo => "Uses a short built-in list.",
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::WebView2 => Self::Servo,
            Self::Servo => Self::WebView2,
        }
    }
}

/// Where the page goes inside the window, in physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PreviousTab,
    Find,
    Downloads,
    /// Zero-based. `usize::MAX` means the last tab.
    SelectTab(usize),
    FocusAddress,
    Reload,
    Back,
    Forward,
    ToggleBookmark,
    ToggleBookmarks,
    ToggleFullscreen,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ToggleReading,
    /// Escape, which the page gets as well.
    CloseReading,
    Settings,
}

impl Shortcut {
    /// Maps a key press to a browser shortcut. `key` is an uppercase letter, a digit, or a key name
    /// such as `"F5"`, `"Tab"`, `"Left"` or `"Right"`.
    pub fn from_key(key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Self> {
        Some(match (key, ctrl, shift, alt) {
            ("T", true, false, false) => Self::NewTab,
            ("T", true, true, false) => Self::ReopenTab,
            ("W", true, false, false) => Self::CloseTab,
            ("Tab", true, false, false) => Self::NextTab,
            ("Tab", true, true, false) => Self::PreviousTab,
            ("L", true, false, false) | ("D", false, false, true) => Self::FocusAddress,
            ("R", true, _, false) | ("F5", _, _, false) => Self::Reload,
            ("D", true, false, false) => Self::ToggleBookmark,
            ("B", true, false, false) => Self::ToggleBookmarks,
            (",", true, false, false) => Self::Settings,
            ("F", true, false, false) => Self::Find,
            ("J", true, false, false) => Self::Downloads,
            ("Left", false, false, true) => Self::Back,
            ("Right", false, false, true) => Self::Forward,
            ("F11", false, false, false) => Self::ToggleFullscreen,
            ("F9", false, false, false) => Self::ToggleReading,
            // On many keyboards, plus shares a key with the equals sign and needs Shift.
            ("+" | "=", true, _, false) => Self::ZoomIn,
            ("-", true, false, false) => Self::ZoomOut,
            ("0", true, false, false) => Self::ResetZoom,
            ("9", true, false, false) => Self::SelectTab(usize::MAX),
            (digit, true, false, false) => {
                let number: usize = digit.parse().ok()?;
                Self::SelectTab(number.checked_sub(1)?)
            }
            _ => return None,
        })
    }
}

/// What an engine tells the rest of the browser.
#[derive(Debug)]
pub enum Event {
    Title(TabId, String),
    Url(TabId, String),
    Loading(TabId, bool),
    /// A page's icon, as a PNG file.
    Icon {
        url: String,
        png: Vec<u8>,
    },
    History {
        tab: TabId,
        back: bool,
        forward: bool,
    },
    Audio(TabId, bool),
    /// Whether any download that this page started is still running.
    Downloading(TabId, bool),
    Fullscreen(TabId, bool),
    /// The user made the page larger or smaller by a way that belongs to the engine, in percent.
    Zoom(TabId, u16),
    /// Whether a page is shown as an article. A page that loads always starts as itself.
    Reading(TabId, Shown),
    /// A page wants a new tab. Answer with [`Engine::open_popup`] and the same token.
    Popup {
        token: u64,
        /// Leave the current tab in front.
        background: bool,
    },
    CloseTab(TabId),
    /// The page's process died. The engine has already dropped the tab.
    Crashed(TabId),
    Shortcut(Shortcut),
    /// The page took keyboard focus.
    PageFocused,
    /// The answer to [`Engine::export_cookies`].
    CookiesExported(Vec<Cookie>),
    /// The engine cannot run at all.
    Failed(String),
    Repaint,
}

/// A web engine. Only one exists per process, and only one process runs at a time.
pub trait Engine {
    fn kind(&self) -> EngineKind;

    fn open(&mut self, tab: TabId, url: &str);
    fn open_popup(&mut self, tab: TabId, token: u64);
    /// Drops the page and frees its memory.
    fn close(&mut self, tab: TabId);
    /// Makes a hidden page stand still, so that it takes no processor time. Showing it ends that.
    fn pause(&mut self, _tab: TabId) {}
    fn navigate(&mut self, tab: TabId, url: &str);
    fn back(&mut self, tab: TabId);
    fn forward(&mut self, tab: TabId);
    fn reload(&mut self, tab: TabId);
    fn stop(&mut self, tab: TabId);
    fn set_muted(&mut self, _tab: TabId, _muted: bool) {}
    /// Shows a page larger or smaller, in percent. Holds until the next call, on other sites too.
    fn set_zoom(&mut self, tab: TabId, percent: u16);
    /// Runs a script for reading mode, and reports its answer as [`Event::Reading`].
    fn run_reading(&mut self, tab: TabId, script: &str);
    /// Opens the engine's own bar for finding text in the shown page.
    fn find(&mut self) {}
    /// Opens the engine's own list of downloads over the shown page.
    fn show_downloads(&mut self) {}

    /// Shows one page and hides the rest. `None` hides them all.
    fn show(&mut self, tab: Option<TabId>);
    fn set_page_rect(&mut self, rect: PageRect);
    fn focus_page(&mut self);
    /// Takes keyboard focus back from the page.
    fn focus_ui(&mut self);
    fn exit_fullscreen(&mut self);
    fn set_dark(&mut self, dark: bool);
    /// Asks pages to leave out their animations.
    fn set_reduce_motion(&mut self, _reduce: bool) {}
    fn set_block_ads(&mut self, block: bool);

    /// Called on every wake-up. Returns what happened since the last call.
    fn poll(&mut self) -> Vec<Event>;

    /// Must be called before the first page opens.
    fn import_cookies(&mut self, cookies: Vec<Cookie>);
    /// Collects every cookie and reports them as [`Event::CookiesExported`]. The browser exits
    /// afterwards, so the engine may shut down to do it.
    fn export_cookies(&mut self);

    /// Lets an engine that draws into our window see raw input. Returns true if it used the event.
    fn window_event(&mut self, _event: &WindowEvent, _over_page: bool) -> bool {
        false
    }
    /// Lets an engine that draws into our window add its page to the interface.
    fn page_ui(&mut self, _ui: &mut egui::Ui, _rect: egui::Rect) {}
}

/// Puts the finished interface on screen.
pub trait Painter {
    /// Draws the window. A page covers everything below the first `rows` rows of pixels.
    fn paint(
        &mut self,
        size: (u32, u32),
        rows: u32,
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures: &egui::TexturesDelta,
        background: egui::Color32,
    );
}

pub struct Parts {
    pub engine: Box<dyn Engine>,
    pub painter: Box<dyn Painter>,
}

/// Wakes the event loop from any thread.
#[derive(Clone)]
pub struct Waker(Arc<EventLoopProxy<()>>);

impl Waker {
    pub(crate) fn new(proxy: EventLoopProxy<()>) -> Self {
        Self(Arc::new(proxy))
    }

    pub fn wake(&self) {
        // The only failure is that the loop has already ended.
        let _ = self.0.send_event(());
    }
}
