//! Work that takes longer than a frame: it runs on its own thread, reports progress and can be
//! cancelled. The status bar lists whatever is registered here.

use sky_data::game::Progress;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

pub struct Job<T> {
    pub label: String,
    pub progress: Arc<Progress>,
    rx: Receiver<anyhow::Result<T>>,
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work`. `ctx` is woken when it is done, so the app can sleep meanwhile.
    pub fn start(
        jobs: &mut Jobs,
        ctx: &egui::Context,
        label: impl Into<String>,
        work: impl FnOnce(&Progress) -> anyhow::Result<T> + Send + 'static,
    ) -> Self {
        let label = label.into();
        let progress = Arc::new(Progress::default());
        let done = Arc::new(AtomicBool::new(false));
        jobs.list.push(Entry { label: label.clone(), progress: Arc::downgrade(&progress), done: done.clone() });
        let (tx, rx) = channel();
        let (p, ctx) = (progress.clone(), ctx.clone());
        std::thread::spawn(move || {
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&p)))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("something went wrong inside the app")));
            let _ = tx.send(out);
            done.store(true, Ordering::Release);
            ctx.request_repaint();
        });
        Self { label, progress, rx }
    }

    /// The result, once. `None` while it runs.
    pub fn poll(&self) -> Option<anyhow::Result<T>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("the job stopped"))),
        }
    }

    pub fn cancel(&self) {
        self.progress.request_cancel();
    }
}

struct Entry {
    label: String,
    progress: Weak<Progress>,
    /// The work ended. Whoever asked may not have looked yet, as when their panel is hidden.
    done: Arc<AtomicBool>,
}

/// Every running job, for the status bar.
#[derive(Default)]
pub struct Jobs {
    list: Vec<Entry>,
}

impl Jobs {
    /// Jobs still working: label and progress.
    pub fn running(&mut self) -> Vec<(String, Arc<Progress>)> {
        self.list.retain(|e| !e.done.load(Ordering::Acquire));
        self.list.iter().filter_map(|e| Some((e.label.clone(), e.progress.upgrade()?))).collect()
    }
}

/// Polls a job held in an `Option`, clearing it when it finishes.
pub fn take<T: Send + 'static>(slot: &mut Option<Job<T>>) -> Option<anyhow::Result<T>> {
    let out = slot.as_ref()?.poll()?;
    *slot = None;
    Some(out)
}
