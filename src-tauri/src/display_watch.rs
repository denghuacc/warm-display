//! Watch `WM_DISPLAYCHANGE` through a hidden top-level window.
//!
//! The window must be top-level (not `HWND_MESSAGE`) because Windows does not
//! broadcast display changes to message-only windows. A polling worker adds a
//! short debounce so resolution changes and monitor plug/unplug bursts produce
//! one re-enumeration instead of many.

use std::mem::zeroed;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
    TranslateMessage, MSG, WM_DISPLAYCHANGE, WNDCLASSW, WS_POPUP,
};

use crate::controller::{self, SharedState};
use crate::logging;

static DISPLAY_CHANGE: AtomicBool = AtomicBool::new(false);

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn watcher_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DISPLAYCHANGE {
        DISPLAY_CHANGE.store(true, Ordering::SeqCst);
        return 0;
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

pub fn start(app: AppHandle) {
    std::thread::Builder::new()
        .name("warm-display-watcher".to_string())
        .spawn(run_window_thread)
        .ok();

    std::thread::Builder::new()
        .name("warm-display-debounce".to_string())
        .spawn(move || run_debounce_worker(app))
        .ok();
}

fn run_window_thread() {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        if instance.is_null() {
            logging::warn("display watcher: GetModuleHandleW failed");
            return;
        }

        let class_name = wide("WarmDisplayDisplayWatcher");
        let mut window_class: WNDCLASSW = zeroed();
        window_class.lpfnWndProc = Some(watcher_proc);
        window_class.hInstance = instance;
        window_class.lpszClassName = class_name.as_ptr();

        if RegisterClassW(&window_class) == 0 {
            logging::warn("display watcher: RegisterClassW failed");
            return;
        }

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            logging::warn("display watcher: CreateWindowExW failed");
            return;
        }

        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn run_debounce_worker(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_millis(400));
        if !DISPLAY_CHANGE.swap(false, Ordering::SeqCst) {
            continue;
        }

        // Let Windows finish the display topology change before enumerating.
        std::thread::sleep(Duration::from_millis(700));
        DISPLAY_CHANGE.store(false, Ordering::SeqCst);

        logging::info("display change detected; re-enumerating monitors");
        {
            let state = app.state::<SharedState>();
            let mut core = state.0.lock().unwrap_or_else(|error| error.into_inner());
            core.rescan_and_reapply();
        }
        controller::schedule_save(&app);

        let dto = controller::current_dto(&app);
        let _ = app.emit("state-changed", dto);
    }
}
