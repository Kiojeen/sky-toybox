//! What the app asks of a phone or tablet: files, the on-screen keyboard, sharing, safe edges.
//!
//! On Android these are calls to `ToyActivity` (`packaging/android`), whose answers come back on
//! other threads. On iPhone and iPad (`apple`) the app runs on the system's own thread and calls it
//! directly. Everywhere else the crate is there and does nothing, so that the app has no conditions
//! of its own around each call.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
use android as system;
#[cfg(target_os = "ios")]
mod apple;
#[cfg(target_os = "ios")]
use apple as system;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod elsewhere;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
use elsewhere as system;

#[cfg(any(target_os = "ios", test))]
mod copying;
#[cfg(any(target_os = "ios", test))]
mod typing;

/// Whether this build is for phones and tablets.
pub const HERE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// Whether the Sky installed on the device can be read. Android lets every app read installed
/// packages; iPhone and iPad keep each app's files to itself.
pub const READS_INSTALLED_SKY: bool = cfg!(target_os = "android");

/// What covers the edges of the screen, in pixels: the clock, the camera's hole, the keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    /// How far the on-screen keyboard reaches up from the bottom, or nothing while it is away.
    pub keyboard: f32,
}

/// What came from the on-screen keyboard, and from the system's Back.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    /// A word that is still being put together, shown but not entered.
    Draft(String),
    Text(String),
    /// Characters to take away before the cursor.
    Erase(usize),
    Enter,
    Back,
}

static EDGES: Mutex<Edges> = Mutex::new(Edges { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0, keyboard: 0.0 });
static TYPED: Mutex<Vec<Typed>> = Mutex::new(Vec::new());
type Waker = Box<dyn Fn() + Send>;
static WAKE: Mutex<Option<Waker>> = Mutex::new(None);
/// The app went to the background and has not saved since.
static LEFT: AtomicBool = AtomicBool::new(false);

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `wake` is called when something of the below has changed, so that a frame is drawn.
pub fn on_change(wake: impl Fn() + Send + 'static) {
    *held(&WAKE) = Some(Box::new(wake));
}

#[allow(dead_code)]
fn changed() {
    if let Some(wake) = &*held(&WAKE) {
        wake();
    }
}

/// Call before the window is made: where the app may keep its files, and what to be told of.
#[cfg(target_os = "ios")]
pub fn start() {
    system::start();
}

pub fn edges() -> Edges {
    #[cfg(target_os = "ios")]
    system::measure();
    *held(&EDGES)
}

/// Everything typed since the last call.
pub fn typed() -> Vec<Typed> {
    std::mem::take(&mut *held(&TYPED))
}

/// True once after the app went to the background, where the system may end it without a word.
pub fn left() -> bool {
    LEFT.swap(false, Ordering::Relaxed)
}

/// Shows or puts away the on-screen keyboard.
pub fn keyboard(show: bool) {
    system::keyboard(show);
}

/// Keeps the screen on, or lets it go dark again as the user has set it.
pub fn stay_awake(on: bool) {
    system::stay_awake(on);
}

/// Asks for files with the system's own picker and waits. What was chosen is copied into the
/// app's cache, since the system only lends a file. Not for the thread that draws.
pub fn pick_files(many: bool) -> Vec<PathBuf> {
    system::pick_files(many)
}

/// Whether a file is a copy that [`pick_files`] made and that the user cannot reach, so that work
/// saved into it would be as good as lost. Known only on iPhone and iPad.
pub fn is_lent(file: &Path) -> bool {
    system::is_lent(file)
}

/// Where a copy of the game is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Folder,
    Zip,
}

/// Lets the user choose a folder or a zip file with the game in it and copies that into `to`,
/// leaving out what is there already. `step` gets the bytes done and to do, and stops it by
/// returning false. `Ok(false)` if nothing was chosen or it was stopped.
pub fn fetch_folder(from: From, to: &Path, step: &mut dyn FnMut(u64, u64) -> bool) -> Result<bool, String> {
    system::fetch_folder(from, to, step)
}

/// The packages that the game installed on this device is made of. Any app may read them. None
/// if there is no game.
pub fn installed_sky() -> Vec<PathBuf> {
    system::installed_sky()
}

/// Tells the system that a file or folder can be had again, so that it is not in the copies the
/// device makes of itself. Only iPhone and iPad put the app's own folder in there.
pub fn leave_out_of_backups(at: &Path) {
    system::leave_out_of_backups(at);
}

/// The app's own folder on shared storage, which a computer reaches over the cable.
pub fn own_folder() -> Option<PathBuf> {
    system::own_folder()
}

/// Offers a finished file to other apps, after telling the gallery of it.
pub fn share(file: &Path) {
    system::share(file);
}

/// Has the gallery and other apps see a finished file.
pub fn announce(file: &Path) {
    system::announce(file);
}

/// What a finger is to feel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Touch {
    /// Something was tapped.
    Tap,
    /// A value went one step on.
    Tick,
    /// A finger rested long enough for something to happen.
    Hold,
    Done,
    Failed,
}

static FEELS: AtomicBool = AtomicBool::new(true);
/// When the motor was last used.
static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
/// A motor cannot tell ticks apart that come faster.
const TICKS: std::time::Duration = std::time::Duration::from_millis(35);

/// Turns [`feel`] on or off.
pub fn feels(on: bool) {
    FEELS.store(on, Ordering::Relaxed);
}

/// Lets the phone's motor answer a touch, as strongly as the system is set to.
pub fn feel(what: Touch) {
    if !HERE || !FEELS.load(Ordering::Relaxed) {
        return;
    }
    let now = std::time::Instant::now();
    let mut last = held(&LAST);
    if what == Touch::Tick && last.is_some_and(|l| now - l < TICKS) {
        return;
    }
    *last = Some(now);
    system::feel(what);
}

pub fn copy_text(text: &str) {
    system::copy_text(text);
}

/// Opens a web address in the browser.
pub fn browse(address: &str) {
    system::browse(address);
}

/// Goes to the background, as the system's Back does on an app's first page.
pub fn step_back() {
    system::step_back();
}
