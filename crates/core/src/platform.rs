//! The few things that need the operating system directly.

pub use imp::*;

use crate::engine::PageRect;

/// Window class, used to find a running RustySearch window. The installer looks for it too.
pub fn window_class() -> String {
    instance_name("RustySearchWindow")
}

/// `RUSTYSEARCH_INSTANCE` gives a copy a name of its own. It can then run next to the usual one, which
/// lets tests run on a PC where RustySearch is in use. It needs a `RUSTYSEARCH_DATA` of its own too.
fn instance_name(name: &str) -> String {
    match std::env::var("RUSTYSEARCH_INSTANCE") {
        Ok(own) if !own.is_empty() => format!("{name}.{own}"),
        _ => name.to_owned(),
    }
}

/// The strip at the top of the window that stands in for a title bar, in physical pixels.
#[derive(Default)]
pub struct TitleBar {
    pub height: i32,
    /// Places with something to click. The rest of the strip moves the window.
    pub controls: Vec<PageRect>,
}

/// A line in a menu.
pub enum MenuItem {
    Entry { label: &'static str, enabled: bool },
    Separator,
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::{MenuItem, TitleBar};
    use crate::engine::Waker;
    use crate::store::WindowPlace;

    use winit::dpi::PhysicalPosition;
    use winit::window::WindowId;

    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, HLOCAL, HWND, LPARAM, LRESULT, LocalFree, POINT, RECT, WAIT_ABANDONED,
        WAIT_OBJECT_0, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAK, DWMWA_CLOAKED, DwmGetWindowAttribute, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PtInRect,
        RDW_NOINTERNALPAINT, RDW_VALIDATE, RedrawWindow, ScreenToClient,
    };
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest,
    };
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READWRITE,
    };
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::{
        CreateMutexW, OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex,
        SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_LBUTTON, VK_RBUTTON,
    };
    use windows::Win32::UI::Shell::{
        AL_EFFECTIVE, AT_URLPROTOCOL, ApplicationAssociationRegistration, DefSubclassProc,
        FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_UserPinned,
        IApplicationAssociationRegistration, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED,
        SHCNE_UPDATEITEM, SHCNF_IDLIST, SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath,
        SetWindowSubclass, ShellExecuteW, ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, FindWindowW, GW_HWNDNEXT, GWL_EXSTYLE,
        GWL_STYLE, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow,
        GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, HTCAPTION, HTCLIENT, HTTOP, IsIconic,
        IsWindowVisible, IsZoomed, MB_ICONERROR, MB_OK, MF_ENABLED, MF_GRAYED, MF_SEPARATOR,
        MF_STRING, MessageBoxW, NCCALCSIZE_PARAMS, PostMessageW, SM_CXPADDEDBORDER, SM_CYSIZEFRAME,
        SM_SWAPBUTTON, SMTO_ABORTIFHUNG, SW_HIDE, SW_RESTORE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED,
        SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SendMessageTimeoutW, SetForegroundWindow, SetWindowPlacement, SetWindowPos, ShowWindow,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOWPLACEMENT, WM_COPYDATA, WM_MOUSEMOVE,
        WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WPF_RESTORETOMAXIMIZED, WS_EX_TRANSPARENT,
        WS_THICKFRAME, WindowFromPoint,
    };
    use windows::core::{BOOL, GUID, HSTRING, Interface, PCSTR, PCWSTR, w};

    /// Encrypts data so that only this Windows user can read it.
    pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
        let input = blob(data);
        let mut output = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?;
            Ok(take_blob(output))
        }
    }

    pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
        let input = blob(data);
        let mut output = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?;
            Ok(take_blob(output))
        }
    }

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr().cast_mut(),
        }
    }

    /// Copies a blob that Windows allocated, then frees it.
    unsafe fn take_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        unsafe {
            let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(blob.pbData.cast())));
            bytes
        }
    }

    /// Private memory of this process and every process it started, in bytes.
    pub fn memory_usage() -> Option<u64> {
        let mut processes = Vec::new();
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                processes.push((entry.th32ProcessID, entry.th32ParentProcessID));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }

        let mut family = HashSet::from([std::process::id()]);
        loop {
            let before = family.len();
            for (process, parent) in &processes {
                if family.contains(parent) {
                    family.insert(*process);
                }
            }
            if family.len() == before {
                break;
            }
        }
        Some(family.into_iter().filter_map(private_bytes).sum())
    }

    fn private_bytes(process: u32) -> Option<u64> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
            let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
            let result = GetProcessMemoryInfo(
                handle,
                ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            );
            let _ = CloseHandle(handle);
            result.ok().map(|()| counters.PrivateUsage as u64)
        }
    }

    /// Held for as long as this copy of RustySearch runs.
    pub struct InstanceGuard(HANDLE);

    impl InstanceGuard {
        pub fn release(self) {
            unsafe {
                let _ = ReleaseMutex(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Returns `None` if another copy is still running after `wait_ms`.
    pub fn claim_instance(wait_ms: u32) -> Option<InstanceGuard> {
        unsafe {
            let name = HSTRING::from(super::instance_name("Local\\RustySearch.Instance"));
            let mutex = CreateMutexW(None, false, &name).ok()?;
            // Abandoned means the previous owner crashed, so the claim is ours.
            let state = WaitForSingleObject(mutex, wait_ms);
            if state == WAIT_OBJECT_0 || state == WAIT_ABANDONED {
                return Some(InstanceGuard(mutex));
            }
            let _ = CloseHandle(mutex);
            None
        }
    }

    /// Whether the installer is running. Its script creates this mutex.
    pub fn is_installing() -> bool {
        unsafe {
            OpenMutexW(
                SYNCHRONIZATION_SYNCHRONIZE,
                false,
                w!("Local\\RustySearch.Setup"),
            )
            .is_ok_and(|mutex| CloseHandle(mutex).is_ok())
        }
    }

    /// Marks a message as an address from another copy of RustySearch.
    const LINK: usize = 0x5253_4c4b;
    const LONGEST_LINK: usize = 64 * 1024;

    /// Brings the running copy to the front, and has it open `url`.
    pub fn show_running_instance(url: Option<&str>) {
        let class = HSTRING::from(super::window_class());
        // A copy that is only just starting has no window yet.
        for _ in 0..50 {
            if let Ok(window) = unsafe { FindWindowW(&class, PCWSTR::null()) } {
                unsafe {
                    if IsIconic(window).as_bool() {
                        let _ = ShowWindow(window, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(window);
                    if let Some(url) = url {
                        send_link(window, url);
                    }
                }
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    unsafe fn send_link(window: HWND, url: &str) {
        let data = COPYDATASTRUCT {
            dwData: LINK,
            cbData: url.len() as u32,
            lpData: url.as_ptr().cast_mut().cast(),
        };
        unsafe {
            SendMessageTimeoutW(
                window,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(&raw const data as isize),
                SMTO_ABORTIFHUNG,
                5000,
                None,
            );
        }
    }

    /// Addresses that other copies sent and that nobody has opened yet.
    #[derive(Default)]
    struct Links {
        waker: Option<Waker>,
        waiting: Vec<String>,
    }

    /// Wakes the event loop whenever [`take_links`] has something new.
    pub fn listen_for_links(waker: Waker) {
        LINKS.with_borrow_mut(|links| links.waker = Some(waker));
    }

    pub fn take_links() -> Vec<String> {
        LINKS.with_borrow_mut(|links| std::mem::take(&mut links.waiting))
    }

    /// Reads a message of [`send_link`]. Any program can send one, so nothing in it is certain.
    unsafe fn receive_link(data: *const COPYDATASTRUCT) -> bool {
        let Some(data) = (unsafe { data.as_ref() }) else {
            return false;
        };
        let length = data.cbData as usize;
        if data.dwData != LINK || data.lpData.is_null() || length > LONGEST_LINK {
            return false;
        }
        let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), length) };
        let Ok(url) = std::str::from_utf8(bytes) else {
            return false;
        };
        LINKS.with_borrow_mut(|links| {
            links.waiting.push(url.to_owned());
            if let Some(waker) = &links.waker {
                waker.wake();
            }
        });
        true
    }

    /// Shows an icon of this program on its window and in the taskbar.
    pub fn set_window_icon(window: &winit::window::Window, icon: u16) {
        use winit::dpi::PhysicalSize;
        use winit::platform::windows::{IconExtWindows, WindowExtWindows};
        use winit::window::Icon;
        let load = |points: f64| {
            let size = (points * window.scale_factor()).round() as u32;
            Icon::from_resource(icon, Some(PhysicalSize::new(size, size)))
                .inspect_err(|error| log::error!("could not load icon {icon}: {error}"))
                .ok()
        };
        window.set_window_icon(load(16.0));
        window.set_taskbar_icon(load(32.0));
    }

    /// Held while shortcuts are written.
    static CHANGING_SHORTCUTS: Mutex<()> = Mutex::new(());

    /// Waits until no shortcut is being written, and lets no more be. The program is about to end, which
    /// could leave half a file behind.
    pub fn finish_shortcuts() {
        std::mem::forget(CHANGING_SHORTCUTS.lock());
    }

    /// Gives every shortcut to `program` one of its icons, in the background.
    pub fn set_shortcut_icon(program: PathBuf, icon: u16) {
        // Someone who tries several icons quickly must end up with the last one.
        static WANTED: AtomicU16 = AtomicU16::new(0);
        WANTED.store(icon, Ordering::SeqCst);
        thread::spawn(move || unsafe {
            let _changing = CHANGING_SHORTCUTS.lock();
            let icon = WANTED.load(Ordering::SeqCst);
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
            let mut changed = false;
            for shortcut in shortcuts() {
                match change_shortcut(&shortcut, &program, icon) {
                    Ok(new) => changed |= new,
                    Err(error) => log::error!("could not change {}: {error}", shortcut.display()),
                }
            }
            if changed {
                // Has Windows load icons again instead of using the pictures it kept.
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
            CoUninitialize();
        });
    }

    /// The shortcuts on the desktop, in the Start menu and on the taskbar.
    fn shortcuts() -> Vec<PathBuf> {
        let pinned = known_folder(&FOLDERID_UserPinned).map(|folder| folder.join("TaskBar"));
        let folders = [
            known_folder(&FOLDERID_Desktop),
            known_folder(&FOLDERID_Programs),
            pinned,
        ];
        folders
            .into_iter()
            .flatten()
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flat_map(|files| files.flatten().map(|file| file.path()))
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
            })
            .collect()
    }

    fn known_folder(folder: &GUID) -> Option<PathBuf> {
        unsafe {
            let path = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
            let folder = path.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(path.0.cast()));
            folder
        }
    }

    /// Leaves shortcuts to other programs alone. Returns whether this one had another icon.
    unsafe fn change_shortcut(
        shortcut: &Path,
        program: &Path,
        icon: u16,
    ) -> windows::core::Result<bool> {
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            let path = HSTRING::from(shortcut);
            file.Load(&path, STGM_READWRITE)?;

            let mut buffer = [0u16; 1024];
            link.GetPath(&mut buffer, ptr::null_mut(), 0)?;
            let target = text(&buffer);
            if !target.eq_ignore_ascii_case(&program.to_string_lossy()) {
                return Ok(false);
            }
            // Windows takes a number below zero as the number of a resource.
            let wanted = -i32::from(icon);
            let mut current = 0;
            link.GetIconLocation(&mut buffer, &mut current)?;
            if current == wanted && text(&buffer).eq_ignore_ascii_case(&target) {
                return Ok(false);
            }
            link.SetIconLocation(&HSTRING::from(target), wanted)?;
            file.Save(&path, true)?;
            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW,
                Some(path.as_ptr().cast()),
                None,
            );
            Ok(true)
        }
    }

    /// The text up to the zero that ends it.
    fn text(buffer: &[u16]) -> String {
        let length = buffer.iter().position(|unit| *unit == 0);
        String::from_utf16_lossy(&buffer[..length.unwrap_or(buffer.len())])
    }

    /// Whether links from other apps open in RustySearch. `None` if Windows does not say.
    pub fn is_default_browser() -> Option<bool> {
        let current = unsafe {
            let known: windows::core::Result<IApplicationAssociationRegistration> =
                CoCreateInstance(
                    &ApplicationAssociationRegistration,
                    None,
                    CLSCTX_INPROC_SERVER,
                );
            known.and_then(|known| {
                let name = known.QueryCurrentDefault(w!("https"), AT_URLPROTOCOL, AL_EFFECTIVE)?;
                let current = name.to_string();
                CoTaskMemFree(Some(name.0.cast()));
                Ok(current.unwrap_or_default())
            })
        };
        match current {
            // The name that the installer registers.
            Ok(current) => Some(current == "RustySearchPage"),
            Err(error) => {
                log::warn!("could not read the default browser: {error}");
                None
            }
        }
    }

    /// Opens the page of Windows Settings where the user can pick the default browser.
    pub fn open_default_apps() {
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:defaultapps?registeredAppUser=RustySearch"),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    fn handle(window: &winit::window::Window) -> Option<HWND> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    /// Shows a menu at the mouse pointer, and waits for the position of the chosen item. It is a
    /// menu of Windows itself, because ours would end up behind the web page.
    pub fn show_menu(
        window: &winit::window::Window,
        dark: bool,
        items: &[MenuItem],
    ) -> Option<usize> {
        let window = handle(window)?;
        unsafe {
            set_menu_theme(dark);
            let menu = CreatePopupMenu().ok()?;
            for (index, item) in items.iter().enumerate() {
                let result = match item {
                    MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
                    MenuItem::Entry { label, enabled } => {
                        let state = if *enabled { MF_ENABLED } else { MF_GRAYED };
                        let label = HSTRING::from(*label);
                        AppendMenuW(menu, MF_STRING | state, index + 1, &label)
                    }
                };
                if let Err(error) = result {
                    log::error!("could not add to the menu: {error}");
                }
            }
            // winit puts off redraws while it waits for us, and would keep a processor core busy
            // with that until the menu is closed.
            let done = RDW_VALIDATE | RDW_NOINTERNALPAINT;
            let _ = RedrawWindow(Some(window), None, None, done);
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            let chosen = TrackPopupMenu(menu, flags, point.x, point.y, None, window, None);
            let _ = DestroyMenu(menu);
            // The menu took the pointer away. Without this, a click at the same spot would be lost.
            if GetCursorPos(&mut point).is_ok() && WindowFromPoint(point) == window {
                let _ = ScreenToClient(window, &mut point);
                let place = (point.y << 16) | (point.x & 0xffff);
                let place = LPARAM(place as isize);
                let _ = PostMessageW(Some(window), WM_MOUSEMOVE, WPARAM(0), place);
            }
            usize::try_from(chosen.0).ok()?.checked_sub(1)
        }
    }

    /// Windows has dark menus since 2019, but only offers them through functions without a name.
    /// Without them, menus stay light.
    unsafe fn set_menu_theme(dark: bool) {
        const SET_PREFERRED_APP_MODE: usize = 135;
        const FLUSH_MENU_THEMES: usize = 136;
        const FORCE_DARK: i32 = 2;
        const FORCE_LIGHT: i32 = 3;
        unsafe {
            let library = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32);
            let Ok(library) = library else {
                return;
            };
            let find = |number: usize| GetProcAddress(library, PCSTR(number as *const u8));
            if let Some(set) = find(SET_PREFERRED_APP_MODE)
                && let Some(flush) = find(FLUSH_MENU_THEMES)
            {
                type Set = unsafe extern "system" fn(i32) -> i32;
                type Flush = unsafe extern "system" fn();
                let set = std::mem::transmute::<unsafe extern "system" fn() -> isize, Set>(set);
                let flush =
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, Flush>(flush);
                set(if dark { FORCE_DARK } else { FORCE_LIGHT });
                flush();
            }
        }
    }

    thread_local! {
        /// By window handle.
        static TITLE_BARS: RefCell<HashMap<isize, TitleBar>> = RefCell::default();
        static LINKS: RefCell<Links> = RefCell::default();
    }

    /// Gives the area of the title bar to the window's own content. The borders and the shadow
    /// stay, and so does everything Windows does when a title bar is dragged or double-clicked.
    pub fn remove_title_bar(window: &winit::window::Window) {
        let Some(window) = handle(window) else {
            return;
        };
        unsafe {
            if SetWindowSubclass(window, Some(title_bar_proc), 1, 0).as_bool() {
                let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(window, None, 0, 0, 0, 0, keep | SWP_FRAMECHANGED);
            }
        }
    }

    /// Where the window is, or where it goes back to if it is maximised or minimised.
    pub fn window_place(window: &winit::window::Window) -> Option<WindowPlace> {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowPlacement(handle(window)?, &mut placement) }
            .inspect_err(|error| log::error!("could not tell where the window is: {error}"))
            .ok()?;
        let area = placement.rcNormalPosition;
        let show = placement.showCmd as i32;
        Some(WindowPlace {
            left: area.left,
            top: area.top,
            right: area.right,
            bottom: area.bottom,
            maximized: show == SW_SHOWMAXIMIZED.0
                || show == SW_SHOWMINIMIZED.0 && placement.flags.contains(WPF_RESTORETOMAXIMIZED),
        })
    }

    /// Moves a window that is not shown yet. Windows brings it back into view if its screen is gone.
    pub fn place_window(window: &winit::window::Window, place: WindowPlace) {
        let Some(handle) = handle(window) else {
            return;
        };
        let placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: SW_HIDE.0 as u32,
            rcNormalPosition: RECT {
                left: place.left,
                top: place.top,
                right: place.right,
                bottom: place.bottom,
            },
            ..Default::default()
        };
        // Moving to a screen with another scale changes the size, so that takes a second time.
        for _ in 0..2 {
            if let Err(error) = unsafe { SetWindowPlacement(handle, &placement) } {
                log::error!("could not put the window back: {error}");
                return;
            }
        }
    }

    /// Keeps the window out of sight until [`uncover_window`], but shown as far as Windows can tell.
    /// Windows throws away what is drawn in a hidden window, and shows it white at first.
    pub fn cover_window(window: &winit::window::Window, place: Option<WindowPlace>) {
        if handle(window).is_some_and(|handle| cloak(handle, true)) {
            window.set_visible(true);
            if place.is_some_and(|place| place.maximized) {
                window.set_maximized(true);
            }
        }
    }

    /// Shows the window, now that something is drawn in it.
    pub fn uncover_window(window: &winit::window::Window, place: Option<WindowPlace>) {
        window.set_visible(true);
        if place.is_some_and(|place| place.maximized) {
            window.set_maximized(true);
        }
        if let Some(handle) = handle(window) {
            cloak(handle, false);
        }
    }

    /// Keeps a window off the screen, although it counts as shown.
    fn cloak(window: HWND, cloaked: bool) -> bool {
        let value = BOOL::from(cloaked);
        let size = size_of::<BOOL>() as u32;
        unsafe { DwmSetWindowAttribute(window, DWMWA_CLOAK, (&raw const value).cast(), size) }
            .inspect_err(|error| log::error!("could not cloak the window: {error}"))
            .is_ok()
    }

    pub fn set_title_bar(window: &winit::window::Window, title_bar: TitleBar) {
        if let Some(window) = handle(window) {
            TITLE_BARS.with_borrow_mut(|bars| bars.insert(window.0 as isize, title_bar));
        }
    }

    /// Where the mouse pointer is on the desktop.
    pub fn pointer() -> Option<PhysicalPosition<i32>> {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }.ok()?;
        Some(PhysicalPosition::new(point.x, point.y))
    }

    /// How long ago the mouse or keyboard was used, if this window is the one in use.
    pub fn unused_for(window: &winit::window::Window) -> Option<Duration> {
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if handle(window)? != GetForegroundWindow() || !GetLastInputInfo(&mut last).as_bool() {
                return None;
            }
            // Both count milliseconds and start over after 49 days.
            let milliseconds = GetTickCount().wrapping_sub(last.dwTime);
            Some(Duration::from_millis(milliseconds.into()))
        }
    }

    /// Whether the main mouse button is down at this moment.
    pub fn mouse_held() -> bool {
        unsafe {
            // This tells about the real buttons, which people can swap.
            let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
                VK_RBUTTON
            } else {
                VK_LBUTTON
            };
            GetAsyncKeyState(i32::from(button.0)) < 0
        }
    }

    /// The window that someone would see at a point if `window` was not there.
    pub fn window_below(
        window: &winit::window::Window,
        point: PhysicalPosition<i32>,
    ) -> Option<WindowId> {
        let point = POINT {
            x: point.x,
            y: point.y,
        };
        let mut next = handle(window)?;
        unsafe {
            loop {
                next = GetWindow(next, GW_HWNDNEXT).ok()?;
                let mut area = RECT::default();
                // Overlays that let clicks through cover the whole screen, and nobody sees them.
                let overlay =
                    GetWindowLongPtrW(next, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
                if !overlay
                    && IsWindowVisible(next).as_bool()
                    && !IsIconic(next).as_bool()
                    && !is_cloaked(next)
                    && GetWindowRect(next, &mut area).is_ok()
                    && PtInRect(&area, point).as_bool()
                {
                    return Some(WindowId::from(next.0 as u64));
                }
            }
        }
    }

    /// Windows of other desktops, and of apps that wait in the background, count as visible.
    fn is_cloaked(window: HWND) -> bool {
        let mut cloaked = 0u32;
        let size = size_of::<u32>() as u32;
        let value = (&raw mut cloaked).cast();
        unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, value, size) }.is_ok() && cloaked != 0
    }

    unsafe extern "system" fn title_bar_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        unsafe {
            // Full screen takes the border away, and then there is no title bar to replace.
            let framed = GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
            match message {
                WM_NCCALCSIZE if framed && wparam.0 != 0 => {
                    let area = &raw mut (*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    let top = (*area).top;
                    let result = DefSubclassProc(window, message, wparam, lparam);
                    (*area).top = top;
                    // A maximised window reaches past the edges of the screen by its border.
                    if IsZoomed(window).as_bool() {
                        (*area).top += border(window);
                    }
                    result
                }
                WM_NCHITTEST if framed => {
                    let result = DefSubclassProc(window, message, wparam, lparam);
                    if result.0 != HTCLIENT as isize {
                        return result;
                    }
                    let mut point = POINT {
                        x: i32::from(lparam.0 as i16),
                        y: i32::from((lparam.0 >> 16) as i16),
                    };
                    let _ = ScreenToClient(window, &mut point);
                    LRESULT(hit(window, point) as isize)
                }
                WM_COPYDATA if receive_link(lparam.0 as *const COPYDATASTRUCT) => LRESULT(1),
                WM_NCDESTROY => {
                    TITLE_BARS.with_borrow_mut(|bars| bars.remove(&(window.0 as isize)));
                    DefSubclassProc(window, message, wparam, lparam)
                }
                _ => DefSubclassProc(window, message, wparam, lparam),
            }
        }
    }

    /// What lies under a point in the window's content.
    fn hit(window: HWND, point: POINT) -> u32 {
        let (on_control, on_strip) = TITLE_BARS.with_borrow(|bars| {
            let Some(title_bar) = bars.get(&(window.0 as isize)) else {
                return (false, false);
            };
            let on_control = title_bar.controls.iter().any(|rect| {
                (rect.x..rect.x + rect.width).contains(&point.x)
                    && (rect.y..rect.y + rect.height).contains(&point.y)
            });
            (on_control, point.y < title_bar.height)
        });
        let maximized = unsafe { IsZoomed(window).as_bool() };
        // Windows resizes at the other edges by itself, a little outside the window.
        let on_edge = !maximized && point.y < border(window) / 2;
        // At the top of the screen, as in a window that fills half of it, the pointer stops at the
        // edge. There the tabs are worth more than resizing, which still works next to them.
        if on_edge && !(on_control && at_screen_top(window)) {
            HTTOP
        } else if on_strip && !on_control {
            HTCAPTION
        } else {
            HTCLIENT
        }
    }

    fn at_screen_top(window: HWND) -> bool {
        let mut area = RECT::default();
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let nearest = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            GetWindowRect(window, &mut area).is_ok()
                && GetMonitorInfoW(nearest, &mut monitor).as_bool()
                && area.top == monitor.rcMonitor.top
        }
    }

    /// How thick the invisible resize border is.
    fn border(window: HWND) -> i32 {
        unsafe {
            let dpi = GetDpiForWindow(window);
            GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
                + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        }
    }

    struct Http(*mut c_void);

    impl Http {
        fn new(handle: *mut c_void) -> io::Result<Self> {
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle))
        }
    }

    impl Drop for Http {
        fn drop(&mut self) {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// Downloads an address. Blocks, so call it from a thread of its own.
    pub fn fetch(url: &str, to: &mut dyn io::Write) -> io::Result<()> {
        let url = url::Url::parse(url).map_err(io::Error::other)?;
        let host = HSTRING::from(url.host_str().unwrap_or_default());
        let port = url.port_or_known_default().unwrap_or_default();
        let path = HSTRING::from(&url[url::Position::BeforePath..url::Position::AfterQuery]);
        let secure = match url.scheme() {
            "http" => WINHTTP_OPEN_REQUEST_FLAGS(0),
            _ => WINHTTP_FLAG_SECURE,
        };
        unsafe {
            let session = Http::new(WinHttpOpen(
                w!("RustySearch"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            let connection = Http::new(WinHttpConnect(session.0, &host, port, 0))?;
            let request = Http::new(WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                &path,
                PCWSTR::null(),
                PCWSTR::null(),
                ptr::null(),
                secure,
            ))?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, ptr::null_mut())?;

            let mut status = 0u32;
            let mut size = size_of_val(&status) as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut size,
                ptr::null_mut(),
            )?;
            if status != 200 {
                return Err(io::Error::other(format!("{url} answered {status}")));
            }
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0;
                let length = buffer.len() as u32;
                WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), length, &mut read)?;
                if read == 0 {
                    return Ok(());
                }
                to.write_all(&buffer[..read as usize])?;
            }
        }
    }

    pub fn alert(message: &str) {
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(message),
                w!("RustySearch"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

/// Enough to develop on Linux. RustySearch ships for Windows only.
#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::path::PathBuf;
    use std::time::Duration;

    use super::{MenuItem, TitleBar};
    use crate::engine::Waker;
    use crate::store::WindowPlace;

    use winit::dpi::PhysicalPosition;
    use winit::window::WindowId;

    pub fn window_place(_window: &winit::window::Window) -> Option<WindowPlace> {
        None
    }

    pub fn place_window(_window: &winit::window::Window, _place: WindowPlace) {}

    pub fn cover_window(_window: &winit::window::Window, _place: Option<WindowPlace>) {}

    pub fn uncover_window(window: &winit::window::Window, _place: Option<WindowPlace>) {
        window.set_visible(true);
    }

    pub fn remove_title_bar(_window: &winit::window::Window) {}

    pub fn set_title_bar(_window: &winit::window::Window, _title_bar: TitleBar) {}

    pub fn pointer() -> Option<PhysicalPosition<i32>> {
        None
    }

    pub fn unused_for(_window: &winit::window::Window) -> Option<Duration> {
        None
    }

    pub fn mouse_held() -> bool {
        false
    }

    pub fn window_below(
        _window: &winit::window::Window,
        _point: PhysicalPosition<i32>,
    ) -> Option<WindowId> {
        None
    }

    pub fn fetch(_url: &str, _to: &mut dyn io::Write) -> io::Result<()> {
        Err(io::Error::other("updates are only for Windows"))
    }

    pub fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
        Ok(data.to_vec())
    }

    pub fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
        Ok(data.to_vec())
    }

    pub fn memory_usage() -> Option<u64> {
        None
    }

    pub struct InstanceGuard;

    impl InstanceGuard {
        pub fn release(self) {}
    }

    pub fn claim_instance(_wait_ms: u32) -> Option<InstanceGuard> {
        Some(InstanceGuard)
    }

    pub fn is_installing() -> bool {
        false
    }

    pub fn show_running_instance(_url: Option<&str>) {}

    pub fn listen_for_links(_waker: Waker) {}

    pub fn take_links() -> Vec<String> {
        Vec::new()
    }

    pub fn set_window_icon(_window: &winit::window::Window, _icon: u16) {}

    pub fn set_shortcut_icon(_program: PathBuf, _icon: u16) {}

    pub fn finish_shortcuts() {}

    pub fn is_default_browser() -> Option<bool> {
        None
    }

    pub fn open_default_apps() {}

    pub fn show_menu(
        _window: &winit::window::Window,
        _dark: bool,
        _items: &[MenuItem],
    ) -> Option<usize> {
        None
    }

    pub fn alert(message: &str) {
        eprintln!("{message}");
    }
}
