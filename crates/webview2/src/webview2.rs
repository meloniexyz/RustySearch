//! The WebView2 engine: one WebView2 controller per open tab, as child windows of ours.
//!
//! WebView2 answers through callbacks on this same thread. They all go through [`Inner`], which
//! queues [`Event`]s. No `RefCell` stays borrowed while calling into WebView2, because some calls
//! run callbacks before they return.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use rustysearch_core::{
    Cookie, DARK_BACKGROUND, Engine, EngineKind, Event, FilterStore, Filters, PageRect, SameSite,
    Shortcut, Shown, TabId, Waker,
};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    ContentLoadingEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, ExecuteScriptCompletedHandler,
    FaviconChangedEventHandler, FindStartCompletedHandler, FocusChangedEventHandler,
    GetCookiesCompletedHandler, GetFaviconCompletedHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ProcessFailedEventHandler,
    ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
    SourceChangedEventHandler, StateChangedEventHandler, TrySuspendCompletedHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    WindowCloseRequestedEventHandler, ZoomFactorChangedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Threading::{
    GetPriorityClass, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, SetPriorityClass,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, HKL, SetFocus, ToUnicodeEx, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE,
    VK_F5, VK_F9, VK_F11, VK_LEFT, VK_MENU, VK_NUMPAD0, VK_OEM_COMMA, VK_RIGHT, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_HIDE, GA_ROOTOWNER, GetAncestor, GetForegroundWindow, IsWindowVisible,
    OBJID_WINDOW, SetForegroundWindow, WINEVENT_OUTOFCONTEXT,
};
use windows::core::{BOOL, HSTRING, Interface, Owned, PCWSTR, PWSTR, Result, w};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

/// Not a real tab. Used when cookies are needed but no page is open.
const COOKIE_PAGE: TabId = 0;

/// uBlock Origin Lite, unpacked by the installer or downloaded since. See [`FilterStore`].
const BLOCKER_NAME: &str = "uBlock Origin Lite";

/// A newly added ad blocker can stop requests right away, but it needs a while to set up the scripts
/// that remove the ads in YouTube's videos. Nothing tells us when they are ready: only a page of the
/// ad blocker could, and WebView2 crashes after closing one. So a page of our own, that nobody sees,
/// loads again and again until those scripts change it. It never reaches the network, but its
/// address has to be one that they work on. This one is not www.youtube.com, because a site that was
/// visited before can answer for its own addresses.
const BLOCKER_TEST: &str = "https://www.youtubekids.com/rustysearch";
const BLOCKER_TEST_PAGE: &str = include_str!("blocker-test.html");

/// Pages open after this long even if the ad blocker does not get ready.
const BLOCKER_LIMIT: Duration = Duration::from_secs(20);

/// How long a newer copy of the ad blocker works next to the old one, before that one goes. The test
/// above cannot tell the two apart, and setting up takes seconds.
const BLOCKER_OVERLAP: Duration = Duration::from_secs(60);

/// Lets the graphics card decode YouTube's videos, keeps hidden ones small, and tells how links are
/// clicked.
const SCRIPTS: &str = concat!(
    include_str!("youtube.js"),
    include_str!("hidden-video.js"),
    include_str!("links.js")
);

/// What `links.js` sends, and for how long that holds for the next new tab.
const BACKGROUND_CLICK: &str = "rustysearch:background";
const STARTED: &str = "rustysearch:started";
const DRAWN: &str = "rustysearch:drawn";
const CLICK_TIME: Duration = Duration::from_secs(2);

/// Larger site icons are not worth their memory.
const ICON_LIMIT: usize = 1024 * 1024;

/// What a page does as soon as it exists.
enum Start {
    Url(String),
    Popup(Popup),
    Nothing,
}

struct Popup {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

enum Page {
    /// Waiting for WebView2.
    Starting(Start),
    Open(OpenPage),
}

#[derive(Clone)]
struct OpenPage {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
}

/// Pages wait for the ad blocker, or the first one would load with its ads.
enum Blocker {
    NotLoaded,
    Loading(Vec<(TabId, Start)>),
    /// Empty when this copy of RustySearch came without it.
    Loaded(Option<ICoreWebView2BrowserExtension>),
}

/// An ad blocker that was just added, and is still setting itself up.
struct NewBlocker {
    extension: ICoreWebView2BrowserExtension,
    filters: Filters,
    added: Instant,
    ready: bool,
    /// Shows [`BLOCKER_TEST_PAGE`].
    test: Option<ICoreWebView2Controller>,
}

/// A copy of the ad blocker with other filters, newer ones as a rule. It replaces the one in use after [`BLOCKER_OVERLAP`], so
/// that pages are never without one.
struct Successor {
    extension: ICoreWebView2BrowserExtension,
    filters: Filters,
    added: Instant,
}

/// Calls [`window_hidden`] whenever WebView2 hides one of its windows.
struct HideWatch {
    process: u32,
    hook: HWINEVENTHOOK,
}

impl Drop for HideWatch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.hook) };
    }
}

thread_local! {
    /// For [`window_hidden`], as Windows cannot pass anything along to it.
    static ENGINE: RefCell<Weak<Inner>> = RefCell::default();
}

/// One of our windows, and what its pages need to know about it.
#[derive(Clone, Copy)]
struct Pane {
    handle: HWND,
    shown: Option<TabId>,
    /// Whether the keyboard belongs to the page. It may not exist yet, and the user can start to type
    /// an address while WebView2 is still making it.
    focus_wanted: bool,
    rect: PageRect,
}

struct Inner {
    panes: RefCell<HashMap<WindowId, Pane>>,
    /// The window of each tab that has a page.
    homes: RefCell<HashMap<TabId, WindowId>>,
    waker: Waker,
    data: PathBuf,
    environment: RefCell<Option<ICoreWebView2Environment>>,
    environment_requested: Cell<bool>,
    pages: RefCell<HashMap<TabId, Page>>,
    popups: RefCell<HashMap<u64, Popup>>,
    next_popup: Cell<u64>,
    events: RefCell<Vec<Event>>,
    imported: RefCell<Vec<Cookie>>,
    /// Pages that start silent, or already are.
    muted: RefCell<HashSet<TabId>>,
    /// In percent. Kept here because a page may not exist yet.
    zoom: RefCell<HashMap<TabId, u16>>,
    dark: Cell<bool>,
    reduce_motion: Cell<bool>,
    block_ads: Cell<bool>,
    blocker: RefCell<Blocker>,
    new_blocker: RefCell<Option<NewBlocker>>,
    successor: RefCell<Option<Successor>>,
    filters: FilterStore,
    /// Whether to look for a copy of the ad blocker that is to replace the one in use.
    filters_due: Cell<bool>,
    exporting: Cell<bool>,
    /// When a link was last clicked in the way that opens it in the background.
    background_click: Cell<Option<Instant>>,
    hide_watch: RefCell<Option<HideWatch>>,
}

pub struct WebView2(Rc<Inner>);

impl WebView2 {
    pub fn new(
        window: &Window,
        waker: Waker,
        data: PathBuf,
        filters: FilterStore,
    ) -> std::result::Result<Self, String> {
        let pane = Pane::new(window)?;
        let inner = Rc::new(Inner {
            panes: RefCell::new(HashMap::from([(window.id(), pane)])),
            homes: RefCell::default(),
            waker,
            data,
            environment: RefCell::default(),
            environment_requested: Cell::new(false),
            pages: RefCell::default(),
            popups: RefCell::default(),
            next_popup: Cell::new(1),
            events: RefCell::default(),
            imported: RefCell::default(),
            muted: RefCell::default(),
            zoom: RefCell::default(),
            dark: Cell::new(true),
            reduce_motion: Cell::new(false),
            block_ads: Cell::new(true),
            blocker: RefCell::new(Blocker::NotLoaded),
            new_blocker: RefCell::default(),
            successor: RefCell::default(),
            filters,
            filters_due: Cell::new(false),
            exporting: Cell::new(false),
            background_click: Cell::new(None),
            hide_watch: RefCell::default(),
        });
        ENGINE.set(Rc::downgrade(&inner));
        Ok(Self(inner))
    }

    fn page(&self, tab: TabId) -> Option<OpenPage> {
        self.0.page(tab)
    }

    fn with_page(&self, tab: TabId, what: &str, action: impl FnOnce(&OpenPage) -> Result<()>) {
        if let Some(page) = self.page(tab) {
            report(what, action(&page));
        }
    }
}

impl Drop for WebView2 {
    fn drop(&mut self) {
        self.0.close_all();
    }
}

impl Pane {
    fn new(window: &Window) -> std::result::Result<Self, String> {
        let handle = window.window_handle().map_err(|error| error.to_string())?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("not a Windows window".into());
        };
        Ok(Self {
            handle: HWND(handle.hwnd.get() as *mut _),
            shown: None,
            focus_wanted: false,
            rect: PageRect::default(),
        })
    }
}

impl Engine for WebView2 {
    fn kind(&self) -> EngineKind {
        EngineKind::WebView2
    }

    fn add_window(&mut self, window: &Window) {
        match Pane::new(window) {
            Ok(pane) => {
                self.0.panes.borrow_mut().insert(window.id(), pane);
            }
            Err(error) => log::error!("could not use the new window: {error}"),
        }
    }

    fn remove_window(&mut self, window: WindowId) {
        self.0.panes.borrow_mut().remove(&window);
        // The test of the ad blocker may still run in there.
        let test = self.0.new_blocker.borrow();
        let test = test.as_ref().and_then(|blocker| blocker.test.clone());
        if let Some(test) = test
            && let Some(handle) = self.0.any_window()
        {
            report("move the page that tests the ad blocker", unsafe {
                test.SetParentWindow(handle)
            });
        }
    }

    fn move_tab(&mut self, tab: TabId, window: WindowId) {
        let known = self.0.homes.borrow().contains_key(&tab);
        if !known {
            // It is asleep.
            return;
        }
        let before = self.0.homes.borrow_mut().insert(tab, window);
        if let Some(before) = before {
            self.0.change_pane(before, |pane| {
                if pane.shown == Some(tab) {
                    pane.shown = None;
                }
            });
        }
        // A page that WebView2 is still making moves once it is there.
        if let Some(pane) = self.0.pane(window) {
            self.with_page(tab, "move the page to another window", |page| unsafe {
                page.controller.SetParentWindow(pane.handle)?;
                page.controller.SetIsVisible(false)
            });
        }
    }

    fn open(&mut self, window: WindowId, tab: TabId, url: &str) {
        self.0.homes.borrow_mut().insert(tab, window);
        self.0.start(tab, Start::Url(url.to_owned()));
    }

    fn open_popup(&mut self, window: WindowId, tab: TabId, token: u64) {
        self.0.homes.borrow_mut().insert(tab, window);
        let popup = self.0.popups.borrow_mut().remove(&token);
        if let Some(popup) = popup {
            self.0.start(tab, Start::Popup(popup));
        }
    }

    fn close(&mut self, tab: TabId) {
        self.0.close(tab);
    }

    fn pause(&mut self, tab: TabId) {
        self.with_page(tab, "pause the page", |page| unsafe {
            // Older WebView2 versions do not have this.
            let Ok(webview) = page.webview.cast::<ICoreWebView2_3>() else {
                return Ok(());
            };
            webview.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(
                move |result, paused| {
                    log::debug!("tab {tab} stands still: {paused}");
                    result
                },
            )))
        });
    }

    fn set_resting(&mut self, tab: TabId, resting: bool) {
        self.with_page(tab, "let the page rest", |page| {
            log::debug!("tab {tab} rests: {resting}");
            save_memory(page, resting)
        });
    }

    fn navigate(&mut self, tab: TabId, url: &str) {
        if let Some(Page::Starting(start)) = self.0.pages.borrow_mut().get_mut(&tab) {
            *start = Start::Url(url.to_owned());
            return;
        }
        if let Blocker::Loading(waiting) = &mut *self.0.blocker.borrow_mut()
            && let Some((_, start)) = waiting.iter_mut().find(|(waiting, _)| *waiting == tab)
        {
            *start = Start::Url(url.to_owned());
            return;
        }
        self.with_page(tab, "open the address", |page| unsafe {
            page.webview.Navigate(&HSTRING::from(url))
        });
    }

    fn back(&mut self, tab: TabId) {
        self.with_page(tab, "go back", |page| unsafe { page.webview.GoBack() });
    }

    fn forward(&mut self, tab: TabId) {
        self.with_page(tab, "go forward", |page| unsafe {
            page.webview.GoForward()
        });
    }

    fn reload(&mut self, tab: TabId) {
        self.with_page(tab, "reload", |page| unsafe { page.webview.Reload() });
    }

    fn stop(&mut self, tab: TabId) {
        self.with_page(tab, "stop", |page| unsafe { page.webview.Stop() });
    }

    fn set_muted(&mut self, tab: TabId, muted: bool) {
        if muted {
            self.0.muted.borrow_mut().insert(tab);
        } else {
            self.0.muted.borrow_mut().remove(&tab);
        }
        self.with_page(tab, "mute the page", |page| set_muted(page, muted));
    }

    fn set_zoom(&mut self, tab: TabId, percent: u16) {
        self.0.zoom.borrow_mut().insert(tab, percent);
        self.with_page(tab, "zoom the page", |page| set_zoom(page, percent));
    }

    fn run_reading(&mut self, tab: TabId, script: &str) {
        let inner = self.0.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, answer| {
            report("run reading mode", result);
            // The answer is JSON, so the text in it has quotes.
            match Shown::from_answer(answer.trim_matches('"')) {
                Some(shown) => inner.send(Event::Reading(tab, shown)),
                None => log::error!("reading mode answered {answer}"),
            }
            Ok(())
        }));
        self.with_page(tab, "run reading mode", |page| unsafe {
            page.webview.ExecuteScript(&HSTRING::from(script), &handler)
        });
    }

    fn find(&mut self, window: WindowId) {
        self.focus_page(window);
        let Some(tab) = self.0.shown(window) else {
            return;
        };
        let environment = self.0.environment.borrow().clone();
        self.with_page(tab, "find text", |page| unsafe {
            let Some(environment) = environment else {
                return Ok(());
            };
            // WebView2 keeps itself up to date, but some companies hold it back.
            let (Ok(environment), Ok(webview)) = (
                environment.cast::<ICoreWebView2Environment15>(),
                page.webview.cast::<ICoreWebView2_28>(),
            ) else {
                log::warn!("this WebView2 is too old to open its find bar from here");
                return Ok(());
            };
            let options = environment.CreateFindOptions()?;
            webview.Find()?.Start(
                &options,
                &FindStartCompletedHandler::create(Box::new(|result| result)),
            )
        });
    }

    fn show_downloads(&mut self, window: WindowId) {
        if let Some(tab) = self.0.shown(window) {
            self.with_page(tab, "show the downloads", |page| unsafe {
                page.webview
                    .cast::<ICoreWebView2_9>()?
                    .OpenDefaultDownloadDialog()
            });
        }
    }

    fn show(&mut self, window: WindowId, tab: Option<TabId>) {
        let before = self.0.shown(window);
        self.0.change_pane(window, |pane| pane.shown = tab);
        // The new page appears before the old one goes, so that nothing flashes in between.
        for tab in [tab, before].into_iter().flatten() {
            if let Some(page) = self.page(tab) {
                self.0.apply_visibility(tab, &page);
            }
        }
    }

    fn set_page_rect(&mut self, window: WindowId, rect: PageRect) {
        self.0.change_pane(window, |pane| pane.rect = rect);
        if let Some(tab) = self.0.shown(window) {
            self.with_page(tab, "resize the page", |page| unsafe {
                page.controller.SetBounds(to_rect(rect))
            });
        }
    }

    fn focus_page(&mut self, window: WindowId) {
        self.0.change_pane(window, |pane| pane.focus_wanted = true);
        if let Some(tab) = self.0.shown(window) {
            self.with_page(tab, "focus the page", |page| self.0.give_focus(tab, page));
        }
    }

    fn focus_ui(&mut self, window: WindowId) {
        self.0.change_pane(window, |pane| pane.focus_wanted = false);
        let Some(Pane { handle, .. }) = self.0.pane(window) else {
            return;
        };
        unsafe {
            // Never pull focus away from another program. WebView2's find bar is a window of its own
            // that belongs to ours.
            let front = GetForegroundWindow();
            if GetAncestor(front, GA_ROOTOWNER) == handle {
                if front != handle {
                    let _ = SetForegroundWindow(handle);
                }
                let _ = SetFocus(Some(handle));
            } else {
                log::debug!("another window has the focus: {front:?}");
            }
        }
    }

    fn exit_fullscreen(&mut self, window: WindowId) {
        if let Some(tab) = self.0.shown(window) {
            self.with_page(tab, "leave full screen", |page| unsafe {
                page.webview
                    .ExecuteScript(w!("document.exitFullscreen()"), None)
            });
        }
    }

    fn set_dark(&mut self, dark: bool) {
        self.0.dark.set(dark);
        // The setting belongs to the profile, so one page is enough to change it for all.
        if let Some(page) = self.0.any_page() {
            report("change the theme", self.0.apply_theme(&page));
        }
    }

    fn set_reduce_motion(&mut self, reduce: bool) {
        self.0.reduce_motion.set(reduce);
        let pages: Vec<_> = self.0.pages.borrow().keys().copied().collect();
        for tab in pages {
            self.with_page(tab, "change the animations", |page| {
                reduce_motion(page, reduce)
            });
        }
    }

    fn set_block_ads(&mut self, block: bool) {
        self.0.block_ads.set(block);
        self.0.apply_blocker(None);
        // The setting is for one ad blocker.
        self.0.finish_successor(Duration::ZERO);
    }

    fn update_filters(&mut self) {
        self.0.filters_due.set(true);
        self.0.waker.wake();
    }

    fn poll(&mut self) -> Vec<Event> {
        self.0.check_new_blocker();
        self.0.finish_successor(BLOCKER_OVERLAP);
        self.0.add_successor();
        self.0.events.take()
    }

    fn import_cookies(&mut self, cookies: Vec<Cookie>) {
        self.0.imported.replace(cookies);
    }

    fn export_cookies(&mut self) {
        self.0.exporting.set(true);
        match self.0.any_page() {
            Some(page) => self.0.export_from(&page),
            None => self.0.start(COOKIE_PAGE, Start::Nothing),
        }
    }

    fn window_event(
        &mut self,
        window: WindowId,
        event: &winit::event::WindowEvent,
        _over_page: bool,
    ) -> bool {
        if let winit::event::WindowEvent::Focused(true) = event
            && let Some(tab) = self.0.shown(window)
        {
            self.with_page(tab, "focus the page", |page| self.0.give_focus(tab, page));
        }
        // Menus and tooltips inside the page need to know that the window moved.
        if let winit::event::WindowEvent::Moved(_) = event
            && let Some(tab) = self.0.shown(window)
        {
            self.with_page(tab, "move the page", |page| unsafe {
                page.controller.NotifyParentWindowPositionChanged()
            });
        }
        false
    }
}

impl Inner {
    fn send(&self, event: Event) {
        self.events.borrow_mut().push(event);
        self.waker.wake();
    }

    fn pane(&self, window: WindowId) -> Option<Pane> {
        self.panes.borrow().get(&window).copied()
    }

    fn change_pane(&self, window: WindowId, change: impl FnOnce(&mut Pane)) {
        if let Some(pane) = self.panes.borrow_mut().get_mut(&window) {
            change(pane);
        }
    }

    fn shown(&self, window: WindowId) -> Option<TabId> {
        self.pane(window)?.shown
    }

    /// The window that a tab is in.
    fn home(&self, tab: TabId) -> Option<Pane> {
        let window = self.homes.borrow().get(&tab).copied()?;
        self.pane(window)
    }

    /// For pages that nobody sees.
    fn any_window(&self) -> Option<HWND> {
        self.panes.borrow().values().next().map(|pane| pane.handle)
    }

    fn page(&self, tab: TabId) -> Option<OpenPage> {
        match self.pages.borrow().get(&tab) {
            Some(Page::Open(page)) => Some(page.clone()),
            _ => None,
        }
    }

    fn any_page(&self) -> Option<OpenPage> {
        self.pages.borrow().values().find_map(|page| match page {
            Page::Open(page) => Some(page.clone()),
            Page::Starting(_) => None,
        })
    }

    fn fail(&self, error: &windows::core::Error) {
        self.send(Event::Failed(format!(
            "WebView2 could not start ({error}). It normally comes with Windows. You can install it \
             again from https://developer.microsoft.com/microsoft-edge/webview2/"
        )));
    }

    fn start(self: &Rc<Self>, tab: TabId, start: Start) {
        self.pages.borrow_mut().insert(tab, Page::Starting(start));
        let environment = self.environment.borrow().clone();
        match environment {
            Some(environment) => self.create_page(&environment, tab),
            None => self.request_environment(),
        }
    }

    /// Starts WebView2 itself. Every page that is waiting gets created once it runs.
    fn request_environment(self: &Rc<Self>) {
        if self.environment_requested.replace(true) {
            return;
        }
        let inner = self.clone();
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, environment| {
                inner.environment_requested.set(false);
                match (result, environment) {
                    (Ok(()), Some(environment)) => {
                        if let Ok(version) =
                            text(|value| unsafe { environment.BrowserVersionString(value) })
                        {
                            log::info!("WebView2 {version}");
                        }
                        inner.environment.replace(Some(environment.clone()));
                        let waiting: Vec<_> = inner.pages.borrow().keys().copied().collect();
                        for tab in waiting {
                            inner.create_page(&environment, tab);
                        }
                    }
                    (Err(error), _) => inner.fail(&error),
                    (Ok(()), None) => inner.fail(&windows::core::Error::empty()),
                }
                Ok(())
            },
        ));
        let options = CoreWebView2EnvironmentOptions::default();
        let result = unsafe {
            options.set_are_browser_extensions_enabled(true);
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &HSTRING::from(self.data.as_path()),
                &ICoreWebView2EnvironmentOptions::from(options),
                &handler,
            )
        };
        if let Err(error) = result {
            self.environment_requested.set(false);
            self.fail(&error);
        }
    }

    fn create_page(self: &Rc<Self>, environment: &ICoreWebView2Environment, tab: TabId) {
        let home = self.home(tab).map(|pane| pane.handle);
        let Some(parent) = home.or_else(|| self.any_window()) else {
            return;
        };
        let inner = self.clone();
        let owner = environment.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller| {
                match (result, controller) {
                    (Ok(()), Some(controller)) => {
                        if let Err(error) = inner.page_ready(tab, parent, controller) {
                            inner.fail(&error);
                        }
                    }
                    (Err(error), _) => {
                        // Its window may have closed in the meantime, with or without the tab.
                        let waiting =
                            matches!(inner.pages.borrow().get(&tab), Some(Page::Starting(_)));
                        let moved = inner.home(tab).is_some_and(|pane| pane.handle != parent);
                        match (waiting, moved) {
                            (true, true) => inner.create_page(&owner, tab),
                            (true, false) => inner.fail(&error),
                            (false, _) => log::debug!("tab {tab} closed too soon: {error}"),
                        }
                    }
                    (Ok(()), None) => inner.fail(&windows::core::Error::empty()),
                }
                Ok(())
            },
        ));
        if let Err(error) = unsafe { environment.CreateCoreWebView2Controller(parent, &handler) } {
            self.fail(&error);
        }
    }

    fn page_ready(
        self: &Rc<Self>,
        tab: TabId,
        parent: HWND,
        controller: ICoreWebView2Controller,
    ) -> Result<()> {
        let page = OpenPage {
            webview: unsafe { controller.CoreWebView2()? },
            controller,
        };
        let previous = {
            let mut pages = self.pages.borrow_mut();
            match pages.get(&tab) {
                Some(Page::Starting(_)) => pages.insert(tab, Page::Open(page.clone())),
                _ => None,
            }
        };
        let Some(Page::Starting(start)) = previous else {
            // The tab was closed in the meantime.
            return unsafe { page.controller.Close() };
        };

        if let Some(home) = self.home(tab)
            && home.handle != parent
        {
            unsafe { page.controller.SetParentWindow(home.handle)? };
        }
        report("set the theme", self.apply_theme(&page));
        if self.reduce_motion.get() {
            report("leave out animations", reduce_motion(&page, true));
        }
        report("watch the windows of WebView2", self.watch_windows(&page));
        // Otherwise the page is white until its site answers.
        if self.dark.get() {
            let [r, g, b, _] = DARK_BACKGROUND.to_array();
            report(
                "darken the empty page",
                set_background(&page.controller, r, g, b),
            );
        }
        self.listen(tab, &page)?;
        self.apply_visibility(tab, &page);
        if self.muted.borrow().contains(&tab) {
            report("mute the page", set_muted(&page, true));
        }
        let zoom = self.zoom.borrow().get(&tab).copied();
        if let Some(percent) = zoom {
            report("zoom the page", set_zoom(&page, percent));
        }
        // Sign-ins have to be in place before the first page loads.
        for cookie in self.imported.take() {
            report("carry a cookie over", add_cookie(&page.webview, &cookie));
        }

        if self.exporting.get() {
            self.export_from(&page);
            return Ok(());
        }
        let inner = self.clone();
        let webview = page.webview.clone();
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |result, _| {
                report("add the scripts", result);
                // The tab may have been closed in the meantime.
                match inner.page(tab) {
                    Some(page) => inner.open_first(tab, &page, start),
                    None => Ok(()),
                }
            },
        ));
        unsafe { webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(SCRIPTS), &handler) }
    }

    fn watch_windows(&self, page: &OpenPage) -> Result<()> {
        let mut process = 0;
        unsafe { page.webview.BrowserProcessId(&mut process)? };
        let mut watch = self.hide_watch.borrow_mut();
        if watch.as_ref().is_none_or(|watch| watch.process != process) {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_HIDE,
                    EVENT_OBJECT_HIDE,
                    None,
                    Some(window_hidden),
                    process,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            *watch = Some(HideWatch { process, hook });
        }
        Ok(())
    }

    /// Opens the first address of a page, once the ad blocker is there.
    fn open_first(self: &Rc<Self>, tab: TabId, page: &OpenPage, start: Start) -> Result<()> {
        let first = {
            let mut blocker = self.blocker.borrow_mut();
            match &mut *blocker {
                Blocker::Loaded(_) => {
                    drop(blocker);
                    return self.begin(tab, page, start);
                }
                Blocker::Loading(waiting) => {
                    waiting.push((tab, start));
                    false
                }
                Blocker::NotLoaded => {
                    *blocker = Blocker::Loading(vec![(tab, start)]);
                    true
                }
            }
        };
        if first {
            self.load_blocker(page);
        }
        Ok(())
    }

    fn begin(&self, tab: TabId, page: &OpenPage, start: Start) -> Result<()> {
        match start {
            Start::Url(url) => {
                if let Err(error) = unsafe { page.webview.Navigate(&HSTRING::from(url.as_str())) } {
                    log::error!("could not open the address: {error}");
                }
            }
            Start::Popup(popup) => unsafe {
                popup.args.SetNewWindow(&page.webview)?;
                popup.args.SetHandled(true)?;
                popup.deferral.Complete()?;
            },
            Start::Nothing => {}
        }
        self.give_focus(tab, page)
    }

    /// Gives a page the keyboard if its window wants that. This would also bring the window to the
    /// front, so a page behind another one of our windows waits until its own window is used.
    fn give_focus(&self, tab: TabId, page: &OpenPage) -> Result<()> {
        let home = self.home(tab);
        let Some(home) = home.filter(|pane| pane.shown == Some(tab) && pane.focus_wanted) else {
            return Ok(());
        };
        unsafe {
            let front = GetAncestor(GetForegroundWindow(), GA_ROOTOWNER);
            let ours = |pane: &Pane| pane.handle == front;
            if front != home.handle && self.panes.borrow().values().any(ours) {
                return Ok(());
            }
            page.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        }
    }

    /// Finds the ad blocker in the profile, or adds it. WebView2 remembers it, and forgets it again
    /// when an update of RustySearch changes its files.
    fn load_blocker(self: &Rc<Self>, page: &OpenPage) {
        let Some(newest) = self.filters.newest() else {
            log::warn!("this copy of RustySearch has no ad blocker");
            return self.blocker_loaded(None);
        };
        let used = self.filters.used();
        let result = (|| unsafe {
            let profile = profile(page)?;
            let inner = self.clone();
            let owner = profile.clone();
            profile.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(
                Box::new(move |result, list| {
                    let found = result.and_then(|()| {
                        let id = used.as_ref().map(|(used, _)| used.id.as_str());
                        list.map_or(Ok((None, Vec::new())), |list| find_blockers(&list, id))
                    });
                    match (found, used) {
                        (Ok((Some(blocker), others)), Some((_, version))) => {
                            log::info!("the ad filters are version {version}");
                            // An update of RustySearch can bring newer ones, and the user can refuse these.
                            inner.filters_due.set(newest.version != version);
                            inner.send(Event::Filters(version));
                            inner.blocker_loaded(Some(blocker));
                            let inner = inner.clone();
                            remove_blockers(others, move || inner.filters.tidy());
                        }
                        (Ok((_, others)), _) => remove_blockers(others, move || {
                            inner.add_first_blocker(owner, newest);
                        }),
                        (Err(error), _) => inner.blocker_failed(&error),
                    }
                    Ok(())
                }),
            ))
        })();
        if let Err(error) = result {
            self.blocker_failed(&error);
        }
    }

    fn add_first_blocker(self: &Rc<Self>, profile: ICoreWebView2Profile7, filters: Filters) {
        let inner = self.clone();
        let owner = profile.clone();
        add_blocker(&profile, filters, move |filters, result| match result {
            Ok(blocker) => inner.set_up_blocker(blocker, filters),
            Err(error) if inner.filters.refuse(filters.version) => {
                log::error!("could not load ad filters {}: {error}", filters.version);
                match inner.filters.newest() {
                    Some(filters) => inner.add_first_blocker(owner, filters),
                    None => inner.blocker_loaded(None),
                }
            }
            Err(error) => inner.blocker_failed(&error),
        });
    }

    /// Adds the copy of the ad blocker that is to replace the one in use, if there is one.
    fn add_successor(self: &Rc<Self>) {
        let ready = self.filters_due.get()
            && self.block_ads.get()
            && self.successor.borrow().is_none()
            && matches!(&*self.blocker.borrow(), Blocker::Loaded(Some(_)));
        if !ready {
            return;
        }
        let Some(page) = self.any_page() else {
            return;
        };
        self.filters_due.set(false);
        let used = self.filters.used().map(|(_, version)| version);
        let newest = self.filters.newest();
        let Some(newest) = newest.filter(|newest| Some(newest.version) != used) else {
            return;
        };
        let profile = match profile(&page) {
            Ok(profile) => profile,
            Err(error) => return log::error!("could not update the ad filters: {error}"),
        };
        let inner = self.clone();
        add_blocker(&profile, newest, move |filters, result| match result {
            Ok(extension) => {
                inner.successor.replace(Some(Successor {
                    extension,
                    filters,
                    added: Instant::now(),
                }));
                inner.wake_after(BLOCKER_OVERLAP);
            }
            Err(error) => {
                log::error!("could not load ad filters {}: {error}", filters.version);
                inner.filters.refuse(filters.version);
            }
        });
    }

    /// Lets the newer copy take over once it had `overlap` to set itself up.
    fn finish_successor(self: &Rc<Self>, overlap: Duration) {
        let done = self
            .successor
            .borrow_mut()
            .take_if(|successor| successor.added.elapsed() >= overlap);
        let Some(Successor {
            extension, filters, ..
        }) = done
        else {
            return;
        };
        self.use_filters(&extension, &filters);
        let before = self.blocker.replace(Blocker::Loaded(Some(extension)));
        self.apply_blocker(None);
        if let Blocker::Loaded(Some(old)) = before {
            let inner = self.clone();
            remove_blockers(vec![old], move || inner.filters.tidy());
        }
    }

    /// Remembers which copy of the ad blocker is in use from now on.
    fn use_filters(&self, extension: &ICoreWebView2BrowserExtension, filters: &Filters) {
        match text(|value| unsafe { extension.Id(value) }) {
            Ok(id) => self.filters.set_used(id, filters),
            Err(error) => log::error!("the ad blocker has no name: {error}"),
        }
        log::info!("the ad filters are now version {}", filters.version);
        self.send(Event::Filters(filters.version));
    }

    fn wake_after(&self, time: Duration) {
        let waker = self.waker.clone();
        thread::spawn(move || {
            thread::sleep(time);
            waker.wake();
        });
    }

    /// Keeps pages waiting until the ad blocker works on them.
    fn set_up_blocker(self: &Rc<Self>, extension: ICoreWebView2BrowserExtension, filters: Filters) {
        self.new_blocker.replace(Some(NewBlocker {
            extension,
            filters,
            added: Instant::now(),
            ready: false,
            test: None,
        }));
        self.wake_after(BLOCKER_LIMIT);

        let environment = self.environment.borrow().clone();
        let (Some(environment), Some(window)) = (environment, self.any_window()) else {
            return;
        };
        let inner = self.clone();
        let owner = environment.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller| {
                if let Err(error) = result {
                    log::error!("could not open the page that tests the ad blocker: {error}");
                }
                if let Some(controller) = controller {
                    report(
                        "test the ad blocker",
                        inner.test_blocker(&owner, controller),
                    );
                }
                Ok(())
            },
        ));
        report("test the ad blocker", unsafe {
            environment.CreateCoreWebView2Controller(window, &handler)
        });
    }

    fn test_blocker(
        self: &Rc<Self>,
        environment: &ICoreWebView2Environment,
        controller: ICoreWebView2Controller,
    ) -> Result<()> {
        let waiting = self.new_blocker.borrow_mut().as_mut().map(|blocker| {
            blocker.test = Some(controller.clone());
        });
        if waiting.is_none() {
            // It took so long that the pages are open already.
            return unsafe { controller.Close() };
        }
        let environment = environment.clone();
        let mut token = 0;
        unsafe {
            let webview = controller.CoreWebView2()?;
            webview.AddWebResourceRequestedFilter(
                &HSTRING::from(BLOCKER_TEST),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            )?;
            webview.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    report("hurry the ad blocker", hurry_blocker(&environment));
                    args.map_or(Ok(()), |args| {
                        args.SetResponse(&environment.CreateWebResourceResponse(
                            SHCreateMemStream(Some(BLOCKER_TEST_PAGE.as_bytes())).as_ref(),
                            200,
                            w!("OK"),
                            w!("Content-Type: text/html"),
                        )?)
                    })
                })),
                &mut token,
            )?;
            let inner = self.clone();
            webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, _| {
                    if let Some(blocker) = &mut *inner.new_blocker.borrow_mut() {
                        blocker.ready = true;
                    }
                    inner.waker.wake();
                    Ok(())
                })),
                &mut token,
            )?;
            webview.Navigate(&HSTRING::from(BLOCKER_TEST))
        }
    }

    /// Lets the pages open once a new ad blocker is ready, or took too long.
    fn check_new_blocker(self: &Rc<Self>) {
        let done = self
            .new_blocker
            .borrow_mut()
            .take_if(|blocker| blocker.ready || blocker.added.elapsed() >= BLOCKER_LIMIT);
        let Some(blocker) = done else {
            return;
        };
        let seconds = blocker.added.elapsed().as_secs_f32();
        if blocker.ready {
            log::info!("the ad blocker was ready after {seconds:.1} seconds");
        } else {
            log::warn!("the ad blocker was not ready after {seconds:.1} seconds");
        }
        if let Some(test) = blocker.test {
            report("close the page that tests the ad blocker", unsafe {
                test.Close()
            });
        }
        self.use_filters(&blocker.extension, &blocker.filters);
        self.filters.tidy();
        self.blocker_loaded(Some(blocker.extension));
    }

    fn blocker_failed(self: &Rc<Self>, error: &windows::core::Error) {
        log::error!("could not load the ad blocker: {error}");
        self.blocker_loaded(None);
    }

    fn blocker_loaded(self: &Rc<Self>, blocker: Option<ICoreWebView2BrowserExtension>) {
        let before = self.blocker.replace(Blocker::Loaded(blocker));
        let inner = self.clone();
        self.apply_blocker(Some(Box::new(move || {
            let Blocker::Loading(waiting) = before else {
                return;
            };
            for (tab, start) in waiting {
                // The tab may have been closed in the meantime.
                if let Some(page) = inner.page(tab)
                    && let Err(error) = inner.begin(tab, &page, start)
                {
                    log::error!("could not start the page: {error}");
                }
            }
        })));
    }

    /// Turns the ad blocker on or off to match the setting, and then calls `next`.
    fn apply_blocker(&self, next: Option<Box<dyn FnOnce()>>) {
        let next = next.unwrap_or_else(|| Box::new(|| {}));
        let blocker = match &*self.blocker.borrow() {
            Blocker::Loaded(Some(blocker)) => blocker.clone(),
            _ => return next(),
        };
        let wanted = self.block_ads.get();
        unsafe {
            if flag(|value| blocker.IsEnabled(value)).is_ok_and(|enabled| enabled == wanted) {
                return next();
            }
            // Pages wait for `next`, so it has to run even when the call fails right away.
            let next = Rc::new(Cell::new(Some(next)));
            let after = next.clone();
            let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
                report("switch the ad blocker", result);
                if let Some(next) = after.take() {
                    next();
                }
                Ok(())
            }));
            if let Err(error) = blocker.Enable(wanted, &handler) {
                log::error!("could not switch the ad blocker: {error}");
                if let Some(next) = next.take() {
                    next();
                }
            }
        }
    }

    fn apply_visibility(&self, tab: TabId, page: &OpenPage) {
        let home = self.home(tab);
        let shown = home.filter(|pane| pane.shown == Some(tab));
        let visible = shown.is_some();
        let result = (|| unsafe {
            if let Some(pane) = shown {
                page.controller.SetBounds(to_rect(pane.rect))?;
            }
            page.controller.SetIsVisible(visible)?;
            save_memory(page, !visible)
        })();
        report("show or hide the page", result);
    }

    fn apply_theme(&self, page: &OpenPage) -> Result<()> {
        let scheme = if self.dark.get() {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
        } else {
            COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
        };
        unsafe {
            page.webview
                .cast::<ICoreWebView2_13>()?
                .Profile()?
                .SetPreferredColorScheme(scheme)
        }
    }

    fn close(&self, tab: TabId) {
        self.muted.borrow_mut().remove(&tab);
        self.zoom.borrow_mut().remove(&tab);
        let home = self.homes.borrow_mut().remove(&tab);
        if let Some(home) = home {
            self.change_pane(home, |pane| {
                if pane.shown == Some(tab) {
                    pane.shown = None;
                }
            });
        }
        let page = self.pages.borrow_mut().remove(&tab);
        match page {
            Some(Page::Open(page)) => report("close the page", unsafe { page.controller.Close() }),
            Some(Page::Starting(Start::Popup(popup))) => {
                report("cancel the popup", unsafe { popup.deferral.Complete() });
            }
            _ => {}
        }
    }

    fn close_all(&self) {
        let tabs: Vec<_> = self.pages.borrow().keys().copied().collect();
        for tab in tabs {
            self.close(tab);
        }
        if let Some(test) = self.new_blocker.take().and_then(|blocker| blocker.test) {
            report("close the page that tests the ad blocker", unsafe {
                test.Close()
            });
        }
        self.environment.replace(None);
    }

    fn export_from(self: &Rc<Self>, page: &OpenPage) {
        let inner = self.clone();
        let handler = GetCookiesCompletedHandler::create(Box::new(move |result, list| {
            let cookies = result
                .and_then(|()| list.map_or(Ok(Vec::new()), |list| read_cookies(&list)))
                .unwrap_or_else(|error| {
                    log::error!("could not read cookies: {error}");
                    Vec::new()
                });
            if inner.exporting.replace(false) {
                inner.send(Event::CookiesExported(cookies));
            }
            Ok(())
        }));
        let result = cookie_manager(&page.webview)
            .and_then(|manager| unsafe { manager.GetCookies(PCWSTR::null(), &handler) });
        if let Err(error) = result {
            log::error!("could not ask for cookies: {error}");
            self.exporting.set(false);
            self.send(Event::CookiesExported(Vec::new()));
        }
    }

    /// Subscribes to everything the page can tell us.
    fn listen(self: &Rc<Self>, tab: TabId, page: &OpenPage) -> Result<()> {
        let webview = &page.webview;
        let mut token = 0;
        unsafe {
            let inner = self.clone();
            webview.add_DocumentTitleChanged(
                &DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
                    if let Some(webview) = webview {
                        let title = text(|value| webview.DocumentTitle(value))?;
                        inner.send(Event::Title(tab, title));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let inner = self.clone();
            webview.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |webview, _| {
                    if let Some(webview) = webview {
                        let url = text(|value| webview.Source(value))?;
                        inner.send(Event::Url(tab, url));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let inner = self.clone();
            webview.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |webview, _| {
                    if let Some(webview) = webview {
                        inner.send(Event::History {
                            tab,
                            back: flag(|value| webview.CanGoBack(value))?,
                            forward: flag(|value| webview.CanGoForward(value))?,
                        });
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            // Pages without a background of their own expect white, or their text is hard to read. The
            // page area turns white once they have drawn something, as it would flash before that.
            let tells_when_drawn = Rc::new(Cell::new(false));
            let inner = self.clone();
            let tells = tells_when_drawn.clone();
            webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, _| {
                    tells.set(false);
                    inner.send(Event::Loading(tab, true));
                    Ok(())
                })),
                &mut token,
            )?;
            let inner = self.clone();
            webview.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, _| {
                    inner.send(Event::Reading(tab, Shown::Page));
                    Ok(())
                })),
                &mut token,
            )?;
            let inner = self.clone();
            let controller = page.controller.clone();
            let tells = tells_when_drawn.clone();
            webview.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    // Our script does not run in every page. The one that tells of an error comes after
                    // this event, and is dark by itself.
                    if !tells.get()
                        && args
                            .is_some_and(|args| flag(|value| args.IsSuccess(value)).unwrap_or(true))
                    {
                        report(
                            "lighten the page",
                            set_background(&controller, 255, 255, 255),
                        );
                    }
                    inner.send(Event::Loading(tab, false));
                    Ok(())
                })),
                &mut token,
            )?;

            let inner = self.clone();
            webview.add_ContainsFullScreenElementChanged(
                &ContainsFullScreenElementChangedEventHandler::create(Box::new(
                    move |webview, _| {
                        if let Some(webview) = webview {
                            let fullscreen =
                                flag(|value| webview.ContainsFullScreenElement(value))?;
                            inner.send(Event::Fullscreen(tab, fullscreen));
                        }
                        Ok(())
                    },
                )),
                &mut token,
            )?;

            let inner = self.clone();
            webview.add_WindowCloseRequested(
                &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                    inner.send(Event::CloseTab(tab));
                    Ok(())
                })),
                &mut token,
            )?;

            let inner = self.clone();
            webview.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    args.map_or(Ok(()), |args| inner.new_window(tab, args))
                })),
                &mut token,
            )?;

            let inner = self.clone();
            webview.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    if let Some(args) = args {
                        args.ProcessFailedKind(&mut kind)?;
                    }
                    inner.process_failed(tab, kind);
                    Ok(())
                })),
                &mut token,
            )?;

            let inner = self.clone();
            let controller = page.controller.clone();
            webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    // Pages can send messages of their own, which are not always text.
                    let message =
                        args.map(|args| text(|value| args.TryGetWebMessageAsString(value)));
                    match message {
                        Some(Ok(message)) if message == BACKGROUND_CLICK => {
                            inner.background_click.set(Some(Instant::now()));
                        }
                        Some(Ok(message)) if message == STARTED => tells_when_drawn.set(true),
                        Some(Ok(message)) if message == DRAWN => report(
                            "lighten the page",
                            set_background(&controller, 255, 255, 255),
                        ),
                        _ => {}
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            if let Ok(webview) = webview.cast::<ICoreWebView2_15>() {
                let inner = self.clone();
                webview.add_FaviconChanged(
                    &FaviconChangedEventHandler::create(Box::new(move |webview, _| {
                        webview.map_or(Ok(()), |webview| inner.read_icon(&webview))
                    })),
                    &mut token,
                )?;
            }

            if let Ok(webview) = webview.cast::<ICoreWebView2_8>() {
                let inner = self.clone();
                webview.add_IsDocumentPlayingAudioChanged(
                    &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(
                        move |webview, _| {
                            if let Some(webview) = webview {
                                let webview = webview.cast::<ICoreWebView2_8>()?;
                                let audio = flag(|value| webview.IsDocumentPlayingAudio(value))?;
                                inner.send(Event::Audio(tab, audio));
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )?;
            }

            if let Ok(webview) = webview.cast::<ICoreWebView2_4>() {
                let inner = self.clone();
                let running = Rc::new(Cell::new(0));
                webview.add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                        args.map_or(Ok(()), |args| {
                            inner.watch_download(tab, &args.DownloadOperation()?, &running)
                        })
                    })),
                    &mut token,
                )?;
            }

            let inner = self.clone();
            page.controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let shortcut = shortcut(&args)?;
                    // Pages use Escape too, so they get it as well.
                    if shortcut == Some(Shortcut::CloseReading) {
                        inner.send(Event::Shortcut {
                            tab: Some(tab),
                            shortcut: Shortcut::CloseReading,
                        });
                    } else if let Some(shortcut) = shortcut
                        // A page with its own search gets the first go at this one.
                        && shortcut != Shortcut::Find
                    {
                        args.SetHandled(true)?;
                        log::debug!("{shortcut:?} in tab {tab}");
                        inner.send(Event::Shortcut {
                            tab: Some(tab),
                            shortcut,
                        });
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            // Only the user causes this: the wheel, a touchpad, or the keys for plus and minus.
            let inner = self.clone();
            page.controller.add_ZoomFactorChanged(
                &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                    if let Some(controller) = controller {
                        let mut factor = 1.0;
                        controller.ZoomFactor(&mut factor)?;
                        let percent = (factor * 100.0).round() as u16;
                        log::debug!("the user zooms tab {tab} to {percent}%");
                        inner.send(Event::Zoom(tab, percent));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            let inner = self.clone();
            page.controller.add_GotFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    log::debug!("tab {tab} has the focus");
                    inner.send(Event::PageFocused(Some(tab)));
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }

    /// Counts a download as running until it is done, fails, or is paused.
    fn watch_download(
        self: &Rc<Self>,
        tab: TabId,
        download: &ICoreWebView2DownloadOperation,
        running: &Rc<Cell<u32>>,
    ) -> Result<()> {
        let inner = self.clone();
        let running = running.clone();
        let counted = Cell::new(true);
        running.set(running.get() + 1);
        self.send(Event::Downloading(tab, true));
        let mut token = 0;
        unsafe {
            download.add_StateChanged(
                &StateChangedEventHandler::create(Box::new(move |download, _| {
                    let Some(download) = download else {
                        return Ok(());
                    };
                    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                    download.State(&mut state)?;
                    let runs = state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                    if counted.replace(runs) != runs {
                        let count = running.get();
                        running.set(if runs { count + 1 } else { count - 1 });
                        inner.send(Event::Downloading(tab, running.get() > 0));
                    }
                    Ok(())
                })),
                &mut token,
            )
        }
    }

    fn read_icon(self: &Rc<Self>, webview: &ICoreWebView2) -> Result<()> {
        let webview = webview.cast::<ICoreWebView2_15>()?;
        // Without an address, WebView2 would hand over a grey globe.
        let icon = text(|value| unsafe { webview.FaviconUri(value) })?;
        let url = text(|value| unsafe { webview.Source(value) })?;
        log::debug!("the icon of {url} is {icon:?}");
        if icon.is_empty() {
            return Ok(());
        }
        let inner = self.clone();
        let handler = GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
            match result.and_then(|()| stream.map_or(Ok(Vec::new()), |stream| read_all(&stream))) {
                Ok(png) if !png.is_empty() => inner.send(Event::Icon { url, png }),
                Ok(_) => log::debug!("the icon of {url} is not there"),
                Err(error) => log::warn!("could not get a site icon: {error}"),
            }
            Ok(())
        }));
        unsafe { webview.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &handler) }
    }

    fn new_window(
        &self,
        opener: TabId,
        args: ICoreWebView2NewWindowRequestedEventArgs,
    ) -> Result<()> {
        unsafe {
            // Pages may only open tabs in answer to a click.
            if !flag(|value| args.IsUserInitiated(value))? {
                return args.SetHandled(true);
            }
            let deferral = args.GetDeferral()?;
            let token = self.next_popup.get();
            self.next_popup.set(token + 1);
            self.popups
                .borrow_mut()
                .insert(token, Popup { args, deferral });
            let clicked = self.background_click.take();
            self.send(Event::Popup {
                token,
                opener: Some(opener),
                background: clicked.is_some_and(|time| time.elapsed() < CLICK_TIME),
            });
        }
        Ok(())
    }

    fn process_failed(&self, tab: TabId, kind: COREWEBVIEW2_PROCESS_FAILED_KIND) {
        log::error!("a WebView2 process failed: {kind:?}");
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                // Every page is gone. Forget them all, and start WebView2 again on demand.
                let tabs: Vec<_> = self
                    .pages
                    .borrow_mut()
                    .drain()
                    .map(|(tab, _)| tab)
                    .collect();
                self.environment.replace(None);
                self.blocker.replace(Blocker::NotLoaded);
                self.new_blocker.replace(None);
                for tab in tabs {
                    self.send(Event::Crashed(tab));
                }
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                self.close(tab);
                self.send(Event::Crashed(tab));
            }
            // WebView2 restarts its other processes by itself.
            _ => {}
        }
    }
}

/// WebView2's find bar is a window of its own. When it closes, it only becomes invisible, and goes on
/// getting every key that is pressed. This gives the keyboard back to the page.
unsafe extern "system" fn window_hidden(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hidden: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let Some(engine) = ENGINE.with_borrow(Weak::upgrade) else {
        return;
    };
    unsafe {
        if object != OBJID_WINDOW.0
            || hidden != GetForegroundWindow()
            || IsWindowVisible(hidden).as_bool()
        {
            return;
        }
        let owner = GetAncestor(hidden, GA_ROOTOWNER);
        let pane = engine
            .panes
            .borrow()
            .values()
            .find(|pane| pane.handle == owner)
            .copied();
        let Some(pane) = pane else {
            return;
        };
        let taken = SetForegroundWindow(pane.handle).as_bool();
        log::debug!("the find bar kept the keyboard, taken back: {taken}");
        if let Some(page) = pane.shown.and_then(|tab| engine.page(tab)) {
            report(
                "focus the page",
                page.controller
                    .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC),
            );
        }
    }
}

/// WebView2 runs an ad blocker with the lowest priority there is, because it has no page to show. On
/// a busy PC it would never get ready that way. Its process ends by itself once it has nothing to do.
fn hurry_blocker(environment: &ICoreWebView2Environment) -> Result<()> {
    unsafe {
        let processes = environment
            .cast::<ICoreWebView2Environment8>()?
            .GetProcessInfos()?;
        let mut count = 0;
        processes.Count(&mut count)?;
        for index in 0..count {
            let info = processes.GetValueAtIndex(index)?;
            let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
            info.Kind(&mut kind)?;
            if kind != COREWEBVIEW2_PROCESS_KIND_RENDERER {
                continue;
            }
            let mut id = 0;
            info.ProcessId(&mut id)?;
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
            // It may have ended in the meantime.
            let Ok(process) = OpenProcess(access, false, id as u32) else {
                continue;
            };
            let process = Owned::new(process);
            if GetPriorityClass(*process) == IDLE_PRIORITY_CLASS.0 {
                SetPriorityClass(*process, NORMAL_PRIORITY_CLASS)?;
            }
        }
    }
    Ok(())
}

fn profile(page: &OpenPage) -> Result<ICoreWebView2Profile7> {
    unsafe { page.webview.cast::<ICoreWebView2_13>()?.Profile()?.cast() }
}

/// The copy of the ad blocker with this `id`, and the other copies. The list also names the extensions
/// that WebView2 itself is made with, such as its PDF viewer.
fn find_blockers(
    list: &ICoreWebView2BrowserExtensionList,
    id: Option<&str>,
) -> Result<(
    Option<ICoreWebView2BrowserExtension>,
    Vec<ICoreWebView2BrowserExtension>,
)> {
    let (mut used, mut others) = (None, Vec::new());
    let mut count = 0;
    unsafe { list.Count(&mut count)? };
    for index in 0..count {
        let extension = unsafe { list.GetValueAtIndex(index)? };
        if text(|value| unsafe { extension.Name(value) })? != BLOCKER_NAME {
            continue;
        }
        if id == Some(text(|value| unsafe { extension.Id(value) })?.as_str()) {
            used = Some(extension);
        } else {
            others.push(extension);
        }
    }
    Ok((used, others))
}

fn add_blocker(
    profile: &ICoreWebView2Profile7,
    filters: Filters,
    done: impl FnOnce(Filters, Result<ICoreWebView2BrowserExtension>) + 'static,
) {
    let folder = HSTRING::from(filters.folder.as_path());
    // Pages can wait for `done`, so it has to run even when the call fails right away.
    let done = Rc::new(Cell::new(Some((done, filters))));
    let after = done.clone();
    let handler =
        ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, extension| {
            if let Some((done, filters)) = after.take() {
                let missing = windows::core::Error::empty;
                done(filters, result.and_then(|()| extension.ok_or_else(missing)));
            }
            Ok(())
        }));
    if let Err(error) = unsafe { profile.AddBrowserExtension(&folder, &handler) }
        && let Some((done, filters)) = done.take()
    {
        done(filters, Err(error));
    }
}

/// Removes copies of the ad blocker one by one, and then calls `done`.
fn remove_blockers(
    mut blockers: Vec<ICoreWebView2BrowserExtension>,
    done: impl FnOnce() + 'static,
) {
    let Some(blocker) = blockers.pop() else {
        return done();
    };
    let next: Box<dyn FnOnce()> = Box::new(move || remove_blockers(blockers, done));
    let next = Rc::new(Cell::new(Some(next)));
    let after = next.clone();
    let handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
        report("remove the old ad blocker", result);
        if let Some(next) = after.take() {
            next();
        }
        Ok(())
    }));
    if let Err(error) = unsafe { blocker.Remove(&handler) } {
        log::error!("could not remove the old ad blocker: {error}");
        if let Some(next) = next.take() {
            next();
        }
    }
}

fn shortcut(args: &ICoreWebView2AcceleratorKeyPressedEventArgs) -> Result<Option<Shortcut>> {
    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
    let mut key = 0;
    unsafe {
        args.KeyEventKind(&mut kind)?;
        args.VirtualKey(&mut key)?;
    }
    if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
        && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
    {
        return Ok(None);
    }
    let name = match VIRTUAL_KEY(key as u16) {
        VK_TAB => "Tab".to_owned(),
        VK_F5 => "F5".to_owned(),
        VK_F9 => "F9".to_owned(),
        VK_F11 => "F11".to_owned(),
        VK_ESCAPE => "Escape".to_owned(),
        VK_LEFT => "Left".to_owned(),
        VK_RIGHT => "Right".to_owned(),
        VK_OEM_COMMA => ",".to_owned(),
        VK_NUMPAD0 => "0".to_owned(),
        // Letters and digits have the same codes as in ASCII.
        VIRTUAL_KEY(code @ (0x30..=0x39 | 0x41..=0x5a)) => char::from(code as u8).to_string(),
        _ => return Ok(None),
    };
    if name == "Escape" {
        return Ok(Some(Shortcut::CloseReading));
    }
    let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
    let (ctrl, shift, alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
    if ctrl && shift && !alt && shift_types_plus(key, unsafe { GetKeyboardLayout(0) }) {
        return Ok(Some(Shortcut::ZoomIn));
    }
    Ok(Shortcut::from_key(&name, ctrl, shift, alt))
}

/// Whether a key types a plus with Shift, as the 4 does on a Turkish keyboard. WebView2 only knows
/// the keys that are for plus on most keyboards.
fn shift_types_plus(key: u32, layout: HKL) -> bool {
    let mut held = [0; 256];
    held[usize::from(VK_SHIFT.0)] = 0x80;
    let mut typed = [0; 4];
    // Leaves an accent alone that waits for its letter.
    const KEEP_STATE: u32 = 4;
    let count = unsafe { ToUnicodeEx(key, 0, &held, &mut typed, KEEP_STATE, Some(layout)) };
    count == 1 && typed[0] == u16::from(b'+')
}

/// Lets WebView2 drop what a page can do without, and move the rest out of memory until it is needed.
fn save_memory(page: &OpenPage, save: bool) -> Result<()> {
    // Older WebView2 versions do not have this.
    let Ok(webview) = page.webview.cast::<ICoreWebView2_19>() else {
        return Ok(());
    };
    unsafe {
        webview.SetMemoryUsageTargetLevel(if save {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        })
    }
}

fn set_muted(page: &OpenPage, muted: bool) -> Result<()> {
    unsafe { page.webview.cast::<ICoreWebView2_8>()?.SetIsMuted(muted) }
}

/// Tells pages that the user prefers no animations. WebView2 has no setting for it.
fn reduce_motion(page: &OpenPage, reduce: bool) -> Result<()> {
    let value = if reduce { "reduce" } else { "" };
    let media =
        format!(r#"{{"features":[{{"name":"prefers-reduced-motion","value":"{value}"}}]}}"#);
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| result));
    unsafe {
        page.webview.CallDevToolsProtocolMethod(
            w!("Emulation.setEmulatedMedia"),
            &HSTRING::from(media),
            &handler,
        )
    }
}

/// WebView2 goes back to this size whenever a page loads.
fn set_zoom(page: &OpenPage, percent: u16) -> Result<()> {
    unsafe { page.controller.SetZoomFactor(f64::from(percent) / 100.0) }
}

fn set_background(
    controller: &ICoreWebView2Controller,
    red: u8,
    green: u8,
    blue: u8,
) -> Result<()> {
    let color = COREWEBVIEW2_COLOR {
        A: 255,
        R: red,
        G: green,
        B: blue,
    };
    unsafe {
        controller
            .cast::<ICoreWebView2Controller2>()?
            .SetDefaultBackgroundColor(color)
    }
}

fn cookie_manager(webview: &ICoreWebView2) -> Result<ICoreWebView2CookieManager> {
    unsafe { webview.cast::<ICoreWebView2_2>()?.CookieManager() }
}

fn add_cookie(webview: &ICoreWebView2, cookie: &Cookie) -> Result<()> {
    unsafe {
        let manager = cookie_manager(webview)?;
        let entry = manager.CreateCookie(
            &HSTRING::from(&cookie.name),
            &HSTRING::from(&cookie.value),
            &HSTRING::from(&cookie.domain),
            &HSTRING::from(&cookie.path),
        )?;
        entry.SetIsSecure(cookie.secure)?;
        entry.SetIsHttpOnly(cookie.http_only)?;
        if let Some(same_site) = cookie.same_site {
            entry.SetSameSite(match same_site {
                SameSite::None => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
                SameSite::Lax => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
                SameSite::Strict => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
            })?;
        }
        if let Some(expires) = cookie.expires {
            entry.SetExpires(expires)?;
        }
        manager.AddOrUpdateCookie(&entry)
    }
}

fn read_cookies(list: &ICoreWebView2CookieList) -> Result<Vec<Cookie>> {
    let mut cookies = Vec::new();
    unsafe {
        let mut count = 0;
        list.Count(&mut count)?;
        for index in 0..count {
            let entry = list.GetValueAtIndex(index)?;
            let mut same_site = COREWEBVIEW2_COOKIE_SAME_SITE_KIND::default();
            entry.SameSite(&mut same_site)?;
            let mut expires = 0.0;
            entry.Expires(&mut expires)?;
            let session = flag(|value| entry.IsSession(value))?;
            cookies.push(Cookie {
                name: text(|value| entry.Name(value))?,
                value: text(|value| entry.Value(value))?,
                domain: text(|value| entry.Domain(value))?,
                path: text(|value| entry.Path(value))?,
                secure: flag(|value| entry.IsSecure(value))?,
                http_only: flag(|value| entry.IsHttpOnly(value))?,
                same_site: Some(match same_site {
                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE => SameSite::None,
                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT => SameSite::Strict,
                    _ => SameSite::Lax,
                }),
                expires: (!session).then_some(expires),
            });
        }
    }
    Ok(cookies)
}

/// Reads a string that WebView2 allocates for us.
fn text(read: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(take_pwstr(value))
}

fn read_all(stream: &IStream) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    while bytes.len() < ICON_LIMIT {
        let mut count = 0;
        unsafe {
            stream
                .Read(
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    Some(&mut count),
                )
                .ok()?;
        }
        if count == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(&buffer[..count as usize]);
    }
    Ok(Vec::new())
}

fn flag(read: impl FnOnce(*mut BOOL) -> Result<()>) -> Result<bool> {
    let mut value = BOOL::default();
    read(&mut value)?;
    Ok(value.as_bool())
}

fn to_rect(rect: PageRect) -> RECT {
    RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    }
}

fn report(what: &str, result: Result<()>) {
    if let Err(error) = result {
        log::error!("could not {what}: {error}");
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::{LoadKeyboardLayoutW, UnloadKeyboardLayout};

    use super::*;

    #[test]
    fn finds_the_plus_of_each_keyboard() {
        for (layout, plus, other) in [
            (w!("0000041f"), '4', '1'), // Turkish Q
            (w!("00000807"), '1', '4'), // Swiss German
        ] {
            unsafe {
                let layout = LoadKeyboardLayoutW(layout, Default::default()).unwrap();
                assert!(shift_types_plus(plus as u32, layout));
                assert!(!shift_types_plus(other as u32, layout));
                let _ = UnloadKeyboardLayout(layout);
            }
        }
    }
}
