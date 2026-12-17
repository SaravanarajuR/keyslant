//! Input polling.
//!
//! PRIVACY / ANTI-CHEAT DESIGN
//! * Keys and mouse buttons are read ONLY with `GetAsyncKeyState`, and ONLY for the
//!   virtual-key codes in the whitelist built from config.toml. Nothing else is ever
//!   queried, buffered, logged or stored.
//! * No `SetWindowsHookEx`, no low-level hooks, no DLL injection, no access to any other
//!   process. `GetAsyncKeyState` is a plain user32 query of the system key state.
//! * The poller keeps exactly one value: a 64-bit "which whitelisted slots are down
//!   right now" mask. There is no history.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Maximum number of whitelisted inputs (one bit each in an `AtomicU64`).
pub const MAX_SLOTS: usize = 64;

/// Win32 virtual-key code.
pub type Vk = i32;

/// Translate a key name from config.toml into a Win32 virtual-key code.
/// Case-insensitive; spaces, dashes and underscores are ignored ("Caps Lock" == "capslock").
pub fn vk_from_name(name: &str) -> Option<Vk> {
    let n: String = name
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .collect::<String>()
        .to_ascii_uppercase();

    // Single letter or digit: VK code equals the ASCII code.
    if n.len() == 1 {
        let c = n.as_bytes()[0];
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as Vk);
        }
    }
    // F1..F24
    if let Some(num) = n.strip_prefix('F').and_then(|s| s.parse::<i32>().ok()) {
        if (1..=24).contains(&num) {
            return Some(0x70 + num - 1);
        }
    }
    let vk = match n.as_str() {
        // Mouse buttons (physical buttons, see GetAsyncKeyState docs).
        "MOUSE1" | "LMB" | "LEFTCLICK" | "MOUSELEFT" => 0x01,  // VK_LBUTTON
        "MOUSE2" | "RMB" | "RIGHTCLICK" | "MOUSERIGHT" => 0x02, // VK_RBUTTON
        "MOUSE3" | "MMB" | "MIDDLECLICK" | "MOUSEMIDDLE" => 0x04, // VK_MBUTTON
        "MOUSE4" | "XBUTTON1" | "MOUSEBACK" => 0x05,            // VK_XBUTTON1
        "MOUSE5" | "XBUTTON2" | "MOUSEFORWARD" => 0x06,         // VK_XBUTTON2
        // Modifiers. "Shift"/"Ctrl"/"Alt" match either side.
        "SHIFT" => 0x10,
        "LSHIFT" | "LEFTSHIFT" => 0xA0,
        "RSHIFT" | "RIGHTSHIFT" => 0xA1,
        "CTRL" | "CONTROL" => 0x11,
        "LCTRL" | "LEFTCTRL" | "LCONTROL" => 0xA2,
        "RCTRL" | "RIGHTCTRL" | "RCONTROL" => 0xA3,
        "ALT" | "MENU" => 0x12,
        "LALT" | "LEFTALT" => 0xA4,
        "RALT" | "RIGHTALT" | "ALTGR" => 0xA5,
        // Common keys.
        "SPACE" | "SPACEBAR" => 0x20,
        "TAB" => 0x09,
        "CAPSLOCK" | "CAPS" => 0x14,
        "ESC" | "ESCAPE" => 0x1B,
        "ENTER" | "RETURN" => 0x0D,
        "BACKSPACE" => 0x08,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "`" | "GRAVE" | "TILDE" | "BACKTICK" => 0xC0,
        "MINUS" => 0xBD,
        "EQUALS" | "EQUAL" | "PLUS" => 0xBB,
        "LBRACKET" | "[" => 0xDB,
        "RBRACKET" | "]" => 0xDD,
        "BACKSLASH" | "\\" => 0xDC,
        "SEMICOLON" | ";" => 0xBA,
        "QUOTE" | "APOSTROPHE" | "'" => 0xDE,
        "COMMA" | "," => 0xBC,
        "PERIOD" | "DOT" | "." => 0xBE,
        "SLASH" | "/" => 0xBF,
        "WIN" | "LWIN" | "WINDOWS" => 0x5B,
        "RWIN" => 0x5C,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        _ => return None,
    };
    Some(vk)
}

/// Is this virtual-key down right now? (High bit of GetAsyncKeyState.)
#[inline]
fn is_down(vk: Vk) -> bool {
    // SAFETY: GetAsyncKeyState has no preconditions; it only reads key state.
    let state = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) };
    (state as u16) & 0x8000 != 0
}

/// Handle to the polling thread. Dropping it stops and joins the thread.
///
/// Thread communication is lock-free: the thread owns its state, and every change is sent
/// as one `u64` mask (bit `i` = whitelist slot `i` held) through the `on_change` callback,
/// which in KeySlant is winit's EventLoopProxy (a lock-free std mpsc channel + PostMessage
/// wake-up). Sending the whole mask per change means even a tap shorter than one frame
/// is still drawn (and fades out).
pub struct InputPoller {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl InputPoller {
    /// Start polling `whitelist` (at most 64 virtual-key codes) at `hz` polls per second.
    /// `on_change(mask)` is called from the input thread whenever the down-mask changes.
    pub fn spawn<F>(whitelist: Vec<Vk>, hz: u32, on_change: F) -> InputPoller
    where
        F: Fn(u64) + Send + 'static,
    {
        assert!(whitelist.len() <= MAX_SLOTS, "whitelist too long");
        let stop = Arc::new(AtomicBool::new(false));
        let period = Duration::from_secs_f64(1.0 / hz.clamp(10, 1000) as f64);

        let stop_t = stop.clone();
        let handle = std::thread::Builder::new()
            .name("keyslant-input".into())
            .spawn(move || {
                let mut prev = 0u64;
                let mut next = Instant::now();
                while !stop_t.load(Ordering::Relaxed) {
                    let mut mask = 0u64;
                    for (slot, &vk) in whitelist.iter().enumerate() {
                        if is_down(vk) {
                            mask |= 1 << slot;
                        }
                    }
                    if mask != prev {
                        prev = mask;
                        on_change(mask);
                    }
                    // Fixed-rate schedule; if we fell behind (PC asleep etc.) just resync.
                    next += period;
                    let now = Instant::now();
                    if next > now {
                        std::thread::sleep(next - now);
                    } else {
                        next = now;
                    }
                }
            })
            .expect("failed to spawn input thread");

        InputPoller { stop, handle: Some(handle) }
    }
}

impl Drop for InputPoller {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// OPTIONAL scroll-wheel listener (config `mouse.scroll = "raw_input"`, off by default).
///
/// Windows has no way to *poll* the wheel, so this uses the documented Raw Input API:
/// a private, invisible message-only window registers for mouse raw input with
/// `RIDEV_INPUTSINK` so it also receives input while the game is focused.
/// * This is NOT a hook: it cannot see, block or modify input going to other programs,
///   and nothing is injected anywhere.
/// * Only mice are registered (usage page 1, usage 2), never keyboards.
/// * Windows delivers the whole mouse packet; we read ONLY the wheel flag + direction and
///   discard everything else (movement, buttons) immediately without storing it.
pub struct RawWheel {
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

mod raw {
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE,
        RAWINPUTHEADER, RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, PostQuitMessage, RI_MOUSE_WHEEL, WM_DESTROY, WM_INPUT,
    };

    thread_local! {
        pub static ON_WHEEL: RefCell<Option<Box<dyn Fn(i32)>>> = RefCell::new(None);
    }

    pub fn register(hwnd: HWND, remove: bool) -> bool {
        let dev = RAWINPUTDEVICE {
            usUsagePage: 0x01, // generic desktop
            usUsage: 0x02,     // mouse
            dwFlags: if remove { RIDEV_REMOVE } else { RIDEV_INPUTSINK },
            hwndTarget: if remove { std::ptr::null_mut() } else { hwnd },
        };
        // SAFETY: valid pointer to one initialized RAWINPUTDEVICE with the correct size.
        unsafe { RegisterRawInputDevices(&dev, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) != 0 }
    }

    pub unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_INPUT => {
                let mut raw: RAWINPUT = std::mem::zeroed();
                let mut size = std::mem::size_of::<RAWINPUT>() as u32;
                let n = GetRawInputData(
                    lp as HRAWINPUT,
                    RID_INPUT,
                    &mut raw as *mut RAWINPUT as *mut _,
                    &mut size,
                    std::mem::size_of::<RAWINPUTHEADER>() as u32,
                );
                if n != u32::MAX && raw.header.dwType == RIM_TYPEMOUSE {
                    let b = raw.data.mouse.Anonymous.Anonymous;
                    if b.usButtonFlags as u32 & RI_MOUSE_WHEEL != 0 {
                        let delta = b.usButtonData as i16 as i32; // +120 = one notch up
                        ON_WHEEL.with(|f| {
                            if let Some(f) = f.borrow().as_ref() {
                                f(delta)
                            }
                        });
                    }
                }
                // `raw` (and any movement data in it) is dropped here.
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DESTROY => {
                register(hwnd, true);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

impl RawWheel {
    /// Start the listener. `on_wheel(delta)` runs on the listener thread (+ = up, - = down).
    pub fn spawn<F>(on_wheel: F) -> Result<RawWheel, String>
    where
        F: Fn(i32) + Send + 'static,
    {
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, RegisterClassW, HWND_MESSAGE, MSG,
            WNDCLASSW,
        };

        let (tx, rx) = std::sync::mpsc::channel::<Result<usize, String>>();
        let thread = std::thread::Builder::new()
            .name("keyslant-wheel".into())
            .spawn(move || unsafe {
                raw::ON_WHEEL.with(|f| *f.borrow_mut() = Some(Box::new(on_wheel)));
                let class: Vec<u16> = "KeySlantRawWheel\0".encode_utf16().collect();
                let hinst = GetModuleHandleW(std::ptr::null());
                let mut wc: WNDCLASSW = std::mem::zeroed();
                wc.lpfnWndProc = Some(raw::wndproc);
                wc.hInstance = hinst;
                wc.lpszClassName = class.as_ptr();
                RegisterClassW(&wc); // fails harmlessly if already registered
                let hwnd = CreateWindowExW(
                    0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0,
                    HWND_MESSAGE, std::ptr::null_mut(), hinst, std::ptr::null(),
                );
                if hwnd.is_null() {
                    let _ = tx.send(Err("CreateWindowExW failed".into()));
                    return;
                }
                if !raw::register(hwnd, false) {
                    let _ = tx.send(Err("RegisterRawInputDevices failed".into()));
                    return;
                }
                let _ = tx.send(Ok(hwnd as usize));
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&msg);
                }
            })
            .map_err(|e| e.to_string())?;
        match rx.recv() {
            Ok(Ok(hwnd)) => Ok(RawWheel { hwnd, thread: Some(thread) }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("wheel thread exited".into()),
        }
    }
}

impl Drop for RawWheel {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        // SAFETY: posting a message to our own window; harmless if it is already gone.
        unsafe { PostMessageW(self.hwnd as _, WM_CLOSE, 0, 0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::vk_from_name;

    #[test]
    fn names_map_to_vk_codes() {
        assert_eq!(vk_from_name("Q"), Some(b'Q' as i32));
        assert_eq!(vk_from_name("q"), Some(b'Q' as i32));
        assert_eq!(vk_from_name("5"), Some(b'5' as i32));
        assert_eq!(vk_from_name("Shift"), Some(0x10));
        assert_eq!(vk_from_name("Caps Lock"), Some(0x14));
        assert_eq!(vk_from_name("Mouse1"), Some(0x01));
        assert_eq!(vk_from_name("mouse_5"), Some(0x06));
        assert_eq!(vk_from_name("F12"), Some(0x7B));
        assert_eq!(vk_from_name("F25"), None);
        assert_eq!(vk_from_name("Minus"), Some(0xBD));
        assert_eq!(vk_from_name("Page Up"), Some(0x21));
        assert_eq!(vk_from_name("Banana"), None);
    }
}
