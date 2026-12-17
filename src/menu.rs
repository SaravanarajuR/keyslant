//! Native menu bar for the KeySlant overlay window ("Settings", "Always on top") plus a
//! "KeySlant Settings..." entry in the title-bar (system) menu.
//!
//! Menus live in the window frame (non-client area), so OBS Window Capture with
//! "Client Area" enabled (the default) never shows them on stream.
//!
//! Implementation: we subclass OUR OWN window's procedure to catch menu commands and
//! forward them to the event loop. This only touches KeySlant's window.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreateMenu, DrawMenuBar, GetSystemMenu, ModifyMenuW, SetMenu,
    SetWindowLongPtrW, GWLP_WNDPROC, HMENU, MF_BYCOMMAND, MF_SEPARATOR, MF_STRING, WM_COMMAND,
    WM_SYSCOMMAND,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// What the user picked from a menu.
#[derive(Debug, Clone, Copy)]
pub enum MenuCmd {
    OpenSettings,
    ToggleTopmost,
    HideMenu,
}

const ID_SETTINGS: usize = 101;
const ID_TOPMOST: usize = 102;
const ID_HIDE: usize = 103;
/// System-menu command ids must be multiples of 16 below 0xF000.
const ID_SYS_SETTINGS: usize = 0x1010;

static ORIG_PROC: AtomicIsize = AtomicIsize::new(0);
static SINK: Mutex<Option<Box<dyn Fn(MenuCmd) + Send>>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn topmost_text(on: bool) -> Vec<u16> {
    wide(if on { "Always on top: ON" } else { "Always on top: OFF" })
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let cmd = match msg {
        WM_COMMAND if lp == 0 => match wp & 0xFFFF {
            ID_SETTINGS => Some(MenuCmd::OpenSettings),
            ID_TOPMOST => Some(MenuCmd::ToggleTopmost),
            ID_HIDE => Some(MenuCmd::HideMenu),
            _ => None,
        },
        WM_SYSCOMMAND if wp & 0xFFF0 == ID_SYS_SETTINGS => Some(MenuCmd::OpenSettings),
        _ => None,
    };
    if let Some(cmd) = cmd {
        if let Ok(sink) = SINK.lock() {
            if let Some(f) = sink.as_ref() {
                f(cmd);
            }
        }
        return 0;
    }
    let orig = ORIG_PROC.load(Ordering::Relaxed);
    // SAFETY: `orig` is the window procedure we replaced (winit's), stored before swapping.
    CallWindowProcW(std::mem::transmute::<isize, windows_sys::Win32::UI::WindowsAndMessaging::WNDPROC>(orig), hwnd, msg, wp, lp)
}

/// Handle to the installed menu bar (to update the "Always on top" label).
pub struct MenuBar {
    hwnd: isize,
    menu: isize,
}

impl MenuBar {
    /// Add the menus to `window` and forward picks to `sink`.
    pub fn install<F>(window: &Window, topmost: bool, sink: F) -> Option<MenuBar>
    where
        F: Fn(MenuCmd) + Send + 'static,
    {
        let RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else { return None };
        let hwnd = h.hwnd.get() as HWND;
        *SINK.lock().ok()? = Some(Box::new(sink));
        // SAFETY: plain Win32 calls on our own, live window handle.
        unsafe {
            let menu: HMENU = CreateMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(menu, MF_STRING, ID_SETTINGS, wide("Settings").as_ptr());
            AppendMenuW(menu, MF_STRING, ID_TOPMOST, topmost_text(topmost).as_ptr());
            AppendMenuW(menu, MF_STRING, ID_HIDE, wide("Hide menu (M)").as_ptr());
            SetMenu(hwnd, menu);

            let sys = GetSystemMenu(hwnd, 0);
            if !sys.is_null() {
                AppendMenuW(sys, MF_SEPARATOR, 0, std::ptr::null());
                AppendMenuW(sys, MF_STRING, ID_SYS_SETTINGS, wide("KeySlant Settings...").as_ptr());
            }

            let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc as *const () as isize);
            ORIG_PROC.store(old, Ordering::Relaxed);
            DrawMenuBar(hwnd);
            Some(MenuBar { hwnd: hwnd as isize, menu: menu as isize })
        }
    }

    /// Show or hide the menu bar (press M in KeySlant to bring it back). The menu itself
    /// is kept, just detached from the window while hidden.
    pub fn set_visible(&self, on: bool) {
        // SAFETY: our own menu and window.
        unsafe {
            SetMenu(self.hwnd as HWND, if on { self.menu as HMENU } else { std::ptr::null_mut() });
            DrawMenuBar(self.hwnd as HWND);
        }
    }

    pub fn set_topmost(&self, on: bool) {
        // SAFETY: our own menu and window.
        unsafe {
            ModifyMenuW(self.menu as HMENU, ID_TOPMOST as u32, MF_BYCOMMAND | MF_STRING, ID_TOPMOST, topmost_text(on).as_ptr());
            DrawMenuBar(self.hwnd as HWND);
        }
    }
}
