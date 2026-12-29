//! Everything the two RustySearch builds share: the window, the interface, tabs, settings and the
//! cookie handover. The web engine itself sits behind the [`Engine`] trait.

pub mod app;
mod app_icon;
pub mod blocklist;
pub mod cookies;
pub mod engine;
mod favicons;
mod filters;
mod history;
mod icons;
mod import;
pub mod launch;
mod omnibox;
pub mod platform;
mod reading;
pub mod store;
mod tabs;
mod theme;
mod ui;
mod update;
mod welcome;
mod zoom;

pub use app::run;
pub use cookies::{Cookie, SameSite};
pub use engine::{Engine, EngineKind, Event, PageRect, Painter, Parts, Shortcut, TabId, Waker};
pub use filters::{FilterStore, Filters};
pub use reading::Shown;
pub use theme::DARK_BACKGROUND;
