//! config.toml schema, parsing and validation. The file is only ever READ.

use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::input::{vk_from_name, MAX_SLOTS};

/// The shipped config.toml, embedded in the exe. Used when no config.toml exists,
/// so the built-in default is exactly the documented default file.
pub const DEFAULT_CONFIG_TOML: &str = include_str!("../config.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub window: WindowCfg,
    pub style: StyleCfg,
    pub mouse: MouseCfg,
    pub keys: Vec<KeyCfg>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowCfg {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub always_on_top: bool,
    pub fps_cap: u32,
    pub background_color: Color,
    pub poll_hz: u32,
    pub padding: f32,
    pub show_menu: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleCfg {
    pub outline_color: Color,
    pub outline_thickness: f32,
    pub pressed_fill_color: Color,
    pub pressed_text_color: Color,
    pub idle_text_color: Color,
    pub fade_ms: u32,
    pub slant_angle: f32,
    pub corner_radius: f32,
    pub show_only_when_pressed: bool,
    pub antialias: bool,
    pub font_size: f32,
    pub font_weight: f32,
    pub font_width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollMode {
    /// Scroll indicators disabled.
    Off,
    /// Wheel shown only while the KeySlant window itself has focus (normal window messages).
    Focused,
    /// Raw Input (RIDEV_INPUTSINK) on a private message-only window: works while the game
    /// has focus. Off by default, see README "Mouse wheel".
    RawInput,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MouseCfg {
    pub enabled: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub scroll: ScrollMode,
    pub scroll_flash_ms: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyCfg {
    pub label: String,
    pub key: String,
    pub x: f32,
    pub y: f32,
    #[serde(default = "one")]
    pub w: f32,
    #[serde(default = "one")]
    pub h: f32,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            window: WindowCfg::default(),
            style: StyleCfg::default(),
            mouse: MouseCfg::default(),
            keys: Vec::new(),
        }
    }
}

impl Default for WindowCfg {
    fn default() -> Self {
        WindowCfg {
            width: 640,
            height: 360,
            scale: 1.0,
            always_on_top: false,
            fps_cap: 60,
            background_color: Color::rgb(0x00, 0xFF, 0x00),
            poll_hz: 120,
            padding: 0.35,
            show_menu: true,
        }
    }
}

impl Default for StyleCfg {
    fn default() -> Self {
        StyleCfg {
            outline_color: Color::rgb(0xFF, 0xFF, 0xFF),
            outline_thickness: 2.0,
            pressed_fill_color: Color::rgb(0xFF, 0xFF, 0xFF),
            pressed_text_color: Color::rgb(0x14, 0x14, 0x18),
            idle_text_color: Color::rgb(0xFF, 0xFF, 0xFF),
            fade_ms: 80,
            slant_angle: 12.0,
            corner_radius: 8.0,
            show_only_when_pressed: false,
            antialias: true,
            font_size: 0.42,
            font_weight: 700.0,
            font_width: 100.0,
        }
    }
}

impl Default for MouseCfg {
    fn default() -> Self {
        MouseCfg {
            enabled: true,
            x: 7.85,
            y: 0.0,
            w: 2.2,
            h: 3.3,
            scroll: ScrollMode::Focused,
            scroll_flash_ms: 120,
        }
    }
}

/// sRGB color with alpha, written in config as "#RRGGBB", "#RRGGBBAA" or "#RGB".
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
}

impl TryFrom<String> for Color {
    type Error = String;
    fn try_from(s: String) -> Result<Color, String> {
        let hex = s.trim().trim_start_matches('#');
        let bad = || format!("invalid color \"{s}\" (expected \"#RRGGBB\", \"#RRGGBBAA\" or \"#RGB\")");
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
        match hex.len() {
            3 => {
                let n = |i: usize| u8::from_str_radix(&hex[i..i + 1], 16).map(|v| v * 17).map_err(|_| bad());
                Ok(Color { r: n(0)?, g: n(1)?, b: n(2)?, a: 255 })
            }
            6 => Ok(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: 255 }),
            8 => Ok(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: byte(6)? }),
            _ => Err(bad()),
        }
    }
}

/// Parse + validate config text. Errors are human-readable and include line numbers.
pub fn parse(text: &str) -> Result<Config, String> {
    let cfg: Config = toml::from_str(text).map_err(|e| e.to_string())?;
    validate(&cfg)?;
    Ok(cfg)
}

fn validate(cfg: &Config) -> Result<(), String> {
    let w = &cfg.window;
    if !(100..=8192).contains(&w.width) || !(50..=8192).contains(&w.height) {
        return Err("window.width must be 100..8192 and window.height 50..8192".into());
    }
    if !(w.scale > 0.05 && w.scale <= 10.0) {
        return Err("window.scale must be between 0.05 and 10".into());
    }
    if !(1..=240).contains(&w.fps_cap) {
        return Err("window.fps_cap must be 1..240".into());
    }
    if !(10..=1000).contains(&w.poll_hz) {
        return Err("window.poll_hz must be 10..1000".into());
    }
    let s = &cfg.style;
    if !(-60.0..=60.0).contains(&s.slant_angle) {
        return Err("style.slant_angle must be between -60 and 60 degrees".into());
    }
    if s.outline_thickness < 0.0 || s.corner_radius < 0.0 || s.font_size <= 0.0 {
        return Err("style.outline_thickness / corner_radius must be >= 0 and font_size > 0".into());
    }
    if cfg.mouse.enabled && (cfg.mouse.w <= 0.0 || cfg.mouse.h <= 0.0) {
        return Err("mouse.w and mouse.h must be > 0".into());
    }
    for (i, k) in cfg.keys.iter().enumerate() {
        if vk_from_name(&k.key).is_none() {
            return Err(format!(
                "keys[{i}] (label \"{}\"): unknown key name \"{}\". Examples: \"Q\", \"5\", \"Shift\", \"Ctrl\", \"Alt\", \"Space\", \"Tab\", \"CapsLock\", \"F1\", \"Mouse1\"..\"Mouse5\"",
                k.label, k.key
            ));
        }
        if k.w <= 0.0 || k.h <= 0.0 {
            return Err(format!("keys[{i}] (label \"{}\"): w and h must be > 0", k.label));
        }
    }
    let slots = whitelist(cfg).len();
    if slots > MAX_SLOTS {
        return Err(format!("too many distinct keys enabled ({slots}); the limit is {MAX_SLOTS}"));
    }
    Ok(())
}

/// The exact list of virtual-key codes that will be polled: every *enabled* key entry plus
/// Mouse1/2/3 when the mouse graphic is enabled. Duplicates share one slot.
pub fn whitelist(cfg: &Config) -> Vec<i32> {
    let mut out: Vec<i32> = Vec::new();
    let mut add = |vk: i32| {
        if !out.contains(&vk) {
            out.push(vk);
        }
    };
    for k in cfg.keys.iter().filter(|k| k.enabled) {
        if let Some(vk) = vk_from_name(&k.key) {
            add(vk);
        }
    }
    if cfg.mouse.enabled {
        add(0x01); // left
        add(0x02); // right
        add(0x04); // middle
    }
    out
}

fn fmt_f(v: f32) -> String {
    let mut t = format!("{:.3}", (v * 1000.0).round() / 1000.0);
    while t.ends_with('0') {
        t.pop();
    }
    if t.ends_with('.') {
        t.push('0');
    }
    if t == "-0.0" { "0.0".into() } else { t }
}

fn fmt_c(c: Color) -> String {
    if c.a == 255 {
        format!("\"#{:02X}{:02X}{:02X}\"", c.r, c.g, c.b)
    } else {
        format!("\"#{:02X}{:02X}{:02X}{:02X}\"", c.r, c.g, c.b, c.a)
    }
}

fn fmt_s(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

impl Color {
    /// "#RRGGBB" (or "#RRGGBBAA" when not opaque).
    pub fn to_hex(self) -> String {
        fmt_c(self).trim_matches('"').to_string()
    }
}

/// Serialize a config as commented TOML. Used ONLY by the Settings window's Save button.
pub fn to_toml(cfg: &Config) -> String {
    use std::fmt::Write;
    let (w, st, m) = (&cfg.window, &cfg.style, &cfg.mouse);
    let scroll = match m.scroll {
        ScrollMode::Off => "off",
        ScrollMode::Focused => "focused",
        ScrollMode::RawInput => "raw_input",
    };
    let mut s = String::new();
    let _ = write!(
        s,
        r##"# KeySlant configuration - saved from the Settings window (KeySlant menu bar > Settings).
# You can also edit this file by hand; KeySlant reloads it about once per second.
# Every option is explained in README.md. Colors: "#RRGGBB" or "#RRGGBBAA".

[window]
width = {}             # initial window size in pixels
height = {}
scale = {}             # multiplies width/height
always_on_top = {}     # also toggled from the KeySlant menu bar
fps_cap = {}           # max redraws per second (idle = no redraws)
background_color = {}  # #00FF00 for OBS Chroma Key
poll_hz = {}           # key polls per second (10..1000)
padding = {}           # empty space around the layout, in key units
show_menu = {}         # menu bar at the top of the KeySlant window (M toggles it)

[style]
outline_color = {}
outline_thickness = {}    # pixels at a 64 px key, scales with the layout
corner_radius = {}
pressed_fill_color = {}
pressed_text_color = {}
idle_text_color = {}
fade_ms = {}              # fade after release (0 = instant)
slant_angle = {}          # degrees, positive leans right
show_only_when_pressed = {}
antialias = {}            # false = hard edges (cleanest chroma key)
font_size = {}            # label size as a fraction of key height
font_weight = {}          # 100..900
font_width = {}           # 50..125

[mouse]
enabled = {}
x = {}
y = {}
w = {}
h = {}
scroll = "{}"   # "off", "focused" (only when KeySlant focused) or "raw_input" (see README)
scroll_flash_ms = {}

# Keys: label = text on the keycap, key = which key (see README for names),
# x/y = position and w/h = size in key units (1.0 = one key), enabled = shown + polled.
"##,
        w.width,
        w.height,
        fmt_f(w.scale),
        w.always_on_top,
        w.fps_cap,
        fmt_c(w.background_color),
        w.poll_hz,
        fmt_f(w.padding),
        w.show_menu,
        fmt_c(st.outline_color),
        fmt_f(st.outline_thickness),
        fmt_f(st.corner_radius),
        fmt_c(st.pressed_fill_color),
        fmt_c(st.pressed_text_color),
        fmt_c(st.idle_text_color),
        st.fade_ms,
        fmt_f(st.slant_angle),
        st.show_only_when_pressed,
        st.antialias,
        fmt_f(st.font_size),
        fmt_f(st.font_weight),
        fmt_f(st.font_width),
        m.enabled,
        fmt_f(m.x),
        fmt_f(m.y),
        fmt_f(m.w),
        fmt_f(m.h),
        scroll,
        m.scroll_flash_ms,
    );
    for k in &cfg.keys {
        let _ = write!(
            s,
            "\n[[keys]]\nlabel = {}\nkey = {}\nx = {}\ny = {}\nw = {}\nh = {}\nenabled = {}\n",
            fmt_s(&k.label),
            fmt_s(&k.key),
            fmt_f(k.x),
            fmt_f(k.y),
            fmt_f(k.w),
            fmt_f(k.h),
            k.enabled
        );
    }
    s
}

/// Human-readable name for each whitelist slot (same order as `whitelist`).
pub fn slot_names(cfg: &Config) -> Vec<String> {
    whitelist(cfg)
        .iter()
        .map(|&vk| match vk {
            0x01 => "Mouse1".to_string(),
            0x02 => "Mouse2".to_string(),
            0x04 => "Mouse3".to_string(),
            _ => cfg
                .keys
                .iter()
                .find(|k| k.enabled && vk_from_name(&k.key) == Some(vk))
                .map_or_else(|| format!("vk{vk:#04x}"), |k| k.label.clone()),
        })
        .collect()
}

/// Where config.toml lives: `--config <path>` if given, else next to the exe, else the
/// current directory (handy for `cargo run`). If none exists, returns the exe-dir path
/// (watched for creation) and the built-in default is used.
pub fn locate(cli_path: Option<PathBuf>) -> PathBuf {
    if let Some(p) = cli_path {
        return p;
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let candidates = [exe_dir.clone(), std::env::current_dir().ok()];
    for dir in candidates.iter().flatten() {
        let p = dir.join("config.toml");
        if p.is_file() {
            return p;
        }
    }
    exe_dir.unwrap_or_default().join("config.toml")
}

pub enum Loaded {
    FromFile(Config),
    BuiltInDefault(Config),
}

/// Read and parse the config file; falls back to the embedded default if it doesn't exist.
pub fn load(path: &Path) -> Result<Loaded, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text)
            .map(Loaded::FromFile)
            .map_err(|e| format!("{}\n\n{e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            parse(DEFAULT_CONFIG_TOML).map(Loaded::BuiltInDefault)
        }
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_default_parses() {
        let cfg = parse(DEFAULT_CONFIG_TOML).expect("default config.toml must be valid");
        let enabled: Vec<&str> = cfg.keys.iter().filter(|k| k.enabled).map(|k| k.label.as_str()).collect();
        assert_eq!(enabled, ["Q", "W", "E", "R", "Shift", "A", "S", "D", "F", "Ctrl", "Space"]);
        assert_eq!(cfg.window.background_color, Color::rgb(0, 255, 0));
        assert_eq!(whitelist(&cfg).len(), 14); // 11 keys + 3 mouse buttons
    }

    #[test]
    fn save_round_trips() {
        let mut cfg = parse(DEFAULT_CONFIG_TOML).unwrap();
        cfg.keys[0].label = "Q \"quoted\" \\".into();
        cfg.style.pressed_fill_color.a = 0x80;
        let text = to_toml(&cfg);
        let back = parse(&text).expect("saved config must parse");
        assert_eq!(to_toml(&back), text);
        assert_eq!(back.keys[0].label, "Q \"quoted\" \\");
    }

    #[test]
    fn colors() {
        assert_eq!(Color::try_from("#fff".to_string()).unwrap(), Color::rgb(255, 255, 255));
        assert_eq!(Color::try_from("#00FF00".to_string()).unwrap(), Color::rgb(0, 255, 0));
        assert_eq!(Color::try_from("#11223344".to_string()).unwrap().a, 0x44);
        assert!(Color::try_from("green".to_string()).is_err());
    }

    #[test]
    fn errors_are_clear() {
        let e = parse("[[keys]]\nlabel = \"Q\"\nkey = \"Qq\"\nx = 0\ny = 0\n").unwrap_err();
        assert!(e.contains("unknown key name \"Qq\""), "{e}");
        let e = parse("[window]\nwidht = 3\n").unwrap_err();
        assert!(e.contains("unknown field"), "{e}");
    }
}
