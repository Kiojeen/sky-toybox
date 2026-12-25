//! iPhone and iPad, by calls to UIKit.
//!
//! The app runs on the main thread, as everything that touches the window has to. What the system is
//! asked for is done a moment later on that thread and not at once, because it can lead straight
//! back into the window library, which is in the middle of a frame.

mod files;
mod keys;

use super::{EDGES, Edges, LEFT, Touch, Typed, changed, held};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSDictionary, NSHomeDirectory, NSNotification, NSNotificationCenter, NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey, NSValue};
use objc2_ui_kit::{
    NSValueUIGeometryExtensions, UIActivityViewController, UIApplication, UIApplicationWillResignActiveNotification, UIImpactFeedbackGenerator,
    UIImpactFeedbackStyle, UIKeyboardFrameEndUserInfoKey, UIKeyboardWillChangeFrameNotification, UIKeyboardWillHideNotification, UINotificationFeedbackGenerator,
    UINotificationFeedbackType, UIPasteboard, UISelectionFeedbackGenerator, UIViewController, UIWindow,
};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

pub use files::{fetch_folder, is_lent, pick_files};
pub use keys::keyboard;

/// Where the keyboard is on the screen, in points, while it is there.
static KEYBOARD: Mutex<Option<[f64; 4]>> = Mutex::new(None);

fn later(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            f(mtm);
        }
    });
}

/// The one window, once it is made.
fn window(mtm: MainThreadMarker) -> Option<Retained<UIWindow>> {
    // The newer way asks for scenes, which the window library does not have.
    #[allow(deprecated)]
    UIApplication::sharedApplication(mtm).windows().firstObject()
}

/// The controller on top, which has to be the one that shows the next.
fn front(mtm: MainThreadMarker) -> Option<Retained<UIViewController>> {
    let mut top = window(mtm)?.rootViewController()?;
    while let Some(next) = top.presentedViewController().filter(|n| !n.isBeingDismissed()) {
        top = next;
    }
    Some(top)
}

fn url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

fn home() -> PathBuf {
    PathBuf::from(NSHomeDirectory().to_string())
}

fn documents() -> PathBuf {
    home().join("Documents")
}

pub fn start() {
    let home = home();
    let [kept, cache, documents] = ["Library/Application Support", "Library/Caches", "Documents"].map(|d| home.join(d));
    // SAFETY: called first thing in the program, before it has other threads.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", &kept);
        std::env::set_var("XDG_DATA_HOME", &kept);
        std::env::set_var("XDG_CACHE_HOME", &cache);
        std::env::set_var("XDG_PICTURES_DIR", documents.join("Pictures"));
    }
    for dir in [&kept, &cache, &documents] {
        let _ = std::fs::create_dir_all(dir);
    }
    // Also when the control centre or a call comes in front: saving once too often does no harm,
    // and in the background there may be no more frames to do it in.
    // SAFETY: the names are UIKit's own, and it posts them on the main thread.
    unsafe {
        notice(UIApplicationWillResignActiveNotification, |_| {
            LEFT.store(true, Ordering::Relaxed);
            changed();
        });
        notice(UIKeyboardWillChangeFrameNotification, |n| {
            let end = n.userInfo().and_then(|i| i.objectForKey(UIKeyboardFrameEndUserInfoKey)).and_then(|v| v.downcast::<NSValue>().ok());
            *held(&KEYBOARD) = end.map(|v| v.CGRectValue()).map(|r| [r.origin.x, r.origin.y, r.size.width, r.size.height]);
            changed();
        });
        notice(UIKeyboardWillHideNotification, |_| {
            *held(&KEYBOARD) = None;
            changed();
        });
    }
}

/// Has `f` called with each notification of this name for as long as the app runs.
fn notice(name: &NSString, f: impl Fn(&NSNotification) + 'static) {
    let block = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
        // SAFETY: the system hands over one that lives for the call.
        f(unsafe { n.as_ref() });
    });
    // SAFETY: no object to filter by, and without a queue the block runs where it is posted.
    let observer = unsafe { NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
    std::mem::forget(observer);
}

/// Reads what covers the edges of the window. Before each frame, and only on the main thread.
pub fn measure() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(window) = window(mtm) else { return };
    keys::attach(&window, mtm);
    let (safe, all, scale) = (window.safeAreaInsets(), window.bounds(), window.screen().scale());
    let keyboard = held(&KEYBOARD).map_or(0.0, |[x, y, w, h]| {
        let on_screen = CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } };
        let r = window.convertRect_fromWindow(on_screen, None);
        let bottom = all.size.height;
        // One that floats over an iPad's screen covers no edge.
        if r.origin.y + r.size.height + 1.0 < bottom { 0.0 } else { (bottom - r.origin.y).clamp(0.0, bottom) }
    });
    let px = |v: f64| (v * scale) as f32;
    *held(&EDGES) = Edges { left: px(safe.left), top: px(safe.top), right: px(safe.right), bottom: px(safe.bottom), keyboard: px(keyboard) };
}

pub fn stay_awake(on: bool) {
    later(move |mtm| UIApplication::sharedApplication(mtm).setIdleTimerDisabled(on));
}

/// No app reads another one's files here.
pub fn installed_sky() -> Vec<PathBuf> {
    Vec::new()
}

/// What the Files app and a computer show as the app's folder.
pub fn own_folder() -> Option<PathBuf> {
    Some(documents())
}

pub fn leave_out_of_backups(at: &Path) {
    let yes = NSNumber::new_bool(true);
    // SAFETY: this key takes a yes or no.
    if let Err(e) = unsafe { url(at).setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey) } {
        eprintln!("{} goes into backups: {e}", at.display());
    }
}

pub fn share(file: &Path) {
    let file = file.to_path_buf();
    later(move |mtm| {
        let (Some(front), Some(window)) = (front(mtm), window(mtm)) else { return };
        let what: Retained<AnyObject> = url(&file).into();
        // SAFETY: a file's address is among what can be shared.
        let sheet = unsafe { UIActivityViewController::initWithActivityItems_applicationActivities(UIActivityViewController::alloc(mtm), &NSArray::from_retained_slice(&[what]), None) };
        // An iPad shows it beside something and ends the app if it is not told beside what.
        if let Some(p) = sheet.popoverPresentationController() {
            let all = window.bounds().size;
            p.setSourceView(Some(&window));
            p.setSourceRect(CGRect { origin: CGPoint { x: all.width / 2.0, y: all.height - 1.0 }, size: CGSize { width: 1.0, height: 1.0 } });
        }
        front.presentViewController_animated_completion(&sheet, true, None);
    });
}

/// The Files app sees the app's folder as it is, and the photos take only what is shared to them.
pub fn announce(_file: &Path) {}

pub fn feel(what: Touch) {
    let play = move |mtm: MainThreadMarker| match what {
        Touch::Tap | Touch::Hold => {
            let style = if what == Touch::Tap { UIImpactFeedbackStyle::Light } else { UIImpactFeedbackStyle::Medium };
            // What takes its place is only there from iOS 17.5 on.
            #[allow(deprecated)]
            UIImpactFeedbackGenerator::initWithStyle(UIImpactFeedbackGenerator::alloc(mtm), style).impactOccurred();
        }
        Touch::Tick => UISelectionFeedbackGenerator::new(mtm).selectionChanged(),
        Touch::Done => UINotificationFeedbackGenerator::new(mtm).notificationOccurred(UINotificationFeedbackType::Success),
        Touch::Failed => UINotificationFeedbackGenerator::new(mtm).notificationOccurred(UINotificationFeedbackType::Error),
    };
    // At once where possible: a key of the pad is felt as it sounds.
    match MainThreadMarker::new() {
        Some(mtm) => play(mtm),
        None => later(play),
    }
}

pub fn copy_text(text: &str) {
    let text = text.to_owned();
    // SAFETY: text is what this property takes.
    later(move |_| unsafe { UIPasteboard::generalPasteboard().setString(Some(&NSString::from_str(&text))) });
}

pub fn browse(address: &str) {
    let address = address.to_owned();
    later(move |mtm| {
        if let Some(to) = NSURL::URLWithString(&NSString::from_str(&address)) {
            // SAFETY: there are no options whose types could be wrong.
            unsafe { UIApplication::sharedApplication(mtm).openURL_options_completionHandler(&to, &NSDictionary::new(), None) };
        }
    });
}

/// Apps do not leave by themselves here: the user swipes up.
pub fn step_back() {}
