//! Mouse hook, shortcuts and message loop.

use std::io;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Instant;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, MOD_ALT, MOD_NOREPEAT, MOD_WIN, VK_CONTROL, VK_LMENU,
    VK_LWIN, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, LLMHF_INJECTED,
    MB_ICONASTERISK, MB_OK, MSG, MSLLHOOKSTRUCT, WHEEL_DELTA, WH_MOUSE_LL, WM_HOTKEY,
    WM_MOUSEWHEEL,
};

use super::inject::Injector;
use super::worker::{self, Wheel};
use crate::core::motion::Feel;

const HOTKEY_LOCK: i32 = 1;

struct Hook {
    wheel: Sender<Wheel>,
    /// Wheel zooms without holding a key.
    locked: AtomicBool,
    working: Arc<AtomicBool>,
}

static HOOK: OnceLock<Hook> = OnceLock::new();

/// Makes all coordinates real pixels, on every monitor.
pub fn use_real_pixels() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub fn run(device: Injector, feel: Feel) -> io::Result<()> {
    let (tx, rx) = channel();
    let working = Arc::new(AtomicBool::new(true));
    let hook = HOOK.get_or_init(|| Hook {
        wheel: tx,
        locked: AtomicBool::new(false),
        working: working.clone(),
    });
    // The device goes to the thread that uses it.
    let device = Portable(device);
    thread::Builder::new()
        .name("gesture".into())
        .spawn(move || {
            let device = device;
            worker::run(rx, device.0, feel, working)
        })?;

    unsafe {
        let handle =
            SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), GetModuleHandleW(null_mut()), 0);
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        if RegisterHotKey(
            null_mut(),
            HOTKEY_LOCK,
            MOD_WIN | MOD_ALT | MOD_NOREPEAT,
            b'Z' as u32,
        ) == 0
        {
            eprintln!("Win+Alt+Z baska bir program tarafindan kullaniliyor; kilit kapali kalacak.");
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            if message.message == WM_HOTKEY && message.wParam == HOTKEY_LOCK as usize {
                let locked = !hook.locked.fetch_xor(true, Ordering::Relaxed);
                println!(
                    "Kilit {}",
                    if locked {
                        "ACIK: tekerlek yakinlastirir"
                    } else {
                        "KAPALI: tekerlek kaydirir"
                    }
                );
                MessageBeep(if locked { MB_ICONASTERISK } else { MB_OK });
            }
        }
        UnhookWindowsHookEx(handle);
    }
    Ok(())
}

/// Moves the device handle to the gesture thread.
struct Portable(Injector);
// SAFETY: the handle is process-wide and only one thread uses it at a time.
unsafe impl Send for Portable {}

fn is_down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}

/// Windows waits for this function on every mouse event, so it only decides and
/// hands the wheel over.
unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam == WM_MOUSEWHEEL as usize {
        let event = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        // Windows may turn our own pinch into wheel events; leave those alone.
        if event.flags & LLMHF_INJECTED == 0 && take_wheel(event) {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Returns true if the wheel event was used for zooming.
fn take_wheel(event: &MSLLHOOKSTRUCT) -> bool {
    let Some(hook) = HOOK.get() else { return false };
    if !hook.working.load(Ordering::Relaxed) {
        return false;
    }
    let alt = is_down(VK_LMENU);
    if !alt && !hook.locked.load(Ordering::Relaxed) {
        return false;
    }
    // Shortcuts such as Ctrl+wheel, and AltGr, keep their meaning.
    if [VK_CONTROL, VK_SHIFT, VK_RMENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(is_down)
    {
        return false;
    }
    let delta = (event.mouseData >> 16) as u16 as i16;
    let notches = f64::from(delta) / f64::from(WHEEL_DELTA);
    hook.wheel
        .send(Wheel {
            notches,
            at: Instant::now(),
            alt,
        })
        .is_ok()
}
