//! A value made on its own thread, for what is slow to make and not needed at once.

use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

/// Use it like the value itself. Touching it before it is done waits for it, so check
/// [`Soon::is_ready`] first where a frame must not be held up.
pub struct Soon<T> {
    value: OnceLock<T>,
    making: Mutex<Option<JoinHandle<T>>>,
}

impl<T: Send + 'static> Soon<T> {
    /// Starts `make`. `ctx` is woken when it is done.
    pub fn start(ctx: &egui::Context, make: impl FnOnce() -> T + Send + 'static) -> Self {
        let ctx = ctx.clone();
        let making = std::thread::spawn(move || {
            let out = make();
            ctx.request_repaint();
            out
        });
        Self { value: OnceLock::new(), making: Mutex::new(Some(making)) }
    }
}

impl<T> Soon<T> {
    pub fn is_ready(&self) -> bool {
        self.value.get().is_some() || self.making.lock().is_ok_and(|m| m.as_ref().is_some_and(JoinHandle::is_finished))
    }
}

impl<T> Deref for Soon<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value.get_or_init(|| {
            let making = self.making.lock().unwrap_or_else(|e| e.into_inner()).take();
            match making.expect("made once").join() {
                Ok(v) => v,
                // It failed on its own thread; fail here as it would have without one.
                Err(why) => std::panic::resume_unwind(why),
            }
        })
    }
}

impl<T> DerefMut for Soon<T> {
    fn deref_mut(&mut self) -> &mut T {
        let _: &T = self;
        self.value.get_mut().expect("filled above")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_when_touched() {
        let mut v = Soon::start(&egui::Context::default(), || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            vec![1]
        });
        assert!(!v.is_ready());
        v.push(2);
        assert!(v.is_ready());
        assert_eq!(*v, [1, 2]);
    }
}
