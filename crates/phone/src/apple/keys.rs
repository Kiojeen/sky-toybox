//! The on-screen keyboard, and the swipe that takes the place of Android's Back.
//!
//! The window library can show the keyboard too, but takes single letters only: no Return, and no
//! word that is put together first, as in Chinese or Japanese.

use super::{Typed, changed, held, later};
use crate::TYPED;
use crate::typing::Follow;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSString, ns_string};
use objc2_ui_kit::{
    UIControlEvents, UIGestureRecognizerState, UIRectEdge, UIReturnKeyType, UIScreenEdgePanGestureRecognizer, UITextAutocapitalizationType, UITextAutocorrectionType,
    UITextField, UITextFieldDelegate, UITextInlinePredictionType, UITextInput, UITextInputTraits, UITextSmartDashesType, UITextSmartInsertDeleteType, UITextSmartQuotesType,
    UITextSpellCheckingType, UIWindow,
};
use std::cell::{OnceCell, RefCell};

thread_local! {
    /// The field nobody sees. On the main thread, once there is a window.
    static FIELD: OnceCell<Retained<Field>> = const { OnceCell::new() };
}

fn tell(what: impl IntoIterator<Item = Typed>) {
    held(&TYPED).extend(what);
    changed();
}

#[derive(Default)]
struct Read {
    follow: RefCell<Follow>,
}

define_class!(
    // SAFETY: a text field may be subclassed, and there is no Drop.
    #[unsafe(super(UITextField))]
    #[thread_kind = MainThreadOnly]
    #[name = "ToyboxField"]
    #[ivars = Read]
    struct Field;

    impl Field {
        #[unsafe(method(changed:))]
        fn changed(&self, _: Option<&AnyObject>) {
            self.read();
        }

        /// In an empty field there is nothing to take away, so nothing would be said to have
        /// changed; the app's own field may well have text.
        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            if self.text().is_none_or(|t| t.is_empty()) {
                tell([Typed::Erase(1)]);
            } else {
                // SAFETY: this is the method being overridden.
                let _: () = unsafe { msg_send![super(self), deleteBackward] };
            }
        }

        #[unsafe(method(swiped:))]
        fn swiped(&self, by: &UIScreenEdgePanGestureRecognizer) {
            if by.state() == UIGestureRecognizerState::Began {
                tell([Typed::Back]);
            }
        }
    }

    unsafe impl NSObjectProtocol for Field {}

    unsafe impl UITextFieldDelegate for Field {
        #[unsafe(method(textFieldShouldReturn:))]
        fn should_return(&self, _: &UITextField) -> bool {
            self.empty();
            tell([Typed::Enter]);
            false
        }
    }
);

impl Field {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Read::default());
        // Out of sight, as a hidden field takes no keyboard.
        let frame = CGRect { origin: CGPoint { x: -8.0, y: -8.0 }, size: CGSize { width: 1.0, height: 1.0 } };
        // SAFETY: the usual way to make a view.
        let f: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        // What the user did not type must not appear: the text lives in the app, and only the last
        // of it is known here.
        f.setAutocorrectionType(UITextAutocorrectionType::No);
        f.setAutocapitalizationType(UITextAutocapitalizationType::None);
        f.setSpellCheckingType(UITextSpellCheckingType::No);
        f.setSmartQuotesType(UITextSmartQuotesType::No);
        f.setSmartDashesType(UITextSmartDashesType::No);
        f.setSmartInsertDeleteType(UITextSmartInsertDeleteType::No);
        // New in iOS 17.
        if f.respondsToSelector(sel!(setInlinePredictionType:)) {
            f.setInlinePredictionType(UITextInlinePredictionType::No);
        }
        f.setReturnKeyType(UIReturnKeyType::Done);
        // SAFETY: the field keeps neither of the two alive, and it is its own.
        unsafe {
            f.setDelegate(Some(ProtocolObject::from_ref(&*f)));
            f.addTarget_action_forControlEvents(Some(&f), sel!(changed:), UIControlEvents::EditingChanged);
        }
        f
    }

    fn read(&self) {
        let text = self.text().map(|t| t.to_string()).unwrap_or_default();
        let draft = self.markedTextRange().and_then(|r| self.textInRange(&r)).map(|t: Retained<NSString>| t.to_string());
        let said = self.ivars().follow.borrow_mut().read(&text, draft.as_deref());
        if !said.is_empty() {
            tell(said);
        }
    }

    /// Starts over. A word that was not finished is entered as it is.
    fn empty(&self) {
        self.unmarkText();
        self.read();
        self.setText(Some(ns_string!("")));
        self.ivars().follow.borrow_mut().clear();
    }
}

/// Puts the field and the swipe into the window, once.
pub fn attach(window: &UIWindow, mtm: MainThreadMarker) {
    FIELD.with(|field| {
        field.get_or_init(|| {
            let f = Field::new(mtm);
            window.addSubview(&f);
            // SAFETY: the field lives as long as the app and has this method.
            let swipe = unsafe { UIScreenEdgePanGestureRecognizer::initWithTarget_action(UIScreenEdgePanGestureRecognizer::alloc(mtm), Some(&f), Some(sel!(swiped:))) };
            swipe.setEdges(UIRectEdge::Left);
            window.addGestureRecognizer(&swipe);
            f
        });
    });
}

pub fn keyboard(show: bool) {
    later(move |_| {
        FIELD.with(|f| {
            let Some(f) = f.get() else { return };
            f.empty();
            if show { f.becomeFirstResponder() } else { f.resignFirstResponder() };
        });
    });
}
