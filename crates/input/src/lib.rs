//! Key presses sent to the system, and a look at the screen, for each operating system.
//!
//! This is all that "play in the game" asks of the system, and no more: synthetic key events, as a
//! keyboard would make them, and a picture of the user's own screen, as a screenshot is. Nothing
//! here touches another program's memory, hooks it or listens to its traffic.
//!
//! The two things the rest of the app uses are the traits [`KeySender`] and [`Look`], so that
//! everything above them can be tested with fakes. [`keys`] and [`look`] open the real ones, or say
//! plainly why this system cannot.
//!
//! | | Key presses | Looking at the screen |
//! | :-- | :-- | :-- |
//! | Windows | `SendInput` by scan code | GDI copy of the desktop |
//! | macOS | Quartz events (Accessibility permission) | Quartz display image (Screen Recording permission) |
//! | Linux, X11 | XTEST | the root window |
//! | Linux, Wayland | XTEST through XWayland, for games that run there | `grim`, where the desktop allows it |

mod frame;
mod key;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

pub use frame::{Area, Frame};
pub use key::Key;

use std::fmt;

/// Why something cannot be done, as a sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault(pub String);

impl Fault {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Fault {}

/// Presses and lets go of keys, as a keyboard does.
pub trait KeySender: Send {
    /// Changes of several keys at once: `true` presses, `false` lets go. They are sent together,
    /// in this order, so a chord starts as one.
    fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault>;
}

impl<T: KeySender + ?Sized> KeySender for Box<T> {
    fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault> {
        (**self).send(changes)
    }
}

/// A picture of the screen.
pub trait Look: Send {
    /// The picture of an area of the desktop, or of all of it. Areas are in pixels from the top left
    /// of that picture, and are cut where the screen ends.
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault>;
}

impl<T: Look + ?Sized> Look for Box<T> {
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault> {
        (**self).grab(area)
    }
}

/// What this system lets the app do, found without sending or taking anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Support {
    /// The system and its way of showing windows, such as "Linux, Wayland".
    pub system: String,
    /// Why key presses cannot be sent, if they cannot.
    pub keys: Option<String>,
    /// Why the screen cannot be looked at, if it cannot.
    pub screen: Option<String>,
    /// Why a window of the app cannot stay above the game, if it cannot.
    pub on_top: Option<String>,
    /// Something to know even where it works.
    pub caveat: Option<String>,
}

pub fn support() -> Support {
    #[cfg(target_os = "linux")]
    return linux::support();
    #[cfg(windows)]
    return windows::support();
    #[cfg(target_os = "macos")]
    return macos::support();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    Support { system: "This system".into(), keys: Some(NONE.into()), screen: Some(NONE.into()), on_top: None, caveat: None }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
const NONE: &str = "This system is not supported yet";

/// Opens the way to send key presses.
pub fn keys() -> Result<Box<dyn KeySender>, Fault> {
    #[cfg(target_os = "linux")]
    return linux::keys();
    #[cfg(windows)]
    return windows::keys();
    #[cfg(target_os = "macos")]
    return macos::keys();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    Err(Fault::new(NONE))
}

/// Opens the way to look at the screen.
pub fn look() -> Result<Box<dyn Look>, Fault> {
    #[cfg(target_os = "linux")]
    return linux::look();
    #[cfg(windows)]
    return windows::look();
    #[cfg(target_os = "macos")]
    return macos::look();
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    Err(Fault::new(NONE))
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_system_says_what_it_can_do() {
        let s = super::support();
        assert!(!s.system.is_empty());
        // Whatever the answer is, it is a sentence and not an empty text.
        for why in [&s.keys, &s.screen, &s.on_top, &s.caveat].into_iter().flatten() {
            assert!(why.len() > 10, "{why}");
        }
    }
}
