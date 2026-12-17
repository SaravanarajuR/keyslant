//! CPU rendering with tiny-skia: text-to-path, painting the layout, and the error screen.

use ab_glyph::{Font, FontRef, OutlineCurve, VariableFont};
use tiny_skia::{
    Color as SkColor, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke,
    Transform,
};

use crate::config::{Color, Config};
use crate::layout::{Layout, Sel};

/// Bundled font: Saira Italic (variable), SIL Open Font License 1.1, see assets/OFL.txt.
const FONT_DATA: &[u8] = include_bytes!("../assets/Saira-Italic-VariableFont.ttf");

pub struct TextEngine {
    font: FontRef<'static>,
}

impl TextEngine {
    pub fn new(weight: f32, width: f32) -> TextEngine {
        let mut font = FontRef::try_from_slice(FONT_DATA).expect("bundled font is valid");
        font.set_variation(b"wght", weight.clamp(100.0, 900.0));
        font.set_variation(b"wdth", width.clamp(50.0, 125.0));
        TextEngine { font }
    }

    /// Vector outline of `text` with the given em size in pixels, baseline at y = 0,
    /// starting at x = 0. Returns None for empty / whitespace-only text.
    pub fn path(&self, text: &str, em_px: f32) -> Option<Path> {
        let f = &self.font;
        let scale = em_px / f.units_per_em().unwrap_or(1000.0);
        let mut pb = PathBuilder::new();
        let mut pen = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                pen += f.kern_unscaled(p, id);
            }
            if let Some(outline) = f.outline(id) {
                let pt = |p: ab_glyph::Point| ((pen + p.x) * scale, -p.y * scale);
                let mut last: Option<(f32, f32)> = None;
                for curve in &outline.curves {
                    let (start, end) = match curve {
                        OutlineCurve::Line(a, b) => (pt(*a), pt(*b)),
                        OutlineCurve::Quad(a, _, c) => (pt(*a), pt(*c)),
                        OutlineCurve::Cubic(a, _, _, d) => (pt(*a), pt(*d)),
                    };
                    let continues = last.is_some_and(|l| (l.0 - start.0).abs() < 1e-3 && (l.1 - start.1).abs() < 1e-3);
                    if !continues {
                        if last.is_some() {
                            pb.close();
                        }
                        pb.move_to(start.0, start.1);
                    }
                    match curve {
                        OutlineCurve::Line(_, _) => pb.line_to(end.0, end.1),
                        OutlineCurve::Quad(_, b, _) => {
                            let b = pt(*b);
                            pb.quad_to(b.0, b.1, end.0, end.1)
                        }
                        OutlineCurve::Cubic(_, b, c, _) => {
                            let (b, c) = (pt(*b), pt(*c));
                            pb.cubic_to(b.0, b.1, c.0, c.1, end.0, end.1)
                        }
                    }
                    last = Some(end);
                }
                if last.is_some() {
                    pb.close();
                }
            }
            pen += f.h_advance_unscaled(id);
            prev = Some(id);
        }
        pb.finish()
    }

    /// Advance width of `text` in pixels at the given em size.
    pub fn width(&self, text: &str, em_px: f32) -> f32 {
        let f = &self.font;
        let scale = em_px / f.units_per_em().unwrap_or(1000.0);
        let mut w = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                w += f.kern_unscaled(p, id);
            }
            w += f.h_advance_unscaled(id);
            prev = Some(id);
        }
        w * scale
    }
}

/// Animated intensity for every drawable element (0 = idle, 1 = fully pressed).
pub struct Levels<'a> {
    pub slots: &'a [f32],
    pub scroll_up: f32,
    pub scroll_down: f32,
}

fn sk(c: Color, alpha: f32) -> SkColor {
    SkColor::from_rgba8(c.r, c.g, c.b, (c.a as f32 * alpha.clamp(0.0, 1.0)).round() as u8)
}

fn lerp(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

pub struct Painter {
    aa: bool,
}

impl Painter {
    fn paint(&self, c: Color, alpha: f32) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(sk(c, alpha));
        p.anti_alias = self.aa;
        p
    }
    fn fill(&self, pm: &mut Pixmap, path: &Path, c: Color, alpha: f32) {
        if alpha > 0.0 {
            pm.fill_path(path, &self.paint(c, alpha), FillRule::Winding, Transform::identity(), None);
        }
    }
    fn stroke(&self, pm: &mut Pixmap, path: &Path, c: Color, alpha: f32, width: f32) {
        if alpha > 0.0 && width > 0.0 {
            let stroke = Stroke { width, line_join: LineJoin::Round, line_cap: LineCap::Round, ..Stroke::default() };
            pm.stroke_path(path, &self.paint(c, alpha), &stroke, Transform::identity(), None);
        }
    }
}

/// Accent color of the Settings UI.
pub const EDIT_ACCENT: Color = Color::rgb(0x38, 0xD9, 0xC4);

/// Selection highlight in the overlay: whichever candidate contrasts most with the
/// background (teal would vanish on a green chroma background).
fn highlight_for(bg: Color, outline: Color) -> Color {
    let cands = [Color::rgb(0xFF, 0x3D, 0xF5), EDIT_ACCENT, Color::rgb(0xFF, 0xD2, 0x3F), Color::rgb(0x3D, 0x7B, 0xFF)];
    let dist = |a: Color, b: Color| {
        let d = |x: u8, y: u8| (x as i32 - y as i32).pow(2);
        d(a.r, b.r) + d(a.g, b.g) + d(a.b, b.b)
    };
    *cands.iter().max_by_key(|c| dist(**c, bg).min(dist(**c, outline))).unwrap_or(&EDIT_ACCENT)
}

/// Draw one full frame of the overlay into `pm`. `edit` is Some while the Settings window
/// is open (edit mode): idle keys stay visible and the selection is highlighted.
pub fn draw(pm: &mut Pixmap, cfg: &Config, layout: &Layout, lv: &Levels, edit: Option<Option<Sel>>) {
    let st = &cfg.style;
    let bg = cfg.window.background_color;
    pm.fill(sk(Color { a: 255, ..bg }, 1.0));
    let p = Painter { aa: st.antialias };
    let idle: f32 = match (st.show_only_when_pressed, edit.is_some()) {
        (false, _) => 1.0,
        (true, true) => 0.35,
        (true, false) => 0.0,
    };
    let level = |slot: usize| lv.slots.get(slot).copied().unwrap_or(0.0);

    for key in &layout.keys {
        let l = level(key.slot);
        let vis = idle.max(l);
        p.fill(pm, &key.body, st.pressed_fill_color, l);
        p.stroke(pm, &key.body, st.outline_color, vis, layout.stroke_px);
        if let Some(label) = &key.label {
            p.fill(pm, label, lerp(st.idle_text_color, st.pressed_text_color, l), vis);
        }
    }

    if let Some(m) = &layout.mouse {
        let (ll, lr, lm) = (level(m.slot_left), level(m.slot_right), level(m.slot_middle));
        let any = ll.max(lr).max(lm).max(lv.scroll_up).max(lv.scroll_down);
        let vis = idle.max(any);
        // Button zones.
        p.fill(pm, &m.left, st.pressed_fill_color, ll);
        p.fill(pm, &m.right, st.pressed_fill_color, lr);
        // Seams fade to background next to a filled zone so the fill reads as one shape.
        let seam = lerp(st.outline_color, bg, ll.max(lr));
        p.stroke(pm, &m.seams, seam, vis, layout.stroke_px);
        // Wheel: knock out the background, fill on middle click, outline.
        p.fill(pm, &m.wheel, bg, 1.0);
        p.fill(pm, &m.wheel, st.pressed_fill_color, lm);
        p.stroke(pm, &m.wheel, st.outline_color, vis, layout.stroke_px);
        // Scroll arrows: dim when idle, flash bright on wheel movement.
        let arrow = lerp(st.outline_color, st.pressed_text_color, lm);
        p.fill(pm, &m.arrow_up, arrow, (idle * 0.3).max(lv.scroll_up).max(lm * idle));
        p.fill(pm, &m.arrow_down, arrow, (idle * 0.3).max(lv.scroll_down).max(lm * idle));
        // Body outline last so it sits on top of the zone fills.
        p.stroke(pm, &m.body, st.outline_color, vis, layout.stroke_px);
    }

    // Edit mode: highlight the selected element.
    let sel_w = (layout.stroke_px * 2.0).max(2.0);
    let hl = highlight_for(bg, st.outline_color);
    match edit.flatten() {
        Some(Sel::Key(i)) => {
            if let Some(k) = layout.keys.iter().find(|k| k.index == i) {
                p.stroke(pm, &k.body, hl, 1.0, sel_w);
            }
        }
        Some(Sel::Mouse) => {
            if let Some(m) = &layout.mouse {
                p.stroke(pm, &m.body, hl, 1.0, sel_w);
            }
        }
        None => {}
    }
}

/// Full-window error screen (bad config.toml). Text is word-wrapped to fit.
pub fn draw_error(pm: &mut Pixmap, text: &TextEngine, message: &str) {
    pm.fill(SkColor::from_rgba8(18, 18, 22, 255));
    let p = Painter { aa: true };
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let unit = (w / 640.0).min(h / 360.0).clamp(0.6, 4.0);
    let margin = 16.0 * unit;
    let title_px = 22.0 * unit;
    let body_px = 14.0 * unit;

    // Red accent bar on the left.
    if let Some(r) = Rect::from_xywh(0.0, 0.0, 5.0 * unit, h) {
        pm.fill_rect(r, &p.paint(Color::rgb(0xFF, 0x46, 0x55), 1.0), Transform::identity(), None);
    }
    let mut y = margin + title_px;
    let line = |pm: &mut Pixmap, s: &str, px: f32, c: Color, y: f32| {
        if let Some(path) = text.path(s, px).and_then(|pa| pa.transform(Transform::from_translate(margin, y))) {
            p.fill(pm, &path, c, 1.0);
        }
    };
    line(pm, "KeySlant: config.toml error", title_px, Color::rgb(0xFF, 0x46, 0x55), y);
    y += title_px * 0.6;

    let max_w = w - margin * 2.0;
    let mut lines: Vec<String> = Vec::new();
    for raw in message.lines() {
        // Word-wrap on spaces; words wider than a whole line (file paths) break anywhere.
        let mut cur = String::new();
        for word in raw.split(' ') {
            let candidate = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if text.width(&candidate, body_px) <= max_w {
                cur = candidate;
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            for ch in word.chars() {
                cur.push(ch);
                if text.width(&cur, body_px) > max_w && cur.chars().count() > 1 {
                    cur.pop();
                    lines.push(std::mem::replace(&mut cur, ch.to_string()));
                }
            }
        }
        lines.push(cur);
    }
    lines.push(String::new());
    lines.push("Fix the file and save it; KeySlant reloads automatically.".into());
    for l in &lines {
        y += body_px * 1.3;
        if y > h - margin * 0.5 {
            break;
        }
        line(pm, l, body_px, Color::rgb(0xEE, 0xEE, 0xF0), y);
    }
}

/// The app icon (title bar / taskbar): a slanted white keycap with a "K" on a dark
/// rounded square, drawn with the same renderer. Returns straight (non-premultiplied)
/// RGBA bytes for `winit::window::Icon`.
pub fn app_icon(size: u32) -> Option<Vec<u8>> {
    let s = size as f32;
    let mut pm = Pixmap::new(size, size)?;
    let mut fill = |path: &Path, c: Color| {
        let mut p = Paint::default();
        p.set_color(sk(c, 1.0));
        p.anti_alias = true;
        pm.fill_path(path, &p, FillRule::Winding, Transform::identity(), None);
    };
    let rrect = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        let mut pb = PathBuilder::new();
        crate::layout::rounded_rect(&mut pb, x, y, w, h, (r, r), (r, r));
        pb.finish()
    };
    if let Some(bg) = rrect(0.0, 0.0, s, s, s * 0.22) {
        fill(&bg, Color::rgb(0x16, 0x16, 0x1C));
    }
    let t = 12f32.to_radians().tan();
    let (kx, ky, kw, kh) = (s * 0.17, s * 0.17, s * 0.66, s * 0.66);
    let skew = Transform::from_row(1.0, 0.0, -t, 1.0, t * (ky + kh / 2.0), 0.0);
    if let Some(cap) = rrect(kx, ky, kw, kh, s * 0.12).and_then(|p| p.transform(skew)) {
        fill(&cap, Color::rgb(0xFF, 0xFF, 0xFF));
    }
    let text = TextEngine::new(800.0, 100.0);
    if let Some(k) = text.path("K", s * 0.52) {
        let b = k.bounds();
        let (cx, cy) = (kx + kw / 2.0, ky + kh / 2.0);
        if let Some(k) = k.transform(Transform::from_translate(cx - (b.left() + b.width() / 2.0), cy - (b.top() + b.height() / 2.0))) {
            fill(&k, Color::rgb(0x14, 0x14, 0x18));
        }
    }
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for px in pm.pixels() {
        let c = px.demultiply();
        out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some(out)
}

/// Copy the tiny-skia pixmap (premultiplied RGBA, fully opaque here) into a softbuffer
/// buffer (0x00RRGGBB).
pub fn blit(pm: &Pixmap, out: &mut [u32]) {
    for (dst, px) in out.iter_mut().zip(pm.pixels()) {
        *dst = ((px.red() as u32) << 16) | ((px.green() as u32) << 8) | px.blue() as u32;
    }
}
