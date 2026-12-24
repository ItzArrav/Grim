//! History view: every dictation grouped by day, searchable (Ctrl K), click to copy,
//! kebab -> copy / delete, double-confirm clear. Only visible rows are laid out.

use eframe::egui::{Align2, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::state::{lock, NoticeKind};
use super::icons::{self, Icon};
use super::theme::*;
use super::{DashboardApp, HistItem, HEAD_H, HEAD_MB, PAD_TOP, ROW_H};

impl DashboardApp {
    pub(super) fn history_height(&self) -> f32 {
        let items_h: f32 = self
            .history_items
            .iter()
            .map(|it| match it {
                HistItem::Day(_) => 36.0,
                HistItem::Row(_) => ROW_H,
            })
            .sum();
        let body = if self.history_items.is_empty() {
            let no_entries = lock(&self.shared.history).entries.is_empty();
            if no_entries && self.search_history.trim().is_empty() {
                280.0
            } else {
                140.0
            }
        } else {
            items_h
        };
        PAD_TOP + HEAD_H + HEAD_MB + body + 28.0
    }

    pub(super) fn draw_history(&mut self, ui: &mut Ui, area: Rect) {
        let p = ui.painter().clone();
        let heading = if self.picker_target.is_some() {
            "Paste Last"
        } else {
            "History"
        };
        let (left, right, top) = Self::page_head(&p, area, heading, self.compact);
        let w = right - left;

        // tools: search + clear (search left, action at the right edge, like the mock)
        let has_entries = !lock(&self.shared.history).entries.is_empty();
        let armed = self.clear_armed_until > self.now && has_entries;
        let (label, kind) = if armed {
            ("Click again to clear", BtnKind::Danger)
        } else {
            ("Clear history", BtnKind::Secondary)
        };
        let cw = button_width(&p, label, Some(Icon::X));
        let clear_rect = Rect::from_min_size(Pos2::new(right - cw, top + 2.0), Vec2::new(cw, 38.0));
        let search_rect = Rect::from_min_size(
            Pos2::new(clear_rect.left() - 8.0 - 236.0, top + 2.0),
            Vec2::new(236.0, 38.0),
        );
        search_box(
            ui,
            search_rect,
            &mut self.search_history,
            "Search history",
            Id::unique("search_history"),
        );
        let sub_text = if self.picker_target.is_some() {
            "Press 1-9, Enter, or click a row to paste into the previous window (Esc cancels)."
        } else {
            "Every dictation stays on this machine. Search it, replay it, copy it."
        };
        if !self.compact {
            Self::page_sub(
                &p,
                left,
                top,
                search_rect.left() - left - 16.0,
                &[(sub_text, f_reg(13.0), INK_3)],
            );
        }
        if button(ui, clear_rect, label, Some(Icon::X), kind, has_entries, "clear_history_btn").clicked()
        {
            if armed {
                lock(&self.shared.history).clear(&self.shared.history_path);
                self.clear_armed_until = 0.0;
                self.row_menu = None;
                self.flash("History cleared", NoticeKind::Info);
            } else if has_entries {
                self.clear_armed_until = self.now + 3.0;
                self.flash("Click again to clear all history", NoticeKind::Info);
            }
        }

        let gy = top + HEAD_H + HEAD_MB;
        let items_h: f32 = self
            .history_items
            .iter()
            .map(|it| match it {
                HistItem::Day(_) => 36.0,
                HistItem::Row(_) => ROW_H,
            })
            .sum();
        let no_entries = lock(&self.shared.history).entries.is_empty();
        let body_h = if self.history_items.is_empty() {
            if no_entries && self.search_history.trim().is_empty() {
                280.0
            } else {
                140.0
            }
        } else {
            items_h
        };
        let card_rect = Rect::from_min_size(Pos2::new(left, gy), Vec2::new(w, body_h));
        card(&p, card_rect, R_CARD);

        if self.history_items.is_empty() {
            if no_entries && self.search_history.trim().is_empty() {
                // little clock medallion + copy
                let cx = card_rect.center().x;
                let cy = card_rect.center().y - 58.0;
                p.circle_filled(Pos2::new(cx, cy), 24.0, FILL);
                icons::draw(&p, Icon::Clock, Pos2::new(cx, cy), 20.0, INK_3, 1.7);
                text(
                    &p,
                    Pos2::new(cx, cy + 44.0),
                    Align2::CENTER_CENTER,
                    "No dictations yet",
                    f_semi(14.0),
                    INK_2,
                );
                let g = layout_paragraph(
                    &p,
                    430.0,
                    eframe::egui::Align::Center,
                    Some(19.0),
                    -0.03,
                    &[(
                        "Hold your hotkey anywhere and speak. Your dictations show up here \u{2014} stored only on this machine.",
                        f_reg(12.5),
                        INK_3,
                    )],
                );
                paint_galley(&p, Pos2::new(cx - g.size().x * 0.5, cy + 64.0), g);
            } else {
                Self::empty_block(
                    &p,
                    card_rect,
                    "No dictations match your search.",
                    "",
                    true,
                );
            }
            return;
        }

        // visible rows only
        let clip = ui.clip_rect();
        let mut y = gy;
        for (i, item) in self.history_items.clone().iter().enumerate() {
            match item {
                HistItem::Day(label) => {
                    if y + 36.0 >= clip.top() - 60.0 && y <= clip.bottom() + 60.0 {
                        if i > 0 {
                            p.line_segment(
                                [
                                    Pos2::new(card_rect.left() + 1.0, y + 0.5),
                                    Pos2::new(card_rect.right() - 1.0, y + 0.5),
                                ],
                                Stroke::new(1.0, LINE_SOFT),
                            );
                        }
                        let pad_top = if i == 0 { 14.0 } else { 16.0 };
                        tracked(
                            &p,
                            Pos2::new(left + 18.0, y + pad_top),
                            Align2::LEFT_TOP,
                            label,
                            f_semi(11.5),
                            INK_3,
                            0.06,
                        );
                    }
                    y += 36.0;
                }
                HistItem::Row(idx) => {
                    if y + ROW_H >= clip.top() - 60.0 && y <= clip.bottom() + 60.0 {
                        let row_rect = Rect::from_min_size(Pos2::new(left, y), Vec2::new(w, ROW_H));
                        p.line_segment(
                            [
                                Pos2::new(row_rect.left() + 1.0, row_rect.top() + 0.5),
                                Pos2::new(row_rect.right() - 1.0, row_rect.top() + 0.5),
                            ],
                            Stroke::new(1.0, LINE_SOFT),
                        );
                        if let Some(e) = self.entry(*idx) {
                            self.entry_row(ui, &p, row_rect, *idx, &e, "history");
                        }
                    }
                    y += ROW_H;
                }
            }
        }
        let _ = Sense::click();
    }
}
