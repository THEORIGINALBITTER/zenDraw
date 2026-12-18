//! Werkzeugleiste im zenDraw-Stil: dunkler Reiter mit gedrehtem Namen, Papier,
//! Abschnitte in Tabak, selbst gezeichnete Knöpfe. Alle Maße in Punkt, mal `scale`.

use crate::gfx::*;
use crate::model::Tool;
use crate::COLORS;
use tiny_skia::*;
use windows_sys::Win32::Foundation::HWND;

const TAB_W: f32 = 30.0;
const TAB_H: f32 = 104.0;
const TAB_TOP: f32 = 18.0;
const BODY_W: f32 = 132.0;
const PAD: f32 = 18.0;
const BTN: f32 = 36.0;
const GAP_X: f32 = 24.0;
const ROW_GAP: f32 = 6.0;
const LABEL_H: f32 = 14.0;
const LABEL_GAP: f32 = 8.0;
const RULE_GAP: f32 = 10.0;
const TOP: f32 = 14.0;
const BOTTOM: f32 = 16.0;
const DOTS: [f32; 4] = [2.0, 3.2, 4.6, 6.2];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn {
    Mode(bool), // false = Zeiger, true = Zeichnen
    Tool(Tool),
    Width(usize),
    Color(usize),
    Undo,
    Redo,
    Clear,
    Info,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Tab,
    Button(Btn),
    Body,
}

pub struct State {
    pub drawing: bool,
    pub tool: Tool,
    pub color: usize,
    pub level: usize,
}

struct Press {
    hit: Hit,
    cursor: (i32, i32),
    win: (i32, i32),
    dragging: bool,
}

pub struct Palette {
    pub hwnd: HWND,
    pub x: i32,
    pub y: i32,
    pub scale: f32,
    pub collapsed: bool,
    buttons: Vec<(Btn, Rect)>,
    labels: Vec<(&'static str, f32)>,
    rules: Vec<f32>,
    body_h: f32,
    hover: Option<Btn>,
    press: Option<Press>,
    surf: Option<Surface>,
    texts: Vec<(String, TextMask)>,
}

impl Palette {
    pub fn new(hwnd: HWND, scale: f32) -> Palette {
        let mut p = Palette {
            hwnd, x: 0, y: 0, scale,
            collapsed: false,
            buttons: Vec::new(),
            labels: Vec::new(),
            rules: Vec::new(),
            body_h: 0.0,
            hover: None,
            press: None,
            surf: None,
            texts: Vec::new(),
        };
        p.layout();
        p
    }

    fn layout(&mut self) {
        let sections: [(&'static str, Vec<Btn>); 5] = [
            ("MODUS", vec![Btn::Mode(false), Btn::Mode(true)]),
            ("WERKZEUG", Tool::ALL.iter().map(|t| Btn::Tool(*t)).collect()),
            ("STÄRKE", (0..4).map(Btn::Width).collect()),
            ("FARBE", (0..COLORS.len()).map(Btn::Color).collect()),
            ("", vec![Btn::Undo, Btn::Redo, Btn::Clear, Btn::Info]),
        ];
        let mut y = TOP;
        for (n, (name, items)) in sections.iter().enumerate() {
            if n > 0 {
                y += RULE_GAP;
                self.rules.push(y);
                y += RULE_GAP + 1.0;
            }
            if !name.is_empty() {
                self.labels.push((name, y));
                y += LABEL_H + LABEL_GAP;
            }
            for (k, row) in items.chunks(2).enumerate() {
                if k > 0 {
                    y += ROW_GAP;
                }
                for (i, b) in row.iter().enumerate() {
                    let x = TAB_W + PAD + i as f32 * (BTN + GAP_X);
                    self.buttons.push((*b, Rect::from_xywh(x, y, BTN, BTN).unwrap()));
                }
                y += BTN;
            }
        }
        self.body_h = y + BOTTOM;
    }

    pub fn size(&self) -> (i32, i32) {
        (((TAB_W + BODY_W) * self.scale).ceil() as i32, (self.body_h * self.scale).ceil() as i32)
    }

    pub fn set_scale(&mut self, s: f32) {
        if s != self.scale {
            self.scale = s;
            self.texts.clear();
            self.surf = None;
        }
    }

    pub fn hit(&self, px: i32, py: i32) -> Option<Hit> {
        let (x, y) = (px as f32 / self.scale, py as f32 / self.scale);
        if x >= 0.0 && x < TAB_W && y >= TAB_TOP && y <= TAB_TOP + TAB_H {
            return Some(Hit::Tab);
        }
        if self.collapsed || x < TAB_W || x > TAB_W + BODY_W || y < 0.0 || y > self.body_h {
            return None;
        }
        for (b, r) in &self.buttons {
            if x >= r.left() && x <= r.right() && y >= r.top() && y <= r.bottom() {
                return Some(Hit::Button(*b));
            }
        }
        Some(Hit::Body)
    }

    // ---- Maus ----

    pub fn press(&mut self, local: (i32, i32), cursor: (i32, i32)) {
        self.press = self.hit(local.0, local.1).map(|hit| Press { hit, cursor, win: (self.x, self.y), dragging: false });
    }

    /// Ziehen am Reiter oder Hintergrund verschiebt die Leiste; gibt die neue Position zurück.
    pub fn drag_to(&mut self, cursor: (i32, i32)) -> Option<(i32, i32)> {
        let p = self.press.as_mut()?;
        if matches!(p.hit, Hit::Button(_)) {
            return None;
        }
        let (dx, dy) = (cursor.0 - p.cursor.0, cursor.1 - p.cursor.1);
        if !p.dragging && dx.abs() + dy.abs() < 4 {
            return None;
        }
        p.dragging = true;
        self.x = p.win.0 + dx;
        self.y = p.win.1 + dy;
        Some((self.x, self.y))
    }

    pub fn pressing(&self) -> bool {
        self.press.is_some()
    }

    /// Loslassen: ein Klick zählt, wenn nicht gezogen wurde und die Maus noch auf demselben Ziel ist.
    pub fn release(&mut self, local: (i32, i32)) -> Option<Hit> {
        let p = self.press.take()?;
        if p.dragging {
            return None;
        }
        let now = self.hit(local.0, local.1)?;
        (now == p.hit).then_some(now)
    }

    /// Hover-Zustand setzen; `true`, wenn neu gezeichnet werden muss.
    pub fn set_hover(&mut self, local: Option<(i32, i32)>) -> bool {
        let h = local.and_then(|l| match self.hit(l.0, l.1) {
            Some(Hit::Button(b)) => Some(b),
            _ => None,
        });
        if h != self.hover {
            self.hover = h;
            true
        } else {
            false
        }
    }

    // ---- Zeichnen ----

    pub fn render(&mut self, st: &State) {
        if self.hwnd.is_null() {
            return;
        }
        let pix = self.draw(st);
        let (w, h) = self.size();
        if self.surf.as_ref().map_or(true, |s| s.w != w || s.h != h) {
            self.surf = Some(Surface::new(w, h));
        }
        let surf = self.surf.as_mut().unwrap();
        surf.blit(&pix, 0, 0);
        surf.present(self.hwnd, self.x, self.y, None);
    }

    fn text(&mut self, s: &str, px: f32, weight: i32, spacing: f32, vertical: bool) -> &TextMask {
        let (px, spacing) = (px.round() as i32, spacing.round() as i32);
        let key = format!("{s}|{px}|{weight}|{spacing}|{vertical}");
        let i = match self.texts.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                self.texts.push((key, text_mask(s, px, weight, spacing, vertical)));
                self.texts.len() - 1
            }
        };
        &self.texts[i].1
    }

    pub fn draw(&mut self, st: &State) -> Pixmap {
        let (w, h) = self.size();
        let s = self.scale;
        let mut pix = Pixmap::new(w as u32, h as u32).unwrap();
        let t = Transform::from_scale(s, s);

        // Reiter: liegt links, beim Ausklappen halb unter dem Papier
        let (tab_w, tab_r) = if self.collapsed { (TAB_W, [10.0; 4]) } else { (TAB_W + 14.0, [10.0, 0.0, 0.0, 10.0]) };
        if let Some(p) = rrect(0.0, TAB_TOP, tab_w, TAB_H, tab_r) {
            fill(&mut pix, &p, INK, 255, t);
        }
        let m = self.text("zenDraw", 13.0 * s, 600, 1.0 * s, true);
        let mx = ((TAB_W * s - m.w as f32) / 2.0).round() as i32;
        let my = ((TAB_TOP + 13.0) * s).round() as i32;
        draw_mask(&mut pix, m, mx, my, PAPER);
        if let Some(p) = circle(TAB_W / 2.0, TAB_TOP + TAB_H - 13.0, 3.0) {
            fill(&mut pix, &p, ACCENT, 255, t);
        }
        if self.collapsed {
            return pix;
        }

        // Papier
        if let Some(p) = rrect(TAB_W + 0.5, 0.5, BODY_W - 1.0, self.body_h - 1.0, [14.0; 4]) {
            fill(&mut pix, &p, PAPER, 255, t);
            stroke(&mut pix, &p, 1.0, INK, 255, t);
        }
        for (name, y) in self.labels.clone() {
            let m = self.text(name, 11.0 * s, 700, 2.0 * s, false);
            draw_mask(&mut pix, m, ((TAB_W + PAD) * s).round() as i32, (y * s).round() as i32, ACCENT);
        }
        for y in self.rules.clone() {
            let mut pb = PathBuilder::new();
            pb.move_to(TAB_W + PAD, y + 0.5);
            pb.line_to(TAB_W + BODY_W - PAD, y + 0.5);
            if let Some(p) = pb.finish() {
                stroke(&mut pix, &p, 1.0, INK, 40, t);
            }
        }
        for (b, r) in self.buttons.clone() {
            self.draw_button(&mut pix, b, r, st, t);
        }
        pix
    }

    fn draw_button(&self, pix: &mut Pixmap, b: Btn, r: Rect, st: &State, t: Transform) {
        let on = match b {
            Btn::Mode(d) => st.drawing == d,
            Btn::Tool(x) => st.tool == x,
            Btn::Width(i) => st.level == i,
            Btn::Color(i) => st.color == i,
            _ => false,
        };
        let hover = self.hover == Some(b);
        let (cx, cy) = (r.left() + BTN / 2.0, r.top() + BTN / 2.0);

        if let Btn::Color(i) = b {
            if on || hover {
                if let Some(p) = circle(cx, cy, 13.0) {
                    if on {
                        stroke(pix, &p, 2.0, INK, 255, t);
                    } else {
                        stroke(pix, &p, 3.0, PAPER_DEEP, 255, t);
                    }
                }
            }
            if let Some(p) = circle(cx, cy, 9.0) {
                fill(pix, &p, COLORS[i], 255, t);
                stroke(pix, &p, 1.0, INK, 50, t);
            }
            return;
        }

        let bg = rrect(r.left(), r.top(), BTN, BTN, [9.0; 4]);
        let fg = if on {
            if let Some(p) = &bg {
                fill(pix, p, INK, 255, t);
            }
            PAPER
        } else {
            if hover {
                if let Some(p) = &bg {
                    fill(pix, p, PAPER_DEEP, 255, t);
                }
            }
            INK
        };
        match b {
            Btn::Width(i) => {
                if let Some(p) = circle(cx, cy, DOTS[i]) {
                    fill(pix, &p, fg, 255, t);
                }
            }
            _ => icon(pix, b, cx, cy, fg, t),
        }
    }
}

/// Mehrere Linienzüge zu einem Pfad.
fn lines(groups: &[&[(f32, f32)]]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for g in groups {
        pb.move_to(g[0].0, g[0].1);
        for p in &g[1..] {
            pb.line_to(p.0, p.1);
        }
    }
    pb.finish()
}

/// Symbole in einem 20×20-Raster, zentriert auf (cx, cy).
fn icon(pix: &mut Pixmap, b: Btn, cx: f32, cy: f32, c: [u8; 3], t: Transform) {
    let mut it = t.pre_translate(cx - 10.0, cy - 10.0);
    if b == Btn::Redo {
        it = it.pre_concat(Transform::from_row(-1.0, 0.0, 0.0, 1.0, 20.0, 0.0)); // gespiegeltes Rückgängig
    }
    let w = 1.7;
    let line = |pix: &mut Pixmap, p: Option<Path>| {
        if let Some(p) = p {
            stroke(pix, &p, w, c, 255, it);
        }
    };
    match b {
        Btn::Mode(false) => {
            let p = lines(&[&[(5.0, 2.0), (5.0, 17.0), (9.0, 13.2), (11.8, 19.0), (14.4, 17.8), (11.7, 12.0), (17.0, 12.0)]]);
            if let Some(p) = p {
                fill(pix, &p, c, 255, it);
            }
        }
        Btn::Mode(true) => {
            let mut pb = PathBuilder::new();
            pb.move_to(2.0, 14.0);
            pb.quad_to(5.0, 3.0, 8.0, 10.0);
            pb.quad_to(11.0, 17.0, 14.0, 8.0);
            pb.quad_to(15.5, 4.0, 18.0, 6.0);
            line(pix, pb.finish());
        }
        Btn::Tool(Tool::Pen) => line(
            pix,
            lines(&[&[(4.0, 16.0), (4.6, 12.4), (13.0, 4.0), (16.0, 7.0), (7.6, 15.4), (4.0, 16.0)], &[(11.0, 6.0), (14.0, 9.0)]]),
        ),
        Btn::Tool(Tool::Highlighter) => line(
            pix,
            lines(&[&[(6.0, 13.5), (6.5, 10.3), (12.8, 4.0), (16.0, 7.2), (9.7, 13.5), (6.0, 13.5)], &[(3.0, 17.5), (17.0, 17.5)]]),
        ),
        Btn::Tool(Tool::Line) => line(pix, lines(&[&[(4.0, 16.0), (16.0, 4.0)]])),
        Btn::Tool(Tool::Arrow) => line(pix, lines(&[&[(4.0, 16.0), (16.0, 4.0)], &[(9.0, 4.0), (16.0, 4.0), (16.0, 11.0)]])),
        Btn::Tool(Tool::Rect) => line(pix, rrect(3.0, 5.0, 14.0, 10.0, [2.0; 4])),
        Btn::Tool(Tool::Ellipse) => line(pix, circle(10.0, 10.0, 7.0)),
        Btn::Tool(Tool::Eraser) => line(
            pix,
            lines(&[&[(3.0, 12.0), (11.0, 4.0), (17.0, 10.0), (9.0, 18.0), (3.0, 12.0)], &[(6.0, 9.0), (12.0, 15.0)]]),
        ),
        Btn::Undo | Btn::Redo => {
            let mut pb = PathBuilder::new();
            pb.move_to(7.0, 3.5);
            pb.line_to(3.0, 7.5);
            pb.line_to(7.0, 11.5);
            pb.move_to(3.5, 7.5);
            pb.line_to(12.0, 7.5);
            pb.cubic_to(18.5, 7.5, 18.5, 17.0, 12.0, 17.0);
            pb.line_to(8.0, 17.0);
            line(pix, pb.finish());
        }
        Btn::Clear => line(
            pix,
            lines(&[
                &[(3.0, 5.5), (17.0, 5.5)],
                &[(7.5, 5.5), (7.5, 3.0), (12.5, 3.0), (12.5, 5.5)],
                &[(5.0, 5.5), (6.0, 17.5), (14.0, 17.5), (15.0, 5.5)],
                &[(8.5, 8.5), (8.5, 14.5)],
                &[(11.5, 8.5), (11.5, 14.5)],
            ]),
        ),
        Btn::Info => {
            line(pix, circle(10.0, 10.0, 8.0));
            line(pix, lines(&[&[(10.0, 9.3), (10.0, 14.5)]]));
            if let Some(p) = circle(10.0, 6.2, 1.2) {
                fill(pix, &p, c, 255, it);
            }
        }
        _ => {}
    }
}
