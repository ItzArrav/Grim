//! Shared list-row rendering (Recent dictations + History) and empty states.

use eframe::egui::{self, Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::history::{self as hist, HistoryEntry};
use super::icons::{self, Icon};
use super::theme::*;
use super::{DashboardApp, RowMenuState};

impl DashboardApp {
    /// One dictation row: icon well, truncated text, meta line (app - duration - language), time,
    /// kebab menu. Clicking the row copies the text to the clipboard.
    pub(super) fn entry_row(
        &mut self,
        ui: &mut Ui,
        p: &Painter,
        rect: Rect,
        idx: usize,
        e: &HistoryEntry,
        scope: &'static str,
    ) {
        let kebab = Rect::from_min_size(
            Pos2::new(rect.right() - 12.0 - 28.0, rect.center().y - 14.0),
            Vec2::splat(28.0),
        );
        let row_hit = Rect::from_min_size(rect.min, Vec2::new(rect.width() - 46.0, rect.height()));
        let row_resp = ui.interact(
            row_hit,
            ui.make_persistent_id((scope, "row", idx)),
            Sense::click(),
        );
        let kebab_resp = ui.interact(
            kebab,
            ui.make_persistent_id((scope, "kebab", idx)),
            Sense::click(),
        );

        if row_resp.hovered() {
            p.rect_filled(rect, 0, ROW_HOVER);
        }
        if kebab_resp.hovered() {
            p.rect_filled(kebab, 7, FILL);
        }

        // circular mic well
        let c = Pos2::new(rect.left() + 16.0 + 17.0, rect.center().y);
        p.circle_filled(c, 17.0, Color32::from_rgb(0xFA, 0xF9, 0xF7));
        p.circle_stroke(c, 16.5, Stroke::new(1.0, LINE));
        icons::draw(p, Icon::Mic, c, 15.0, INK_2, 1.6);

        // right side: relative time
        let now_ms = hist::now_ms();
        let time_font = f_reg(11.5);
        let time_str = hist::fmt_when(e.ts_ms, now_ms);
        let time_rect = text(
            p,
            Pos2::new(kebab.left() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            &time_str,
            time_font,
            INK_4,
        );

        // main text
        let tx = c.x + 17.0 + 12.0;
        let max_tw = (time_rect.left() - 12.0 - tx).max(40.0);
        truncated(
            p,
            Pos2::new(tx, rect.top() + 10.0),
            max_tw,
            &e.text,
            f_med(13.25),
            INK,
            -0.08,
        );

        // meta line
        let meta_y = rect.top() + 35.5;
        let meta_font = f_reg(11.5);
        let sep_color = alpha(INK_4, 170);
        let mut x = tx;
        let app_name = if e.app.is_empty() { "App" } else { &e.app };
        x = text(
            p,
            Pos2::new(x, meta_y),
            Align2::LEFT_CENTER,
            app_name,
            meta_font.clone(),
            INK_4,
        )
        .right()
            + 6.0;
        x = text(
            p,
            Pos2::new(x, meta_y),
            Align2::LEFT_CENTER,
            "\u{b7}",
            meta_font.clone(),
            sep_color,
        )
        .right()
            + 6.0;
        x = text(
            p,
            Pos2::new(x, meta_y),
            Align2::LEFT_CENTER,
            &hist::fmt_clock(e.audio_ms),
            meta_font.clone(),
            INK_4,
        )
        .right()
            + 6.0;
        x = text(
            p,
            Pos2::new(x, meta_y),
            Align2::LEFT_CENTER,
            "\u{b7}",
            meta_font.clone(),
            sep_color,
        )
        .right()
            + 6.0;

        let (lang_name, style) = hist::lang_label(&e.language);
        match style {
            1 => {
                let f = f_semi(11.5);
                let w = text_width(p, lang_name, &f) + 10.0;
                let pill = Rect::from_min_size(Pos2::new(x, meta_y - 8.5), Vec2::new(w, 17.0));
                p.rect_filled(pill, 5, BLUE_BG);
                text(p, pill.center(), Align2::CENTER_CENTER, lang_name, f, BLUE);
            }
            2 => {
                let f = f_semi(11.5);
                let w = text_width(p, lang_name, &f) + 10.0;
                let pill = Rect::from_min_size(Pos2::new(x, meta_y - 8.5), Vec2::new(w, 17.0));
                p.rect_filled(pill, 5, ROSE_BG);
                text(p, pill.center(), Align2::CENTER_CENTER, lang_name, f, ROSE);
            }
            _ => {
                text(
                    p,
                    Pos2::new(x + 2.0, meta_y),
                    Align2::LEFT_CENTER,
                    lang_name,
                    f_med(11.5),
                    INK_3,
                );
            }
        }

        // kebab glyph
        icons::draw(
            p,
            Icon::Kebab,
            kebab.center(),
            15.0,
            if kebab_resp.hovered() { INK_2 } else { INK_4 },
            1.6,
        );

        if kebab_resp.clicked() {
            let already = self
                .row_menu
                .as_ref()
                .map(|m| m.idx == idx && m.anchor == kebab)
                .unwrap_or(false);
            self.row_menu = if already {
                None
            } else {
                Some(RowMenuState { idx, anchor: kebab })
            };
        } else if row_resp.clicked() {
            self.copy_text(&e.text);
        }
        let _ = clickable(row_resp, true);
        let _ = hint(clickable(kebab_resp, true), "More");
    }

    /// Centered empty state block inside `rect` (no icon when `title_only`).
    pub(super) fn empty_block(p: &Painter, rect: Rect, title: &str, sub: &str, title_only: bool) {
        let cx = rect.center().x;
        let mut y = rect.center().y;
        if !title_only {
            let cy = y - 44.0;
            p.circle_filled(Pos2::new(cx, cy), 22.0, FILL);
            icons::draw(p, Icon::Mic, Pos2::new(cx, cy), 18.0, INK_3, 1.7);
            y += 2.0;
        }
        if title_only {
            text(p, Pos2::new(cx, rect.center().y), Align2::CENTER_CENTER, title, f_reg(13.0), INK_3);
        } else {
            text(
                p,
                Pos2::new(cx, y - 2.0),
                Align2::CENTER_CENTER,
                title,
                f_semi(13.5),
                INK_2,
            );
            if !sub.is_empty() {
                let g = layout_paragraph(
                    p,
                    (rect.width() - 80.0).min(420.0),
                    egui::Align::Center,
                    Some(18.5),
                    -0.03,
                    &[(sub, f_reg(12.5), INK_3)],
                );
                let top = y + 20.0;
                // halign Center means the galley origin is the centre point.
                paint_galley(p, Pos2::new(cx, top), g);
            }
        }
    }

}
