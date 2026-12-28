//! The window and the browser's state. Everything here is shared by both engines.

use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::ViewportId;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::app_icon::AppIcon;
use crate::cookies::{self, Cookie};
use crate::engine::{Engine, EngineKind, Event, PageRect, Painter, Parts, Shortcut, TabId, Waker};
use crate::favicons::Favicons;
use crate::history::History;
use crate::launch::{self, Args};
use crate::platform::MenuItem;
use crate::reading::{self, Command, Shown};
use crate::store::{Bookmark, Settings, Store, Theme};
use crate::tabs::Tabs;
use crate::theme::{self, Palette};
use crate::ui::{self, Action, Editing, View};
use crate::update::{self, Installer, Status, Updater};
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
            self.leave_if_done(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(browser) = &mut self.browser {
            browser.window_event(event);
            browser.poll_engine();
            self.leave_if_done(event_loop);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(browser) = &mut self.browser {
            let next = browser.run_timers(Instant::now());
            event_loop.set_control_flow(match next {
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
            && let Some(leaving) = &browser.leaving
            && leaving.ready
        {
            self.next = leaving.switch_to;
            self.install = browser.install.clone();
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

struct Browser {
    // Dropped in this order: the engine and painter use the window.
    engine: Box<dyn Engine>,
    painter: Box<dyn Painter>,
    egui_state: egui_winit::State,
    window: Rc<Window>,

    kind: EngineKind,
    store: Store,
    settings: Settings,
    bookmarks: Vec<Bookmark>,
    history: History,
    zoom: Zoom,
    favicons: Favicons,
    tabs: Tabs,
    editing: Editing,

    settings_open: bool,
    /// The tab whose menu was asked for.
    tab_menu: Option<TabId>,
    page_fullscreen: bool,
    minimized: bool,
    notice: Option<String>,
    leaving: Option<Leaving>,

    /// Not set in a copy that was not installed.
    updater: Option<Updater>,
    update: Option<Status>,
    /// The update to install once this is closed, which takes a click on its button.
    install: Option<Installer>,
    update_check_at: Option<Instant>,

    other_installed: bool,
    east_asian_font: bool,
    visible: bool,
    title: String,
    modifiers: ModifiersState,
    cursor: PhysicalPosition<f64>,
    /// A mouse button went down on the interface, which then gets the mouse until it is let go.
    interface_pressed: bool,
    /// The user clicked the interface or left a text field, so the page may need the keyboard back.
    focus_return: bool,
    page_rect: PageRect,
    shown: Option<TabId>,

    drawn_at: Instant,
    /// How long that took.
    drawing: Duration,
    /// How long the screen shows one picture. Read again whenever the interface is pressed, as the
    /// window can be on another screen by then.
    screen_frame: Duration,
    repaint_at: Option<Instant>,
    save_at: Option<Instant>,
    memory: Option<u64>,
    memory_at: Instant,
}

impl Browser {
    fn new(event_loop: &ActiveEventLoop, app: &App, make: MakeParts) -> Result<Self, String> {
        let store = app.store.clone();
        let settings = store.settings();
        let attributes = Window::default_attributes()
            .with_title("RustySearch")
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(LogicalSize::new(640.0, 400.0))
            .with_theme(Some(window_theme(settings.theme)))
            // Seen after the first frame, so that it never flashes white.
            .with_visible(false);
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes.with_class_name(platform::window_class())
        };
        let window = Rc::new(
            event_loop
                .create_window(attributes)
                .map_err(|e| e.to_string())?,
        );

        platform::remove_title_bar(&window);
        let place = store.window();
        if let Some(place) = place {
            platform::place_window(&window, place);
        }
        platform::cover_window(&window, place);
        platform::set_window_icon(&window, settings.app_icon.resource());
        // An update makes the shortcuts anew, without an icon of their own. Windows then goes on showing
        // the picture it once kept for the program, which can be one of an older version.
        set_shortcut_icon(settings.app_icon);
        platform::listen_for_links(app.waker.clone());

        let Parts {
            mut engine,
            painter,
        } = make(event_loop, window.clone(), app.waker.clone(), &store)?;
        engine.set_dark(settings.theme == Theme::Dark);
        engine.set_block_ads(settings.block_ads);
        engine.set_reduce_motion(settings.low_end);
        engine.import_cookies(cookies::take(&store, app.kind));

        let context = egui::Context::default();
        theme::load_fonts(&context, false);
        theme::apply(&context, settings.theme, settings.accent);
        let egui_state = egui_winit::State::new(
            context,
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        // A switch always brings the tabs along, whatever the setting says.
        let mut tabs = if settings.restore_tabs || app.args.switched || app.args.tabs {
            Tabs::restore(store.session())
        } else {
            // Pinned tabs come back all the same, behind a new one.
            let mut session = store.session();
            session.tabs.retain(|tab| tab.pinned);
            session.active = 0;
            let mut tabs = Tabs::restore(session);
            if !tabs.active().is_blank() {
                tabs.open(String::new(), true);
            }
            tabs
        };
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
        let update_check_at = (updater.is_some() && settings.auto_update)
            .then(|| Instant::now() + FIRST_UPDATE_CHECK);
        let mut browser = Self {
            engine,
            painter,
            egui_state,
            window,
            kind: app.kind,
            bookmarks: store.bookmarks(),
            history: store.history(),
            zoom: store.zoom(),
            favicons: Favicons::new(store.path("icons")),
            store,
            settings,
            tabs,
            editing: Editing::default(),
            settings_open: false,
            tab_menu: None,
            page_fullscreen: false,
            minimized: false,
            notice: None,
            leaving: None,
            update: None,
            install: None,
            update_check_at,
            updater,
            other_installed: launch::program(app.kind.other()).is_some(),
            east_asian_font: false,
            visible: false,
            title: String::new(),
            modifiers: ModifiersState::empty(),
            cursor: PhysicalPosition::default(),
            interface_pressed: false,
            focus_return: false,
            page_rect: PageRect::default(),
            shown: None,
            drawn_at: Instant::now(),
            drawing: Duration::ZERO,
            screen_frame: FRAME,
            repaint_at: None,
            save_at: None,
            memory: None,
            memory_at: Instant::now(),
        };
        // A sleeping tab has no page that could tell its icon.
        let asleep = browser.tabs.iter().map(|tab| tab.url.as_str());
        browser.favicons.fetch(asleep, app.waker.clone());
        // Opening a link or switching engine has a page to show, so the setup waits.
        if !browser.settings.welcomed && !app.args.switched && app.args.url.is_none() {
            browser.editing.welcome = Some(Welcome::new(import::find_installed()));
        }
        // The first frame works out where the page goes, so it has to come before the page.
        browser.draw();
        browser.show_active_page();
        if browser.tabs.active().is_blank() {
            browser.editing.focus_address();
        }
        platform::uncover_window(&browser.window, place);
        browser.visible = true;
        browser.window.request_redraw();
        Ok(browser)
    }

    fn window_event(&mut self, event: WindowEvent) {
        match &event {
            WindowEvent::CloseRequested => {
                self.leave(None);
                return;
            }
            WindowEvent::RedrawRequested => {
                self.draw();
                return;
            }
            // Windows gives a minimised window no size. Its page can stop drawing until it is back.
            WindowEvent::Resized(size) => {
                let minimized = size.width == 0 || size.height == 0;
                if minimized != self.minimized {
                    self.minimized = minimized;
                    self.show_active_page();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::CursorMoved { position, .. } => self.cursor = *position,
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                if let Some(shortcut) = self.shortcut(&key.logical_key) {
                    self.run_shortcut(shortcut);
                    return;
                }
                if key.logical_key == Key::Named(NamedKey::Escape) && self.page_fullscreen {
                    self.engine.exit_fullscreen();
                    return;
                }
                if key.logical_key == Key::Named(NamedKey::Escape) && !self.typing() {
                    self.run_shortcut(Shortcut::CloseReading);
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
            self.focus_return |= self.interface_pressed && state == ElementState::Released;
            self.interface_pressed = state == ElementState::Pressed && !over_page;
            if self.interface_pressed {
                self.screen_frame = screen_frame(&self.window);
            }
        }
        if self.engine.window_event(&event, over_page) {
            return;
        }
        if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            ..
        } = event
            && !over_page
        {
            self.engine.focus_ui();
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
                let soon = self.drawn_at + self.pause();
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

    fn draw(&mut self) {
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
            engine: self.kind,
            other_installed: self.other_installed,
            settings: &self.settings,
            tabs: &self.tabs,
            bookmarks: &self.bookmarks,
            history: &self.history,
            zoom: self.zoom.get(&self.tabs.active().url),
            favicons: &self.favicons,
            settings_open: self.settings_open,
            fullscreen: self.page_fullscreen,
            maximized: self.window.is_maximized(),
            leaving: self
                .leaving
                .as_ref()
                .map(|leaving| leaving.message.as_str()),
            notice: self.notice.as_deref(),
            update: self.update.as_ref(),
            memory: self.memory,
        };
        let shows_page = view.shows_page() && self.editing.welcome.is_none();
        let mut actions = Vec::new();
        let mut page_rect = None;
        let output = context.run_ui(input, |ui| {
            let engine = &mut self.engine;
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
            && self.kind == EngineKind::WebView2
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
            Palette::of(self.settings.theme, self.settings.accent).background,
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
        self.repaint_at = self.drawn_at.checked_add(delay.max(self.pause()));

        if let Some(rect) = page_rect
            && rect != self.page_rect
        {
            self.page_rect = rect;
            self.engine.set_page_rect(rect);
        }
        let controls = self.editing.strip_controls.iter();
        platform::set_title_bar(platform::TitleBar {
            height: if self.page_fullscreen {
                0
            } else {
                (ui::TAB_STRIP_HEIGHT * scale).round() as i32
            },
            controls: controls.map(|rect| to_pixels(*rect, scale)).collect(),
        });
        for action in actions {
            self.act(action);
        }
        // A menu that is about to open comes first.
        if self.tab_menu.is_none() && std::mem::take(&mut self.focus_return) {
            self.return_focus();
        }
        self.update_title();
    }

    /// How long to wait after a drawing before the next one.
    fn pause(&self) -> Duration {
        // A dragged tab has to keep up with the pointer, on fast screens too.
        if self.editing.dragging() {
            let frame = if self.settings.low_end {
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
    fn return_focus(&mut self) {
        if self.shown.is_some() && !self.typing() {
            self.engine.focus_page();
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

    fn read(&mut self, id: TabId, command: Command) {
        let theme = self.settings.theme;
        let script = reading::script(command, theme, &Palette::of(theme, self.settings.accent));
        self.engine.run_reading(id, &script);
    }

    fn act(&mut self, action: Action) {
        if self.leaving.is_some() {
            return;
        }
        let active = self.tabs.active().id;
        match action {
            Action::NewTab => self.open_tab(String::new(), true),
            Action::SelectTab(id) => {
                self.settings_open = false;
                self.tabs.select(id);
                self.show_active_page();
                self.return_focus();
            }
            Action::ToggleMute(id) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.muted = !tab.muted;
                    self.engine.set_muted(id, tab.muted);
                }
            }
            Action::TabMenu(id) => self.tab_menu = Some(id),
            Action::MoveTab(id, index) => {
                self.tabs.move_to(id, index);
                self.window.request_redraw();
                self.save_soon();
            }
            Action::CloseTab(id) => self.close_tab(id),
            Action::Go(text) => {
                if let Some(url) = omnibox::resolve(&text, self.settings.search) {
                    self.go(url);
                }
            }
            Action::Open(url) => self.go(url),
            Action::OpenInNewTab(url) => self.open_tab(url, false),
            // The article comes after the page it was made from.
            Action::Back if self.tabs.active().reading => self.read(active, Command::Close),
            Action::Back => self.engine.back(active),
            Action::Forward => self.engine.forward(active),
            Action::Reload => {
                if self.tabs.active().awake {
                    self.engine.reload(active);
                } else {
                    self.show_active_page();
                }
            }
            Action::Stop => self.engine.stop(active),
            Action::ResetZoom => self.set_zoom(active, zoom::USUAL),
            Action::ToggleReading => {
                if self.shown == Some(active) {
                    self.read(active, Command::Toggle);
                }
            }
            Action::ToggleBookmark => self.toggle_bookmark(),
            Action::RemoveBookmark(url) => {
                self.bookmarks.retain(|bookmark| bookmark.url != url);
                self.store.save_bookmarks(&self.bookmarks);
            }
            Action::ShowSettings(open) => {
                self.settings_open = open;
                self.memory_at = Instant::now();
                self.show_active_page();
            }
            Action::Change(settings) => self.change_settings(settings),
            Action::SwitchEngine => self.leave(Some(self.kind.other())),
            Action::DismissNotice => self.notice = None,
            Action::ShowWelcome => {
                self.editing.welcome = Some(Welcome::new(import::find_installed()));
                self.settings_open = false;
                self.show_active_page();
            }
            Action::Import {
                sources,
                bookmarks,
                preferences,
            } => self.import(&sources, bookmarks, preferences),
            Action::FinishWelcome => {
                self.editing.welcome = None;
                self.change_settings(Settings {
                    welcomed: true,
                    ..self.settings.clone()
                });
                if self.settings.default_engine != self.kind && self.other_installed {
                    self.leave(Some(self.settings.default_engine));
                } else {
                    self.show_active_page();
                    if self.tabs.active().is_blank() {
                        self.editing.focus_address();
                    }
                }
            }
            Action::Minimize => self.window.set_minimized(true),
            Action::ToggleMaximize => self.window.set_maximized(!self.window.is_maximized()),
            Action::CloseWindow => self.leave(None),
            Action::CheckForUpdates => {
                if let Some(updater) = &self.updater {
                    updater.check();
                }
            }
            Action::ClearHistory => {
                self.history = History::default();
                self.store.save_history(&self.history);
                self.tidy_favicons();
            }
            Action::ChooseDefaultBrowser => platform::open_default_apps(),
            Action::InstallUpdate => {
                if let Some(Status::Ready(installer)) = &self.update {
                    self.install = Some(installer.clone());
                    self.leave(None);
                }
            }
        }
        self.window.request_redraw();
    }

    /// Shows the menu of a tab, and does what is picked in it.
    fn show_tab_menu(&mut self, id: TabId) {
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
                (awake || muted) && self.kind.can_mute(),
            ),
            SEPARATOR,
            entry("Close", true),
            // These two leave pinned tabs alone.
            entry("Close other tabs", count - pins > usize::from(!pinned)),
            entry("Close tabs to the right", (index + 1).max(pins) < count),
            SEPARATOR,
            entry("Reopen closed tab", self.tabs.has_closed()),
        ];
        let dark = self.settings.theme == Theme::Dark;
        let chosen = platform::show_menu(&self.window, dark, &items);
        self.window.request_redraw();
        match chosen {
            Some(0) => self.engine.reload(id),
            Some(1) => {
                self.tabs.open_from(id, url, true);
                self.settings_open = false;
                self.show_active_page();
                self.save_soon();
            }
            Some(2) => {
                self.tabs.set_pinned(id, !pinned);
                self.save_soon();
            }
            Some(3) => self.act(Action::ToggleMute(id)),
            Some(5) => self.close_tab(id),
            Some(6) => self.close_tabs(id, |place| place >= pins && place != index),
            Some(7) => self.close_tabs(id, |place| place >= pins && place > index),
            Some(9) => self.run_shortcut(Shortcut::ReopenTab),
            _ => {}
        }
        self.return_focus();
    }

    /// Closes the tabs at the chosen places. `keep` is not one of them, and comes to the front if
    /// the active tab is, or every closed tab would wake up the next one.
    fn close_tabs(&mut self, keep: TabId, chosen: impl Fn(usize) -> bool) {
        let active = self.tabs.active().id;
        let places = self.tabs.iter().enumerate();
        let tabs: Vec<TabId> = places
            .filter(|(place, _)| chosen(*place))
            .map(|(_, tab)| tab.id)
            .collect();
        if tabs.contains(&active) {
            self.act(Action::SelectTab(keep));
        }
        for tab in tabs {
            self.close_tab(tab);
        }
    }

    /// Deletes the icons of sites that are nowhere to be seen any more.
    fn tidy_favicons(&self) {
        let visited = self.history.iter().map(|page| page.url.as_str());
        let saved = self.bookmarks.iter().map(|bookmark| bookmark.url.as_str());
        let open = self.tabs.iter().map(|tab| tab.url.as_str());
        self.favicons.keep_only(visited.chain(saved).chain(open));
    }

    /// Opens an address that another program handed over.
    fn open_link(&mut self, link: &str) {
        let Some(url) = omnibox::resolve(link, self.settings.search) else {
            return;
        };
        if self.leaving.is_some() {
            return;
        }
        if self.tabs.active().is_blank() {
            self.go(url);
        } else {
            self.open_tab(url, true);
        }
        self.window.request_redraw();
    }

    fn import(&mut self, sources: &[usize], bookmarks: bool, preferences: bool) {
        let Some(welcome) = &self.editing.welcome else {
            return;
        };
        let mut settings = self.settings.clone();
        let mut added = 0;
        let mut failed = Vec::new();
        for source in sources
            .iter()
            .filter_map(|index| welcome.sources.get(*index))
        {
            if bookmarks {
                match source.bookmarks() {
                    Ok(found) => added += import::merge(&mut self.bookmarks, found),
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
            && self
                .bookmarks
                .iter()
                .any(|b| theme::needs_east_asian_font(&b.title))
        {
            theme::load_fonts(self.egui_state.egui_ctx(), true);
            self.east_asian_font = true;
        }
        // Otherwise nothing would show where they went.
        settings.bookmarks_sidebar |= added > 0;
        self.store.save_bookmarks(&self.bookmarks);
        self.change_settings(settings);
        if let Some(welcome) = &mut self.editing.welcome {
            welcome.result = Some(result);
        }
    }

    fn run_shortcut(&mut self, shortcut: Shortcut) {
        if self.editing.welcome.is_some() {
            return;
        }
        let active = self.tabs.active().id;
        match shortcut {
            Shortcut::NewTab => self.act(Action::NewTab),
            Shortcut::CloseTab => self.act(Action::CloseTab(active)),
            Shortcut::ReopenTab => {
                if let Some(tab) = self.tabs.take_closed() {
                    self.open_tab(tab.url, true);
                    self.tabs.set_pinned(self.tabs.active().id, tab.pinned);
                }
            }
            Shortcut::NextTab | Shortcut::PreviousTab => {
                self.tabs.step(shortcut == Shortcut::NextTab);
                self.act(Action::SelectTab(self.tabs.active().id));
            }
            Shortcut::SelectTab(index) => {
                self.tabs.select_index(index);
                self.act(Action::SelectTab(self.tabs.active().id));
            }
            Shortcut::FocusAddress => {
                self.engine.focus_ui();
                self.editing.focus_address();
            }
            Shortcut::Find => self.engine.find(),
            Shortcut::Downloads => self.engine.show_downloads(),
            Shortcut::Reload if !self.tabs.active().is_blank() => self.act(Action::Reload),
            Shortcut::Reload => {}
            Shortcut::Back => self.act(Action::Back),
            Shortcut::Forward => self.act(Action::Forward),
            Shortcut::ToggleBookmark => self.act(Action::ToggleBookmark),
            Shortcut::ToggleBookmarks => self.act(Action::Change(Settings {
                bookmarks_sidebar: !self.settings.bookmarks_sidebar,
                ..self.settings.clone()
            })),
            Shortcut::ToggleFullscreen => {
                let fullscreen = self.window.fullscreen().is_none();
                self.set_window_fullscreen(fullscreen);
            }
            Shortcut::ZoomIn | Shortcut::ZoomOut => {
                let percent = self.zoom.get(&self.tabs.active().url);
                self.set_zoom(active, zoom::step(percent, shortcut == Shortcut::ZoomIn));
            }
            Shortcut::ToggleReading => self.act(Action::ToggleReading),
            Shortcut::CloseReading => {
                if self.tabs.active().reading && !self.page_fullscreen {
                    self.read(active, Command::Close);
                }
            }
            Shortcut::ResetZoom => self.set_zoom(active, zoom::USUAL),
            Shortcut::Settings => self.act(Action::ShowSettings(!self.settings_open)),
        }
        self.window.request_redraw();
    }

    fn open_tab(&mut self, url: String, foreground: bool) {
        let blank = url.is_empty();
        self.tabs.open(url, foreground);
        if foreground {
            self.settings_open = false;
            self.show_active_page();
            if blank {
                self.engine.focus_ui();
                self.editing.focus_address();
            }
        }
        self.save_soon();
    }

    fn close_tab(&mut self, id: TabId) {
        if self.tabs.get_mut(id).is_some_and(|tab| tab.awake) {
            self.engine.close(id);
        }
        if self.shown == Some(id) {
            self.shown = None;
            self.set_page_fullscreen(false);
        }
        self.tabs.close(id);
        self.show_active_page();
        self.save_soon();
    }

    /// Shows the site of a tab larger or smaller, in every tab and from now on.
    fn set_zoom(&mut self, id: TabId, percent: u16) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        let Some(site) = zoom::site(&tab.url) else {
            return;
        };
        self.zoom.set(&tab.url, percent);
        for tab in self.tabs.iter().filter(|tab| tab.awake) {
            if zoom::site(&tab.url).as_ref() == Some(&site) {
                self.engine.set_zoom(tab.id, percent);
            }
        }
        self.save_soon();
    }

    /// Takes the active tab to an address.
    fn go(&mut self, url: String) {
        self.settings_open = false;
        let tab = self.tabs.active_mut();
        tab.url.clone_from(&url);
        if tab.awake {
            let id = tab.id;
            self.engine.navigate(id, &url);
        }
        self.show_active_page();
        self.engine.focus_page();
        self.save_soon();
    }

    /// Wakes the active tab if needed, and shows it unless something else covers the page area.
    fn show_active_page(&mut self) {
        let covered = self.settings_open
            || self.minimized
            || self.leaving.is_some()
            || self.editing.welcome.is_some();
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
            self.engine.open(id, &tab.url);
            self.engine.set_zoom(id, self.zoom.get(&tab.url));
            if tab.muted {
                self.engine.set_muted(id, true);
            }
        }
        if page != self.shown {
            self.shown = page;
            self.engine.show(page);
            // Keys like Space and Ctrl+F are meant for the new page from now on.
            if page.is_some() {
                self.engine.focus_page();
            }
        }
        self.window.request_redraw();
    }

    fn toggle_bookmark(&mut self) {
        let tab = self.tabs.active();
        if tab.is_blank() {
            return;
        }
        let before = self.bookmarks.len();
        self.bookmarks.retain(|bookmark| bookmark.url != tab.url);
        if self.bookmarks.len() == before {
            self.bookmarks.push(Bookmark {
                title: tab.label(),
                url: tab.url.clone(),
                folder: String::new(),
            });
        }
        self.store.save_bookmarks(&self.bookmarks);
    }

    fn change_settings(&mut self, settings: Settings) {
        if (settings.theme, settings.accent) != (self.settings.theme, self.settings.accent) {
            theme::apply(self.egui_state.egui_ctx(), settings.theme, settings.accent);
        }
        if settings.theme != self.settings.theme {
            self.window.set_theme(Some(window_theme(settings.theme)));
            self.engine.set_dark(settings.theme == Theme::Dark);
        }
        let recolor =
            (settings.theme, settings.accent) != (self.settings.theme, self.settings.accent);
        if settings.block_ads != self.settings.block_ads {
            self.engine.set_block_ads(settings.block_ads);
        }
        if settings.low_end != self.settings.low_end {
            self.engine.set_reduce_motion(settings.low_end);
        }
        if settings.auto_update != self.settings.auto_update {
            self.update_check_at =
                (self.updater.is_some() && settings.auto_update).then(Instant::now);
        }
        if settings.app_icon != self.settings.app_icon {
            platform::set_window_icon(&self.window, settings.app_icon.resource());
            set_shortcut_icon(settings.app_icon);
        }
        self.settings = settings;
        self.store.save_settings(&self.settings);
        if recolor {
            let articles = self.tabs.iter().filter(|tab| tab.reading);
            let articles: Vec<TabId> = articles.map(|tab| tab.id).collect();
            for id in articles {
                self.read(id, Command::Recolor);
            }
        }
    }

    fn poll_engine(&mut self) {
        for event in self.engine.poll() {
            self.engine_event(event);
            self.window.request_redraw();
        }
        for link in platform::take_links() {
            self.open_link(&link);
        }
        if self.favicons.receive(self.egui_state.egui_ctx()) {
            self.window.request_redraw();
        }
        let update = self.updater.as_ref().map(Updater::status);
        if update != self.update {
            self.update = update;
            self.window.request_redraw();
        }
    }

    fn engine_event(&mut self, event: Event) {
        match event {
            Event::Title(id, title) => {
                if !self.east_asian_font && theme::needs_east_asian_font(&title) {
                    theme::load_fonts(self.egui_state.egui_ctx(), true);
                    self.east_asian_font = true;
                }
                if let Some(tab) = self.tabs.get_mut(id) {
                    self.history.set_title(&tab.url, &title);
                    tab.title = title;
                }
                self.save_soon();
            }
            Event::Url(id, url) => {
                if let Some(tab) = self.tabs.get_mut(id)
                    && !url.is_empty()
                {
                    if self.settings.history {
                        self.history.visit(&url);
                    }
                    self.engine.set_zoom(id, self.zoom.get(&url));
                    tab.url = url;
                }
                self.save_soon();
            }
            Event::Icon { url, png } => {
                // The list of open tabs is on disk as well. Closing RustySearch deletes the icons
                // that nothing needs any more.
                self.favicons.set(self.egui_state.egui_ctx(), &url, &png);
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
            Event::Zoom(id, percent) => self.set_zoom(id, percent),
            Event::Reading(id, shown) => {
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.reading = shown == Shown::Article;
                }
                if shown == Shown::NoArticle && self.shown == Some(id) {
                    self.notice = Some("There is no article to read on this page.".into());
                }
            }
            Event::Popup { token, background } => {
                // Only the page in front can be clicked, so the new tab came from there.
                let opener = self.tabs.active().id;
                let id = self
                    .tabs
                    .open_from(opener, "about:blank".into(), !background);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.awake = true;
                }
                self.engine.open_popup(id, token);
                if !background {
                    self.show_active_page();
                }
            }
            Event::CloseTab(id) => self.close_tab(id),
            Event::Crashed(id) => {
                self.put_down(id);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.crashed = true;
                }
                if self.shown == Some(id) {
                    self.shown = None;
                    self.set_page_fullscreen(false);
                    self.notice = Some("This page stopped working. Reload it to try again.".into());
                }
            }
            Event::Shortcut(shortcut) => self.run_shortcut(shortcut),
            Event::PageFocused => self.egui_state.egui_ctx().memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            }),
            Event::CookiesExported(cookies) => self.finish_leaving(cookies),
            Event::Failed(message) => self.notice = Some(message),
            Event::Repaint => {}
        }
    }

    /// Marks a tab as having no live page.
    fn put_down(&mut self, id: TabId) {
        if let Some(tab) = self.tabs.get_mut(id) {
            tab.awake = false;
            tab.downloading = false;
            tab.loading = false;
            tab.audio = false;
            tab.reading = false;
            tab.back = false;
            tab.forward = false;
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

    /// Starts closing the browser. If a different engine runs next, its cookies are collected first.
    fn leave(&mut self, switch_to: Option<EngineKind>) {
        if self.leaving.is_some() {
            return;
        }
        let next = switch_to.unwrap_or(self.settings.default_engine);
        let export = next != self.kind && self.other_installed;
        self.leaving = Some(Leaving {
            switch_to,
            message: format!("Switching to {}…", next.name()),
            deadline: Instant::now() + COOKIE_EXPORT_LIMIT,
            ready: !export,
        });
        self.set_page_fullscreen(false);
        self.set_window_fullscreen(false);
        self.save_now();
        self.tidy_favicons();
        if switch_to.is_some() {
            // Shows the message right away, because collecting cookies can block for a moment.
            self.show_active_page();
            self.draw();
        } else {
            self.window.set_visible(false);
        }
        if export {
            self.engine.export_cookies();
        }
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

    fn save_soon(&mut self) {
        self.save_at
            .get_or_insert_with(|| Instant::now() + SAVE_DELAY);
    }

    fn save_now(&mut self) {
        self.save_at = None;
        self.store.save_session(&self.tabs.session());
        self.store.save_history(&self.history);
        self.store.save_zoom(&self.zoom);
        if self.window.fullscreen().is_none()
            && let Some(place) = platform::window_place(&self.window)
        {
            self.store.save_window(place);
        }
    }

    /// Runs whatever is due, and returns when to wake up next. `None` means only for events.
    fn run_timers(&mut self, now: Instant) -> Option<Instant> {
        if self.repaint_at.is_some_and(|time| time <= now) {
            self.repaint_at = None;
            self.window.request_redraw();
        }
        if let Some(id) = self.tab_menu.take() {
            self.show_tab_menu(id);
        }
        if self.save_at.is_some_and(|time| time <= now) {
            self.save_now();
        }
        if let Some(leaving) = &mut self.leaving
            && leaving.deadline <= now
            && !leaving.ready
        {
            log::error!("gave up waiting for cookies");
            leaving.ready = true;
        }
        if self.settings_open && self.memory_at <= now {
            self.window.request_redraw();
        }
        if self.update_check_at.is_some_and(|time| time <= now) {
            self.update_check_at = now.checked_add(UPDATE_CHECK);
            self.act(Action::CheckForUpdates);
        }

        let mut next_sleep = None;
        if let Some(sleep_after) = self.settings.sleep_delay() {
            for id in self.tabs.sleepy(now, sleep_after) {
                self.engine.close(id);
                self.put_down(id);
                self.window.request_redraw();
            }
            next_sleep = self.tabs.next_sleep(sleep_after);
        }
        let mut next_pause = None;
        if let Some(pause_after) = self.settings.pause_delay() {
            for id in self.tabs.restless(now, pause_after) {
                self.engine.pause(id);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.paused = true;
                }
            }
            next_pause = self.tabs.next_pause(pause_after);
        }

        [
            self.repaint_at,
            self.save_at,
            self.update_check_at,
            next_sleep,
            next_pause,
            self.leaving.as_ref().map(|leaving| leaving.deadline),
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
}
