//! The Servo engine. Servo runs inside this process and draws into our window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use egui_glow::CallbackFn;
use euclid::{Point2D, Rect, Scale, Size2D};
use rustysearch_core::{
    Cookie, Engine, EngineKind, Event, PageRect, Shortcut, Shown, TabId, Waker, blocklist,
};
use servo::user_contents::UserStyleSheet;
use servo::{
    AuthenticationRequest, CompositionEvent, CompositionState, CreateNewWebViewRequest, Cursor,
    DevicePoint, EmbedderControl, EmbedderControlId, EventLoopWaker, FilePicker, ImeEvent,
    InputEvent, JSValue, LoadStatus, MediaSessionEvent, MediaSessionPlaybackState, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, Opts,
    PermissionRequest, Preferences, Servo, ServoBuilder, Theme, UserContentManager,
    WebResourceLoad, WebResourceResponse, WebView, WebViewBuilder, WebViewDelegate, WebViewId,
    WheelDelta, WheelEvent, WheelMode,
};
use url::Url;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::keyboard::ModifiersState;
use winit::window::{CursorIcon, Window, WindowId};

use crate::cookies;
use crate::dialogs::Dialog;
use crate::keyutils::{keyboard_event_from_winit, keyboard_modifiers_from_winit_modifiers};
use crate::painter::Screen;

/// How far one notch of the mouse wheel scrolls, in pixels.
const WHEEL_NOTCH: f64 = 76.0;

/// Servo gives pages without colours of their own light text in dark mode, but keeps their
/// background white. This keeps such pages readable. Pages with a dark design are not affected.
const PLAIN_PAGES: &str = ":root { color-scheme: light; }";

/// Asks Servo to call back when it has something to do.
struct ServoWaker(Waker);

impl EventLoopWaker for ServoWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self(self.0.clone()))
    }

    fn wake(&self) {
        self.0.wake();
    }
}

/// Shared with Servo, which reports to it through [`WebViewDelegate`].
struct State {
    window: Rc<Window>,
    screen: Screen,
    waker: Waker,
    tabs: RefCell<HashMap<TabId, WebView>>,
    popups: RefCell<HashMap<u64, CreateNewWebViewRequest>>,
    next_popup: Cell<u64>,
    events: RefCell<Vec<Event>>,
    dialogs: RefCell<Vec<(WebViewId, Dialog)>>,
    file_pickers: RefCell<Vec<FilePicker>>,
    input_method: Cell<Option<EmbedderControlId>>,
    block_ads: Cell<bool>,
    shown: Cell<Option<TabId>>,
}

pub struct ServoEngine {
    // Dropped before the servo handle, as every page keeps a link to it.
    state: Rc<State>,
    servo: Option<Servo>,
    /// Holds on to Servo, so it has to go before Servo can shut down.
    content: Option<Rc<UserContentManager>>,
    folder: PathBuf,
    dark: bool,
    rect: PageRect,
    pointer: DevicePoint,
    pointer_inside: bool,
    modifiers: ModifiersState,
    /// Whether key presses go to the page.
    focused: bool,
}

impl ServoEngine {
    pub fn new(window: Rc<Window>, screen: Screen, waker: Waker, folder: PathBuf) -> Self {
        let options = Opts {
            config_dir: Some(folder.clone()),
            ..Opts::default()
        };
        let preferences = Preferences {
            // Off by default in Servo, but many everyday sites need them.
            dom_async_clipboard_enabled: true,
            dom_indexeddb_enabled: true,
            dom_intersection_observer_enabled: true,
            dom_webgl2_enabled: true,
            layout_css_aspect_ratio_enabled: true,
            layout_css_backdrop_filter_enabled: true,
            layout_css_columns_enabled: true,
            layout_css_container_queries_enabled: true,
            layout_css_font_variations_enabled: true,
            ..Preferences::default()
        };
        let servo = ServoBuilder::default()
            .opts(options)
            .preferences(preferences)
            .event_loop_waker(Box::new(ServoWaker(waker.clone())))
            .build();
        let content = Rc::new(UserContentManager::new(&servo));
        let address = Url::parse("about:rustysearch").expect("a valid address");
        content.add_stylesheet(Rc::new(UserStyleSheet::new(PLAIN_PAGES.into(), address)));
        Self {
            content: Some(content),
            state: Rc::new(State {
                window,
                screen,
                waker,
                tabs: RefCell::default(),
                popups: RefCell::default(),
                next_popup: Cell::new(1),
                events: RefCell::default(),
                dialogs: RefCell::default(),
                file_pickers: RefCell::default(),
                input_method: Cell::new(None),
                block_ads: Cell::new(true),
                shown: Cell::new(None),
            }),
            servo: Some(servo),
            folder,
            dark: true,
            rect: PageRect::default(),
            pointer: DevicePoint::zero(),
            pointer_inside: false,
            modifiers: ModifiersState::empty(),
            focused: false,
        }
    }

    fn tab(&self, tab: TabId) -> Option<WebView> {
        self.state.tabs.borrow().get(&tab).cloned()
    }

    fn shown(&self) -> Option<WebView> {
        self.tab(self.state.shown.get()?)
    }

    fn finish_opening(&self, tab: TabId, mut builder: WebViewBuilder) {
        if let Some(content) = &self.content {
            builder = builder.user_content_manager(content.clone());
        }
        let webview = builder
            .delegate(self.state.clone())
            .hidpi_scale_factor(Scale::new(self.state.window.scale_factor() as f32))
            .build();
        webview.notify_theme_change(self.theme());
        self.state.tabs.borrow_mut().insert(tab, webview.clone());
        if self.state.shown.get() == Some(tab) {
            self.bring_forward(&webview);
        }
    }

    fn bring_forward(&self, webview: &WebView) {
        webview.resize(self.page_size());
        webview.show();
        webview.set_focused(self.focused);
    }

    fn page_size(&self) -> PhysicalSize<u32> {
        PhysicalSize::new(
            self.rect.width.max(1) as u32,
            self.rect.height.max(1) as u32,
        )
    }

    fn theme(&self) -> Theme {
        if self.dark { Theme::Dark } else { Theme::Light }
    }

    /// Lets go of every page and shuts Servo down. Servo saves its cookies while doing so.
    fn shut_down(&mut self) {
        self.state.dialogs.take();
        self.state.file_pickers.take();
        self.state.popups.take();
        // Taken out first, because closing a page reports back to `State`.
        let tabs = self.state.tabs.take();
        drop(tabs);
        self.content = None;
        self.servo = None;
    }

    fn move_pointer(
        &mut self,
        webview: &WebView,
        position: PhysicalPosition<f64>,
        over_page: bool,
    ) {
        self.pointer = DevicePoint::new(
            position.x as f32 - self.rect.x as f32,
            position.y as f32 - self.rect.y as f32,
        );
        if over_page {
            let event = MouseMoveEvent::new(self.pointer.into());
            webview.notify_input_event(InputEvent::MouseMove(event));
        } else if self.pointer_inside {
            self.leave_page(webview);
        }
        self.pointer_inside = over_page;
    }

    fn leave_page(&self, webview: &WebView) {
        webview.notify_input_event(InputEvent::MouseLeftViewport(
            MouseLeftViewportEvent::default(),
        ));
        self.state.window.set_cursor(CursorIcon::Default);
    }

    fn press(&mut self, webview: &WebView, button: winit::event::MouseButton, state: ElementState) {
        use winit::event::MouseButton as Button;
        let button = match button {
            Button::Left => MouseButton::Primary,
            Button::Right => MouseButton::Secondary,
            Button::Middle => MouseButton::Auxiliary,
            Button::Back | Button::Forward => {
                if state == ElementState::Pressed {
                    self.state.send_shortcut(match button {
                        Button::Back => Shortcut::Back,
                        _ => Shortcut::Forward,
                    });
                }
                return;
            }
            Button::Other(number) => MouseButton::Other(number),
        };
        let action = match state {
            ElementState::Pressed => MouseButtonAction::Down,
            ElementState::Released => MouseButtonAction::Up,
        };
        if action == MouseButtonAction::Down && !self.focused {
            self.focus_page(self.state.window.id());
        }
        let event = MouseButtonEvent::new(action, button, self.pointer.into());
        webview.notify_input_event(InputEvent::MouseButton(event));
    }

    fn scroll(&self, webview: &WebView, delta: MouseScrollDelta) {
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                (f64::from(x) * WHEEL_NOTCH, f64::from(y) * WHEEL_NOTCH)
            }
            MouseScrollDelta::PixelDelta(delta) => (delta.x, delta.y),
        };
        webview.notify_input_event(InputEvent::Wheel(WheelEvent::new(
            WheelDelta {
                x,
                y,
                z: 0.0,
                mode: WheelMode::DeltaPixel,
            },
            self.pointer.into(),
            keyboard_modifiers_from_winit_modifiers(self.modifiers),
        )));
    }

    fn compose(&self, webview: &WebView, ime: &Ime) {
        let send = |state: CompositionState, data: &str| {
            let event = CompositionEvent {
                state,
                data: data.to_owned(),
            };
            webview.notify_input_event(InputEvent::Ime(ImeEvent::Composition(event)));
        };
        match ime {
            Ime::Enabled => send(CompositionState::Start, ""),
            Ime::Preedit(text, _) => send(CompositionState::Update, text),
            Ime::Commit(text) => {
                send(CompositionState::Update, text);
                send(CompositionState::End, text);
            }
            Ime::Disabled => {
                if self.state.input_method.take().is_some() {
                    webview.notify_input_event(InputEvent::Ime(ImeEvent::Dismissed));
                }
            }
        }
    }
}

impl Drop for ServoEngine {
    fn drop(&mut self) {
        self.shut_down();
    }
}

impl Engine for ServoEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Servo
    }

    fn open(&mut self, _window: WindowId, tab: TabId, url: &str) {
        let Some(servo) = &self.servo else {
            return;
        };
        let mut builder = WebViewBuilder::new(servo, self.state.screen.page.clone());
        if let Ok(url) = Url::parse(url) {
            builder = builder.url(url);
        }
        self.finish_opening(tab, builder);
        self.state.send(Event::Loading(tab, true));
    }

    fn open_popup(&mut self, _window: WindowId, tab: TabId, token: u64) {
        let request = self.state.popups.borrow_mut().remove(&token);
        if let Some(request) = request {
            let builder = request.builder(self.state.screen.page.clone());
            self.finish_opening(tab, builder);
        }
    }

    fn close(&mut self, tab: TabId) {
        let webview = self.state.tabs.borrow_mut().remove(&tab);
        if let Some(webview) = webview {
            self.state.drop_dialogs(webview.id());
        }
    }

    fn navigate(&mut self, tab: TabId, url: &str) {
        if let (Some(webview), Ok(url)) = (self.tab(tab), Url::parse(url)) {
            webview.load(url);
        }
    }

    fn back(&mut self, tab: TabId) {
        if let Some(webview) = self.tab(tab).filter(WebView::can_go_back) {
            webview.go_back(1);
        }
    }

    fn forward(&mut self, tab: TabId) {
        if let Some(webview) = self.tab(tab).filter(WebView::can_go_forward) {
            webview.go_forward(1);
        }
    }

    fn reload(&mut self, tab: TabId) {
        if let Some(webview) = self.tab(tab) {
            webview.reload();
        }
    }

    fn stop(&mut self, tab: TabId) {
        // Servo has no call for this yet, but pages do.
        if let Some(webview) = self.tab(tab) {
            webview.evaluate_javascript("window.stop()", |_| {});
        }
    }

    fn set_zoom(&mut self, tab: TabId, percent: u16) {
        if let Some(webview) = self.tab(tab) {
            webview.set_page_zoom(f32::from(percent) / 100.0);
        }
    }

    fn run_reading(&mut self, tab: TabId, script: &str) {
        let Some(webview) = self.tab(tab) else {
            return;
        };
        let state = self.state.clone();
        webview.evaluate_javascript(script, move |answer| match answer {
            Ok(JSValue::String(answer)) => {
                if let Some(shown) = Shown::from_answer(&answer) {
                    state.send(Event::Reading(tab, shown));
                }
            }
            answer => log::error!("could not run reading mode: {answer:?}"),
        });
    }

    fn show(&mut self, _window: WindowId, tab: Option<TabId>) {
        let before = self.shown();
        self.state.shown.set(tab);
        if let Some(before) = before {
            before.hide();
            before.set_focused(false);
            if self.pointer_inside {
                self.leave_page(&before);
                self.pointer_inside = false;
            }
        }
        if let Some(webview) = self.shown() {
            self.bring_forward(&webview);
        }
    }

    fn set_page_rect(&mut self, _window: WindowId, rect: PageRect) {
        self.rect = rect;
        if let Some(webview) = self.shown() {
            webview.resize(self.page_size());
        }
    }

    fn focus_page(&mut self, _window: WindowId) {
        self.focused = true;
        if let Some(webview) = self.shown() {
            webview.set_focused(true);
        }
        self.state.send(Event::PageFocused(self.state.shown.get()));
    }

    fn focus_ui(&mut self, _window: WindowId) {
        self.focused = false;
        if let Some(webview) = self.shown() {
            webview.set_focused(false);
        }
    }

    fn exit_fullscreen(&mut self, _window: WindowId) {
        if let Some(webview) = self.shown() {
            webview.exit_fullscreen();
        }
    }

    fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        let webviews: Vec<_> = self.state.tabs.borrow().values().cloned().collect();
        for webview in webviews {
            webview.notify_theme_change(self.theme());
        }
    }

    fn set_block_ads(&mut self, block: bool) {
        self.state.block_ads.set(block);
    }

    fn poll(&mut self) -> Vec<Event> {
        if let Some(servo) = &self.servo {
            servo.spin_event_loop();
        }
        for picker in self.state.file_pickers.take() {
            pick_files(picker, &self.state.window);
        }
        self.state.events.take()
    }

    fn import_cookies(&mut self, cookies: Vec<Cookie>) {
        if let Some(servo) = &self.servo
            && !cookies.is_empty()
        {
            cookies::import(servo.site_data_manager(), cookies);
        }
    }

    fn export_cookies(&mut self) {
        self.shut_down();
        let cookies = cookies::read_jar(&self.folder).unwrap_or_else(|error| {
            log::error!("could not read Servo's cookies: {error}");
            Vec::new()
        });
        self.state.send(Event::CookiesExported(cookies));
    }

    fn window_event(&mut self, _window: WindowId, event: &WindowEvent, over_page: bool) -> bool {
        if let WindowEvent::ModifiersChanged(modifiers) = event {
            self.modifiers = modifiers.state();
        }
        if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = event {
            for webview in self.state.tabs.borrow().values() {
                webview.set_hidpi_scale_factor(Scale::new(*scale_factor as f32));
            }
        }
        let Some(webview) = self.shown() else {
            return false;
        };
        // An open dialog belongs to the interface, so the interface gets the input.
        if self.state.has_dialog(webview.id()) {
            return false;
        }
        match event {
            // The interface also follows the pointer, to know when it left a button.
            WindowEvent::CursorMoved { position, .. } => {
                self.move_pointer(&webview, *position, over_page);
                false
            }
            WindowEvent::CursorLeft { .. } if self.pointer_inside => {
                self.leave_page(&webview);
                self.pointer_inside = false;
                false
            }
            WindowEvent::MouseInput { state, button, .. } if over_page => {
                self.press(&webview, *button, *state);
                true
            }
            WindowEvent::MouseWheel { delta, .. } if over_page && self.modifiers.control_key() => {
                let up = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(*y),
                    MouseScrollDelta::PixelDelta(delta) => delta.y,
                };
                if up != 0.0 {
                    self.state.send_shortcut(if up > 0.0 {
                        Shortcut::ZoomIn
                    } else {
                        Shortcut::ZoomOut
                    });
                }
                true
            }
            WindowEvent::MouseWheel { delta, .. } if over_page => {
                self.scroll(&webview, *delta);
                true
            }
            WindowEvent::KeyboardInput { event, .. } if self.focused => {
                let event = keyboard_event_from_winit(event, self.modifiers);
                webview.notify_input_event(InputEvent::Keyboard(event));
                true
            }
            WindowEvent::Ime(ime) if self.focused => {
                self.compose(&webview, ime);
                true
            }
            _ => false,
        }
    }

    fn page_ui(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let Some(webview) = self.shown() else {
            return;
        };
        webview.paint();
        if let Some(draw) = self.state.screen.page.render_to_parent_callback() {
            ui.painter().add(egui::PaintCallback {
                rect,
                callback: Arc::new(CallbackFn::new(move |info, painter| {
                    let area = info.viewport_in_pixels();
                    draw(
                        painter.gl(),
                        Rect::new(
                            Point2D::new(area.left_px, area.from_bottom_px),
                            Size2D::new(area.width_px, area.height_px),
                        ),
                    );
                })),
            });
        }

        let dialogs = self.state.dialogs.take();
        let (here, mut elsewhere): (Vec<_>, Vec<_>) =
            dialogs.into_iter().partition(|(id, _)| *id == webview.id());
        for (id, dialog) in here {
            match dialog.show(ui, rect) {
                Some(dialog) => elsewhere.push((id, dialog)),
                None => self.state.waker.wake(),
            }
        }
        self.state.dialogs.borrow_mut().extend(elsewhere);
    }
}

impl State {
    fn send(&self, event: Event) {
        self.events.borrow_mut().push(event);
        self.waker.wake();
    }

    fn send_shortcut(&self, shortcut: Shortcut) {
        self.send(Event::Shortcut {
            tab: self.shown.get(),
            shortcut,
        });
    }

    fn tab_of(&self, webview: &WebView) -> Option<TabId> {
        let tabs = self.tabs.borrow();
        tabs.iter()
            .find(|(_, candidate)| candidate.id() == webview.id())
            .map(|(tab, _)| *tab)
    }

    fn report(&self, webview: &WebView, event: impl FnOnce(TabId) -> Event) {
        if let Some(tab) = self.tab_of(webview) {
            self.send(event(tab));
        }
    }

    fn has_dialog(&self, webview: WebViewId) -> bool {
        self.dialogs.borrow().iter().any(|(id, _)| *id == webview)
    }

    fn add_dialog(&self, webview: &WebView, dialog: Dialog) {
        self.window.set_cursor(CursorIcon::Default);
        self.dialogs.borrow_mut().push((webview.id(), dialog));
        self.send(Event::Repaint);
    }

    fn drop_dialogs(&self, webview: WebViewId) {
        // Dropping a dialog answers it, so it must happen outside the borrow.
        let dropped: Vec<_> = {
            let mut dialogs = self.dialogs.borrow_mut();
            dialogs.extract_if(.., |(id, _)| *id == webview).collect()
        };
        drop(dropped);
    }
}

impl WebViewDelegate for State {
    fn notify_new_frame_ready(&self, webview: WebView) {
        if self.tab_of(&webview) == self.shown.get() {
            self.window.request_redraw();
        }
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        self.report(&webview, |tab| Event::Title(tab, title.unwrap_or_default()));
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        self.report(&webview, |tab| Event::Url(tab, url.into()));
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        if matches!(status, LoadStatus::Started) {
            self.report(&webview, |tab| Event::Reading(tab, Shown::Page));
        }
        let loading = matches!(status, LoadStatus::Started | LoadStatus::HeadParsed);
        self.report(&webview, |tab| Event::Loading(tab, loading));
    }

    fn notify_history_changed(&self, webview: WebView, entries: Vec<Url>, current: usize) {
        self.report(&webview, |tab| Event::History {
            tab,
            back: current > 0,
            forward: current + 1 < entries.len(),
        });
    }

    fn notify_media_session_event(&self, webview: WebView, event: MediaSessionEvent) {
        if let MediaSessionEvent::PlaybackStateChange(state) = event {
            let playing = matches!(state, MediaSessionPlaybackState::Playing);
            self.report(&webview, |tab| Event::Audio(tab, playing));
        }
    }

    fn notify_fullscreen_state_changed(&self, webview: WebView, fullscreen: bool) {
        self.report(&webview, |tab| Event::Fullscreen(tab, fullscreen));
    }

    fn notify_closed(&self, webview: WebView) {
        self.report(&webview, Event::CloseTab);
    }

    fn notify_crashed(&self, webview: WebView, reason: String, _backtrace: Option<String>) {
        log::error!("a page crashed: {reason}");
        if let Some(tab) = self.tab_of(&webview) {
            let page = self.tabs.borrow_mut().remove(&tab);
            drop(page);
            self.drop_dialogs(webview.id());
            self.send(Event::Crashed(tab));
        }
    }

    fn notify_cursor_changed(&self, webview: WebView, cursor: Cursor) {
        if self.tab_of(&webview) != self.shown.get() || self.has_dialog(webview.id()) {
            return;
        }
        self.window
            .set_cursor_visible(!matches!(cursor, Cursor::None));
        self.window.set_cursor(cursor_icon(cursor));
    }

    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let token = self.next_popup.get();
        self.next_popup.set(token + 1);
        self.popups.borrow_mut().insert(token, request);
        self.send(Event::Popup {
            token,
            opener: self.tab_of(&parent),
            background: false,
        });
    }

    fn request_permission(&self, webview: WebView, request: PermissionRequest) {
        self.add_dialog(&webview, Dialog::Permission(request));
    }

    fn request_authentication(&self, webview: WebView, request: AuthenticationRequest) {
        self.add_dialog(&webview, Dialog::sign_in(request));
    }

    fn show_embedder_control(&self, webview: WebView, control: EmbedderControl) {
        match control {
            EmbedderControl::InputMethod(input) => {
                self.input_method.set(Some(input.id()));
                self.window.set_ime_allowed(true);
            }
            EmbedderControl::FilePicker(picker) => {
                // Opened from `poll`, because the file window blocks until it is closed.
                self.file_pickers.borrow_mut().push(picker);
                self.waker.wake();
            }
            control => {
                if let Some(dialog) = Dialog::from_control(control) {
                    self.add_dialog(&webview, dialog);
                }
            }
        }
    }

    fn hide_embedder_control(&self, _webview: WebView, control: EmbedderControlId) {
        if self.input_method.get() == Some(control) {
            self.input_method.set(None);
            self.window.set_ime_allowed(false);
        }
        let dropped: Vec<_> = {
            let mut dialogs = self.dialogs.borrow_mut();
            dialogs
                .extract_if(.., |(_, dialog)| dialog.is(control))
                .collect()
        };
        if !dropped.is_empty() {
            self.window.request_redraw();
        }
    }

    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        if !self.block_ads.get() || load.request().is_for_main_frame {
            return;
        }
        let page = webview.url().map(String::from).unwrap_or_default();
        let url = load.request().url.clone().into_url();
        if blocklist::blocks(&page, url.as_str()) {
            load.intercept(WebResourceResponse::new(url)).cancel();
        }
    }
}

#[cfg(windows)]
fn pick_files(mut picker: FilePicker, window: &Window) {
    let dialog = rfd::FileDialog::new().set_parent(window);
    let files = if picker.select_directory() {
        dialog.pick_folder().map(|folder| vec![folder])
    } else if picker.allow_select_multiple() {
        dialog.pick_files()
    } else {
        dialog.pick_file().map(|file| vec![file])
    };
    match files {
        Some(files) => {
            picker.select(&files);
            picker.submit();
        }
        None => picker.dismiss(),
    }
}

#[cfg(not(windows))]
fn pick_files(picker: FilePicker, _window: &Window) {
    picker.dismiss();
}

fn cursor_icon(cursor: Cursor) -> CursorIcon {
    match cursor {
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize | Cursor::WResize | Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NResize | Cursor::SResize | Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeResize | Cursor::SwResize | Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwResize | Cursor::SeResize | Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
        Cursor::Default | Cursor::None => CursorIcon::Default,
    }
}
