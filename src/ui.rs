//! The "KeySlant Settings" window: a small immediate-mode UI drawn with tiny-skia.
//!
//! Every frame the whole window is laid out and drawn; widgets check the pending mouse /
//! typing input while drawing and edit the `Config` in place. The caller applies the
//! edited config to the overlay live. Nothing is written to disk unless the user clicks
//! Save (handled by the caller).
//!
//! Keyboard input here is ordinary typing into OUR OWN focused window (e.g. renaming a
//! key label). It is used only to edit the text field and is never recorded.

use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::config::{Color, Config, KeyCfg, ScrollMode};
use crate::input::vk_from_name;
use crate::layout::{rounded_rect, Sel};
use crate::render::TextEngine;

/// Logical size of the settings window.
pub const WIN_W: f64 = 820.0;
pub const WIN_H: f64 = 640.0;

const BG: Color = Color::rgb(0x14, 0x14, 0x1A);
const PANEL: Color = Color::rgb(0x1E, 0x1E, 0x27);
const PANEL2: Color = Color::rgb(0x2A, 0x2A, 0x36);
const BORDER: Color = Color::rgb(0x3C, 0x3C, 0x4C);
const TEXT: Color = Color::rgb(0xEC, 0xEC, 0xF2);
const DIM: Color = Color::rgb(0x9A, 0x9A, 0xAD);
const ACCENT: Color = crate::render::EDIT_ACCENT;
const ACCENT_HI: Color = Color::rgb(0x6A, 0xEA, 0xD9);
const ON_ACCENT: Color = Color::rgb(0x0C, 0x1C, 0x1A);
const DANGER: Color = Color::rgb(0xFF, 0x5A, 0x6A);

const PRESETS: [Color; 8] = [
    Color::rgb(0xFF, 0xFF, 0xFF),
    Color::rgb(0x14, 0x14, 0x18),
    Color::rgb(0xFF, 0x5A, 0x6A),
    Color::rgb(0xFF, 0xB0, 0x3B),
    Color::rgb(0xFF, 0xE1, 0x4D),
    Color::rgb(0x38, 0xD9, 0xC4),
    Color::rgb(0x4D, 0x9D, 0xFF),
    Color::rgb(0xB0, 0x7C, 0xFF),
];
const BG_PRESETS: [Color; 5] = [
    Color::rgb(0x00, 0xFF, 0x00),
    Color::rgb(0x00, 0x00, 0x00),
    Color::rgb(0x00, 0x00, 0xFF),
    Color::rgb(0xFF, 0x00, 0xFF),
    Color::rgb(0x14, 0x14, 0x1A),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Keys,
    Style,
    Window,
}

#[derive(Debug, Clone)]
pub enum Typed {
    Char(char),
    Backspace,
    Enter,
    Escape,
}

/// Input gathered from window events since the last frame.
#[derive(Default)]
pub struct UiInput {
    /// Cursor position in physical pixels.
    pub cursor: (f32, f32),
    /// Left button went down since the last frame.
    pub pressed: bool,
    /// Left button is currently held.
    pub down: bool,
    pub typed: Vec<Typed>,
}

pub enum Action {
    Save,
    Revert,
    Defaults,
}

pub struct Settings {
    pub tab: Tab,
    pub selected: Option<Sel>,
    pub status: String,
    pub input: UiInput,
    focus: Option<u64>,
    buf: String,
    active: Option<u64>,
    text: TextEngine,
    bold: TextEngine,
}

/// Small stable id for a widget (FNV-1a), optionally mixed with an index.
fn wid(name: &str, n: usize) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in name.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h ^ (n as u64).wrapping_mul(0x9E3779B97F4A7C15)
}

struct Ctx<'a> {
    pm: &'a mut Pixmap,
    k: f32,
    mx: f32,
    my: f32,
    pressed: bool,
    down: bool,
    click_used: bool,
    typed: Vec<Typed>,
    focus: &'a mut Option<u64>,
    buf: &'a mut String,
    active: &'a mut Option<u64>,
    text: &'a TextEngine,
    bold: &'a TextEngine,
    changed: bool,
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a));
    p.anti_alias = true;
    p
}

impl Ctx<'_> {
    fn rr_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
        let k = self.k;
        let mut pb = PathBuilder::new();
        rounded_rect(&mut pb, x * k, y * k, w * k, h * k, (r * k, r * k), (r * k, r * k));
        pb.finish()
    }
    fn rr(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        if let Some(p) = self.rr_path(x, y, w, h, r) {
            self.pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
        }
    }
    fn rr_line(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color, width: f32) {
        if let Some(p) = self.rr_path(x, y, w, h, r) {
            let st = Stroke { width: width * self.k, ..Stroke::default() };
            self.pm.stroke_path(&p, &paint(c), &st, Transform::identity(), None);
        }
    }
    fn engine(&self, bold: bool) -> &TextEngine {
        if bold { self.bold } else { self.text }
    }
    fn text_w(&self, s: &str, size: f32, bold: bool) -> f32 {
        self.engine(bold).width(s, size * self.k) / self.k
    }
    /// Draw text with its left edge at `x`, vertically centered on `cy`.
    fn text_at(&mut self, x: f32, cy: f32, s: &str, size: f32, c: Color, bold: bool) {
        let px = size * self.k;
        let path = self
            .engine(bold)
            .path(s, px)
            .and_then(|p| p.transform(Transform::from_translate(x * self.k, cy * self.k + px * 0.36)));
        if let Some(p) = path {
            self.pm.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None);
        }
    }
    fn text_center(&mut self, x: f32, y: f32, w: f32, h: f32, s: &str, size: f32, c: Color, bold: bool) {
        let mut size = size;
        let tw = self.text_w(s, size, bold);
        if tw > w - 4.0 && tw > 0.0 {
            size *= (w - 4.0) / tw;
        }
        let tw = self.text_w(s, size, bold);
        self.text_at(x + (w - tw) / 2.0, y + h / 2.0, s, size, c, bold);
    }
    /// Shorten `s` from the left with "..." so it fits in `max_w`.
    fn fit_left(&self, s: &str, size: f32, max_w: f32) -> String {
        if self.text_w(s, size, false) <= max_w {
            return s.to_string();
        }
        let chars: Vec<char> = s.chars().collect();
        for start in 1..chars.len() {
            let t: String = std::iter::once("...".to_string()).chain(std::iter::once(chars[start..].iter().collect())).collect();
            if self.text_w(&t, size, false) <= max_w {
                return t;
            }
        }
        String::new()
    }
    fn hover(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.mx >= x && self.mx <= x + w && self.my >= y && self.my <= y + h
    }
    fn click(&mut self, x: f32, y: f32, w: f32, h: f32) -> bool {
        if self.pressed && !self.click_used && self.hover(x, y, w, h) {
            self.click_used = true;
            true
        } else {
            false
        }
    }

    // ---------------------------------------------------------------- widgets

    fn button(&mut self, x: f32, y: f32, w: f32, h: f32, label: &str, kind: Btn) -> bool {
        let hov = self.hover(x, y, w, h);
        let clicked = self.click(x, y, w, h);
        let (fill, txt) = match kind {
            Btn::Primary | Btn::Active => (if hov { ACCENT_HI } else { ACCENT }, ON_ACCENT),
            Btn::Danger => (if hov { DANGER } else { PANEL2 }, if hov { ON_ACCENT } else { DANGER }),
            Btn::Normal => (if hov { BORDER } else { PANEL2 }, TEXT),
        };
        self.rr(x, y, w, h, 6.0, fill);
        self.text_center(x, y, w, h, label, 13.0, txt, true);
        clicked
    }

    fn toggle(&mut self, x: f32, y: f32, label: &str, value: &mut bool) -> bool {
        let lw = self.text_w(label, 13.0, false);
        let clicked = self.click(x, y, 50.0 + lw, 22.0);
        if clicked {
            *value = !*value;
            self.changed = true;
        }
        let on = *value;
        self.rr(x, y + 1.0, 38.0, 20.0, 10.0, if on { ACCENT } else { PANEL2 });
        if !on {
            self.rr_line(x, y + 1.0, 38.0, 20.0, 10.0, BORDER, 1.0);
        }
        self.rr(if on { x + 20.0 } else { x + 3.0 }, y + 4.0, 14.0, 14.0, 7.0, if on { ON_ACCENT } else { DIM });
        self.text_at(x + 48.0, y + 11.0, label, 13.0, TEXT, false);
        clicked
    }

    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, id: u64, x: f32, y: f32, w: f32, label: &str, value: &mut f32, min: f32, max: f32, step: f32, unit: &str, decimals: usize) -> bool {
        self.text_at(x, y + 8.0, label, 13.0, DIM, false);
        let vs = format!("{:.*}{unit}", decimals, *value);
        let vw = self.text_w(&vs, 13.0, true);
        self.text_at(x + w - vw, y + 8.0, &vs, 13.0, TEXT, true);

        let (ty, th) = (y + 24.0, 4.0);
        if self.click(x - 4.0, y + 16.0, w + 8.0, 22.0) {
            *self.active = Some(id);
        }
        let mut changed = false;
        if *self.active == Some(id) {
            let t = ((self.mx - x) / w).clamp(0.0, 1.0);
            let mut v = min + t * (max - min);
            v = ((v / step).round() * step).clamp(min, max);
            if (v - *value).abs() > f32::EPSILON {
                *value = v;
                changed = true;
                self.changed = true;
            }
            if !self.down {
                *self.active = None;
            }
        }
        let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
        self.rr(x, ty, w, th, 2.0, PANEL2);
        self.rr(x, ty, w * t, th, 2.0, ACCENT);
        let kx = x + w * t;
        let hot = *self.active == Some(id) || self.hover(x - 4.0, y + 16.0, w + 8.0, 22.0);
        self.rr(kx - 7.0, ty - 5.0, 14.0, 14.0, 7.0, if hot { ACCENT_HI } else { TEXT });
        changed
    }

    #[allow(clippy::too_many_arguments)]
    fn stepper(&mut self, x: f32, y: f32, label: &str, value: &mut f32, step: f32, min: f32, max: f32, decimals: usize) -> bool {
        self.text_at(x, y + 12.0, label, 13.0, DIM, false);
        let bx = x + 56.0;
        let mut changed = false;
        if self.button(bx, y, 26.0, 24.0, "-", Btn::Normal) {
            *value = (((*value - step) / step).round() * step).max(min);
            changed = true;
        }
        self.rr(bx + 30.0, y, 64.0, 24.0, 5.0, PANEL);
        let s = format!("{:.*}", decimals, *value);
        self.text_center(bx + 30.0, y, 64.0, 24.0, &s, 13.0, TEXT, true);
        if self.button(bx + 98.0, y, 26.0, 24.0, "+", Btn::Normal) {
            *value = (((*value + step) / step).round() * step).min(max);
            changed = true;
        }
        if changed {
            *value = (*value * 1000.0).round() / 1000.0;
            self.changed = true;
        }
        changed
    }

    fn segmented(&mut self, x: f32, y: f32, w: f32, opts: &[&str], sel: &mut usize) -> bool {
        let n = opts.len() as f32;
        let bw = w / n;
        let mut changed = false;
        self.rr(x, y, w, 28.0, 6.0, PANEL2);
        for (i, o) in opts.iter().enumerate() {
            let bx = x + bw * i as f32;
            if self.click(bx, y, bw, 28.0) && *sel != i {
                *sel = i;
                changed = true;
                self.changed = true;
            }
            if *sel == i {
                self.rr(bx + 2.0, y + 2.0, bw - 4.0, 24.0, 5.0, ACCENT);
            }
            self.text_center(bx, y, bw, 28.0, o, 13.0, if *sel == i { ON_ACCENT } else { TEXT }, true);
        }
        changed
    }

    /// Single-line text field. Returns true when the text changed (live while typing).
    fn text_field(&mut self, id: u64, x: f32, y: f32, w: f32, h: f32, value: &mut String, max_chars: usize) -> bool {
        let was_focused = *self.focus == Some(id);
        if self.click(x, y, w, h) {
            if !was_focused {
                *self.focus = Some(id);
                *self.buf = value.clone();
            }
        } else if was_focused && self.pressed && !self.hover(x, y, w, h) {
            *self.focus = None;
        }
        let focused = *self.focus == Some(id);
        let mut changed = false;
        if focused {
            for t in std::mem::take(&mut self.typed) {
                match t {
                    Typed::Char(c) => {
                        if self.buf.chars().count() < max_chars {
                            self.buf.push(c);
                        }
                    }
                    Typed::Backspace => {
                        self.buf.pop();
                    }
                    Typed::Enter | Typed::Escape => *self.focus = None,
                }
            }
            if *value != *self.buf {
                *value = self.buf.clone();
                changed = true;
            }
        }
        self.rr(x, y, w, h, 5.0, PANEL2);
        self.rr_line(x, y, w, h, 5.0, if focused { ACCENT } else { BORDER }, 1.0);
        let shown = if focused { self.buf.clone() } else { value.clone() };
        self.text_at(x + 8.0, y + h / 2.0, &shown, 13.0, TEXT, false);
        if focused {
            let tw = self.text_w(&shown, 13.0, false);
            self.rr(x + 9.0 + tw, y + 6.0, 1.5, h - 12.0, 0.5, ACCENT);
        }
        changed
    }

    /// Label, swatch, hex field and preset swatches. Height ~60.
    #[allow(clippy::too_many_arguments)]
    fn color_row(&mut self, id: u64, x: f32, y: f32, label: &str, c: &mut Color, presets: &[Color]) -> bool {
        self.text_at(x, y + 8.0, label, 13.0, DIM, false);
        let sy = y + 20.0;
        self.rr(x, sy, 30.0, 30.0, 6.0, *c);
        self.rr_line(x, sy, 30.0, 30.0, 6.0, BORDER, 1.0);
        let mut hex = c.to_hex();
        let mut changed = false;
        if self.text_field(id, x + 40.0, sy, 96.0, 30.0, &mut hex, 9) {
            if let Ok(nc) = Color::try_from(hex) {
                if nc != *c {
                    *c = nc;
                    changed = true;
                }
            }
        }
        for (i, p) in presets.iter().enumerate() {
            let px = x + 148.0 + i as f32 * 27.0;
            if self.click(px, sy + 4.0, 22.0, 22.0) && *c != *p {
                *c = *p;
                changed = true;
            }
            self.rr(px, sy + 4.0, 22.0, 22.0, 5.0, *p);
            let sel = *c == *p;
            self.rr_line(px, sy + 4.0, 22.0, 22.0, 5.0, if sel { ACCENT } else { BORDER }, if sel { 2.0 } else { 1.0 });
        }
        if changed {
            *self.focus = if *self.focus == Some(id) { None } else { *self.focus };
            self.changed = true;
        }
        changed
    }
}

#[derive(Clone, Copy)]
enum Btn {
    Normal,
    Primary,
    Danger,
    Active,
}

/// One key of the picker keyboard: label, config key name, position/width in picker units.
struct PickKey {
    label: &'static str,
    name: &'static str,
    x: f32,
    y: f32,
    w: f32,
}

const fn pk(label: &'static str, name: &'static str, x: f32, y: f32, w: f32) -> PickKey {
    PickKey { label, name, x, y, w }
}

fn picker_keys() -> Vec<PickKey> {
    let mut v = vec![pk("Esc", "Esc", 0.0, 0.0, 1.0)];
    for (i, n) in ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"].iter().enumerate() {
        let group = (i / 4) as f32;
        v.push(pk(n, n, 2.0 + i as f32 + group * 0.5, 0.0, 1.0));
    }
    // Number row
    let y = 1.25;
    v.push(pk("`", "Grave", 0.0, y, 1.0));
    for (i, n) in ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"].iter().enumerate() {
        v.push(pk(n, n, 1.0 + i as f32, y, 1.0));
    }
    v.push(pk("-", "Minus", 11.0, y, 1.0));
    v.push(pk("=", "Equals", 12.0, y, 1.0));
    v.push(pk("Bksp", "Backspace", 13.0, y, 2.0));
    // QWERTY row
    let y = 2.25;
    v.push(pk("Tab", "Tab", 0.0, y, 1.5));
    for (i, n) in ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"].iter().enumerate() {
        v.push(pk(n, n, 1.5 + i as f32, y, 1.0));
    }
    v.push(pk("[", "LBracket", 11.5, y, 1.0));
    v.push(pk("]", "RBracket", 12.5, y, 1.0));
    v.push(pk("\\", "Backslash", 13.5, y, 1.5));
    // Home row
    let y = 3.25;
    v.push(pk("Caps", "CapsLock", 0.0, y, 1.75));
    for (i, n) in ["A", "S", "D", "F", "G", "H", "J", "K", "L"].iter().enumerate() {
        v.push(pk(n, n, 1.75 + i as f32, y, 1.0));
    }
    v.push(pk(";", "Semicolon", 10.75, y, 1.0));
    v.push(pk("'", "Quote", 11.75, y, 1.0));
    v.push(pk("Enter", "Enter", 12.75, y, 2.25));
    // Shift row
    let y = 4.25;
    v.push(pk("Shift", "Shift", 0.0, y, 2.25));
    for (i, n) in ["Z", "X", "C", "V", "B", "N", "M"].iter().enumerate() {
        v.push(pk(n, n, 2.25 + i as f32, y, 1.0));
    }
    v.push(pk(",", "Comma", 9.25, y, 1.0));
    v.push(pk(".", "Period", 10.25, y, 1.0));
    v.push(pk("/", "Slash", 11.25, y, 1.0));
    v.push(pk("RShift", "RShift", 12.25, y, 2.75));
    // Bottom row
    let y = 5.25;
    v.push(pk("Ctrl", "Ctrl", 0.0, y, 1.25));
    v.push(pk("Win", "Win", 1.25, y, 1.25));
    v.push(pk("Alt", "Alt", 2.5, y, 1.25));
    v.push(pk("Space", "Space", 3.75, y, 6.25));
    v.push(pk("RAlt", "RAlt", 10.0, y, 1.25));
    v.push(pk("RCtrl", "RCtrl", 13.75, y, 1.25));
    // Navigation + arrows
    v.push(pk("Ins", "Insert", 15.4, 1.25, 1.0));
    v.push(pk("Home", "Home", 16.4, 1.25, 1.0));
    v.push(pk("PgUp", "PageUp", 17.4, 1.25, 1.0));
    v.push(pk("Del", "Delete", 15.4, 2.25, 1.0));
    v.push(pk("End", "End", 16.4, 2.25, 1.0));
    v.push(pk("PgDn", "PageDown", 17.4, 2.25, 1.0));
    v.push(pk("Up", "Up", 16.4, 4.25, 1.0));
    v.push(pk("Left", "Left", 15.4, 5.25, 1.0));
    v.push(pk("Down", "Down", 16.4, 5.25, 1.0));
    v.push(pk("Right", "Right", 17.4, 5.25, 1.0));
    // Mouse buttons (as keycaps)
    for (i, (l, n)) in [("LMB", "Mouse1"), ("RMB", "Mouse2"), ("MMB", "Mouse3"), ("M4", "Mouse4"), ("M5", "Mouse5")].iter().enumerate() {
        v.push(pk(l, n, 18.8, 1.25 + i as f32, 1.4));
    }
    v
}

/// First free spot (in overlay grid units) for a new w x h key, scanning rows of the
/// existing layout from the top, left of the mouse graphic.
fn find_free(cfg: &Config, w: f32, h: f32) -> (f32, f32) {
    let mut rects: Vec<(f32, f32, f32, f32)> =
        cfg.keys.iter().filter(|k| k.enabled).map(|k| (k.x, k.y, k.w, k.h)).collect();
    if rects.is_empty() {
        return (0.0, 0.0);
    }
    let m = &cfg.mouse;
    let keys_right = rects.iter().map(|r| r.0 + r.2).fold(0.0f32, f32::max);
    let mut limit = if m.enabled && m.x > w { m.x - 0.25 } else { keys_right.max(8.0) };
    if m.enabled {
        rects.push((m.x, m.y, m.w, m.h));
    }
    if limit < w {
        limit = w + 0.1;
    }
    let top = rects.iter().map(|r| r.1).fold(f32::MAX, f32::min);
    let free = |x: f32, y: f32| {
        rects.iter().all(|&(rx, ry, rw, rh)| {
            x + w + 0.1 <= rx || rx + rw + 0.1 <= x || y + h + 0.1 <= ry || ry + rh + 0.1 <= y
        })
    };
    for row in 0..40 {
        let y = top + row as f32 * 1.15;
        let mut x = 0.0;
        while x + w <= limit + 1e-3 {
            if free(x, y) {
                return (x, y);
            }
            x += 0.575;
        }
    }
    (0.0, top - 1.15)
}

impl Settings {
    pub fn new() -> Settings {
        Settings {
            tab: Tab::Keys,
            selected: None,
            status: String::new(),
            input: UiInput::default(),
            focus: None,
            buf: String::new(),
            active: None,
            text: TextEngine::new(500.0, 100.0),
            bold: TextEngine::new(700.0, 100.0),
        }
    }

    /// True while a slider drag or text edit is in progress (needs continuous redraws).
    pub fn is_interacting(&self) -> bool {
        self.active.is_some() || self.focus.is_some()
    }

    /// Lay out, draw and handle input for one frame. Edits `cfg` in place.
    /// Returns (config changed, requested actions).
    pub fn frame(&mut self, pm: &mut Pixmap, k: f32, cfg: &mut Config, unsaved: bool, path: &str) -> (bool, Vec<Action>) {
        if let Some(Sel::Key(i)) = self.selected {
            if i >= cfg.keys.len() {
                self.selected = None;
            }
        }
        pm.fill(tiny_skia::Color::from_rgba8(BG.r, BG.g, BG.b, 255));
        let typed = std::mem::take(&mut self.input.typed);
        let pressed = std::mem::take(&mut self.input.pressed);
        let mut ctx = Ctx {
            pm,
            k,
            mx: self.input.cursor.0 / k,
            my: self.input.cursor.1 / k,
            pressed,
            down: self.input.down,
            click_used: false,
            typed,
            focus: &mut self.focus,
            buf: &mut self.buf,
            active: &mut self.active,
            text: &self.text,
            bold: &self.bold,
            changed: false,
        };
        let mut actions = Vec::new();

        // Header + tabs
        ctx.text_at(20.0, 28.0, "KeySlant Settings", 21.0, TEXT, true);
        for (i, (label, tab)) in [("Keys", Tab::Keys), ("Style", Tab::Style), ("Window & Mouse", Tab::Window)].iter().enumerate() {
            let w = if i == 2 { 140.0 } else { 90.0 };
            let x = [418.0, 514.0, 664.0][i];
            let kind = if self.tab == *tab { Btn::Active } else { Btn::Normal };
            if ctx.button(x, 12.0, w, 32.0, label, kind) {
                self.tab = *tab;
                *ctx.focus = None;
            }
        }

        match self.tab {
            Tab::Keys => keys_tab(&mut ctx, cfg, &mut self.selected),
            Tab::Style => style_tab(&mut ctx, cfg),
            Tab::Window => window_tab(&mut ctx, cfg, &mut self.selected),
        }

        // Footer
        let fy = 596.0;
        ctx.rr(0.0, fy - 10.0, WIN_W as f32, 1.0, 0.0, BORDER);
        if !self.status.is_empty() {
            let s = ctx.fit_left(&self.status, 12.0, 490.0);
            ctx.text_at(20.0, fy + 9.0, &s, 12.0, ACCENT, true);
        } else if unsaved {
            ctx.text_at(20.0, fy + 9.0, "Unsaved changes (live preview). Click Save to keep them.", 13.0, ACCENT, true);
        } else {
            let s = ctx.fit_left(&format!("Config: {path}"), 12.0, 485.0);
            ctx.text_at(20.0, fy + 9.0, &s, 12.0, DIM, false);
        }
        if ctx.button(520.0, fy - 4.0, 90.0, 32.0, "Defaults", Btn::Normal) {
            actions.push(Action::Defaults);
        }
        if ctx.button(618.0, fy - 4.0, 84.0, 32.0, "Revert", Btn::Normal) {
            actions.push(Action::Revert);
        }
        if ctx.button(710.0, fy - 4.0, 92.0, 32.0, "Save", if unsaved { Btn::Primary } else { Btn::Normal }) {
            actions.push(Action::Save);
        }

        // A click on empty space ends text editing.
        if ctx.pressed && !ctx.click_used {
            *ctx.focus = None;
        }
        (ctx.changed, actions)
    }
}

fn section(ctx: &mut Ctx, x: f32, y: f32, title: &str) {
    ctx.text_at(x, y, title, 15.0, TEXT, true);
}

fn keys_tab(ctx: &mut Ctx, cfg: &mut Config, selected: &mut Option<Sel>) {
    // ---- Picker keyboard
    let (ox, oy, unit) = (16.0, 62.0, 39.0);
    ctx.rr(8.0, 54.0, 804.0, 262.0, 10.0, PANEL);
    ctx.text_at(ox + 18.8 * unit, oy + 14.0, "MOUSE", 11.0, DIM, true);
    for p in picker_keys() {
        let vk = vk_from_name(p.name);
        let entry = cfg.keys.iter().position(|k| vk_from_name(&k.key) == vk);
        let (x, y, w, h) = (ox + p.x * unit, oy + p.y * unit, p.w * unit - 4.0, unit - 4.0);
        let shown = entry.is_some_and(|i| cfg.keys[i].enabled);
        let is_sel = entry.is_some() && entry.map(Sel::Key) == *selected;
        let hov = ctx.hover(x, y, w, h);
        if ctx.click(x, y, w, h) {
            match entry {
                Some(i) => {
                    cfg.keys[i].enabled = !cfg.keys[i].enabled;
                    *selected = Some(Sel::Key(i));
                }
                None => {
                    let kw = if p.w > 1.0 { (p.w * 0.8).max(1.0) } else { 1.0 };
                    let (nx, ny) = find_free(cfg, kw, 1.0);
                    cfg.keys.push(KeyCfg {
                        label: p.label.to_string(),
                        key: p.name.to_string(),
                        x: (nx * 100.0).round() / 100.0,
                        y: (ny * 100.0).round() / 100.0,
                        w: kw,
                        h: 1.0,
                        enabled: true,
                    });
                    *selected = Some(Sel::Key(cfg.keys.len() - 1));
                }
            }
            ctx.changed = true;
        }
        let fill = if shown { ACCENT } else if hov { BORDER } else { PANEL2 };
        ctx.rr(x, y, w, h, 5.0, fill);
        if entry.is_some() && !shown {
            ctx.rr_line(x, y, w, h, 5.0, DIM, 1.0);
        }
        if is_sel {
            ctx.rr_line(x - 2.0, y - 2.0, w + 4.0, h + 4.0, 7.0, TEXT, 2.0);
        }
        ctx.text_center(x, y, w, h, p.label, 12.0, if shown { ON_ACCENT } else { TEXT }, true);
    }

    // ---- Selected key editor
    let (px, py) = (8.0, 326.0);
    ctx.rr(px, py, 804.0, 252.0, 10.0, PANEL);
    let hint = |ctx: &mut Ctx, y: f32| {
        ctx.text_at(24.0, y, "Click keys above to show / hide them (teal = shown on the overlay).", 13.0, DIM, false);
        ctx.text_at(24.0, y + 22.0, "While this window is open, drag keys or the mouse in the KeySlant window to move them.", 13.0, DIM, false);
        ctx.text_at(24.0, y + 44.0, "Click an element in the KeySlant window to select it here. Changes preview live.", 13.0, DIM, false);
    };
    match *selected {
        Some(Sel::Key(i)) if i < cfg.keys.len() => {
            let title = format!("Selected key: {}", cfg.keys[i].key);
            section(ctx, 24.0, py + 24.0, &title);
            ctx.text_at(24.0, py + 58.0, "Label", 13.0, DIM, false);
            let mut label = cfg.keys[i].label.clone();
            if ctx.text_field(wid("label", i), 24.0, py + 70.0, 200.0, 30.0, &mut label, 12) {
                cfg.keys[i].label = label;
                ctx.changed = true;
            }
            let mut en = cfg.keys[i].enabled;
            ctx.toggle(24.0, py + 116.0, "Shown on overlay", &mut en);
            cfg.keys[i].enabled = en;
            if ctx.button(24.0, py + 150.0, 140.0, 30.0, "Remove key", Btn::Danger) {
                cfg.keys.remove(i);
                *selected = None;
                ctx.changed = true;
                hint(ctx, py + 200.0);
                return;
            }

            let key = &mut cfg.keys[i];
            let (sx, sy) = (300.0, py + 58.0);
            ctx.text_at(sx, sy, "Position & size (key units)", 13.0, DIM, false);
            ctx.stepper(sx, sy + 16.0, "X", &mut key.x, 0.05, -20.0, 60.0, 2);
            ctx.stepper(sx, sy + 48.0, "Y", &mut key.y, 0.05, -20.0, 60.0, 2);
            ctx.stepper(sx + 220.0, sy + 16.0, "Width", &mut key.w, 0.25, 0.5, 20.0, 2);
            ctx.stepper(sx + 220.0, sy + 48.0, "Height", &mut key.h, 0.25, 0.5, 10.0, 2);
            hint(ctx, py + 200.0);
        }
        Some(Sel::Mouse) => {
            section(ctx, 24.0, py + 24.0, "Selected: mouse graphic");
            mouse_geometry(ctx, cfg, 24.0, py + 52.0);
            hint(ctx, py + 200.0);
        }
        _ => {
            section(ctx, 24.0, py + 24.0, "No key selected");
            hint(ctx, py + 60.0);
            let shown = cfg.keys.iter().filter(|k| k.enabled).count();
            let s = format!("{shown} key(s) shown, {} in config.", cfg.keys.len());
            ctx.text_at(24.0, py + 140.0, &s, 13.0, TEXT, false);
            if ctx.button(24.0, py + 164.0, 150.0, 30.0, "Hide all keys", Btn::Normal) {
                cfg.keys.iter_mut().for_each(|k| k.enabled = false);
                ctx.changed = true;
            }
        }
    }
}

fn mouse_geometry(ctx: &mut Ctx, cfg: &mut Config, x: f32, y: f32) {
    let m = &mut cfg.mouse;
    ctx.text_at(x, y, "Mouse position & size (key units)", 13.0, DIM, false);
    ctx.stepper(x, y + 16.0, "X", &mut m.x, 0.05, -20.0, 60.0, 2);
    ctx.stepper(x, y + 48.0, "Y", &mut m.y, 0.05, -20.0, 60.0, 2);
    ctx.stepper(x + 190.0, y + 16.0, "Width", &mut m.w, 0.1, 0.5, 10.0, 2);
    ctx.stepper(x + 190.0, y + 48.0, "Height", &mut m.h, 0.1, 0.5, 10.0, 2);
}

fn style_tab(ctx: &mut Ctx, cfg: &mut Config) {
    let st = &mut cfg.style;
    ctx.rr(8.0, 54.0, 396.0, 524.0, 10.0, PANEL);
    ctx.rr(416.0, 54.0, 396.0, 524.0, 10.0, PANEL);

    let x = 24.0;
    section(ctx, x, 80.0, "Colors");
    ctx.color_row(wid("outline", 0), x, 100.0, "Outline", &mut st.outline_color, &PRESETS);
    ctx.color_row(wid("fill", 0), x, 168.0, "Pressed fill", &mut st.pressed_fill_color, &PRESETS);
    ctx.color_row(wid("ptext", 0), x, 236.0, "Pressed label", &mut st.pressed_text_color, &PRESETS);
    ctx.color_row(wid("itext", 0), x, 304.0, "Idle label", &mut st.idle_text_color, &PRESETS);

    section(ctx, x, 398.0, "Visibility");
    ctx.toggle(x, 416.0, "Show keys only while pressed", &mut st.show_only_when_pressed);
    ctx.toggle(x, 450.0, "Smooth edges (anti-aliasing)", &mut st.antialias);
    ctx.text_at(x, 490.0, "Turn smoothing off for perfectly clean chroma key edges.", 12.0, DIM, false);

    let (x, w) = (432.0, 360.0);
    section(ctx, x, 80.0, "Shape & animation");
    ctx.slider(wid("slant", 0), x, 96.0, w, "Slant", &mut st.slant_angle, -30.0, 30.0, 0.5, " deg", 1);
    ctx.slider(wid("thick", 0), x, 146.0, w, "Outline thickness", &mut st.outline_thickness, 0.0, 8.0, 0.25, " px", 2);
    ctx.slider(wid("radius", 0), x, 196.0, w, "Corner radius", &mut st.corner_radius, 0.0, 32.0, 0.5, " px", 1);
    let mut fade = st.fade_ms as f32;
    if ctx.slider(wid("fade", 0), x, 246.0, w, "Release fade", &mut fade, 0.0, 600.0, 10.0, " ms", 0) {
        st.fade_ms = fade.round() as u32;
    }
    section(ctx, x, 316.0, "Label font (Saira Italic)");
    ctx.slider(wid("fsize", 0), x, 332.0, w, "Size (fraction of key height)", &mut st.font_size, 0.15, 0.8, 0.01, "", 2);
    ctx.slider(wid("fweight", 0), x, 382.0, w, "Weight", &mut st.font_weight, 100.0, 900.0, 50.0, "", 0);
    ctx.slider(wid("fwidth", 0), x, 432.0, w, "Width", &mut st.font_width, 50.0, 125.0, 5.0, "", 0);
}

fn window_tab(ctx: &mut Ctx, cfg: &mut Config, selected: &mut Option<Sel>) {
    ctx.rr(8.0, 54.0, 396.0, 524.0, 10.0, PANEL);
    ctx.rr(416.0, 54.0, 396.0, 524.0, 10.0, PANEL);

    let (x, w) = (24.0, 360.0);
    let win = &mut cfg.window;
    section(ctx, x, 80.0, "Window");
    ctx.color_row(wid("bg", 0), x, 100.0, "Background (green = OBS Chroma Key)", &mut win.background_color, &BG_PRESETS);
    ctx.toggle(x, 166.0, "Always on top (also in the KeySlant menu)", &mut win.always_on_top);
    ctx.toggle(x, 194.0, "Show menu bar (M toggles it in KeySlant)", &mut win.show_menu);
    let mut fps = win.fps_cap as f32;
    if ctx.slider(wid("fps", 0), x, 226.0, w, "Max FPS (only while animating)", &mut fps, 10.0, 240.0, 1.0, "", 0) {
        win.fps_cap = fps.round() as u32;
    }
    let mut hz = win.poll_hz as f32;
    if ctx.slider(wid("hz", 0), x, 272.0, w, "Key polling rate", &mut hz, 30.0, 500.0, 10.0, " Hz", 0) {
        win.poll_hz = hz.round() as u32;
    }
    ctx.slider(wid("pad", 0), x, 318.0, w, "Padding around layout", &mut win.padding, 0.0, 2.0, 0.05, " keys", 2);
    section(ctx, x, 386.0, "Window size (pixels)");
    let (mut ww, mut wh) = (win.width as f32, win.height as f32);
    if ctx.stepper(x, 404.0, "Width", &mut ww, 20.0, 100.0, 3840.0, 0) {
        win.width = ww as u32;
    }
    if ctx.stepper(x, 436.0, "Height", &mut wh, 20.0, 60.0, 2160.0, 0) {
        win.height = wh as u32;
    }
    ctx.text_at(x, 480.0, "You can also drag the KeySlant window edges;", 12.0, DIM, false);
    ctx.text_at(x, 498.0, "the layout always scales to fit.", 12.0, DIM, false);
    section(ctx, x, 532.0, "OBS");
    ctx.text_at(x, 552.0, "Window Capture > [keyslant.exe]: KeySlant, then add", 12.0, DIM, false);
    ctx.text_at(x, 568.0, "a Chroma Key filter (Green). Don't minimize KeySlant.", 12.0, DIM, false);

    let x = 432.0;
    section(ctx, x, 80.0, "Mouse graphic");
    ctx.toggle(x, 98.0, "Show mouse (polls left / right / middle)", &mut cfg.mouse.enabled);
    ctx.text_at(x, 146.0, "Scroll indicator", 13.0, DIM, false);
    let mut mode = match cfg.mouse.scroll {
        ScrollMode::Off => 0,
        ScrollMode::Focused => 1,
        ScrollMode::RawInput => 2,
    };
    if ctx.segmented(x, 158.0, w, &["Off", "Focused only", "Raw input"], &mut mode) {
        cfg.mouse.scroll = [ScrollMode::Off, ScrollMode::Focused, ScrollMode::RawInput][mode];
    }
    let note: &[&str] = match cfg.mouse.scroll {
        ScrollMode::Off => &["No scroll arrows."],
        ScrollMode::Focused => &["Only reacts while KeySlant itself is focused,", "so it won't show scrolling in-game."],
        ScrollMode::RawInput => &[
            "Works in-game via Windows Raw Input (not a hook).",
            "Windows then sends all mouse packets to KeySlant;",
            "only the wheel is read. See README.",
        ],
    };
    for (i, l) in note.iter().enumerate() {
        ctx.text_at(x, 204.0 + i as f32 * 18.0, l, 12.0, DIM, false);
    }
    let mut flash = cfg.mouse.scroll_flash_ms as f32;
    if ctx.slider(wid("flash", 0), x, 262.0, w, "Scroll arrow flash", &mut flash, 0.0, 500.0, 10.0, " ms", 0) {
        cfg.mouse.scroll_flash_ms = flash.round() as u32;
    }
    mouse_geometry(ctx, cfg, x, 334.0);
    if ctx.button(x, 420.0, 170.0, 30.0, "Select mouse", Btn::Normal) {
        *selected = Some(Sel::Mouse);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_names_are_valid() {
        for p in picker_keys() {
            assert!(vk_from_name(p.name).is_some(), "picker key {} has unknown name {}", p.label, p.name);
        }
    }

    #[test]
    fn new_keys_avoid_existing_ones() {
        let cfg = crate::config::parse(crate::config::DEFAULT_CONFIG_TOML).unwrap();
        let (x, y) = find_free(&cfg, 1.0, 1.0);
        for k in cfg.keys.iter().filter(|k| k.enabled) {
            let overlap = x < k.x + k.w && k.x < x + 1.0 && y < k.y + k.h && k.y < y + 1.0;
            assert!(!overlap, "new key at ({x},{y}) overlaps {}", k.label);
        }
        assert!(x + 1.0 <= cfg.mouse.x, "new key should stay left of the mouse");
    }
}
