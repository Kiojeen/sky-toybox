//! What an iPhone or iPad wants to know before an app may be heard, and when it may not.

use crate::mix::RATE;
use anyhow::{Result, anyhow};
use block2::RcBlock;
use objc2_avf_audio::{
    AVAudioSession, AVAudioSessionCategoryPlayback, AVAudioSessionInterruptionNotification, AVAudioSessionInterruptionType, AVAudioSessionInterruptionTypeKey,
    AVAudioSessionSetActiveOptions,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNumber, NSString, ns_string};
use std::ptr::NonNull;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

/// A call or another app took the output away.
static TAKEN: AtomicBool = AtomicBool::new(false);
/// It can be had again since.
static BACK: AtomicBool = AtomicBool::new(false);

/// Asks for the output, before a stream is opened: as an app that plays, which the switch for
/// silence does not turn off, and in blocks of about this many frames.
pub fn begin(frames: u32) -> Result<()> {
    static WATCH: Once = Once::new();
    WATCH.call_once(watch);
    // SAFETY: Apple allows these calls from any thread, and the category is a constant of theirs.
    unsafe {
        let s = AVAudioSession::sharedInstance();
        let playing = AVAudioSessionCategoryPlayback.ok_or_else(|| anyhow!("no way to play sound"))?;
        s.setCategory_error(playing).map_err(|e| anyhow!("{e}"))?;
        // Wishes. What came of them is read as the stream is opened.
        let _ = s.setPreferredSampleRate_error(f64::from(RATE));
        let _ = s.setPreferredIOBufferDuration_error(f64::from(frames) / f64::from(RATE));
        s.setActive_error(true).map_err(|e| anyhow!("The sound output cannot be had now: {e}"))
    }
}

/// Gives the output back, so that music another app was playing goes on.
pub fn end() {
    // SAFETY: as above. It is refused while something still plays, which is as well.
    let _ = unsafe { AVAudioSession::sharedInstance().setActive_withOptions_error(false, AVAudioSessionSetActiveOptions::NotifyOthersOnDeactivation) };
}

/// True once after the output was taken away and can be had again. A stream from before stays
/// silent, unless whoever took it says that the sound should go on, which not all do.
pub fn came_back() -> bool {
    BACK.swap(false, Ordering::Relaxed)
}

fn back() {
    if TAKEN.swap(false, Ordering::Relaxed) {
        BACK.store(true, Ordering::Relaxed);
    }
}

fn watch() {
    let on = |name: &NSString, f: fn(&NSNotification)| {
        // SAFETY: the system hands over one that lives for the call.
        let block = RcBlock::new(move |n: NonNull<NSNotification>| f(unsafe { n.as_ref() }));
        // SAFETY: no object to filter by, and the functions may be called on any thread.
        let observer = unsafe { NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
        // For as long as the app runs.
        std::mem::forget(observer);
    };
    // SAFETY: a constant of the system.
    if let Some(name) = unsafe { AVAudioSessionInterruptionNotification } {
        on(name, |n| {
            // SAFETY: a constant of the system.
            let kind = n.userInfo().zip(unsafe { AVAudioSessionInterruptionTypeKey }).and_then(|(i, key)| i.objectForKey(key));
            let kind = kind.and_then(|k| k.downcast::<NSNumber>().ok()).map(|k| AVAudioSessionInterruptionType(k.unsignedIntegerValue()));
            if kind == Some(AVAudioSessionInterruptionType::Began) { TAKEN.store(true, Ordering::Relaxed) } else { back() }
        });
    }
    // The end of an interruption is not always told; being in front again is.
    on(ns_string!("UIApplicationDidBecomeActiveNotification"), |_| back());
}
