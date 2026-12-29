//! The window and the browser's state. Everything here is shared by both engines.

use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::ViewportId;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::app_icon::AppIcon;
use crate::cookies::{self, Cookie};
use crate::engine::{
    Engine, EngineKind, Event, NewPainter, PageRect, Painter, Parts, Shortcut, TabId, Waker,
};
use crate::favicons::Favicons;
use crate::filters::FilterUpdater;
use crate::history::History;
use crate::launch::{self, Args};
use crate::platform::MenuItem;
use crate::reading::{self, Command, Shown};
use crate::store::{
    Bookmark, SavedWindow, SavedWindows, Session, Settings, Store, Theme, WindowPlace,
};
use crate::tabs::Tabs;
use crate::theme::{self, Palette};
use crate::ui::{self, Action, Editing, View};
use crate::update::{self, Installer, Status, Updater, Version};
use crate::welcome::Welcome;
use crate::zoom::{self, Zoom};
use crate::{import, omnibox, platform};

const SAVE_DELAY: Duration = Duration::from_secs(3);
const COOKIE_EXPORT_LIMIT: Duration = Duration::from_secs(5);
/// Between two drawings of the window. Plenty for hovering and typing, and it saves work.
const FRAME: Duration = Duration::from_millis(16);
/// The least time between two drawings, however fast the screen is.
const SHORTEST_FRAME: Duration = Duration::from_millis(2);
const MEMORY_REFRESH: Duration = Duration::from_secs(2);
/// How often to compare the memory in use with the limit.
const MEMORY_CHECK: Duration = Duration::from_secs(30);
/// How long to wait for the memory of a tab that was put to sleep before looking again.
const MEMORY_FREED: Duration = Duration::from_secs(2);
/// A page gives memory back once its window was not used for this long.
const REST: Duration = Duration::from_secs(3 * 60);
/// The same while another program is in front.
const REST_BEHIND: Duration = Duration::from_secs(60);
/// How often to look whether a window is still in use.
const USE_CHECK: Duration = Duration::from_secs(30);
/// The same for a window in front whose page rests, as nothing else tells when it is used again.
const REST_CHECK: Duration = Duration::from_secs(1);
const USE_ROUNDING: Duration = Duration::from_millis(200);
/// The memory limit leaves a tab alone for this long, as people often go right back.
const MEMORY_GRACE: Duration = Duration::from_secs(60);
/// When to look for updates: soon, but not while the first pages load, and then now and again.
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(30);
const UPDATE_CHECK: Duration = Duration::from_secs(6 * 60 * 60);
/// How long to wait for the other engine's program to finish when it hands over.
const HANDOVER_WAIT_MS: u32 = 15_000;

/// Creates the engine and the painter once the window exists.
pub type MakeParts =
    Box<dyn FnOnce(&ActiveEventLoop, Rc<Window>, Waker, &Store) -> Result<Parts, String>>;

/// Runs the browser until the user closes it or switches engine.
pub fn run(kind: EngineKind, make: MakeParts) {
    let args = Args::parse(std::env::args().skip(1));
    let store = match Store::open() {
        Ok(store) => store,
        Err(error) => {
            platform::alert(&format!(
                "RustySearch cannot open its data folder.\n\n{error}"
            ));
            return;
        }
    };

    // Opening now would get in the way of the installer, so let it open RustySearch when it is done.
    if !args.installed && platform::is_installing() {
        if let Err(error) = update::open_after_installing(&store) {
            log::error!("could not ask the installer to open RustySearch: {error}");
        }
        return;
    }

    // Started directly, but the user prefers the other engine: let that program run instead.
    let wanted = store.settings().default_engine;
    if args.engine.is_none() && wanted != kind && launch::program(wanted).is_some() {
        match launch::start(wanted, &args) {
            Ok(()) => return,
            Err(error) => log::error!("could not start {}: {error}", wanted.name()),
        }
    }

    let wait = if args.switched { HANDOVER_WAIT_MS } else { 0 };
    let Some(instance) = platform::claim_instance(wait) else {
        platform::show_running_instance(args.url.as_deref());
        return;
    };
    if !args.switched
        && args.url.is_none()
        && store.settings().auto_update
        && let Some(installer) = update::waiting(&store)
    {
        match installer.start(false) {
            Ok(()) => return,
            Err(error) => log::error!("could not start the update: {error}"),
        }
    }

    let event_loop = EventLoop::new().expect("the event loop starts once");
    let waker = Waker::new(event_loop.create_proxy());
    let mut app = App {
        kind,
        store,
        args,
        waker,
        make: Some(make),
        browser: None,
        next: None,
        install: None,
    };
    if let Err(error) = event_loop.run_app(&mut app) {
        log::error!("event loop failed: {error}");
    }

    // The engine has to be gone before the other one starts, so that both never run at once.
    let next = app.next;
    let install = app.install.take();
    drop(app);
    platform::finish_shortcuts();
    instance.release();
    if let Some(installer) = install
        && let Err(error) = installer.start(true)
    {
        log::error!("could not start the update: {error}");
    }
    if let Some(next) = next {
        let args = Args {
            switched: true,
            ..Args::default()
        };
        if let Err(error) = launch::start(next, &args) {
            platform::alert(&format!("Could not start {}.\n\n{error}", next.name()));
        }
    }
}

struct App {
    kind: EngineKind,
    store: Store,
    args: Args,
    waker: Waker,
    make: Option<MakeParts>,
    browser: Option<Browser>,
    /// The engine to start after this program ends.
    next: Option<EngineKind>,
    /// The update to install after this program ends, if the user asked for that.
    install: Option<Installer>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Some(make) = self.make.take() else {
            return;
        };
        match Browser::new(event_loop, self, make) {
            Ok(browser) => self.browser = Some(browser),
            Err(error) => {
                platform::alert(&format!("{} could not start.\n\n{error}", self.kind.name()));
                // A Servo problem must not lock the user out of the browser.
                if self.kind == EngineKind::Servo && launch::program(EngineKind::WebView2).is_some()
                {
                    self.next = Some(EngineKind::WebView2);
                }
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        if let Some(browser) = &mut self.browser {
            browser.poll_engine();
            browser.settle(event_loop);
            self.leave_if_done(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(browser) = &mut self.browser {
            browser.window_event(id, event);
            browser.poll_engine();
            browser.settle(event_loop);
            self.leave_if_done(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(browser) = &mut self.browser {
            let now = Instant::now();
            browser.run_timers(now);
            browser.settle(event_loop);
            event_loop.set_control_flow(match browser.next_timer(now) {
                Some(time) => ControlFlow::WaitUntil(time),
                None => ControlFlow::Wait,
            });
            self.leave_if_done(event_loop);
        }
    }
}

impl App {
    fn leave_if_done(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(browser) = &self.browser
            && let Some(leaving) = &browser.shared.leaving
            && leaving.ready
        {
            self.next = leaving.switch_to;
            self.install = browser.shared.install.clone();
            event_loop.exit();
        }
    }
}

/// The browser is on its way out, and may still be waiting for cookies.
struct Leaving {
    /// Set when the user switched engine. Not set when they closed the window.
    switch_to: Option<EngineKind>,
    message: String,
    deadline: Instant,
    ready: bool,
}

/// Something for the whole browser to do, as one window alone cannot.
enum Ask {
    /// The user closes this window.
    Close(WindowId),
    /// Close every window, and start this engine if there is one.
    Leave(Option<EngineKind>),
    /// Give a tab a window of its own. The mouse holds it at this part of its width and height, unless
    /// the user picked this in the menu.
    PullOut {
        from: WindowId,
        tab: TabId,
        grip: Option<egui::Vec2>,
    },
    /// The user let go of a window that they moved by its only tab.
    Dropped(WindowId),
    /// Show the site of this address in this size, in percent.
    Zoom(String, u16),
    /// The settings changed. These are the ones from before.
    Restyle(Box<Settings>),
    /// Another window may show something that changed.
    Redraw,
    TidyFavicons,
}

/// What all windows have in common.
struct Shared {
    // Dropped first, as it uses the windows.
    engine: Box<dyn Engine>,
    /// Not set if there can only be one window.
    new_painter: Option<NewPainter>,
    kind: EngineKind,
    store: Store,
    settings: Settings,
    bookmarks: Vec<Bookmark>,
    history: History,
    zoom: Zoom,

    leaving: Option<Leaving>,
    /// Not set in a copy that was not installed.
    updater: Option<Updater>,
    update: Option<Status>,
    filter_updater: Option<FilterUpdater>,
    /// The version of the ad filters, once the engine has told it.
    filters: Option<Version>,
    /// Whether the engine is moving back to older ones.
    filters_go_back: bool,
    /// The update to install once this is closed, which takes a click on its button.
    install: Option<Installer>,
    update_check_at: Option<Instant>,
    memory_check_at: Instant,
    /// Whether another browser opens the links of other apps.
    other_is_default: bool,
    other_installed: bool,
    save_at: Option<Instant>,

    /// How many windows there are.
    windows: usize,
    /// Done as soon as the current event is.
    asks: Vec<Ask>,
}

struct Browser {
    // Dropped in this order.
    shared: Shared,
    /// Never empty.
    windows: Vec<BrowserWindow>,
    /// The window that was used last.
    front: WindowId,
}

struct BrowserWindow {
    // Dropped before the window it draws in.
    painter: Box<dyn Painter>,
    egui_state: egui_winit::State,
    window: Rc<Window>,

    favicons: Favicons,
    tabs: Tabs,
    editing: Editing,

    settings_open: bool,
    /// The tab whose menu was asked for.
    tab_menu: Option<TabId>,
    page_fullscreen: bool,
    minimized: bool,
    notice: Option<String>,

    east_asian_font: bool,
    title: String,
    modifiers: ModifiersState,
    cursor: PhysicalPosition<f64>,
    /// A mouse button went down on the interface, which then gets the mouse until it is let go.
    interface_pressed: bool,
    /// The window moves with the mouse, which holds it by its only tab.
    carried: bool,
    /// The user clicked the interface or left a text field, so the page may need the keyboard back.
    focus_return: bool,
    page_rect: PageRect,
    shown: Option<TabId>,
    /// When somebody last used this window, as far as we know.
    used_at: Instant,
    use_check_at: Instant,
    /// Whether the shown page gave memory back.
    resting: bool,

    drawn_at: Instant,
    /// How long that took.
    drawing: Duration,
    /// How long the screen shows one picture. Read again whenever the interface is pressed, as the
    /// window can be on another screen by then.
    screen_frame: Duration,
    repaint_at: Option<Instant>,
    memory: Option<u64>,
    memory_at: Instant,
}

impl Browser {
    fn new(event_loop: &ActiveEventLoop, app: &App, make: MakeParts) -> Result<Self, String> {
        let store = app.store.clone();
        let settings = store.settings();
        let place = store.window();
        let window = create_window(event_loop, &settings, place)?;
        // An update makes the shortcuts anew, without an icon of their own. Windows then goes on showing
        // the picture it once kept for the program, which can be one of an older version.
        set_shortcut_icon(settings.app_icon);
        platform::listen_for_links(app.waker.clone());

        let Parts {
            mut engine,
            painter,
            new_painter,
        } = make(event_loop, window.clone(), app.waker.clone(), &store)?;
        engine.set_dark(settings.theme == Theme::Dark);
        engine.set_block_ads(settings.block_ads);
        engine.set_reduce_motion(settings.low_end);
        engine.import_cookies(cookies::take(&store, app.kind));

        // A switch always brings the tabs along, whatever the setting says.
        let all = settings.restore_tabs || app.args.switched || app.args.tabs;
        let saved = saved_windows(store.session(), all, new_painter.is_some());
        let mut tabs = Tabs::restore(saved.first);
        if !all && !tabs.active().is_blank() {
            // Pinned tabs come back all the same, behind a new one.
            tabs.open(String::new(), true);
        }
        if let Some(url) = app
            .args
            .url
            .as_deref()
            .and_then(|url| omnibox::resolve(url, settings.search))
        {
            if tabs.active().is_blank() {
                tabs.active_mut().url = url;
            } else {
                tabs.open(url, true);
            }
        }

        let updater = Updater::new(&store, app.waker.clone());
        let filter_updater = (app.kind == EngineKind::WebView2)
            .then(|| FilterUpdater::new(&store, app.waker.clone()))
            .flatten();
        let can_update = updater.is_some() || filter_updater.is_some();
        let update_check_at =
            (can_update && settings.auto_update).then(|| Instant::now() + FIRST_UPDATE_CHECK);
        let mut shared = Shared {
            engine,
            new_painter,
            kind: app.kind,
            bookmarks: store.bookmarks(),
            history: store.history(),
            zoom: store.zoom(),
            store,
            settings,
            leaving: None,
            update: None,
            filter_updater,
            filters: None,
            filters_go_back: false,
            install: None,
            update_check_at,
            memory_check_at: Instant::now(),
            other_is_default: false,
            updater,
            other_installed: launch::program(app.kind.other()).is_some(),
            save_at: None,
            windows: 1,
            asks: Vec::new(),
        };
        shared.check_default_browser();
        let mut first = BrowserWindow::new(window, painter, &shared, tabs);
        // A sleeping tab has no page that could tell its icon.
        let others = saved.others.iter().flat_map(|other| &other.session.tabs);
        let asleep = first.tabs.iter().map(|tab| tab.url.as_str());
        let asleep = asleep.chain(others.map(|tab| tab.url.as_str()));
        first.favicons.fetch(asleep, app.waker.clone());
        // Opening a link or switching engine has a page to show, so the setup waits.
        if !shared.settings.welcomed && !app.args.switched && app.args.url.is_none() {
            first.editing.welcome = Some(Welcome::new(import::find_installed()));
        }

        let mut browser = Self {
            front: first.id(),
            windows: vec![first],
            shared,
        };
        browser.windows[0].open(&mut browser.shared, place);
        for other in saved.others {
            let tabs = Tabs::restore(other.session.clone());
            match browser.new_window(event_loop, tabs, other.place) {
                Ok(mut window) => {
                    window.open(&mut browser.shared, other.place);
                    browser.windows.push(window);
                }
                Err(error) => {
                    log::error!("could not open another window: {error}");
                    for tab in other.session.tabs {
                        browser.windows[0].tabs.open(tab.url, false);
                    }
                }
            }
        }
        if browser.windows.len() > 1 {
            browser.windows[0].window.focus_window();
        }
        Ok(browser)
    }

    /// Makes one more window, which is not shown yet.
    fn new_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        tabs: Tabs,
        place: Option<WindowPlace>,
    ) -> Result<BrowserWindow, String> {
        let new_painter = self.shared.new_painter.as_ref();
        let new_painter = new_painter.ok_or("this engine has only one window")?;
        let window = create_window(event_loop, &self.shared.settings, place)?;
        let painter = new_painter(window.clone())?;
        self.shared.engine.add_window(&window);
        self.shared.windows += 1;
        Ok(BrowserWindow::new(window, painter, &self.shared, tabs))
    }

    fn position(&self, window: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.id() == window)
    }

    fn front(&mut self) -> (&mut BrowserWindow, &mut Shared) {
        let index = self.position(self.front).unwrap_or(0);
        (&mut self.windows[index], &mut self.shared)
    }

    fn window_event(&mut self, id: WindowId, event: WindowEvent) {
        if let WindowEvent::Focused(true) | WindowEvent::MouseInput { .. } = event {
            self.front = id;
        }
        // The user may be back from choosing the default browser in Windows Settings.
        if event == WindowEvent::Focused(true) && self.shared.warns_about_default() {
            self.shared.check_default_browser();
            if !self.shared.warns_about_default() {
                self.redraw();
            }
        }
        // The last events of a window can arrive after it closed.
        if let Some(index) = self.position(id) {
            self.windows[index].window_event(&mut self.shared, event);
        }
    }

    fn poll_engine(&mut self) {
        for event in self.shared.engine.poll() {
            let window = event.tab().and_then(|tab| {
                self.windows
                    .iter()
                    .position(|window| window.tabs.iter().any(|other| other.id == tab))
            });
            match event {
                Event::CookiesExported(cookies) => self.shared.finish_leaving(cookies),
                Event::Filters(version) => {
                    self.shared.filters = Some(version);
                    self.shared.filters_go_back = false;
                    self.redraw();
                }
                Event::Icon { url, png } => {
                    // The list of open tabs is on disk as well. Closing RustySearch deletes the icons
                    // that nothing needs any more.
                    let (first, others) = self.windows.split_first_mut().expect("never empty");
                    let context = first.egui_state.egui_ctx();
                    first.favicons.set(context, &url, &png);
                    for other in others {
                        other.favicons.forget(&url);
                    }
                    self.redraw();
                }
                event => {
                    let window = window
                        .or_else(|| self.position(self.front))
                        .unwrap_or_default();
                    let window = &mut self.windows[window];
                    if let Event::Shortcut { .. } | Event::PageFocused(_) = event {
                        self.front = window.id();
                    }
                    window.engine_event(&mut self.shared, event);
                    window.window.request_redraw();
                }
            }
        }
        for link in platform::take_links() {
            let (window, shared) = self.front();
            window.open_link(shared, &link);
        }
        let (first, others) = self.windows.split_first_mut().expect("never empty");
        if first.favicons.receive(first.egui_state.egui_ctx()) {
            for other in others {
                other.favicons.forget_missing();
            }
            self.redraw();
        }
        let update = self.shared.updater.as_ref().map(Updater::status);
        if update != self.shared.update {
            self.shared.update = update;
            self.redraw();
        }
        let filters = self.shared.filter_updater.as_ref();
        if filters.is_some_and(FilterUpdater::take_done) {
            self.shared.engine.update_filters();
        }
    }

    fn redraw(&self) {
        for window in &self.windows {
            window.window.request_redraw();
        }
    }

    /// Does what the windows asked for.
    fn settle(&mut self, event_loop: &ActiveEventLoop) {
        while !self.shared.asks.is_empty() {
            for ask in std::mem::take(&mut self.shared.asks) {
                match ask {
                    Ask::Close(_) if self.windows.len() == 1 => self.leave(None),
                    Ask::Close(window) => self.close_window(window),
                    Ask::Leave(switch_to) => self.leave(switch_to),
                    Ask::PullOut { from, tab, grip } => self.pull_out(event_loop, from, tab, grip),
                    Ask::Dropped(window) => self.dropped(window),
                    Ask::Zoom(url, percent) => {
                        for window in &self.windows {
                            window.zoom_site(&mut self.shared, &url, percent);
                        }
                    }
                    Ask::Restyle(before) => {
                        for window in &self.windows {
                            window.restyle(&mut self.shared, &before);
                        }
                    }
                    Ask::Redraw => self.redraw(),
                    Ask::TidyFavicons => self.tidy_favicons(),
                }
            }
        }
    }

    /// Closes one of several windows.
    fn close_window(&mut self, id: WindowId) {
        if self.shared.leaving.is_some() {
            return;
        }
        let Some(index) = self.position(id) else {
            return;
        };
        let window = self.windows.remove(index);
        self.shared.windows = self.windows.len();
        for tab in window.tabs.iter().filter(|tab| tab.awake) {
            self.shared.engine.close(tab.id);
        }
        self.shared.engine.remove_window(id);
        let mut tabs = window.tabs;
        let awake: Vec<TabId> = tabs
            .iter()
            .filter(|tab| tab.awake)
            .map(|tab| tab.id)
            .collect();
        for tab in awake {
            put_down(&mut tabs, tab);
        }
        let (heir, shared) = self.front();
        heir.tabs.inherit(tabs);
        heir.window.request_redraw();
        shared.save_soon();
    }

    /// Gives a tab a window of its own. If the mouse holds the tab, the window goes along with it.
    fn pull_out(
        &mut self,
        event_loop: &ActiveEventLoop,
        from: WindowId,
        id: TabId,
        grip: Option<egui::Vec2>,
    ) {
        let Some(source) = self.position(from) else {
            return;
        };
        if self.shared.leaving.is_some() {
            return;
        }
        let window = &mut self.windows[source];
        if window.tabs.iter().count() == 1 {
            if grip.is_some() {
                window.carry();
            }
            return;
        }
        window.let_go();
        // The same size as the window it comes from, and a little further down.
        let place = platform::window_place(&window.window).map(|place| WindowPlace {
            left: place.left + 40,
            top: place.top + 40,
            right: place.right + 40,
            bottom: place.bottom + 40,
            maximized: false,
        });
        let mut new = match self.new_window(event_loop, Tabs::restore(Session::default()), place) {
            Ok(new) => new,
            Err(error) => {
                log::error!("could not open another window: {error}");
                self.windows[source].notice = Some("Could not open another window.".into());
                return;
            }
        };
        let window = &mut self.windows[source];
        let Some(tab) = window.tabs.take(id) else {
            return;
        };
        self.shared.engine.move_tab(id, new.id());
        if window.shown == Some(id) {
            window.shown = None;
        }
        window.show_active_page(&mut self.shared);

        let title = tab.title.clone();
        new.tabs = Tabs::of(tab);
        new.need_font_for(&title);
        let point = grip.map(|grip| ui::held_at(self.shared.settings.vertical_tabs, grip));
        if let Some(point) = point {
            new.move_under_pointer(point);
        }
        new.open(&mut self.shared, None);
        self.front = new.id();
        // Someone quick has let go by now.
        if let Some(point) = point
            && platform::mouse_held()
        {
            // The mouse went on while the window was drawn.
            new.move_under_pointer(point);
            new.carry();
        }
        self.windows.push(new);
        self.shared.save_soon();
    }

    /// Puts the tabs of a window that was dropped on the tabs of another one there.
    fn dropped(&mut self, id: WindowId) {
        if let Some(from) = self.position(id)
            && self.shared.new_painter.is_some()
            && self.shared.leaving.is_none()
            && let Some(pointer) = platform::pointer()
            && let Some(below) = platform::window_below(&self.windows[from].window, pointer)
            && let Some(to) = self.position(below)
            && let Some(place) = self.windows[to].drop_place(pointer)
        {
            let tabs: Vec<TabId> = self.windows[from].tabs.iter().map(|tab| tab.id).collect();
            for (offset, id) in tabs.into_iter().enumerate() {
                self.shared.engine.move_tab(id, below);
                if let Some(tab) = self.windows[from].tabs.take(id) {
                    self.windows[to].need_font_for(&tab.title);
                    self.windows[to].tabs.adopt(tab, place + offset);
                }
            }
            self.front = below;
            self.windows[to].settings_open = false;
            self.windows[to].show_active_page(&mut self.shared);
            self.windows[to].window.focus_window();
            self.close_window(id);
            // The focus went to the window, and the page has it only in a window that is in front.
            let to = self.position(below).unwrap_or(0);
            self.windows[to].return_focus(&mut self.shared);
        }
        self.shared.save_soon();
    }

    /// Deletes the icons of sites that are nowhere to be seen any more.
    fn tidy_favicons(&self) {
        for window in &self.windows {
            let visited = self.shared.history.iter().map(|page| page.url.as_str());
            let saved = self.shared.bookmarks.iter().map(|b| b.url.as_str());
            let open = self.windows.iter().flat_map(|window| window.tabs.iter());
            let open = open.map(|tab| tab.url.as_str());
            window.favicons.keep_only(visited.chain(saved).chain(open));
        }
    }

    /// Starts closing the browser. If a different engine runs next, its cookies are collected first.
    fn leave(&mut self, switch_to: Option<EngineKind>) {
        let shared = &mut self.shared;
        if shared.leaving.is_some() {
            return;
        }
        let next = switch_to.unwrap_or(shared.settings.default_engine);
        let export = next != shared.kind && shared.other_installed;
        shared.leaving = Some(Leaving {
            switch_to,
            message: format!("Switching to {}…", next.name()),
            deadline: Instant::now() + COOKIE_EXPORT_LIMIT,
            ready: !export,
        });
        for window in &mut self.windows {
            window.set_page_fullscreen(false);
            window.set_window_fullscreen(false);
        }
        self.save_now();
        self.tidy_favicons();
        for window in &mut self.windows {
            if switch_to.is_some() {
                // Shows the message right away, because collecting cookies can block for a moment.
                window.show_active_page(&mut self.shared);
                window.draw(&mut self.shared);
            } else {
                window.window.set_visible(false);
            }
        }
        if export {
            self.shared.engine.export_cookies();
        }
    }

    fn save_now(&mut self) {
        let shared = &mut self.shared;
        shared.save_at = None;
        let (first, others) = self.windows.split_first().expect("never empty");
        let others = others.iter().map(|window| SavedWindow {
            session: window.tabs.session(),
            place: platform::window_place(&window.window),
        });
        shared.store.save_session(&SavedWindows {
            first: first.tabs.session(),
            others: others.filter(|w| !w.session.tabs.is_empty()).collect(),
        });
        shared.store.save_history(&shared.history);
        shared.store.save_zoom(&shared.zoom);
        if first.window.fullscreen().is_none()
            && let Some(place) = platform::window_place(&first.window)
        {
            shared.store.save_window(place);
        }
    }

    /// Runs whatever is due.
    fn run_timers(&mut self, now: Instant) {
        for window in &mut self.windows {
            window.run_timers(&mut self.shared, now);
        }
        if self.next_memory_check().is_some_and(|time| time <= now) {
            self.keep_memory_limit(now);
        }
        if self.shared.save_at.is_some_and(|time| time <= now) {
            self.save_now();
        }
        let shared = &mut self.shared;
        if let Some(leaving) = &mut shared.leaving
            && leaving.deadline <= now
            && !leaving.ready
        {
            log::error!("gave up waiting for cookies");
            leaving.ready = true;
        }
        if shared.update_check_at.is_some_and(|time| time <= now) {
            shared.update_check_at = now.checked_add(UPDATE_CHECK);
            shared.check_for_updates();
        }
    }

    /// When to look at the memory limit again. `None` while no tab could be put to sleep for it.
    fn next_memory_check(&self) -> Option<Instant> {
        self.shared.settings.memory_limit()?;
        let quiet = self
            .windows
            .iter()
            .filter_map(|window| window.tabs.quietest());
        let (since, _) = quiet.min()?;
        Some(self.shared.memory_check_at.max(since + MEMORY_GRACE))
    }

    /// Puts the background tab that was left first to sleep if RustySearch takes too much memory.
    fn keep_memory_limit(&mut self, now: Instant) {
        self.shared.memory_check_at = now + MEMORY_CHECK;
        let Some(limit) = self.shared.settings.memory_limit() else {
            return;
        };
        let Some(used) = platform::memory_usage().filter(|used| *used > limit) else {
            return;
        };
        let quietest = |window: &BrowserWindow| window.tabs.quietest();
        let Some(window) = self
            .windows
            .iter_mut()
            .filter(|window| quietest(window).is_some())
            .min_by_key(|window| quietest(window))
        else {
            return;
        };
        if let Some((_, id)) = quietest(window) {
            log::info!("tab {id} sleeps early, at {} MB", used / (1024 * 1024));
            window.put_to_sleep(&mut self.shared, id);
            self.shared.memory_check_at = now + MEMORY_FREED;
        }
    }

    /// When to wake up next. `None` means only for events.
    fn next_timer(&self, now: Instant) -> Option<Instant> {
        let shared = &self.shared;
        let windows = self.windows.iter();
        let windows = windows.filter_map(|window| window.next_timer(&shared.settings, now));
        [
            shared.save_at,
            shared.update_check_at,
            self.next_memory_check(),
            shared.leaving.as_ref().map(|leaving| leaving.deadline),
        ]
        .into_iter()
        .flatten()
        .chain(windows)
        .min()
    }
}

impl Shared {
    fn change_settings(&mut self, settings: Settings) {
        if settings.theme != self.settings.theme {
            self.engine.set_dark(settings.theme == Theme::Dark);
        }
        if settings.block_ads != self.settings.block_ads {
            self.engine.set_block_ads(settings.block_ads);
        }
        if settings.low_end != self.settings.low_end {
            self.engine.set_reduce_motion(settings.low_end);
        }
        if settings.auto_update != self.settings.auto_update {
            self.update_check_at = (self.can_update() && settings.auto_update).then(Instant::now);
        }
        if settings.app_icon != self.settings.app_icon {
            set_shortcut_icon(settings.app_icon);
        }
        let before = std::mem::replace(&mut self.settings, settings);
        self.store.save_settings(&self.settings);
        self.asks.push(Ask::Restyle(Box::new(before)));
    }

    /// For Settings. `None` while the ad filters are not in use.
    fn filters_shown(&self) -> Option<ui::Filters> {
        let version = self.filters.filter(|_| self.settings.block_ads)?;
        let updater = self.filter_updater.as_ref();
        Some(ui::Filters {
            version,
            can_go_back: updater.is_some_and(|updater| updater.can_go_back(version)),
            going_back: self.filters_go_back,
        })
    }

    fn can_update(&self) -> bool {
        self.updater.is_some() || self.filter_updater.is_some()
    }

    fn check_for_updates(&self) {
        if let Some(updater) = &self.updater {
            updater.check();
        }
        // Nobody needs newer filters while ads are let through.
        if let Some(filters) = &self.filter_updater
            && self.settings.block_ads
        {
            filters.check();
        }
    }

    fn check_default_browser(&mut self) {
        // Windows only knows the copies that were installed.
        if self.updater.is_none() {
            return;
        }
        let ours = platform::is_default_browser();
        self.other_is_default = ours == Some(false);
        if ours == Some(true) && !self.settings.default_warning {
            // Warn again if another browser takes over later.
            self.settings.default_warning = true;
            self.store.save_settings(&self.settings);
        }
    }

    fn warns_about_default(&self) -> bool {
        self.other_is_default && self.settings.default_warning
    }

    fn read(&mut self, id: TabId, command: Command) {
        let theme = self.settings.theme;
        let script = reading::script(command, theme, &Palette::of(theme, self.settings.accent));
        self.engine.run_reading(id, &script);
    }

    fn save_bookmarks(&mut self) {
        self.store.save_bookmarks(&self.bookmarks);
        self.asks.push(Ask::Redraw);
    }

    fn save_soon(&mut self) {
        self.save_at
            .get_or_insert_with(|| Instant::now() + SAVE_DELAY);
    }

    fn finish_leaving(&mut self, cookies: Vec<Cookie>) {
        let Some(leaving) = &mut self.leaving else {
            return;
        };
        if leaving.ready {
            return;
        }
        leaving.ready = true;
        if let Err(error) = cookies::write(&self.store, self.kind.other(), cookies) {
            log::error!("could not hand over cookies: {error}");
        }
    }
}

impl BrowserWindow {
    fn new(window: Rc<Window>, painter: Box<dyn Painter>, shared: &Shared, tabs: Tabs) -> Self {
        let context = egui::Context::default();
        theme::load_fonts(&context, false);
        theme::apply(&context, shared.settings.theme, shared.settings.accent);
        let egui_state = egui_winit::State::new(
            context,
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        Self {
            painter,
            egui_state,
            window,
            favicons: Favicons::new(shared.store.path("icons")),
            tabs,
            editing: Editing::default(),
            settings_open: false,
            tab_menu: None,
            page_fullscreen: false,
            minimized: false,
            notice: None,
            east_asian_font: false,
            title: String::new(),
            modifiers: ModifiersState::empty(),
            cursor: PhysicalPosition::default(),
            interface_pressed: false,
            carried: false,
            focus_return: false,
            page_rect: PageRect::default(),
            shown: None,
            used_at: Instant::now(),
            use_check_at: Instant::now(),
            resting: false,
            drawn_at: Instant::now(),
            drawing: Duration::ZERO,
            screen_frame: FRAME,
            repaint_at: None,
            memory: None,
            memory_at: Instant::now(),
        }
    }

    fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Shows the window with its page.
    fn open(&mut self, shared: &mut Shared, place: Option<WindowPlace>) {
        // The first frame works out where the page goes, so it has to come before the page.
        self.draw(shared);
        self.show_active_page(shared);
        if self.tabs.active().is_blank() {
            self.editing.focus_address();
        }
        platform::uncover_window(&self.window, place);
        self.window.request_redraw();
    }

    /// Moves the window so that a point in it, in egui's points, is under the mouse pointer.
    fn move_under_pointer(&self, point: egui::Pos2) {
        let (Some(pointer), Ok(outer), Ok(inner)) = (
            platform::pointer(),
            self.window.outer_position(),
            self.window.inner_position(),
        ) else {
            return;
        };
        let scale = self.window.scale_factor();
        let x = inner.x - outer.x + (f64::from(point.x) * scale).round() as i32;
        let y = inner.y - outer.y + (f64::from(point.y) * scale).round() as i32;
        self.window
            .set_outer_position(PhysicalPosition::new(pointer.x - x, pointer.y - y));
    }

    /// Lets the window go along with the mouse until the button is let go. Windows does the moving, so
    /// it also snaps to the edges of the screen as usual.
    fn carry(&mut self) {
        self.let_go();
        match self.window.drag_window() {
            // winit reports that the button came up once the window stays where it is.
            Ok(()) => self.carried = true,
            Err(error) => log::error!("could not move the window: {error}"),
        }
    }

    /// Forgets the pressed mouse button, as another window will hear that it came up.
    fn let_go(&mut self) {
        self.interface_pressed = false;
        let events = &mut self.egui_state.egui_input_mut().events;
        events.push(egui::Event::PointerButton {
            pos: egui::Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        events.push(egui::Event::PointerGone);
    }

    /// The place for a tab that is dropped at this point of the desktop, if that is among the tabs.
    fn drop_place(&self, pointer: PhysicalPosition<i32>) -> Option<usize> {
        let corner = self.window.inner_position().ok()?;
        let PhysicalSize { width, height } = self.window.inner_size();
        let (x, y) = (pointer.x - corner.x, pointer.y - corner.y);
        if !(0..width as i32).contains(&x) || !(0..height as i32).contains(&y) {
            return None;
        }
        let scale = self.egui_state.egui_ctx().pixels_per_point();
        self.editing
            .drop_place(egui::pos2(x as f32 / scale, y as f32 / scale))
    }

    fn need_font_for(&mut self, text: &str) {
        if !self.east_asian_font && theme::needs_east_asian_font(text) {
            theme::load_fonts(self.egui_state.egui_ctx(), true);
            self.east_asian_font = true;
        }
    }

    /// Takes on settings that changed.
    fn restyle(&self, shared: &mut Shared, before: &Settings) {
        let settings = shared.settings.clone();
        if (settings.theme, settings.accent) != (before.theme, before.accent) {
            theme::apply(self.egui_state.egui_ctx(), settings.theme, settings.accent);
            for tab in self.tabs.iter().filter(|tab| tab.reading) {
                shared.read(tab.id, Command::Recolor);
            }
        }
        if settings.theme != before.theme {
            self.window.set_theme(Some(window_theme(settings.theme)));
        }
        if settings.app_icon != before.app_icon {
            platform::set_window_icon(&self.window, settings.app_icon.resource());
        }
        self.window.request_redraw();
    }

    /// Changes the size of the pages that show the same site as `url`.
    fn zoom_site(&self, shared: &mut Shared, url: &str, percent: u16) {
        let site = zoom::site(url);
        for tab in self.tabs.iter().filter(|tab| tab.awake) {
            if zoom::site(&tab.url) == site {
                shared.engine.set_zoom(tab.id, percent);
            }
        }
        self.window.request_redraw();
    }

    fn window_event(&mut self, shared: &mut Shared, event: WindowEvent) {
        match &event {
            WindowEvent::CloseRequested => {
                shared.asks.push(Ask::Close(self.id()));
                return;
            }
            WindowEvent::RedrawRequested => {
                self.draw(shared);
                return;
            }
            // Windows gives a minimised window no size. Its page can stop drawing until it is back.
            WindowEvent::Resized(size) => {
                let minimized = size.width == 0 || size.height == 0;
                if minimized != self.minimized {
                    self.minimized = minimized;
                    self.tabs.set_minimized(minimized);
                    self.show_active_page(shared);
                }
            }
            WindowEvent::Focused(true) => self.used(shared, Instant::now()),
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::CursorMoved { position, .. } => self.cursor = *position,
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                if let Some(shortcut) = self.shortcut(&key.logical_key) {
                    self.run_shortcut(shared, shortcut);
                    return;
                }
                if key.logical_key == Key::Named(NamedKey::Escape) && self.page_fullscreen {
                    shared.engine.exit_fullscreen(self.id());
                    return;
                }
                if key.logical_key == Key::Named(NamedKey::Escape) && !self.typing() {
                    self.run_shortcut(shared, Shortcut::CloseReading);
                }
                // egui takes the focus from a text field in the next frame.
                self.focus_return |= key.logical_key == Key::Named(NamedKey::Escape);
            }
            _ => {}
        }

        let over_page = self.shown.is_some()
            && !self.interface_pressed
            && contains(self.page_rect, self.cursor);
        if let WindowEvent::MouseInput { state, .. } = event {
            if std::mem::take(&mut self.carried) && state == ElementState::Released {
                self.focus_return = true;
                shared.asks.push(Ask::Dropped(self.id()));
            }
            self.focus_return |= self.interface_pressed && state == ElementState::Released;
            self.interface_pressed = state == ElementState::Pressed && !over_page;
            if self.interface_pressed {
                self.screen_frame = screen_frame(&self.window);
            }
        }
        if shared.engine.window_event(self.id(), &event, over_page) {
            return;
        }
        if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            ..
        } = event
            && !over_page
        {
            shared.engine.focus_ui(self.id());
        }
        // winit reports no move when the pointer comes back to the spot it left, as it does when a menu
        // closes. The interface has forgotten that spot, and would ignore a click there.
        if let WindowEvent::CursorEntered { device_id } = event {
            let back = WindowEvent::CursorMoved {
                device_id,
                position: self.cursor,
            };
            let _ = self.egui_state.on_window_event(&self.window, &back);
        }
        if self
            .egui_state
            .on_window_event(&self.window, &event)
            .repaint
        {
            // A mouse can report a thousand moves a second. The screen shows far fewer.
            if let WindowEvent::CursorMoved { .. } = event {
                let soon = self.drawn_at + self.pause(&shared.settings);
                self.repaint_at = Some(self.repaint_at.map_or(soon, |time| time.min(soon)));
            } else {
                self.window.request_redraw();
            }
        }
    }

    fn shortcut(&self, key: &Key) -> Option<Shortcut> {
        let name = match key {
            Key::Character(text) => text.to_uppercase(),
            Key::Named(NamedKey::Tab) => "Tab".into(),
            Key::Named(NamedKey::F5) => "F5".into(),
            Key::Named(NamedKey::F9) => "F9".into(),
            Key::Named(NamedKey::F11) => "F11".into(),
            Key::Named(NamedKey::ArrowLeft) => "Left".into(),
            Key::Named(NamedKey::ArrowRight) => "Right".into(),
            _ => return None,
        };
        let modifiers = self.modifiers;
        Shortcut::from_key(
            &name,
            modifiers.control_key(),
            modifiers.shift_key(),
            modifiers.alt_key(),
        )
    }

    fn draw(&mut self, shared: &mut Shared) {
        let size = self.window.inner_size();
        // A minimised window has no size.
        if size.width == 0 || size.height == 0 {
            return;
        }
        let started = Instant::now();
        if self.settings_open && self.memory_at <= started {
            self.memory = platform::memory_usage();
            self.memory_at = Instant::now() + MEMORY_REFRESH;
        }

        let input = self.egui_state.take_egui_input(&self.window);
        let context = self.egui_state.egui_ctx().clone();
        let view = View {
            engine: shared.kind,
            other_installed: shared.other_installed,
            can_pull_out: shared.new_painter.is_some(),
            settings: &shared.settings,
            tabs: &self.tabs,
            bookmarks: &shared.bookmarks,
            history: &shared.history,
            zoom: shared.zoom.get(&self.tabs.active().url),
            favicons: &self.favicons,
            settings_open: self.settings_open,
            fullscreen: self.page_fullscreen,
            maximized: self.window.is_maximized(),
            leaving: shared
                .leaving
                .as_ref()
                .map(|leaving| leaving.message.as_str()),
            notice: self.notice.as_deref(),
            default_warning: shared.warns_about_default(),
            update: shared.update.as_ref(),
            filters: shared.filters_shown(),
            memory: self.memory,
        };
        let shows_page = view.shows_page() && self.editing.welcome.is_none();
        let mut actions = Vec::new();
        let mut page_rect = None;
        let output = context.run_ui(input, |ui| {
            let engine = &mut shared.engine;
            let new_actions = ui::show(ui, &view, &mut self.editing, &mut |ui, rect| {
                page_rect = Some(rect);
                engine.page_ui(ui, rect);
            });
            actions.extend(new_actions);
        });

        self.egui_state
            .handle_platform_output(&self.window, output.platform_output);
        let scale = output.pixels_per_point;
        let primitives = context.tessellate(output.shapes, scale);
        let mut page_rect = page_rect
            .filter(|_| shows_page)
            .map(|rect| to_pixels(rect, scale));
        // Suggestions push the page down. A WebView2 page can go past the end of the window, which
        // spares it a new layout for every letter that is typed.
        if self.editing.suggesting()
            && shared.kind == EngineKind::WebView2
            && let Some(rect) = &mut page_rect
            && rect.width == self.page_rect.width
        {
            rect.height = rect.height.max(self.page_rect.height);
        }
        // Bookmarks next to the page go all the way down.
        let rows = match page_rect {
            Some(rect) if rect.x == 0 => rect.y as u32,
            _ => size.height,
        };
        self.painter.paint(
            (size.width, size.height),
            rows,
            scale,
            &primitives,
            &output.textures_delta,
            Palette::of(shared.settings.theme, shared.settings.accent).background,
        );

        let delay = output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
        self.drawn_at = Instant::now();
        self.drawing = self.drawn_at - started;
        if self.editing.dragging() {
            log::debug!("drew the dragged tab in {:?}", self.drawing);
        }
        // Animations ask for the next frame at once, which would keep a processor core busy.
        self.repaint_at = self
            .drawn_at
            .checked_add(delay.max(self.pause(&shared.settings)));

        if let Some(rect) = page_rect
            && rect != self.page_rect
        {
            self.page_rect = rect;
            shared.engine.set_page_rect(self.id(), rect);
        }
        let controls = self.editing.strip_controls.iter();
        let title_bar = platform::TitleBar {
            height: if self.page_fullscreen {
                0
            } else {
                (self.editing.title_height * scale).round() as i32
            },
            controls: controls.map(|rect| to_pixels(*rect, scale)).collect(),
        };
        platform::set_title_bar(&self.window, title_bar);
        for action in actions {
            self.act(shared, action);
        }
        // A menu that is about to open comes first.
        if self.tab_menu.is_none() && std::mem::take(&mut self.focus_return) {
            self.return_focus(shared);
        }
        self.update_title();
    }

    /// How long to wait after a drawing before the next one.
    fn pause(&self, settings: &Settings) -> Duration {
        // A dragged tab has to keep up with the pointer, on fast screens too.
        if self.editing.dragging() {
            let frame = if settings.low_end {
                self.screen_frame.max(FRAME)
            } else {
                self.screen_frame
            };
            drag_pause(frame, self.drawing)
        } else {
            FRAME
        }
    }

    /// Gives the keyboard to the page, so that keys like Space work, unless someone is typing here.
    fn return_focus(&mut self, shared: &mut Shared) {
        if self.shown.is_some() && !self.typing() {
            shared.engine.focus_page(self.id());
        }
    }

    /// Whether the interface needs the keyboard.
    fn typing(&self) -> bool {
        self.editing.wants_focus()
            || self
                .egui_state
                .egui_ctx()
                .memory(|memory| memory.focused().is_some())
    }

    fn act(&mut self, shared: &mut Shared, action: Action) {
        if shared.leaving.is_some() {
            return;
        }
        let active = self.tabs.active().id;
        match action {
            Action::NewTab => self.open_tab(shared, String::new(), true),
            Action::SelectTab(id) => {
                self.settings_open = false;
                self.tabs.select(id);
                self.show_active_page(shared);
                self.return_focus(shared);
            }
            Action::ToggleMute(id) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.muted = !tab.muted;
                    shared.engine.set_muted(id, tab.muted);
                }
            }
            Action::TabMenu(id) => self.tab_menu = Some(id),
            Action::PullOut(tab, grip) => shared.asks.push(Ask::PullOut {
                from: self.id(),
                tab,
                grip: Some(grip),
            }),
            Action::MoveTab(id, index) => {
                self.tabs.move_to(id, index);
                self.window.request_redraw();
                shared.save_soon();
            }
            Action::CloseTab(id) => self.close_tab(shared, id),
            Action::Go(text) => {
                if let Some(url) = omnibox::resolve(&text, shared.settings.search) {
                    self.go(shared, url);
                }
            }
            Action::Open(url) => self.go(shared, url),
            Action::OpenInNewTab(url) => self.open_tab(shared, url, false),
            // The article comes after the page it was made from.
            Action::Back if self.tabs.active().reading => shared.read(active, Command::Close),
            Action::Back => shared.engine.back(active),
            Action::Forward => shared.engine.forward(active),
            Action::Reload => {
                if self.tabs.active().awake {
                    shared.engine.reload(active);
                } else {
                    self.show_active_page(shared);
                }
            }
            Action::Stop => shared.engine.stop(active),
            Action::ResetZoom => self.set_zoom(shared, active, zoom::USUAL),
            Action::ToggleReading => {
                if self.shown == Some(active) {
                    shared.read(active, Command::Toggle);
                }
            }
            Action::ToggleBookmark => self.toggle_bookmark(shared),
            Action::RemoveBookmark(url) => {
                shared.bookmarks.retain(|bookmark| bookmark.url != url);
                shared.save_bookmarks();
            }
            Action::ShowSettings(open) => {
                self.settings_open = open;
                self.memory_at = Instant::now();
                self.show_active_page(shared);
            }
            Action::Change(settings) => shared.change_settings(settings),
            Action::SwitchEngine => shared.asks.push(Ask::Leave(Some(shared.kind.other()))),
            Action::DismissNotice => self.notice = None,
            Action::ShowWelcome => {
                self.editing.welcome = Some(Welcome::new(import::find_installed()));
                self.settings_open = false;
                self.show_active_page(shared);
            }
            Action::Import {
                sources,
                bookmarks,
                preferences,
            } => self.import(shared, &sources, bookmarks, preferences),
            Action::FinishWelcome => {
                self.editing.welcome = None;
                shared.change_settings(Settings {
                    welcomed: true,
                    ..shared.settings.clone()
                });
                if shared.settings.default_engine != shared.kind && shared.other_installed {
                    shared
                        .asks
                        .push(Ask::Leave(Some(shared.settings.default_engine)));
                } else {
                    self.show_active_page(shared);
                    if self.tabs.active().is_blank() {
                        self.editing.focus_address();
                    }
                }
            }
            Action::Minimize => self.window.set_minimized(true),
            Action::ToggleMaximize => self.window.set_maximized(!self.window.is_maximized()),
            Action::CloseWindow => shared.asks.push(Ask::Close(self.id())),
            Action::CheckForUpdates => shared.check_for_updates(),
            Action::GoBackFilters => {
                if let (Some(updater), Some(version)) = (&shared.filter_updater, shared.filters)
                    && updater.go_back(version)
                {
                    shared.filters_go_back = true;
                    shared.engine.update_filters();
                }
            }
            Action::ClearHistory => {
                shared.history = History::default();
                shared.store.save_history(&shared.history);
                shared.asks.push(Ask::TidyFavicons);
            }
            Action::ChooseDefaultBrowser => platform::open_default_apps(),
            Action::InstallUpdate => {
                if let Some(Status::Ready(installer)) = &shared.update {
                    shared.install = Some(installer.clone());
                    shared.asks.push(Ask::Leave(None));
                }
            }
        }
        self.window.request_redraw();
    }

    /// Shows the menu of a tab, and does what is picked in it.
    fn show_tab_menu(&mut self, shared: &mut Shared, id: TabId) {
        const SEPARATOR: MenuItem = MenuItem::Separator;
        let count = self.tabs.iter().count();
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        let (url, awake, muted, pinned) = (tab.url.clone(), tab.awake, tab.muted, tab.pinned);
        let pins = self.tabs.pinned();
        let entry = |label, enabled| MenuItem::Entry { label, enabled };
        let items = [
            entry("Reload", awake),
            entry("Duplicate", !url.is_empty()),
            entry(if pinned { "Unpin" } else { "Pin" }, !url.is_empty()),
            entry(
                if muted { "Unmute" } else { "Mute" },
                (awake || muted) && shared.kind.can_mute(),
            ),
            entry(
                "Move to new window",
                count > 1 && !pinned && shared.new_painter.is_some(),
            ),
            SEPARATOR,
            entry("Close", true),
            // These two leave pinned tabs alone.
            entry("Close other tabs", count - pins > usize::from(!pinned)),
            entry("Close tabs to the right", (index + 1).max(pins) < count),
            SEPARATOR,
            entry("Reopen closed tab", self.tabs.has_closed()),
        ];
        let dark = shared.settings.theme == Theme::Dark;
        let chosen = platform::show_menu(&self.window, dark, &items);
        self.window.request_redraw();
        match chosen {
            Some(0) => shared.engine.reload(id),
            Some(1) => {
                self.tabs.open_from(id, url, true);
                self.settings_open = false;
                self.show_active_page(shared);
                shared.save_soon();
            }
            Some(2) => {
                self.tabs.set_pinned(id, !pinned);
                shared.save_soon();
            }
            Some(3) => self.act(shared, Action::ToggleMute(id)),
            Some(4) => shared.asks.push(Ask::PullOut {
                from: self.id(),
                tab: id,
                grip: None,
            }),
            Some(6) => self.close_tab(shared, id),
            Some(7) => self.close_tabs(shared, id, |place| place >= pins && place != index),
            Some(8) => self.close_tabs(shared, id, |place| place >= pins && place > index),
            Some(10) => self.run_shortcut(shared, Shortcut::ReopenTab),
            _ => {}
        }
        self.return_focus(shared);
    }

    /// Closes the tabs at the chosen places. `keep` is not one of them, and comes to the front if
    /// the active tab is, or every closed tab would wake up the next one.
    fn close_tabs(&mut self, shared: &mut Shared, keep: TabId, chosen: impl Fn(usize) -> bool) {
        let active = self.tabs.active().id;
        let places = self.tabs.iter().enumerate();
        let tabs: Vec<TabId> = places
            .filter(|(place, _)| chosen(*place))
            .map(|(_, tab)| tab.id)
            .collect();
        if tabs.contains(&active) {
            self.act(shared, Action::SelectTab(keep));
        }
        for tab in tabs {
            self.close_tab(shared, tab);
        }
    }

    /// Opens an address that another program handed over.
    fn open_link(&mut self, shared: &mut Shared, link: &str) {
        let Some(url) = omnibox::resolve(link, shared.settings.search) else {
            return;
        };
        if shared.leaving.is_some() {
            return;
        }
        if self.tabs.active().is_blank() {
            self.go(shared, url);
        } else {
            self.open_tab(shared, url, true);
        }
        self.window.request_redraw();
    }

    fn import(
        &mut self,
        shared: &mut Shared,
        sources: &[usize],
        bookmarks: bool,
        preferences: bool,
    ) {
        let Some(welcome) = &self.editing.welcome else {
            return;
        };
        let mut settings = shared.settings.clone();
        let mut added = 0;
        let mut failed = Vec::new();
        for source in sources
            .iter()
            .filter_map(|index| welcome.sources.get(*index))
        {
            if bookmarks {
                match source.bookmarks() {
                    Ok(found) => added += import::merge(&mut shared.bookmarks, found),
                    Err(error) => {
                        log::error!("could not read bookmarks from {}: {error}", source.name);
                        failed.push(source.name.clone());
                    }
                }
            }
            if preferences {
                source.apply_preferences(&mut settings);
            }
        }
        let result = if !failed.is_empty() {
            format!("Could not read the bookmarks of {}.", failed.join(", "))
        } else if bookmarks {
            let plural = if added == 1 { "" } else { "s" };
            format!("Done. {added} new bookmark{plural} added.")
        } else {
            "Done. Your preferences are set.".to_owned()
        };
        if !self.east_asian_font
            && shared
                .bookmarks
                .iter()
                .any(|b| theme::needs_east_asian_font(&b.title))
        {
            theme::load_fonts(self.egui_state.egui_ctx(), true);
            self.east_asian_font = true;
        }
        // Otherwise nothing would show where they went.
        settings.bookmarks_sidebar |= added > 0;
        shared.save_bookmarks();
        shared.change_settings(settings);
        if let Some(welcome) = &mut self.editing.welcome {
            welcome.result = Some(result);
        }
    }

    fn run_shortcut(&mut self, shared: &mut Shared, shortcut: Shortcut) {
        if self.editing.welcome.is_some() {
            return;
        }
        let active = self.tabs.active().id;
        match shortcut {
            Shortcut::NewTab => self.act(shared, Action::NewTab),
            Shortcut::CloseTab => self.act(shared, Action::CloseTab(active)),
            Shortcut::ReopenTab => {
                if let Some(tab) = self.tabs.take_closed() {
                    self.open_tab(shared, tab.url, true);
                    self.tabs.set_pinned(self.tabs.active().id, tab.pinned);
                }
            }
            Shortcut::NextTab | Shortcut::PreviousTab => {
                self.tabs.step(shortcut == Shortcut::NextTab);
                self.act(shared, Action::SelectTab(self.tabs.active().id));
            }
            Shortcut::SelectTab(index) => {
                self.tabs.select_index(index);
                self.act(shared, Action::SelectTab(self.tabs.active().id));
            }
            Shortcut::FocusAddress => {
                shared.engine.focus_ui(self.id());
                self.editing.focus_address();
            }
            Shortcut::Find => shared.engine.find(self.id()),
            Shortcut::Downloads => shared.engine.show_downloads(self.id()),
            Shortcut::Reload if !self.tabs.active().is_blank() => self.act(shared, Action::Reload),
            Shortcut::Reload => {}
            Shortcut::Back => self.act(shared, Action::Back),
            Shortcut::Forward => self.act(shared, Action::Forward),
            Shortcut::ToggleBookmark => self.act(shared, Action::ToggleBookmark),
            Shortcut::ToggleBookmarks => self.act(
                shared,
                Action::Change(Settings {
                    bookmarks_sidebar: !shared.settings.bookmarks_sidebar,
                    ..shared.settings.clone()
                }),
            ),
            Shortcut::ToggleFullscreen => {
                let fullscreen = self.window.fullscreen().is_none();
                self.set_window_fullscreen(fullscreen);
            }
            Shortcut::ZoomIn | Shortcut::ZoomOut => {
                let percent = shared.zoom.get(&self.tabs.active().url);
                self.set_zoom(
                    shared,
                    active,
                    zoom::step(percent, shortcut == Shortcut::ZoomIn),
                );
            }
            Shortcut::ToggleReading => self.act(shared, Action::ToggleReading),
            Shortcut::CloseReading => {
                if self.tabs.active().reading && !self.page_fullscreen {
                    shared.read(active, Command::Close);
                }
            }
            Shortcut::ResetZoom => self.set_zoom(shared, active, zoom::USUAL),
            Shortcut::Settings => self.act(shared, Action::ShowSettings(!self.settings_open)),
        }
        self.window.request_redraw();
    }

    fn open_tab(&mut self, shared: &mut Shared, url: String, foreground: bool) {
        let blank = url.is_empty();
        self.tabs.open(url, foreground);
        if foreground {
            self.settings_open = false;
            self.show_active_page(shared);
            if blank {
                shared.engine.focus_ui(self.id());
                self.editing.focus_address();
            }
        }
        shared.save_soon();
    }

    fn close_tab(&mut self, shared: &mut Shared, id: TabId) {
        if self.tabs.get_mut(id).is_some_and(|tab| tab.awake) {
            shared.engine.close(id);
        }
        if self.shown == Some(id) {
            self.shown = None;
            self.set_page_fullscreen(false);
        }
        let last = self.tabs.iter().all(|tab| tab.id == id);
        self.tabs.close(id);
        if last && shared.windows > 1 {
            // An empty window is of no use next to another one.
            shared.asks.push(Ask::Close(self.id()));
        } else {
            self.show_active_page(shared);
        }
        shared.save_soon();
    }

    /// Shows the site of a tab larger or smaller, in every tab and from now on.
    fn set_zoom(&mut self, shared: &mut Shared, id: TabId, percent: u16) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        if zoom::site(&tab.url).is_none() {
            return;
        }
        shared.zoom.set(&tab.url, percent);
        shared.asks.push(Ask::Zoom(tab.url.clone(), percent));
        shared.save_soon();
    }

    /// Takes the active tab to an address.
    fn go(&mut self, shared: &mut Shared, url: String) {
        self.settings_open = false;
        let tab = self.tabs.active_mut();
        tab.url.clone_from(&url);
        if tab.awake {
            let id = tab.id;
            shared.engine.navigate(id, &url);
        }
        self.show_active_page(shared);
        shared.engine.focus_page(self.id());
        shared.save_soon();
    }

    /// Wakes the active tab if needed, and shows it unless something else covers the page area.
    fn show_active_page(&mut self, shared: &mut Shared) {
        let covered = self.settings_open
            || self.minimized
            || shared.leaving.is_some()
            || self.editing.welcome.is_some();
        let window = self.id();
        let tab = self.tabs.active_mut();
        let page = (!covered && !tab.is_blank()).then_some(tab.id);
        if page.is_some() {
            tab.paused = false;
        }
        if let Some(id) = page
            && !tab.awake
        {
            tab.awake = true;
            tab.crashed = false;
            shared.engine.open(window, id, &tab.url);
            shared.engine.set_zoom(id, shared.zoom.get(&tab.url));
            if tab.muted {
                shared.engine.set_muted(id, true);
            }
        }
        if page != self.shown {
            // The engine gives a page that it shows all the memory it wants.
            self.resting = false;
            self.used_at = Instant::now();
            self.shown = page;
            shared.engine.show(window, page);
            // Keys like Space and Ctrl+F are meant for the new page from now on.
            if page.is_some() {
                shared.engine.focus_page(window);
            }
        }
        self.window.request_redraw();
    }

    fn toggle_bookmark(&mut self, shared: &mut Shared) {
        let tab = self.tabs.active();
        if tab.is_blank() {
            return;
        }
        let before = shared.bookmarks.len();
        shared.bookmarks.retain(|bookmark| bookmark.url != tab.url);
        if shared.bookmarks.len() == before {
            shared.bookmarks.push(Bookmark {
                title: tab.label(),
                url: tab.url.clone(),
                folder: String::new(),
            });
        }
        shared.save_bookmarks();
    }

    fn engine_event(&mut self, shared: &mut Shared, event: Event) {
        match event {
            Event::Title(id, title) => {
                self.need_font_for(&title);
                if let Some(tab) = self.tabs.get_mut(id) {
                    shared.history.set_title(&tab.url, &title);
                    tab.title = title;
                }
                shared.save_soon();
            }
            Event::Url(id, url) => {
                if let Some(tab) = self.tabs.get_mut(id)
                    && !url.is_empty()
                {
                    if shared.settings.history {
                        shared.history.visit(&url);
                    }
                    shared.engine.set_zoom(id, shared.zoom.get(&url));
                    tab.url = url;
                }
                shared.save_soon();
            }
            Event::Loading(id, loading) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.loading = loading;
                }
            }
            Event::History { tab, back, forward } => {
                if let Some(tab) = self.tabs.get_mut(tab) {
                    tab.back = back;
                    tab.forward = forward;
                }
            }
            Event::Audio(id, audio) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.audio = audio;
                    tab.sounded |= audio;
                }
                self.tabs.touch(id);
            }
            Event::Downloading(id, downloading) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.downloading = downloading;
                }
                self.tabs.touch(id);
            }
            Event::Fullscreen(id, fullscreen) => {
                if self.shown == Some(id) {
                    self.set_page_fullscreen(fullscreen);
                }
            }
            Event::Zoom(id, percent) => self.set_zoom(shared, id, percent),
            Event::Reading(id, shown) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.reading = shown == Shown::Article;
                }
                if shown == Shown::NoArticle && self.shown == Some(id) {
                    self.notice = Some("There is no article to read on this page.".into());
                }
            }
            Event::Popup {
                token,
                opener,
                background,
            } => {
                let opener = opener.unwrap_or(self.tabs.active().id);
                let id = self
                    .tabs
                    .open_from(opener, "about:blank".into(), !background);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.awake = true;
                }
                shared.engine.open_popup(self.id(), id, token);
                if !background {
                    self.show_active_page(shared);
                }
            }
            Event::CloseTab(id) => self.close_tab(shared, id),
            Event::Crashed(id) => {
                put_down(&mut self.tabs, id);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.crashed = true;
                }
                if self.shown == Some(id) {
                    self.shown = None;
                    self.set_page_fullscreen(false);
                    self.notice = Some("This page stopped working. Reload it to try again.".into());
                }
            }
            Event::Shortcut { shortcut, .. } => self.run_shortcut(shared, shortcut),
            Event::PageFocused(_) => {
                self.used(shared, Instant::now());
                self.egui_state.egui_ctx().memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            }
            Event::Failed(message) => self.notice = Some(message),
            // These are for the whole browser.
            Event::Repaint | Event::Icon { .. } | Event::CookiesExported(_) | Event::Filters(_) => {
            }
        }
    }

    fn set_page_fullscreen(&mut self, fullscreen: bool) {
        if self.page_fullscreen != fullscreen {
            self.page_fullscreen = fullscreen;
            self.set_window_fullscreen(fullscreen);
        }
    }

    fn set_window_fullscreen(&self, fullscreen: bool) {
        self.window
            .set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
    }

    /// Runs whatever is due.
    fn run_timers(&mut self, shared: &mut Shared, now: Instant) {
        if self.repaint_at.is_some_and(|time| time <= now) {
            self.repaint_at = None;
            self.window.request_redraw();
        }
        if let Some(id) = self.tab_menu.take() {
            self.show_tab_menu(shared, id);
        }
        if self.settings_open && self.memory_at <= now {
            self.window.request_redraw();
        }
        if let Some(sleep_after) = shared.settings.sleep_delay() {
            for id in self.tabs.sleepy(now, sleep_after) {
                self.put_to_sleep(shared, id);
            }
        }
        if self
            .next_use_check(&shared.settings)
            .is_some_and(|time| time <= now)
        {
            self.check_use(shared, now);
        }
        if shared.settings.pauses_tabs() {
            for id in self.tabs.restless(now) {
                shared.engine.pause(id);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.paused = true;
                }
            }
        }
    }

    /// `None` while there is no page that could rest.
    fn next_use_check(&self, settings: &Settings) -> Option<Instant> {
        let wanted = self.resting || settings.pauses_tabs();
        (self.shown.is_some() && wanted).then_some(self.use_check_at)
    }

    /// Lets the shown page give memory back when nobody has used its window for a while.
    fn check_use(&mut self, shared: &mut Shared, now: Instant) {
        let unused = platform::unused_for(&self.window);
        let front = unused.is_some();
        self.use_check_at = now + USE_CHECK;
        if let Some(used) = unused.and_then(|unused| now.checked_sub(unused))
            // Two answers about the same key press differ by some milliseconds.
            && used > self.used_at + USE_ROUNDING
        {
            self.used(shared, used);
        }
        // Someone may watch or listen without touching anything.
        let active = self.tabs.active();
        let busy = self.page_fullscreen || active.audio || active.downloading || active.loading;
        if let Some(tab) = self.shown
            && !self.resting
            && !busy
            && now.duration_since(self.used_at) >= if front { REST } else { REST_BEHIND }
        {
            self.resting = true;
            shared.engine.set_resting(tab, true);
        }
        if self.resting && front {
            self.use_check_at = now + REST_CHECK;
        }
    }

    fn used(&mut self, shared: &mut Shared, at: Instant) {
        self.used_at = at;
        if let Some(tab) = self.shown
            && std::mem::take(&mut self.resting)
        {
            shared.engine.set_resting(tab, false);
        }
    }

    fn put_to_sleep(&mut self, shared: &mut Shared, id: TabId) {
        shared.engine.close(id);
        put_down(&mut self.tabs, id);
        self.window.request_redraw();
    }

    /// When [`Self::run_timers`] has something to do again.
    fn next_timer(&self, settings: &Settings, now: Instant) -> Option<Instant> {
        [
            self.repaint_at,
            self.next_use_check(settings),
            settings
                .sleep_delay()
                .and_then(|after| self.tabs.next_sleep(after)),
            settings
                .pauses_tabs()
                .then(|| self.tabs.next_pause())
                .flatten(),
            // A little after the refresh is due, so that a pending redraw is not asked for twice.
            self.settings_open
                .then(|| self.memory_at.max(now + Duration::from_millis(100))),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn update_title(&mut self) {
        let tab = self.tabs.active();
        let title = if tab.is_blank() {
            "RustySearch".to_owned()
        } else {
            format!("{} - RustySearch", tab.label())
        };
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
    }
}

/// Makes a window that is seen after its first frame, so that it never flashes white.
fn create_window(
    event_loop: &ActiveEventLoop,
    settings: &Settings,
    place: Option<WindowPlace>,
) -> Result<Rc<Window>, String> {
    let attributes = Window::default_attributes()
        .with_title("RustySearch")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(640.0, 400.0))
        .with_theme(Some(window_theme(settings.theme)))
        .with_visible(false);
    #[cfg(windows)]
    let attributes = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attributes.with_class_name(platform::window_class())
    };
    let window = event_loop
        .create_window(attributes)
        .map_err(|error| error.to_string())?;
    platform::remove_title_bar(&window);
    if let Some(place) = place {
        platform::place_window(&window, place);
    }
    // Before anything is made that draws in it, or a maximised window would be white at first.
    platform::cover_window(&window, place);
    platform::set_window_icon(&window, settings.app_icon.resource());
    Ok(Rc::new(window))
}

/// Picks what comes back at the start: everything, or else only the pinned tabs. They all go into the
/// first window if there can be no others.
fn saved_windows(mut saved: SavedWindows, all: bool, several: bool) -> SavedWindows {
    if !all {
        saved.first.active = 0;
        saved.first.tabs.retain(|tab| tab.pinned);
    }
    if !all || !several {
        for other in std::mem::take(&mut saved.others) {
            let tabs = other.session.tabs.into_iter();
            saved
                .first
                .tabs
                .extend(tabs.filter(|tab| all || tab.pinned));
        }
        // Pinned tabs come first, and the active one stays the same.
        let first = &mut saved.first;
        let mut places: Vec<usize> = (0..first.tabs.len()).collect();
        places.sort_by_key(|place| !first.tabs[*place].pinned);
        first.active = places
            .iter()
            .position(|place| *place == first.active)
            .unwrap_or(0);
        first.tabs.sort_by_key(|tab| !tab.pinned);
    }
    saved
}

/// Marks a tab as having no live page.
fn put_down(tabs: &mut Tabs, id: TabId) {
    if let Some(tab) = tabs.get_mut(id) {
        tab.awake = false;
        tab.downloading = false;
        tab.loading = false;
        tab.audio = false;
        tab.sounded = false;
        tab.reading = false;
        tab.back = false;
        tab.forward = false;
    }
}

/// Gives the shortcuts of the installed copy this icon. They always start the WebView2 program.
fn set_shortcut_icon(icon: AppIcon) {
    if let Some(program) = launch::program(EngineKind::WebView2) {
        platform::set_shortcut_icon(program, icon.resource());
    }
}

fn screen_frame(window: &Window) -> Duration {
    let rate = window
        .current_monitor()
        .and_then(|monitor| monitor.refresh_rate_millihertz());
    match rate {
        Some(rate) if rate > 0 => Duration::from_secs_f64(1000.0 / f64::from(rate)),
        _ => FRAME,
    }
}

/// Draws once for every picture of the screen, but never keeps a processor core busier than half the
/// time. Slower PCs get fewer drawings instead.
fn drag_pause(screen_frame: Duration, drawing: Duration) -> Duration {
    screen_frame
        .saturating_sub(drawing)
        .max(drawing)
        .max(SHORTEST_FRAME)
}

fn window_theme(theme: Theme) -> winit::window::Theme {
    match theme {
        Theme::Dark => winit::window::Theme::Dark,
        Theme::Light => winit::window::Theme::Light,
    }
}

fn contains(rect: PageRect, position: PhysicalPosition<f64>) -> bool {
    let x = position.x as i32;
    let y = position.y as i32;
    (rect.x..rect.x + rect.width).contains(&x) && (rect.y..rect.y + rect.height).contains(&y)
}

fn to_pixels(rect: egui::Rect, scale: f32) -> PageRect {
    let left = (rect.left() * scale).round() as i32;
    let top = (rect.top() * scale).round() as i32;
    PageRect {
        x: left,
        y: top,
        width: ((rect.right() * scale).round() as i32 - left).max(1),
        height: ((rect.bottom() * scale).round() as i32 - top).max(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_tab_follows_the_screen() {
        let ms = |ms: f64| Duration::from_secs_f64(ms / 1000.0);
        // 240 and 60 pictures a second.
        assert_eq!(drag_pause(ms(4.2), ms(1.0)), ms(4.2) - ms(1.0));
        assert_eq!(drag_pause(ms(16.6), ms(1.0)), ms(16.6) - ms(1.0));
        assert_eq!(drag_pause(ms(4.2), ms(9.0)), ms(9.0), "a slow PC");
        assert_eq!(drag_pause(ms(1.0), ms(0.5)), SHORTEST_FRAME);
    }

    fn session(tabs: &[(&str, bool)], active: usize) -> Session {
        let tabs = tabs.iter().map(|(url, pinned)| crate::store::SavedTab {
            title: String::new(),
            url: (*url).into(),
            pinned: *pinned,
        });
        Session {
            tabs: tabs.collect(),
            active,
        }
    }

    #[test]
    fn windows_come_back_as_they_were_or_as_one() {
        let saved = SavedWindows {
            first: session(&[("a", true), ("b", false), ("c", false)], 2),
            others: vec![SavedWindow {
                session: session(&[("d", true), ("e", false)], 1),
                place: None,
            }],
        };
        assert_eq!(saved_windows(saved.clone(), true, true), saved);

        let one = saved_windows(saved.clone(), true, false);
        assert!(one.others.is_empty());
        let tabs = [
            ("a", true),
            ("d", true),
            ("b", false),
            ("c", false),
            ("e", false),
        ];
        assert_eq!(one.first, session(&tabs, 3), "c is still the active one");

        let pinned = saved_windows(saved, false, true);
        assert!(pinned.others.is_empty());
        assert_eq!(pinned.first, session(&[("a", true), ("d", true)], 0));
    }
}
