//! Tauri IPC Command Handlers

use crate::clipboard::{media, ClipboardService};
use crate::database::{DbClipboardEntry, SettingsRepo};
use crate::errors::{AppError, Result};
use crate::screenshots::{
    CaptureMode, CaptureRegion, ScreenshotGalleryEntry, ScreenshotImageData, ScreenshotService,
    ScreenshotVariant,
};
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageStatsDto {
    pub db_size_bytes: u64,
    pub screenshot_storage_bytes: u64,
    pub total_storage_bytes: u64,
    pub entry_count: usize,
    pub screenshot_count: usize,
}

// ==========================================
// Clipboard Commands
// ==========================================

#[tauri::command]
pub fn get_clipboard_entries(state: tauri::State<'_, AppState>) -> Result<Vec<DbClipboardEntry>> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    service.get_history()
}

#[tauri::command]
pub fn get_clipboard_entry(
    id: String,
    state: tauri::State<'_, AppState>,
) -> Result<Option<DbClipboardEntry>> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    service.get_entry_by_id(&id)
}

#[tauri::command]
pub fn add_clipboard_entry(
    content: String,
    source_app: Option<String>,
    state: tauri::State<'_, AppState>,
) -> Result<DbClipboardEntry> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    service.process_copied_text(&content, source_app)
}

#[tauri::command]
pub fn copy_clipboard_entry(content: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let hash = crate::clipboard::hash_content(&content);
    state.paste_guard.mark_internal(&hash);
    crate::platform::set_clipboard_text(&content)?;
    Ok(true)
}

#[tauri::command]
pub fn copy_clipboard_entry_by_id(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    let entry = service
        .get_entry_by_id(&id)?
        .ok_or_else(|| AppError::NotFound(format!("Clipboard entry {id} not found")))?;

    match entry.content_type.as_str() {
        "image" => {
            let path_str = entry.image_path.as_deref().ok_or_else(|| {
                AppError::Clipboard(format!("Clipboard image {id} has no stored file"))
            })?;
            let path = state
                .paths
                .resolve_media_file(std::path::Path::new(path_str))?;
            let image = image::open(&path)?.to_rgba8();
            state.paste_guard.mark_internal(&entry.content_hash);
            crate::platform::set_clipboard_image(image.as_raw(), image.width(), image.height())?;
        }
        "files" => {
            let files: Vec<String> = entry
                .content
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            let hash = crate::clipboard::hasher::hash_files(&files);
            state.paste_guard.mark_internal(&hash);
            crate::platform::set_clipboard_files(&files)?;
        }
        _ => {
            let hash = crate::clipboard::hash_content(&entry.content);
            state.paste_guard.mark_internal(&hash);
            crate::platform::set_clipboard_text(&entry.content)?;
        }
    }

    service.touch_entry(&entry.id)?;

    Ok(true)
}

#[tauri::command]
pub fn delete_clipboard_entry(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    let entry = service.get_entry_by_id(&id)?;
    let deleted = service.delete_entry(&id)?;
    if deleted {
        if let Some(entry) = entry {
            crate::clipboard::monitor::forget_hash(&state.monitor_status, &entry.content_hash);
        }
    }
    Ok(deleted)
}

#[tauri::command]
pub fn toggle_clipboard_pin(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    service.toggle_pin(&id)
}

#[tauri::command]
pub fn toggle_clipboard_favorite(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    service.toggle_favorite(&id)
}

#[tauri::command]
pub fn clear_clipboard_history(state: tauri::State<'_, AppState>) -> Result<usize> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    let cleared = service.clear_unpinned_entries()?;
    for entry in &cleared {
        crate::clipboard::monitor::forget_hash(&state.monitor_status, &entry.content_hash);
    }
    Ok(cleared.len())
}

/// Describe the detected clipboard backend, session, and diagnostics.
#[tauri::command]
pub fn get_clipboard_diagnostics() -> crate::platform::ClipboardEnvironment {
    crate::platform::clipboard_environment()
}

/// Return the current monitor lifecycle and error state.
#[tauri::command]
pub fn get_monitor_status(state: tauri::State<'_, AppState>) -> crate::clipboard::MonitorStatus {
    crate::clipboard::status_snapshot(&state.monitor_status)
}

/// Persist the monitoring preference and report the resulting status.
///
/// The monitor re-reads persisted settings on its next tick, so pausing takes
/// effect for any clipboard change after this command returns.
#[tauri::command]
pub fn set_monitoring_enabled(
    app: tauri::AppHandle,
    enabled: bool,
    state: tauri::State<'_, AppState>,
) -> Result<crate::clipboard::MonitorStatus> {
    let repo = SettingsRepo::new(&state.pool);
    let mut settings = repo
        .get("app_settings")?
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !settings.is_object() {
        settings = serde_json::json!({});
    }

    let object = settings
        .as_object_mut()
        .ok_or_else(|| AppError::Settings("Stored settings are not an object".into()))?;

    {
        let clipboard = object
            .entry("clipboard")
            .or_insert_with(|| serde_json::json!({}));
        if !clipboard.is_object() {
            *clipboard = serde_json::json!({});
        }
        clipboard
            .as_object_mut()
            .expect("clipboard settings replaced with an object")
            .insert(
                "monitoringEnabled".to_string(),
                serde_json::Value::Bool(enabled),
            );
    }

    {
        let privacy = object
            .entry("privacy")
            .or_insert_with(|| serde_json::json!({}));
        if !privacy.is_object() {
            *privacy = serde_json::json!({});
        }
        privacy
            .as_object_mut()
            .expect("privacy settings replaced with an object")
            .insert(
                "pauseMonitoring".to_string(),
                serde_json::Value::Bool(!enabled),
            );
    }

    repo.set("app_settings", &settings.to_string())?;

    if let Ok(mut status) = state.monitor_status.lock() {
        status.paused = !enabled;
        status.last_error = None;
        if enabled {
            // Reset fingerprint on resume so the active clipboard is immediately captured
            status.last_hash = None;
        }
    }

    crate::clipboard::monitor::emit_status(&app, &state.monitor_status);
    Ok(crate::clipboard::status_snapshot(&state.monitor_status))
}

/// Capture the current clipboard immediately, respecting pause and exclusions.
#[tauri::command]
pub fn capture_clipboard_now(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<Option<DbClipboardEntry>> {
    crate::clipboard::capture_now(
        &app,
        &state.pool,
        &state.paths,
        &state.monitor_status,
        &state.paste_guard,
    )
}

// ==========================================
// Screenshot Commands
// ==========================================

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CaptureRegionDto {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[tauri::command]
pub fn get_screenshots(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<ScreenshotGalleryEntry>> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    service.list_gallery()
}

/// Return a validated thumbnail or original image as a data URL.
///
/// The frontend never receives a filesystem path here; the row is looked up by
/// ID and the stored path is checked against the app data directory in Rust.
#[tauri::command]
pub fn get_screenshot_image(
    id: String,
    variant: String,
    state: tauri::State<'_, AppState>,
) -> Result<ScreenshotImageData> {
    let variant = ScreenshotVariant::parse(&variant)?;
    let service = ScreenshotService::new(&state.pool, &state.paths);
    service.load_image(&id, variant)
}

/// Return a validated clipboard image as a data URL.
///
/// Only rows with `content_type = "image"` are accepted, and the stored file
/// must still resolve inside the application data directory.
#[tauri::command]
pub fn get_clipboard_image(
    id: String,
    variant: String,
    state: tauri::State<'_, AppState>,
) -> Result<ScreenshotImageData> {
    let service = ClipboardService::with_paths(&state.pool, &state.paths);
    let entry = service
        .get_entry_by_id(&id)?
        .ok_or_else(|| AppError::NotFound(format!("Clipboard entry {id} not found")))?;

    if entry.content_type != "image" {
        return Err(AppError::InvalidInput(format!(
            "Clipboard entry {id} is not an image"
        )));
    }

    let thumbnail = match variant.as_str() {
        "thumbnail" => true,
        "original" => false,
        other => {
            return Err(AppError::InvalidInput(format!(
                "Unsupported clipboard image variant: {other}"
            )))
        }
    };

    let path = media::resolve_image_file(&state.paths, &entry, thumbnail)?;
    crate::screenshots::service::image_data_url(&path)
}

#[tauri::command]
pub fn capture_screenshot(
    capture_type: String,
    region: Option<CaptureRegionDto>,
    state: tauri::State<'_, AppState>,
) -> Result<ScreenshotGalleryEntry> {
    let mode = match capture_type.as_str() {
        "fullscreen" => CaptureMode::Fullscreen,
        "region" => {
            let region = region.ok_or_else(|| {
                AppError::InvalidInput("A capture region is required for region screenshots".into())
            })?;
            CaptureMode::Region(CaptureRegion {
                x: region.x,
                y: region.y,
                width: region.width,
                height: region.height,
            })
        }
        other => {
            return Err(AppError::InvalidInput(format!(
                "Unsupported capture type: {other}"
            )))
        }
    };

    let service = ScreenshotService::new(&state.pool, &state.paths);
    let entry = service.capture(mode)?;
    Ok(ScreenshotGalleryEntry {
        entry,
        thumbnail_available: true,
        original_available: true,
    })
}

#[tauri::command]
pub fn crop_screenshot(
    source_id: String,
    region: CaptureRegionDto,
    remove_source: bool,
    state: tauri::State<'_, AppState>,
) -> Result<ScreenshotGalleryEntry> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    let entry = service.crop(
        &source_id,
        CaptureRegion {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
        },
        remove_source,
    )?;
    Ok(ScreenshotGalleryEntry {
        entry,
        thumbnail_available: true,
        original_available: true,
    })
}

#[tauri::command]
pub fn copy_screenshot_image(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    let original = service.original_file(&id)?;

    let image = image::open(original)?.to_rgba8();
    let captured = crate::platform::CapturedImage {
        width: image.width(),
        height: image.height(),
        rgba: image.as_raw().clone(),
    };
    let hash = crate::clipboard::media::hash_image(&captured);
    state.paste_guard.mark_internal(&hash);
    crate::platform::set_clipboard_image(image.as_raw(), image.width(), image.height())?;

    Ok(true)
}

#[tauri::command]
pub fn export_screenshot(id: String, state: tauri::State<'_, AppState>) -> Result<String> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    let entry = service
        .get(&id)?
        .ok_or_else(|| AppError::NotFound(format!("Screenshot {id} not found")))?;
    let original = service.original_file(&id)?;

    let export_root = directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(|path| path.to_path_buf()))
        .unwrap_or_else(|| state.paths.root_dir.join("exports"));
    let target_dir = export_root.join("LucidClip");

    fs::create_dir_all(&target_dir)?;

    let target = target_dir.join(format!("LucidClip_{}.png", entry.id));
    fs::copy(original, &target)?;

    Ok(target.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn delete_screenshot(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    service.delete(&id)
}

#[tauri::command]
pub fn toggle_screenshot_pin(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    service.toggle_pin(&id)
}

#[tauri::command]
pub fn toggle_screenshot_favorite(id: String, state: tauri::State<'_, AppState>) -> Result<bool> {
    let service = ScreenshotService::new(&state.pool, &state.paths);
    service.toggle_favorite(&id)
}

// ==========================================
// Settings & Storage Commands
// ==========================================

#[tauri::command]
pub fn get_settings(state: tauri::State<'_, AppState>) -> Result<HashMap<String, String>> {
    let repo = SettingsRepo::new(&state.pool);
    repo.get_all()
}

#[tauri::command]
pub fn update_setting(key: String, value: String, state: tauri::State<'_, AppState>) -> Result<()> {
    if key == "app_settings" {
        if let Ok(settings) = serde_json::from_str::<serde_json::Value>(&value) {
            if let Some(enabled) = settings
                .pointer("/general/launchOnStartup")
                .and_then(serde_json::Value::as_bool)
            {
                crate::platform::set_launch_on_startup(enabled)?;
            }
        }
    }

    let repo = SettingsRepo::new(&state.pool);
    repo.set(&key, &value)?;

    if key == "app_settings" {
        let service = ClipboardService::with_paths(&state.pool, &state.paths);
        if let Err(err) = service.enforce_retention() {
            eprintln!("[LucidClip] Retention enforcement after settings update failed: {err}");
        }
        let screenshot_service = ScreenshotService::new(&state.pool, &state.paths);
        if let Err(err) = screenshot_service.enforce_retention() {
            eprintln!(
                "[LucidClip] Screenshot retention enforcement after settings update failed: {err}"
            );
        }
    }

    Ok(())
}

#[tauri::command]
pub fn get_storage_stats(state: tauri::State<'_, AppState>) -> Result<StorageStatsDto> {
    let db_size_bytes = match fs::metadata(&state.paths.database_path) {
        Ok(metadata) => metadata.len(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => 0,
        Err(err) => return Err(err.into()),
    };

    let screenshot_storage_bytes =
        directory_size(&state.paths.originals_dir)? + directory_size(&state.paths.thumbnails_dir)?;

    let entry_count = crate::database::ClipboardRepo::new(&state.pool).count()?;
    let screenshot_count = crate::database::ScreenshotRepo::new(&state.pool).count()?;

    Ok(StorageStatsDto {
        db_size_bytes,
        screenshot_storage_bytes,
        total_storage_bytes: db_size_bytes + screenshot_storage_bytes,
        entry_count,
        screenshot_count,
    })
}

fn directory_size(path: &std::path::Path) -> Result<u64> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(err.into()),
    };

    let mut total = 0u64;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.into()),
        };

        match entry.metadata() {
            Ok(metadata) => total += metadata.len(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.into()),
        }
    }

    Ok(total)
}

// ==========================================
// Focus & Instant Paste Commands
// ==========================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasteCapabilitiesDto {
    pub os: String,
    pub session: String,
    pub global_shortcuts_supported: bool,
    pub focus_restoration_supported: bool,
    pub synthetic_paste_supported: bool,
    pub diagnostics: Vec<String>,
}

#[tauri::command]
pub fn capture_active_target_window(
    state: tauri::State<'_, AppState>,
) -> Result<Option<crate::platform::ActiveWindowTarget>> {
    let target = crate::platform::capture_foreground_target().unwrap_or(None);
    state.focus_manager.set_target(target.clone());
    Ok(target)
}

#[tauri::command]
pub fn show_clipboard_popup(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<Option<crate::platform::ActiveWindowTarget>> {
    let target = crate::platform::capture_foreground_target().unwrap_or(None);
    state.focus_manager.set_target(target.clone());
    let mode = crate::read_popup_position_mode(&state.pool);
    crate::platform::popup_window::show_popup_window_with_mode(&app, mode)?;
    Ok(target)
}

#[tauri::command]
pub fn hide_clipboard_popup(app: tauri::AppHandle) -> Result<()> {
    crate::platform::hide_popup_window(&app)
}

#[tauri::command]
pub fn hide_popup_and_restore_focus(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<bool> {
    let _ = crate::platform::hide_popup_window(&app);
    let target = state.focus_manager.get_target();
    if let Some(ref t) = target {
        crate::platform::restore_target_focus(t)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn set_clipboard_with_internal_guard(
    state: tauri::State<'_, AppState>,
    content: String,
) -> Result<String> {
    let hash = crate::clipboard::hash_content(&content);
    state.paste_guard.mark_internal(&hash);
    crate::platform::set_clipboard_text(&content)?;
    Ok(hash)
}

#[tauri::command]
pub fn trigger_synthetic_paste() -> Result<bool> {
    if crate::platform::synthetic_paste_supported() {
        crate::platform::trigger_paste_keystroke()
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn get_paste_capabilities() -> Result<PasteCapabilitiesDto> {
    let env = crate::platform::clipboard_environment();
    let global_shortcuts_supported = crate::platform::global_shortcuts_supported();
    let mut diagnostics = env.diagnostics.clone();

    #[cfg(target_os = "linux")]
    {
        let linux_diag = crate::platform::hotkeys_linux::get_linux_hotkey_diagnostics();
        if !linux_diag.global_interception_supported {
            diagnostics.push(linux_diag.reason);
            if let Some(action) = linux_diag.suggested_action {
                diagnostics.push(action);
            }
        }
    }

    Ok(PasteCapabilitiesDto {
        os: env.os,
        session: env.session.as_str().to_string(),
        global_shortcuts_supported,
        focus_restoration_supported: crate::platform::focus_restoration_supported(),
        synthetic_paste_supported: crate::platform::synthetic_paste_supported(),
        diagnostics,
    })
}

#[tauri::command]
pub fn execute_instant_paste(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    entry_id: String,
    content: String,
    content_type: String,
) -> Result<crate::platform::PasteExecutionResult> {
    let target = state.focus_manager.get_target();

    // 1. Hide popup window first
    let _ = crate::platform::hide_popup_window(&app);

    // 2. Put content onto system clipboard & mark paste guard
    if content_type == "image" || content_type == "files" {
        copy_clipboard_entry_by_id(entry_id.clone(), state.clone())?;
    } else {
        let hash = crate::clipboard::hash_content(&content);
        state.paste_guard.mark_internal(&hash);
        crate::platform::set_clipboard_text(&content)?;
        // 3. Update usage touch on entry in DB. Image/file restores already record
        // usage inside copy_clipboard_entry_by_id.
        let _ = crate::database::ClipboardRepo::new(&state.pool).touch(&entry_id);
    }

    // 4. If target active window was preserved, restore focus
    let target_restored = if let Some(ref t) = target {
        crate::platform::restore_target_focus(t).unwrap_or(false)
    } else {
        false
    };

    let instant_paste_enabled = SettingsRepo::new(&state.pool)
        .get("app_settings")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|value| {
            value
                .pointer("/clipboard/instantPasteEnabled")
                .and_then(serde_json::Value::as_bool)
        })
        .unwrap_or(true);

    // 5. If instant paste is enabled and synthetic paste is supported on this platform, trigger it
    if instant_paste_enabled && crate::platform::synthetic_paste_supported() {
        let injected = crate::platform::trigger_paste_keystroke().unwrap_or(false);
        state.focus_manager.clear();
        if injected {
            return Ok(crate::platform::PasteExecutionResult::success(target_restored));
        }
    }

    state.focus_manager.clear();
    // Fallback: clipboard was set, inform user or frontend
    let env = crate::platform::clipboard_environment();
    let reason = if !instant_paste_enabled {
        "Instant paste key injection is disabled in Settings"
    } else if env.session == crate::platform::ClipboardSession::Wayland {
        "Wayland environment restricts synthetic keystroke injection"
    } else if !crate::platform::synthetic_paste_supported() {
        "Synthetic input utility not detected"
    } else {
        "Automatic paste injection bypassed"
    };

    Ok(crate::platform::PasteExecutionResult::clipboard_fallback_with_reason(
        target_restored,
        reason,
    ))
}

#[tauri::command]
pub fn get_global_shortcut_status(
    state: tauri::State<'_, AppState>,
) -> Result<crate::platform::GlobalShortcutStatus> {
    Ok(state.hotkeys.status())
}

#[tauri::command]
pub fn update_global_shortcut(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    shortcut: String,
) -> Result<crate::platform::GlobalShortcutStatus> {
    crate::apply_history_shortcut(&app, &state, &shortcut)
}
