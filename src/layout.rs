//! Turns the config (grid units) into screen-space vector paths for the current
//! window size. Rebuilt only when the window is resized or the config changes;
//! every frame just paints these cached paths.

use tiny_skia::{Path, PathBuilder, Transform};

use crate::config::Config;
use crate::input::vk_from_name;
use crate::render::TextEngine;

/// Style sizes (outline thickness, corner radius) are specified for a 1x1 key that is
/// this many pixels tall, then scaled with the layout.
const REF_UNIT_PX: f32 = 64.0;

/// Something selectable in the overlay while the Settings window is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sel {
    /// Index into `Config::keys`.
    Key(usize),
    Mouse,
}

pub struct KeyGeom {
    /// Index into `Config::keys`.
    pub index: usize,
    pub slot: usize,
    pub body: Path,
    pub label: Option<Path>,
}

pub struct MouseGeom {
    pub body: Path,
    pub left: Path,
    pub right: Path,
    pub seams: Path,
    pub wheel: Path,
    pub arrow_up: Path,
    pub arrow_down: Path,
    pub slot_left: usize,
    pub slot_right: usize,
    pub slot_middle: usize,
}

pub struct Layout {
    pub keys: Vec<KeyGeom>,
    pub mouse: Option<MouseGeom>,
    pub stroke_px: f32,
    /// Grid-unit -> pixel mapping used for this layout (kept fixed while dragging).
    pub fit: Fit,
    /// tan(slant angle).
    pub t: f32,
}

impl Layout {
    /// Which element is under pixel (x, y)? Accounts for the slant.
    pub fn hit_test(&self, cfg: &Config, x: f32, y: f32) -> Option<Sel> {
        let f = self.fit;
        let inside = |rx: f32, ry: f32, rw: f32, rh: f32| {
            let cy = f.y(ry + rh / 2.0);
            let ux = (x + self.t * (y - cy) - f.ox) / f.s;
            let uy = (y - f.oy) / f.s;
            ux >= rx && ux <= rx + rw && uy >= ry && uy <= ry + rh
        };
        let m = &cfg.mouse;
        if m.enabled && inside(m.x, m.y, m.w, m.h) {
            return Some(Sel::Mouse);
        }
        cfg.keys
            .iter()
            .enumerate()
            .rev()
            .find(|(_, k)| k.enabled && inside(k.x, k.y, k.w, k.h))
            .map(|(i, _)| Sel::Key(i))
    }
}

/// Rounded rectangle with separate (elliptical) radii for the top and bottom corners.
pub(crate) fn rounded_rect(pb: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, top: (f32, f32), bot: (f32, f32)) {
    const K: f32 = 0.552_284_8; // cubic Bezier circle constant
    let (trx, tr_y) = (top.0.min(w / 2.0), top.1.min(h / 2.0));
    let (brx, bry) = (bot.0.min(w / 2.0), bot.1.min(h / 2.0));
    let (r, b) = (x + w, y + h);
    pb.move_to(x + trx, y);
    pb.line_to(r - trx, y);
    pb.cubic_to(r - trx + K * trx, y, r, y + tr_y - K * tr_y, r, y + tr_y);
    pb.line_to(r, b - bry);
    pb.cubic_to(r, b - bry + K * bry, r - brx + K * brx, b, r - brx, b);
    pb.line_to(x + brx, b);
    pb.cubic_to(x + brx - K * brx, b, x, b - bry + K * bry, x, b - bry);
    pb.line_to(x, y + tr_y);
    pb.cubic_to(x, y + tr_y - K * tr_y, x + trx - K * trx, y, x + trx, y);
    pb.close();
}

/// Horizontal skew around the horizontal center line `cy`: the top leans right for a
/// positive angle, the bottom leans left, and the center stays put.
fn skew(t: f32, cy: f32) -> Transform {
    Transform::from_row(1.0, 0.0, -t, 1.0, t * cy, 0.0)
}

#[derive(Debug, Clone, Copy)]
pub struct Fit {
    /// Pixels per grid unit.
    pub s: f32,
    pub ox: f32,
    pub oy: f32,
}

impl Fit {
    fn x(&self, u: f32) -> f32 {
        self.ox + u * self.s
    }
    fn y(&self, u: f32) -> f32 {
        self.oy + u * self.s
    }
}

/// `fixed`: reuse this fit instead of auto-fitting (used while dragging so the layout
/// doesn't rescale under the cursor).
pub fn build(cfg: &Config, text: &TextEngine, slots: &[i32], win_w: u32, win_h: u32, fixed: Option<Fit>) -> Layout {
    let st = &cfg.style;
    let t = st.slant_angle.to_radians().tan();
    let slot_of = |vk: i32| slots.iter().position(|&v| v == vk).unwrap_or(usize::MAX);

    // Bounding box (grid units) of everything enabled, including the slant overhang.
    let mut rects: Vec<(f32, f32, f32, f32)> =
        cfg.keys.iter().filter(|k| k.enabled).map(|k| (k.x, k.y, k.w, k.h)).collect();
    if cfg.mouse.enabled {
        let m = &cfg.mouse;
        rects.push((m.x, m.y, m.w, m.h));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y, w, h) in &rects {
        let over = (h / 2.0 * t).abs();
        x0 = x0.min(x - over);
        x1 = x1.max(x + w + over);
        y0 = y0.min(y);
        y1 = y1.max(y + h);
    }
    if rects.is_empty() {
        (x0, y0, x1, y1) = (0.0, 0.0, 1.0, 1.0);
    }
    let pad = cfg.window.padding.max(0.0);
    let (bw, bh) = (x1 - x0 + 2.0 * pad, y1 - y0 + 2.0 * pad);
    let s = (win_w as f32 / bw).min(win_h as f32 / bh).max(0.01);
    let fit = fixed.unwrap_or(Fit {
        s,
        ox: (win_w as f32 - bw * s) / 2.0 - (x0 - pad) * s,
        oy: (win_h as f32 - bh * s) / 2.0 - (y0 - pad) * s,
    });
    let s = fit.s;
    let px = s / REF_UNIT_PX; // style pixels -> screen pixels
    let radius = st.corner_radius * px;

    let mut keys = Vec::new();
    for (index, k) in cfg.keys.iter().enumerate().filter(|(_, k)| k.enabled) {
        let (x, y, w, h) = (fit.x(k.x), fit.y(k.y), k.w * s, k.h * s);
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let mut pb = PathBuilder::new();
        rounded_rect(&mut pb, x, y, w, h, (radius, radius), (radius, radius));
        let Some(body) = pb.finish().and_then(|p| p.transform(skew(t, cy))) else { continue };

        // Label: em size from key height, shrunk to fit the key width, visually centered.
        let mut em = h * st.font_size;
        let max_w = w * 0.82 - h * t.abs() * 0.3;
        let tw = text.width(&k.label, em);
        if tw > max_w && tw > 0.0 {
            em *= max_w / tw;
        }
        let label = text.path(&k.label, em).and_then(|p| {
            let b = p.bounds();
            let (bx, by) = (b.left() + b.width() / 2.0, b.top() + b.height() / 2.0);
            p.transform(Transform::from_translate(cx - bx, cy - by))
        });
        let slot = vk_from_name(&k.key).map(slot_of).unwrap_or(usize::MAX);
        keys.push(KeyGeom { index, slot, body, label });
    }

    let mouse = cfg.mouse.enabled.then(|| {
        let m = &cfg.mouse;
        build_mouse(fit.x(m.x), fit.y(m.y), m.w * s, m.h * s, t, slot_of(0x01), slot_of(0x02), slot_of(0x04))
    });

    Layout { keys, mouse: mouse.flatten(), stroke_px: st.outline_thickness * px, fit, t }
}

/// Mouse graphic: dome-topped body, left/right button zones split at 40% height, a pill
/// shaped wheel on the center seam with up/down arrows inside it. Skewed like the keys.
#[allow(clippy::too_many_arguments)]
fn build_mouse(x: f32, y: f32, w: f32, h: f32, t: f32, sl: usize, sr: usize, sm: usize) -> Option<MouseGeom> {
    const K: f32 = 0.552_284_8;
    let cx = x + w / 2.0;
    let sk = skew(t, y + h / 2.0);
    let top = (w * 0.5, (h * 0.32).min(w * 0.6));
    let bot = (w * 0.5, (h * 0.36).min(w * 0.7));
    let split = y + h * 0.40;
    let fin = |pb: PathBuilder| pb.finish().and_then(|p| p.transform(sk));

    let mut pb = PathBuilder::new();
    rounded_rect(&mut pb, x, y, w, h, top, bot);
    let body = fin(pb)?;

    // Left zone: top-left quarter of the dome down to the split line.
    let (rx, ry) = (top.0.min(w / 2.0), top.1.min(split - y));
    let mut pb = PathBuilder::new();
    pb.move_to(cx, y);
    pb.line_to(x + rx, y);
    pb.cubic_to(x + rx - K * rx, y, x, y + ry - K * ry, x, y + ry);
    pb.line_to(x, split);
    pb.line_to(cx, split);
    pb.close();
    let left = fin(pb)?;
    // Right zone: mirror image.
    let r = x + w;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, y);
    pb.line_to(r - rx, y);
    pb.cubic_to(r - rx + K * rx, y, r, y + ry - K * ry, r, y + ry);
    pb.line_to(r, split);
    pb.line_to(cx, split);
    pb.close();
    let right = fin(pb)?;

    let mut pb = PathBuilder::new();
    pb.move_to(cx, y);
    pb.line_to(cx, split);
    pb.move_to(x, split);
    pb.line_to(r, split);
    let seams = fin(pb)?;

    // Wheel.
    let (ww, wh) = (w * 0.2, h * 0.26);
    let (wx, wy) = (cx - ww / 2.0, y + h * 0.08);
    let mut pb = PathBuilder::new();
    rounded_rect(&mut pb, wx, wy, ww, wh, (ww / 2.0, ww / 2.0), (ww / 2.0, ww / 2.0));
    let wheel = fin(pb)?;

    // Arrows inside the wheel.
    let (aw, ah) = (ww * 0.52, ww * 0.34);
    let tri = |ay: f32, up: bool| {
        let (tip, base) = if up { (ay - ah / 2.0, ay + ah / 2.0) } else { (ay + ah / 2.0, ay - ah / 2.0) };
        let mut pb = PathBuilder::new();
        pb.move_to(cx, tip);
        pb.line_to(cx + aw / 2.0, base);
        pb.line_to(cx - aw / 2.0, base);
        pb.close();
        fin(pb)
    };
    let arrow_up = tri(wy + wh * 0.3, true)?;
    let arrow_down = tri(wy + wh * 0.7, false)?;

    Some(MouseGeom {
        body,
        left,
        right,
        seams,
        wheel,
        arrow_up,
        arrow_down,
        slot_left: sl,
        slot_right: sr,
        slot_middle: sm,
    })
}
