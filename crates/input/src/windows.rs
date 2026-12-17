//! Windows: `SendInput` with scan codes, and a GDI copy of the desktop.
//!
//! Scan codes name the place of a key, as the game's pad does, whatever the keyboard layout says
//! is printed on it. A copy through GDI shows what the desktop compositor shows: a game in a
//! window or borderless full screen is there, one in exclusive full screen may be black.

use super::{Area, Fault, Frame, Key, KeySender, Look, Support};
use std::mem::size_of;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, SendInput};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

pub fn support() -> Support {
    Support {
        system: "Windows".into(),
        caveat: Some("A game that runs as administrator only takes key presses from the app if the app runs as administrator too".into()),
        ..Support::default()
    }
}

pub fn keys() -> Result<Box<dyn KeySender>, Fault> {
    Ok(Box::new(Sender))
}

pub fn look() -> Result<Box<dyn Look>, Fault> {
    Ok(Box::new(Desktop))
}

struct Sender;

impl KeySender for Sender {
    fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault> {
        let inputs: Vec<INPUT> = changes
            .iter()
            .map(|(key, down)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: key.evdev(), dwFlags: KEYEVENTF_SCANCODE | if *down { 0 } else { KEYEVENTF_KEYUP }, time: 0, dwExtraInfo: 0 } },
            })
            .collect();
        if inputs.is_empty() {
            return Ok(());
        }
        // SAFETY: the array lives through the call and its length and element size are given.
        let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err(Fault::new("Windows did not take the key presses. A program that runs as administrator blocks them from one that does not"))
        }
    }
}

struct Desktop;

impl Look for Desktop {
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault> {
        // SAFETY: plain system calls; every handle that is made is freed on every way out.
        unsafe {
            let (ox, oy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (sw, sh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(0) as u32, GetSystemMetrics(SM_CYVIRTUALSCREEN).max(0) as u32);
            let a = area.unwrap_or(Area::new(0, 0, sw, sh)).within(sw, sh).ok_or_else(|| Fault::new("That part is not on the screen"))?;
            if u64::from(a.w) * u64::from(a.h) > super::frame::MOST_PIXELS {
                return Err(Fault::new("The screen is larger than the app reads"));
            }
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                return Err(Fault::new("The screen could not be opened"));
            }
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, a.w as i32, a.h as i32);
            let mut result = Err(Fault::new("The screen could not be copied"));
            if !memory.is_null() && !bitmap.is_null() {
                let old = SelectObject(memory, bitmap);
                if BitBlt(memory, 0, 0, a.w as i32, a.h as i32, screen, ox + a.x, oy + a.y, SRCCOPY | CAPTUREBLT) != 0 {
                    let mut info: BITMAPINFO = std::mem::zeroed();
                    // A negative height asks for the top row first.
                    info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: a.w as i32, biHeight: -(a.h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
                    let mut bgra = vec![0u8; a.w as usize * a.h as usize * 4];
                    if GetDIBits(memory, bitmap, 0, a.h, bgra.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS) != 0 {
                        let mut rgba = Vec::with_capacity(bgra.len());
                        for p in bgra.chunks_exact(4) {
                            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
                        }
                        result = Ok(Frame { x: a.x, y: a.y, width: a.w, height: a.h, rgba });
                    }
                }
                SelectObject(memory, old);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !memory.is_null() {
                DeleteDC(memory);
            }
            ReleaseDC(std::ptr::null_mut(), screen);
            result
        }
    }
}
