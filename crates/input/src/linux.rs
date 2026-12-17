//! Linux: the X protocol for key presses and, on X11, for the picture; `grim` for the picture on
//! Wayland desktops that allow it.
//!
//! XTEST is how test tools and remote desktops press keys. On a Wayland desktop it reaches the
//! programs that run through XWayland, which is how Steam starts the game, and nothing else.

use super::{Area, Fault, Frame, Key, KeySender, Look, Support};
use std::process::Command;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, Window};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

fn set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// The session shows windows through Wayland.
pub fn wayland() -> bool {
    set("WAYLAND_DISPLAY") || std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
}

fn desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase()
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Why `grim` cannot be used here, or `None` when it may work.
fn grim_problem() -> Option<String> {
    let d = desktop();
    if d.contains("gnome") || d.contains("kde") {
        return Some("GNOME and KDE do not let programs look at the screen without asking each time. Use a session on X11, or pause by hand".into());
    }
    (!on_path("grim")).then(|| "Looking at the screen on Wayland needs the program grim, which Hyprland, Sway and similar desktops can run. Install it, or pause by hand".into())
}

fn x11_problem() -> Option<String> {
    if !set("DISPLAY") {
        return Some("There is no X display, so no key presses can be sent. A Wayland session needs XWayland, which most have".into());
    }
    RustConnection::connect(None).err().map(|e| format!("The X display could not be opened: {e}"))
}

pub fn support() -> Support {
    let wl = wayland();
    Support {
        system: if wl { "Linux, Wayland" } else { "Linux, X11" }.into(),
        keys: x11_problem(),
        screen: if wl { grim_problem() } else { x11_problem().map(|_| "There is no X display to look at".to_owned()) },
        on_top: wl.then(|| "Wayland desktops do not let a program keep its own window above the others. A window rule can: on Hyprland float and pin the window, on Sway floating and sticky".into()),
        caveat: wl.then(|| "Key presses reach a game that runs through XWayland, which is how Steam starts it unless you changed that".into()),
    }
}

pub fn keys() -> Result<Box<dyn KeySender>, Fault> {
    if let Some(why) = x11_problem() {
        return Err(Fault::new(why));
    }
    let (conn, n) = RustConnection::connect(None).map_err(|e| Fault::new(format!("The X display could not be opened: {e}")))?;
    let setup = conn.setup();
    let root = setup.roots.get(n).ok_or_else(|| Fault::new("The X display has no screen"))?.root;
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let version = conn.xtest_get_version(2, 1).map_err(|e| Fault::new(e.to_string()))?.reply();
    version.map_err(|_| Fault::new("The X display does not offer the XTEST extension, so key presses cannot be sent"))?;
    Ok(Box::new(Sender { conn, root, min, max }))
}

struct Sender {
    conn: RustConnection,
    root: Window,
    min: u8,
    max: u8,
}

impl KeySender for Sender {
    fn send(&mut self, changes: &[(Key, bool)]) -> Result<(), Fault> {
        for (key, down) in changes {
            // X numbers keys 8 above the Linux input code.
            let code = u8::try_from(key.evdev() + 8).ok().filter(|c| (self.min..=self.max).contains(c));
            let code = code.ok_or_else(|| Fault::new(format!("The X display has no key for {}", key.name())))?;
            let kind = if *down { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT };
            self.conn.xtest_fake_input(kind, code, 0, self.root, 0, 0, 0).map_err(|e| Fault::new(e.to_string()))?;
        }
        self.conn.flush().map_err(|e| Fault::new(e.to_string()))
    }
}

pub fn look() -> Result<Box<dyn Look>, Fault> {
    if wayland() {
        if let Some(why) = grim_problem() {
            return Err(Fault::new(why));
        }
        return Ok(Box::new(Grim));
    }
    if !set("DISPLAY") {
        return Err(Fault::new("There is no X display to look at"));
    }
    let (conn, n) = RustConnection::connect(None).map_err(|e| Fault::new(format!("The X display could not be opened: {e}")))?;
    let setup = conn.setup();
    let screen = setup.roots.get(n).ok_or_else(|| Fault::new("The X display has no screen"))?;
    // Only the usual layout is read: 32 bits a pixel, red, green and blue in the lowest 24.
    let format = setup.pixmap_formats.iter().find(|f| f.depth == screen.root_depth);
    let visual = screen.allowed_depths.iter().flat_map(|d| &d.visuals).find(|v| v.visual_id == screen.root_visual);
    let usual = format.is_some_and(|f| f.bits_per_pixel == 32)
        && visual.is_some_and(|v| (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0x00ff00, 0x0000ff))
        && setup.image_byte_order == x11rb::protocol::xproto::ImageOrder::LSB_FIRST;
    if !usual {
        return Err(Fault::new("The X display uses a colour layout that the app does not read"));
    }
    let (root, size) = (screen.root, (screen.width_in_pixels, screen.height_in_pixels));
    Ok(Box::new(Root { conn, root, size }))
}

struct Root {
    conn: RustConnection,
    root: Window,
    size: (u16, u16),
}

impl Look for Root {
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault> {
        let want = area.unwrap_or(Area::new(0, 0, u32::from(self.size.0), u32::from(self.size.1)));
        let a = want.within(u32::from(self.size.0), u32::from(self.size.1)).ok_or_else(|| Fault::new("That part is not on the screen"))?;
        let reply = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.root, a.x as i16, a.y as i16, a.w as u16, a.h as u16, !0)
            .map_err(|e| Fault::new(e.to_string()))?
            .reply()
            .map_err(|e| Fault::new(format!("The screen could not be read: {e}")))?;
        let n = a.w as usize * a.h as usize;
        if reply.data.len() < n * 4 {
            return Err(Fault::new("The screen came back too short"));
        }
        // Blue, green, red and a byte that holds nothing.
        let mut rgba = Vec::with_capacity(n * 4);
        for p in reply.data[..n * 4].chunks_exact(4) {
            rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
        Ok(Frame { x: a.x, y: a.y, width: a.w, height: a.h, rgba })
    }
}

/// `grim` writes the whole desktop, and the part that is wanted is cut from it here: its own way
/// to name a part counts in the compositor's layout, which is not the picture's.
struct Grim;

impl Look for Grim {
    fn grab(&mut self, area: Option<Area>) -> Result<Frame, Fault> {
        let out = Command::new("grim").args(["-t", "ppm", "-"]).output().map_err(|e| Fault::new(format!("grim could not be started: {e}")))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            return Err(Fault::new(format!("grim could not take the picture: {}", said.lines().next().unwrap_or("no reason given"))));
        }
        let all = Frame::from_ppm(&out.stdout).ok_or_else(|| Fault::new("grim wrote a picture that cannot be read"))?;
        match area {
            None => Ok(all),
            Some(a) => all.crop(a).ok_or_else(|| Fault::new("That part is not on the screen")),
        }
    }
}
