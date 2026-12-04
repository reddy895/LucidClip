//! LucidClip Desktop Backend Application
//! Entry point and Tauri 2 integration.

pub mod clipboard;
pub mod commands;
pub mod database;
pub mod errors;
pub mod platform;
pub mod screenshots;
pub mod settings;
pub mod storage;

use crate::clipboard::{MonitorStatus, PasteGuard};
use crate::database::{run_migrations, DbPool};
use crate::platform::{FocusManager, GlobalShortcutService};
use crate::storage::AppPaths;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WindowEvent};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const MAIN_WINDOW_LABEL: &str = "main";
const TRAY_ID: &str = "lucidclip-tray";

/// Core application state managed by Tauri runtime
#[derive(Clone)]
pub struct AppState {
    pub pool: Arc<DbPool>,
    pub paths: AppPaths,
    pub monitor_stop: Arc<AtomicBool>,
    pub monitor_status: Arc<Mutex<MonitorStatus>>,
    pub paste_guard: Arc<PasteGuard>,
    pub focus_manager: Arc<FocusManager>,
    pub hotkeys: Arc<GlobalShortcutService>,
}

impl AppState {
    pub fn new(
        pool: Arc<DbPool>,
        paths: AppPaths,
        monitor_stop: Arc<AtomicBool>,
        monitor_status: Arc<Mutex<MonitorStatus>>,
        paste_guard: Arc<PasteGuard>,
        focus_manager: Arc<FocusManager>,
        hotkeys: Arc<GlobalShortcutService>,
    ) -> Self {
        Self {
            pool,
            paths,
            monitor_stop,
            monitor_status,
            paste_guard,
            focus_manager,
            hotkeys,
        }
    }
}

fn show_main_window(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        eprintln!("[LucidClip] Main window is not available.");
        return;
    };

    if let Err(err) = window.show() {
        eprintln!("[LucidClip] Failed to show the main window: {err}");
        return;
    }
    if let Err(err) = window.unminimize() {
        eprintln!("[LucidClip] Failed to restore the main window: {err}");
    }
    if let Err(err) = window.set_focus() {
        eprintln!("[LucidClip] Failed to focus the main window: {err}");
    }
}

/// Install a tray icon so closing the window only hides it. Monitoring continues
/// in the background until the user explicitly chooses Quit.
fn setup_tray_icon(app: &tauri::AppHandle) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "Show LucidClip", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit LucidClip", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("LucidClip - clipboard and screenshot history")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

fn hide_on_close(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };

    let window_for_event = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            if let Err(err) = window_for_event.hide() {
                eprintln!("[LucidClip] Failed to hide the main window: {err}");
            }
        }
    });
}

/// Returns `true` when the desktop binary was started with `--popup`.
pub fn launched_in_popup_mode<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|arg| arg.as_ref() == "--popup")
}

fn setup_popup_dismissal(app: &tauri::AppHandle) {
    if let Some(popup) = app.get_webview_window(crate::platform::POPUP_WINDOW_LABEL) {
        let popup_for_event = popup.clone();
        popup.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                if !crate::platform::popup_window::was_recently_shown(
                    std::time::Duration::from_millis(250),
                ) {
                    let _ = popup_for_event.hide();
                }
            } else if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = popup_for_event.hide();
            }
        });
    }
}

/// Read the configured popup window placement mode (`center` or `cursor`) from settings.
pub fn read_popup_position_mode(pool: &DbPool) -> crate::platform::popup_window::PopupPositionMode {
    let raw = match database::SettingsRepo::new(pool).get("app_settings") {
        Ok(Some(raw)) => raw,
        _ => return crate::platform::popup_window::PopupPositionMode::Center,
    };
    let Ok(settings) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return crate::platform::popup_window::PopupPositionMode::Center;
    };
    match settings
        .pointer("/general/popupPosition")
        .and_then(serde_json::Value::as_str)
    {
        Some("cursor") => crate::platform::popup_window::PopupPositionMode::Cursor,
        _ => crate::platform::popup_window::PopupPositionMode::Center,
    }
}

/// Trigger the history popup window from a global shortcut or CLI invocation.
pub fn trigger_history_popup_action(app: &tauri::AppHandle, shortcut_label: &str) {
    crate::platform::hotkeys::log_shortcut_event("triggered", shortcut_label, None);
    let target = crate::platform::capture_foreground_target().unwrap_or(None);
    let mode = if let Some(state) = app.try_state::<AppState>() {
        state.focus_manager.set_target(target);
        read_popup_position_mode(&state.pool)
    } else {
        crate::platform::popup_window::PopupPositionMode::Center
    };

    if let Err(err) = crate::platform::popup_window::show_popup_window_with_mode(app, mode) {
        eprintln!("[LucidClip Shortcuts] Failed to show popup window: {err}");
    }

    if let Err(err) = app.emit(
        "clipboard://global-shortcut-triggered",
        serde_json::json!({ "shortcut": shortcut_label }),
    ) {
        eprintln!("[LucidClip Shortcuts] Failed to emit global-shortcut-triggered: {err}");
    }
}

/// Read the persisted global history shortcut and sequence timeout from `app_settings`.
pub fn read_persisted_shortcut_config(pool: &DbPool) -> (String, u64) {
    let default_timeout = crate::platform::hotkey_sequence::DEFAULT_SEQUENCE_TIMEOUT_MS;
    let raw = match database::SettingsRepo::new(pool).get("app_settings") {
        Ok(Some(raw)) => raw,
        _ => return (crate::platform::DEFAULT_HISTORY_SHORTCUT.to_string(), default_timeout),
    };

    let Ok(settings) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return (crate::platform::DEFAULT_HISTORY_SHORTCUT.to_string(), default_timeout);
    };

    let shortcut = settings
        .pointer("/shortcuts/historyPopup")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && crate::platform::ShortcutKey::parse(s).is_ok())
        .map(str::to_string)
        .unwrap_or_else(|| crate::platform::DEFAULT_HISTORY_SHORTCUT.to_string());

    let timeout_ms = settings
        .pointer("/shortcuts/sequenceTimeoutMs")
        .and_then(serde_json::Value::as_u64)
        .map(|ms| ms.clamp(200, 3_000))
        .unwrap_or(default_timeout);

    (shortcut, timeout_ms)
}

/// Register or switch the active system-wide history popup shortcut dynamically.
///
/// Unregisters any previous Tauri global shortcuts and stops any prior sequence
/// listener before binding the new shortcut so duplicate triggers cannot occur.
pub fn apply_history_shortcut(
    app: &tauri::AppHandle,
    state: &AppState,
    raw_shortcut: &str,
) -> crate::errors::Result<crate::platform::GlobalShortcutStatus> {
    let key = crate::platform::ShortcutKey::parse(raw_shortcut)?;
    let canonical = key.canonical();
    crate::platform::hotkeys::log_shortcut_event("register_attempt", &canonical, None);

    // Stop prior sequence listener & unregister prior Tauri global shortcuts first.
    let stop_signal = state.hotkeys.next_listener_stop();
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Err(err) = app.global_shortcut().unregister_all() {
            crate::platform::hotkeys::log_shortcut_event(
                "unregister_failed",
                "previous",
                Some(&err.to_string()),
            );
        } else {
            crate::platform::hotkeys::log_shortcut_event("unregistered", "previous", None);
        }
    }

    if !key.is_sequence() {
        #[cfg(target_os = "linux")]
        {
            let env = crate::platform::clipboard_environment();
            if env.session == crate::platform::ClipboardSession::Wayland {
                let reason = "Wayland compositor security policy restricts global shortcut interception from background applications. Map 'lucidclip --popup' in desktop environment keyboard settings.".to_string();
                crate::platform::hotkeys::log_shortcut_event("register_failed", &canonical, Some(&reason));
                state.hotkeys.state.set_active(&canonical, false, Some(reason));
                return Ok(state.hotkeys.status());
            }
        }

        if let Some(tauri_spec) = key.to_tauri_shortcut() {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                let gs = app.global_shortcut();
                if gs.is_registered(tauri_spec.as_str()) {
                    let msg = format!("Shortcut '{canonical}' is already registered");
                    crate::platform::hotkeys::log_shortcut_event("conflict", &canonical, Some(&msg));
                    state.hotkeys.state.set_active(&canonical, false, Some(msg.clone()));
                    return Err(crate::errors::AppError::GlobalShortcut(msg));
                }

                match gs.register(tauri_spec.as_str()) {
                    Ok(()) => {
                        crate::platform::hotkeys::log_shortcut_event("registered", &canonical, Some(&tauri_spec));
                        state.hotkeys.state.set_active(&canonical, true, None);
                        return Ok(state.hotkeys.status());
                    }
                    Err(err) => {
                        let msg = format!("Failed to register global shortcut '{canonical}': {err}");
                        crate::platform::hotkeys::log_shortcut_event("register_failed", &canonical, Some(&msg));
                        state.hotkeys.state.set_active(&canonical, false, Some(msg.clone()));
                        return Err(crate::errors::AppError::GlobalShortcut(msg));
                    }
                }
            }
        }
    }

    // Sequence shortcuts (e.g. Ctrl+V+Z) use OS-level sequence listeners.
    let app_handle = app.clone();
    let trigger_label = canonical.clone();

    #[cfg(target_os = "windows")]
    let spawn_res = crate::platform::spawn_windows_hotkey_listener(
        key,
        stop_signal,
        move || {
            trigger_history_popup_action(&app_handle, &trigger_label);
        },
    );

    #[cfg(target_os = "linux")]
    let spawn_res = crate::platform::hotkeys_linux::spawn_linux_hotkey_listener(
        key,
        stop_signal,
        move || {
            trigger_history_popup_action(&app_handle, &trigger_label);
        },
    );

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    let spawn_res: crate::errors::Result<()> = Err(crate::errors::AppError::GlobalShortcut(
        "Global sequence shortcuts are unsupported on this platform".into(),
    ));

    match spawn_res {
        Ok(()) => {
            crate::platform::hotkeys::log_shortcut_event("registered", &canonical, Some("sequence"));
            state.hotkeys.state.set_active(&canonical, true, None);
        }
        Err(err) => {
            crate::platform::hotkeys::log_shortcut_event(
                "register_failed",
                &canonical,
                Some(&err.to_string()),
            );
            state
                .hotkeys
                .state
                .set_active(&canonical, false, Some(err.to_string()));
        }
    }

    Ok(state.hotkeys.status())
}

/// Main application runner invoked by main.rs
pub fn run() {
    let builder = tauri::Builder::default();

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    trigger_history_popup_action(app, &shortcut.to_string());
                }
            })
            .build(),
    );

    let app = builder
        .setup(|app| {
            println!("[LucidClip] Setting up application context...");

            let paths = AppPaths::default_paths();
            paths
                .ensure_dirs_exist()
                .expect("Failed to initialize LucidClip application directories");

            let pool = Arc::new(
                DbPool::open(&paths.database_path).expect("Failed to open SQLite database"),
            );

            run_migrations(&pool).expect("Failed to execute database migrations");

            // Linux must initialize GTK clipboard access on the main thread
            // before the monitor thread starts. Windows has no such constraint.
            if let Err(err) = platform::initialize_clipboard_backend() {
                eprintln!("[LucidClip] Clipboard backend initialization failed: {err}");
            }
            let environment = platform::clipboard_environment();
            println!(
                "[LucidClip] Clipboard backend: {} (session {}, monitoring supported: {})",
                environment.backend,
                environment.session.as_str(),
                environment.monitoring_supported
            );
            for diagnostic in &environment.diagnostics {
                println!("[LucidClip] Clipboard diagnostic: {diagnostic}");
            }

            if let Ok(Some(raw)) = database::SettingsRepo::new(&pool).get("app_settings") {
                if let Ok(settings) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(enabled) = settings
                        .pointer("/general/launchOnStartup")
                        .and_then(serde_json::Value::as_bool)
                    {
                        if let Err(err) = platform::set_launch_on_startup(enabled) {
                            eprintln!("[LucidClip] Failed to sync launch at startup: {err}");
                        }
                    }
                }
            }

            let service = clipboard::ClipboardService::with_paths(&pool, &paths);
            match service.enforce_retention() {
                Ok(removed) if removed > 0 => {
                    println!("[LucidClip] Purged {removed} clipboard entries by retention policy.");
                }
                Ok(_) => {}
                Err(err) => eprintln!("[LucidClip] Startup retention cleanup failed: {err}"),
            }
            match service.cleanup_orphaned_media() {
                Ok(removed) if removed > 0 => {
                    println!("[LucidClip] Removed {removed} orphaned clipboard media files.");
                }
                Ok(_) => {}
                Err(err) => eprintln!("[LucidClip] Orphan media cleanup failed: {err}"),
            }
            let screenshot_service = screenshots::ScreenshotService::new(&pool, &paths);
            match screenshot_service.enforce_retention() {
                Ok(removed) if removed > 0 => {
                    println!("[LucidClip] Purged {removed} screenshots by retention policy.");
                }
                Ok(_) => {}
                Err(err) => eprintln!("[LucidClip] Startup screenshot retention failed: {err}"),
            }

            let monitor_stop = Arc::new(AtomicBool::new(false));
            let monitor_status = Arc::new(Mutex::new(clipboard::initial_status()));
            let paste_guard = Arc::new(PasteGuard::new());
            let focus_manager = Arc::new(FocusManager::new());
            let hotkeys = Arc::new(GlobalShortcutService::new());
            let monitor_paths = paths.clone();
            let state = AppState::new(
                pool.clone(),
                paths,
                monitor_stop.clone(),
                monitor_status.clone(),
                paste_guard.clone(),
                focus_manager.clone(),
                hotkeys.clone(),
            );
            app.manage(state.clone());

            let (persisted_shortcut, _sequence_timeout_ms) = read_persisted_shortcut_config(&pool);

            clipboard::spawn_monitor(
                app.handle().clone(),
                pool,
                monitor_paths,
                monitor_stop,
                monitor_status,
                paste_guard,
            );

            if let Err(err) = apply_history_shortcut(
                app.handle(),
                &state,
                &persisted_shortcut,
            ) {
                eprintln!("[LucidClip Shortcuts] Failed to initialize persisted shortcut '{persisted_shortcut}': {err}");
            }

            match setup_tray_icon(app.handle()) {
                Ok(()) => {
                    hide_on_close(app.handle());
                    setup_popup_dismissal(app.handle());
                }
                Err(err) => {
                    setup_popup_dismissal(app.handle());
                    eprintln!(
                        "[LucidClip] System tray unavailable; closing the window will exit: {err}"
                    );
                }
            }

            if launched_in_popup_mode(std::env::args()) {
                if let Some(main_win) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                    let _ = main_win.hide();
                }
                trigger_history_popup_action(app.handle(), "--popup");
            }

            println!("[LucidClip] Backend context initialized successfully.");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_clipboard_entries,
            commands::get_clipboard_entry,
            commands::add_clipboard_entry,
            commands::copy_clipboard_entry,
            commands::copy_clipboard_entry_by_id,
            commands::delete_clipboard_entry,
            commands::toggle_clipboard_pin,
            commands::toggle_clipboard_favorite,
            commands::clear_clipboard_history,
            commands::get_screenshots,
            commands::get_screenshot_image,
            commands::get_clipboard_image,
            commands::capture_screenshot,
            commands::crop_screenshot,
            commands::copy_screenshot_image,
            commands::export_screenshot,
            commands::delete_screenshot,
            commands::toggle_screenshot_pin,
            commands::toggle_screenshot_favorite,
            commands::get_settings,
            commands::update_setting,
            commands::get_storage_stats,
            commands::get_clipboard_diagnostics,
            commands::get_monitor_status,
            commands::set_monitoring_enabled,
            commands::capture_clipboard_now,
            commands::capture_active_target_window,
            commands::show_clipboard_popup,
            commands::hide_clipboard_popup,
            commands::hide_popup_and_restore_focus,
            commands::set_clipboard_with_internal_guard,
            commands::trigger_synthetic_paste,
            commands::get_paste_capabilities,
            commands::execute_instant_paste,
            commands::get_global_shortcut_status,
            commands::update_global_shortcut
        ])
        .build(tauri::generate_context!())
        .expect("error while building LucidClip desktop application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            {
                if let Err(err) = app_handle.global_shortcut().unregister_all() {
                    crate::platform::hotkeys::log_shortcut_event(
                        "unregister_failed",
                        "all",
                        Some(&err.to_string()),
                    );
                } else {
                    crate::platform::hotkeys::log_shortcut_event("unregistered", "all", None);
                }
            }
            if let Some(state) = app_handle.try_state::<AppState>() {
                state
                    .monitor_stop
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                state.hotkeys.stop();
            }
            platform::shutdown_clipboard_backend();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_shortcut_config_reads_valid_values_and_clamps_timeout() {
        let pool = DbPool::open_in_memory().unwrap();
        run_migrations(&pool).unwrap();

        let (default_sc, default_to) = read_persisted_shortcut_config(&pool);
        assert_eq!(default_sc, crate::platform::DEFAULT_HISTORY_SHORTCUT);
        assert_eq!(
            default_to,
            crate::platform::hotkey_sequence::DEFAULT_SEQUENCE_TIMEOUT_MS
        );

        database::SettingsRepo::new(&pool)
            .set(
                "app_settings",
                r#"{"shortcuts":{"historyPopup":"Ctrl+P","sequenceTimeoutMs":99999}}"#,
            )
            .unwrap();

        let (sc, to) = read_persisted_shortcut_config(&pool);
        assert_eq!(sc, "Ctrl+P");
        assert_eq!(to, 3_000);
    }

    #[test]
    fn launched_in_popup_mode_detects_popup_flag() {
        assert!(!launched_in_popup_mode(["lucidclip"]));
        assert!(!launched_in_popup_mode(["lucidclip", "--minimized"]));
        assert!(launched_in_popup_mode(["lucidclip", "--popup"]));
    }
}
