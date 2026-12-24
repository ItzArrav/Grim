//! Friendly name of the foreground app (for the history list: "Slack - 0:18 - English").

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppProfile {
    Chat,
    Terminal,
    Code,
    Browser,
    Document,
}

/// Maps a friendly app name to a formatting profile for cross-app context awareness.
pub fn app_profile(app: &str) -> AppProfile {
    match app {
        "AyuGram" | "Telegram" | "WhatsApp" | "Discord" | "Slack" => AppProfile::Chat,
        "Terminal" | "PowerShell" | "Command Prompt" => AppProfile::Terminal,
        "VS Code" | "Editor" | "Antigravity" => AppProfile::Code,
        "Brave" | "Chrome" | "Edge" | "Firefox" => AppProfile::Browser,
        _ => AppProfile::Document,
    }
}

/// Opaque handle of the current foreground window (0 when none).
pub fn foreground_hwnd() -> isize {
    // SAFETY: plain Win32 query.
    unsafe { GetForegroundWindow() as isize }
}

/// True when `hwnd` is non-zero and currently in the foreground.
pub fn is_foreground_hwnd(hwnd: isize) -> bool {
    hwnd != 0 && foreground_hwnd() == hwnd
}

/// True when Grim's own window has focus (dictating into the dashboard should not paste
/// into its search box; the result still lands in history).
pub fn foreground_is_self() -> bool {
    // SAFETY: plain Win32 queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid != 0 && pid == std::process::id()
    }
}

pub fn foreground_app() -> String {
    // SAFETY: plain Win32 queries; every handle is checked and closed.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return "App".into();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return "App".into();
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return "App".into();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return "App".into();
        }
        let path = OsString::from_wide(&buf[..len as usize])
            .to_string_lossy()
            .to_string();
        let stem = std::path::Path::new(&path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        friendly(stem)
    }
}

fn friendly(stem: &str) -> String {
    let key = stem.to_ascii_lowercase();
    match key.as_str() {
        "" => "App".into(),
        "code" => "VS Code".into(),
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "brave" => "Brave".into(),
        "notepad" => "Notepad".into(),
        "notepad++" => "Notepad++".into(),
        "windowsterminal" | "wt" => "Terminal".into(),
        "cmd" => "Command Prompt".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        "wezterm-gui" | "alacritty" | "kitty" => "Terminal".into(),
        "cursor" | "windsurf" => "Editor".into(),
        "explorer" => "File Explorer".into(),
        "winword" => "Word".into(),
        "excel" => "Excel".into(),
        "powerpnt" => "PowerPoint".into(),
        "outlook" => "Outlook".into(),
        "slack" => "Slack".into(),
        "discord" => "Discord".into(),
        "telegram" => "Telegram".into(),
        "ayugram" => "AyuGram".into(),
        "whatsapp" => "WhatsApp".into(),
        "notion" => "Notion".into(),
        "obsidian" => "Obsidian".into(),
        "applicationframehost" => "App".into(),
        _ => {
            let mut s = stem.to_string();
            if let Some(first) = s.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            s
        }
    }
}
