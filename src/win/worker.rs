//! The thread that plays the gestures, away from the mouse hook.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::inject::Injector;
use crate::core::gesture::{Gesture, Point};
use crate::core::motion::Feel;

/// Time between finger reports: 125 per second, like a real touchpad.
const TICK: Duration = Duration::from_millis(8);
/// Give up on the device after this many failures in a row.
const MAX_FAILURES: u32 = 5;
/// A key code no keyboard has. Pressing it while Alt is held keeps Alt from
/// opening the window's menu when it is released.
const VK_NONE: u16 = 0xE8;

/// Wheel movement seen by the hook.
#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    pub notches: f64,
    pub at: Instant,
    pub alt: bool,
}

pub fn cursor() -> Point {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    Point { x: p.x, y: p.y }
}

/// Runs until the sender is gone. Clears `working` if the device fails, so that
/// the wheel goes back to normal instead of doing nothing.
pub fn run(rx: Receiver<Wheel>, mut device: Injector, feel: Feel, working: Arc<AtomicBool>) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let start = Instant::now();
    let mut gesture = Gesture::new(feel);
    let mut failures = 0;

    // Sleep until the wheel turns; costs nothing while idle.
    while let Ok(first) = rx.recv() {
        accept(&mut gesture, first, start);
        let mut last = Instant::now();
        let mut next = last;
        while gesture.is_active() {
            loop {
                match rx.try_recv() {
                    Ok(wheel) => accept(&mut gesture, wheel, start),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        lift(&mut gesture, &mut device);
                        return;
                    }
                }
            }
            let now = Instant::now();
            // After a stall, carry on smoothly rather than leap ahead.
            let dt = (now - last).max(TICK / 2).min(TICK * 4).as_secs_f64();
            last = now;
            if let Err(error) = play(&mut gesture, &mut device, dt) {
                failures += 1;
                lift(&mut gesture, &mut device);
                if failures == 1 {
                    eprintln!("Parmak hareketi gonderilemedi: {error}");
                }
                if failures >= MAX_FAILURES {
                    eprintln!("Sanal cihaz calismiyor; tekerlek normal haline dondu.");
                    working.store(false, Ordering::Relaxed);
                    return;
                }
            } else {
                failures = 0;
            }
            next += TICK;
            match next.checked_duration_since(Instant::now()) {
                Some(rest) => thread::sleep(rest),
                None => next = Instant::now(),
            }
        }
    }
}

fn accept(gesture: &mut Gesture, wheel: Wheel, start: Instant) {
    if wheel.alt {
        mask_alt();
    }
    gesture.wheel(
        wheel.notches,
        wheel.at.saturating_duration_since(start).as_secs_f64(),
    );
}

fn play(gesture: &mut Gesture, device: &mut Injector, dt: f64) -> io::Result<()> {
    let at = cursor();
    match gesture.tick(dt, at, |p| device.reach(p)) {
        Some(frame) => device.send(frame, at),
        None => Ok(()),
    }
}

fn lift(gesture: &mut Gesture, device: &mut Injector) {
    if let Some(up) = gesture.cancel() {
        let _ = device.send(up, cursor());
    }
}

fn mask_alt() {
    let key = |flags| {
        let mut input = INPUT {
            r#type: INPUT_KEYBOARD,
            ..Default::default()
        };
        input.Anonymous.ki = KEYBDINPUT {
            wVk: VK_NONE,
            dwFlags: flags,
            ..Default::default()
        };
        input
    };
    let keys = [key(0), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(2, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

/// Zooms in and back out once at the cursor, to test the device by itself.
pub fn demo(device: &mut Injector, feel: Feel) -> io::Result<()> {
    let mut gesture = Gesture::new(feel);
    for notches in [5.0, -5.0] {
        gesture.wheel(notches, 0.0);
        while gesture.is_active() {
            play(&mut gesture, device, TICK.as_secs_f64())?;
            thread::sleep(TICK);
        }
        thread::sleep(Duration::from_millis(400));
    }
    Ok(())
}
