//! Design tokens + small hand-drawn widgets that reproduce the approved dashboard mock
//! (`design/dashboard.html`) inside egui. Everything is painted on egui painters; only the
//! search fields use egui's `TextEdit` for text input/IME.

use std::fmt::Debug;
use std::hash::Hash;
use std::sync::{Arc, OnceLock};

use eframe::egui::{
    self, text::LayoutJob, Align, Align2, Color32, Context, CornerRadius, CursorIcon, FontFamily,
    FontId, Frame, Galley, Id, Margin, Painter, Pos2, Rect, Response, RichText, Sense, Shadow,
    Stroke, StrokeKind, TextEdit, TextFormat, Ui, Vec2,
};

use super::icons::{self, Icon};

// ----------------------------- tokens -----------------------------

pub const SHEET: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
pub const SIDE: Color32 = Color32::from_rgb(0xFA, 0xF9, 0xF6);
pub const INK: Color32 = Color32::from_rgb(0x16, 0x15, 0x0F);
pub const INK_2: Color32 = Color32::from_rgb(0x4B, 0x49, 0x41);
pub const INK_3: Color32 = Color32::from_rgb(0x8A, 0x87, 0x7D);
pub const INK_4: Color32 = Color32::from_rgb(0xAE, 0xAB, 0xA0);
pub const LINE: Color32 = Color32::from_rgb(0xEC, 0xEA, 0xE4);
pub const LINE_SOFT: Color32 = Color32::from_rgb(0xF2, 0xF1, 0xEC);
pub const LINE_STRONG: Color32 = Color32::from_rgb(0xDF, 0xDC, 0xD4);
pub const LINE_FOCUS: Color32 = Color32::from_rgb(0xCF, 0xCC, 0xC2);
pub const FILL: Color32 = Color32::from_rgb(0xF4, 0xF3, 0xEF);
pub const ROW_HOVER: Color32 = Color32::from_rgb(0xFB, 0xFB, 0xF9);
pub const CARD_HOVER: Color32 = Color32::from_rgb(0xFD, 0xFC, 0xFB);
pub const GREEN: Color32 = Color32::from_rgb(0x23, 0x7A, 0x4C);
pub const GREEN_BG: Color32 = Color32::from_rgb(0xE8, 0xF4, 0xEC);
pub const GREEN_DOT: Color32 = Color32::from_rgb(0x2E, 0x9D, 0x63);
pub const ROSE: Color32 = Color32::from_rgb(0xA6, 0x3E, 0x73);
pub const ROSE_BG: Color32 = Color32::from_rgb(0xFA, 0xEE, 0xF4);
pub const ROSE_NOTE_BG: Color32 = Color32::from_rgb(0xFD, 0xF8, 0xFA);
pub const ROSE_NOTE_LINE: Color32 = Color32::from_rgb(0xF6, 0xE7, 0xEE);
pub const BLUE: Color32 = Color32::from_rgb(0x3A, 0x62, 0xA8);
pub const BLUE_BG: Color32 = Color32::from_rgb(0xED, 0xF3, 0xFB);
pub const ORANGE: Color32 = Color32::from_rgb(0xC2, 0x41, 0x0C);
pub const RED: Color32 = Color32::from_rgb(0xB3, 0x26, 0x1E);
pub const RED_HOVER: Color32 = Color32::from_rgb(0x9E, 0x21, 0x1A);
pub const RED_SOFT: Color32 = Color32::from_rgb(0xFB, 0xEA, 0xE8);
pub const RED_DARK: Color32 = Color32::from_rgb(0x8E, 0x1C, 0x16);
pub const INK_HOVER: Color32 = Color32::from_rgb(0x27, 0x26, 0x1F);
pub const BAR_DARK: Color32 = Color32::from_rgb(0x2A, 0x28, 0x22);
pub const KEYCAP_BG: Color32 = Color32::from_rgb(0xFB, 0xFB, 0xF9);
pub const KEYCAP_LINE: Color32 = Color32::from_rgb(0xE3, 0xE1, 0xDA);
pub const KEYCAP_TEXT: Color32 = Color32::from_rgb(0x35, 0x33, 0x2D);
pub const QUOTE: Color32 = Color32::from_rgb(0x3D, 0x3B, 0x35);
pub const PILL_REC_LINE: Color32 = Color32::from_rgb(0xE4, 0xDC, 0xD6);
pub const TOGGLE_OFF: Color32 = Color32::from_rgb(0xDD, 0xDA, 0xD2);

pub const R_CARD: u8 = 16;
pub const R_CTL: u8 = 10;

pub fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

// ----------------------------- fonts -----------------------------

pub struct FontSet {
    pub regular: FontFamily,
    pub medium: FontFamily,
    pub semibold: FontFamily,
    pub display: FontFamily,
}

pub fn fonts() -> &'static FontSet {
    static F: OnceLock<FontSet> = OnceLock::new();
    F.get_or_init(|| FontSet {
        regular: FontFamily::Proportional,
        medium: FontFamily::Name("medium".into()),
        semibold: FontFamily::Name("semibold".into()),
        display: FontFamily::Name("display".into()),
    })
}

pub fn f_reg(sz: f32) -> FontId {
    FontId::new(sz, fonts().regular.clone())
}
/// CSS weight 500.
pub fn f_med(sz: f32) -> FontId {
    FontId::new(sz, fonts().medium.clone())
}
/// CSS weight 550-600.
pub fn f_semi(sz: f32) -> FontId {
    FontId::new(sz, fonts().semibold.clone())
}
/// CSS weight 650 with the tighter display cut (headings, values, wordmark).
pub fn f_disp(sz: f32) -> FontId {
    FontId::new(sz, fonts().display.clone())
}

/// Installs bundled fonts + light visuals tuned for the mock's palette.
pub fn install(ctx: &Context) {
    let mut defs = egui::FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        defs.font_data
            .insert(name.to_owned(), Arc::new(egui::FontData::from_static(bytes)));
    };
    add("inter-regular", include_bytes!("../../assets/fonts/Inter-Regular.ttf"));
    add("inter-medium", include_bytes!("../../assets/fonts/Inter-Medium.ttf"));
    add("inter-semibold", include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"));
    add(
        "inter-display",
        include_bytes!("../../assets/fonts/InterDisplay-SemiBold.ttf"),
    );
    add(
        "noto-devanagari",
        include_bytes!("../../assets/fonts/NotoSansDevanagari.ttf"),
    );

    let dev = "noto-devanagari".to_owned();
    defs.families.insert(
        FontFamily::Proportional,
        vec!["inter-regular".into(), dev.clone()],
    );
    defs.families.insert(
        FontFamily::Name("medium".into()),
        vec!["inter-medium".into(), dev.clone()],
    );
    defs.families.insert(
        FontFamily::Name("semibold".into()),
        vec!["inter-semibold".into(), dev.clone()],
    );
    defs.families.insert(
        FontFamily::Name("display".into()),
        vec!["inter-display".into(), dev],
    );
    ctx.set_fonts(defs);

    let mut v = egui::Visuals::light();
    v.window_fill = INK;
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x2F, 0x2E, 0x27));
    v.menu_corner_radius = CornerRadius::same(8);
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 70),
    };
    v.selection.bg_fill = Color32::from_rgb(0xDC, 0xE2, 0xEE);
    v.selection.stroke = Stroke::new(1.0, INK);
    v.text_cursor.stroke = Stroke::new(1.5, INK);
    v.override_text_color = None;
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::ZERO;
        s.spacing.button_padding = Vec2::ZERO;
        s.spacing.interact_size = Vec2::new(0.0, 0.0);
        s.interaction.tooltip_delay = 0.35;
        let mut scroll = egui::style::ScrollStyle::default();
        scroll.bar_width = 6.0;
        scroll.floating = true;
        s.spacing.scroll = scroll;
    });
}

// ----------------------------- text helpers -----------------------------

/// Top-left corner for a box of `size` placed at `pos` with the given anchor.
pub fn anchored(pos: Pos2, anchor: Align2, size: Vec2) -> Rect {
    let x = match anchor.0[0] {
        Align::Min => pos.x,
        Align::Center => pos.x - size.x * 0.5,
        Align::Max => pos.x - size.x,
    };
    let y = match anchor.0[1] {
        Align::Min => pos.y,
        Align::Center => pos.y - size.y * 0.5,
        Align::Max => pos.y - size.y,
    };
    Rect::from_min_size(Pos2::new(x, y), size)
}

/// Single-line text, no wrapping or tracking. Returns the painted rect.
pub fn text(
    p: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: &str,
    font: FontId,
    color: Color32,
) -> Rect {
    let galley = p.layout_no_wrap(s.to_owned(), font, color);
    let rect = anchored(pos, anchor, galley.size());
    p.galley(rect.min, galley, color);
    rect
}

/// Single-line text with extra letter spacing.
///
/// Tracking is a display-only luxury: small text is never tightened (readability first),
/// and display text is capped at -0.02em so headings stay legible.
pub fn tracked(
    p: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: &str,
    font: FontId,
    color: Color32,
    tracking: f32,
) -> Rect {
    let tracking = if font.size < 16.0 {
        0.0
    } else {
        tracking.max(-0.02 * font.size)
    };
    let mut job = LayoutJob::single_section(
        s.to_owned(),
        TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: tracking,
            ..Default::default()
        },
    );
    job.wrap.max_width = f32::INFINITY;
    let galley = p.layout_job(job);
    let rect = anchored(pos, anchor, galley.size());
    p.galley(rect.min, galley, color);
    rect
}

pub fn text_width(p: &Painter, s: &str, font: &FontId) -> f32 {
    p.layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE).size().x
}

/// Wrapped paragraph; `top_left` is the top-left of the text block.
pub fn paragraph(
    p: &Painter,
    top_left: Pos2,
    max_width: f32,
    s: &str,
    font: FontId,
    color: Color32,
    line_height: f32,
    tracking: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        s.to_owned(),
        TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: tracking,
            line_height: Some(line_height),
            ..Default::default()
        },
    );
    job.wrap.max_width = max_width;
    let galley = p.layout_job(job);
    p.galley(top_left, galley.clone(), color);
    galley
}

/// A single truncated line (ellipsis when wider than `max_width`).
pub fn truncated(
    p: &Painter,
    top_left: Pos2,
    max_width: f32,
    s: &str,
    font: FontId,
    color: Color32,
    tracking: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        s.to_owned(),
        TextFormat {
            font_id: font,
            color,
            extra_letter_spacing: tracking,
            ..Default::default()
        },
    );
    job.wrap.max_width = max_width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = p.layout_job(job);
    p.galley(top_left, galley.clone(), color);
    galley
}

/// Single-line rich text (mixed fonts/colors) anchored at `pos`. Returns the painted rect.
pub fn rich_line(
    p: &Painter,
    pos: Pos2,
    anchor: Align2,
    tracking: f32,
    parts: &[(&str, FontId, Color32)],
) -> Rect {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    for (s, font, color) in parts {
        job.append(
            s,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: *color,
                extra_letter_spacing: tracking,
                ..Default::default()
            },
        );
    }
    let galley = p.layout_job(job);
    let rect = anchored(pos, anchor, galley.size());
    p.galley(rect.min, galley, Color32::WHITE);
    rect
}

/// Lays out a wrapped paragraph without painting it (for measuring first).
pub fn layout_paragraph(
    p: &Painter,
    max_width: f32,
    halign: Align,
    line_height: Option<f32>,
    tracking: f32,
    parts: &[(&str, FontId, Color32)],
) -> Arc<Galley> {
    layout_paragraph_rows(p, max_width, halign, line_height, tracking, 0, parts)
}

/// Maps `0` ("unlimited") to `usize::MAX` for `epaint::text::TextWrapping`.
fn effective_max_rows(max_rows: usize) -> usize {
    if max_rows == 0 {
        usize::MAX
    } else {
        max_rows
    }
}

/// Like [`layout_paragraph`] but clamps to `max_rows` rows with an ellipsis (0 = unlimited).
pub fn layout_paragraph_rows(
    p: &Painter,
    max_width: f32,
    halign: Align,
    line_height: Option<f32>,
    tracking: f32,
    max_rows: usize,
    parts: &[(&str, FontId, Color32)],
) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = max_width;
    job.wrap.max_rows = effective_max_rows(max_rows);
    if max_rows > 0 {
        job.wrap.overflow_character = Some('\u{2026}');
    }
    job.halign = halign;
    for (s, font, color) in parts {
        job.append(
            s,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: *color,
                extra_letter_spacing: tracking,
                line_height,
                ..Default::default()
            },
        );
    }
    p.layout_job(job)
}

/// Paints a pre-laid-out galley with its top-left at `top_left`.
pub fn paint_galley(p: &Painter, top_left: Pos2, galley: Arc<Galley>) {
    p.galley(top_left, galley, Color32::WHITE);
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

// ----------------------------- surfaces -----------------------------

pub fn card_shadow(_rect: Rect, _radius: u8) -> Shadow {
    Shadow {
        offset: [0, 1],
        blur: 2,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(22, 21, 15, 9),
    }
}

/// White card: soft 1px shadow, hairline border, 16px radius.
pub fn card(p: &Painter, rect: Rect, radius: u8) {
    p.add(card_shadow(rect, radius).as_shape(rect, radius));
    p.rect_filled(rect, radius, SHEET);
    p.rect_stroke(rect, radius, Stroke::new(1.0, LINE), StrokeKind::Inside);
}

/// Soft popover shadow (the waveform pill, popup menus, toasts).
pub fn pop_shadow(p: &Painter, rect: Rect, radius: u8) {
    let shadow = Shadow {
        offset: [0, 7],
        blur: 22,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(22, 21, 15, 44),
    };
    p.add(shadow.as_shape(rect.shrink(2.0), radius));
}

// ----------------------------- interactions -----------------------------

pub fn clickable(resp: Response, enabled: bool) -> Response {
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Hover tooltip styled like the mock (dark pill).
pub fn hint(resp: Response, tip: &str) -> Response {
    let tip = tip.to_owned();
    resp.on_hover_ui(move |ui| {
        ui.style_mut().visuals.override_text_color = Some(Color32::WHITE);
        ui.add(
            egui::Label::new(RichText::new(tip.as_str()).font(f_med(12.0)).color(Color32::WHITE))
                .wrap_mode(egui::TextWrapMode::Extend),
        );
    })
}

// ----------------------------- buttons -----------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Danger,
    Secondary,
}

/// Width a [`button`] needs to fit `label` (+ optional 15px icon).
pub fn button_width(p: &Painter, label: &str, icon: Option<Icon>) -> f32 {
    let tw = text_width(p, label, &f_semi(13.0));
    26.0 + tw + if icon.is_some() { 22.0 } else { 0.0 }
}

pub fn button(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    icon: Option<Icon>,
    kind: BtnKind,
    enabled: bool,
    id_key: impl Hash + Debug,
) -> Response {
    let p = ui.painter().clone();
    let id = ui.make_persistent_id(id_key);
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered() && enabled;
    let (bg, stroke, fg) = match kind {
        BtnKind::Primary => (
            if hovered { INK_HOVER } else { INK },
            Stroke::new(1.0, if hovered { INK_HOVER } else { INK }),
            Color32::WHITE,
        ),
        BtnKind::Danger => (
            if hovered { RED_HOVER } else { RED },
            Stroke::new(1.0, if hovered { RED_HOVER } else { RED }),
            Color32::WHITE,
        ),
        BtnKind::Secondary => (
            if hovered { CARD_HOVER } else { SHEET },
            Stroke::new(1.0, if hovered { LINE_STRONG } else { LINE }),
            if hovered { INK } else { INK_2 },
        ),
    };
    let bg = if enabled { bg } else { alpha(bg, bg.a() / 2) };
    p.rect_filled(rect, R_CTL, bg);
    if stroke != Stroke::NONE {
        p.rect_stroke(rect, R_CTL, stroke, StrokeKind::Inside);
    }
    let fg = if enabled { fg } else { alpha(fg, 110) };
    let font = f_semi(13.0);
    let tw = text_width(&p, label, &font);
    let total = tw + if icon.is_some() { 15.0 + 7.0 } else { 0.0 };
    let start_x = rect.center().x - total * 0.5;
    if let Some(ic) = icon {
        icons::draw(&p, ic, Pos2::new(start_x + 7.5, rect.center().y), 15.0, fg, 1.7);
    }
    let tx = start_x + if icon.is_some() { 22.0 } else { 0.0 };
    tracked(
        &p,
        Pos2::new(tx, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
        -0.065,
    );
    clickable(resp, enabled)
}

/// 30x30-ish icon-only button with a rounded hover well.
pub fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Icon,
    size: f32,
    enabled: bool,
    id_key: impl Hash + Debug,
) -> Response {
    let p = ui.painter().clone();
    let id = ui.make_persistent_id(id_key);
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered() && enabled;
    if hovered {
        p.rect_filled(rect, 8, FILL);
    }
    let color = if !enabled {
        alpha(INK_4, 140)
    } else if hovered {
        INK_2
    } else {
        INK_3
    };
    icons::draw(&p, icon, rect.center(), size, color, 1.6);
    clickable(resp, enabled)
}

/// Pill chip (language chips, trigger chips, soft output selector).
#[allow(clippy::too_many_arguments)]
pub fn chip(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    active: bool,
    soft: bool,
    left: Option<Icon>,
    right: Option<Icon>,
    id_key: impl Hash + Debug,
) -> Response {
    let p = ui.painter().clone();
    let id = ui.make_persistent_id(id_key);
    let resp = ui.interact(rect, id, Sense::click());
    let hovered = resp.hovered();

    let (bg, stroke, fg) = if soft {
        (
            SHEET,
            Stroke::new(1.0, if active || hovered { LINE_STRONG } else { LINE }),
            if active || hovered { INK } else { INK_2 },
        )
    } else if active {
        (INK, Stroke::new(1.0, INK), Color32::WHITE)
    } else {
        (
            SHEET,
            Stroke::new(1.0, if hovered { LINE_STRONG } else { LINE }),
            if hovered { INK } else { INK_2 },
        )
    };
    if (active && !soft) || (soft && active) {
        p.add(card_shadow(rect, 14).as_shape(rect, 14));
    }
    p.rect_filled(rect, 14, bg);
    if stroke != Stroke::NONE {
        p.rect_stroke(rect, 14, stroke, StrokeKind::Inside);
    }

    let font = if active { f_semi(12.0) } else { f_med(12.0) };
    let tw = text_width(&p, label, &font);
    let lw = left.map(|_| 13.0 + 6.0).unwrap_or(0.0);
    let rw = right.map(|_| 4.0 + 13.0).unwrap_or(0.0);
    let total = lw + tw + rw;
    let x = rect.center().x - total * 0.5;
    if let Some(ic) = left {
        icons::draw(&p, ic, Pos2::new(x + 6.5, rect.center().y), 13.0, fg, 1.7);
    }
    tracked(
        &p,
        Pos2::new(x + lw, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
        -0.04,
    );
    if let Some(ic) = right {
        icons::draw(
            &p,
            ic,
            Pos2::new(x + lw + tw + 4.0 + 6.5, rect.center().y),
            13.0,
            fg,
            1.7,
        );
    }
    clickable(resp, true)
}

pub fn chip_width(p: &Painter, label: &str, active: bool, left: bool, right: bool) -> f32 {
    let font = if active { f_semi(12.0) } else { f_med(12.0) };
    let mut w = text_width(p, label, &font) + 22.0;
    if left {
        w += 19.0;
    }
    if right {
        w += 17.0;
    }
    w
}

// ----------------------------- keycaps -----------------------------

/// Draws a keycap at `pos` (top-left) and returns its width. Standard height is 26.
pub fn keycap(p: &Painter, pos: Pos2, label: &str, height: f32) -> f32 {
    let font = f_semi(12.0);
    let tw = text_width(p, label, &font);
    let w = (tw + 16.0).max(height);
    let rect = Rect::from_min_size(pos, Vec2::new(w, height));
    p.rect_filled(rect, 7, KEYCAP_BG);
    p.rect_stroke(rect, 7, Stroke::new(1.0, KEYCAP_LINE), StrokeKind::Inside);
    // thicker bottom border (1px extra) like a real keycap
    let y = rect.bottom() - 1.5;
    p.line_segment(
        [Pos2::new(rect.left() + 5.0, y), Pos2::new(rect.right() - 5.0, y)],
        Stroke::new(1.0, KEYCAP_LINE),
    );
    tracked(
        p,
        Pos2::new(rect.center().x, rect.center().y - 0.5),
        Align2::CENTER_CENTER,
        label,
        font,
        KEYCAP_TEXT,
        -0.04,
    );
    w
}

// ----------------------------- toggle -----------------------------

/// Paints the 34x20 switch; the caller handles clicks (row clicks or direct toggle).
pub fn paint_toggle(ctx: &Context, p: &Painter, rect: Rect, on: bool, id: Id) {
    let t = ctx.animate_bool_with_time(id, on, 0.15);
    let bg = mix(TOGGLE_OFF, INK, t);
    p.rect_filled(rect, 10, bg);
    let x = rect.left() + 2.0 + 14.0 * t;
    let thumb = Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::splat(16.0));
    p.circle_filled(Pos2::new(thumb.center().x, thumb.center().y + 1.0), 8.0, Color32::from_rgba_unmultiplied(0, 0, 0, 46));
    p.circle_filled(thumb.center(), 8.0, Color32::WHITE);
}

// ----------------------------- segmented control -----------------------------

/// Draws a segmented control starting at `pos`. Returns (control rect, clicked index).
pub fn segmented(
    ui: &mut Ui,
    pos: Pos2,
    options: &[&str],
    selected: usize,
    id_key: &str,
) -> (Rect, Option<usize>) {
    let p = ui.painter().clone();
    let font_sel = f_semi(12.0);
    let font = f_med(12.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|o| text_width(&p, o, &font) + 22.0)
        .collect();
    let total_w: f32 = widths.iter().sum::<f32>() + 2.0 * (options.len().saturating_sub(1)) as f32 + 6.0;
    let rect = Rect::from_min_size(pos, Vec2::new(total_w, 34.0));
    p.rect_filled(rect, 10, FILL);
    let mut x = rect.left() + 3.0;
    let mut clicked = None;
    for (i, label) in options.iter().enumerate() {
        let w = widths[i];
        let r = Rect::from_min_size(Pos2::new(x, rect.top() + 3.0), Vec2::new(w, 28.0));
        let id = ui.make_persistent_id((id_key, i));
        let resp = ui.interact(r, id, Sense::click());
        if resp.clicked() {
            clicked = Some(i);
        }
        if i == selected {
            p.add(card_shadow(r, 7).as_shape(r, 7));
            p.rect_stroke(r, 7, Stroke::new(1.0, alpha(Color32::from_rgb(22, 21, 15), 10)), StrokeKind::Inside);
            p.rect_filled(r, 7, SHEET);
            tracked(
                &p,
                Pos2::new(r.center().x, r.center().y),
                Align2::CENTER_CENTER,
                label,
                font_sel.clone(),
                INK,
                -0.04,
            );
        } else {
            let fg = if resp.hovered() { INK_2 } else { INK_3 };
            tracked(
                &p,
                Pos2::new(r.center().x, r.center().y),
                Align2::CENTER_CENTER,
                label,
                font.clone(),
                fg,
                -0.04,
            );
        }
        let _ = clickable(resp, true);
        x += w + 2.0;
    }
    (rect, clicked)
}

// ----------------------------- search field -----------------------------

/// Rounded search field with icon + "Ctrl K" hint. Returns true when the text changed.
pub fn search_box(ui: &mut Ui, rect: Rect, query: &mut String, placeholder: &str, id: Id) -> bool {
    let p = ui.painter().clone();
    let ctx = ui.ctx().clone();
    let focused = ctx.memory(|m| m.has_focus(id));

    if focused {
        p.rect_stroke(
            rect.expand(3.0),
            13,
            Stroke::new(3.0, Color32::from_rgba_unmultiplied(22, 21, 15, 12)),
            StrokeKind::Inside,
        );
        p.rect_filled(rect, 10, SHEET);
        p.rect_stroke(rect, 10, Stroke::new(1.0, LINE_FOCUS), StrokeKind::Inside);
    } else {
        p.rect_filled(rect, 10, SHEET);
        p.rect_stroke(rect, 10, Stroke::new(1.0, LINE), StrokeKind::Inside);
    }
    icons::draw(
        &p,
        Icon::Search,
        Pos2::new(rect.left() + 19.0, rect.center().y),
        15.0,
        if focused { INK_2 } else { INK_3 },
        1.6,
    );

    // Shortcut hint as two small keycaps (only when the box has room for the text)
    let show_kbd = rect.width() >= 220.0;
    let mut text_right = rect.right() - 6.0;
    if show_kbd {
        let kfont = f_med(10.5);
        let cap = |p: &Painter, x_right: f32, label: &str| -> Rect {
            let tw = text_width(p, label, &kfont);
            let r = Rect::from_min_size(
                Pos2::new(x_right - (tw + 12.0), rect.center().y - 10.0),
                Vec2::new(tw + 12.0, 20.0),
            );
            p.rect_filled(r, 5, FILL);
            p.rect_stroke(r, 5, Stroke::new(1.0, LINE), StrokeKind::Inside);
            text(p, r.center(), Align2::CENTER_CENTER, label, kfont.clone(), INK_3);
            r
        };
        let k = cap(&p, rect.right() - 9.0, "K");
        let ctrl = cap(&p, k.left() - 3.0, "Ctrl");
        text_right = ctrl.left() - 6.0;
    }

    // clicking any empty part of the box focuses the field
    let hit = ui.interact(rect, id.with("hit"), Sense::click());
    if hit.clicked() {
        ctx.memory_mut(|m| m.request_focus(id));
    }

    let input_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 34.0, rect.top() + 1.0),
        Pos2::new(text_right, rect.bottom() - 1.0),
    );
    let before = query.clone();
    ui.put(
        input_rect,
        TextEdit::singleline(query)
            .id(id)
            .frame(Frame::NONE)
            .font(f_reg(13.0))
            .text_color(INK)
            .hint_text(RichText::new(placeholder).font(f_reg(13.0)).color(INK_4))
            .margin(Margin::symmetric(0, 0))
            .align(Align2::LEFT_CENTER)
            .desired_width(input_rect.width()),
    );
    *query != before
}

// ----------------------------- text field -----------------------------

/// Rounded single-line text field matching the search box. Returns true when the text changed.
pub fn text_field(
    ui: &mut Ui,
    rect: Rect,
    value: &mut String,
    id: Id,
    password: bool,
    hint: &str,
) -> bool {
    let p = ui.painter().clone();
    let ctx = ui.ctx().clone();
    let focused = ctx.memory(|m| m.has_focus(id));
    p.rect_filled(rect, 10, SHEET);
    p.rect_stroke(
        rect,
        10,
        Stroke::new(1.0, if focused { LINE_FOCUS } else { LINE }),
        StrokeKind::Inside,
    );
    let hit = ui.interact(rect, id.with("hit"), Sense::click());
    if hit.clicked() {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    let inner = Rect::from_min_max(
        Pos2::new(rect.left() + 11.0, rect.top() + 1.0),
        Pos2::new(rect.right() - 11.0, rect.bottom() - 1.0),
    );
    let before = value.clone();
    let mut te = TextEdit::singleline(value)
        .id(id)
        .frame(Frame::NONE)
        .font(f_reg(13.0))
        .text_color(INK)
        .hint_text(RichText::new(hint).font(f_reg(13.0)).color(INK_4))
        .margin(Margin::symmetric(0, 0))
        .align(Align2::LEFT_CENTER)
        .desired_width(inner.width());
    if password {
        te = te.password(true);
    }
    ui.put(inner, te);
    *value != before
}

// ----------------------------- popup menu -----------------------------

#[derive(Debug, Clone)]
pub struct MenuItem {
    pub label: String,
    pub icon: Icon,
    pub danger: bool,
    pub checked: bool,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, icon: Icon) -> Self {
        Self {
            label: label.into(),
            icon,
            danger: false,
            checked: false,
        }
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
}

/// Foreground popup menu anchored at `top_left`. Returns the clicked index and the menu rect.
pub fn popup_menu(
    ctx: &Context,
    top_left: Pos2,
    width: f32,
    items: &[MenuItem],
    id_key: &str,
    screen: Rect,
) -> (Option<usize>, Rect) {
    let item_h = 32.0f32;
    let pad = 5.0f32;
    let height = items.len() as f32 * item_h + pad * 2.0;
    let mut x = top_left.x;
    let mut y = top_left.y;
    if x + width > screen.right() - 8.0 {
        x = screen.right() - 8.0 - width;
    }
    x = x.max(screen.left() + 8.0);
    if y + height > screen.bottom() - 8.0 {
        y = screen.bottom() - 8.0 - height;
    }
    y = y.max(screen.top() + 8.0);
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, height));

    let mut clicked = None;
    egui::Area::new(Id::unique(("grim_popup", id_key)))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(x, y))
        .show(ctx, |ui| {
            // Reserve the exact menu rect; paint + interact manually for precise styling.
            let (r, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
            let p = ui.painter().clone();
            p.add(
                Shadow {
                    offset: [0, 10],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(22, 21, 15, 40),
                }
                .as_shape(r, 11),
            );
            p.rect_filled(r, 11, SHEET);
            p.rect_stroke(r, 11, Stroke::new(1.0, LINE), StrokeKind::Inside);
            for (i, item) in items.iter().enumerate() {
                let ir = Rect::from_min_size(
                    Pos2::new(r.left() + pad, r.top() + pad + i as f32 * item_h),
                    Vec2::new(width - pad * 2.0, item_h),
                );
                let resp = ui.interact(ir, ui.scope_id().with((id_key, "item", i)), Sense::click());
                let fg = if item.danger {
                    RED_DARK
                } else if item.checked {
                    INK
                } else {
                    INK_2
                };
                if resp.hovered() {
                    p.rect_filled(ir, 7, if item.danger { RED_SOFT } else { FILL });
                }
                icons::draw(
                    &p,
                    item.icon,
                    Pos2::new(ir.left() + 17.0, ir.center().y),
                    15.0,
                    if item.danger { RED_DARK } else { INK_3 },
                    1.6,
                );
                let mut job = LayoutJob::single_section(
                    item.label.clone(),
                    TextFormat {
                        font_id: if item.checked || item.danger { f_semi(12.5) } else { f_med(12.5) },
                        color: fg,
                        extra_letter_spacing: -0.05,
                        ..Default::default()
                    },
                );
                job.wrap.max_width = (ir.width() - 34.0 - 26.0).max(20.0);
                job.wrap.max_rows = 1;
                job.wrap.overflow_character = Some('\u{2026}');
                let g = p.layout_job(job);
                let text_pos = Pos2::new(ir.left() + 34.0, ir.center().y - g.size().y * 0.5);
                p.galley(text_pos, g, fg);
                if item.checked {
                    icons::draw(
                        &p,
                        Icon::Check,
                        Pos2::new(ir.right() - 16.0, ir.center().y),
                        14.0,
                        INK,
                        1.9,
                    );
                }
                if clickable(resp, true).clicked() {
                    clicked = Some(i);
                }
            }
        });
    (clicked, rect)
}

// Re-export for convenience in sibling modules.

#[cfg(test)]
mod tests {
    use super::effective_max_rows;

    #[test]
    fn zero_max_rows_means_unlimited_for_epaint() {
        assert_eq!(effective_max_rows(0), usize::MAX);
        assert_eq!(effective_max_rows(2), 2);
    }
}
