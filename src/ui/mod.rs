//! Native egui dashboard (Dictation / History / Settings), opened on demand.
//!
//! Lifecycle: `spawn_manager` owns a small thread that waits for [`UiRequest::Open`]. Each open
//! calls `eframe::run_native` on that thread (eframe 0.38 reuses one event loop, so the window can
//! be opened and closed repeatedly); closing the window drops the app, its GL context and fonts,
//! and the thread goes back to sleep. When the UI is closed, [`Shared::notify`] is a no-op.

mod dictation;
mod history;
mod icons;
mod models;
mod rows;
mod settings;
pub mod theme;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::Receiver;
use eframe::egui::{
    self, Align, Align2, Color32, Context, Id, Key, Layout, Modifiers, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
};

use crate::config::{Config, OutputMethod};
use crate::history::{self as hist, HistoryEntry};
use crate::state::{lock, AppCommand, NoticeKind, Phase, Shared, UiRequest};
use icons::Icon;
use theme::*;

pub const IDLE_BARS: [f32; 23] = [
    8.0, 14.0, 10.0, 22.0, 16.0, 26.0, 12.0, 20.0, 28.0, 18.0, 10.0, 24.0, 14.0, 28.0, 20.0, 10.0,
    22.0, 26.0, 12.0, 18.0, 28.0, 14.0, 8.0,
];

pub const PAD_X: f32 = 30.0;
pub const PAD_TOP: f32 = 26.0;

/// Below this content width the dashboard switches to the stacked layout
/// (icon-only sidebar, stats under the hero, one settings column).
pub const COMPACT_W: f32 = 1000.0;

/// Horizontal padding: generous on a big window, tighter when space is scarce.
pub fn pad_x(compact: bool) -> f32 {
    if compact {
        18.0
    } else {
        PAD_X
    }
}
pub const HEAD_H: f32 = 56.0;
pub const HEAD_MB: f32 = 22.0;
pub const HERO_H: f32 = 368.0;
pub const STATS_W: f32 = 264.0;
pub const GAP: f32 = 14.0;
pub const ROW_H: f32 = 60.0;
pub const LIST_HEAD_H: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Dictation,
    History,
    Models,
    Settings,
}

pub struct ToastState {
    pub text: String,
    pub kind: NoticeKind,
    pub start: f64,
}

pub struct RowMenuState {
    pub idx: usize,
    pub anchor: Rect,
}

#[derive(Clone)]
pub enum HistItem {
    Day(String),
    Row(usize),
}

pub struct DashboardApp {
    pub(super) shared: Arc<Shared>,
    pub(super) ctx: Context,
    pub(super) view: View,
    pub(super) now: f64,
    last_time: f64,
    frame: u64,
    pub(super) search_dictation: String,
    pub(super) search_history: String,
    pub(super) search_models: String,
    pub(super) downloads: Vec<models::Download>,
    pub(super) delete_armed: Option<(String, f64)>,
    filter_key: (String, String, u64),
    pub(super) recent_filter: Vec<usize>,
    pub(super) history_filter: Vec<usize>,
    pub(super) history_items: Vec<HistItem>,
    pub(super) bars: [f32; 23],
    was_recording: bool,
    pub(super) toast: Option<ToastState>,
    seen_notice: u64,
    pub(super) draft: Config,
    pub(super) draft_dirty: bool,
    config_rev: u64,
    pub(super) capturing: bool,
    pub(super) capture_error: Option<String>,
    pub(super) output_menu: Option<Rect>,
    pub(super) device_menu: Option<Rect>,
    pub(super) row_menu: Option<RowMenuState>,
    pub(super) clear_armed_until: f64,
    pub(super) show_about: bool,
    pub(super) sidebar_collapsed: bool,
    /// The user explicitly toggled the sidebar, so responsive auto-collapse stops.
    sidebar_user_set: bool,
    pub(super) devices: Vec<String>,
    pub(super) default_device: Option<String>,
    pub(super) model_name: String,
    pub(super) scroll_to_top: bool,
    focus_search: bool,
    pub(super) ctx_ready: bool,
    /// Narrow window: stacked layout.
    pub(super) compact: bool,
    ui_hotkey_down: bool,
    ui_mod_arm_at: Option<std::time::Instant>,
    ui_paste_down: bool,
    pub(super) dict_input: String,
    pub(super) snip_trigger: String,
    pub(super) snip_expansion: String,
    pub(super) repl_wrong: String,
    pub(super) repl_right: String,
    pub(super) style_app: String,
    pub(super) style_rule: String,
    pub(super) picker_target: Option<isize>,
}

/// Hands free pages back to the OS after the dashboard closes (the allocator keeps them otherwise).
fn trim_working_set() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// Primary monitor size in physical pixels (call once the process is DPI aware).
fn screen_size() -> (f32, f32) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        // SAFETY: plain queries with no preconditions.
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        if w > 0 && h > 0 {
            return (w as f32, h as f32);
        }
    }
    (1360.0, 900.0)
}

/// Thread that creates the dashboard window whenever `UiRequest::Open` arrives.
pub fn spawn_manager(shared: Arc<Shared>, rx: Receiver<UiRequest>) {
    std::thread::Builder::new()
        .name("ui-manager".into())
        .spawn(move || {
            while let Ok(req) = rx.recv() {
                match req {
                    UiRequest::Open | UiRequest::OpenPasteLast(_) => {
                        if let UiRequest::OpenPasteLast(hwnd) = req {
                            *lock(&shared.picker_target_hwnd) = hwnd;
                        }
                        if let Some(ctx) = lock(&shared.ui_ctx).as_ref() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                            ctx.send_viewport_cmd(ViewportCommand::Focus);
                            ctx.request_repaint();
                            continue;
                        }
                        let shared2 = shared.clone();
                        let icon = egui::IconData {
                            rgba: crate::icon::brand_rgba(64),
                            width: 64,
                            height: 64,
                        };
                        // The mock is 1360x900; the first frame shrinks it to the monitor.
                        let options = eframe::NativeOptions {
                            viewport: egui::ViewportBuilder::default()
                                .with_title("Grim")
                                .with_app_id("Grim")
                                .with_inner_size([1200.0, 680.0])
                                .with_min_inner_size([640.0, 420.0])
                                .with_icon(Arc::new(icon)),
                            centered: true,
                            persist_window: false,
                            // The dashboard runs on this manager thread, not the process main
                            // thread; on Windows winit allows that when explicitly requested.
                            event_loop_builder: Some(Box::new(|builder| {
                                #[cfg(windows)]
                                {
                                    use winit::platform::windows::EventLoopBuilderExtWindows;
                                    builder.with_any_thread(true);
                                }
                                #[cfg(not(windows))]
                                {
                                    let _ = builder;
                                }
                            })),
                            ..Default::default()
                        };
                        let res = eframe::run_native(
                            "Grim",
                            options,
                            Box::new(move |cc| Ok(Box::new(DashboardApp::new(cc, shared2)))),
                        );
                        if let Err(e) = res {
                            eprintln!("[grim] dashboard error: {e}");
                        }
                        *lock(&shared.ui_ctx) = None;
                        // The window, fonts and GL resources are gone; ask Windows to drop the
                        // now-unused pages from the working set so "closed" really means small.
                        trim_working_set();
                    }
                    UiRequest::Close => {
                        if let Some(ctx) = lock(&shared.ui_ctx).as_ref() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                            ctx.request_repaint();
                        }
                    }
                }
            }
        })
        .expect("failed to spawn ui manager");
}

impl Drop for DashboardApp {
    fn drop(&mut self) {
        *lock(&self.shared.ui_ctx) = None;
    }
}

impl DashboardApp {
    fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>) -> Self {
        theme::install(&cc.egui_ctx);
        let draft = lock(&shared.config).clone();
        let config_rev = shared.config_rev.load(Ordering::Acquire);
        let devices = crate::audio::list_input_devices().unwrap_or_default();
        let default_device = crate::audio::default_input_device_name();
        let model_name = shared
            .current_model()
            .map(|m| m.short_name().to_string())
            .unwrap_or_default();
        let seen_notice = lock(&shared.notice).as_ref().map(|n| n.seq).unwrap_or(0);
        *lock(&shared.ui_ctx) = Some(cc.egui_ctx.clone());
        let init_picker = {
            let mut g = lock(&shared.picker_target_hwnd);
            let v = *g;
            *g = 0;
            v
        };
        // Dev helper: GRIM_UI_VIEW=settings|history|dictation + GRIM_UI_ABOUT=1 preview views.
        let view = if init_picker != 0 {
            View::History
        } else {
            match std::env::var("GRIM_UI_VIEW").unwrap_or_default().as_str() {
                "settings" => View::Settings,
                "history" => View::History,
                "models" => View::Models,
                _ => View::Dictation,
            }
        };
        let show_about = std::env::var("GRIM_UI_ABOUT").map(|v| v == "1").unwrap_or(false);
        let dict_input = draft.text.dictionary.join(", ");
        Self {
            shared,
            ctx: cc.egui_ctx.clone(),
            view,
            now: 0.0,
            last_time: 0.0,
            frame: 0,
            search_dictation: String::new(),
            search_history: String::new(),
            search_models: String::new(),
            downloads: Vec::new(),
            delete_armed: None,
            filter_key: (String::new(), String::new(), 0),
            recent_filter: Vec::new(),
            history_filter: Vec::new(),
            history_items: Vec::new(),
            bars: IDLE_BARS,
            was_recording: false,
            toast: None,
            seen_notice,
            draft,
            draft_dirty: false,
            config_rev,
            capturing: false,
            capture_error: None,
            output_menu: None,
            device_menu: None,
            row_menu: None,
            clear_armed_until: 0.0,
            show_about,
            sidebar_collapsed: false,
            sidebar_user_set: false,
            devices,
            default_device,
            model_name,
            scroll_to_top: false,
            focus_search: false,
            ctx_ready: false,
            compact: false,
            ui_hotkey_down: false,
            ui_mod_arm_at: None,
            ui_paste_down: false,
            dict_input,
            snip_trigger: String::new(),
            snip_expansion: String::new(),
            repl_wrong: String::new(),
            repl_right: String::new(),
            style_app: String::new(),
            style_rule: String::new(),
            picker_target: (init_picker != 0).then_some(init_picker),
        }
    }

    // ------------------------- frame plumbing -------------------------

    fn begin_frame(&mut self, ctx: &Context, now: f64) {
        let pending_picker = {
            let mut g = lock(&self.shared.picker_target_hwnd);
            let v = *g;
            *g = 0;
            v
        };
        if pending_picker != 0 {
            self.picker_target = Some(pending_picker);
            self.goto(View::History);
        }
        self.frame += 1;
        let dt = if self.last_time > 0.0 {
            (now - self.last_time).clamp(0.0, 0.25) as f32
        } else {
            0.016
        };
        self.last_time = now;
        self.now = now;

        // Adopt config changes that were applied by the orchestrator.
        let rev = self.shared.config_rev.load(Ordering::Acquire);
        if rev != self.config_rev {
            self.config_rev = rev;
            self.draft = lock(&self.shared.config).clone();
            self.dict_input = self.draft.text.dictionary.join(", ");
            self.draft_dirty = false;
            self.ui_hotkey_down = false;
            self.ui_mod_arm_at = None;
            self.ui_paste_down = false;
            self.model_name = self
                .shared
                .current_model()
                .map(|m| m.short_name().to_string())
                .unwrap_or_default();
        }

        // Notices from the orchestrator (pasted, errors, cancelled, ...).
        if let Some(n) = lock(&self.shared.notice).clone() {
            if n.seq > self.seen_notice {
                self.seen_notice = n.seq;
                self.toast = Some(ToastState {
                    text: n.text,
                    kind: n.kind,
                    start: now,
                });
            }
        }
        if let Some(t) = &self.toast {
            if now - t.start > 2.2 {
                self.toast = None;
            }
        }
        self.prune_downloads();
        if self.toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        self.sync_filters();

        // Live waveform only while the microphone is open.
        let recording = lock(&self.shared.phase).is_recording();
        if recording {
            let level = f32::from_bits(self.shared.level.load(Ordering::Relaxed));
            let amp = (level * 9.0).clamp(0.0, 1.0);
            let t = now as f32;
            for i in 0..self.bars.len() {
                let fi = i as f32;
                let w1 = ((t * 2.7 + fi * 0.61).sin() * 0.5 + 0.5) * 0.65
                    + ((t * 4.6 + fi * 1.71).cos() * 0.5 + 0.5) * 0.35;
                let env = 0.28 + 0.72 * amp;
                let target = 5.0 + 26.0 * env * w1;
                let k = 1.0 - (-dt * 16.0).exp();
                self.bars[i] += (target - self.bars[i]) * k;
            }
            ctx.request_repaint_after(Duration::from_millis(33));
        } else if self.was_recording {
            self.bars = IDLE_BARS;
            self.ui_hotkey_down = false;
        }
        self.was_recording = recording;

        let hotkey_claimed_frame = if self.capturing {
            self.handle_capture(ctx);
            false
        } else {
            self.handle_ui_hotkey_fallback(ctx, recording)
        };

        // Ctrl K focuses the search field of the current view (unless it just fired the trigger).
        if !hotkey_claimed_frame
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K))
            && self.view != View::Settings
            && !self.capturing
        {
            self.focus_search = true;
        }

        // Esc: cancel capture -> close popups -> close about -> cancel recording -> close Paste Last.
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.capturing {
                self.capturing = false;
                self.capture_error = None;
            } else if self.output_menu.is_some() {
                self.output_menu = None;
            } else if self.device_menu.is_some() {
                self.device_menu = None;
            } else if self.row_menu.is_some() {
                self.row_menu = None;
            } else if self.show_about {
                self.show_about = false;
            } else if recording {
                let _ = self.shared.app_tx.send(AppCommand::Cancel);
            } else if let Some(hwnd) = self.picker_target.take() {
                crate::foreground::focus_hwnd(hwnd);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }

        // Quick 1-9 / Enter selection when opened via Paste Last shortcut.
        if let Some(target_hwnd) = self.picker_target {
            let want_search_focus = ctx.memory(|m| m.focused().is_some());
            if !want_search_focus {
                let mut picked: Option<usize> = None;
                let num_keys = [
                    Key::Num1,
                    Key::Num2,
                    Key::Num3,
                    Key::Num4,
                    Key::Num5,
                    Key::Num6,
                    Key::Num7,
                    Key::Num8,
                    Key::Num9,
                ];
                ctx.input_mut(|i| {
                    if i.consume_key(Modifiers::NONE, Key::Enter) {
                        picked = Some(0);
                    } else {
                        for (idx, k) in num_keys.iter().enumerate() {
                            if i.consume_key(Modifiers::NONE, *k) {
                                picked = Some(idx);
                                break;
                            }
                        }
                    }
                });
                if let Some(slot) = picked {
                    let chosen = self
                        .history_filter
                        .get(slot)
                        .and_then(|&ei| self.entry(ei))
                        .map(|e| e.text);
                    if let Some(text) = chosen {
                        self.picker_target = None;
                        let _ = self.shared.app_tx.send(AppCommand::PasteInto(target_hwnd, text));
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
        }

        if self.clear_armed_until > 0.0 && now > self.clear_armed_until {
            self.clear_armed_until = 0.0;
        }
        self.ctx_ready = true;
    }

    fn sync_filters(&mut self) {
        let rev = lock(&self.shared.history).rev;
        let qd = self.search_dictation.trim().to_lowercase();
        let qh = self.search_history.trim().to_lowercase();
        let key = (qd, qh, rev);
        if key == self.filter_key {
            return;
        }
        let h = lock(&self.shared.history);
        let filter = |q: &str| -> Vec<usize> {
            if q.is_empty() {
                (0..h.entries.len()).collect()
            } else {
                h.entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| {
                        e.text.to_lowercase().contains(q) || e.app.to_lowercase().contains(q)
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
        };
        self.recent_filter = filter(&key.0);
        self.history_filter = filter(&key.1);
        let now_ms = hist::now_ms();
        let mut items = Vec::new();
        let mut last_day = String::new();
        for &idx in &self.history_filter {
            if idx >= h.entries.len() {
                continue;
            }
            let day = hist::day_label(h.entries[idx].ts_ms, now_ms);
            if day != last_day {
                items.push(HistItem::Day(day.clone()));
                last_day = day;
            }
            items.push(HistItem::Row(idx));
        }
        self.history_items = items;
        drop(h);
        self.filter_key = key;
    }

    /// Fallback when the dashboard window is focused and Windows delivered the trigger key
    /// directly to winit instead of firing the low-level hook. Works for Copilot (`F23`),
    /// function/named keys, modifier+key combos, and modifier-only keys (`Right Ctrl`/`Right Alt`).
    /// Returns `true` when this frame's trigger press should suppress UI shortcuts like `Ctrl+K`.
    fn handle_ui_hotkey_fallback(&mut self, ctx: &Context, recording: bool) -> bool {
        let cfg = lock(&self.shared.config).hotkey.clone();
        let Ok(trig) = crate::hotkey::Trigger::parse(&cfg.trigger) else {
            return false;
        };

        let mut actions: Vec<crate::hotkey::HotkeyEvent> = Vec::new();
        let mut claimed = false;

        // If the global hook already owns this key press, step aside so we never double-fire.
        if crate::hotkey::hook_owns_trigger() {
            self.ui_hotkey_down = false;
            self.ui_mod_arm_at = None;
        } else {
            let mut down = self.ui_hotkey_down;
            if let Some(ek) = vk_to_egui_key(trig.main_vk) {
                self.ui_mod_arm_at = None;
                let mut focused = true;
                let mut key_down = false;
                let win_down = crate::hotkey::win_mod_down();
                ctx.input(|i| {
                    focused = i.focused;
                    key_down = i.key_down(ek);
                    for ev in &i.events {
                        if let egui::Event::Key {
                            key,
                            pressed,
                            repeat,
                            modifiers,
                            ..
                        } = ev
                        {
                            if *key != ek {
                                continue;
                            }
                            if *pressed && !*repeat && !down {
                                let mods_ok = crate::hotkey::egui_mods_match(
                                    &trig,
                                    modifiers.ctrl,
                                    modifiers.alt,
                                    modifiers.shift,
                                    win_down,
                                );
                                if mods_ok {
                                    down = true;
                                    claimed = true;
                                    actions.push(crate::hotkey::HotkeyEvent::Pressed);
                                }
                            } else if !*pressed && down {
                                down = false;
                                actions.push(crate::hotkey::HotkeyEvent::Released);
                            }
                        }
                    }
                });
                if down
                    && (!focused
                        || !key_down
                        || (recording && !crate::hotkey::is_vk_down(trig.main_vk)))
                {
                    down = false;
                    actions.push(crate::hotkey::HotkeyEvent::Released);
                }
            } else {
                // Modifier-only trigger (e.g. Right Ctrl, Right Alt): egui does not emit Key events
                // for left/right modifier keys, so poll OS state briefly once the hook doesn't own it.
                let focused = ctx.input(|i| i.focused);
                let phys_down = focused && crate::hotkey::trigger_is_down(&trig);
                if down {
                    if !phys_down {
                        down = false;
                        self.ui_mod_arm_at = None;
                        actions.push(crate::hotkey::HotkeyEvent::Released);
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(25));
                    }
                } else if phys_down {
                    match self.ui_mod_arm_at {
                        Some(t0) if t0.elapsed() >= Duration::from_millis(12) => {
                            self.ui_mod_arm_at = None;
                            down = true;
                            actions.push(crate::hotkey::HotkeyEvent::Pressed);
                            ctx.request_repaint_after(Duration::from_millis(25));
                        }
                        Some(_) => ctx.request_repaint_after(Duration::from_millis(12)),
                        None => {
                            self.ui_mod_arm_at = Some(std::time::Instant::now());
                            ctx.request_repaint_after(Duration::from_millis(12));
                        }
                    }
                } else {
                    self.ui_mod_arm_at = None;
                }
            }
            self.ui_hotkey_down = down;
        }

        // Secondary global Paste Last shortcut fallback when dashboard is focused.
        if crate::hotkey::hook_owns_paste_last() {
            self.ui_paste_down = false;
        } else if let Ok(pl) = crate::hotkey::Trigger::parse(&cfg.paste_last) {
            if let Some(pl_key) = vk_to_egui_key(pl.main_vk) {
                let win_down = crate::hotkey::win_mod_down();
                let mut pl_down = self.ui_paste_down;
                let mut pl_key_down = false;
                let mut focused = true;
                ctx.input(|i| {
                    focused = i.focused;
                    pl_key_down = i.key_down(pl_key);
                    for ev in &i.events {
                        if let egui::Event::Key {
                            key,
                            pressed,
                            repeat,
                            modifiers,
                            ..
                        } = ev
                        {
                            if *key != pl_key {
                                continue;
                            }
                            if *pressed && !*repeat && !pl_down {
                                if crate::hotkey::egui_mods_match(
                                    &pl,
                                    modifiers.ctrl,
                                    modifiers.alt,
                                    modifiers.shift,
                                    win_down,
                                ) {
                                    pl_down = true;
                                    actions.push(crate::hotkey::HotkeyEvent::PasteLast);
                                }
                            } else if !*pressed {
                                pl_down = false;
                            }
                        }
                    }
                });
                if pl_down && (!focused || !pl_key_down) {
                    pl_down = false;
                }
                self.ui_paste_down = pl_down;
            }
        }

        for ev in actions {
            let _ = self.shared.app_tx.send(AppCommand::Hotkey(ev));
        }
        claimed
    }

    fn handle_capture(&mut self, ctx: &Context) {
        let mut outcome: Option<Result<String, String>> = None;
        ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                {
                    if *key == Key::Escape {
                        continue;
                    }
                    let Some(name) = egui_key_name(*key) else {
                        continue;
                    };
                    let mut parts: Vec<&str> = Vec::new();
                    if modifiers.ctrl {
                        parts.push("ctrl");
                    }
                    if modifiers.alt {
                        parts.push("alt");
                    }
                    if modifiers.shift {
                        parts.push("shift");
                    }
                    if crate::hotkey::win_mod_down() {
                        parts.push("win");
                    }
                    parts.push(&name);
                    let combo = parts.join("+");
                    let res = match crate::hotkey::Trigger::parse(&combo) {
                        Ok(t) => {
                            let single_ok = matches!(
                                name.as_str(),
                                "capslock" | "pause" | "scroll_lock" | "right_ctrl" | "right_alt"
                            ) || (name.starts_with('f')
                                && name[1..].chars().all(|c| c.is_ascii_digit()));
                            if t.required_mods != 0 || single_ok {
                                Ok(t.describe())
                            } else {
                                Err("Add Ctrl, Alt or Shift \u{2014} or pick a preset above.".to_string())
                            }
                        }
                        Err(_) => Err("Add Ctrl, Alt or Shift \u{2014} or pick a preset above.".to_string()),
                    };
                    outcome = Some(res);
                }
            }
        });
        if let Some(res) = outcome {
            match res {
                Ok(combo) => {
                    self.draft.hotkey.trigger = combo;
                    self.capturing = false;
                    self.capture_error = None;
                    self.draft_dirty = true;
                }
                Err(msg) => self.capture_error = Some(msg),
            }
        }
    }

    // ------------------------- shared actions -------------------------

    pub(super) fn flash(&mut self, text: impl Into<String>, kind: NoticeKind) {
        self.toast = Some(ToastState {
            text: text.into(),
            kind,
            start: self.now,
        });
    }

    fn copy_text(&mut self, text: &str) {
        match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned())) {
            Ok(()) => self.flash("Copied to clipboard", NoticeKind::Success),
            Err(e) => self.flash(format!("Couldn't copy: {e}"), NoticeKind::Error),
        }
    }

    pub(super) fn entry(&self, idx: usize) -> Option<HistoryEntry> {
        lock(&self.shared.history).entries.get(idx).cloned()
    }

    /// Persists the whole draft (Settings edits become live). Shows a toast on success/failure.
    pub(super) fn save_draft(&mut self, notice: Option<String>) {
        if let Err(e) = crate::hotkey::Trigger::parse(&self.draft.hotkey.trigger) {
            self.flash(format!("Can't save: {e}"), NoticeKind::Error);
            return;
        }
        self.draft.model.threads = self.draft.model.threads.clamp(1, 32);
        self.draft_dirty = false;
        self.capturing = false;
        self.capture_error = None;
        let _ = self
            .shared
            .app_tx
            .send(AppCommand::SaveConfig(Box::new(self.draft.clone())));
        self.flash(notice.unwrap_or_else(|| "Settings saved".into()), NoticeKind::Success);
    }

    /// Sidebar model click: switch immediately (the worker reloads on the next clip).
    pub(super) fn apply_model(&mut self, config_path: &str, display: &str) {
        if self.draft.model.path == config_path {
            return;
        }
        self.draft.model.path = config_path.to_string();
        self.model_name = display.split('-').next().unwrap_or(display).to_string();
        self.save_draft(Some(format!("Switched to {display}")));
    }

    pub(super) fn goto(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.scroll_to_top = true;
        }
    }

    // ------------------------- sidebar -------------------------

    fn draw_sidebar(&mut self, ui: &mut Ui, p: &egui::Painter, r: Rect) {
        let collapsed = self.sidebar_collapsed;
        let foot_h = if collapsed { 58.0 } else { 69.0 };
        // Items stop above the footer instead of drawing over it on short windows.
        let content_bottom = r.bottom() - foot_h - 6.0;
        let fits = |y: f32, h: f32| y + h <= content_bottom;
        p.rect_filled(r, 0, SIDE);
        p.line_segment(
            [
                Pos2::new(r.right() - 0.5, r.top()),
                Pos2::new(r.right() - 0.5, r.bottom()),
            ],
            Stroke::new(1.0, LINE),
        );
        let left = r.left();

        // brand row
        let logo_x = if collapsed {
            r.center().x - 15.0
        } else {
            left + 18.0
        };
        let logo = Rect::from_min_size(Pos2::new(logo_x, r.top() + 20.0), Vec2::splat(30.0));
        p.rect_filled(logo, 9, INK);
        icons::draw(p, Icon::Wave, logo.center(), 18.0, Color32::WHITE, 2.1);

        let nav_top;
        if !collapsed {
            tracked(
                p,
                Pos2::new(logo.right() + 9.0, logo.center().y),
                Align2::LEFT_CENTER,
                "Grim",
                f_disp(20.0),
                INK,
                -0.7,
            );

            let cb = Rect::from_min_size(
                Pos2::new(r.right() - 14.0 - 30.0, r.top() + 20.0),
                Vec2::splat(30.0),
            );
            let resp = icon_button(ui, cb, Icon::Panel, 15.0, true, "collapse_btn");
            if hint(clickable(resp, true), "Collapse sidebar").clicked() {
                self.sidebar_collapsed = true;
                self.sidebar_user_set = true;
            }
            nav_top = r.top() + 66.0;
        } else {
            let cb = Rect::from_min_size(
                Pos2::new(r.center().x - 15.0, r.top() + 56.0),
                Vec2::splat(30.0),
            );
            let resp = icon_button(ui, cb, Icon::Panel, 15.0, true, "collapse_btn");
            if hint(clickable(resp, true), "Expand sidebar").clicked() {
                self.sidebar_collapsed = false;
                self.sidebar_user_set = true;
            }
            nav_top = r.top() + 96.0;
        }

        let x_pad = if collapsed { (r.width() - 44.0) * 0.5 } else { 12.0 };
        let item_w = if collapsed { 44.0 } else { r.width() - 24.0 };
        let mut y = nav_top + 2.0;

        // Workspace
        if !collapsed {
            text(
                p,
                Pos2::new(left + 20.0, y + 4.0),
                Align2::LEFT_TOP,
                "Workspace",
                f_semi(11.5),
                INK_3,
            );
            y += 4.0 + 17.0 + 6.0;
        }
        let nav: [(View, &str, Icon); 4] = [
            (View::Dictation, "Dictation", Icon::Mic),
            (View::History, "History", Icon::Clock),
            (View::Models, "Models", Icon::Layers),
            (View::Settings, "Settings", Icon::Sliders),
        ];
        for (view, label, icon) in nav {
            if !fits(y, 36.0) {
                break;
            }
            let item = Rect::from_min_size(Pos2::new(left + x_pad, y), Vec2::new(item_w, 36.0));
            let active = self.view == view;
            let resp = ui.interact(item, ui.make_persistent_id(("nav", label)), Sense::click());
            let hovered = resp.hovered();
            if active {
                p.add(card_shadow(item, 10).as_shape(item, 10));
                p.rect_filled(item, 10, SHEET);
                p.rect_stroke(item, 10, Stroke::new(1.0, LINE), StrokeKind::Inside);
            } else if hovered {
                p.rect_filled(item, 10, FILL);
            }
            let ic_color = if active {
                INK
            } else if hovered {
                INK_2
            } else {
                INK_3
            };
            if collapsed {
                icons::draw(p, icon, item.center(), 18.0, ic_color, 1.7);
            } else {
                icons::draw(
                    p,
                    icon,
                    Pos2::new(item.left() + 18.0, item.center().y),
                    18.0,
                    ic_color,
                    1.7,
                );
                text(
                    p,
                    Pos2::new(item.left() + 37.0, item.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    if active { f_semi(13.5) } else { f_med(13.5) },
                    if active { INK } else { INK_2 },
                );
                if view == View::History && !active {
                    let n = lock(&self.shared.history).entries.len();
                    if n > 0 {
                        text(
                            p,
                            Pos2::new(item.right() - 9.0, item.center().y),
                            Align2::RIGHT_CENTER,
                            &n.to_string(),
                            f_reg(11.0),
                            INK_4,
                        );
                    }
                }
            }
            let resp = clickable(resp, true);
            let resp = if collapsed { hint(resp, label) } else { resp };
            if resp.clicked() {
                self.goto(view);
            }
            y += 38.0;
        }

        // Models
        if !collapsed && fits(y + 10.0, 17.0 + 6.0 + 36.0) {
            y += 10.0;
            text(
                p,
                Pos2::new(left + 20.0, y),
                Align2::LEFT_TOP,
                "Models",
                f_semi(11.5),
                INK_3,
            );
            y += 17.0 + 6.0;
            let models = lock(&self.shared.models).clone();
            let current_path = self.draft.model_path(&self.shared.config_path);
            for m in models.iter().take(5) {
                if !fits(y, 36.0) {
                    break;
                }
                let item = Rect::from_min_size(Pos2::new(left + x_pad, y), Vec2::new(item_w, 36.0));
                let active = crate::state::same_path(&m.path, &current_path)
                    || m.config_path == self.draft.model.path;
                let resp = ui.interact(
                    item,
                    ui.make_persistent_id(("model_nav", &m.display)),
                    Sense::click(),
                );
                let hovered = resp.hovered();
                if active {
                    p.add(card_shadow(item, 10).as_shape(item, 10));
                    p.rect_filled(item, 10, SHEET);
                    p.rect_stroke(item, 10, Stroke::new(1.0, LINE), StrokeKind::Inside);
                } else if hovered {
                    p.rect_filled(item, 10, FILL);
                }
                let dot_c = Pos2::new(item.left() + 13.0, item.center().y);
                if active {
                    p.circle_filled(dot_c, 6.0, alpha(GREEN_DOT, 33));
                    p.circle_filled(dot_c, 3.0, GREEN_DOT);
                } else {
                    p.circle_filled(dot_c, 3.0, LINE_STRONG);
                }
                let size_str = m.size_label();
                let size_font = f_reg(11.0);
                let sw = text_width(p, &size_str, &size_font);
                text(
                    p,
                    Pos2::new(item.right() - 9.0, item.center().y),
                    Align2::RIGHT_CENTER,
                    &size_str,
                    size_font,
                    INK_4,
                );
                let name_x = item.left() + 27.0;
                let max_w = item.right() - 9.0 - sw - 6.0 - name_x;
                let mut job = egui::text::LayoutJob::single_section(
                    m.display.clone(),
                    egui::TextFormat {
                        font_id: f_med(12.5),
                        color: if active { INK } else { INK_2 },
                        extra_letter_spacing: -0.06,
                        ..Default::default()
                    },
                );
                job.wrap.max_width = max_w.max(20.0);
                job.wrap.max_rows = 1;
                job.wrap.overflow_character = Some('\u{2026}');
                let g = p.layout_job(job);
                p.galley(
                    Pos2::new(name_x, item.center().y - g.size().y * 0.5),
                    g,
                    INK_2,
                );
                let resp = hint(clickable(resp, true), &format!("{} \u{b7} {}", m.display, m.subtitle()));
                if resp.clicked() {
                    self.apply_model(&m.config_path, &m.display);
                }
                y += 38.0;
            }
        }

        // Support
        let meeting_active = lock(&self.shared.phase).is_meeting();
        let meeting_label = if meeting_active {
            "Stop meeting notes"
        } else {
            "Meeting notes"
        };
        let support: [(&str, Icon, Option<&str>); 3] = [
            (meeting_label, Icon::Mic, if meeting_active { Some("rec") } else { None }),
            ("Shortcuts", Icon::Keyboard, None),
            ("About Grim", Icon::Info, Some("v0.2")),
        ];
        y += 10.0;
        if !collapsed && fits(y, 12.0 + 17.0 + 6.0 + 36.0) {
            text(
                p,
                Pos2::new(left + 20.0, y + 12.0),
                Align2::LEFT_TOP,
                "Support",
                f_semi(11.5),
                INK_3,
            );
            y += 12.0 + 17.0 + 6.0;
        }
        for (label, icon, right) in support {
            if !fits(y, 36.0) {
                break;
            }
            let item = Rect::from_min_size(Pos2::new(left + x_pad, y), Vec2::new(item_w, 36.0));
            let resp = ui.interact(item, ui.make_persistent_id(("support", label)), Sense::click());
            let hovered = resp.hovered();
            if hovered {
                p.rect_filled(item, 10, FILL);
            }
            let ic_color = if hovered { INK_2 } else { INK_3 };
            if collapsed {
                icons::draw(p, icon, item.center(), 18.0, ic_color, 1.7);
            } else {
                icons::draw(
                    p,
                    icon,
                    Pos2::new(item.left() + 18.0, item.center().y),
                    18.0,
                    ic_color,
                    1.7,
                );
                text(
                    p,
                    Pos2::new(item.left() + 37.0, item.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    f_med(13.5),
                    INK_2,
                );
                if let Some(r) = right {
                    text(
                        p,
                        Pos2::new(item.right() - 9.0, item.center().y),
                        Align2::RIGHT_CENTER,
                        r,
                        f_reg(11.0),
                        INK_4,
                    );
                }
            }
            let resp = hint(clickable(resp, true), label);
            if resp.clicked() {
                match label {
                    "Meeting notes" | "Stop meeting notes" => {
                        let _ = self.shared.app_tx.send(AppCommand::ToggleMeeting);
                    }
                    "Shortcuts" => {
                        self.goto(View::Settings);
                    }
                    _ => self.show_about = true,
                }
            }
            y += 38.0;
        }

        // footer
        let foot = Rect::from_min_max(
            Pos2::new(left, r.bottom() - foot_h),
            Pos2::new(r.right(), r.bottom()),
        );
        p.line_segment(
            [
                Pos2::new(foot.left(), foot.top() + 0.5),
                Pos2::new(foot.right() - 1.0, foot.top() + 0.5),
            ],
            Stroke::new(1.0, LINE),
        );
        let phase = lock(&self.shared.phase).clone();
        let (label, color) = match &phase {
            Phase::Idle => ("Ready", GREEN_DOT),
            Phase::Recording { .. } => ("Listening\u{2026}", ORANGE),
            Phase::Meeting { .. } => ("Meeting\u{2026}", ORANGE),
            Phase::Transcribing { .. } => ("Transcribing\u{2026}", BLUE),
        };
        let version = format!("v{}", env!("CARGO_PKG_VERSION"));
        if collapsed {
            let dot_c = Pos2::new(foot.center().x, foot.top() + 22.0);
            if matches!(phase, Phase::Recording { .. }) {
                let pulse = ((self.now * 3.0).sin() * 0.5 + 0.5) as f32;
                p.circle_filled(dot_c, 8.0 + pulse * 3.0, alpha(color, 28));
            } else {
                p.circle_filled(dot_c, 6.5, alpha(color, 36));
            }
            p.circle_filled(dot_c, 3.5, color);
            text(
                p,
                Pos2::new(foot.center().x, foot.top() + 42.0),
                Align2::CENTER_CENTER,
                &format!("v{}", env!("CARGO_PKG_VERSION")),
                f_reg(10.5),
                INK_4,
            );
        } else {
            let cy = foot.top() + 12.0 + 9.0;
            let dot_c = Pos2::new(foot.left() + 16.0 + 3.5, cy);
            if matches!(phase, Phase::Recording { .. }) {
                let pulse = ((self.now * 3.0).sin() * 0.5 + 0.5) as f32;
                p.circle_filled(dot_c, 7.0 + pulse * 2.5, alpha(color, 30));
            } else {
                p.circle_filled(dot_c, 6.5, alpha(color, 36));
            }
            p.circle_filled(dot_c, 3.5, color);
            text(
                p,
                Pos2::new(foot.left() + 16.0 + 7.0 + 8.0, cy),
                Align2::LEFT_CENTER,
                label,
                f_semi(12.5),
                INK_2,
            );
            text(
                p,
                Pos2::new(foot.right() - 16.0, cy),
                Align2::RIGHT_CENTER,
                &version,
                f_reg(11.0),
                INK_4,
            );
            let trig = crate::state::trigger_short(&self.draft.hotkey.trigger);
            let mode = crate::state::mode_label(self.draft.hotkey.mode);
            rich_line(
                p,
                Pos2::new(foot.left() + 16.0, foot.top() + 38.0),
                Align2::LEFT_CENTER,
                0.0,
                &[
                    ("Hotkey ", f_reg(11.5), INK_3),
                    (&trig, f_med(11.5), INK_2),
                    (" \u{b7} ", f_reg(11.5), INK_3),
                    (mode, f_med(11.5), INK_2),
                ],
            );
        }
    }

    // ------------------------- main content -------------------------

    fn draw_main(&mut self, ui: &mut Ui, main_rect: Rect) {
        let view = self.view;
        let scroll_id = match view {
            View::Dictation => "scroll_dictation",
            View::History => "scroll_history",
            View::Models => "scroll_models",
            View::Settings => "scroll_settings",
        };
        let to_top = self.scroll_to_top;
        self.scroll_to_top = false;
        let mut focus_id: Option<Id> = None;
        if self.focus_search && view != View::Settings {
            self.focus_search = false;
            focus_id = Some(Id::unique(match view {
                View::History => "search_history",
                _ => "search_dictation",
            }));
        }
        ui.scope_builder(
            UiBuilder::new().max_rect(main_rect).layout(Layout::top_down(Align::Min)),
            |ui| {
                let mut sa = egui::ScrollArea::vertical()
                    .id_salt(scroll_id)
                    .auto_shrink([false, false]);
                if to_top {
                    sa = sa.vertical_scroll_offset(0.0);
                }
                sa.show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let w = ui.available_width();
                    let h = match self.view {
                        View::Dictation => self.dictation_height(),
                        View::History => self.history_height(),
                        View::Models => self.models_height(),
                        View::Settings => self.settings_height(),
                    };
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                    match self.view {
                        View::Dictation => self.draw_dictation(ui, rect),
                        View::History => self.draw_history(ui, rect),
                        View::Models => self.draw_models(ui, rect),
                        View::Settings => self.draw_settings(ui, rect),
                    }
                });
            },
        );
        if let Some(id) = focus_id {
            self.ctx.memory_mut(|m| m.request_focus(id));
        }
    }

    pub(super) fn page_head(
        p: &egui::Painter,
        area: Rect,
        title: &str,
        compact: bool,
    ) -> (f32, f32, f32) {
        let left = area.left() + pad_x(compact);
        let right = area.right() - pad_x(compact);
        let top = area.top() + PAD_TOP;
        tracked(
            p,
            Pos2::new(left, top),
            Align2::LEFT_TOP,
            title,
            f_disp(27.0),
            INK,
            -0.73,
        );
        (left, right, top)
    }

    /// Subtitle under a page title. It wraps to at most two lines at `max_w` so the sentence
    /// stays readable without running under the header tools (search box, buttons).
    pub(super) fn page_sub(
        p: &egui::Painter,
        left: f32,
        top: f32,
        max_w: f32,
        parts: &[(&str, egui::FontId, Color32)],
    ) {
        if parts.is_empty() || max_w < 24.0 {
            return;
        }
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = max_w;
        job.wrap.max_rows = 2;
        for (s, font, color) in parts {
            job.append(
                s,
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: *color,
                    extra_letter_spacing: -0.06,
                    line_height: Some(17.5),
                    ..Default::default()
                },
            );
        }
        let g = p.layout_job(job);
        p.galley(Pos2::new(left, top + 27.0), g, Color32::WHITE);
    }

    // ------------------------- overlays -------------------------

    fn draw_popups(&mut self, ctx: &Context, screen: Rect) {
        let (pointer, clicked) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.any_click()));
        let pos = pointer.unwrap_or(Pos2::new(-1.0, -1.0));

        // Output method (hero soft chip)
        if let Some(anchor) = self.output_menu {
            let paste = self.draft.output.method == OutputMethod::Paste;
            let items = [
                MenuItem::new("Paste at cursor", Icon::ArrowRight).checked(paste),
                MenuItem::new("Type keystrokes", Icon::Type).checked(!paste),
            ];
            let (hit, rect) = popup_menu(
                ctx,
                Pos2::new(anchor.left(), anchor.bottom() + 6.0),
                190.0,
                &items,
                "output_menu",
                screen,
            );
            if let Some(i) = hit {
                self.output_menu = None;
                let method = if i == 0 {
                    OutputMethod::Paste
                } else {
                    OutputMethod::Type
                };
                if method != self.draft.output.method {
                    self.draft.output.method = method;
                    self.save_draft(Some(format!(
                        "Output: {}",
                        if i == 0 { "Paste at cursor" } else { "Type keystrokes" }
                    )));
                }
            } else if clicked && !rect.contains(pos) && !anchor.contains(pos) {
                self.output_menu = None;
            }
        }

        // Audio device (Settings -> Audio)
        if let Some(anchor) = self.device_menu {
            let mut items = vec![
                MenuItem::new("System default microphone", Icon::Mic)
                    .checked(self.draft.audio.device.trim().is_empty()),
            ];
            for d in &self.devices {
                items.push(
                    MenuItem::new(d.clone(), Icon::Mic).checked(self.draft.audio.device == *d),
                );
            }
            let width = anchor.width().max(260.0);
            let (hit, rect) = popup_menu(
                ctx,
                Pos2::new(anchor.left(), anchor.bottom() + 6.0),
                width,
                &items,
                "device_menu",
                screen,
            );
            if let Some(i) = hit {
                self.device_menu = None;
                let new_dev = if i == 0 {
                    String::new()
                } else {
                    self.devices.get(i - 1).cloned().unwrap_or_default()
                };
                if new_dev != self.draft.audio.device {
                    self.draft.audio.device = new_dev;
                    self.draft_dirty = true;
                }
            } else if clicked && !rect.contains(pos) && !anchor.contains(pos) {
                self.device_menu = None;
            }
        }

        // Row kebab menu (copy / delete)
        if let Some(menu) = self.row_menu.take() {
            let items = [
                MenuItem::new("Copy", Icon::Copy),
                MenuItem::new("Delete", Icon::Trash).danger(),
            ];
            let (hit, rect) = popup_menu(
                ctx,
                Pos2::new(menu.anchor.right() - 152.0, menu.anchor.bottom() + 4.0),
                152.0,
                &items,
                "row_menu",
                screen,
            );
            let mut keep = true;
            if let Some(i) = hit {
                keep = false;
                match i {
                    0 => {
                        if let Some(e) = self.entry(menu.idx) {
                            self.copy_text(&e.text);
                        }
                    }
                    _ => {
                        lock(&self.shared.history).delete(&self.shared.history_path, menu.idx);
                        self.flash("Dictation deleted", NoticeKind::Info);
                    }
                }
            } else if clicked && !rect.contains(pos) && !menu.anchor.contains(pos) {
                keep = false;
            }
            if keep {
                self.row_menu = Some(menu);
            }
        }
    }

    fn draw_about(&mut self, ui: &mut Ui, p: &egui::Painter, screen: Rect) {
        let back = ui.interact(screen, Id::unique("about_backdrop"), Sense::click());
        if back.clicked() {
            self.show_about = false;
        }
        p.rect_filled(screen, 0, Color32::from_rgba_unmultiplied(22, 21, 15, 78));

        let w = 476.0;
        let h = 388.0;
        let card = Rect::from_center_size(screen.center(), Vec2::new(w, h));
        let _ = ui.interact(card, Id::unique("about_card_hit"), Sense::click());

        p.add(
            egui::epaint::Shadow {
                offset: [0, 18],
                blur: 48,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
            }
            .as_shape(card, 18),
        );
        p.rect_filled(card, 18, SHEET);
        p.rect_stroke(card, 18, Stroke::new(1.0, LINE), StrokeKind::Inside);

        // header
        let lx = card.left() + 28.0;
        let logo = Rect::from_min_size(Pos2::new(lx, card.top() + 26.0), Vec2::splat(40.0));
        p.rect_filled(logo, 12, INK);
        icons::draw(p, Icon::Wave, logo.center(), 24.0, Color32::WHITE, 2.2);
        tracked(
            p,
            Pos2::new(logo.right() + 12.0, logo.center().y),
            Align2::LEFT_CENTER,
            "Grim",
            f_disp(26.0),
            INK,
            -0.9,
        );
        text(
            p,
            Pos2::new(card.right() - 28.0, logo.center().y),
            Align2::RIGHT_CENTER,
            concat!("v", env!("CARGO_PKG_VERSION")),
            f_reg(12.0),
            INK_4,
        );

        // description
        paragraph(
            p,
            Pos2::new(lx, card.top() + 86.0),
            w - 56.0,
            "Local dictation for Windows. Hold a key, speak English or \u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}, and the text lands at your cursor. Audio never leaves this machine.",
            f_reg(13.0),
            INK_2,
            20.5,
            -0.05,
        );

        // paths
        let rows: [(&str, String); 3] = [
            ("Config", self.shared.config_path.display().to_string()),
            (
                "Model",
                self.draft.model_path(&self.shared.config_path).display().to_string(),
            ),
            ("History", self.shared.history_path.display().to_string()),
        ];
        let mut y = card.top() + 172.0;
        for (label, value) in &rows {
            text(
                p,
                Pos2::new(lx, y + 16.0),
                Align2::LEFT_CENTER,
                label,
                f_semi(11.5),
                INK_3,
            );
            let vx = lx + 66.0;
            let vr = Rect::from_min_size(Pos2::new(vx, y), Vec2::new(card.right() - 28.0 - vx, 32.0));
            p.rect_filled(vr, 8, FILL);
            let resp = ui.interact(
                vr,
                Id::unique(("about_path", label)),
                Sense::click(),
            );
            truncated(
                p,
                Pos2::new(vr.left() + 10.0, vr.center().y - 8.0),
                vr.width() - 20.0,
                value,
                f_reg(11.5),
                INK_2,
                -0.02,
            );
            if hint(clickable(resp, true), "Click to copy").clicked() {
                self.copy_text(value);
            }
            y += 38.0;
        }

        // footer
        text(
            p,
            Pos2::new(lx, card.bottom() - 44.0),
            Align2::LEFT_CENTER,
            "No telemetry \u{b7} No accounts \u{b7} MIT licence",
            f_reg(11.5),
            INK_4,
        );
        let btn = Rect::from_min_size(
            Pos2::new(card.right() - 28.0 - 92.0, card.bottom() - 44.0 - 18.0),
            Vec2::new(92.0, 36.0),
        );
        if button(ui, btn, "Close", None, BtnKind::Primary, true, "about_close").clicked() {
            self.show_about = false;
        }
    }

    fn draw_toast(&self, p: &egui::Painter, screen: Rect) {
        let Some(t) = &self.toast else { return };
        let age = (self.now - t.start) as f32;
        let total = 2.2f32;
        let fade_in = (age / 0.16).clamp(0.0, 1.0);
        let fade_out = ((total - age) / 0.18).clamp(0.0, 1.0);
        let a = fade_in.min(fade_out);
        if a <= 0.01 {
            return;
        }
        let font = f_med(12.5);
        let tw = text_width(p, &t.text, &font);
        let w = 13.0 + 13.0 + 7.0 + tw + 26.0 - 6.0;
        let h = 35.0;
        let slide = (1.0 - fade_in) * 14.0;
        let rect = Rect::from_min_size(
            Pos2::new(
                screen.center().x - w * 0.5,
                screen.bottom() - 22.0 - h + slide,
            ),
            Vec2::new(w, h),
        );
        let bg = match t.kind {
            NoticeKind::Error => RED_DARK,
            _ => INK,
        };
        let a8 = (a * 255.0).clamp(0.0, 255.0) as u8;
        p.add(
            egui::epaint::Shadow {
                offset: [0, 10],
                blur: 22,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, (a * 90.0) as u8),
            }
            .as_shape(rect, 18),
        );
        p.rect_filled(rect, 18, alpha(bg, a8));
        let fg = alpha(Color32::WHITE, a8);
        let ic = match t.kind {
            NoticeKind::Success => Icon::Check,
            _ => Icon::Info,
        };
        icons::draw(
            p,
            ic,
            Pos2::new(rect.left() + 13.0 + 6.5, rect.center().y),
            13.0,
            fg,
            2.2,
        );
        tracked(
            p,
            Pos2::new(rect.left() + 13.0 + 13.0 + 7.0, rect.center().y),
            Align2::LEFT_CENTER,
            &t.text,
            font,
            fg,
            -0.04,
        );
    }
}

impl eframe::App for DashboardApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = self.ctx.clone();
        let screen = ui.max_rect();
        let now = ctx.input(|i| i.time);
        self.compact = screen.width() < COMPACT_W;
        if self.compact && !self.sidebar_user_set {
            self.sidebar_collapsed = true;
        }
        // First frame: shrink the window to fit the monitor (we only know the real DPI scale now).
        if self.frame == 0 {
            let ppp = ctx.pixels_per_point();
            let (sw, sh) = screen_size();
            let (sw, sh) = (sw / ppp, sh / ppp);
            let desired = egui::vec2(
                (sw - 40.0).clamp(640.0, 1360.0),
                (sh - 80.0).clamp(420.0, 900.0),
            );
            if screen.width() > desired.x + 2.0 || screen.height() > desired.y + 2.0 {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(desired));
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(Pos2::new(
                    ((sw - desired.x) * 0.5).max(0.0),
                    ((sh - desired.y) * 0.5).max(0.0),
                )));
                // The resize event alone does not schedule a repaint while idle.
                ctx.request_repaint();
            }
        }
        if self.frame <= 1 && self.compact {
            self.sidebar_collapsed = true;
        }
        self.begin_frame(&ctx, now);

        let p = ui.painter().clone();
        p.rect_filled(screen, 0, SHEET);

        let side_w = if self.sidebar_collapsed { 68.0 } else { 250.0 };
        let side_rect = Rect::from_min_max(screen.min, Pos2::new(screen.min.x + side_w, screen.max.y));
        self.draw_sidebar(ui, &p, side_rect);

        let main_rect = Rect::from_min_max(Pos2::new(side_rect.right(), screen.top()), screen.max);
        self.draw_main(ui, main_rect);

        self.draw_popups(&ctx, screen);
        if self.show_about {
            self.draw_about(ui, &p, screen);
        }
        self.draw_toast(&p, screen);

        // Keep the caret / pulse alive only while something is animating.
        let recording = lock(&self.shared.phase).is_recording();
        if recording {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [1.0, 1.0, 1.0, 1.0]
    }
}

fn egui_key_name(key: Key) -> Option<String> {
    let n = key.name();
    match n {
        "Num0" | "Num1" | "Num2" | "Num3" | "Num4" | "Num5" | "Num6" | "Num7" | "Num8" | "Num9" => {
            Some(n[3..].to_string())
        }
        "Space" => Some("space".into()),
        "Enter" => Some("enter".into()),
        "Tab" => Some("tab".into()),
        "CapsLock" => Some("capslock".into()),
        "ScrollLock" => Some("scroll_lock".into()),
        "Pause" => Some("pause".into()),
        "Insert" => Some("insert".into()),
        "Delete" => Some("delete".into()),
        "Home" => Some("home".into()),
        "End" => Some("end".into()),
        "PageUp" => Some("page_up".into()),
        "PageDown" => Some("page_down".into()),
        _ if n.len() == 1 && n.as_bytes()[0].is_ascii_alphanumeric() => {
            Some(n.to_ascii_lowercase())
        }
        _ if n.starts_with('F') && n[1..].chars().all(|c| c.is_ascii_digit()) => {
            Some(n.to_ascii_lowercase())
        }
        _ => None,
    }
}

fn vk_to_egui_key(vk: u32) -> Option<Key> {
    Some(match vk {
        0x30 => Key::Num0,
        0x31 => Key::Num1,
        0x32 => Key::Num2,
        0x33 => Key::Num3,
        0x34 => Key::Num4,
        0x35 => Key::Num5,
        0x36 => Key::Num6,
        0x37 => Key::Num7,
        0x38 => Key::Num8,
        0x39 => Key::Num9,
        0x41 => Key::A,
        0x42 => Key::B,
        0x43 => Key::C,
        0x44 => Key::D,
        0x45 => Key::E,
        0x46 => Key::F,
        0x47 => Key::G,
        0x48 => Key::H,
        0x49 => Key::I,
        0x4A => Key::J,
        0x4B => Key::K,
        0x4C => Key::L,
        0x4D => Key::M,
        0x4E => Key::N,
        0x4F => Key::O,
        0x50 => Key::P,
        0x51 => Key::Q,
        0x52 => Key::R,
        0x53 => Key::S,
        0x54 => Key::T,
        0x55 => Key::U,
        0x56 => Key::V,
        0x57 => Key::W,
        0x58 => Key::X,
        0x59 => Key::Y,
        0x5A => Key::Z,
        0x70 => Key::F1,
        0x71 => Key::F2,
        0x72 => Key::F3,
        0x73 => Key::F4,
        0x74 => Key::F5,
        0x75 => Key::F6,
        0x76 => Key::F7,
        0x77 => Key::F8,
        0x78 => Key::F9,
        0x79 => Key::F10,
        0x7A => Key::F11,
        0x7B => Key::F12,
        0x7C => Key::F13,
        0x7D => Key::F14,
        0x7E => Key::F15,
        0x7F => Key::F16,
        0x80 => Key::F17,
        0x81 => Key::F18,
        0x82 => Key::F19,
        0x83 => Key::F20,
        0x84 => Key::F21,
        0x85 => Key::F22,
        0x86 => Key::F23,
        0x87 => Key::F24,
        0x20 => Key::Space,
        0x0D => Key::Enter,
        0x09 => Key::Tab,
        0x1B => Key::Escape,
        0x13 => Key::Pause,
        0x91 => Key::ScrollLock,
        0x14 => Key::CapsLock,
        0x2D => Key::Insert,
        0x2E => Key::Delete,
        0x24 => Key::Home,
        0x23 => Key::End,
        0x21 => Key::PageUp,
        0x22 => Key::PageDown,
        _ => return None,
    })
}

/// Counts entries whose local day label is "Today".
pub(super) fn count_today(entries: &[HistoryEntry], now_ms: u64) -> usize {
    entries
        .iter()
        .take_while(|e| now_ms.saturating_sub(e.ts_ms) < 86_400_000)
        .filter(|e| hist::day_label(e.ts_ms, now_ms) == "Today")
        .count()
}

