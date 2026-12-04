//! Cross-platform global keyboard shortcut abstraction.
//!
//! Handles registration, key combination parsing, error detection,
//! and lifecycle management of system-wide hotkeys (e.g. Ctrl+Shift+V).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use serde::{Deserialize, Serialize};
use crate::errors::{AppError, Result};

/// Canonical default sequence shortcut for opening the LucidClip floating history popup.
pub const DEFAULT_HISTORY_SHORTCUT: &str = "Ctrl+V+Z";

/// Fast single-chord popup shortcut supported in-app and via global hotkey registration.
pub const CHORD_HISTORY_SHORTCUT: &str = "Ctrl+P";

/// Fallback chord shortcut.
pub const FALLBACK_HISTORY_SHORTCUT: &str = "Ctrl+Shift+V";

/// Canonical Quick Access overlay shortcut.
pub const DEFAULT_QUICK_ACCESS_SHORTCUT: &str = "Ctrl+Shift+Space";

/// Canonical screenshot capture shortcuts.
pub const DEFAULT_FULLSCREEN_SHORTCUT: &str = "Ctrl+Shift+S";
pub const DEFAULT_REGION_SHORTCUT: &str = "Ctrl+Shift+A";

/// Record structured shortcut lifecycle events without logging clipboard contents.
pub fn log_shortcut_event(stage: &str, shortcut: &str, detail: Option<&str>) {
    match detail {
        Some(msg) if !msg.is_empty() => {
            println!("[LucidClip Shortcuts] {stage} ({shortcut}): {msg}");
        }
        _ => {
            println!("[LucidClip Shortcuts] {stage} ({shortcut})");
        }
    }
}

/// Detect duplicate or conflicting shortcut bindings across named actions.
pub fn validate_shortcut_conflicts(bindings: &[(&str, &str)]) -> Result<()> {
    let mut seen: HashMap<String, String> = HashMap::new();
    for (action, raw_shortcut) in bindings {
        let trimmed = raw_shortcut.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed = ShortcutKey::parse(trimmed)?;
        let canonical = parsed.canonical();
        if let Some(existing_action) = seen.insert(canonical.clone(), (*action).to_string()) {
            log_shortcut_event(
                "conflict",
                &canonical,
                Some(&format!("{action} conflicts with {existing_action}")),
            );
            return Err(AppError::GlobalShortcut(format!(
                "Shortcut '{canonical}' is already assigned to '{existing_action}'"
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutKey {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
    pub key: String,
    #[serde(default)]
    pub sequence_keys: Vec<String>,
}

impl ShortcutKey {
    /// Whether this shortcut represents a sequential keystroke (e.g. Ctrl+V+Z).
    pub fn is_sequence(&self) -> bool {
        self.sequence_keys.len() > 1
    }

    /// Parse a shortcut specification string such as "Ctrl+V+Z", "Ctrl+Shift+V", or "CommandOrControl+Shift+V".
    pub fn parse(raw: &str) -> Result<Self> {
        let parts: Vec<&str> = raw.split('+').map(str::trim).collect();
        if parts.is_empty() {
            return Err(AppError::InvalidInput("Shortcut cannot be empty".into()));
        }

        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut meta = false;
        let mut sequence_keys = Vec::new();

        for part in parts {
            if part.is_empty() {
                return Err(AppError::InvalidInput("Shortcut part cannot be empty".into()));
            }
            let lower = part.to_lowercase();
            match lower.as_str() {
                "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                "meta" | "cmd" | "command" | "win" | "super" => meta = true,
                other => {
                    let k = other.to_uppercase();
                    if sequence_keys.len() >= 2 {
                        return Err(AppError::InvalidInput(format!(
                            "Shortcut cannot define more than two sequence keys: {:?}",
                            sequence_keys
                        )));
                    }
                    sequence_keys.push(k);
                }
            }
        }

        if sequence_keys.is_empty() {
            return Err(AppError::InvalidInput("Shortcut must specify a primary key".into()));
        }

        for k in &sequence_keys {
            let is_valid = (k.len() == 1 && k.chars().next().unwrap().is_ascii_alphanumeric())
                || matches!(
                    k.as_str(),
                    "SPACE" | "TAB" | "ENTER" | "ESCAPE" | "INSERT" | "DELETE" | "HOME" | "END"
                        | "PAGEUP" | "PAGEDOWN" | "UP" | "DOWN" | "LEFT" | "RIGHT"
                        | "F1" | "F2" | "F3" | "F4" | "F5" | "F6" | "F7" | "F8" | "F9" | "F10" | "F11" | "F12"
                );

            if !is_valid {
                return Err(AppError::InvalidInput(format!("Unsupported key in shortcut: '{k}'")));
            }
        }

        let key = sequence_keys.join("+");

        Ok(Self {
            ctrl,
            shift,
            alt,
            meta,
            key,
            sequence_keys,
        })
    }

    /// Format into a normalized canonical string.
    pub fn canonical(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.meta {
            parts.push("Meta");
        }
        if !self.sequence_keys.is_empty() {
            for k in &self.sequence_keys {
                parts.push(k);
            }
        } else {
            parts.push(&self.key);
        }
        parts.join("+")
    }

    /// Format a non-sequence shortcut for Tauri's global-shortcut parser.
    pub fn to_tauri_shortcut(&self) -> Option<String> {
        if self.is_sequence() {
            return None;
        }
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Control".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.meta {
            parts.push("Super".to_string());
        }
        let primary = self.sequence_keys.first().unwrap_or(&self.key);
        let mapped = match primary.as_str() {
            "SPACE" => "Space",
            "TAB" => "Tab",
            "ENTER" => "Enter",
            "ESCAPE" => "Escape",
            "INSERT" => "Insert",
            "DELETE" => "Delete",
            "HOME" => "Home",
            "END" => "End",
            "PAGEUP" => "PageUp",
            "PAGEDOWN" => "PageDown",
            "UP" => "ArrowUp",
            "DOWN" => "ArrowDown",
            "LEFT" => "ArrowLeft",
            "RIGHT" => "ArrowRight",
            other => other,
        };
        parts.push(mapped.to_string());
        Some(parts.join("+"))
    }
}

/// Diagnostic state of the global shortcut registration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GlobalShortcutStatus {
    pub shortcut: String,
    pub active: bool,
    pub platform_supported: bool,
    pub error: Option<String>,
}

/// Platform-agnostic manager maintaining the currently active global shortcut.
#[derive(Debug, Clone, Default)]
pub struct GlobalShortcutState {
    current_shortcut: Arc<Mutex<Option<String>>>,
    active: Arc<Mutex<bool>>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl GlobalShortcutState {
    pub fn new() -> Self {
        Self {
            current_shortcut: Arc::new(Mutex::new(Some(DEFAULT_HISTORY_SHORTCUT.to_string()))),
            active: Arc::new(Mutex::new(false)),
            last_error: Arc::new(Mutex::new(None)),
        }
    }

    pub fn set_active(&self, shortcut: &str, active: bool, error: Option<String>) {
        if let Ok(mut sc) = self.current_shortcut.lock() {
            *sc = Some(shortcut.to_string());
        }
        if let Ok(mut act) = self.active.lock() {
            *act = active;
        }
        if let Ok(mut err) = self.last_error.lock() {
            *err = error;
        }
    }

    pub fn status(&self, platform_supported: bool) -> GlobalShortcutStatus {
        let shortcut = self
            .current_shortcut
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_else(|| DEFAULT_HISTORY_SHORTCUT.to_string());

        let active = self.active.lock().map(|g| *g).unwrap_or(false);
        let error = self.last_error.lock().ok().and_then(|g| g.clone());

        GlobalShortcutStatus {
            shortcut,
            active,
            platform_supported,
            error,
        }
    }
}

/// Service managing dynamic registration, unregistration, and lifecycle of global shortcuts.
#[derive(Debug, Clone)]
pub struct GlobalShortcutService {
    pub state: Arc<GlobalShortcutState>,
    pub listener_stop: Arc<AtomicBool>,
    active_listener_stop: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl GlobalShortcutService {
    pub fn new() -> Self {
        Self {
            state: Arc::new(GlobalShortcutState::new()),
            listener_stop: Arc::new(AtomicBool::new(false)),
            active_listener_stop: Arc::new(Mutex::new(None)),
        }
    }

    pub fn stop(&self) {
        self.listener_stop.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.active_listener_stop.lock() {
            if let Some(token) = guard.take() {
                token.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Stop any previously spawned listener thread and return a fresh stop flag
    /// for the replacement listener without racing against the exiting thread.
    pub fn next_listener_stop(&self) -> Arc<AtomicBool> {
        let fresh = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = self.active_listener_stop.lock() {
            if let Some(prev) = guard.replace(fresh.clone()) {
                prev.store(true, Ordering::SeqCst);
            }
        }
        fresh
    }

    pub fn status(&self) -> GlobalShortcutStatus {
        self.state.status(global_shortcuts_supported())
    }

    pub fn update_shortcut(&self, raw: &str) -> Result<GlobalShortcutStatus> {
        match probe_shortcut_availability(raw) {
            Ok(key) => {
                let canonical = key.canonical();
                self.state.set_active(&canonical, true, None);
                Ok(self.status())
            }
            Err(e) => {
                let err_msg = e.to_string();
                let prev_shortcut = self
                    .state
                    .current_shortcut
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .unwrap_or_else(|| DEFAULT_HISTORY_SHORTCUT.to_string());
                self.state.set_active(&prev_shortcut, false, Some(err_msg));
                Err(e)
            }
        }
    }
}

/// Whether the host display session supports cross-application global key interception.
pub fn global_shortcuts_supported() -> bool {
    #[cfg(target_os = "windows")]
    {
        true
    }

    #[cfg(target_os = "linux")]
    {
        crate::platform::hotkeys_linux::is_supported()
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

/// Validate and probe whether a shortcut string is syntactically valid and non-conflicting.
pub fn probe_shortcut_availability(raw: &str) -> Result<ShortcutKey> {
    let key = ShortcutKey::parse(raw)?;

    #[cfg(target_os = "windows")]
    {
        if !key.is_sequence() {
            const PROBE_ID: i32 = 0x4C44;
            crate::platform::hotkeys_windows::register_hotkey(PROBE_ID, &key)?;
            let _ = crate::platform::hotkeys_windows::unregister_hotkey(PROBE_ID);
        }
    }

    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shortcut_parsing_and_canonical_formatting() {
        let parsed = ShortcutKey::parse("ctrl+shift+v").unwrap();
        assert!(parsed.ctrl);
        assert!(parsed.shift);
        assert!(!parsed.alt);
        assert_eq!(parsed.key, "V");
        assert_eq!(parsed.canonical(), "Ctrl+Shift+V");

        let custom = ShortcutKey::parse("CommandOrControl+Alt+Shift+H").unwrap();
        assert!(custom.ctrl);
        assert!(custom.alt);
        assert!(custom.shift);
        assert_eq!(custom.key, "H");
        assert_eq!(custom.canonical(), "Ctrl+Alt+Shift+H");
    }

    #[test]
    fn test_shortcut_parsing_errors() {
        assert!(ShortcutKey::parse("").is_err());
        assert!(ShortcutKey::parse("Ctrl+Shift").is_err());
        assert!(ShortcutKey::parse("Ctrl+A+B+C").is_err()); // More than two sequence keys
    }

    #[test]
    fn test_global_shortcut_state() {
        let state = GlobalShortcutState::new();
        let status = state.status(true);
        assert_eq!(status.shortcut, DEFAULT_HISTORY_SHORTCUT);
        assert!(!status.active);

        state.set_active("Ctrl+Shift+V", true, None);
        let updated = state.status(true);
        assert!(updated.active);
        assert!(updated.error.is_none());
    }

    #[test]
    fn test_shortcut_probe() {
        let valid = probe_shortcut_availability("Ctrl+Shift+V");
        assert!(valid.is_ok());

        let invalid = probe_shortcut_availability("InvalidKeyString");
        assert!(invalid.is_err());
    }

    #[test]
    fn test_to_tauri_shortcut_and_conflict_validation() {
        let chord = ShortcutKey::parse("ctrl+p").unwrap();
        assert_eq!(chord.to_tauri_shortcut().as_deref(), Some("Control+P"));

        let seq = ShortcutKey::parse("Ctrl+V+Z").unwrap();
        assert_eq!(seq.to_tauri_shortcut(), None);

        assert!(validate_shortcut_conflicts(&[
            ("historyPopup", "Ctrl+P"),
            ("quickAccess", "Ctrl+Shift+Space"),
        ])
        .is_ok());

        assert!(validate_shortcut_conflicts(&[
            ("historyPopup", "ctrl+shift+v"),
            ("quickAccess", "CommandOrControl+Shift+V"),
        ])
        .is_err());
    }
}
