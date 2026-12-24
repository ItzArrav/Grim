//! Friendly name of the foreground app (for the history list: "Slack - 0:18 - English").

#[cfg(windows)]
use std::ffi::OsString;
#[cfg(windows)]
use std::os::windows::ffi::OsStringExt;
#[cfg(windows)]
use windows_sys::Win32::Foundation::CloseHandle;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
#[cfg(windows)]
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

/// Opaque handle of the current foreground window (0 when none / unavailable).
pub fn foreground_hwnd() -> isize {
    #[cfg(windows)]
    // SAFETY: plain Win32 query.
    return unsafe { GetForegroundWindow() as isize };
    #[cfg(target_os = "linux")]
    return linux_active_xid();
    #[cfg(not(any(windows, target_os = "linux")))]
    return 0;
}

/// True when `hwnd` is non-zero and currently in the foreground (on Linux Wayland where
/// window handles may be unavailable, `hwnd == 0` allows pending sends carefully).
pub fn is_foreground_hwnd(hwnd: isize) -> bool {
    #[cfg(windows)]
    return hwnd != 0 && foreground_hwnd() == hwnd;
    #[cfg(target_os = "linux")]
    {
        if hwnd == 0 {
            return true;
        }
        return foreground_hwnd() == hwnd;
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = hwnd;
        false
    }
}

/// True when Grim's own window has focus (dictating into the dashboard should not paste
/// into its search box; the result still lands in history).
pub fn foreground_is_self() -> bool {
    #[cfg(windows)]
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
    #[cfg(target_os = "linux")]
    {
        linux_active_pid().map(|p| p == std::process::id()).unwrap_or(false)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

pub fn foreground_app() -> String {
    #[cfg(windows)]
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
    #[cfg(target_os = "linux")]
    {
        if let Some(pid) = linux_active_pid() {
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) {
                return friendly(comm.trim());
            }
        }
        "App".into()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        "App".into()
    }
}

#[cfg(target_os = "linux")]
fn linux_active_xid() -> isize {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return 0;
    }
    let Ok(out) = std::process::Command::new("xdotool").arg("getactivewindow").output() else {
        return 0;
    };
    if !out.status.success() {
        return 0;
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<isize>()
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn linux_active_pid() -> Option<u32> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        if let Ok(out) = std::process::Command::new("xdotool")
            .args(["getactivewindow", "getwindowpid"])
            .output()
        {
            if out.status.success() {
                if let Ok(pid) = String::from_utf8_lossy(&out.stdout).trim().parse::<u32>() {
                    return Some(pid);
                }
            }
        }
    }
    None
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
        "windowsterminal" | "wt" | "xfce4-terminal" | "gnome-terminal-" | "gnome-terminal"
        | "konsole" | "tilix" | "terminator" | "mate-terminal" => "Terminal".into(),
        "cmd" => "Command Prompt".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        "wezterm-gui" | "alacritty" | "kitty" => "Terminal".into(),
        "cursor" | "windsurf" => "Editor".into(),
        "antigravity" => "Antigravity".into(),
        "explorer" | "thunar" | "nautilus" | "dolphin" => "File Explorer".into(),
        "winword" | "soffice.bin" => "Word".into(),
        "excel" => "Excel".into(),
        "powerpnt" => "PowerPoint".into(),
        "outlook" | "thunderbird" => "Outlook".into(),
        "slack" => "Slack".into(),
        "discord" | "vesktop" => "Discord".into(),
        "telegram" | "telegram-deskto" => "Telegram".into(),
        "ayugram" | "ayugram-desktop" => "AyuGram".into(),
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
