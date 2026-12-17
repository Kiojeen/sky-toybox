//! macOS: Quartz events for key presses and a Quartz image of the main display.
//!
//! Both need the user's permission, given once in System Settings, and both fail quietly without
//! it, which is why [`support`] asks first.

use super::{Area, Fault, Frame, Key, KeySender, Look, Support};
use core_graphics::display::CGDisplay;
use core_graphics::event::{CGEvent, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

fn may_press() -> bool {
    // SAFETY: a plain query with no arguments.
    unsafe { AXIsProcessTrusted() }
}

fn may_look() -> bool {
    // SAFETY: a plain query with no arguments.
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn support() -> Support {
    Support {
        system: "macOS".into(),
        keys: (!may_press()).then(|| "Allow Sky Toybox to control the computer: System Settings, Privacy and Security, Accessibility".into()),
        screen: (!may_look()).then(|| "Allow Sky Toybox to record the screen: System Settings, Privacy and Security, Screen Recording".into()),
        on_top: None,
        caveat: Some("Only the main display is looked at, so the game has to be on it".into()),
    }
}

pub fn keys() -> Result<Box<dyn KeySender>, Fault> {
    match support().keys {
        Some(why) => Err(Fault::new(why)),
        None => Ok(Box::new(Sender)),
    }
}

pub fn look() -> Result<Box<dyn Look>, Fault> {
    match support().screen {
        Some(why) => Err(Fault::new(why)),
        None => Ok(Box::new(Main)),
    }
}

struct Sender;

impl KeySender for Sender {
    fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault> {
        // The source is made here because it cannot move between threads.
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|()| Fault::new("macOS did not give a source for key presses"))?;
        for (key, down) in changes {
            let event = CGEvent::new_keyboard_event(source.clone(), key.mac(), *down).map_err(|()| Fault::new("macOS did not make the key press"))?;
            event.post(CGEventTapLocation::HID);
        }
        Ok(())
    }
}

struct Main;

impl Look for Main {
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault> {
        let image = CGDisplay::main().image().ok_or_else(|| Fault::new("The screen could not be copied"))?;
        let (w, h, row) = (image.width(), image.height(), image.bytes_per_row());
        if image.bits_per_pixel() != 32 || w as u64 * h as u64 > super::frame::MOST_PIXELS {
            return Err(Fault::new("The screen has a colour layout that the app does not read"));
        }
        let data = image.data();
        let bytes = data.bytes();
        if bytes.len() < row * h || row < w * 4 {
            return Err(Fault::new("The screen came back too short"));
        }
        // Blue, green, red and alpha, which the display fills with 255.
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for p in bytes[y * row..y * row + w * 4].chunks_exact(4) {
                rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
        let all = Frame { x: 0, y: 0, width: w as u32, height: h as u32, rgba };
        match area {
            None => Ok(all),
            Some(a) => all.crop(a).ok_or_else(|| Fault::new("That part is not on the screen")),
        }
    }
}
