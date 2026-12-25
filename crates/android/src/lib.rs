//! Sky Toybox as the library an Android app loads (`packaging/android`). Empty elsewhere.
#![cfg(target_os = "android")]

use winit::platform::android::activity::AndroidApp;

/// Where the system's native activity starts the app, on a thread of its own.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if let Err(e) = toybox::run_android(app) {
        eprintln!("the app ended: {e}");
    }
}
