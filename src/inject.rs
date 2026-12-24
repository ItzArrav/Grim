//! Text delivery into the focused application.
//!
//! - `paste`: put text on the clipboard, send Ctrl+V, restore the old clipboard text.
//!   Fast and reliable everywhere, briefly touches the clipboard.
//! - `type`: SendInput unicode keystrokes. Doesn't touch the clipboard, but some apps
//!   (games with raw input, some Electron apps) drop synthetic unicode input.

use anyhow::{bail, Context, Result};
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
};

use crate::config::OutputMethod;

const VK_RETURN: u16 = 0x0D;
const VK_TAB: u16 = 0x09;
const VK_CONTROL: u16 = 0x11;
const VK_A: u16 = 0x41;
const VK_C: u16 = 0x43;
const VK_V: u16 = 0x56;
const VK_X: u16 = 0x58;
const VK_Z: u16 = 0x5A;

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

fn send_ctrl_v() -> Result<()> {
    let events = [
        key_input(VK_CONTROL, 0, 0),
        key_input(VK_V, 0, 0),
        key_input(VK_V, 0, KEYEVENTF_KEYUP),
        key_input(VK_CONTROL, 0, KEYEVENTF_KEYUP),
    ];
    send(&events)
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

fn mod_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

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

/// Opens an `http://` or `https://` URL in the user's default browser.
pub fn open_url(url: &str) -> Result<()> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        bail!("refusing to open non-http URL");
    }
    std::process::Command::new("explorer.exe")
        .arg(trimmed)
        .creation_flags(0x0800_0000)
        .spawn()
        .context("launching browser for URL")?;
    Ok(())
}

/// Sends a single Enter (`VK_RETURN`) keystroke to the foreground window.
pub fn press_enter() -> Result<()> {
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
