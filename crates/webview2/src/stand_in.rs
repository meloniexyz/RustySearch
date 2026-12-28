//! Pretends to be a web engine, so that the interface can be worked on outside Windows.

use rustysearch_core::{Cookie, Engine, EngineKind, Event, PageRect, TabId, Waker};
use winit::window::WindowId;

pub struct StandIn {
    waker: Waker,
    events: Vec<Event>,
}

impl StandIn {
    pub fn new(waker: Waker) -> Self {
        Self {
            waker,
            events: Vec::new(),
        }
    }

    fn send(&mut self, event: Event) {
        self.events.push(event);
        self.waker.wake();
    }
}

impl Engine for StandIn {
    fn kind(&self) -> EngineKind {
        EngineKind::WebView2
    }
    fn open(&mut self, _window: WindowId, tab: TabId, url: &str) {
        self.navigate(tab, url);
    }
    fn open_popup(&mut self, _window: WindowId, _tab: TabId, _token: u64) {}
    fn close(&mut self, _tab: TabId) {}
    fn navigate(&mut self, tab: TabId, url: &str) {
        self.send(Event::Title(tab, format!("Page at {url}")));
    }
    fn back(&mut self, _tab: TabId) {}
    fn forward(&mut self, _tab: TabId) {}
    fn reload(&mut self, _tab: TabId) {}
    fn stop(&mut self, _tab: TabId) {}
    fn set_zoom(&mut self, _tab: TabId, _percent: u16) {}
    fn run_reading(&mut self, _tab: TabId, _script: &str) {}
    fn show(&mut self, _window: WindowId, _tab: Option<TabId>) {}
    fn set_page_rect(&mut self, _window: WindowId, _rect: PageRect) {}
    fn focus_page(&mut self, _window: WindowId) {}
    fn focus_ui(&mut self, _window: WindowId) {}
    fn exit_fullscreen(&mut self, _window: WindowId) {}
    fn set_dark(&mut self, _dark: bool) {}
    fn set_block_ads(&mut self, _block: bool) {}
    fn poll(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    fn import_cookies(&mut self, _cookies: Vec<Cookie>) {}
    fn export_cookies(&mut self) {
        self.send(Event::CookiesExported(Vec::new()));
    }
}
