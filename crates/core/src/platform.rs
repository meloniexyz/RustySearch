//! The few things that need the operating system directly.

pub use imp::*;

/// Window class, used to find a running RustySearch window.
pub const WINDOW_CLASS: &str = "RustySearchWindow";

#[cfg(windows)]
mod imp {
    use std::collections::HashSet;
    use std::io;
    use std::ptr;

    use windows::Win32::Foundation::{
        CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_ABANDONED, WAIT_OBJECT_0,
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
        CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex,
        WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, MB_ICONERROR, MB_OK, MessageBoxW, SW_RESTORE, SetForegroundWindow,
        ShowWindow,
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

    pub fn show_running_instance() {}

    pub fn alert(message: &str) {
        eprintln!("{message}");
    }
}
