//! Tiny vector icon set drawn straight onto egui painters (Lucide-style, 24x24 grid).
//! No icon font, no image crate, no texture atlas - each icon is a handful of line segments.

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Wave,
    Mic,
    Clock,
    Sliders,
    Layers,
    Keyboard,
    Search,
    X,
    ArrowUp,
    ArrowDown,
    ChevDown,
    ChevRight,
    Kebab,
    Type,
    Activity,
    Globe,
    Info,
    Check,
    Panel,
    ArrowRight,
    Stop,
    Copy,
    Trash,
    Download,
}

struct Pen<'a> {
    p: &'a Painter,
    origin: Pos2,
    s: f32,
    stroke: Stroke,
    fill: Color32,
}

impl Pen<'_> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        self.origin + Vec2::new((x - 12.0) * self.s, (y - 12.0) * self.s)
    }

    fn line(&self, pts: &[(f32, f32)]) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.line(v, self.stroke);
    }

    fn closed(&self, pts: &[(f32, f32)]) {
        let mut v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        if let Some(&first) = v.first() {
            v.push(first);
        }
        self.p.line(v, self.stroke);
    }

    fn circle(&self, cx: f32, cy: f32, r: f32) {
        self.p.circle_stroke(self.pt(cx, cy), r * self.s, self.stroke);
    }

    fn dot(&self, cx: f32, cy: f32, r: f32) {
        self.p.circle_filled(self.pt(cx, cy), r * self.s, self.stroke.color);
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let a = self.pt(x, y);
        let b = self.pt(x + w, y + h);
        let rect = Rect::from_min_max(a, b);
        self.p
            .rect_stroke(rect, r * self.s, self.stroke, StrokeKind::Middle);
    }

    /// Arc of an axis-aligned ellipse from angle `a0` to `a1` (degrees, screen coordinates: 0deg right, 90deg down).
    fn arc(&self, cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32, steps: usize) {
        let mut v = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = a0 + (a1 - a0) * i as f32 / steps as f32;
            let (sin, cos) = t.to_radians().sin_cos();
            v.push(self.pt(cx + rx * cos, cy + ry * sin));
        }
        self.p.line(v, self.stroke);
    }
}

/// Draws `icon` centred at `center` inside a `size x size` box.
pub fn draw(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32, _width: f32) {
    // One stroke across the whole app; callers only choose size and color.
    let width = 1.6 * (size / 15.0).clamp(0.75, 1.35);
    let pen = Pen {
        p: painter,
        origin: center,
        s: size / 24.0,
        stroke: Stroke::new(width, color),
        fill: color,
    };
    let _ = pen.fill;
    match icon {
        Icon::Wave => {
            pen.line(&[(4.0, 10.0), (4.0, 14.0)]);
            pen.line(&[(8.0, 7.0), (8.0, 17.0)]);
            pen.line(&[(12.0, 4.0), (12.0, 20.0)]);
            pen.line(&[(16.0, 7.0), (16.0, 17.0)]);
            pen.line(&[(20.0, 10.0), (20.0, 14.0)]);
        }
        Icon::Mic => {
            pen.rect(9.25, 2.5, 5.5, 12.0, 2.75);
            pen.arc(12.0, 10.5, 6.5, 6.5, 180.0, 0.0, 14);
            pen.line(&[(5.5, 10.5), (5.5, 11.5)]);
            pen.line(&[(18.5, 10.5), (18.5, 11.5)]);
            pen.line(&[(12.0, 18.25), (12.0, 21.5)]);
        }
        Icon::Clock => {
            pen.circle(12.0, 12.0, 9.0);
            pen.line(&[(12.0, 7.5), (12.0, 12.0), (15.0, 13.75)]);
        }
        Icon::Sliders => {
            pen.line(&[(4.0, 6.5), (12.5, 6.5)]);
            pen.line(&[(17.5, 6.5), (20.0, 6.5)]);
            pen.line(&[(4.0, 12.0), (5.5, 12.0)]);
            pen.line(&[(10.5, 12.0), (20.0, 12.0)]);
            pen.line(&[(4.0, 17.5), (12.5, 17.5)]);
            pen.line(&[(17.5, 17.5), (20.0, 17.5)]);
            pen.circle(15.0, 6.5, 2.25);
            pen.circle(8.0, 12.0, 2.25);
            pen.circle(15.0, 17.5, 2.25);
        }
        Icon::Layers => {
            pen.closed(&[(12.0, 3.5), (20.0, 7.75), (12.0, 12.0), (4.0, 7.75)]);
            pen.line(&[(4.5, 12.25), (12.0, 16.25), (19.5, 12.25)]);
            pen.line(&[(4.5, 16.25), (12.0, 20.25), (19.5, 16.25)]);
        }
        Icon::Keyboard => {
            pen.rect(2.5, 5.5, 19.0, 13.0, 2.6);
            for &(x, y) in &[
                (6.25, 9.5),
                (10.0, 9.5),
                (14.0, 9.5),
                (17.75, 9.5),
                (6.25, 12.75),
                (17.75, 12.75),
            ] {
                pen.dot(x, y, 0.65);
            }
            pen.line(&[(9.0, 15.5), (15.0, 15.5)]);
        }
        Icon::Search => {
            pen.circle(11.0, 11.0, 7.0);
            pen.line(&[(16.2, 16.2), (20.0, 20.0)]);
        }
        Icon::X => {
            pen.line(&[(6.5, 6.5), (17.5, 17.5)]);
            pen.line(&[(17.5, 6.5), (6.5, 17.5)]);
        }
        Icon::ArrowUp => {
            pen.line(&[(12.0, 19.0), (12.0, 5.5)]);
            pen.line(&[(6.5, 11.0), (12.0, 5.5), (17.5, 11.0)]);
        }
        Icon::ArrowDown => {
            pen.line(&[(12.0, 5.0), (12.0, 18.5)]);
            pen.line(&[(6.5, 13.0), (12.0, 18.5), (17.5, 13.0)]);
        }
        Icon::ChevDown => {
            pen.line(&[(6.5, 9.5), (12.0, 15.0), (17.5, 9.5)]);
        }
        Icon::ChevRight => {
            pen.line(&[(9.5, 6.5), (15.0, 12.0), (9.5, 17.5)]);
        }
        Icon::Kebab => {
            pen.dot(12.0, 5.5, 1.7);
            pen.dot(12.0, 12.0, 1.7);
            pen.dot(12.0, 18.5, 1.7);
        }
        Icon::Type => {
            pen.line(&[(4.5, 7.5), (4.5, 5.0), (19.5, 5.0), (19.5, 7.5)]);
            pen.line(&[(12.0, 5.0), (12.0, 19.0)]);
            pen.line(&[(8.5, 19.0), (15.5, 19.0)]);
        }
        Icon::Activity => {
            pen.line(&[
                (3.0, 12.5),
                (6.5, 12.5),
                (9.0, 5.5),
                (13.25, 18.5),
                (15.75, 12.5),
                (21.0, 12.5),
            ]);
        }
        Icon::Globe => {
            pen.circle(12.0, 12.0, 9.0);
            pen.line(&[(3.0, 12.0), (21.0, 12.0)]);
            let mut v = Vec::new();
            for i in 0..=20 {
                let t = 360.0 * i as f32 / 20.0;
                let (sin, cos) = t.to_radians().sin_cos();
                v.push(pen.pt(12.0 + 4.0 * sin, 12.0 - 9.2 * cos));
            }
            pen.p.line(v, pen.stroke);
        }
        Icon::Info => {
            pen.circle(12.0, 12.0, 9.0);
            pen.line(&[(12.0, 11.0), (12.0, 16.25)]);
            pen.dot(12.0, 7.7, 0.85);
        }
        Icon::Check => {
            pen.line(&[(5.0, 12.75), (9.5, 17.25), (19.0, 7.25)]);
        }
        Icon::Panel => {
            pen.rect(3.5, 4.5, 17.0, 15.0, 2.6);
            pen.line(&[(9.25, 4.5), (9.25, 19.5)]);
        }
        Icon::ArrowRight => {
            pen.line(&[(5.0, 12.0), (18.5, 12.0)]);
            pen.line(&[(13.0, 6.5), (18.5, 12.0), (13.0, 17.5)]);
        }
        Icon::Stop => {
            let a = pen.pt(6.5, 6.5);
            let b = pen.pt(17.5, 17.5);
            painter.rect_filled(Rect::from_min_max(a, b), 2.0 * pen.s, color);
        }
        Icon::Copy => {
            pen.rect(8.5, 8.5, 11.5, 11.5, 2.2);
            pen.line(&[(15.0, 5.5), (6.2, 5.5), (5.5, 6.2), (5.5, 15.5)]);
        }
        Icon::Download => {
            pen.line(&[(12.0, 4.0), (12.0, 15.0)]);
            pen.line(&[(6.5, 9.5), (12.0, 15.0), (17.5, 9.5)]);
            pen.line(&[(5.0, 19.5), (19.0, 19.5)]);
        }
        Icon::Trash => {
            pen.line(&[(4.0, 7.0), (20.0, 7.0)]);
            pen.line(&[(9.0, 7.0), (9.0, 4.5), (15.0, 4.5), (15.0, 7.0)]);
            pen.line(&[(6.0, 7.0), (6.8, 17.0), (7.5, 20.0), (16.5, 20.0), (17.2, 17.0), (18.0, 7.0)]);
            pen.line(&[(10.0, 11.0), (10.0, 16.5)]);
            pen.line(&[(14.0, 11.0), (14.0, 16.5)]);
        }
    }
}
