//! The few things that need the operating system directly.

pub use imp::*;

use crate::engine::PageRect;

/// Window class, used to find a running RustySearch window.
pub const WINDOW_CLASS: &str = "RustySearchWindow";

/// The strip at the top of the window that stands in for a title bar, in physical pixels.
#[derive(Default)]
pub struct TitleBar {
    pub height: i32,
    /// Places with something to click. The rest of the strip moves the window.
    pub controls: Vec<PageRect>,
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::io;
    use std::ptr;

    use super::TitleBar;

    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, HLOCAL, HWND, LPARAM, LRESULT, LocalFree, POINT, WAIT_ABANDONED,
        WAIT_OBJECT_0, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest,
    };
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::{
        CreateMutexW, OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex,
        SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GWL_STYLE, GetWindowLongPtrW, HTCAPTION, HTCLIENT, HTTOP, IsIconic, IsZoomed,
        MB_ICONERROR, MB_OK, MessageBoxW, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CYSIZEFRAME,
        SW_RESTORE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SetForegroundWindow, SetWindowPos, ShowWindow, WM_NCCALCSIZE, WM_NCHITTEST, WS_THICKFRAME,
    };
    use windows::core::{HSTRING, PCWSTR, w};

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
            let mutex = CreateMutexW(None, false, w!("Local\\RustySearch.Instance")).ok()?;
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

    pub fn show_running_instance() {
        unsafe {
            let class = HSTRING::from(super::WINDOW_CLASS);
            if let Ok(window) = FindWindowW(&class, PCWSTR::null()) {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            }
        }
    }

    thread_local! {
        static TITLE_BAR: RefCell<TitleBar> = RefCell::default();
    }

    /// Gives the area of the title bar to the window's own content. The borders and the shadow
    /// stay, and so does everything Windows does when a title bar is dragged or double-clicked.
    pub fn remove_title_bar(window: &winit::window::Window) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let window = HWND(handle.hwnd.get() as *mut _);
        unsafe {
            if SetWindowSubclass(window, Some(title_bar_proc), 1, 0).as_bool() {
                let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(window, None, 0, 0, 0, 0, keep | SWP_FRAMECHANGED);
            }
        }
    }

    pub fn set_title_bar(title_bar: TitleBar) {
        TITLE_BAR.set(title_bar);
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
                _ => DefSubclassProc(window, message, wparam, lparam),
            }
        }
    }

    /// What lies under a point in the window's content.
    fn hit(window: HWND, point: POINT) -> u32 {
        let maximized = unsafe { IsZoomed(window).as_bool() };
        // Windows resizes at the other edges by itself, a little outside the window.
        if !maximized && point.y < border(window) / 2 {
            return HTTOP;
        }
        TITLE_BAR.with_borrow(|title_bar| {
            let on_control = title_bar.controls.iter().any(|rect| {
                (rect.x..rect.x + rect.width).contains(&point.x)
                    && (rect.y..rect.y + rect.height).contains(&point.y)
            });
            if point.y < title_bar.height && !on_control {
                HTCAPTION
            } else {
                HTCLIENT
            }
        })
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

    use super::TitleBar;

    pub fn remove_title_bar(_window: &winit::window::Window) {}

    pub fn set_title_bar(_title_bar: TitleBar) {}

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

    pub fn show_running_instance() {}

    pub fn alert(message: &str) {
        eprintln!("{message}");
    }
}
