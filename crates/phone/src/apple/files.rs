//! The system's file picker, and what it lends.

use super::{documents, front, held, home, later, leave_out_of_backups, url};
use crate::From;
use crate::copying::{self, End};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSError, NSFileCoordinator, NSFileCoordinatorReadingOptions, NSNumber, NSObject, NSURL, NSURLVolumeAvailableCapacityForImportantUsageKey,
};
use objc2_ui_kit::{UIAdaptivePresentationControllerDelegate, UIDocumentPickerDelegate, UIDocumentPickerViewController, UIPresentationController};
use objc2_uniform_type_identifiers::{UTType, UTTypeFolder, UTTypeItem, UTTypeZIP};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

/// A file or folder of another app or of iCloud, open to this one until it is dropped.
struct Lent {
    url: Retained<NSURL>,
    /// The system lent it and wants to be told when it is no longer needed.
    open: bool,
}

// SAFETY: an address does not change once it is made, and Apple lets any thread use it.
unsafe impl Send for Lent {}

impl Lent {
    fn new(url: Retained<NSURL>) -> Self {
        // SAFETY: balanced in `drop`.
        let open = unsafe { url.startAccessingSecurityScopedResource() };
        Self { url, open }
    }

    fn path(&self) -> Option<PathBuf> {
        self.url.to_file_path()
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        if self.open {
            // SAFETY: it was opened by `new`.
            unsafe { self.url.stopAccessingSecurityScopedResource() };
        }
    }
}

/// Who waits for what the user chooses.
static WAITING: Mutex<Option<Sender<Vec<Lent>>>> = Mutex::new(None);

fn answer(files: Vec<Lent>) {
    if let Some(tx) = held(&WAITING).take() {
        let _ = tx.send(files);
    }
}

thread_local! {
    /// The picker does not keep the one it tells.
    static LISTENER: RefCell<Option<Retained<Listener>>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: a plain object may be subclassed, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ToyboxListener"]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl UIDocumentPickerDelegate for Listener {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            answer(urls.iter().map(Lent::new).collect());
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _: &UIDocumentPickerViewController) {
            answer(Vec::new());
        }
    }

    unsafe impl UIAdaptivePresentationControllerDelegate for Listener {
        /// Swiped away. Nobody is left waiting if the picker already told of it.
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn dismissed(&self, _: &UIPresentationController) {
            answer(Vec::new());
        }
    }
);

#[derive(Clone, Copy)]
enum Kind {
    Any,
    Folder,
    Zip,
}

/// Shows the picker and waits. Not for the main thread, which has to show it.
fn choose(kind: Kind, many: bool) -> Vec<Lent> {
    if MainThreadMarker::new().is_some() {
        return Vec::new();
    }
    let (tx, rx) = channel();
    // Whoever asked before and got no answer gets none now.
    *held(&WAITING) = Some(tx);
    later(move |mtm| {
        let Some(front) = front(mtm) else { return answer(Vec::new()) };
        // SAFETY: constants of the system.
        let kind: &UTType = unsafe {
            match kind {
                Kind::Any => UTTypeItem,
                Kind::Folder => UTTypeFolder,
                Kind::Zip => UTTypeZIP,
            }
        };
        let picker = UIDocumentPickerViewController::initForOpeningContentTypes(UIDocumentPickerViewController::alloc(mtm), &NSArray::from_slice(&[kind]));
        picker.setAllowsMultipleSelection(many);
        // SAFETY: the usual way to make an object.
        let listener: Retained<Listener> = unsafe { msg_send![super(Listener::alloc(mtm).set_ivars(())), init] };
        picker.setDelegate(Some(ProtocolObject::from_ref(&*listener)));
        if let Some(p) = picker.presentationController() {
            // SAFETY: it is kept below for as long as the picker is there.
            unsafe { p.setDelegate(Some(ProtocolObject::from_ref(&*listener))) };
        }
        LISTENER.with(|l| *l.borrow_mut() = Some(listener));
        front.presentViewController_animated_completion(&picker, true, None);
    });
    rx.recv().unwrap_or_default()
}

/// Hands `f` a file that iCloud may first have to bring to the device, and waits for that.
fn read_when_here(url: &NSURL, f: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let done = RefCell::new(Err("The file cannot be read".to_owned()));
    let mut error: Option<Retained<NSError>> = None;
    let block = RcBlock::new(|at: NonNull<NSURL>| {
        // SAFETY: the system hands over one that lives for the call.
        if let Some(path) = unsafe { at.as_ref() }.to_file_path() {
            *done.borrow_mut() = f(&path);
        }
    });
    NSFileCoordinator::new().coordinateReadingItemAtURL_options_error_byAccessor(url, NSFileCoordinatorReadingOptions::empty(), Some(&mut error), &block);
    drop(block);
    match error {
        Some(e) => Err(e.localizedDescription().to_string()),
        None => done.into_inner(),
    }
}

/// The part of a path below the app's own folder. The system writes the way there with and without
/// `/private` in front.
fn below_own(path: &Path) -> Option<PathBuf> {
    let [path, own] = [path, &documents()].map(|p| p.canonicalize().ok());
    path?.strip_prefix(own?).ok().map(Path::to_path_buf)
}

fn lent() -> PathBuf {
    home().join("Library/Caches/picked")
}

/// Whether a path is that of a copy made by [`pick_files`].
pub fn is_lent(path: &Path) -> bool {
    path.starts_with(lent())
}

pub fn pick_files(many: bool) -> Vec<PathBuf> {
    let chosen = choose(Kind::Any, many);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let mut out = Vec::new();
    for (i, file) in chosen.iter().enumerate() {
        let Some(path) = file.path() else { continue };
        // What is in the app's own folder is used where it is, so that a project saved from here is
        // the one that was opened.
        if let Some(own) = below_own(&path) {
            out.push(documents().join(own));
            continue;
        }
        // Each in a folder of its own, so that two of one name stay apart.
        let to = lent().join(at.to_string()).join(i.to_string());
        let to = to.join(path.file_name().unwrap_or("file".as_ref()));
        let copied = read_when_here(&file.url, &|from| {
            let made = to.parent().map_or(Ok(()), std::fs::create_dir_all);
            made.and_then(|()| std::fs::copy(from, &to)).map(|_| ()).map_err(|e| e.to_string())
        });
        match copied {
            Ok(()) => out.push(to),
            Err(e) => eprintln!("{} cannot be opened: {e}", path.display()),
        }
    }
    out
}

/// What the device could make room for, in bytes.
fn free() -> Option<u64> {
    // SAFETY: a constant of the system.
    let key = unsafe { NSURLVolumeAvailableCapacityForImportantUsageKey };
    let all = url(&home()).resourceValuesForKeys_error(&NSArray::from_slice(&[key])).ok()?;
    let n = all.objectForKey(key)?.downcast::<NSNumber>().ok()?;
    Some(n.as_u64())
}

pub fn fetch_folder(from: From, to: &Path, step: &mut dyn FnMut(u64, u64) -> bool) -> Result<bool, String> {
    let kind = if from == From::Zip { Kind::Zip } else { Kind::Folder };
    let Some(chosen) = choose(kind, false).into_iter().next() else { return Ok(false) };
    let path = chosen.path().ok_or("What you chose is not a file on this device")?;
    if from == From::Folder && below_own(&path).is_some() {
        return Err("This folder is in the app's own folder already and needs no copy. Press \u{201c}Look again\u{201d}.".into());
    }
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    leave_out_of_backups(to);
    let ended = match from {
        From::Folder => {
            let bring = |file: &Path| read_when_here(&url(file), &|_| Ok(()));
            copying::folder(&path, to, free(), &bring, step)
        }
        From::Zip => {
            // The zip as a whole may still be in the cloud.
            read_when_here(&chosen.url, &|_| Ok(()))?;
            copying::zip(&path, to, free(), step)
        }
    };
    match ended {
        Ok(()) => Ok(true),
        Err(End::Stopped) => Ok(false),
        Err(End::Failed(e)) => Err(e),
    }
}
