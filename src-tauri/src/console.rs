//! Console output for `--selftest` and `--dump`.
//!
//! Release builds use the Windows GUI subsystem, so a console is not attached
//! automatically. Prefer an existing stdout handle (cmd redirection, Git Bash
//! pipes), then the parent console, then a newly allocated console.

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, WriteFile, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    AllocConsole, AttachConsole, GetStdHandle, WriteConsoleW, ATTACH_PARENT_PROCESS,
    STD_OUTPUT_HANDLE,
};

pub struct Console {
    handle: HANDLE,
    owns_handle: bool,
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn invalid_handle(handle: HANDLE) -> bool {
    handle as usize == 0 || handle == INVALID_HANDLE_VALUE
}

impl Console {
    pub fn attach() -> Self {
        // Use an inherited stdout handle when the caller redirected it.
        let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if !invalid_handle(stdout) {
            return Self {
                handle: stdout,
                owns_handle: false,
            };
        }

        // Attach to the parent console (cmd.exe, PowerShell, Windows Terminal).
        unsafe {
            if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                AllocConsole();
            }
        }

        let conout = wide("CONOUT$");
        let handle = unsafe {
            CreateFileW(
                conout.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                0 as HANDLE,
            )
        };
        if invalid_handle(handle) {
            return Self {
                handle: 0 as HANDLE,
                owns_handle: false,
            };
        }
        Self {
            handle,
            owns_handle: true,
        }
    }

    pub fn line(&self, text: &str) {
        if invalid_handle(self.handle) {
            return;
        }

        let mut with_newline = String::with_capacity(text.len() + 2);
        with_newline.push_str(text);
        with_newline.push_str("\r\n");

        let units: Vec<u16> = with_newline.encode_utf16().collect();
        let mut written = 0u32;
        let ok = unsafe {
            WriteConsoleW(
                self.handle,
                units.as_ptr(),
                units.len() as u32,
                &mut written,
                std::ptr::null(),
            )
        };
        if ok != 0 {
            return;
        }

        let bytes = with_newline.as_bytes();
        let mut written_bytes = 0u32;
        unsafe {
            WriteFile(
                self.handle,
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written_bytes,
                std::ptr::null_mut(),
            );
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        if self.owns_handle && !invalid_handle(self.handle) {
            unsafe { CloseHandle(self.handle) };
        }
    }
}
