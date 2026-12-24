//! Settings view bound to `grim.toml`: shortcut (presets + live chord capture), mode, output,
//! language, model picker, idle-unload, audio device and WAV dumping.

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::config::{ActivationMode, Config, Engine, OutputMethod};
use crate::hotkey::Trigger;
use crate::state::{lock, NoticeKind};
use super::icons::{self, Icon};
use super::theme::*;
use super::{DashboardApp, HEAD_H, HEAD_MB, PAD_TOP};

const UNLOAD_SUB: &str =
    "Free the model after 10 minutes without dictation. First press is then ~0.2 s slower.";
const AI_POLISH_SUB: &str =
    "Optional cloud chat pass for grammar, rewrite commands, and meeting summaries (off by default).";
const AUTOSTART_SUB: &str = "Start Grim silently in the tray when you sign in.";
const OVERLAY_SUB: &str =
    "Show the compact bottom waveform pill and ambient glow while recording.";
const SOUND_CUE_SUB: &str = "Play a subtle soft chime when dictation starts and stops.";
const WHISPER_SUB: &str = "Boost low-volume whispering and lower the silence cutoff.";
const DENOISE_SUB: &str = "Filter fan and room hiss with built-in pure-Rust RNNoise.";
const HINGLISH_SUB: &str =
    "Write Hindi/Hinglish in Latin script (e.g. 'kal office jana hai') instead of Devanagari.";
const WAV_SUB: &str = "Save every recording to clips/ for regression tests.";
const RESTORE_SUB: &str = "Puts your previous clipboard text back ~200 ms after pasting.";

fn trigger_note_parts() -> Vec<(&'static str, FontId, Color32)> {
    vec![(
        "Only the trigger key is swallowed. Win and Shift keep working for everything else, and the Copilot key never opens Copilot.",
        f_reg(11.75),
        INK_2,
    )]
}

fn cloud_note_parts() -> Vec<(&'static str, FontId, Color32)> {
    vec![(
        "Cloud mode uploads each clip to the endpoint above (Groq by default) and needs internet. Local and Fast stay on this machine.",
        f_reg(11.75),
        INK_2,
    )]
}

fn fast_note_parts() -> Vec<(&'static str, FontId, Color32)> {
    vec![(
        "Fast mode uses greedy Whisper (beam 1, up to ~2x faster), or an external fast CLI command with {wav}.",
        f_reg(11.75),
        INK_2,
    )]
}

fn hindi_note_parts() -> Vec<(&'static str, FontId, Color32)> {
    vec![
        (
            "Hindi is written in Devanagari by default. For romanized Hinglish, pin ",
            f_reg(11.75),
            INK_2,
        ),
        ("\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}", f_semi(11.75), INK_2),
        (
            " and add the Latin-script prompt from the README.",
            f_reg(11.75),
            INK_2,
        ),
    ]
}

struct Metrics {
    left_w: f32,
    right_w: f32,
    il: f32,
    ir: f32,
    note1_h: f32,
    note2_h: f32,
    card1_h: f32,
    card2_h: f32,
    hinglish_row_h: f32,
    card3_h: f32,
    card4_h: f32,
    left_total: f32,
    model_rows: Vec<f32>,
    unload_row_h: f32,
    ai_row_h: f32,
    card_model_h: f32,
    device_row_h: f32,
    overlay_row_h: f32,
    cue_row_h: f32,
    whisper_row_h: f32,
    denoise_row_h: f32,
    wav_row_h: f32,
    card_audio_h: f32,
    right_total: f32,
}

fn para_height(p: &Painter, width: f32, parts: &[(&str, FontId, Color32)], lh: f32, tracking: f32) -> f32 {
    layout_paragraph(p, width.max(20.0), Align::Min, Some(lh), tracking, parts)
        .size()
        .y
}

fn is_active_model(draft: &Config, config_path: &str, model_path: &std::path::Path, shared: &crate::state::Shared) -> bool {
    draft.model.path == config_path
        || crate::state::same_path(model_path, &draft.model_path(&shared.config_path))
}

fn describe_trigger(t: &Trigger, copilot: Option<Trigger>) -> String {
    if let Some(c) = copilot {
        if c.main_vk == t.main_vk && t.ignore_mods {
            return "F23, whatever chord the key sends".into();
        }
    }
    t.keycaps().join(" + ")
}

impl DashboardApp {
    fn settings_metrics(&self, p: &Painter, w: f32) -> Metrics {
        let compact = self.compact;
        let right_w = if compact { w } else { 300.0f32.min((w - 360.0).max(250.0)) };
        let left_w = if compact { w } else { (w - right_w - 14.0).max(260.0) };
        let il = left_w - 36.0;
        let ir = right_w - 36.0;

        let note1_h = 20.0 + para_height(p, il - 45.0, &trigger_note_parts(), 17.6, -0.02);
        let note2_h = 20.0 + para_height(p, il - 45.0, &hindi_note_parts(), 17.6, -0.02);
        let card1_h = 18.0
            + 36.0
            + 14.0
            + (24.0 + 28.0 + 10.0 + 40.0 + 12.0 + note1_h)
            + 14.0
            + 58.0
            + 21.0
            + 53.0
            + 16.0;
        let card2_h = 18.0 + 36.0 + 14.0 + 24.0 + 34.0 + 21.0 + 53.0 + 16.0;
        let hinglish_row_h = 9.0
            + 17.0
            + 1.0
            + para_height(p, il - 48.0, &[(HINGLISH_SUB, f_reg(11.5), INK_3)], 16.5, -0.02)
            + 9.0;
        let card3_h =
            18.0 + 36.0 + 14.0 + 34.0 + 12.0 + 22.0 + 36.0 + 14.0 + hinglish_row_h + 12.0 + note2_h + 16.0;
        let card4_h = 18.0
            + 36.0
            + 14.0
            + (24.0 + 40.0 + 14.0)
            + 24.0
            + (self.draft.text.snippets.len() as f32 * 36.0)
            + 38.0
            + 14.0
            + 24.0
            + (self.draft.text.replacements.len() as f32 * 36.0)
            + 38.0
            + 14.0
            + 24.0
            + (self.draft.text.styles.len() as f32 * 36.0)
            + 38.0
            + 16.0;
        let left_total = card1_h + 14.0 + card2_h + 14.0 + card3_h + 14.0 + card4_h;

        let models = lock(&self.shared.models).clone();
        let mut model_rows = Vec::with_capacity(models.len());
        for m in &models {
            let meta_w = text_width(p, &m.size_label(), &f_reg(11.5));
            let row_inner = ir - 20.0;
            let main_w = (row_inner - 16.0 - 11.0 - meta_w - 6.0).max(40.0);
            let sub_h = para_height(p, main_w, &[(&m.subtitle(), f_reg(11.5), INK_3)], 16.5, -0.02);
            model_rows.push(9.0 + 17.0 + 1.0 + sub_h + 9.0);
        }
        let model_rows_h: f32 = model_rows.iter().sum();
        let unload_row_h = 9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(UNLOAD_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        let ai_row_h = 9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(AI_POLISH_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        // Engine switch + optional fast/cloud/AI fields and privacy note.
        let engine_block = 17.0 + 7.0 + 34.0 + 14.0;
        let show_cloud_key = self.draft.model.engine == Engine::Cloud || self.draft.text.ai_polish;
        let show_fast_cmd = self.draft.model.engine == Engine::FastLocal;
        let num_cloud_fields = usize::from(show_fast_cmd)
            + usize::from(show_cloud_key)
            + if self.draft.model.engine == Engine::Cloud { 2 } else { 0 }
            + if self.draft.text.ai_polish { 2 } else { 0 };
        let note_parts = if self.draft.model.engine == Engine::Cloud || self.draft.text.ai_polish {
            cloud_note_parts()
        } else {
            fast_note_parts()
        };
        let cloud_note_h = 20.0 + para_height(p, ir - 45.0, &note_parts, 17.6, -0.02);
        let cloud_extra = if num_cloud_fields > 0 {
            21.0 + (24.0 + 40.0) * num_cloud_fields as f32
                + 14.0 * (num_cloud_fields - 1) as f32
                + 12.0
                + cloud_note_h
        } else {
            0.0
        };
        let card_model_h = 18.0
            + 36.0
            + 14.0
            + engine_block
            + model_rows_h
            + 21.0
            + unload_row_h
            + 21.0
            + ai_row_h
            + cloud_extra
            + 16.0;

        let device_row_h = 52.0;
        let overlay_row_h =
            9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(OVERLAY_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        let cue_row_h =
            9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(SOUND_CUE_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        let whisper_row_h =
            9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(WHISPER_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        let denoise_row_h =
            9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(DENOISE_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        let wav_row_h =
            9.0 + 17.0 + 1.0 + para_height(p, ir - 48.0, &[(WAV_SUB, f_reg(11.5), INK_3)], 16.5, -0.02) + 9.0;
        let card_audio_h = 18.0
            + 36.0
            + 14.0
            + device_row_h
            + 21.0
            + overlay_row_h
            + 21.0
            + cue_row_h
            + 21.0
            + whisper_row_h
            + 21.0
            + denoise_row_h
            + 21.0
            + wav_row_h
            + 16.0;

        let right_total = card_model_h + 14.0 + card_audio_h;
        Metrics {
            left_w,
            right_w,
            il,
            ir,
            note1_h,
            note2_h,
            card1_h,
            card2_h,
            hinglish_row_h,
            card3_h,
            card4_h,
            left_total,
            model_rows,
            unload_row_h,
            ai_row_h,
            card_model_h,
            device_row_h,
            overlay_row_h,
            cue_row_h,
            whisper_row_h,
            denoise_row_h,
            wav_row_h,
            card_audio_h,
            right_total,
        }
    }

    pub(super) fn settings_height(&self) -> f32 {
        let p = self.ctx.debug_painter();
        let w = (self.ctx.content_rect().width()
            - if self.sidebar_collapsed { 68.0 } else { 250.0 }
            - 2.0 * crate::ui::pad_x(self.compact))
        .max(300.0);
        let m = self.settings_metrics(&p, w);
        let body = if self.compact {
            m.left_total + 14.0 + m.right_total
        } else {
            m.left_total.max(m.right_total)
        };
        PAD_TOP + HEAD_H + HEAD_MB + body + 28.0
    }

    fn draw_set_head(p: &Painter, card: Rect, icon: Icon, title: &str, desc: &str) {
        let well = Rect::from_min_size(Pos2::new(card.left() + 18.0, card.top() + 18.0), Vec2::splat(32.0));
        p.rect_filled(well, 9, FILL);
        icons::draw(p, icon, well.center(), 15.0, INK_2, 1.6);
        let tx = well.right() + 12.0;
        tracked(
            p,
            Pos2::new(tx, card.top() + 19.0),
            Align2::LEFT_TOP,
            title,
            f_semi(13.5),
            INK,
            -0.16,
        );
        tracked(
            p,
            Pos2::new(tx, card.top() + 39.0),
            Align2::LEFT_TOP,
            desc,
            f_reg(12.0),
            INK_3,
            -0.02,
        );
    }

    fn field_label(p: &Painter, x: f32, y: f32, label: &str) {
        tracked(p, Pos2::new(x, y), Align2::LEFT_TOP, label, f_semi(11.5), INK_3, -0.01);
    }

    fn draw_note(
        p: &Painter,
        top_left: Pos2,
        width: f32,
        height: f32,
        icon: Icon,
        icon_color: Color32,
        bg: Color32,
        line: Color32,
        parts: &[(&str, FontId, Color32)],
    ) {
        let r = Rect::from_min_size(top_left, Vec2::new(width, height));
        p.rect_filled(r, 10, bg);
        p.rect_stroke(r, 10, Stroke::new(1.0, line), StrokeKind::Inside);
        icons::draw(
            p,
            icon,
            Pos2::new(r.left() + 11.0 + 7.5, r.top() + 10.0 + 8.0),
            15.0,
            icon_color,
            1.6,
        );
        let g = layout_paragraph(
            p,
            r.width() - 22.0 - 23.0,
            Align::Min,
            Some(17.6),
            -0.02,
            parts,
        );
        paint_galley(p, Pos2::new(r.left() + 11.0 + 15.0 + 8.0, r.top() + 10.0), g);
    }

    pub(super) fn draw_settings(&mut self, ui: &mut Ui, area: Rect) {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let (left, right, top) = Self::page_head(&p, area, "Settings", self.compact);
        let w = right - left;
        let m = self.settings_metrics(&p, w);

        // -- head tools --
        let save_w = button_width(&p, "Save changes", Some(Icon::Check));
        let save_rect = Rect::from_min_size(Pos2::new(right - save_w, top + 2.0), Vec2::new(save_w, 38.0));
        if button(ui, save_rect, "Save changes", Some(Icon::Check), BtnKind::Primary, true, "save_settings").clicked() {
            self.save_draft(None);
        }
        let reset_w = button_width(&p, "Reset", None);
        let reset_rect = Rect::from_min_size(Pos2::new(save_rect.left() - 8.0 - reset_w, top + 2.0), Vec2::new(reset_w, 38.0));
        if button(ui, reset_rect, "Reset", None, BtnKind::Secondary, true, "reset_settings").clicked() {
            self.draft = Config::default();
            self.dict_input.clear();
            self.draft_dirty = true;
            self.capturing = false;
            self.capture_error = None;
            self.flash("Reset to defaults \u{2014} not saved yet", NoticeKind::Info);
        }
        if !self.compact {
            Self::page_sub(
                &p,
                left,
                top,
                reset_rect.left() - left - 16.0,
                &[
                    ("Everything is stored in ", f_reg(13.0), INK_3),
                    ("grim.toml", f_med(12.5), INK_2),
                    (" next to the app.", f_reg(13.0), INK_3),
                ],
            );
        }
        if self.draft_dirty {
            let font = f_med(12.0);
            let tw = text_width(&p, "Unsaved changes", &font);
            let tx = reset_rect.left() - 12.0 - tw;
            let dot = Pos2::new(tx - 9.0, top + 21.0);
            p.circle_filled(dot, 6.5, alpha(ORANGE, 38));
            p.circle_filled(dot, 3.0, ORANGE);
            text(&p, Pos2::new(tx, top + 21.0), Align2::LEFT_CENTER, "Unsaved changes", font, ORANGE);
        }

        let gy = top + HEAD_H + HEAD_MB;
        let lx = left;
        let rx = if self.compact { left } else { right - m.right_w };
        let x = lx + 18.0;
        let il = m.il;
        let rxi = rx + 18.0;
        let ir = m.ir;
        // In one-column mode the model/audio cards stack under the left column.
        let ry = if self.compact { gy + m.left_total + 14.0 } else { gy };

        // ============== LEFT COLUMN ==============

        // -- Shortcut card --
        let c1 = Rect::from_min_size(Pos2::new(lx, gy), Vec2::new(m.left_w, m.card1_h));
        card(&p, c1, R_CARD);
        Self::draw_set_head(
            &p,
            c1,
            Icon::Keyboard,
            "Shortcut",
            "The key that starts dictation. Works in every app without stealing focus.",
        );
        let mut y = c1.top() + 18.0 + 36.0 + 14.0;
        Self::field_label(&p, x, y, "Trigger");
        y += 17.0 + 7.0;

        let copilot_t = Trigger::parse("copilot").ok();
        let parsed_cur = Trigger::parse(&self.draft.hotkey.trigger).ok();
        let same = |a: Option<Trigger>, b: Option<Trigger>| match (a, b) {
            (Some(a), Some(b)) => {
                a.main_vk == b.main_vk
                    && a.required_mods == b.required_mods
                    && a.ignore_mods == b.ignore_mods
            }
            _ => false,
        };
        let presets: [(&str, &str); 4] = [
            ("Copilot key", "copilot"),
            ("Right Ctrl", "right_ctrl"),
            ("Caps Lock", "capslock"),
            ("F24", "f24"),
        ];
        let mut cx = x;
        let mut any_preset = false;
        for (label, key) in presets {
            let active = same(parsed_cur, Trigger::parse(key).ok());
            if active {
                any_preset = true;
            }
            let cw = chip_width(&p, label, active, false, false);
            let r = Rect::from_min_size(Pos2::new(cx, y), Vec2::new(cw, 28.0));
            if chip(ui, r, label, active, false, None, None, ("trig_chip", key)).clicked() {
                self.capturing = false;
                self.capture_error = None;
                if self.draft.hotkey.trigger != key {
                    self.draft.hotkey.trigger = key.to_string();
                    self.draft_dirty = true;
                }
            }
            cx += cw + 7.0;
        }
        let custom_active = !any_preset || self.capturing;
        let cw = chip_width(&p, "Custom combo\u{2026}", custom_active, false, false);
        let r = Rect::from_min_size(Pos2::new(cx, y), Vec2::new(cw, 28.0));
        if chip(ui, r, "Custom combo\u{2026}", custom_active, false, None, None, "trig_chip_custom").clicked() {
            self.capturing = !self.capturing;
            self.capture_error = None;
        }
        y += 28.0 + 10.0;

        // keys display
        let kr = Rect::from_min_size(Pos2::new(x, y), Vec2::new(il, 40.0));
        p.rect_filled(kr, 10, Color32::from_rgb(0xFC, 0xFC, 0xFB));
        p.rect_stroke(
            kr,
            10,
            Stroke::new(1.0, if self.capturing { LINE_FOCUS } else { LINE }),
            StrokeKind::Inside,
        );
        if self.capturing {
            let (msg, color) = match &self.capture_error {
                Some(e) => (e.clone(), ROSE),
                None => ("Press a key combination\u{2026}  (Esc to cancel)".to_string(), INK_3),
            };
            text(&p, Pos2::new(kr.left() + 10.0, kr.center().y), Align2::LEFT_CENTER, &msg, f_med(12.0), color);
            let pulse = ((self.now * 2.5).sin() * 0.5 + 0.5) as f32;
            p.circle_filled(
                Pos2::new(kr.right() - 18.0, kr.center().y),
                4.5,
                alpha(if self.capture_error.is_some() { ROSE } else { INK_3 }, (110.0 + 120.0 * pulse) as u8),
            );
        } else {
            let (caps, desc, desc_color) = match &parsed_cur {
                Some(t) => (
                    t.keycaps(),
                    describe_trigger(t, copilot_t),
                    INK_3,
                ),
                None => (
                    vec![self.draft.hotkey.trigger.clone()],
                    "Unrecognised trigger \u{2014} pick a preset above".to_string(),
                    ROSE,
                ),
            };
            let mut kx = kr.left() + 10.0;
            for (i, cap) in caps.iter().enumerate() {
                if i > 0 {
                    let plus = text(&p, Pos2::new(kx, kr.center().y), Align2::LEFT_CENTER, "+", f_reg(11.0), INK_4);
                    kx = plus.right() + 6.0;
                }
                let kw = keycap(&p, Pos2::new(kx, kr.center().y - 13.0), cap, 26.0);
                kx += kw + 6.0;
            }
            text(
                &p,
                Pos2::new(kx + 4.0, kr.center().y),
                Align2::LEFT_CENTER,
                &desc,
                f_reg(12.0),
                desc_color,
            );
        }
        y += 40.0 + 12.0;
        Self::draw_note(
            &p,
            Pos2::new(x, y),
            il,
            m.note1_h,
            Icon::Info,
            INK_3,
            SIDE,
            LINE_SOFT,
            &trigger_note_parts(),
        );
        y += m.note1_h + 14.0;

        Self::field_label(&p, x, y, "Mode");
        y += 17.0 + 7.0;
        let mode_sel = if self.draft.hotkey.mode == ActivationMode::Toggle { 1 } else { 0 };
        let (_, mode_click) = segmented(ui, Pos2::new(x, y), &["Push to talk", "Toggle"], mode_sel, "mode_seg");
        if let Some(i) = mode_click {
            let new_mode = if i == 1 { ActivationMode::Toggle } else { ActivationMode::PushToTalk };
            if new_mode != self.draft.hotkey.mode {
                self.draft.hotkey.mode = new_mode;
                self.draft_dirty = true;
            }
        }
        y += 34.0 + 14.0;
        p.line_segment(
            [Pos2::new(x, y + 0.5), Pos2::new(x + il, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 21.0;
        let row = Rect::from_min_size(Pos2::new(x, y), Vec2::new(il, 53.0));
        let rid = Id::unique("opt_autostart");
        let resp = ui.interact(row, rid, Sense::click());
        if resp.hovered() {
            p.rect_filled(row, 10, ROW_HOVER);
        }
        tracked(
            &p,
            Pos2::new(row.left() + 2.0, row.top() + 9.0),
            Align2::LEFT_TOP,
            "Start Grim at Windows sign-in",
            f_med(13.0),
            INK,
            -0.08,
        );
        tracked(
            &p,
            Pos2::new(row.left() + 2.0, row.top() + 28.0),
            Align2::LEFT_TOP,
            AUTOSTART_SUB,
            f_reg(11.5),
            INK_3,
            -0.02,
        );
        let trect = Rect::from_center_size(Pos2::new(row.right() - 2.0 - 17.0, row.center().y), Vec2::new(34.0, 20.0));
        paint_toggle(&ctx, &p, trect, self.draft.autostart, rid.with("tog"));
        if clickable(resp, true).clicked() {
            self.draft.autostart = !self.draft.autostart;
            self.draft_dirty = true;
        }

        // -- Output card --
        let c2 = Rect::from_min_size(Pos2::new(lx, c1.bottom() + 14.0), Vec2::new(m.left_w, m.card2_h));
        card(&p, c2, R_CARD);
        Self::draw_set_head(&p, c2, Icon::Type, "Output", "How the text lands at your cursor.");
        let mut y = c2.top() + 18.0 + 36.0 + 14.0;
        Self::field_label(&p, x, y, "Method");
        y += 17.0 + 7.0;
        let out_sel = if self.draft.output.method == OutputMethod::Type { 1 } else { 0 };
        let (_, out_click) = segmented(
            ui,
            Pos2::new(x, y),
            &["Paste at cursor", "Type keystrokes"],
            out_sel,
            "output_seg",
        );
        if let Some(i) = out_click {
            let new_method = if i == 1 { OutputMethod::Type } else { OutputMethod::Paste };
            if new_method != self.draft.output.method {
                self.draft.output.method = new_method;
                self.draft_dirty = true;
            }
        }
        y += 34.0 + 14.0;
        p.line_segment(
            [Pos2::new(x, y + 0.5), Pos2::new(x + il, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 21.0;
        // restore clipboard row
        let row = Rect::from_min_size(Pos2::new(x, y), Vec2::new(il, 53.0));
        let rid = Id::unique("opt_restore");
        let resp = ui.interact(row, rid, Sense::click());
        if resp.hovered() {
            p.rect_filled(row, 10, ROW_HOVER);
        }
        tracked(
            &p,
            Pos2::new(row.left() + 2.0, row.top() + 9.0),
            Align2::LEFT_TOP,
            "Restore clipboard after paste",
            f_med(13.0),
            INK,
            -0.08,
        );
        tracked(
            &p,
            Pos2::new(row.left() + 2.0, row.top() + 28.0),
            Align2::LEFT_TOP,
            RESTORE_SUB,
            f_reg(11.5),
            INK_3,
            -0.02,
        );
        let trect = Rect::from_center_size(Pos2::new(row.right() - 2.0 - 17.0, row.center().y), Vec2::new(34.0, 20.0));
        paint_toggle(&ctx, &p, trect, self.draft.output.restore_clipboard, rid.with("tog"));
        if clickable(resp, true).clicked() {
            self.draft.output.restore_clipboard = !self.draft.output.restore_clipboard;
            self.draft_dirty = true;
        }

        // -- Language card --
        let c3 = Rect::from_min_size(Pos2::new(lx, c2.bottom() + 14.0), Vec2::new(m.left_w, m.card3_h));
        card(&p, c3, R_CARD);
        Self::draw_set_head(
            &p,
            c3,
            Icon::Globe,
            "Language",
            "Whisper picks the language per clip when set to auto, so you can mix English and Hindi freely.",
        );
        let mut y = c3.top() + 18.0 + 36.0 + 14.0;
        let lang = self.draft.model.language.trim().to_ascii_lowercase();
        let lang_sel = match lang.as_str() {
            "en" => 1,
            "hi" => 2,
            "auto" => 0,
            _ => 99,
        };
        let (_, lang_click) = segmented(ui, Pos2::new(x, y), &["Auto-detect", "English", "\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}"], lang_sel, "lang_seg");
        if let Some(i) = lang_click {
            let code = match i {
                1 => "en",
                2 => "hi",
                _ => "auto",
            };
            if self.draft.model.language != code {
                self.draft.model.language = code.to_string();
                self.draft_dirty = true;
            }
        }
        y += 34.0 + 12.0;
        Self::field_label(&p, x, y, "Custom ISO language code (es, fr, de, pt, ja, zh, ar, ta, bn, ur...)");
        y += 22.0;
        let code_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(96.0, 36.0));
        if text_field(
            ui,
            code_rect,
            &mut self.draft.model.language,
            Id::unique("lang_iso"),
            false,
            "auto / es",
        ) {
            self.draft_dirty = true;
        }
        let mut px = code_rect.right() + 8.0;
        for (code, label) in [("es", "ES"), ("fr", "FR"), ("de", "DE"), ("ja", "JA"), ("zh", "ZH"), ("ar", "AR")] {
            let bw = button_width(&p, label, None).max(34.0);
            if px + bw > x + il {
                break;
            }
            let active_q = self.draft.model.language.eq_ignore_ascii_case(code);
            let kind = if active_q { BtnKind::Primary } else { BtnKind::Secondary };
            if button(ui, Rect::from_min_size(Pos2::new(px, y), Vec2::new(bw, 36.0)), label, None, kind, true, ("qlang", code)).clicked() {
                self.draft.model.language = code.to_string();
                self.draft_dirty = true;
            }
            px += bw + 6.0;
        }
        y += 36.0 + 14.0;
        if draw_toggle_row(
            ui,
            &ctx,
            &p,
            x,
            y,
            il,
            m.hinglish_row_h,
            "opt_hinglish",
            "Romanized Hinglish",
            HINGLISH_SUB,
            self.draft.text.hinglish_latin,
        ) {
            self.draft.text.hinglish_latin = !self.draft.text.hinglish_latin;
            self.draft_dirty = true;
        }
        y += m.hinglish_row_h + 12.0;
        Self::draw_note(
            &p,
            Pos2::new(x, y),
            il,
            m.note2_h,
            Icon::Info,
            ROSE,
            ROSE_NOTE_BG,
            ROSE_NOTE_LINE,
            &hindi_note_parts(),
        );

        // -- Dictionary & Snippets card --
        let c4 = Rect::from_min_size(Pos2::new(lx, c3.bottom() + 14.0), Vec2::new(m.left_w, m.card4_h));
        card(&p, c4, R_CARD);
        Self::draw_set_head(
            &p,
            c4,
            Icon::Type,
            "Dictionary & Snippets",
            "Custom words Whisper should recognize, plus spoken text shortcuts.",
        );
        let mut y = c4.top() + 18.0 + 36.0 + 14.0;
        Self::field_label(&p, x, y, "Personal dictionary (comma-separated)");
        y += 24.0;
        let dict_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(il, 40.0));
        if text_field(
            ui,
            dict_rect,
            &mut self.dict_input,
            Id::unique("dict_field"),
            false,
            "Wispr Flow, AyuGram, Vulkan, ...",
        ) {
            self.draft.text.dictionary = self
                .dict_input
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            self.draft_dirty = true;
        }
        y += 40.0 + 14.0;

        Self::field_label(&p, x, y, "Snippets (spoken trigger -> expanded text)");
        y += 24.0;
        let (next_y, snip_dirty) = draw_pair_editor(
            ui,
            &p,
            x,
            y,
            il,
            &mut self.draft.text.snippets,
            &mut self.snip_trigger,
            &mut self.snip_expansion,
            "my email",
            "you@example.com",
            "snip",
        );
        y = next_y + 14.0;
        Self::field_label(&p, x, y, "Replacements (wrong word -> fixed word)");
        y += 24.0;
        let (next_y, repl_dirty) = draw_pair_editor(
            ui,
            &p,
            x,
            y,
            il,
            &mut self.draft.text.replacements,
            &mut self.repl_wrong,
            &mut self.repl_right,
            "whisper flow",
            "Wispr Flow",
            "repl",
        );
        y = next_y + 14.0;
        Self::field_label(&p, x, y, "Writing styles per app (app or category -> tone)");
        y += 24.0;
        let (_, style_dirty) = draw_pair_editor(
            ui,
            &p,
            x,
            y,
            il,
            &mut self.draft.text.styles,
            &mut self.style_app,
            &mut self.style_rule,
            "Chat / Discord",
            "casual, lowercase",
            "style",
        );
        if snip_dirty || repl_dirty || style_dirty {
            self.draft_dirty = true;
        }

        // ============== RIGHT COLUMN ==============

        // -- Model card --
        let cm = Rect::from_min_size(Pos2::new(rx, ry), Vec2::new(m.right_w, m.card_model_h));
        card(&p, cm, R_CARD);
        Self::draw_set_head(&p, cm, Icon::Layers, "Model", "Multilingual whisper, local or cloud.");
        let mut y = cm.top() + 18.0 + 36.0 + 14.0;
        // engine switch
        Self::field_label(&p, rxi, y, "Engine");
        y += 17.0 + 7.0;
        let eng_sel = match self.draft.model.engine {
            Engine::Local => 0,
            Engine::FastLocal => 1,
            Engine::Cloud => 2,
        };
        let (_, eng_click) = segmented(ui, Pos2::new(rxi, y), &["Local", "Fast", "Cloud"], eng_sel, "engine_seg");
        if let Some(i) = eng_click {
            let e = match i {
                1 => Engine::FastLocal,
                2 => Engine::Cloud,
                _ => Engine::Local,
            };
            if e != self.draft.model.engine {
                self.draft.model.engine = e;
                self.draft_dirty = true;
            }
        }
        y += 34.0 + 14.0;
        let models = lock(&self.shared.models).clone();
        for (i, model) in models.iter().enumerate() {
            let row_h = m.model_rows.get(i).copied().unwrap_or(56.0);
            let row = Rect::from_min_size(Pos2::new(rxi, y), Vec2::new(ir, row_h));
            let active = is_active_model(&self.draft, &model.config_path, &model.path, &self.shared);
            let resp = ui.interact(row, ui.make_persistent_id(("model_opt", &model.display)), Sense::click());
            if active {
                p.rect_filled(row, 10, ROW_HOVER);
                p.rect_stroke(row, 10, Stroke::new(1.0, LINE), StrokeKind::Inside);
            } else if resp.hovered() {
                p.rect_filled(row, 10, alpha(ROW_HOVER, 190));
            }
            // radio
            let rc = Pos2::new(row.left() + 10.0 + 8.0, row.top() + 9.0 + 8.5);
            p.circle_stroke(rc, 7.25, Stroke::new(1.5, if active { INK } else { LINE_FOCUS }));
            if active {
                p.circle_filled(rc, 4.0, INK);
            } else {
                p.circle_filled(rc, 6.25, SHEET);
            }
            // texts
            let tx = row.left() + 10.0 + 16.0 + 11.0;
            let meta = model.size_label();
            let meta_font = f_reg(11.5);
            let mw = text_width(&p, &meta, &meta_font);
            let name_cy = row.top() + 9.0 + 8.5;
            let max_name_w = (row.right() - 10.0 - mw - 8.0 - tx).max(30.0);
            let mut job = egui::text::LayoutJob::single_section(
                model.display.clone(),
                egui::TextFormat {
                    font_id: f_med(13.0),
                    color: INK,
                    extra_letter_spacing: -0.08,
                    ..Default::default()
                },
            );
            job.wrap.max_width = max_name_w;
            job.wrap.max_rows = 1;
            job.wrap.overflow_character = Some('\u{2026}');
            let g = p.layout_job(job);
            p.galley(Pos2::new(tx, name_cy - g.size().y * 0.5), g, INK);
            text(
                &p,
                Pos2::new(row.right() - 10.0, name_cy),
                Align2::RIGHT_CENTER,
                &meta,
                meta_font,
                INK_4,
            );
            let main_w = (ir - 20.0 - 27.0 - mw - 6.0).max(40.0);
            let sub_color = if model.size_bytes == 0 { ROSE } else { INK_3 };
            let sg = layout_paragraph(
                &p,
                main_w,
                Align::Min,
                Some(16.5),
                -0.02,
                &[(&model.subtitle(), f_reg(11.5), sub_color)],
            );
            paint_galley(&p, Pos2::new(tx, row.top() + 9.0 + 17.0 + 1.0), sg);
            if clickable(resp, true).clicked() && !active {
                self.draft.model.path = model.config_path.clone();
                self.draft_dirty = true;
            }
            y += row_h;
        }
        y += 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        // unload when idle
        let row = Rect::from_min_size(Pos2::new(rxi, y), Vec2::new(ir, m.unload_row_h));
        let rid = Id::unique("opt_unload");
        let resp = ui.interact(row, rid, Sense::click());
        if resp.hovered() {
            p.rect_filled(row, 10, ROW_HOVER);
        }
        tracked(
            &p,
            Pos2::new(row.left() + 2.0, row.top() + 9.0),
            Align2::LEFT_TOP,
            "Unload when idle",
            f_med(13.0),
            INK,
            -0.08,
        );
        let sg = layout_paragraph(
            &p,
            ir - 48.0,
            Align::Min,
            Some(16.5),
            -0.02,
            &[(UNLOAD_SUB, f_reg(11.5), INK_3)],
        );
        paint_galley(&p, Pos2::new(row.left() + 2.0, row.top() + 27.0), sg);
        let unload_on = self.draft.model.unload_after_minutes > 0;
        let trect = Rect::from_center_size(Pos2::new(row.right() - 2.0 - 17.0, row.center().y), Vec2::new(34.0, 20.0));
        paint_toggle(&ctx, &p, trect, unload_on, rid.with("tog"));
        if clickable(resp, true).clicked() {
            self.draft.model.unload_after_minutes = if unload_on { 0 } else { 10 };
            self.draft_dirty = true;
        }

        // optional AI text polish (Cloud) toggle
        y += m.unload_row_h + 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        let row = Rect::from_min_size(Pos2::new(rxi, y), Vec2::new(ir, m.ai_row_h));
        let rid = Id::unique("opt_ai_polish");
        let resp = ui.interact(row, rid, Sense::click());
        if resp.hovered() {
            p.rect_filled(row, 10, ROW_HOVER);
        }
        tracked(
            &p,
            Pos2::new(row.left() + 2.0, row.top() + 9.0),
            Align2::LEFT_TOP,
            "AI text polish (Cloud)",
            f_med(13.0),
            INK,
            -0.08,
        );
        let sg = layout_paragraph(
            &p,
            ir - 48.0,
            Align::Min,
            Some(16.5),
            -0.02,
            &[(AI_POLISH_SUB, f_reg(11.5), INK_3)],
        );
        paint_galley(&p, Pos2::new(row.left() + 2.0, row.top() + 27.0), sg);
        let ai_on = self.draft.text.ai_polish;
        let trect = Rect::from_center_size(Pos2::new(row.right() - 2.0 - 17.0, row.center().y), Vec2::new(34.0, 20.0));
        paint_toggle(&ctx, &p, trect, ai_on, rid.with("tog"));
        if clickable(resp, true).clicked() {
            self.draft.text.ai_polish = !ai_on;
            self.draft_dirty = true;
        }

        // fast local / cloud engine / AI polish fields
        if self.draft.model.engine == Engine::FastLocal
            || self.draft.model.engine == Engine::Cloud
            || self.draft.text.ai_polish
        {
            y += m.ai_row_h + 10.0;
            p.line_segment(
                [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
                Stroke::new(1.0, LINE_SOFT),
            );
            y += 11.0;
            let mut field = |y: &mut f32,
                             label: &str,
                             value: &mut String,
                             id: &str,
                             pw: bool,
                             hint: &str|
             -> bool {
                Self::field_label(&p, rxi, *y, label);
                *y += 24.0;
                let r = Rect::from_min_size(Pos2::new(rxi, *y), Vec2::new(ir, 40.0));
                let changed = text_field(ui, r, value, Id::unique(id), pw, hint);
                *y += 40.0 + 14.0;
                changed
            };
            let mut dirty = false;
            if self.draft.model.engine == Engine::FastLocal {
                dirty |= field(
                    &mut y,
                    "Fast CLI (blank = greedy Whisper)",
                    &mut self.draft.model.fast_cmd,
                    "fast_cmd",
                    false,
                    "sherpa-onnx-offline ... {wav}",
                );
            }
            if self.draft.model.engine == Engine::Cloud || self.draft.text.ai_polish {
                dirty |= field(&mut y, "API key", &mut self.draft.cloud.api_key, "cloud_key", true, "gsk_... (Groq) or sk-... (OpenAI)");
            }
            if self.draft.model.engine == Engine::Cloud {
                dirty |= field(&mut y, "Cloud model", &mut self.draft.cloud.model, "cloud_model", false, "whisper-large-v3");
                dirty |= field(&mut y, "Endpoint", &mut self.draft.cloud.url, "cloud_url", false, "https://.../v1/audio/transcriptions");
            }
            if self.draft.text.ai_polish {
                dirty |= field(&mut y, "Chat model", &mut self.draft.cloud.chat_model, "chat_model", false, "llama-3.3-70b-versatile");
                dirty |= field(&mut y, "Chat endpoint", &mut self.draft.cloud.chat_url, "chat_url", false, "https://.../v1/chat/completions");
            }
            if dirty {
                self.draft_dirty = true;
            }
            y += 12.0 - 14.0;
            let note_parts = if self.draft.model.engine == Engine::Cloud || self.draft.text.ai_polish {
                cloud_note_parts()
            } else {
                fast_note_parts()
            };
            let cloud_note_h = 20.0 + para_height(&p, ir - 45.0, &note_parts, 17.6, -0.02);
            Self::draw_note(
                &p,
                Pos2::new(rxi, y),
                ir,
                cloud_note_h,
                Icon::Info,
                ROSE,
                ROSE_NOTE_BG,
                ROSE_NOTE_LINE,
                &note_parts,
            );
        }

        // -- Audio card --
        let ca = Rect::from_min_size(Pos2::new(rx, cm.bottom() + 14.0), Vec2::new(m.right_w, m.card_audio_h));
        card(&p, ca, R_CARD);
        Self::draw_set_head(&p, ca, Icon::Mic, "Audio", "Captured lazily, only while you hold the key.");
        let mut y = ca.top() + 18.0 + 36.0 + 14.0;
        // device selector
        let row = Rect::from_min_size(Pos2::new(rxi, y), Vec2::new(ir, m.device_row_h));
        let resp = ui.interact(row, Id::unique("device_row"), Sense::click());
        p.rect_filled(row, 10, if self.device_menu.is_some() || resp.hovered() { FILL } else { ROW_HOVER });
        p.rect_stroke(row, 10, Stroke::new(1.0, if self.device_menu.is_some() { LINE_STRONG } else { LINE }), StrokeKind::Inside);
        let dev_name = self.draft.audio.device.trim().to_string();
        let (title, sub) = if dev_name.is_empty() {
            (
                "System default microphone".to_string(),
                self.default_device.clone().unwrap_or_else(|| "System default input".into()),
            )
        } else {
            (dev_name.clone(), "Chosen input device".to_string())
        };
        let main_w = ir - 20.0 - 15.0 - 6.0;
        truncated(
            &p,
            Pos2::new(row.left() + 10.0, row.top() + 9.0),
            main_w,
            &title,
            f_med(13.0),
            INK,
            -0.08,
        );
        truncated(
            &p,
            Pos2::new(row.left() + 10.0, row.top() + 27.0),
            main_w,
            &sub,
            f_reg(11.5),
            INK_3,
            -0.02,
        );
        icons::draw(
            &p,
            Icon::ChevDown,
            Pos2::new(row.right() - 10.0 - 7.5, row.center().y),
            15.0,
            INK_3,
            1.7,
        );
        if clickable(resp, true).clicked() {
            self.device_menu = if self.device_menu.is_some() { None } else { Some(row) };
        }
        y += m.device_row_h + 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        if draw_toggle_row(
            ui,
            &ctx,
            &p,
            rxi,
            y,
            ir,
            m.overlay_row_h,
            "opt_overlay",
            "Floating pill & glow",
            OVERLAY_SUB,
            self.draft.overlay,
        ) {
            self.draft.overlay = !self.draft.overlay;
            self.draft_dirty = true;
        }
        y += m.overlay_row_h + 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        if draw_toggle_row(
            ui,
            &ctx,
            &p,
            rxi,
            y,
            ir,
            m.cue_row_h,
            "opt_sound_cue",
            "Start / stop chime",
            SOUND_CUE_SUB,
            self.draft.audio.sound_cue,
        ) {
            self.draft.audio.sound_cue = !self.draft.audio.sound_cue;
            self.draft_dirty = true;
        }
        y += m.cue_row_h + 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        if draw_toggle_row(
            ui,
            &ctx,
            &p,
            rxi,
            y,
            ir,
            m.whisper_row_h,
            "opt_whisper_mode",
            "Whisper mode (quiet voice)",
            WHISPER_SUB,
            self.draft.audio.whisper_mode,
        ) {
            self.draft.audio.whisper_mode = !self.draft.audio.whisper_mode;
            self.draft_dirty = true;
        }
        y += m.whisper_row_h + 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        if draw_toggle_row(
            ui,
            &ctx,
            &p,
            rxi,
            y,
            ir,
            m.denoise_row_h,
            "opt_denoise",
            "Noise suppression (RNNoise)",
            DENOISE_SUB,
            self.draft.audio.denoise,
        ) {
            self.draft.audio.denoise = !self.draft.audio.denoise;
            self.draft_dirty = true;
        }
        y += m.denoise_row_h + 10.0;
        p.line_segment(
            [Pos2::new(rxi, y + 0.5), Pos2::new(rxi + ir, y + 0.5)],
            Stroke::new(1.0, LINE_SOFT),
        );
        y += 11.0;
        // dump wav clips
        let wav_on = !self.draft.audio.wav_dir.trim().is_empty();
        if draw_toggle_row(
            ui,
            &ctx,
            &p,
            rxi,
            y,
            ir,
            m.wav_row_h,
            "opt_wav",
            "Dump WAV clips",
            WAV_SUB,
            wav_on,
        ) {
            if wav_on {
                self.draft.audio.wav_dir.clear();
            } else {
                self.draft.audio.wav_dir = "clips".into();
            }
            self.draft_dirty = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_toggle_row(
    ui: &mut Ui,
    ctx: &egui::Context,
    p: &Painter,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    id: &str,
    title: &str,
    sub: &str,
    on: bool,
) -> bool {
    let row = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
    let rid = Id::unique(id);
    let resp = ui.interact(row, rid, Sense::click());
    if resp.hovered() {
        p.rect_filled(row, 10, ROW_HOVER);
    }
    tracked(
        p,
        Pos2::new(row.left() + 2.0, row.top() + 9.0),
        Align2::LEFT_TOP,
        title,
        f_med(13.0),
        INK,
        -0.08,
    );
    let sg = layout_paragraph(
        p,
        w - 48.0,
        Align::Min,
        Some(16.5),
        -0.02,
        &[(sub, f_reg(11.5), INK_3)],
    );
    paint_galley(p, Pos2::new(row.left() + 2.0, row.top() + 27.0), sg);
    let trect = Rect::from_center_size(
        Pos2::new(row.right() - 2.0 - 17.0, row.center().y),
        Vec2::new(34.0, 20.0),
    );
    paint_toggle(ctx, p, trect, on, rid.with("tog"));
    clickable(resp, true).clicked()
}

fn draw_pair_editor(
    ui: &mut Ui,
    p: &Painter,
    x: f32,
    mut y: f32,
    w: f32,
    pairs: &mut Vec<(String, String)>,
    left_buf: &mut String,
    right_buf: &mut String,
    left_hint: &str,
    right_hint: &str,
    id_prefix: &str,
) -> (f32, bool) {
    let mut changed = false;
    let mut remove_idx: Option<usize> = None;
    for (i, (lhs, rhs)) in pairs.iter().enumerate() {
        let row = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 32.0));
        p.rect_filled(row, 8, ROW_HOVER);
        let del_r = Rect::from_min_size(Pos2::new(row.right() - 28.0, row.top() + 2.0), Vec2::splat(28.0));
        let del_resp = ui.interact(del_r, Id::unique((id_prefix, "del", i)), Sense::click());
        icons::draw(p, Icon::X, del_r.center(), 13.0, if del_resp.hovered() { ROSE } else { INK_3 }, 1.7);
        if clickable(del_resp, true).clicked() {
            remove_idx = Some(i);
        }
        let summary = format!("{lhs}  \u{2192}  {rhs}");
        truncated(
            p,
            Pos2::new(row.left() + 10.0, row.center().y - 8.0),
            (w - 42.0).max(40.0),
            &summary,
            f_reg(12.5),
            INK_2,
            -0.02,
        );
        y += 36.0;
    }
    if let Some(idx) = remove_idx {
        pairs.remove(idx);
        changed = true;
    }
    let add_w = button_width(p, "Add", None);
    let lhs_w = ((w - add_w - 16.0) * 0.38).max(80.0);
    let rhs_w = (w - add_w - 16.0 - lhs_w).max(100.0);
    text_field(
        ui,
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(lhs_w, 38.0)),
        left_buf,
        Id::unique((id_prefix, "lhs")),
        false,
        left_hint,
    );
    text_field(
        ui,
        Rect::from_min_size(Pos2::new(x + lhs_w + 8.0, y), Vec2::new(rhs_w, 38.0)),
        right_buf,
        Id::unique((id_prefix, "rhs")),
        false,
        right_hint,
    );
    let add_rect = Rect::from_min_size(Pos2::new(x + lhs_w + 8.0 + rhs_w + 8.0, y), Vec2::new(add_w, 38.0));
    let can_add = !left_buf.trim().is_empty() && !right_buf.trim().is_empty();
    if button(ui, add_rect, "Add", None, BtnKind::Secondary, can_add, (id_prefix, "add")).clicked() {
        pairs.push((left_buf.trim().to_string(), right_buf.trim().to_string()));
        left_buf.clear();
        right_buf.clear();
        changed = true;
    }
    (y + 38.0, changed)
}
