//! Starts WebView2 before there is a window, so that both get ready at the same time.
//!
//! WebView2's processes take several times as long to start as our window, and nothing can be loaded
//! until they run. They only start with the first controller. So this makes one as soon as the window
//! exists, for the first page to take, and gets everything ready for that before.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rustysearch_core::opening;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    TranslateMessage,
};
use windows::core::{HSTRING, PCWSTR, Result};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// WebView2 answers within a few milliseconds. If not, it starts in the usual way, with the window.
const LIMIT: Duration = Duration::from_millis(100);

/// What to do with a new controller, or with the error if there is none.
pub type Created = Box<dyn FnOnce(Result<()>, Option<ICoreWebView2Controller>) -> Result<()>>;

/// WebView2 as it was started before the engine was there.
pub struct Ahead {
    pub environment: ICoreWebView2Environment,
    pub spare: Rc<Spare>,
}

/// What [`Ahead`] starts with. Its window can come right after.
pub struct Ready(ICoreWebView2Environment);

impl Ready {
    /// Must run on the thread of the window, and before that exists.
    pub fn new(data: &Path) -> Option<Self> {
        // winit does the same for its first window. This is never undone, as the thread needs it until
        // the program ends.
        if let Err(error) = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok() {
            log::error!("could not start WebView2 early: {error}");
            return None;
        }
        let answered = Rc::new(Cell::new(false));
        let environment = Rc::new(RefCell::new(None));
        let handler = {
            let (answered, environment) = (answered.clone(), environment.clone());
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, new| {
                answered.set(true);
                environment.replace(new);
                result
            }))
        };
        // Errors come up again when the first page asks for WebView2, which tells the user.
        create_environment(data, &handler).ok()?;
        wait(&answered);
        let environment = environment.take()?;
        opening::note("WebView2 answered");
        Some(Self(environment))
    }

    /// Starts the processes. They get ready while the window is decorated and drawn.
    pub fn start(self, window: &Window) -> Option<Ahead> {
        let handle = window_handle(window).ok()?;
        let environment = self.0;
        let spare = Rc::new(Spare(RefCell::new(State::Coming)));
        let arriving = spare.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller| arriving.arrived(result, controller),
        ));
        unsafe { environment.CreateCoreWebView2Controller(handle, &handler) }.ok()?;
        Some(Ahead { environment, spare })
    }
}

enum State {
    Coming,
    /// The first page already wants it.
    Wanted(Created),
    Here(Result<()>, Option<ICoreWebView2Controller>),
    Gone,
}

/// A controller that has no page yet.
pub struct Spare(RefCell<State>);

impl Spare {
    fn arrived(
        &self,
        result: Result<()>,
        controller: Option<ICoreWebView2Controller>,
    ) -> Result<()> {
        match self.0.replace(State::Gone) {
            State::Wanted(created) => created(result, controller),
            _ => {
                self.0.replace(State::Here(result, controller));
                Ok(())
            }
        }
    }

    /// Hands the controller over, now or as soon as it is there. Only works once.
    pub fn take(&self, created: Created) -> Result<()> {
        let state = self.0.replace(State::Gone);
        match state {
            State::Here(result, controller) => created(result, controller),
            _ => {
                self.0.replace(State::Wanted(created));
                Ok(())
            }
        }
    }
}

pub fn window_handle(window: &Window) -> std::result::Result<HWND, String> {
    let handle = window.window_handle().map_err(|error| error.to_string())?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(HWND(handle.hwnd.get() as *mut _)),
        _ => Err("not a Windows window".into()),
    }
}

pub fn create_environment(
    data: &Path,
    handler: &ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler,
) -> Result<()> {
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_are_browser_extensions_enabled(true);
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data),
            &ICoreWebView2EnvironmentOptions::from(options),
            handler,
        )
    }
}

/// Handles messages until the answer is there, because it comes as one.
fn wait(answered: &Cell<bool>) {
    let started = Instant::now();
    while !answered.get() {
        let left = LIMIT.saturating_sub(started.elapsed());
        if left.is_zero() {
            log::warn!("WebView2 did not answer in time");
            return;
        }
        unsafe {
            MsgWaitForMultipleObjects(None, false, left.as_millis() as u32, QS_ALLINPUT);
            let mut message = MSG::default();
            while !answered.get() && PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
