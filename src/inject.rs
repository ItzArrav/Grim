//! Text delivery into the focused application.
//!
//! - `paste`: put text on the clipboard, send Ctrl+V, restore the old clipboard text.
//!   Fast and reliable everywhere, briefly touches the clipboard.
//! - `type`: SendInput unicode keystrokes. Doesn't touch the clipboard, but some apps
//!   (games with raw input, some Electron apps) drop synthetic unicode input.

use anyhow::{bail, Context, Result};
use std::mem::size_of;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY,
};

use crate::config::OutputMethod;

const VK_RETURN: u16 = 0x0D;
const VK_TAB: u16 = 0x09;
const VK_CONTROL: u16 = 0x11;
const VK_V: u16 = 0x56;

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
