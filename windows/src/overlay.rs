//! Zeichenebene für einen Monitor: ein durchsichtiges Fenster über dem ganzen Bildschirm.
//!
//! Gezeichnet wird nur bei Eingaben und nur der geänderte Ausschnitt.
//! Große Ausschnitte (Löschen, Rückgängig) werden in Streifen gerechnet,
//! damit kurzzeitig kaum zusätzlicher Speicher nötig ist.

use crate::gfx::{self, Surface, ACCENT};
use crate::model::*;
use std::mem::replace;
use tiny_skia::*;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;

/// Fast unsichtbarer Hintergrund (Alpha 1/255): sieht man nicht, fängt aber im Zeichenmodus die Klicks.
const BG: [u8; 4] = [0, 0, 0, 1];
const UNDO_LIMIT: usize = 100;
const BAND: i32 = 256;

enum Drag {
    Free { pts: Vec<Point>, width: f32, color: [u8; 4] },
    Shape { tool: Tool, a: Point, b: Point, width: f32, color: [u8; 4], constrain: bool, last: Option<Rect> },
    Erase { radius: f32, removed: bool },
}

pub struct Overlay {
    pub hwnd: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    frame: bool,
    surf: Surface,
    marks: Vec<Mark>,
    undo: Vec<Vec<Mark>>,
    redo: Vec<Vec<Mark>>,
    drag: Option<Drag>,
}

fn stroke_rgba(pix: &mut Pixmap, path: &Path, width: f32, c: [u8; 4], t: Transform) {
    gfx::stroke(pix, path, width, [c[0], c[1], c[2]], c[3], t);
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.left() < b.right() && b.left() < a.right() && a.top() < b.bottom() && b.top() < a.bottom()
}

impl Overlay {
    pub fn new(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, scale: f32) -> Overlay {
        let mut surf = Surface::new(w, h);
        surf.fill(BG);
        let o = Overlay {
            hwnd, x, y, w, h, scale,
            frame: false,
            surf,
            marks: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            drag: None,
        };
        o.surf.present(hwnd, x, y, None);
        o
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    fn frame_width(&self) -> f32 {
        3.0 * self.scale
    }

    fn full(&self) -> Rect {
        Rect::from_xywh(0.0, 0.0, self.w as f32, self.h as f32).unwrap()
    }

    /// Ausschnitt neu zeichnen und anzeigen.
    pub fn render(&mut self, r: Rect) {
        let l = (r.left().floor() as i32).max(0);
        let t = (r.top().floor() as i32).max(0);
        let rr = (r.right().ceil() as i32).min(self.w);
        let b = (r.bottom().ceil() as i32).min(self.h);
        if rr <= l || b <= t {
            return;
        }
        let mut y0 = t;
        while y0 < b {
            let y1 = (y0 + BAND).min(b);
            self.render_band(l, y0, rr - l, y1 - y0);
            y0 = y1;
        }
        self.surf.present(self.hwnd, self.x, self.y, Some(RECT { left: l, top: t, right: rr, bottom: b }));
    }

    fn render_band(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let Some(mut pix) = Pixmap::new(w as u32, h as u32) else { return };
        pix.fill(Color::from_rgba8(BG[2], BG[1], BG[0], BG[3]));
        let t = Transform::from_translate(-x as f32, -y as f32);
        let area = Rect::from_xywh(x as f32, y as f32, w as f32, h as f32).unwrap();
        for m in &self.marks {
            if overlaps(m.bounds, area) {
                stroke_rgba(&mut pix, &m.path, m.width, m.color, t);
            }
        }
        if let Some((p, width, c)) = self.preview() {
            stroke_rgba(&mut pix, &p, width, c, t);
        }
        if self.frame {
            let fw = self.frame_width();
            if let Some(r) = Rect::from_xywh(fw / 2.0, fw / 2.0, self.w as f32 - fw, self.h as f32 - fw) {
                gfx::stroke(&mut pix, &PathBuilder::from_rect(r), fw, ACCENT, 190, t);
            }
        }
        self.surf.blit(&pix, x, y);
    }

    pub fn render_all(&mut self) {
        let r = self.full();
        self.render(r);
    }

    /// Rahmen zeigt den Zeichenmodus; neu gezeichnet werden nur die vier Kanten.
    pub fn set_frame(&mut self, on: bool) {
        if self.frame == on {
            return;
        }
        self.frame = on;
        let (w, h, e) = (self.w as f32, self.h as f32, self.frame_width() + 2.0);
        for r in [
            Rect::from_xywh(0.0, 0.0, w, e),
            Rect::from_xywh(0.0, h - e, w, e),
            Rect::from_xywh(0.0, 0.0, e, h),
            Rect::from_xywh(w - e, 0.0, e, h),
        ]
        .into_iter()
        .flatten()
        {
            self.render(r);
        }
    }

    fn preview(&self) -> Option<(Path, f32, [u8; 4])> {
        match &self.drag {
            Some(Drag::Free { pts, width, color }) => freehand_path(pts).map(|p| (p, *width, *color)),
            Some(Drag::Shape { tool, a, b, width, color, constrain, .. }) => {
                shape(*tool, *a, *b, *width, *constrain).map(|(p, _)| (p, *width, *color))
            }
            _ => None,
        }
    }

    // ---- Eingabe ----

    pub fn down(&mut self, tool: Tool, p: Point, width: f32, color: [u8; 4], shift: bool) {
        match tool {
            Tool::Pen | Tool::Highlighter => {
                self.drag = Some(Drag::Free { pts: vec![p], width, color });
                if let Some(r) = points_rect(&[p], width) {
                    self.render(r);
                }
            }
            Tool::Eraser => {
                self.drag = Some(Drag::Erase { radius: width / 2.0, removed: false });
                self.erase_at(p);
            }
            _ => {
                self.drag = Some(Drag::Shape { tool, a: p, b: p, width, color, constrain: shift, last: None });
            }
        }
    }

    pub fn moved(&mut self, p: Point, shift: bool) {
        if matches!(self.drag, Some(Drag::Erase { .. })) {
            self.erase_at(p);
            return;
        }
        let dirty = match &mut self.drag {
            Some(Drag::Free { pts, width, .. }) => {
                let last = *pts.last().unwrap();
                if (last.x - p.x).abs() + (last.y - p.y).abs() < 0.75 {
                    return;
                }
                pts.push(p);
                let n = pts.len();
                points_rect(&pts[n.saturating_sub(3)..], *width)
            }
            Some(Drag::Shape { tool, a, b, width, constrain, last, .. }) => {
                *b = p;
                *constrain = shift;
                let new = shape(*tool, *a, *b, *width, *constrain).map(|(path, _)| outset(path.bounds(), *width + 2.0));
                let d = union(*last, new);
                *last = new;
                d
            }
            _ => None,
        };
        if let Some(r) = dirty {
            self.render(r);
        }
    }

    pub fn up(&mut self) {
        match self.drag.take() {
            Some(Drag::Free { pts, width, color }) => {
                if let Some(path) = freehand_path(&pts) {
                    self.checkpoint();
                    let m = Mark::new(path, pts, width, color);
                    let r = m.bounds;
                    self.marks.push(m);
                    self.render(r);
                }
            }
            Some(Drag::Shape { tool, a, b, width, color, constrain, last }) => {
                let big = (b.x - a.x).abs().max((b.y - a.y).abs()) >= 3.0;
                match shape(tool, a, b, width, constrain) {
                    Some((path, pts)) if big => {
                        self.checkpoint();
                        let m = Mark::new(path, pts, width, color);
                        let r = union(Some(m.bounds), last).unwrap();
                        self.marks.push(m);
                        self.render(r);
                    }
                    _ => {
                        if let Some(r) = last {
                            self.render(r);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Laufenden Strich verwerfen (z. B. beim Wechsel in den Zeiger-Modus).
    pub fn cancel(&mut self) {
        let r = match &self.drag {
            Some(Drag::Free { pts, width, .. }) => points_rect(pts, *width),
            Some(Drag::Shape { last, .. }) => *last,
            _ => None,
        };
        self.drag = None;
        if let Some(r) = r {
            self.render(r);
        }
    }

    fn erase_at(&mut self, p: Point) {
        let Some(Drag::Erase { radius, removed }) = self.drag else { return };
        if !self.marks.iter().any(|m| m.hit(p, radius)) {
            return;
        }
        if !removed {
            self.checkpoint(); // erst sichern, wenn wirklich etwas verschwindet
            self.drag = Some(Drag::Erase { radius, removed: true });
        }
        let mut dirty = None;
        self.marks.retain(|m| {
            let hit = m.hit(p, radius);
            if hit {
                dirty = union(dirty, Some(m.bounds));
            }
            !hit
        });
        if let Some(r) = dirty {
            self.render(r);
        }
    }

    // ---- Verlauf ----

    fn checkpoint(&mut self) {
        self.undo.push(self.marks.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            let cur = replace(&mut self.marks, prev);
            self.redo.push(cur);
            self.render_all();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            let cur = replace(&mut self.marks, next);
            self.undo.push(cur);
            self.render_all();
        }
    }

    pub fn clear(&mut self) {
        if self.marks.is_empty() {
            return;
        }
        self.checkpoint();
        self.marks.clear();
        self.render_all();
    }

    /// Nur für Messungen: viele Striche auf einmal hinzufügen.
    pub fn add_demo(&mut self, pts: Vec<Point>, width: f32, color: [u8; 4]) {
        if let Some(path) = freehand_path(&pts) {
            self.marks.push(Mark::new(path, pts, width, color));
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
