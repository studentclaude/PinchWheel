//! Feeds two virtual fingers to Windows, as a touchpad or as a touchscreen.

use std::ffi::c_void;
use std::io;
use std::mem::{size_of, transmute, zeroed};
use std::ptr::null_mut;
use std::time::Instant;

use windows_sys::core::s;
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Controls::{
    HSYNTHETICPOINTERDEVICE, POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO,
};
use windows_sys::Win32::UI::Input::Pointer::{
    POINTER_FLAG_CONFIDENCE, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
    POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PT_TOUCH, PT_TOUCHPAD, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::core::gesture::{Frame, Point, Reach};

/// First Windows build with touchpad injection (Windows 11 24H2).
const TOUCHPAD_BUILD: u32 = 26100;
/// Documented ordinal of `CreateSyntheticPointerDevice2` in user32.dll.
const CREATE_DEVICE2_ORDINAL: usize = 2690;

/// Virtual touchpad size in 1/100 mm.
const PAD_WIDTH: i32 = 10_000;
const PAD_HEIGHT: i32 = 6_000;

/// Least room in pixels for a touchscreen finger on either side of the cursor.
const EDGE: i32 = 80;

const SDCO_PHYSICAL_SIZE: u32 = 1;
const SDCO_TOUCHPAD_GESTURE_ONLY: u32 = 2;

/// `SYNTHETIC_DEVICE_CREATION_PARAMS`, not yet in windows-sys.
#[repr(C)]
struct CreationParams {
    pointer_type: i32,
    max_count: u32,
    feedback_mode: i32,
    monitor: *mut c_void,
    width: u32,
    height: u32,
    options: u32,
}

type CreateDevice = unsafe extern "system" fn(i32, u32, i32) -> HSYNTHETICPOINTERDEVICE;
type CreateDevice2 = unsafe extern "system" fn(*const CreationParams) -> HSYNTHETICPOINTERDEVICE;
type InjectInput =
    unsafe extern "system" fn(HSYNTHETICPOINTERDEVICE, *const POINTER_TYPE_INFO, u32) -> i32;
type DestroyDevice = unsafe extern "system" fn(HSYNTHETICPOINTERDEVICE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Touchpad,
    Touchscreen,
}

/// A virtual pointing device. Windows removes it when it is dropped.
pub struct Injector {
    kind: Kind,
    device: HSYNTHETICPOINTERDEVICE,
    inject: InjectInput,
    destroy: DestroyDevice,
    /// Where the current gesture is centred, in pixels.
    at: Point,
    span: f64,
    started: Instant,
    last_time: u32,
}

pub fn windows_build() -> u32 {
    let mut info: OSVERSIONINFOW = unsafe { zeroed() };
    info.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
    unsafe { RtlGetVersion(&mut info) };
    info.dwBuildNumber
}

/// Looks up a user32 function at run time, so that the program still starts on
/// versions of Windows that lack it.
fn user32(name: *const u8) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(GetModuleHandleA(s!("user32.dll")), name) }
}

fn missing(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{what} is not available"),
    )
}

impl Injector {
    /// The best device this Windows offers.
    pub fn best() -> io::Result<Self> {
        Self::new(Kind::Touchpad).or_else(|_| Self::new(Kind::Touchscreen))
    }

    pub fn new(kind: Kind) -> io::Result<Self> {
        let inject = user32(s!("InjectSyntheticPointerInput"))
            .ok_or_else(|| missing("InjectSyntheticPointerInput"))?;
        let destroy = user32(s!("DestroySyntheticPointerDevice"))
            .ok_or_else(|| missing("DestroySyntheticPointerDevice"))?;
        let device = match kind {
            Kind::Touchpad => create_touchpad()?,
            Kind::Touchscreen => create_touchscreen()?,
        };
        if device.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            kind,
            device,
            // SAFETY: the names above identify functions with these signatures.
            inject: unsafe {
                transmute::<unsafe extern "system" fn() -> isize, InjectInput>(inject)
            },
            destroy: unsafe {
                transmute::<unsafe extern "system" fn() -> isize, DestroyDevice>(destroy)
            },
            at: Point::default(),
            span: 0.0,
            started: Instant::now(),
            last_time: 0,
        })
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Room for the fingers when a gesture is centred at `at`.
    pub fn reach(&self, at: Point) -> Reach {
        match self.kind {
            Kind::Touchpad => Reach {
                min: 1_500.0,
                max: 8_500.0,
            },
            Kind::Touchscreen => {
                // Both fingers must stay on the monitor, equally far from the cursor.
                let (left, right) = monitor_sides(at);
                let half = (at.x - left).min(right - at.x).clamp(EDGE, 400) as f64;
                Reach {
                    min: 80.0,
                    max: half * 2.0,
                }
            }
        }
    }

    /// Reports the fingers. A `Down` frame starts a gesture centred at `at`.
    pub fn send(&mut self, frame: Frame, at: Point) -> io::Result<()> {
        let touchpad = self.kind == Kind::Touchpad;
        let flags = match frame {
            Frame::Down(span) => {
                self.at = at;
                if !touchpad {
                    // Leave room for both fingers at the edge of the screen.
                    let (left, right) = monitor_sides(at);
                    self.at.x = at.x.clamp(left + EDGE, (right - EDGE).max(left + EDGE));
                }
                self.span = span;
                self.started = Instant::now();
                self.last_time = 0;
                POINTER_FLAG_INRANGE
                    | POINTER_FLAG_INCONTACT
                    | if touchpad { 0 } else { POINTER_FLAG_DOWN }
            }
            Frame::Move(span) => {
                self.span = span;
                POINTER_FLAG_INRANGE
                    | POINTER_FLAG_INCONTACT
                    | if touchpad { 0 } else { POINTER_FLAG_UPDATE }
            }
            Frame::Up => {
                if touchpad {
                    0
                } else {
                    POINTER_FLAG_UP
                }
            }
        } | if touchpad { POINTER_FLAG_CONFIDENCE } else { 0 };

        // Milliseconds since the gesture began; has to increase every time.
        let elapsed = self.started.elapsed().as_millis() as u32 + 1;
        self.last_time = elapsed.max(self.last_time + 1);

        let half = (self.span / 2.0).round() as i32;
        let mut contacts: [POINTER_TYPE_INFO; 2] = unsafe { zeroed() };
        for (id, (contact, dx)) in contacts.iter_mut().zip([-half, half]).enumerate() {
            contact.r#type = if touchpad { PT_TOUCHPAD } else { PT_TOUCH };
            // SAFETY: touch and touchpad contacts both use `touchInfo`.
            let info = unsafe { &mut contact.Anonymous.touchInfo.pointerInfo };
            info.pointerType = contact.r#type;
            info.pointerId = id as u32;
            info.pointerFlags = flags;
            if touchpad {
                info.ptHimetricLocation = POINT {
                    x: PAD_WIDTH / 2 + dx,
                    y: PAD_HEIGHT / 2,
                };
                info.dwTime = self.last_time;
            } else {
                // Relative to the top left corner of the virtual screen.
                let (left, top) = unsafe {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                    )
                };
                info.ptPixelLocation = POINT {
                    x: self.at.x + dx - left,
                    y: self.at.y - top,
                };
            }
        }
        if unsafe { (self.inject)(self.device, contacts.as_ptr(), 2) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.device) }
    }
}

fn create_touchpad() -> io::Result<HSYNTHETICPOINTERDEVICE> {
    // Before this build the ordinal may belong to an unrelated function.
    let build = windows_build();
    if build < TOUCHPAD_BUILD {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("needs Windows build {TOUCHPAD_BUILD}, this is {build}"),
        ));
    }
    let create = user32(s!("CreateSyntheticPointerDevice2"))
        .or_else(|| user32(CREATE_DEVICE2_ORDINAL as *const u8))
        .ok_or_else(|| missing("CreateSyntheticPointerDevice2"))?;
    // SAFETY: documented signature.
    let create: CreateDevice2 = unsafe { transmute(create) };
    let params = CreationParams {
        pointer_type: PT_TOUCHPAD,
        max_count: 5,
        feedback_mode: POINTER_FEEDBACK_NONE,
        monitor: null_mut(),
        width: PAD_WIDTH as u32,
        height: PAD_HEIGHT as u32,
        // Gesture-only: can never move the cursor or click.
        options: SDCO_PHYSICAL_SIZE | SDCO_TOUCHPAD_GESTURE_ONLY,
    };
    Ok(unsafe { create(&params) })
}

fn create_touchscreen() -> io::Result<HSYNTHETICPOINTERDEVICE> {
    let create = user32(s!("CreateSyntheticPointerDevice"))
        .ok_or_else(|| missing("CreateSyntheticPointerDevice"))?;
    // SAFETY: documented signature.
    let create: CreateDevice = unsafe { transmute(create) };
    Ok(unsafe { create(PT_TOUCH, 2, POINTER_FEEDBACK_NONE) })
}

/// First and last pixel column of the monitor that shows `at`.
fn monitor_sides(at: Point) -> (i32, i32) {
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    let point = POINT { x: at.x, y: at.y };
    let ok =
        unsafe { GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info) };
    if ok == 0 {
        return (at.x - 200, at.x + 200);
    }
    (info.rcMonitor.left, info.rcMonitor.right - 1)
}
