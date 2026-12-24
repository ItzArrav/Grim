//! Dictation view: hero console (hotkey hint, waveform pill, last dictation, language chips),
//! stat cards, and the recent dictations list. On narrow windows the stats move under the hero
//! as a row and the header drops its secondary button.

use eframe::egui::{Align, Align2, Color32, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::config::{ActivationMode, OutputMethod};
use crate::history as hist;
use crate::hotkey::Trigger;
use crate::state::{lock, AppCommand, Phase};
use super::icons::{self, Icon};
use super::theme::*;
use super::{
    count_today, DashboardApp, View, GAP, HEAD_H, HEAD_MB, HERO_H, LIST_HEAD_H, PAD_TOP, ROW_H,
    STATS_W,
};

const STAT_ROW_H: f32 = 96.0;
const HERO_H_COMPACT: f32 = 330.0;

struct StatCard {
    label: &'static str,
    value: String,
    delta: Option<(bool, bool, String)>,
    sub: String,
}

impl DashboardApp {
    fn hero_height(&self) -> f32 {
        if self.compact {
            HERO_H_COMPACT
        } else {
            HERO_H
        }
    }

    pub(super) fn dictation_height(&self) -> f32 {
        let n = self.recent_filter.len().min(4);
        let list_h = LIST_HEAD_H + if n == 0 { 76.0 } else { n as f32 * ROW_H };
        let stats_h = if self.compact { GAP + STAT_ROW_H } else { 0.0 };
        PAD_TOP + HEAD_H + HEAD_MB + self.hero_height() + stats_h + GAP + list_h + 28.0
    }

    pub(super) fn draw_dictation(&mut self, ui: &mut Ui, area: Rect) {
        let p = ui.painter().clone();
        let compact = self.compact;
        let (left, right, top) = Self::page_head(&p, area, "Dictation", compact);
        let w = right - left;
        let phase = lock(&self.shared.phase).clone();
        let recording = phase.is_recording();

        // -- head tools (right -> left): Start/Stop - [Shortcut settings] - Search --
        let meeting = phase.is_meeting();
        let (start_label, start_icon) = if meeting {
            ("Stop meeting", Icon::Stop)
        } else if recording {
            ("Stop dictation", Icon::Stop)
        } else {
            ("Start dictation", Icon::Mic)
        };
        let bw = button_width(&p, start_label, Some(start_icon));
        let start_rect = Rect::from_min_size(Pos2::new(right - bw, top + 2.0), Vec2::new(bw, 38.0));
        if button(
            ui,
            start_rect,
            start_label,
            Some(start_icon),
            if recording { BtnKind::Danger } else { BtnKind::Primary },
            true,
            "start_btn",
        )
        .clicked()
        {
            let cmd = if meeting {
                AppCommand::ToggleMeeting
            } else {
                AppCommand::Toggle
            };
            let _ = self.shared.app_tx.send(cmd);
        }
        let mut search_right = start_rect.left() - 8.0;
        if !compact {
            let sec_label = "Shortcut settings";
            let sw = button_width(&p, sec_label, Some(Icon::Keyboard));
            let sec_rect =
                Rect::from_min_size(Pos2::new(search_right - sw, top + 2.0), Vec2::new(sw, 38.0));
            if button(
                ui,
                sec_rect,
                sec_label,
                Some(Icon::Keyboard),
                BtnKind::Secondary,
                true,
                "shortcut_settings_btn",
            )
            .clicked()
            {
                self.goto(View::Settings);
            }
            search_right = sec_rect.left() - 8.0;
        }
        let search_w = if compact { 180.0 } else { 236.0 };
        let search_rect = Rect::from_min_size(
            Pos2::new(search_right - search_w, top + 2.0),
            Vec2::new(search_w, 38.0),
        );
        search_box(
            ui,
            search_rect,
            &mut self.search_dictation,
            if compact { "Search" } else { "Search dictations" },
            Id::unique("search_dictation"),
        );
        if !compact {
            Self::page_sub(
                &p,
                left,
                top,
                search_rect.left() - left - 16.0,
                &[(
                    "Speak anywhere \u{2014} English or Hindi. Grim types it into the app you're in.",
                    f_reg(13.0),
                    INK_3,
                )],
            );
        }

        // -- hero card --
        let hero_h = self.hero_height();
        let gy = top + HEAD_H + HEAD_MB;
        let hero_w = if compact { w } else { w - STATS_W - GAP };
        let hero = Rect::from_min_size(Pos2::new(left, gy), Vec2::new(hero_w, hero_h));
        card(&p, hero, R_CARD);

        let cx = hero.center().x;
        // hint + sub + pill + label + two quote lines + gap + chips
        let total_h = 26.0 + 8.0 + 18.0 + 22.0 + 58.0 + 20.0 + 18.0 + 42.0 + 30.0 + 28.0;
        let htop = gy + 20.0 + ((hero_h - 40.0 - total_h) * 0.5).max(0.0);
        let hint_cy = htop + 13.0;
        let sub_cy = htop + 26.0 + 8.0 + 9.0;
        let pill_cy = htop + 26.0 + 8.0 + 18.0 + 22.0 + 29.0;
        let quote_top = htop + 26.0 + 8.0 + 18.0 + 22.0 + 58.0 + 20.0;
        let body_top = quote_top + 18.0;
        let chips_cy = quote_top + 18.0 + 42.0 + 30.0;

        // hotkey hint: Hold [Shift] [Win] [F23] to dictate
        let parsed = Trigger::parse(&self.draft.hotkey.trigger).ok();
        let caps: Vec<String> = match &parsed {
            Some(t) => t.keycaps(),
            None => vec![self.draft.hotkey.trigger.clone()],
        };
        let toggle_mode = self.draft.hotkey.mode == ActivationMode::Toggle;
        let lead = if toggle_mode { "Press" } else { "Hold" };
        let tail = if toggle_mode { "to start & stop" } else { "to dictate" };
        let hint_font = f_semi(15.0);
        let lw = text_width(&p, lead, &hint_font);
        let tw = text_width(&p, tail, &hint_font);
        let cap_ws: Vec<f32> = caps
            .iter()
            .map(|c| (text_width(&p, c, &f_semi(12.0)) + 16.0).max(26.0))
            .collect();
        let gap = 7.0;
        let total = lw + gap + cap_ws.iter().map(|x| x + gap).sum::<f32>() + tw;
        let mut x = cx - total * 0.5;
        tracked(&p, Pos2::new(x, hint_cy), Align2::LEFT_CENTER, lead, hint_font.clone(), INK, -0.18);
        x += lw + gap;
        for (c, cw) in caps.iter().zip(&cap_ws) {
            keycap(&p, Pos2::new(x, hint_cy - 13.0), c, 26.0);
            x += cw + gap;
        }
        tracked(&p, Pos2::new(x, hint_cy), Align2::LEFT_CENTER, tail, hint_font, INK, -0.18);

        // hero sub line
        let is_copilot = parsed
            .as_ref()
            .zip(Trigger::parse("copilot").ok())
            .map(|(a, b)| {
                a.main_vk == b.main_vk
                    && a.required_mods == b.required_mods
                    && a.ignore_mods == b.ignore_mods
            })
            .unwrap_or(false);
        if is_copilot {
            rich_line(
                &p,
                Pos2::new(cx, sub_cy),
                Align2::CENTER_CENTER,
                -0.03,
                &[
                    ("The Copilot key \u{2014} ", f_reg(12.5), INK_3),
                    ("or any key you like", f_med(12.5), INK_2),
                    (" in Shortcut settings. Nothing leaves this machine.", f_reg(12.5), INK_3),
                ],
            );
        } else {
            let combo = caps.join(" + ");
            rich_line(
                &p,
                Pos2::new(cx, sub_cy),
                Align2::CENTER_CENTER,
                -0.03,
                &[
                    ("Trigger: ", f_reg(12.5), INK_3),
                    (&combo, f_med(12.5), INK_2),
                    (" \u{2014} ", f_reg(12.5), INK_3),
                    (
                        if toggle_mode {
                            "press once to start, again to stop."
                        } else {
                            "hold it while you speak."
                        },
                        f_reg(12.5),
                        INK_3,
                    ),
                ],
            );
        }

        // waveform pill
        let pill = Rect::from_center_size(Pos2::new(cx, pill_cy), Vec2::new(298.0, 58.0));
        let pill_hover = ui
            .ctx()
            .pointer_hover_pos()
            .map(|q| pill.contains(q))
            .unwrap_or(false);
        pop_shadow(&p, pill, 29);
        p.rect_filled(pill, 29, SHEET);
        let border = if recording {
            PILL_REC_LINE
        } else if pill_hover {
            LINE_STRONG
        } else {
            LINE
        };
        p.rect_stroke(pill, 29, Stroke::new(1.0, border), StrokeKind::Inside);

        // cancel button (left, dark circle)
        let cc = Pos2::new(pill.left() + 9.0 + 19.0, pill.center().y);
        let cancel_rect = Rect::from_center_size(cc, Vec2::splat(38.0));
        let cresp = ui.interact(cancel_rect, Id::unique("pill_cancel"), Sense::click());
        let c_hover = cresp.hovered() && recording;
        p.circle_filled(cc, 19.0, if c_hover { INK_HOVER } else { INK });
        icons::draw(&p, Icon::X, cc, 15.0, Color32::WHITE, 1.7);
        let cresp = hint(clickable(cresp, recording), "Cancel (Esc)");
        if cresp.clicked() {
            let _ = self.shared.app_tx.send(AppCommand::Cancel);
        }

        // bars
        let bars_left = pill.left() + 61.0;
        let n = self.bars.len() as f32;
        let bw = 3.0;
        let bgap = 3.0;
        let total_bars = n * bw + (n - 1.0) * bgap;
        let bx0 = bars_left + (176.0 - total_bars) * 0.5;
        for (i, &h) in self.bars.iter().enumerate() {
            let bx = bx0 + i as f32 * (bw + bgap) + bw * 0.5;
            let r = Rect::from_center_size(Pos2::new(bx, pill.center().y), Vec2::new(bw, h.max(4.0)));
            p.rect_filled(r, 1.5, if recording { BAR_DARK } else { alpha(BAR_DARK, 235) });
        }

        // start/stop button (right)
        let rc = Pos2::new(pill.right() - 9.0 - 19.0, pill.center().y);
        let rrect = Rect::from_center_size(rc, Vec2::splat(38.0));
        let rresp = ui.interact(rrect, Id::unique("pill_stop"), Sense::click());
        if recording {
            let r_hover = rresp.hovered();
            p.circle_filled(rc, 19.0, if r_hover { INK_HOVER } else { INK });
            icons::draw(&p, Icon::Stop, rc, 15.0, Color32::WHITE, 1.7);
        } else {
            p.circle_filled(rc, 19.0, FILL);
            p.circle_stroke(rc, 18.5, Stroke::new(1.0, LINE));
            icons::draw(&p, Icon::ArrowUp, rc, 15.0, alpha(INK_2, 120), 1.7);
        }
        let rresp = hint(
            clickable(rresp, recording),
            if recording {
                "Stop and transcribe"
            } else {
                "Start dictation"
            },
        );
        if rresp.clicked() {
            let cmd = if meeting {
                AppCommand::ToggleMeeting
            } else {
                AppCommand::Toggle
            };
            let _ = self.shared.app_tx.send(cmd);
        }

        // quote block
        let lang = self.draft.model.language.trim().to_ascii_lowercase();
        let label = match &phase {
            Phase::Idle => "Last dictation".to_string(),
            Phase::Recording { .. } => match lang.as_str() {
                "en" => "Listening - English".to_string(),
                "hi" => "Listening - \u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}".to_string(),
                _ => "Listening - English + \u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}".to_string(),
            },
            Phase::Meeting { .. } => "Meeting notetaker (saving locally)".to_string(),
            Phase::Transcribing { queued } if *queued > 1 => format!("Transcribing {queued} clips"),
            Phase::Transcribing { .. } => "Transcribing".to_string(),
        };
        tracked(
            &p,
            Pos2::new(cx, quote_top + 7.0),
            Align2::CENTER_CENTER,
            &label,
            f_med(11.5),
            INK_4,
             0.0,
        );
        match &phase {
            Phase::Idle => {
                let latest = self.entry(0);
                let (body, color, font) = match latest {
                    Some(e) => {
                        let mut text = e.text.clone();
                        if text.chars().count() > 150 {
                            text = text.chars().take(149).collect::<String>() + "\u{2026}";
                        }
                        (format!("\u{201c}{text}\u{201d}"), QUOTE, f_reg(13.5))
                    }
                    None => (
                        "Nothing yet \u{2014} hold your hotkey and say something.".to_string(),
                        INK_3,
                        f_reg(13.5),
                    ),
                };
                // At most two lines, so a long dictation never runs into the chips below.
                let g = layout_paragraph_rows(
                    &p,
                    560.0f32.min(hero_w - 40.0),
                    Align::Center,
                    Some(21.0),
                    -0.05,
                    2,
                    &[(&body, font, color)],
                );
                // Centred layout: the galley origin is its centre, so paint at cx.
                paint_galley(&p, Pos2::new(cx, body_top), g);
            }
            Phase::Recording { started } => {
                let elapsed = started.elapsed();
                let text_str = format!("Listening\u{2026}  {}", hist::fmt_clock(elapsed.as_millis() as u64));
                let font = f_med(13.5);
                let tw = text_width(&p, &text_str, &font);
                let x0 = cx - tw * 0.5;
                tracked(
                    &p,
                    Pos2::new(x0, body_top + 10.0),
                    Align2::LEFT_CENTER,
                    &text_str,
                    font,
                    INK,
                    -0.05,
                );
                if (self.now * 1.0).fract() < 0.55 {
                    let caret = Rect::from_min_size(
                        Pos2::new(x0 + tw + 3.0, body_top + 10.0 - 7.5),
                        Vec2::new(1.5, 15.0),
                    );
                    p.rect_filled(caret, 1, INK);
                }
            }
            Phase::Meeting { started, words } => {
                let elapsed = started.elapsed();
                let text_str = format!(
                    "Meeting\u{2026}  {} \u{b7} {} words",
                    hist::fmt_clock(elapsed.as_millis() as u64),
                    words
                );
                let font = f_med(13.5);
                let tw = text_width(&p, &text_str, &font);
                let x0 = cx - tw * 0.5;
                tracked(
                    &p,
                    Pos2::new(x0, body_top + 10.0),
                    Align2::LEFT_CENTER,
                    &text_str,
                    font,
                    INK,
                    -0.05,
                );
                if (self.now * 1.0).fract() < 0.55 {
                    let caret = Rect::from_min_size(
                        Pos2::new(x0 + tw + 3.0, body_top + 10.0 - 7.5),
                        Vec2::new(1.5, 15.0),
                    );
                    p.rect_filled(caret, 1, INK);
                }
            }
            Phase::Transcribing { .. } => {
                tracked(
                    &p,
                    Pos2::new(cx, body_top + 10.0),
                    Align2::CENTER_CENTER,
                    "Turning your voice into text\u{2026}",
                    f_med(13.5),
                    INK,
                    -0.05,
                );
            }
        }

        // chips row: Language [Auto-detect] [English] [] | [-> Paste at cursor v]
        let out_label = match self.draft.output.method {
            OutputMethod::Paste => "Paste at cursor",
            OutputMethod::Type => "Type at cursor",
        };
        let langs = [("Auto-detect", "auto"), ("English", "en"), ("\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}", "hi")];
        let label_font = f_reg(12.0);
        let label_w = text_width(&p, "Language", &label_font);
        let chip_gap = 7.0;
        let lang_ws: Vec<f32> = langs
            .iter()
            .map(|(l, code)| chip_width(&p, l, lang == *code, false, false))
            .collect();
        let out_w = chip_width(&p, out_label, true, true, true);
        let chips_total = label_w
            + chip_gap
            + lang_ws.iter().map(|x| x + chip_gap).sum::<f32>()
            + 4.0
            + 1.0
            + 4.0
            + chip_gap
            + out_w;
        let mut x = cx - chips_total * 0.5;
        text(
            &p,
            Pos2::new(x, chips_cy),
            Align2::LEFT_CENTER,
            "Language",
            label_font,
            INK_3,
        );
        x += label_w + chip_gap;
        for (i, (label_s, code)) in langs.iter().enumerate() {
            let cw = lang_ws[i];
            let r = Rect::from_min_size(Pos2::new(x, chips_cy - 14.0), Vec2::new(cw, 28.0));
            let resp = chip(
                ui,
                r,
                label_s,
                lang == *code,
                false,
                None,
                None,
                ("lang_chip", *code),
            );
            if resp.clicked() && lang != *code {
                self.draft.model.language = (*code).to_string();
                let notice = match *code {
                    "en" => "Language: English",
                    "hi" => "Language: \u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}",
                    _ => "Language: Auto-detect",
                };
                self.save_draft(Some(notice.into()));
            }
            x += cw + chip_gap;
        }
        // vertical divider
        p.rect_filled(
            Rect::from_center_size(Pos2::new(x + 4.0, chips_cy), Vec2::new(1.0, 18.0)),
            0,
            LINE,
        );
        x += 4.0 + 1.0 + 4.0 + chip_gap;
        let out_rect = Rect::from_min_size(Pos2::new(x, chips_cy - 14.0), Vec2::new(out_w, 28.0));
        let hovered_out = self.output_menu.is_some();
        let resp = chip(
            ui,
            out_rect,
            out_label,
            hovered_out,
            true,
            Some(Icon::ArrowRight),
            Some(Icon::ChevDown),
            "output_chip",
        );
        if resp.clicked() {
            self.output_menu = if hovered_out { None } else { Some(out_rect) };
        }
        let _ = hint(resp, "Output method");

        // -- stats --
        let stats = lock(&self.shared.history).stats.clone();
        let avg_sub = if self.model_name.is_empty() {
            "per clip".to_string()
        } else {
            format!("per clip \u{b7} {}", self.model_name)
        };
        let cards = [
            StatCard {
                label: "Words dictated",
                value: hist::fmt_thousands(stats.words_week),
                delta: stats
                    .words_delta_pct
                    .filter(|d| *d != 0)
                    .map(|d| (d > 0, d > 0, format!("{}%", d.abs()))),
                sub: "this week".to_string(),
            },
            StatCard {
                label: "Time saved",
                value: hist::fmt_duration_secs(stats.saved_secs_week),
                delta: stats
                    .saved_delta_pct
                    .filter(|d| *d != 0)
                    .map(|d| (d > 0, d > 0, format!("{}%", d.abs()))),
                sub: "vs. typing".to_string(),
            },
            StatCard {
                label: "Average response",
                value: stats
                    .avg_secs_30d
                    .map(hist::fmt_secs)
                    .unwrap_or_else(|| "\u{2014}".to_string()),
                delta: stats
                    .avg_delta_secs
                    .filter(|d| d.abs() >= 0.05)
                    .map(|d| (d > 0.0, d <= 0.0, format!("{:.1} s", d.abs()))),
                sub: avg_sub,
            },
        ];

        let mut list_y = gy + hero_h + GAP;
        if compact {
            let cw = (w - 2.0 * GAP) / 3.0;
            for (i, c) in cards.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(left + i as f32 * (cw + GAP), gy + hero_h + GAP),
                    Vec2::new(cw, STAT_ROW_H),
                );
                self.draw_stat(&p, r, c, true);
            }
            list_y += STAT_ROW_H + GAP;
        } else {
            let sx = right - STATS_W;
            let sh = (HERO_H - 2.0 * GAP) / 3.0;
            for (i, c) in cards.iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new(sx, gy + i as f32 * (sh + GAP)),
                    Vec2::new(STATS_W, sh),
                );
                self.draw_stat(&p, r, c, false);
            }
        }

        // -- recent dictations card --
        let today = {
            let h = lock(&self.shared.history);
            count_today(&h.entries, hist::now_ms())
        };
        let shown = self.recent_filter.len().min(4);
        let list_h = LIST_HEAD_H + if shown == 0 { 76.0 } else { shown as f32 * ROW_H };
        let list_rect = Rect::from_min_size(Pos2::new(left, list_y), Vec2::new(w, list_h));
        card(&p, list_rect, R_CARD);

        // header
        let head_cy = list_y + 23.0;
        let title = tracked(
            &p,
            Pos2::new(left + 18.0, head_cy),
            Align2::LEFT_CENTER,
            "Recent dictations",
            f_semi(14.0),
            INK,
            -0.17,
        );
        // Quiet meta text instead of a count pill.
        text(
            &p,
            Pos2::new(title.right() + 8.0, head_cy),
            Align2::LEFT_CENTER,
            &format!("{today} today"),
            f_reg(12.0),
            INK_4,
        );

        // "View all >"
        let va_font = f_semi(12.0);
        let va_tw = text_width(&p, "View all", &va_font);
        let va_w = va_tw + 4.0 + 13.0 + 12.0;
        let va_rect = Rect::from_min_size(Pos2::new(right - 10.0 - va_w, head_cy - 13.0), Vec2::new(va_w, 26.0));
        let va_resp = ui.interact(va_rect, Id::unique("view_all_btn"), Sense::click());
        if va_resp.hovered() {
            p.rect_filled(va_rect, 7, FILL);
        }
        let va_color = if va_resp.hovered() { INK } else { INK_2 };
        tracked(
            &p,
            Pos2::new(va_rect.left() + 6.0, head_cy),
            Align2::LEFT_CENTER,
            "View all",
            va_font,
            va_color,
            0.0,
        );
        icons::draw(
            &p,
            Icon::ChevRight,
            Pos2::new(va_rect.left() + 6.0 + va_tw + 4.0 + 6.5, head_cy),
            13.0,
            va_color,
            1.7,
        );
        if clickable(va_resp, true).clicked() {
            self.goto(View::History);
        }

        // rows / empty
        let rows_y = list_y + LIST_HEAD_H;
        if shown == 0 {
            p.line_segment(
                [Pos2::new(left + 1.0, rows_y + 0.5), Pos2::new(right - 1.0, rows_y + 0.5)],
                Stroke::new(1.0, LINE_SOFT),
            );
            let empty_rect = Rect::from_min_size(Pos2::new(left, rows_y), Vec2::new(w, 76.0));
            if self.search_dictation.trim().is_empty() {
                Self::empty_block(
                    &p,
                    empty_rect,
                    "No dictations yet \u{2014} hold your hotkey and start speaking.",
                    "",
                    true,
                );
            } else {
                Self::empty_block(&p, empty_rect, "No dictations match your search.", "", true);
            }
        } else {
            for k in 0..shown {
                let idx = self.recent_filter[k];
                let row_rect = Rect::from_min_size(
                    Pos2::new(left, rows_y + k as f32 * ROW_H),
                    Vec2::new(w, ROW_H),
                );
                p.line_segment(
                    [
                        Pos2::new(row_rect.left() + 1.0, row_rect.top() + 0.5),
                        Pos2::new(row_rect.right() - 1.0, row_rect.top() + 0.5),
                    ],
                    Stroke::new(1.0, LINE_SOFT),
                );
                if let Some(e) = self.entry(idx) {
                    self.entry_row(ui, &p, row_rect, idx, &e, "recent");
                }
            }
        }
    }

    /// One stat card. `row` = narrow horizontal layout (value, delta, sub on one line).
    fn draw_stat(&self, p: &Painter, r: Rect, c: &StatCard, row: bool) {
        card(p, r, R_CARD);
        // Stat cards are numbers: a label, the figure, its change. No icon well.
        tracked(
            p,
            Pos2::new(r.left() + 16.0, r.top() + 15.0 + 14.0),
            Align2::LEFT_CENTER,
            c.label,
            f_med(12.5),
            INK_2,
            0.0,
        );

        let value_font = f_disp(if row { 21.0 } else { 25.0 });
        let vrect = tracked(
            p,
            Pos2::new(r.left() + 16.0, r.bottom() - 14.0),
            Align2::LEFT_BOTTOM,
            &c.value,
            value_font,
            INK,
            -0.75,
        );
        if let Some((up, good, txt)) = &c.delta {
            let (bg, fg) = if *good { (GREEN_BG, GREEN) } else { (RED_SOFT, RED_DARK) };
            let dfont = f_semi(11.0);
            let dtw = text_width(p, txt, &dfont);
            let pw = 7.0 + 13.0 + 2.0 + dtw + 7.0;
            let dr = Rect::from_min_size(
                Pos2::new(vrect.right() + 8.0, vrect.bottom() - 22.0),
                Vec2::new(pw, 20.0),
            );
            p.rect_filled(dr, 10, bg);
            let arrow = if *up { Icon::ArrowUp } else { Icon::ArrowDown };
            icons::draw(p, arrow, Pos2::new(dr.left() + 7.0 + 6.5, dr.center().y), 13.0, fg, 2.2);
            tracked(
                p,
                Pos2::new(dr.left() + 7.0 + 13.0 + 2.0, dr.center().y),
                Align2::LEFT_CENTER,
                txt,
                dfont,
                fg,
                0.0,
            );
        }
        text(
            p,
            Pos2::new(r.right() - 16.0, vrect.bottom() - 8.0),
            Align2::RIGHT_CENTER,
            &c.sub,
            f_reg(11.5),
            INK_4,
        );
    }
}
