//! Zeichenhilfen: Farben, Puffer für durchsichtige Fenster, Text über GDI, App-Symbol.
//!
//! Windows erwartet für durchsichtige Fenster BGRA mit vormultipliziertem Alpha.
//! tiny-skia schreibt RGBA. Statt umzurechnen tauschen wir beim Malen R und B (`col`),
//! dann liegen die Bytes direkt in der richtigen Reihenfolge.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::slice;
use tiny_skia::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Theme wie ZenPost Studio
pub const PAPER: [u8; 3] = [0xE8, 0xE3, 0xD5];
pub const PAPER_DEEP: [u8; 3] = [0xD4, 0xCF, 0xBD];
pub const INK: [u8; 3] = [0x1E, 0x1D, 0x1B];
pub const ACCENT: [u8; 3] = [0xB0, 0x89, 0x5A];

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Farbe für unsere Puffer (R und B getauscht, siehe oben).
pub fn col(c: [u8; 3], a: u8) -> Color {
    Color::from_rgba8(c[2], c[1], c[0], a)
}

fn paint(c: [u8; 3], a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(col(c, a));
    p.anti_alias = true;
    p
}

pub fn fill(pix: &mut Pixmap, path: &Path, c: [u8; 3], a: u8, t: Transform) {
    pix.fill_path(path, &paint(c, a), FillRule::Winding, t, None);
}

pub fn stroke(pix: &mut Pixmap, path: &Path, width: f32, c: [u8; 3], a: u8, t: Transform) {
    let st = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    pix.stroke_path(path, &paint(c, a), &st, t, None);
}

pub fn circle(x: f32, y: f32, r: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, r)
}

/// Rechteck mit runden Ecken; Radien oben links, oben rechts, unten rechts, unten links.
pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: [f32; 4]) -> Option<Path> {
    let k = 0.4477; // 1 − 0,5523 (Kreisnäherung mit Bézierkurven)
    let [tl, tr, br, bl] = r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + tl, y);
    pb.line_to(x + w - tr, y);
    pb.cubic_to(x + w - tr * k, y, x + w, y + tr * k, x + w, y + tr);
    pb.line_to(x + w, y + h - br);
    pb.cubic_to(x + w, y + h - br * k, x + w - br * k, y + h, x + w - br, y + h);
    pb.line_to(x + bl, y + h);
    pb.cubic_to(x + bl * k, y + h, x, y + h - bl * k, x, y + h - bl);
    pb.line_to(x, y + tl);
    pb.cubic_to(x, y + tl * k, x + tl * k, y, x + tl, y);
    pb.close();
    pb.finish()
}

/// 32-Bit-Bitmap, in die wir direkt schreiben können.
unsafe fn dib(w: i32, h: i32) -> (HBITMAP, *mut u8) {
    let mut bi: BITMAPINFO = zeroed();
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h; // von oben nach unten
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB as _;
    let mut bits = null_mut();
    let bmp = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    (bmp, bits as *mut u8)
}

/// Bildpuffer eines durchsichtigen Fensters (per-Pixel-Alpha).
pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Surface {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let (bmp, bits) = dib(w, h);
            let dc = CreateCompatibleDC(null_mut());
            let old = SelectObject(dc, bmp);
            Surface { dc, bmp, old, bits, w, h }
        }
    }

    fn bytes(&mut self) -> &mut [u8] {
        unsafe { slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    /// Ganze Fläche mit einer Farbe (BGRA, vormultipliziert) füllen.
    pub fn fill(&mut self, bgra: [u8; 4]) {
        let v = u32::from_le_bytes(bgra);
        let n = (self.w * self.h) as usize;
        let px = unsafe { slice::from_raw_parts_mut(self.bits as *mut u32, n) };
        px.fill(v);
    }

    /// Pixmap an Stelle (x, y) hineinkopieren, am Rand beschnitten.
    pub fn blit(&mut self, pix: &Pixmap, x: i32, y: i32) {
        let (pw, ph) = (pix.width() as i32, pix.height() as i32);
        let (x0, x1) = (x.max(0), (x + pw).min(self.w));
        let (y0, y1) = (y.max(0), (y + ph).min(self.h));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let w = self.w;
        let src = pix.data();
        let dst = self.bytes();
        let n = ((x1 - x0) * 4) as usize;
        for yy in y0..y1 {
            let s = (((yy - y) * pw + (x0 - x)) * 4) as usize;
            let d = ((yy * w + x0) * 4) as usize;
            dst[d..d + n].copy_from_slice(&src[s..s + n]);
        }
    }

    /// Fensterinhalt erneuern; mit `dirty` nur den geänderten Ausschnitt.
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, dirty: Option<RECT>) {
        let dst = POINT { x, y };
        let size = SIZE { cx: self.w, cy: self.h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: null_mut(),
            pptDst: &dst,
            psize: &size,
            hdcSrc: self.dc,
            pptSrc: &src,
            crKey: 0,
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: match &dirty {
                Some(r) => r,
                None => null(),
            },
        };
        unsafe {
            UpdateLayeredWindowIndirect(hwnd, &info);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

/// Graustufen-Abdeckung eines Textes. tiny-skia kann keine Schrift,
/// also lassen wir GDI den Text weiß auf Schwarz zeichnen und nehmen das als Maske.
pub struct TextMask {
    pub w: i32,
    pub h: i32,
    cov: Vec<u8>,
}

pub fn text_mask(text: &str, px: i32, weight: i32, spacing: i32, vertical: bool) -> TextMask {
    unsafe {
        let t: Vec<u16> = text.encode_utf16().collect();
        let face = wide("Consolas");
        let esc = if vertical { 900 } else { 0 }; // 90° gedreht, liest von unten nach oben
        let font = CreateFontW(
            -px, 0, esc, esc, weight, 0, 0, 0,
            DEFAULT_CHARSET as _, OUT_TT_PRECIS as _, CLIP_DEFAULT_PRECIS as _, ANTIALIASED_QUALITY as _,
            (FIXED_PITCH | FF_MODERN) as _, face.as_ptr(),
        );
        let probe = CreateCompatibleDC(null_mut());
        let old = SelectObject(probe, font);
        SetTextCharacterExtra(probe, spacing);
        let mut sz: SIZE = zeroed();
        GetTextExtentPoint32W(probe, t.as_ptr(), t.len() as i32, &mut sz);
        SelectObject(probe, old);
        DeleteDC(probe);

        let (w, h) = if vertical { (sz.cy, sz.cx) } else { (sz.cx, sz.cy) };
        let mut s = Surface::new(w, h);
        let old = SelectObject(s.dc, font);
        SetTextCharacterExtra(s.dc, spacing);
        SetTextColor(s.dc, 0x00FF_FFFF);
        SetBkMode(s.dc, TRANSPARENT as _);
        TextOutW(s.dc, 0, if vertical { s.h } else { 0 }, t.as_ptr(), t.len() as i32);
        GdiFlush();
        let cov = s.bytes().chunks_exact(4).map(|p| p[1]).collect();
        SelectObject(s.dc, old);
        DeleteObject(font);
        TextMask { w: s.w, h: s.h, cov }
    }
}

/// Text-Maske in Farbe `c` an (x, y) auf die Pixmap legen.
pub fn draw_mask(pix: &mut Pixmap, m: &TextMask, x: i32, y: i32, c: [u8; 3]) {
    let (pw, ph) = (pix.width() as i32, pix.height() as i32);
    let src = [c[2] as u32, c[1] as u32, c[0] as u32]; // B, G, R
    let data = pix.data_mut();
    for row in 0..m.h {
        let py = y + row;
        if py < 0 || py >= ph {
            continue;
        }
        for cx in 0..m.w {
            let px = x + cx;
            let cov = m.cov[(row * m.w + cx) as usize] as u32;
            if px < 0 || px >= pw || cov == 0 {
                continue;
            }
            let i = ((py * pw + px) * 4) as usize;
            for k in 0..3 {
                data[i + k] = ((src[k] * cov + data[i + k] as u32 * (255 - cov)) / 255) as u8;
            }
            data[i + 3] = ((255 * cov + data[i + 3] as u32 * (255 - cov)) / 255) as u8;
        }
    }
}

/// App-Symbol: dunkles Quadrat, heller Strich, Tabak-Punkt.
pub fn app_icon(size: i32) -> HICON {
    let s = size as f32;
    let Some(mut pix) = Pixmap::new(size as u32, size as u32) else { return null_mut() };
    let id = Transform::identity();
    if let Some(p) = rrect(0.0, 0.0, s, s, [s * 0.22; 4]) {
        fill(&mut pix, &p, INK, 255, id);
    }
    let mut pb = PathBuilder::new();
    pb.move_to(s * 0.2, s * 0.64);
    pb.quad_to(s * 0.34, s * 0.22, s * 0.5, s * 0.5);
    pb.quad_to(s * 0.64, s * 0.76, s * 0.8, s * 0.3);
    if let Some(p) = pb.finish() {
        stroke(&mut pix, &p, s * 0.1, PAPER, 255, id);
    }
    if let Some(p) = circle(s * 0.74, s * 0.76, s * 0.08) {
        fill(&mut pix, &p, ACCENT, 255, id);
    }
    unsafe {
        let (color, bits) = dib(size, size);
        let dst = slice::from_raw_parts_mut(bits, (size * size * 4) as usize);
        // Symbole erwarten Alpha ohne Vormultiplikation
        for (d, p) in dst.chunks_exact_mut(4).zip(pix.data().chunks_exact(4)) {
            let a = p[3] as u32;
            for k in 0..3 {
                d[k] = if a == 0 { 0 } else { (p[k] as u32 * 255 / a).min(255) as u8 };
            }
            d[3] = p[3];
        }
        let mask_bits = vec![0u8; (((size + 15) / 16) * 2 * size) as usize];
        let mask = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr() as _);
        let ii = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(mask);
        DeleteObject(color);
        icon
    }
}

/// Pixmap auf festem Hintergrund als BMP speichern (für Bilder aus dem Build).
pub fn save_bmp(path: &std::path::Path, pix: &Pixmap, bg: [u8; 3]) -> std::io::Result<()> {
    let (w, h) = (pix.width() as usize, pix.height() as usize);
    let row = (w * 3 + 3) / 4 * 4;
    let size = 54 + row * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((row * h) as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    let bgb = [bg[2] as u32, bg[1] as u32, bg[0] as u32];
    let d = pix.data();
    for y in (0..h).rev() {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let a = d[i + 3] as u32;
            for k in 0..3 {
                out.push((d[i + k] as u32 + bgb[k] * (255 - a) / 255).min(255) as u8);
            }
        }
        out.extend(std::iter::repeat(0).take(row - w * 3));
    }
    std::fs::write(path, out)
}
