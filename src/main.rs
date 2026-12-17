// Release builds are GUI apps (no console window pops up when double-clicked). If launched
// from a terminal, we attach to that terminal so messages still show up there.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod input;
mod layout;
mod menu;
mod render;
mod ui;

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Icon, Window, WindowButtons, WindowId, WindowLevel};

use config::{Config, Loaded, ScrollMode};
use input::{InputPoller, RawWheel, MAX_SLOTS};
use layout::{Fit, Layout, Sel};
use render::{Levels, TextEngine};

#[derive(Debug)]
enum UserEvent {
    /// The input thread saw the whitelisted down-mask change to this value.
    Input(u64),
    /// Mouse wheel moved (+ = up, - = down).
    Scroll(i32),
    /// config.toml's modified time changed (or it appeared / disappeared).
    ConfigChanged,
    /// A pick from the overlay window's menu bar / title-bar menu.
    Menu(menu::MenuCmd),
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pixmap: Option<Pixmap>,
}

impl Gfx {
    fn new(window: Window) -> Gfx {
        let window = Rc::new(window);
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        Gfx { window, surface, pixmap: None }
    }

    /// Make sure the pixmap matches the window size. Returns (w, h, resized) or None if
    /// the window has zero size (minimized).
    fn prepare(&mut self) -> Option<(u32, u32, bool)> {
        let size = self.window.inner_size();
        let (w, h) = (NonZeroU32::new(size.width)?, NonZeroU32::new(size.height)?);
        let resized = self.pixmap.as_ref().is_none_or(|p| p.width() != w.get() || p.height() != h.get());
        if resized {
            self.pixmap = Pixmap::new(w.get(), h.get());
            let _ = self.surface.resize(w, h);
        }
        Some((w.get(), h.get(), resized))
    }

    fn present(&mut self) {
        if let (Some(pm), Ok(mut buf)) = (self.pixmap.as_ref(), self.surface.buffer_mut()) {
            render::blit(pm, &mut buf);
            let _ = buf.present();
        }
    }
}

struct SettingsWin {
    gfx: Gfx,
    ui: ui::Settings,
    dirty: bool,
}

/// A key (or the mouse graphic) being dragged in the overlay while Settings is open.
struct Drag {
    sel: Sel,
    start: (f32, f32),
    orig: (f32, f32),
    fit: Fit,
}

struct App {
    proxy: EventLoopProxy<UserEvent>,
    config_path: PathBuf,
    cfg: Config,
    /// TOML of the config as last loaded from / saved to disk (for "unsaved changes").
    saved_snapshot: String,
    /// Set while config.toml is invalid; the window shows this instead of the overlay.
    error: Option<String>,
    print_keys: bool,

    // Input
    slots: Vec<i32>,
    poller: Option<InputPoller>,
    wheel: Option<RawWheel>,
    mask: u64,
    released_at: [Option<Instant>; MAX_SLOTS],
    scroll_up_at: Option<Instant>,
    scroll_down_at: Option<Instant>,

    // Overlay rendering
    text: TextEngine,
    layout: Option<Layout>,
    gfx: Option<Gfx>,
    last_frame: Instant,
    dirty: bool,
    topmost: bool,
    menubar: Option<menu::MenuBar>,
    menu_visible: bool,

    // Settings / edit mode
    settings: Option<SettingsWin>,
    open_settings_at_start: bool,
    cursor: (f32, f32),
    drag: Option<Drag>,
}

impl App {
    fn new(proxy: EventLoopProxy<UserEvent>, config_path: PathBuf, cfg: Config, from_file: bool, error: Option<String>, print_keys: bool, open_settings: bool) -> App {
        let mut app = App {
            proxy,
            config_path,
            saved_snapshot: if from_file { config::to_toml(&cfg) } else { String::new() },
            text: TextEngine::new(cfg.style.font_weight, cfg.style.font_width),
            topmost: cfg.window.always_on_top,
            cfg,
            error,
            print_keys,
            slots: Vec::new(),
            poller: None,
            wheel: None,
            mask: 0,
            released_at: [None; MAX_SLOTS],
            scroll_up_at: None,
            scroll_down_at: None,
            layout: None,
            gfx: None,
            last_frame: Instant::now() - Duration::from_secs(1),
            dirty: true,
            menubar: None,
            menu_visible: true,
            settings: None,
            open_settings_at_start: open_settings,
            cursor: (0.0, 0.0),
            drag: None,
        };
        app.restart_input();
        app
    }

    /// (Re)start the polling thread (and the optional wheel listener) for the current config.
    fn restart_input(&mut self) {
        self.poller = None; // stops + joins the old thread first
        self.wheel = None;
        self.mask = 0;
        self.released_at = [None; MAX_SLOTS];
        self.slots = config::whitelist(&self.cfg);

        let proxy = self.proxy.clone();
        // --print-keys: echo whitelisted states to the console (troubleshooting only;
        // printed live, never stored).
        let names = self.print_keys.then(|| config::slot_names(&self.cfg));
        self.poller = Some(InputPoller::spawn(self.slots.clone(), self.cfg.window.poll_hz, move |mask| {
            if let Some(names) = &names {
                let held: Vec<&str> =
                    names.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, n)| n.as_str()).collect();
                println!("held: [{}]", held.join(", "));
            }
            let _ = proxy.send_event(UserEvent::Input(mask));
        }));

        if self.cfg.mouse.enabled && self.cfg.mouse.scroll == ScrollMode::RawInput {
            let proxy = self.proxy.clone();
            match RawWheel::spawn(move |d| {
                let _ = proxy.send_event(UserEvent::Scroll(d));
            }) {
                Ok(w) => self.wheel = Some(w),
                Err(e) => eprintln!("KeySlant: raw-input wheel unavailable: {e}"),
            }
        }
    }

    /// Switch to a new config, doing only the work the differences require.
    fn apply_config(&mut self, new: Config) {
        let old = std::mem::replace(&mut self.cfg, new);
        let (st, ost) = (&self.cfg.style, &old.style);
        if st.font_weight != ost.font_weight || st.font_width != ost.font_width {
            self.text = TextEngine::new(st.font_weight, st.font_width);
        }
        if let Some(g) = &self.gfx {
            let (w, ow) = (&self.cfg.window, &old.window);
            if (w.width, w.height, w.scale) != (ow.width, ow.height, ow.scale) {
                let _ = g.window.request_inner_size(initial_size(&self.cfg));
            }
            let topmost = (w.always_on_top != ow.always_on_top).then_some(w.always_on_top);
            let menu = (w.show_menu != ow.show_menu).then_some(w.show_menu);
            if let Some(on) = topmost {
                self.set_topmost(on);
            }
            if let Some(on) = menu {
                self.set_menu_visible(on);
            }
        }
        let input_changed = config::whitelist(&self.cfg) != config::whitelist(&old)
            || self.cfg.window.poll_hz != old.window.poll_hz
            || self.cfg.mouse.scroll != old.mouse.scroll
            || self.cfg.mouse.enabled != old.mouse.enabled;
        if input_changed {
            self.restart_input();
        }
        self.layout = None;
        self.dirty = true;
        self.mark_settings_dirty();
    }

    fn reload_config(&mut self) {
        match config::load(&self.config_path) {
            Ok(loaded) => {
                let (cfg, from_file) = match loaded {
                    Loaded::FromFile(c) => {
                        println!("KeySlant: loaded {}", self.config_path.display());
                        (c, true)
                    }
                    Loaded::BuiltInDefault(c) => {
                        println!("KeySlant: {} not found, using built-in default", self.config_path.display());
                        (c, false)
                    }
                };
                self.saved_snapshot = if from_file { config::to_toml(&cfg) } else { String::new() };
                self.error = None;
                self.apply_config(cfg);
            }
            Err(e) => {
                eprintln!("KeySlant: config error (keeping previous settings):\n{e}\n");
                self.error = Some(e);
            }
        }
        self.layout = None;
        self.dirty = true;
        self.mark_settings_dirty();
    }

    /// Settings "Save": the ONLY place KeySlant writes a file, and only on that click.
    fn save_config(&mut self) {
        let text = config::to_toml(&self.cfg);
        let status = match std::fs::write(&self.config_path, &text) {
            Ok(()) => {
                self.saved_snapshot = text;
                self.error = None;
                format!("Saved to {}", self.config_path.display())
            }
            Err(e) => format!("Could not save {}: {e}", self.config_path.display()),
        };
        println!("KeySlant: {status}");
        if let Some(s) = &mut self.settings {
            s.ui.status = status;
            s.dirty = true;
        }
    }

    /// Apply always-on-top to the window and keep the menu label in sync.
    fn set_topmost(&mut self, on: bool) {
        self.topmost = on;
        if let Some(g) = &self.gfx {
            g.window.set_window_level(level_for(on));
        }
        if let Some(m) = &self.menubar {
            m.set_topmost(on);
        }
    }

    /// Show / hide the menu bar without changing the drawing area's size (so the OBS
    /// capture doesn't jump).
    fn set_menu_visible(&mut self, on: bool) {
        self.menu_visible = on;
        if let (Some(m), Some(g)) = (&self.menubar, &self.gfx) {
            let size = g.window.inner_size();
            m.set_visible(on);
            let _ = g.window.request_inner_size(size);
        }
    }

    fn unsaved(&self) -> bool {
        config::to_toml(&self.cfg) != self.saved_snapshot
    }

    fn mark_settings_dirty(&mut self) {
        if let Some(s) = &mut self.settings {
            s.dirty = true;
        }
    }

    fn selected(&self) -> Option<Sel> {
        self.settings.as_ref().and_then(|s| s.ui.selected)
    }

    fn open_settings(&mut self, el: &ActiveEventLoop) {
        if let Some(s) = &self.settings {
            s.gfx.window.focus_window();
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("KeySlant Settings")
            .with_window_icon(app_icon())
            .with_inner_size(LogicalSize::new(ui::WIN_W, ui::WIN_H))
            .with_resizable(false)
            .with_enabled_buttons(WindowButtons::CLOSE | WindowButtons::MINIMIZE);
        match el.create_window(attrs) {
            Ok(w) => {
                let mut ui = ui::Settings::new();
                if !self.config_path.is_file() {
                    ui.status = "Welcome! Pick your keys above, then click Save.".into();
                }
                self.settings = Some(SettingsWin { gfx: Gfx::new(w), ui, dirty: true });
                self.dirty = true; // overlay switches to edit mode
            }
            Err(e) => eprintln!("KeySlant: could not open settings window: {e}"),
        }
    }

    fn close_settings(&mut self) {
        if self.settings.take().is_some() {
            self.drag = None;
            self.layout = None;
            self.dirty = true;
            if self.unsaved() {
                println!("KeySlant: settings closed with unsaved changes (active until restart; reopen Settings to save)");
            }
        }
    }

    fn on_input(&mut self, mask: u64) {
        let now = Instant::now();
        let changed = self.mask ^ mask;
        for i in 0..self.slots.len() {
            if changed & (1 << i) != 0 {
                // Pressed: show instantly. Released: start the fade from now.
                self.released_at[i] = if mask & (1 << i) != 0 { None } else { Some(now) };
            }
        }
        self.mask = mask;
        self.dirty = true;
    }

    fn on_scroll(&mut self, delta: i32) {
        if !self.cfg.mouse.enabled || self.cfg.mouse.scroll == ScrollMode::Off || delta == 0 {
            return;
        }
        let now = Some(Instant::now());
        if delta > 0 {
            self.scroll_up_at = now;
        } else {
            self.scroll_down_at = now;
        }
        self.dirty = true;
    }

    /// Overlay left click while Settings is open: select + start dragging.
    fn overlay_press(&mut self) {
        if self.settings.is_none() || self.error.is_some() {
            return;
        }
        let Some(layout) = &self.layout else { return };
        let hit = layout.hit_test(&self.cfg, self.cursor.0, self.cursor.1);
        if let Some(sel) = hit {
            let orig = match sel {
                Sel::Key(i) => (self.cfg.keys[i].x, self.cfg.keys[i].y),
                Sel::Mouse => (self.cfg.mouse.x, self.cfg.mouse.y),
            };
            self.drag = Some(Drag { sel, start: self.cursor, orig, fit: layout.fit });
        }
        if let Some(s) = &mut self.settings {
            s.ui.selected = hit;
            if matches!(hit, Some(Sel::Key(_))) {
                s.ui.tab = ui::Tab::Keys;
            }
            s.dirty = true;
        }
        self.dirty = true;
    }

    fn overlay_drag(&mut self) {
        let Some(d) = &self.drag else { return };
        let snap = |v: f32| (v / 0.05).round() * 0.05;
        let nx = snap(d.orig.0 + (self.cursor.0 - d.start.0) / d.fit.s);
        let ny = snap(d.orig.1 + (self.cursor.1 - d.start.1) / d.fit.s);
        let mut c = self.cfg.clone();
        let target = match d.sel {
            Sel::Key(i) if i < c.keys.len() => {
                let k = &mut c.keys[i];
                (&mut k.x, &mut k.y)
            }
            Sel::Mouse => {
                let m = &mut c.mouse;
                (&mut m.x, &mut m.y)
            }
            _ => return,
        };
        if (*target.0 - nx).abs() > 1e-4 || (*target.1 - ny).abs() > 1e-4 {
            *target.0 = (nx * 100.0).round() / 100.0;
            *target.1 = (ny * 100.0).round() / 100.0;
            self.apply_config(c);
        }
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / self.cfg.window.fps_cap.max(1) as f64)
    }

    /// Key intensity: 1 while held, then a linear fade over `fade_ms` after release.
    fn slot_level(&self, i: usize, now: Instant) -> f32 {
        if self.mask & (1 << i) != 0 {
            return 1.0;
        }
        let Some(at) = self.released_at[i] else { return 0.0 };
        let fade = self.cfg.style.fade_ms as f32;
        let e = now.saturating_duration_since(at).as_secs_f32() * 1000.0;
        if fade <= 0.0 { 0.0 } else { (1.0 - e / fade).max(0.0) }
    }

    /// Scroll arrow intensity: full for `scroll_flash_ms`, then fades over `fade_ms`.
    fn flash_level(&self, at: Option<Instant>, now: Instant) -> f32 {
        let Some(at) = at else { return 0.0 };
        let e = now.saturating_duration_since(at).as_secs_f32() * 1000.0;
        let hold = self.cfg.mouse.scroll_flash_ms as f32;
        let fade = self.cfg.style.fade_ms.max(1) as f32;
        if e <= hold { 1.0 } else { (1.0 - (e - hold) / fade).max(0.0) }
    }

    /// True while something on screen is still changing over time (a fade or flash).
    fn animating(&self, now: Instant) -> bool {
        if self.error.is_some() {
            return false;
        }
        (0..self.slots.len()).any(|i| {
            let l = self.slot_level(i, now);
            l > 0.0 && l < 1.0
        }) || self.flash_level(self.scroll_up_at, now) > 0.0
            || self.flash_level(self.scroll_down_at, now) > 0.0
    }

    fn redraw(&mut self) {
        let now = Instant::now();
        let levels: Vec<f32> = (0..self.slots.len()).map(|i| self.slot_level(i, now)).collect();
        let (up, down) = (self.flash_level(self.scroll_up_at, now), self.flash_level(self.scroll_down_at, now));
        let edit = self.settings.as_ref().map(|s| s.ui.selected);
        let fixed_fit = self.drag.as_ref().map(|d| d.fit);

        let Some(gfx) = self.gfx.as_mut() else { return };
        let Some((w, h, resized)) = gfx.prepare() else {
            return; // minimized: nothing to draw (and OBS can't capture it anyway)
        };
        if resized {
            self.layout = None;
        }
        let Some(pm) = gfx.pixmap.as_mut() else { return };
        if let Some(err) = &self.error {
            render::draw_error(pm, &self.text, err);
        } else {
            let layout = self
                .layout
                .get_or_insert_with(|| layout::build(&self.cfg, &self.text, &self.slots, w, h, fixed_fit));
            render::draw(pm, &self.cfg, layout, &Levels { slots: &levels, scroll_up: up, scroll_down: down }, edit);
        }
        gfx.present();
        self.last_frame = now;
        self.dirty = false;
    }

    fn redraw_settings(&mut self) {
        let unsaved = self.unsaved();
        let path = self.config_path.display().to_string();
        let mut cfg = self.cfg.clone();
        let Some(s) = self.settings.as_mut() else { return };
        s.dirty = false;
        if s.gfx.prepare().is_none() {
            return;
        }
        let k = s.gfx.window.scale_factor() as f32;
        let Some(pm) = s.gfx.pixmap.as_mut() else { return };
        let (changed, actions) = s.ui.frame(pm, k, &mut cfg, unsaved, &path);
        s.gfx.present();
        let had_input = changed || !actions.is_empty();
        if had_input {
            s.ui.status.clear();
        }
        // Redraw once more so the frame reflects what this one changed.
        s.dirty = had_input || s.ui.is_interacting();
        let prev_sel = s.ui.selected;
        if changed {
            self.apply_config(cfg);
        }
        if self.selected() != prev_sel || had_input {
            self.dirty = true;
        }
        for a in actions {
            match a {
                ui::Action::Save => self.save_config(),
                ui::Action::Revert => {
                    self.reload_config();
                    if let Some(s) = &mut self.settings {
                        s.ui.status = "Reverted to the saved config.toml".into();
                    }
                }
                ui::Action::Defaults => {
                    let d = config::parse(config::DEFAULT_CONFIG_TOML).expect("built-in config is valid");
                    self.error = None;
                    if let Some(s) = &mut self.settings {
                        s.ui.selected = None;
                    }
                    self.apply_config(d);
                }
            }
        }
    }

    fn settings_event(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        let _ = el;
        match event {
            WindowEvent::CloseRequested => self.close_settings(),
            WindowEvent::RedrawRequested => self.redraw_settings(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(s) = &mut self.settings {
                    s.ui.input.cursor = (position.x as f32, position.y as f32);
                    s.dirty = true;
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if let Some(s) = &mut self.settings {
                    let down = state == ElementState::Pressed;
                    if down {
                        s.ui.input.pressed = true;
                    }
                    s.ui.input.down = down;
                    s.dirty = true;
                }
            }
            // Typing into our own Settings window (e.g. a key label). Used only to edit
            // the focused text field; never recorded.
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(s) = &mut self.settings {
                    let t = &mut s.ui.input.typed;
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => t.push(ui::Typed::Backspace),
                        Key::Named(NamedKey::Enter) => t.push(ui::Typed::Enter),
                        Key::Named(NamedKey::Escape) => t.push(ui::Typed::Escape),
                        _ => {
                            if let Some(txt) = &event.text {
                                t.extend(txt.chars().filter(|c| !c.is_control()).map(ui::Typed::Char));
                            }
                        }
                    }
                    s.dirty = true;
                }
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.mark_settings_dirty(),
            _ => {}
        }
    }
}

fn app_icon() -> Option<Icon> {
    render::app_icon(64).and_then(|rgba| Icon::from_rgba(rgba, 64, 64).ok())
}

fn initial_size(cfg: &Config) -> PhysicalSize<u32> {
    let w = &cfg.window;
    PhysicalSize::new((w.width as f32 * w.scale).round() as u32, (w.height as f32 * w.scale).round() as u32)
}

fn level_for(topmost: bool) -> WindowLevel {
    if topmost { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("KeySlant") // OBS Window Capture matches on this title
            .with_window_icon(app_icon())
            .with_inner_size(initial_size(&self.cfg))
            .with_resizable(true)
            // No minimize button: OBS cannot capture a minimized window.
            .with_enabled_buttons(WindowButtons::CLOSE | WindowButtons::MAXIMIZE)
            .with_window_level(level_for(self.topmost));
        let window = el.create_window(attrs).expect("failed to create window");
        // Menu bar ("Settings", "Always on top") in the window frame; OBS doesn't capture it.
        let proxy = self.proxy.clone();
        self.menubar = menu::MenuBar::install(&window, self.topmost, move |cmd| {
            let _ = proxy.send_event(UserEvent::Menu(cmd));
        });
        self.menu_visible = self.cfg.window.show_menu;
        if let Some(m) = &self.menubar {
            m.set_visible(self.menu_visible);
        }
        // The menu bar takes some height from the client area; restore the configured size.
        let _ = window.request_inner_size(initial_size(&self.cfg));
        self.gfx = Some(Gfx::new(window));
        self.dirty = true;
        if self.open_settings_at_start {
            self.open_settings(el);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::Menu(menu::MenuCmd::OpenSettings) => self.open_settings(el),
            UserEvent::Menu(menu::MenuCmd::HideMenu) => {
                self.set_menu_visible(false);
                println!("KeySlant: menu hidden (press M in the KeySlant window to show it)");
            }
            UserEvent::Menu(menu::MenuCmd::ToggleTopmost) => {
                let on = !self.topmost;
                self.set_topmost(on);
                println!("KeySlant: always on top {}", if on { "ON" } else { "OFF" });
            }
            UserEvent::Input(mask) => self.on_input(mask),
            UserEvent::Scroll(d) => self.on_scroll(d),
            UserEvent::ConfigChanged => self.reload_config(),
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.settings.as_ref().is_some_and(|s| s.gfx.window.id() == id) {
            self.settings_event(el, event);
            return;
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.layout = None;
                self.dirty = true;
            }
            WindowEvent::RedrawRequested => self.redraw(),
            // Wheel over our own window (only while KeySlant is focused/hovered).
            WindowEvent::MouseWheel { delta, .. } if self.cfg.mouse.scroll == ScrollMode::Focused => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 120.0) as i32,
                    MouseScrollDelta::PixelDelta(p) => p.y as i32,
                };
                self.on_scroll(d);
            }
            // Mouse over our own overlay window: with Settings open, left-drag moves keys.
            // No key or mouse button opens anything here, because those are the very
            // inputs being displayed (Settings is opened from the menu bar instead).
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                self.overlay_drag();
            }
            WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                (MouseButton::Left, ElementState::Pressed) => self.overlay_press(),
                (MouseButton::Left, ElementState::Released) => {
                    if self.drag.take().is_some() {
                        self.layout = None; // re-fit now that the drag is over
                        self.dirty = true;
                    }
                }
                _ => {}
            },
            // Our OWN window's key events (only while KeySlant is focused). The only hotkey is
            // M (show / hide the menu bar); nothing is recorded.
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed
                    && !event.repeat
                    && event.physical_key == PhysicalKey::Code(KeyCode::KeyM)
                {
                    let on = !self.menu_visible;
                    self.set_menu_visible(on);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(s) = &self.settings {
            if s.dirty {
                s.gfx.window.request_redraw();
            }
        }
        let now = Instant::now();
        if !self.dirty && !self.animating(now) {
            el.set_control_flow(ControlFlow::Wait); // idle: sleep until an event arrives
            return;
        }
        let next = self.last_frame + self.frame_interval();
        if now >= next {
            if let Some(g) = &self.gfx {
                g.window.request_redraw();
            }
            el.set_control_flow(ControlFlow::Wait);
        } else {
            el.set_control_flow(ControlFlow::WaitUntil(next)); // FPS cap
        }
    }
}

/// Checks config.toml's modified time once per second (a metadata read, not the file).
fn spawn_config_watcher(path: PathBuf, proxy: EventLoopProxy<UserEvent>) {
    let stamp = |p: &PathBuf| -> Option<SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() };
    let _ = std::thread::Builder::new().name("keyslant-config".into()).spawn(move || {
        let mut last = stamp(&path);
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = stamp(&path);
            if now != last {
                last = now;
                if proxy.send_event(UserEvent::ConfigChanged).is_err() {
                    return; // event loop gone
                }
            }
        }
    });
}

fn main() {
    #[cfg(not(debug_assertions))]
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }

    let mut args = std::env::args().skip(1);
    let (mut cli_config, mut print_keys, mut open_settings) = (None, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => cli_config = args.next().map(PathBuf::from),
            "--print-keys" => print_keys = true,
            "--settings" => open_settings = true,
            "-h" | "--help" => {
                println!("KeySlant - keyboard/mouse overlay\n\nUSAGE: keyslant [--config <path>] [--settings] [--print-keys]\n\n  --config <path>  use this config.toml instead of the one next to the exe\n  --settings       open the Settings window at start (or use the window's Settings menu)\n  --print-keys     print whitelisted key states to the console (troubleshooting)");
                return;
            }
            other => eprintln!("KeySlant: ignoring unknown argument {other:?}"),
        }
    }

    let config_path = config::locate(cli_config);
    let (cfg, from_file, error) = match config::load(&config_path) {
        Ok(Loaded::FromFile(c)) => {
            println!("KeySlant: loaded {}", config_path.display());
            (c, true, None)
        }
        Ok(Loaded::BuiltInDefault(c)) => {
            println!("KeySlant: {} not found, using built-in default layout", config_path.display());
            (c, false, None)
        }
        Err(e) => {
            eprintln!("KeySlant: config error:\n{e}\n");
            (config::parse(config::DEFAULT_CONFIG_TOML).expect("built-in config is valid"), false, Some(e))
        }
    };
    println!("KeySlant: open Settings from the KeySlant window's menu bar (Settings).");

    let event_loop = EventLoop::<UserEvent>::with_user_event().build().expect("event loop");
    // Don't let winit register Raw Input for keyboards/mice: we only want our whitelist.
    event_loop.listen_device_events(DeviceEvents::Never);
    spawn_config_watcher(config_path.clone(), event_loop.create_proxy());
    // First run (no config.toml yet): open Settings so new users see what to do.
    let first_run = !from_file && error.is_none();
    let mut app = App::new(event_loop.create_proxy(), config_path, cfg, from_file, error, print_keys, open_settings || first_run);
    event_loop.run_app(&mut app).expect("event loop error");
}
