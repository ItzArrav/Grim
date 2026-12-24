//! Global hotkey capture:
//! - Windows: low-level keyboard hook (`WH_KEYBOARD_LL`), swallowing only the trigger key.
//! - Linux: non-exclusive `/dev/input/event*` evdev monitor (works on X11/Mint XFCE and
//!   Wayland/Ubuntu/Fedora alike).

use anyhow::Result;
#[cfg(windows)]
use anyhow::bail;
use crossbeam_channel::Sender;
#[cfg(windows)]
use std::cell::Cell;
#[cfg(windows)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::thread;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION,
    KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
    Released,
    PasteLast,
}

const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 2;
const MOD_ALT: u32 = 4;
const MOD_WIN: u32 = 8;

// Virtual-key codes (kept local so we don't depend on VIRTUAL_KEY newtypes).
const VK_LSHIFT: u32 = 0xA0;
const VK_RSHIFT: u32 = 0xA1;
const VK_LCONTROL: u32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;
const VK_LMENU: u32 = 0xA4;
const VK_RMENU: u32 = 0xA5;
const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;
const VK_CAPITAL: u32 = 0x14;
const VK_PAUSE: u32 = 0x13;
const VK_SCROLL: u32 = 0x91;
const VK_SPACE: u32 = 0x20;
const VK_RETURN: u32 = 0x0D;
const VK_TAB: u32 = 0x09;
const VK_ESCAPE: u32 = 0x1B;
const VK_INSERT: u32 = 0x2D;
const VK_DELETE: u32 = 0x2E;
const VK_HOME: u32 = 0x24;
const VK_END: u32 = 0x23;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_F1: u32 = 0x70;
const VK_F23: u32 = 0x86;

/// A parsed hotkey: zero or more required modifiers plus one trigger key.
#[derive(Debug, Clone, Copy)]
pub struct Trigger {
    pub main_vk: u32,
    pub required_mods: u32,
    /// Fire on `main_vk` whatever modifiers are held. Used by the `copilot` preset: laptop
    /// firmware sends different chords for that key (Win+Shift+F23, Shift+F23, Win+F23, ...).
    pub ignore_mods: bool,
}

impl Trigger {
    pub fn parse(input: &str) -> Result<Self> {
        let s = input.trim().to_ascii_lowercase();
        if s.is_empty() {
            bail!("hotkey.trigger is empty");
        }

        // The Copilot key: firmware sends a chord, but which one varies per laptop. Match F23
        // with any (or no) modifiers so the single key always works. If your laptop sends
        // Win+C instead, use --sniff-keys and set trigger = "win+c".
        if s == "copilot" || s == "copilot_key" {
            return Ok(Self {
                main_vk: VK_F23,
                required_mods: 0,
                ignore_mods: true,
            });
        }

        // Single-key presets.
        let preset = match s.as_str() {
            "right_ctrl" | "rctrl" | "right_control" => Some((VK_RCONTROL, 0)),
            "right_alt" | "ralt" => Some((VK_RMENU, 0)),
            "capslock" | "caps_lock" => Some((VK_CAPITAL, 0)),
            "pause" | "break" => Some((VK_PAUSE, 0)),
            "scroll_lock" | "scrolllock" => Some((VK_SCROLL, 0)),
            _ => match key_vk(&s) {
                Some(vk) if s.starts_with('f') && s[1..].chars().all(|c| c.is_ascii_digit()) => Some((vk, 0)),
                _ => None,
            },
        };
        if let Some((main_vk, required_mods)) = preset {
            return Ok(Self {
                main_vk,
                required_mods,
                ignore_mods: false,
            });
        }

        // Custom combos: "ctrl+alt+space", "win+shift+f23", "capslock" was handled above.
        let parts: Vec<&str> = s.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
        if parts.len() < 2 {
            bail!("unknown hotkey trigger '{input}' (try copilot, right_ctrl, capslock, f13..f24, or ctrl+alt+space)");
        }
        let mut required_mods = 0u32;
        for part in &parts[..parts.len() - 1] {
            match *part {
                "ctrl" | "control" => required_mods |= MOD_CTRL,
                "shift" => required_mods |= MOD_SHIFT,
                "alt" | "option" => required_mods |= MOD_ALT,
                "win" | "super" | "meta" | "cmd" => required_mods |= MOD_WIN,
                other => bail!("unknown modifier '{other}' in hotkey '{input}'"),
            }
        }
        let key_name = parts[parts.len() - 1];
        let main_vk = key_vk(key_name)
            .ok_or_else(|| anyhow::anyhow!("unknown key '{key_name}' in hotkey '{input}'"))?;
        Ok(Self {
            main_vk,
            required_mods,
            ignore_mods: false,
        })
    }

    pub fn describe(&self) -> String {
        if self.ignore_mods && self.main_vk == VK_F23 {
            return "copilot key".into();
        }
        let mut parts: Vec<String> = self
            .modifier_labels()
            .into_iter()
            .map(|m| m.to_ascii_lowercase())
            .collect();
        parts.push(key_label(self.main_vk).to_ascii_lowercase());
        parts.join("+")
    }

    /// Human-friendly key caps for the UI, e.g. ["Shift", "Win", "F23"] or ["Ctrl", "Alt", "Space"].
    pub fn keycaps(&self) -> Vec<String> {
        if self.ignore_mods && self.main_vk == VK_F23 {
            return vec!["Copilot".into()];
        }
        let mut parts = self.modifier_labels();
        parts.push(key_label(self.main_vk));
        parts
    }

    /// Does a key press with these held modifiers fire this trigger?
    pub fn matches_mods(&self, mods: u32) -> bool {
        self.ignore_mods || mods == self.required_mods
    }

    fn modifier_labels(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if self.required_mods & MOD_CTRL != 0 {
            parts.push("Ctrl".to_string());
        }
        if self.required_mods & MOD_ALT != 0 {
            parts.push("Alt".to_string());
        }
        if self.required_mods & MOD_SHIFT != 0 {
            parts.push("Shift".to_string());
        }
        if self.required_mods & MOD_WIN != 0 {
            parts.push("Win".to_string());
        }
        parts
    }
}

/// "Shift", "Right Ctrl", "F23", "Space", "C", ...
pub fn key_label(vk: u32) -> String {
    match vk {
        VK_RCONTROL => "Right Ctrl".into(),
        VK_RMENU => "Right Alt".into(),
        VK_CAPITAL => "Caps Lock".into(),
        VK_PAUSE => "Pause".into(),
        VK_SCROLL => "Scroll Lock".into(),
        VK_SPACE => "Space".into(),
        VK_RETURN => "Enter".into(),
        VK_TAB => "Tab".into(),
        VK_ESCAPE => "Esc".into(),
        VK_INSERT => "Insert".into(),
        VK_DELETE => "Delete".into(),
        VK_HOME => "Home".into(),
        VK_END => "End".into(),
        VK_PRIOR => "Page Up".into(),
        VK_NEXT => "Page Down".into(),
        vk if (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) => {
            ((vk as u8) as char).to_string()
        }
        vk if (VK_F1..=0x87).contains(&vk) => format!("F{}", vk - VK_F1 + 1),
        vk => format!("vk 0x{vk:02x}"),
    }
}

fn key_vk(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(rest) = name.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(VK_F1 + n - 1);
            }
        }
    }
    match name {
        "space" | "spacebar" => Some(VK_SPACE),
        "enter" | "return" => Some(VK_RETURN),
        "tab" => Some(VK_TAB),
        "esc" | "escape" => Some(VK_ESCAPE),
        "pause" | "break" => Some(VK_PAUSE),
        "scroll_lock" | "scrolllock" => Some(VK_SCROLL),
        "capslock" | "caps_lock" => Some(VK_CAPITAL),
        "insert" | "ins" => Some(VK_INSERT),
        "delete" | "del" => Some(VK_DELETE),
        "home" => Some(VK_HOME),
        "end" => Some(VK_END),
        "page_up" | "pgup" => Some(VK_PRIOR),
        "page_down" | "pgdn" => Some(VK_NEXT),
        _ => None,
    }
}

/// Packed active trigger: `main_vk << 32 | required_mods`. 0 = no trigger installed.
/// An atomic so the Settings UI can rebind the hotkey live without reinstalling the hook.
static ACTIVE_TRIGGER: AtomicU64 = AtomicU64::new(0);
static ACTIVE_PASTE_LAST: AtomicU64 = AtomicU64::new(0);
static TRIGGER_GEN: AtomicU64 = AtomicU64::new(0);
static HOOK_MAIN_OWNED: AtomicBool = AtomicBool::new(false);
static HOOK_PASTE_OWNED: AtomicBool = AtomicBool::new(false);
static EVENTS: OnceLock<Sender<HotkeyEvent>> = OnceLock::new();

const IGNORE_MODS_BIT: u32 = 1 << 31;

fn pack(t: Trigger) -> u64 {
    let low = t.required_mods | if t.ignore_mods { IGNORE_MODS_BIT } else { 0 };
    ((t.main_vk as u64) << 32) | low as u64
}

fn unpack(raw: u64) -> Option<Trigger> {
    if raw == 0 {
        None
    } else {
        let low = raw as u32;
        Some(Trigger {
            main_vk: (raw >> 32) as u32,
            required_mods: low & !IGNORE_MODS_BIT,
            ignore_mods: low & IGNORE_MODS_BIT != 0,
        })
    }
}

/// Changes the trigger at runtime (hook must already be spawned). Takes effect on the next key event.
pub fn set_trigger(trigger: Trigger) {
    ACTIVE_TRIGGER.store(pack(trigger), Ordering::Release);
    TRIGGER_GEN.fetch_add(1, Ordering::Release);
}

/// Sets or clears the secondary global Paste Last trigger (e.g. `ctrl+alt+v`).
pub fn set_paste_last(trigger: Option<Trigger>) {
    ACTIVE_PASTE_LAST.store(trigger.map(pack).unwrap_or(0), Ordering::Release);
}

fn active_trigger() -> Option<Trigger> {
    unpack(ACTIVE_TRIGGER.load(Ordering::Acquire))
}

fn active_paste_last() -> Option<Trigger> {
    unpack(ACTIVE_PASTE_LAST.load(Ordering::Acquire))
}

#[cfg(not(windows))]
use anyhow::bail;

#[cfg(windows)]
thread_local! {
    /// True while the trigger key is held down and owned (swallowed) by us.
    static MAIN_DOWN: Cell<bool> = const { Cell::new(false) };
    static PASTE_DOWN: Cell<bool> = const { Cell::new(false) };
    static SEEN_GEN: Cell<u64> = const { Cell::new(0) };
}

/// Maps Windows virtual-key codes used in `Trigger` to Linux evdev keycodes (`<linux/input-event-codes.h>`).
pub fn vk_to_linux_code(vk: u32) -> Option<u16> {
    let code = match vk {
        0x09 => 15,  // Tab
        0x0D => 28,  // Enter
        0x13 => 119, // Pause
        0x14 => 58,  // CapsLock
        0x1B => 1,   // Esc
        0x20 => 57,  // Space
        0x21 => 104, // PageUp
        0x22 => 109, // PageDown
        0x23 => 107, // End
        0x24 => 102, // Home
        0x2D => 110, // Insert
        0x2E => 111, // Delete
        0x30 => 11,  // 0
        0x31..=0x39 => (vk - 0x31 + 2) as u16,
        0x41 => 30,  // A
        0x42 => 48,  // B
        0x43 => 46,  // C
        0x44 => 32,  // D
        0x45 => 18,  // E
        0x46 => 33,  // F
        0x47 => 34,  // G
        0x48 => 35,  // H
        0x49 => 23,  // I
        0x4A => 36,  // J
        0x4B => 37,  // K
        0x4C => 38,  // L
        0x4D => 50,  // M
        0x4E => 49,  // N
        0x4F => 24,  // O
        0x50 => 25,  // P
        0x51 => 16,  // Q
        0x52 => 19,  // R
        0x53 => 31,  // S
        0x54 => 20,  // T
        0x55 => 22,  // U
        0x56 => 47,  // V
        0x57 => 17,  // W
        0x58 => 45,  // X
        0x59 => 21,  // Y
        0x5A => 44,  // Z
        0x5B => 125, // LMeta
        0x5C => 126, // RMeta
        0x70..=0x79 => (vk - 0x70 + 59) as u16,  // F1..F10
        0x7A => 87,                              // F11
        0x7B => 88,                              // F12
        0x7C..=0x87 => (vk - 0x7C + 183) as u16, // F13..F24 (F23 = 193)
        0x91 => 70,                              // ScrollLock
        0xA0 => 42,                              // LShift
        0xA1 => 54,                              // RShift
        0xA2 => 29,                              // LCtrl
        0xA3 => 97,                              // RCtrl
        0xA4 => 56,                              // LAlt
        0xA5 => 100,                             // RAlt
        _ => return None,
    };
    Some(code)
}

#[cfg(target_os = "linux")]
fn linux_code_to_vk(code: u16) -> Option<u32> {
    for vk in 0x08u32..=0xB0 {
        if vk_to_linux_code(vk) == Some(code) {
            return Some(vk);
        }
    }
    None
}

/// True while the global hook owns an active trigger press (prevents UI fallback double-firing).
pub fn hook_owns_trigger() -> bool {
    HOOK_MAIN_OWNED.load(Ordering::Acquire)
}

/// True while the global hook owns an active Paste Last press.
pub fn hook_owns_paste_last() -> bool {
    HOOK_PASTE_OWNED.load(Ordering::Acquire)
}

/// True when either Windows/Super modifier key is physically held right now.
pub fn win_mod_down() -> bool {
    #[cfg(windows)]
    {
        is_vk_down(VK_LWIN) || is_vk_down(VK_RWIN)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Checks whether `trigger`'s main key and required modifiers are currently physically down.
pub fn trigger_is_down(trigger: &Trigger) -> bool {
    #[cfg(windows)]
    {
        is_vk_down(trigger.main_vk) && trigger.matches_mods(current_mods(trigger))
    }
    #[cfg(not(windows))]
    {
        let _ = trigger;
        false
    }
}

/// Compares `Trigger`'s modifier requirements against boolean modifier flags from the UI.
pub fn egui_mods_match(trigger: &Trigger, ctrl: bool, alt: bool, shift: bool, win: bool) -> bool {
    let mut m = 0u32;
    if shift {
        m |= MOD_SHIFT;
    }
    if ctrl {
        m |= MOD_CTRL;
    }
    if alt {
        m |= MOD_ALT;
    }
    if win {
        m |= MOD_WIN;
    }
    trigger.matches_mods(m)
}

#[cfg(windows)]
pub fn is_vk_down(vk: u32) -> bool {
    // SAFETY: GetAsyncKeyState has no preconditions.
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

#[cfg(target_os = "linux")]
static LINUX_MOD_MASK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(target_os = "linux")]
static LINUX_MAIN_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(windows))]
pub fn is_vk_down(vk: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Some(t) = active_trigger() {
            if vk == t.main_vk {
                return LINUX_MAIN_HELD.load(Ordering::Acquire);
            }
        }
        let m = LINUX_MOD_MASK.load(Ordering::Acquire);
        return match vk {
            VK_LSHIFT | VK_RSHIFT => m & MOD_SHIFT != 0,
            VK_LCONTROL | VK_RCONTROL => m & MOD_CTRL != 0,
            VK_LMENU | VK_RMENU => m & MOD_ALT != 0,
            VK_LWIN | VK_RWIN => m & MOD_WIN != 0,
            _ => false,
        };
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = vk;
        false
    }
}

#[cfg(windows)]
fn is_down(vk: u32) -> bool {
    is_vk_down(vk)
}

#[cfg(windows)]
fn current_mods(trigger: &Trigger) -> u32 {
    let mut m = 0;
    // A trigger key that is itself a modifier (right_ctrl, right_alt) never counts as a modifier.
    if is_down(VK_LSHIFT) || (is_down(VK_RSHIFT) && trigger.main_vk != VK_RSHIFT) {
        m |= MOD_SHIFT;
    }
    if is_down(VK_LCONTROL) || (is_down(VK_RCONTROL) && trigger.main_vk != VK_RCONTROL) {
        m |= MOD_CTRL;
    }
    if is_down(VK_LMENU) || (is_down(VK_RMENU) && trigger.main_vk != VK_RMENU) {
        m |= MOD_ALT;
    }
    if is_down(VK_LWIN) || is_down(VK_RWIN) {
        m |= MOD_WIN;
    }
    m
}

#[cfg(windows)]

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let gen = TRIGGER_GEN.load(Ordering::Acquire);
        let prev_gen = SEEN_GEN.with(|g| g.replace(gen));
        if gen != prev_gen {
            let was_down = MAIN_DOWN.with(|c| c.replace(false));
            HOOK_MAIN_OWNED.store(false, Ordering::Release);
            if was_down {
                if let Some(tx) = EVENTS.get() {
                    let _ = tx.send(HotkeyEvent::Released);
                }
            }
        }

        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        // Ignore synthetic key-downs (our own SendInput text injection, remote tools, etc.).
        const LLKHF_INJECTED: u32 = 0x10;
        const LLKHF_LOWER_IL_INJECTED: u32 = 0x02;
        let injected = kb.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED) != 0;
        if let Some(trigger) = active_trigger() {
            let is_down_ev = wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize;
            let is_up_ev = wparam == WM_KEYUP as usize || wparam == WM_SYSKEYUP as usize;
            let is_f23_scan =
                trigger.main_vk == VK_F23 && (kb.scanCode & 0xFF) == 0x6E && (kb.flags & 0x01) == 0;
            if (is_down_ev || is_up_ev) && (kb.vkCode == trigger.main_vk || is_f23_scan) {
                let owned = MAIN_DOWN.with(|c| c.get());
                if is_down_ev && !injected {
                    if owned {
                        // Auto-repeat while held: swallow, don't re-fire.
                        return 1;
                    }
                    let mods_ok = trigger.ignore_mods || trigger.matches_mods(current_mods(&trigger));
                    if mods_ok {
                        MAIN_DOWN.with(|c| c.set(true));
                        HOOK_MAIN_OWNED.store(true, Ordering::Release);
                        if let Some(tx) = EVENTS.get() {
                            let _ = tx.send(HotkeyEvent::Pressed);
                        }
                        return 1;
                    }
                    return CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam);
                } else if is_up_ev && owned {
                    // Always release an owned key even if the up event carries an injected flag,
                    // so MAIN_DOWN can never get stuck true.
                    MAIN_DOWN.with(|c| c.set(false));
                    HOOK_MAIN_OWNED.store(false, Ordering::Release);
                    if let Some(tx) = EVENTS.get() {
                        let _ = tx.send(HotkeyEvent::Released);
                    }
                    return 1;
                }
            }
        }
        if let Some(pl) = active_paste_last() {
            let is_down_ev = wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize;
            let is_up_ev = wparam == WM_KEYUP as usize || wparam == WM_SYSKEYUP as usize;
            if (is_down_ev || is_up_ev) && kb.vkCode == pl.main_vk {
                let held = PASTE_DOWN.with(|c| c.get());
                if is_down_ev && !injected && !held && pl.matches_mods(current_mods(&pl)) {
                    PASTE_DOWN.with(|c| c.set(true));
                    HOOK_PASTE_OWNED.store(true, Ordering::Release);
                    if let Some(tx) = EVENTS.get() {
                        let _ = tx.send(HotkeyEvent::PasteLast);
                    }
                    return 1;
                } else if is_up_ev && held {
                    PASTE_DOWN.with(|c| c.set(false));
                    HOOK_PASTE_OWNED.store(false, Ordering::Release);
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Installs the global hotkey listener on a dedicated thread and starts emitting events.
#[cfg(windows)]
pub fn spawn(trigger: Trigger, tx: Sender<HotkeyEvent>) -> Result<()> {
    set_trigger(trigger);
    EVENTS
        .set(tx)
        .map_err(|_| anyhow::anyhow!("hotkey channel already set"))?;

    let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<()>>(1);

    thread::Builder::new()
        .name("hotkey-hook".into())
        .spawn(move || unsafe {
            // Keep the LL keyboard hook responsive even while GPU/UI work runs so Windows
            // never drops it for exceeding LowLevelHooksTimeout.
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            let hook = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(keyboard_hook),
                GetModuleHandleW(std::ptr::null()) as *mut c_void,
                0,
            );
            if hook.is_null() {
                let err = std::io::Error::last_os_error();
                let _ = ready_tx.send(Err(anyhow::anyhow!("SetWindowsHookExW failed: {err}")));
                return;
            }
            let _ = ready_tx.send(Ok(()));

            let mut msg: MSG = std::mem::zeroed();
            // Message pump: required for the hook to receive events.
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(hook);
        })?;

    ready_rx
        .recv()
        .map_err(|_| anyhow::anyhow!("hotkey thread died before installing the hook"))?
}

#[cfg(target_os = "linux")]
mod linux_evdev {
    use super::*;
    use std::ffi::CString;
    use std::mem::size_of;
    use std::os::unix::ffi::OsStrExt;
    use std::time::{Duration, Instant};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct LinuxInputEvent {
        time: libc::timeval,
        type_: u16,
        code: u16,
        value: i32,
    }

    const EV_KEY: u16 = 0x01;
    const KEY_BITMASK_BYTES: usize = 96; // covers keycodes 0..767

    fn has_bit(bits: &[u8; KEY_BITMASK_BYTES], code: usize) -> bool {
        let idx = code / 8;
        idx < bits.len() && (bits[idx] & (1u8 << (code % 8))) != 0
    }

    fn open_keyboards() -> (Vec<libc::c_int>, bool) {
        let mut fds = Vec::new();
        let mut saw_eacces = false;
        let Ok(rd) = std::fs::read_dir("/dev/input") else {
            return (fds, false);
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with("event") {
                continue;
            }
            let Ok(cpath) = CString::new(entry.path().as_os_str().as_bytes()) else {
                continue;
            };
            let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
            if fd < 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::EACCES) {
                    saw_eacces = true;
                }
                continue;
            }
            // EVIOCGBIT(EV_KEY, 96) = _IOC(_IOC_READ=2, 'E'=0x45, 0x20 + EV_KEY=0x21, 96)
            let req: libc::c_ulong =
                ((2u32 << 30) | ((KEY_BITMASK_BYTES as u32) << 16) | (0x45u32 << 8) | 0x21u32)
                    as libc::c_ulong;
            let mut bits = [0u8; KEY_BITMASK_BYTES];
            let rc = unsafe { libc::ioctl(fd, req as _, bits.as_mut_ptr()) };
            if rc >= 0 && (has_bit(&bits, 30) || has_bit(&bits, 57) || has_bit(&bits, 193)) {
                fds.push(fd);
            } else {
                unsafe { libc::close(fd) };
            }
        }
        (fds, saw_eacces)
    }

    pub fn run(trigger: Trigger, tx: Sender<HotkeyEvent>, sniff: bool) -> Result<()> {
        set_trigger(trigger);
        if !sniff {
            let _ = EVENTS.set(tx.clone());
        }
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<()>>(1);
        let handle = thread::Builder::new().name("hotkey-evdev".into()).spawn(move || {
            let (mut fds, eacces) = open_keyboards();
            if fds.is_empty() {
                if eacces {
                    eprintln!(
                        "[grim] global hotkey needs read access to /dev/input/event*: run `sudo usermod -aG input $USER` and log out/in (tray/UI dictation still works)"
                    );
                } else {
                    eprintln!("[grim] no keyboard evdev devices found under /dev/input/event*");
                }
            }
            let _ = ready_tx.send(Ok(()));

            let mut mod_bits = [0u16; 8];
            let mut last_gen = TRIGGER_GEN.load(Ordering::Acquire);
            let mut main_held = false;
            let mut last_rescan = Instant::now();

            loop {
                if fds.is_empty() || last_rescan.elapsed() > Duration::from_secs(5) {
                    if fds.is_empty() {
                        thread::sleep(Duration::from_millis(800));
                        let (new_fds, _) = open_keyboards();
                        fds = new_fds;
                        last_rescan = Instant::now();
                        continue;
                    }
                    last_rescan = Instant::now();
                }

                let mut pollfds: Vec<libc::pollfd> = fds
                    .iter()
                    .map(|&fd| libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    })
                    .collect();
                let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as _, 500) };
                if rc <= 0 {
                    continue;
                }

                let gen = TRIGGER_GEN.load(Ordering::Acquire);
                if gen != last_gen {
                    last_gen = gen;
                    if main_held {
                        main_held = false;
                        LINUX_MAIN_HELD.store(false, Ordering::Release);
                        let _ = tx.send(HotkeyEvent::Released);
                    }
                }

                let mut need_reopen = false;
                for pfd in &pollfds {
                    if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                        need_reopen = true;
                        continue;
                    }
                    if (pfd.revents & libc::POLLIN) == 0 {
                        continue;
                    }
                    let mut ev = unsafe { std::mem::zeroed::<LinuxInputEvent>() };
                    loop {
                        let n = unsafe {
                            libc::read(
                                pfd.fd,
                                (&mut ev as *mut LinuxInputEvent).cast(),
                                size_of::<LinuxInputEvent>(),
                            )
                        };
                        if n != size_of::<LinuxInputEvent>() as isize {
                            break;
                        }
                        if ev.type_ != EV_KEY || (ev.value != 0 && ev.value != 1) {
                            continue;
                        }
                        let down = ev.value == 1;
                        // Track Shift / Ctrl / Alt / Meta state.
                        let slot = match ev.code {
                            42 => Some(0),  // LShift
                            54 => Some(1),  // RShift
                            29 => Some(2),  // LCtrl
                            97 => Some(3),  // RCtrl
                            56 => Some(4),  // LAlt
                            100 => Some(5), // RAlt
                            125 => Some(6), // LMeta
                            126 => Some(7), // RMeta
                            _ => None,
                        };
                        if let Some(idx) = slot {
                            mod_bits[idx] = if down { 1 } else { 0 };
                        }
                        let mut mods_all = 0u32;
                        if mod_bits[0] != 0 || mod_bits[1] != 0 {
                            mods_all |= MOD_SHIFT;
                        }
                        if mod_bits[2] != 0 || mod_bits[3] != 0 {
                            mods_all |= MOD_CTRL;
                        }
                        if mod_bits[4] != 0 || mod_bits[5] != 0 {
                            mods_all |= MOD_ALT;
                        }
                        if mod_bits[6] != 0 || mod_bits[7] != 0 {
                            mods_all |= MOD_WIN;
                        }
                        LINUX_MOD_MASK.store(mods_all, Ordering::Release);

                        if sniff {
                            let dir = if down { "down" } else { "up  " };
                            let vk_str = linux_code_to_vk(ev.code)
                                .map(key_name)
                                .unwrap_or_else(|| format!("code={}", ev.code));
                            println!(
                                "{dir}  {:>10}  evdev={}  mods=[{}]",
                                vk_str,
                                ev.code,
                                mods_string(mods_all)
                            );
                            continue;
                        }

                        let mut paste_held = false;
                        if let Some(pl) = active_paste_last() {
                            if let Some(pl_code) = vk_to_linux_code(pl.main_vk) {
                                if ev.code == pl_code {
                                    if down && !paste_held && pl.matches_mods(mods_all) {
                                        paste_held = true;
                                        let _ = tx.send(HotkeyEvent::PasteLast);
                                    } else if !down {
                                        paste_held = false;
                                    }
                                    let _ = paste_held;
                                }
                            }
                        }

                        let Some(tr) = active_trigger() else {
                            continue;
                        };
                        let Some(target_code) = vk_to_linux_code(tr.main_vk) else {
                            continue;
                        };
                        if ev.code == target_code {
                            let mut mods_eff = 0u32;
                            if mod_bits[0] != 0
                                || (mod_bits[1] != 0 && tr.main_vk != VK_RSHIFT)
                            {
                                mods_eff |= MOD_SHIFT;
                            }
                            if mod_bits[2] != 0
                                || (mod_bits[3] != 0 && tr.main_vk != VK_RCONTROL)
                            {
                                mods_eff |= MOD_CTRL;
                            }
                            if mod_bits[4] != 0
                                || (mod_bits[5] != 0 && tr.main_vk != VK_RMENU)
                            {
                                mods_eff |= MOD_ALT;
                            }
                            if mod_bits[6] != 0 || mod_bits[7] != 0 {
                                mods_eff |= MOD_WIN;
                            }

                            if down && !main_held {
                                if tr.ignore_mods || tr.matches_mods(mods_eff) {
                                    main_held = true;
                                    LINUX_MAIN_HELD.store(true, Ordering::Release);
                                    HOOK_MAIN_OWNED.store(true, Ordering::Release);
                                    let _ = tx.send(HotkeyEvent::Pressed);
                                }
                            } else if !down && main_held {
                                main_held = false;
                                LINUX_MAIN_HELD.store(false, Ordering::Release);
                                HOOK_MAIN_OWNED.store(false, Ordering::Release);
                                let _ = tx.send(HotkeyEvent::Released);
                            }
                        }
                    }
                }
                if need_reopen {
                    for fd in fds.drain(..) {
                        unsafe { libc::close(fd) };
                    }
                    let (new_fds, _) = open_keyboards();
                    fds = new_fds;
                }
            }
        })?;
        let _ = handle;
        ready_rx
            .recv()
            .map_err(|_| anyhow::anyhow!("evdev hotkey thread died before starting"))?
    }
}

#[cfg(target_os = "linux")]
pub fn spawn(trigger: Trigger, tx: Sender<HotkeyEvent>) -> Result<()> {
    linux_evdev::run(trigger, tx, false)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn spawn(_trigger: Trigger, _tx: Sender<HotkeyEvent>) -> Result<()> {
    bail!("global hotkeys are only supported on Windows and Linux")
}

// --------------------------- key sniffer (diagnostics) ---------------------------

static SNIFF_TRIGGER: OnceLock<Option<Trigger>> = OnceLock::new();

fn key_name(vk: u32) -> String {
    match vk {
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x10 => "Shift".into(),
        0x11 => "Ctrl".into(),
        0x12 => "Alt".into(),
        0x13 => "Pause".into(),
        0x14 => "CapsLock".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x5B => "LWin".into(),
        0x5C => "RWin".into(),
        0x5D => "Apps".into(),
        0x90 => "NumLock".into(),
        0x91 => "ScrollLock".into(),
        0xA0 => "LShift".into(),
        0xA1 => "RShift".into(),
        0xA2 => "LCtrl".into(),
        0xA3 => "RCtrl".into(),
        0xA4 => "LAlt".into(),
        0xA5 => "RAlt".into(),
        v if (0x30..=0x39).contains(&v) || (0x41..=0x5A).contains(&v) => ((v as u8) as char).to_string(),
        v if (0x70..=0x87).contains(&v) => format!("F{}", v - 0x70 + 1),
        v => format!("0x{v:02X}"),
    }
}

fn mods_string(mods: u32) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if mods & MOD_CTRL != 0 {
        parts.push("Ctrl");
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt");
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift");
    }
    if mods & MOD_WIN != 0 {
        parts.push("Win");
    }
    parts.join("+")
}

#[cfg(windows)]
unsafe extern "system" fn sniffer_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let is_down_ev = wparam == WM_KEYDOWN as usize || wparam == WM_SYSKEYDOWN as usize;
        let is_up_ev = wparam == WM_KEYUP as usize || wparam == WM_SYSKEYUP as usize;
        if is_down_ev || is_up_ev {
            let trigger = SNIFF_TRIGGER
                .get()
                .copied()
                .flatten()
                .unwrap_or(Trigger {
                    main_vk: 0,
                    required_mods: 0,
                    ignore_mods: false,
                });
            let vk = kb.vkCode;
            let mods = current_mods(&trigger);
            let dir = if is_down_ev { "down" } else { "up  " };
            let injected = if kb.flags & 0x10 != 0 { " (injected)" } else { "" };

            let mut note = String::new();
            if is_down_ev {
                if let Some(t) = SNIFF_TRIGGER.get().copied().flatten() {
                    if vk == t.main_vk {
                        if t.matches_mods(mods) {
                            note = format!("   <-- MATCHES trigger ({})", t.describe());
                        } else {
                            note = format!(
                                "   <-- trigger key, but modifiers are [{}] and grim wants [{}]",
                                mods_string(mods),
                                mods_string(t.required_mods)
                            );
                        }
                    }
                }
            }

            println!(
                "{dir}  {:>10}  vk=0x{vk:02X}  scan=0x{:02X}  flags=0x{:02X}{injected}  mods=[{}]{note}",
                key_name(vk),
                kb.scanCode & 0xFF,
                kb.flags,
                mods_string(mods)
            );
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Diagnostic mode (`grim --sniff-keys`): prints every key the low-level hook sees, without
/// swallowing anything, and marks the key that matches the configured trigger.
/// Press the Copilot key once while this runs to see exactly what it sends on your laptop.
#[cfg(windows)]
pub fn spawn_sniffer(trigger: Option<Trigger>) -> Result<thread::JoinHandle<()>> {
    let _ = SNIFF_TRIGGER.set(trigger);
    let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<()>>(1);

    let handle = thread::Builder::new()
        .name("key-sniffer".into())
        .spawn(move || unsafe {
            let hook = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(sniffer_hook),
                GetModuleHandleW(std::ptr::null()) as *mut c_void,
                0,
            );
            if hook.is_null() {
                let err = std::io::Error::last_os_error();
                let _ = ready_tx.send(Err(anyhow::anyhow!("SetWindowsHookExW failed: {err}")));
                return;
            }
            let _ = ready_tx.send(Ok(()));

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(hook);
        })?;

    ready_rx
        .recv()
        .map_err(|_| anyhow::anyhow!("sniffer thread died before installing the hook"))??;
    Ok(handle)
}

#[cfg(not(windows))]
pub fn spawn_sniffer(trigger: Option<Trigger>) -> Result<thread::JoinHandle<()>> {
    #[cfg(target_os = "linux")]
    {
        let dummy = trigger.unwrap_or_else(|| Trigger::parse("copilot").unwrap());
        let (tx, _rx) = crossbeam_channel::bounded(1);
        linux_evdev::run(dummy, tx, true)?;
        return thread::Builder::new()
            .name("sniffer-wait".into())
            .spawn(|| loop {
                thread::sleep(std::time::Duration::from_secs(60));
            })
            .map_err(Into::into);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = trigger;
        bail!("--sniff-keys is only supported on Windows and Linux")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_copilot() {
        let t = Trigger::parse("copilot").unwrap();
        assert_eq!(t.main_vk, VK_F23);
        assert!(t.ignore_mods);
        assert!(t.matches_mods(MOD_SHIFT | MOD_WIN));
        assert!(t.matches_mods(0));
    }

    #[test]
    fn parses_single_keys() {
        assert_eq!(Trigger::parse("right_ctrl").unwrap().main_vk, VK_RCONTROL);
        assert!(Trigger::parse("CAPS").is_err());
        assert_eq!(Trigger::parse("capslock").unwrap().main_vk, VK_CAPITAL);
        assert_eq!(Trigger::parse("f24").unwrap().main_vk, 0x87);
    }

    #[test]
    fn parses_combos() {
        let t = Trigger::parse("ctrl+alt+space").unwrap();
        assert_eq!(t.main_vk, VK_SPACE);
        assert_eq!(t.required_mods, MOD_CTRL | MOD_ALT);
    }

    #[test]
    fn rejects_garbage() {
        assert!(Trigger::parse("").is_err());
        assert!(Trigger::parse("hyper+key").is_err());
        assert!(Trigger::parse("nope").is_err());
    }

    #[test]
    fn set_trigger_bumps_generation() {
        let before = TRIGGER_GEN.load(Ordering::Acquire);
        set_trigger(Trigger::parse("copilot").unwrap());
        let after = TRIGGER_GEN.load(Ordering::Acquire);
        assert!(after > before);
        assert_eq!(active_trigger().unwrap().main_vk, VK_F23);
    }

    #[test]
    fn linux_evdev_keymap_covers_presets_and_alnum() {
        assert_eq!(vk_to_linux_code(VK_F23), Some(193));
        assert_eq!(vk_to_linux_code(VK_RCONTROL), Some(97));
        assert_eq!(vk_to_linux_code(VK_CAPITAL), Some(58));
        assert_eq!(vk_to_linux_code(VK_SPACE), Some(57));
        assert_eq!(vk_to_linux_code(b'A' as u32), Some(30));
        assert_eq!(vk_to_linux_code(b'Z' as u32), Some(44));
    }

    #[test]
    fn egui_mods_match_checks_all_custom_combos() {
        let combo = Trigger::parse("ctrl+alt+v").unwrap();
        assert!(egui_mods_match(&combo, true, true, false, false));
        assert!(!egui_mods_match(&combo, true, false, false, false));
        assert!(!egui_mods_match(&combo, true, true, true, false));

        let copilot = Trigger::parse("copilot").unwrap();
        assert!(egui_mods_match(&copilot, false, false, true, true));

        let single = Trigger::parse("f24").unwrap();
        assert!(egui_mods_match(&single, false, false, false, false));
        assert!(!egui_mods_match(&single, true, false, false, false));
    }
}
