//! Text delivery into the focused application.
//!
//! - `paste`: put text on the clipboard, send Ctrl+V, restore the old clipboard text.
//!   Fast and reliable everywhere, briefly touches the clipboard.
//! - `type`: SendInput unicode keystrokes. Doesn't touch the clipboard, but some apps
//!   (games with raw input, some Electron apps) drop synthetic unicode input.

use anyhow::{bail, Context, Result};
#[cfg(windows)]
use std::mem::size_of;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::thread;
use std::time::Duration;
#[cfg(windows)]
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
};

use crate::config::OutputMethod;

const VK_RETURN: u16 = 0x0D;
#[cfg(windows)]
const VK_TAB: u16 = 0x09;
#[cfg(windows)]
const VK_CONTROL: u16 = 0x11;
const VK_A: u16 = 0x41;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;
const VK_X: u16 = 0x58;
const VK_Z: u16 = 0x5A;

#[cfg(windows)]
fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk as VIRTUAL_KEY,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(windows)]
fn send(inputs: &[INPUT]) -> Result<()> {
    if inputs.is_empty() {
        return Ok(());
    }
    // SAFETY: `inputs` is a valid slice of INPUT for the duration of the call.
    let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        bail!(
            "SendInput injected {sent}/{} events ({})",
            inputs.len(),
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

#[cfg(windows)]
fn type_text(text: &str) -> Result<()> {
    // Batch events to keep the SendInput call small and responsive.
    let mut batch: Vec<INPUT> = Vec::with_capacity(128);
    let flush = |batch: &mut Vec<INPUT>| -> Result<()> {
        send(batch)?;
        batch.clear();
        Ok(())
    };

    for ch in text.chars() {
        match ch {
            '\r' => continue,
            '\n' => {
                batch.push(key_input(VK_RETURN, 0, 0));
                batch.push(key_input(VK_RETURN, 0, KEYEVENTF_KEYUP));
            }
            '\t' => {
                batch.push(key_input(VK_TAB, 0, 0));
                batch.push(key_input(VK_TAB, 0, KEYEVENTF_KEYUP));
            }
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    batch.push(key_input(0, *unit, KEYEVENTF_UNICODE));
                    batch.push(key_input(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                }
            }
        }
        if batch.len() >= 120 {
            flush(&mut batch)?;
        }
    }
    flush(&mut batch)
}

#[cfg(windows)]
fn send_ctrl_v() -> Result<()> {
    let events = [
        key_input(VK_CONTROL, 0, 0),
        key_input(VK_V, 0, 0),
        key_input(VK_V, 0, KEYEVENTF_KEYUP),
        key_input(VK_CONTROL, 0, KEYEVENTF_KEYUP),
    ];
    send(&events)
}

#[cfg(target_os = "linux")]
mod linux_inject {
    use super::*;
    use std::process::Command;

    fn has_cmd(name: &str) -> bool {
        Command::new("which")
            .arg(name)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn is_wayland() -> bool {
        std::env::var_os("WAYLAND_DISPLAY").is_some()
    }

    fn ydotool_keycode(vk: u16) -> u16 {
        match vk {
            VK_RETURN => 28,
            VK_A => 30,
            VK_C => 46,
            VK_V => 47,
            VK_X => 45,
            VK_Z => 44,
            _ => 0,
        }
    }

    fn x11_keyname(vk: u16) -> &'static str {
        match vk {
            VK_RETURN => "Return",
            VK_A => "a",
            VK_C => "c",
            VK_V => "v",
            VK_X => "x",
            VK_Z => "z",
            _ => "",
        }
    }

    pub fn type_text(text: &str) -> Result<()> {
        if is_wayland() {
            if has_cmd("wtype") {
                let st = Command::new("wtype").args(["--", text]).status()?;
                if st.success() {
                    return Ok(());
                }
            }
            if has_cmd("ydotool") {
                let st = Command::new("ydotool")
                    .args(["type", "--key-delay", "2", "--", text])
                    .status()?;
                if st.success() {
                    return Ok(());
                }
            }
        }
        if has_cmd("xdotool") {
            let st = Command::new("xdotool")
                .args(["type", "--clearmodifiers", "--delay", "2", "--", text])
                .status()?;
            if st.success() {
                return Ok(());
            }
        }
        bail!("install xdotool (X11/Mint XFCE) or ydotool/wtype (Wayland/Ubuntu/Fedora) for typing")
    }

    pub fn press_enter() -> Result<()> {
        if is_wayland() {
            if has_cmd("wtype") {
                let st = Command::new("wtype").args(["-k", "Return"]).status()?;
                if st.success() {
                    return Ok(());
                }
            }
            if has_cmd("ydotool") {
                let st = Command::new("ydotool").args(["key", "28:1", "28:0"]).status()?;
                if st.success() {
                    return Ok(());
                }
            }
        }
        if has_cmd("xdotool") {
            let st = Command::new("xdotool")
                .args(["key", "--clearmodifiers", "Return"])
                .status()?;
            if st.success() {
                return Ok(());
            }
        }
        bail!("install xdotool (X11) or ydotool/wtype (Wayland) to press Enter")
    }

    pub fn send_ctrl_shortcut(vk: u16) -> Result<()> {
        let kname = x11_keyname(vk);
        if kname.is_empty() {
            bail!("unsupported shortcut key");
        }
        if is_wayland() {
            if has_cmd("wtype") {
                let st = Command::new("wtype")
                    .args(["-M", "ctrl", "-k", kname, "-m", "ctrl"])
                    .status()?;
                if st.success() {
                    return Ok(());
                }
            }
            if has_cmd("ydotool") {
                let kc = ydotool_keycode(vk);
                if kc != 0 {
                    let down = format!("{kc}:1");
                    let up = format!("{kc}:0");
                    let st = Command::new("ydotool")
                        .args(["key", "29:1", &down, &up, "29:0"])
                        .status()?;
                    if st.success() {
                        return Ok(());
                    }
                }
            }
        }
        if has_cmd("xdotool") {
            let combo = format!("ctrl+{kname}");
            let st = Command::new("xdotool")
                .args(["key", "--clearmodifiers", &combo])
                .status()?;
            if st.success() {
                return Ok(());
            }
        }
        bail!("install xdotool (X11) or ydotool/wtype (Wayland) for Ctrl+{kname}")
    }

    pub fn send_ctrl_v() -> Result<()> {
        send_ctrl_shortcut(VK_V)
    }

    pub fn try_copy_selection() -> Option<String> {
        // Check Linux primary selection first (`wl-paste -p` / `xclip -o`) since it avoids touching Ctrl+C.
        if is_wayland() && has_cmd("wl-paste") {
            if let Ok(out) = Command::new("wl-paste").args(["--primary", "--no-newline"]).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        } else if has_cmd("xclip") {
            if let Ok(out) = Command::new("xclip").args(["-o", "-selection", "primary"]).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
        // Fallback: save clipboard, send Ctrl+C, restore.
        let prev = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok());
        let sentinel = "__grim_sel_probe__";
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(sentinel.to_string());
        }
        let _ = send_ctrl_shortcut(VK_C);
        let mut copied = None;
        for _ in 0..8 {
            thread::sleep(Duration::from_millis(14));
            if let Ok(mut cb) = arboard::Clipboard::new() {
                if let Ok(txt) = cb.get_text() {
                    if txt != sentinel && !txt.trim().is_empty() {
                        copied = Some(txt.trim().to_string());
                        break;
                    }
                }
            }
        }
        if let Some(old) = prev {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(old);
            }
        }
        copied
    }
}

#[cfg(target_os = "linux")]
use linux_inject::{send_ctrl_v, type_text};

#[cfg(not(any(windows, target_os = "linux")))]
fn type_text(_text: &str) -> Result<()> {
    bail!("text injection is only supported on Windows and Linux")
}

#[cfg(not(any(windows, target_os = "linux")))]
fn send_ctrl_v() -> Result<()> {
    bail!("text injection is only supported on Windows and Linux")
}

fn paste_text(text: &str, restore_clipboard: bool) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new().context("opening clipboard")?;
    let previous = if restore_clipboard {
        clipboard.get_text().ok()
    } else {
        None
    };
    clipboard.set_text(text.to_owned()).context("setting clipboard text")?;
    drop(clipboard);

    // Give the clipboard a moment to settle before the paste keystroke.
    thread::sleep(Duration::from_millis(25));
    send_ctrl_v()?;

    if let Some(prev) = previous {
        // Wait for the focused app to read the clipboard, then restore.
        thread::sleep(Duration::from_millis(180));
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(prev);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn mod_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

#[cfg(windows)]
fn wait_modifiers_up() {
    for _ in 0..15 {
        if !mod_down(0x10) && !mod_down(0x11) && !mod_down(0x12) && !mod_down(0x5B) && !mod_down(0x5C) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Sends a Ctrl+<key> shortcut (`Z`, `A`, `C`, `X`, `V`) to the foreground window.
pub fn send_ctrl_shortcut(vk: u16) -> Result<()> {
    #[cfg(windows)]
    {
        wait_modifiers_up();
        let ctrl_scan = unsafe { MapVirtualKeyW(VK_CONTROL as u32, MAPVK_VK_TO_VSC) as u16 };
        let key_scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
        let events = [
            key_input(VK_CONTROL, ctrl_scan, 0),
            key_input(vk, key_scan, 0),
            key_input(vk, key_scan, KEYEVENTF_KEYUP),
            key_input(VK_CONTROL, ctrl_scan, KEYEVENTF_KEYUP),
        ];
        send(&events)
    }
    #[cfg(target_os = "linux")]
    {
        linux_inject::send_ctrl_shortcut(vk)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = vk;
        bail!("shortcuts are only supported on Windows and Linux")
    }
}

pub fn send_undo() -> Result<()> {
    send_ctrl_shortcut(VK_Z)
}

pub fn send_select_all() -> Result<()> {
    send_ctrl_shortcut(VK_A)
}

pub fn send_copy() -> Result<()> {
    send_ctrl_shortcut(VK_C)
}

pub fn send_cut() -> Result<()> {
    send_ctrl_shortcut(VK_X)
}

pub fn send_paste_shortcut() -> Result<()> {
    send_ctrl_shortcut(VK_V)
}

/// Copies the active window's highlighted text via Ctrl+C without disturbing the clipboard
/// when nothing is selected, and restores previous clipboard text afterward.
pub fn try_copy_selection() -> Option<String> {
    #[cfg(windows)]
    {
        let prev = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok());
        let seq_before = unsafe { GetClipboardSequenceNumber() };
        if send_copy().is_err() {
            return None;
        }
        let mut changed = false;
        for _ in 0..8 {
            thread::sleep(Duration::from_millis(12));
            if unsafe { GetClipboardSequenceNumber() } != seq_before {
                changed = true;
                break;
            }
        }
        if !changed {
            return None;
        }
        let selected = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(old) = prev {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(old);
            }
        }
        selected
    }
    #[cfg(target_os = "linux")]
    {
        linux_inject::try_copy_selection()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// Opens an `http://` or `https://` URL in the user's default browser.
pub fn open_url(url: &str) -> Result<()> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        bail!("refusing to open non-http URL");
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(trimmed)
            .creation_flags(0x0800_0000)
            .spawn()
            .context("launching browser for URL")?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .context("launching xdg-open for URL")?;
    }
    Ok(())
}

/// Sends a single Enter (`VK_RETURN`) keystroke to the foreground window.
pub fn press_enter() -> Result<()> {
    #[cfg(windows)]
    {
        // Wait briefly if Shift/Ctrl/Alt/Win is still settling after hotkey release so chat apps
        // (Telegram/AyuGram, WhatsApp, Discord) don't treat Enter as Shift+Enter (newline).
        wait_modifiers_up();
        let scan = unsafe { MapVirtualKeyW(VK_RETURN as u32, MAPVK_VK_TO_VSC) as u16 };
        let events = [
            key_input(VK_RETURN, scan, 0),
            key_input(VK_RETURN, scan, KEYEVENTF_KEYUP),
        ];
        send(&events)
    }
    #[cfg(target_os = "linux")]
    {
        linux_inject::press_enter()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        bail!("press_enter is only supported on Windows and Linux")
    }
}

/// Injects `text` into the foreground window using the configured method.
pub fn deliver(text: &str, method: OutputMethod, restore_clipboard: bool) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    match method {
        OutputMethod::Paste => paste_text(text, restore_clipboard),
        OutputMethod::Type => type_text(text),
    }
}
