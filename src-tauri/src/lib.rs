mod autostart;
mod console;
mod controller;
mod display_watch;
mod displays;
mod gamma;
mod logging;
mod selftest;
mod settings;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

use controller::{AppCore, SharedState};

struct QuitFlag(AtomicBool);

static EXITING: AtomicBool = AtomicBool::new(false);

/// Handle `--selftest` and `--dump` before any Tauri or WebView initialization.
pub fn try_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let selftest = args.iter().any(|argument| argument == "--selftest");
    let dump = args.iter().any(|argument| argument == "--dump");
    if !selftest && !dump {
        return None;
    }

    let data_dir = settings::data_dir();
    logging::init(&settings::log_path(&data_dir));

    let keep = args.iter().any(|argument| argument == "--keep");
    let full = args.iter().any(|argument| argument == "--full");
    let code = if selftest {
        selftest::run_selftest(keep, full)
    } else {
        selftest::run_dump(full)
    };
    Some(code)
}

pub fn run() {
    let data_dir = settings::data_dir();
    logging::init(&settings::log_path(&data_dir));
    logging::info(&format!(
        "starting WarmDisplay, data dir {}",
        data_dir.display()
    ));

    let start_hidden = std::env::args().any(|argument| argument == "--autostart");

    let app = tauri::Builder::default()
        // Must be registered first so a second launch focuses the running app
        // instead of starting a second copy that fights over gamma ramps.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .invoke_handler(tauri::generate_handler![
            controller::get_state,
            controller::set_temperature,
            controller::set_display_enabled,
            controller::apply_to_all,
            controller::set_paused,
            controller::restore_defaults,
            controller::set_preserve_on_exit,
            controller::set_autostart,
        ])
        .setup(move |app| {
            let core = AppCore::new(data_dir.clone());
            core.save_now();
            app.manage(SharedState(Mutex::new(core)));
            app.manage(QuitFlag(AtomicBool::new(false)));

            if let Err(error) = setup_tray(app.handle()) {
                logging::warn(&format!("cannot create tray icon: {error}"));
            }

            display_watch::start(app.handle().clone());

            if !start_hidden {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let quitting = window
                    .app_handle()
                    .state::<QuitFlag>()
                    .0
                    .load(Ordering::SeqCst);
                if !quitting {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building the WarmDisplay window");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            if EXITING.swap(true, Ordering::SeqCst) {
                return;
            }
            logging::info("exiting; restoring ramps and saving settings");
            let state = app_handle.state::<SharedState>();
            let core = state.0.lock().unwrap_or_else(|error| error.into_inner());
            core.shutdown();
        }
    });
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "暂停 / 恢复", true, None::<&str>)?;
    let reset = MenuItem::with_id(app, "reset", "恢复默认", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &pause, &reset, &quit])?;

    TrayIconBuilder::with_id("main")
        .tooltip("暖屏 WarmDisplay")
        .icon(tauri::include_image!("icons/32x32.png"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main(app),
            "pause" => {
                let paused = {
                    let state = app.state::<SharedState>();
                    let core = state.0.lock().unwrap_or_else(|error| error.into_inner());
                    core.settings.paused
                };
                controller::mutate_state(app, |core| core.set_paused(!paused));
            }
            "reset" => {
                controller::mutate_state(app, |core| core.restore_defaults());
            }
            "quit" => {
                app.state::<QuitFlag>().0.store(true, Ordering::SeqCst);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
