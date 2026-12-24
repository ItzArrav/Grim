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
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, SetForegroundWindow,
};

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

/// Active window title (empty if unavailable).
pub fn foreground_title() -> String {
    #[cfg(windows)]
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return String::new();
        }
        OsString::from_wide(&buf[..len as usize])
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            if let Ok(out) = std::process::Command::new("xdotool")
                .args(["getactivewindow", "getwindowname"])
                .output()
            {
                if out.status.success() {
                    return String::from_utf8_lossy(&out.stdout).trim().to_string();
                }
            }
        }
        String::new()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        String::new()
    }
}

/// Extracts well-known web app / site names from a browser window title.
pub fn browser_site(title: &str) -> Option<&'static str> {
    let l = title.to_ascii_lowercase();
    for (needle, name) in [
        ("gmail", "Gmail"),
        ("github", "GitHub"),
        ("whatsapp", "WhatsApp"),
        ("youtube", "YouTube"),
        ("slack", "Slack"),
        ("notion", "Notion"),
        ("google docs", "Google Docs"),
        ("stackoverflow", "StackOverflow"),
        ("reddit", "Reddit"),
        ("chatgpt", "ChatGPT"),
        ("claude", "Claude"),
    ] {
        if l.contains(needle) {
            return Some(name);
        }
    }
    None
}

/// Detects active video/voice meeting platforms from window app + title.
///
/// Matches dedicated meeting apps cleanly (`Zoom`, `Microsoft Teams`, `Webex`, `Chime`, `Skype`)
/// and call/meeting-specific titles in browsers and chat apps (`Google Meet`, `Jitsi Meet`,
/// `Whereby`, `BlueJeans`, `GoTo Meeting`, `Slack` Huddles, `Discord` / `WhatsApp` / `Telegram` calls)
/// so regular chat windows do not false-trigger.
pub fn detect_meeting_platform(app: &str, title: &str) -> Option<&'static str> {
    let app_l = app.trim().to_ascii_lowercase();
    let t = title.trim().to_ascii_lowercase();

    if app_l.contains("zoom")
        || t.contains("zoom meeting")
        || t.contains("zoom workplace")
        || t.contains("zoom.us")
    {
        return Some("Zoom");
    }
    if t.contains("meet.google.com")
        || t.contains("google meet")
        || (app_profile(app) == AppProfile::Browser && t.starts_with("meet - "))
        || t.starts_with("meet - ")
    {
        return Some("Google Meet");
    }
    if app_l.contains("teams")
        || t.contains("microsoft teams")
        || t.contains("teams.microsoft.com")
        || t.contains("teams.live.com")
    {
        return Some("Microsoft Teams");
    }
    if app_l.contains("webex") || t.contains("webex") {
        return Some("Cisco Webex");
    }
    if t.contains("jitsi meet") || t.contains("meet.jit.si") {
        return Some("Jitsi Meet");
    }
    if t.contains("whereby") {
        return Some("Whereby");
    }
    if t.contains("bluejeans") {
        return Some("BlueJeans");
    }
    if app_l.contains("gotomeeting") || t.contains("goto meeting") || t.contains("gotomeeting") {
        return Some("GoTo Meeting");
    }
    if app_l.contains("chime") || t.contains("amazon chime") {
        return Some("Amazon Chime");
    }
    if app_l == "skype" || t.contains("skype") {
        return Some("Skype");
    }
    if t.contains("around.co") || app_l == "around" {
        return Some("Around");
    }
    if app_l == "tuple" || t.starts_with("tuple") {
        return Some("Tuple");
    }
    if (app_l.contains("slack") || t.contains("slack")) && t.contains("huddle") {
        return Some("Slack Huddle");
    }
    if (app_l.contains("discord") || t.contains("discord"))
        && (t.contains("voice") || t.contains("call") || t.contains("stage") || t.contains("huddle"))
    {
        return Some("Discord Call");
    }
    if (app_l.contains("whatsapp") || t.contains("whatsapp"))
        && (t.contains("call") || t.contains("video"))
    {
        return Some("WhatsApp Call");
    }
    if (app_l.contains("telegram") || app_l.contains("ayugram") || t.contains("telegram"))
        && (t.contains("call") || t.contains("voice chat") || t.contains("video chat"))
    {
        return Some("Telegram Call");
    }
    None
}

/// Restores keyboard focus to `hwnd` before pasting from Paste Last.
pub fn focus_hwnd(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    #[cfg(windows)]
    unsafe {
        let _ = SetForegroundWindow(hwnd as _);
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            let _ = std::process::Command::new("xdotool")
                .args(["windowactivate", &hwnd.to_string()])
                .status();
        }
    }
}

/// Indexes up to ~20 source filenames from the active project workspace when focused in a code IDE.
pub fn workspace_terms(
    title: &str,
    app: &str,
    extra_dirs: &[String],
    config_dir: &std::path::Path,
) -> Vec<String> {
    if app_profile(app) != AppProfile::Code {
        return Vec::new();
    }
    let title_l = title.to_ascii_lowercase();
    let mut roots: Vec<std::path::PathBuf> = extra_dirs
        .iter()
        .map(|s| std::path::PathBuf::from(s.trim()))
        .filter(|p| p.is_dir())
        .collect();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if config_dir.is_dir() {
        roots.push(config_dir.to_path_buf());
    }

    let mut chosen: Option<std::path::PathBuf> = None;
    for r in &roots {
        if let Some(name) = r.file_name().and_then(|s| s.to_str()) {
            if title_l.contains(&name.to_ascii_lowercase()) {
                chosen = Some(r.clone());
                break;
            }
        }
    }
    let root = chosen.or_else(|| roots.into_iter().next());
    let Some(root) = root else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut stack = vec![(root, 0usize)];
    let mut visited = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited += 1;
            if visited > 180 || out.len() >= 18 {
                break;
            }
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || matches!(name.as_str(), "target" | "node_modules" | "dist") {
                continue;
            }
            if p.is_dir() {
                if depth < 2 {
                    stack.push((p, depth + 1));
                }
            } else if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                if matches!(
                    ext,
                    "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "md" | "toml"
                ) && !out.contains(&name)
                {
                    out.push(name);
                }
            }
        }
    }
    out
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
        "zoom" => "Zoom".into(),
        "ms-teams" | "teams" | "teams-for-linux" => "Microsoft Teams".into(),
        "webex" | "ciscojabber" => "Webex".into(),
        "skype" | "skypeforlinux" => "Skype".into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_major_meeting_platforms() {
        assert_eq!(
            detect_meeting_platform("Chrome", "Meet - abc-defg-hij - Google Chrome"),
            Some("Google Meet")
        );
        assert_eq!(
            detect_meeting_platform("Zoom", "Zoom Meeting"),
            Some("Zoom")
        );
        assert_eq!(
            detect_meeting_platform("Microsoft Teams", "Daily Standup | Microsoft Teams"),
            Some("Microsoft Teams")
        );
        assert_eq!(
            detect_meeting_platform("Slack", "engineering - Huddle | Slack"),
            Some("Slack Huddle")
        );
        assert_eq!(
            detect_meeting_platform("Discord", "General Voice Channel - Discord"),
            Some("Discord Call")
        );
        assert_eq!(
            detect_meeting_platform("Discord", "#general - Discord"),
            None
        );
        assert_eq!(
            detect_meeting_platform("Chrome", "Jitsi Meet - Weekly Sync"),
            Some("Jitsi Meet")
        );
    }
}
