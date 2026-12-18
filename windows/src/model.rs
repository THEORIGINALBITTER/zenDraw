//! Werkzeuge und Elemente auf der Zeichenebene. Alles bleibt Vektor.

use std::rc::Rc;
use tiny_skia::{Path, PathBuilder, Point, Rect};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen,
    Highlighter,
    Line,
    Arrow,
    Rect,
    Ellipse,
    Eraser,
}

impl Tool {
    pub const ALL: [Tool; 7] = [
        Tool::Pen,
        Tool::Highlighter,
        Tool::Line,
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Eraser,
    ];

    pub fn index(self) -> usize {
        Tool::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// Vier Stufen je Werkzeug in Punkt (bei 100 % Skalierung); beim Radierer der Fangradius.
    pub fn widths(self) -> [f32; 4] {
        match self {
            Tool::Highlighter => [10.0, 20.0, 32.0, 48.0],
            Tool::Eraser => [6.0, 12.0, 24.0, 40.0],
            _ => [2.0, 4.0, 8.0, 16.0],
        }
    }

    pub fn alpha(self) -> u8 {
        if self == Tool::Highlighter {
            90
        } else {
            255
        }
    }

    pub fn from_key(vk: u16) -> Option<Tool> {
        match vk as u8 {
            b'P' => Some(Tool::Pen),
            b'M' => Some(Tool::Highlighter),
            b'L' => Some(Tool::Line),
            b'A' => Some(Tool::Arrow),
            b'R' => Some(Tool::Rect),
            b'O' => Some(Tool::Ellipse),
            b'E' => Some(Tool::Eraser),
            _ => None,
        }
    }
}

/// Fertiges Element. Pfad und Punkte werden geteilt (Rc), damit
/// Rückgängig-Schnappschüsse fast nichts kosten.
#[derive(Clone)]
pub struct Mark {
    pub path: Rc<Path>,
    pub pts: Rc<Vec<Point>>,
    pub width: f32,
    pub color: [u8; 4],
    pub bounds: Rect,
}

impl Mark {
    pub fn new(path: Path, pts: Vec<Point>, width: f32, color: [u8; 4]) -> Mark {
        let bounds = outset(path.bounds(), width + 2.0);
        Mark { path: Rc::new(path), pts: Rc::new(pts), width, color, bounds }
    }

    /// Liegt der Punkt auf dem Strich (mit Toleranz)?
    pub fn hit(&self, p: Point, radius: f32) -> bool {
        if !outset(self.bounds, radius).contains_point(p) {
            return false;
        }
        let limit = self.width / 2.0 + radius;
        let pts = &self.pts;
        if pts.len() == 1 {
            return dist(p, pts[0]) <= limit;
        }
        pts.windows(2).any(|s| seg_dist(p, s[0], s[1]) <= limit)
    }
}

trait Contains {
    fn contains_point(&self, p: Point) -> bool;
}
impl Contains for Rect {
    fn contains_point(&self, p: Point) -> bool {
        p.x >= self.left() && p.x <= self.right() && p.y >= self.top() && p.y <= self.bottom()
    }
}

pub fn outset(r: Rect, d: f32) -> Rect {
    Rect::from_ltrb(r.left() - d, r.top() - d, r.right() + d, r.bottom() + d).unwrap_or(r)
}

pub fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Rect::from_ltrb(
            a.left().min(b.left()),
            a.top().min(b.top()),
            a.right().max(b.right()),
            a.bottom().max(b.bottom()),
        ),
        (a, None) => a,
        (None, b) => b,
    }
}

/// Rechteck um einige Punkte, um den Strich erweitert.
pub fn points_rect(pts: &[Point], width: f32) -> Option<Rect> {
    let first = pts.first()?;
    let (mut l, mut t, mut r, mut b) = (first.x, first.y, first.x, first.y);
    for p in pts {
        l = l.min(p.x);
        t = t.min(p.y);
        r = r.max(p.x);
        b = b.max(p.y);
    }
    let d = width + 2.0;
    Rect::from_ltrb(l - d, t - d, r + d, b + d)
}

fn dist(a: Point, b: Point) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn seg_dist(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return dist(p, a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    dist(p, Point::from_xy(a.x + t * dx, a.y + t * dy))
}

/// Geglätteter Freihand-Pfad über Mittelpunkte (wie in der Mac-Version).
pub fn freehand_path(pts: &[Point]) -> Option<Path> {
    let first = *pts.first()?;
    let mut pb = PathBuilder::new();
    pb.move_to(first.x, first.y);
    match pts.len() {
        1 => pb.line_to(first.x + 0.01, first.y), // Punkt
        2 => pb.line_to(pts[1].x, pts[1].y),
        n => {
            for i in 1..n - 1 {
                let c = pts[i];
                let next = pts[i + 1];
                pb.quad_to(c.x, c.y, (c.x + next.x) / 2.0, (c.y + next.y) / 2.0);
            }
            let last = pts[n - 1];
            pb.line_to(last.x, last.y);
        }
    }
    pb.finish()
}

/// Pfad und Treffer-Polylinie für Linie, Pfeil, Rechteck oder Ellipse.
/// `constrain` (Umschalt): Linien in 45°-Schritten, Rechteck/Ellipse quadratisch.
pub fn shape(tool: Tool, a: Point, b0: Point, width: f32, constrain: bool) -> Option<(Path, Vec<Point>)> {
    let (dx, dy) = (b0.x - a.x, b0.y - a.y);
    let mut b = b0;
    if constrain {
        if matches!(tool, Tool::Line | Tool::Arrow) {
            let len = (dx * dx + dy * dy).sqrt();
            let step = std::f32::consts::FRAC_PI_4;
            let ang = (dy.atan2(dx) / step).round() * step;
            b = Point::from_xy(a.x + ang.cos() * len, a.y + ang.sin() * len);
        } else {
            let side = dx.abs().max(dy.abs());
            b = Point::from_xy(a.x + side.copysign(dx), a.y + side.copysign(dy));
        }
    }

    let mut pb = PathBuilder::new();
    let pts: Vec<Point>;
    match tool {
        Tool::Line => {
            pb.move_to(a.x, a.y);
            pb.line_to(b.x, b.y);
            pts = vec![a, b];
        }
        Tool::Arrow => {
            pb.move_to(a.x, a.y);
            pb.line_to(b.x, b.y);
            let len = dist(a, b);
            if len > 1.0 {
                let head = (width * 3.5).max(12.0).min(len * 0.6);
                let ang = (b.y - a.y).atan2(b.x - a.x);
                let spread = std::f32::consts::PI / 7.0;
                let h1 = Point::from_xy(b.x - head * (ang - spread).cos(), b.y - head * (ang - spread).sin());
                let h2 = Point::from_xy(b.x - head * (ang + spread).cos(), b.y - head * (ang + spread).sin());
                pb.move_to(h1.x, h1.y);
                pb.line_to(b.x, b.y);
                pb.line_to(h2.x, h2.y);
                pts = vec![a, b, h1, b, h2];
            } else {
                pts = vec![a, b];
            }
        }
        Tool::Rect => {
            let (l, t, r, bt) = (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
            pb.move_to(l, t);
            pb.line_to(r, t);
            pb.line_to(r, bt);
            pb.line_to(l, bt);
            pb.close();
            pts = vec![
                Point::from_xy(l, t),
                Point::from_xy(r, t),
                Point::from_xy(r, bt),
                Point::from_xy(l, bt),
                Point::from_xy(l, t),
            ];
        }
        Tool::Ellipse => {
            let (l, t, r, bt) = (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
            let oval = Rect::from_ltrb(l, t, r.max(l + 0.5), bt.max(t + 0.5))?;
            pb.push_oval(oval);
            let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + bt) / 2.0, (r - l) / 2.0, (bt - t) / 2.0);
            pts = (0..=64)
                .map(|i| {
                    let ang = i as f32 / 64.0 * std::f32::consts::TAU;
                    Point::from_xy(cx + rx * ang.cos(), cy + ry * ang.sin())
                })
                .collect();
        }
        _ => return None,
    }
    pb.finish().map(|p| (p, pts))
}
