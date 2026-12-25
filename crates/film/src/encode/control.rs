//! Stopping an export from another thread, temporary output files, and a limit on how many
//! frames wait in memory.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Result, bail};

/// Locks even if a thread panicked while holding it; every value guarded here stays usable.
pub(super) fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stops an export from any thread, even while `push_frame` or `finish` is waiting. The call
/// that was waiting then returns an error, and dropping the encoder removes the partial file.
#[derive(Clone, Default)]
pub struct Canceller(Arc<Inner>);

#[derive(Default)]
struct Inner {
    stopped: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Canceller {
    pub fn cancel(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
        self.end_child();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            bail!("The export was cancelled.");
        }
        Ok(())
    }

    /// Puts a running program in this token's care.
    pub(super) fn adopt(&self, child: Child) {
        *lock(&self.0.child) = Some(child);
        // `cancel` may have run between starting the program and storing it.
        if self.is_cancelled() {
            self.end_child();
        }
    }

    /// Kills the program if it still runs, and collects it so no zombie stays behind.
    pub(super) fn end_child(&self) {
        if let Some(mut child) = lock(&self.0.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Waits for the program to end by itself. `None` when it was cancelled instead.
    pub(super) fn wait_child(&self) -> std::io::Result<Option<std::process::ExitStatus>> {
        loop {
            {
                let mut slot = lock(&self.0.child);
                let Some(child) = slot.as_mut() else { return Ok(None) };
                if let Some(status) = child.try_wait()? {
                    *slot = None;
                    return Ok(Some(status));
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(test)]
    pub(super) fn child_id(&self) -> Option<u32> {
        lock(&self.0.child).as_ref().map(Child::id)
    }
}

/// A file or folder being written beside its final place. Removed when dropped unless kept.
pub(super) struct Part {
    path: PathBuf,
    armed: bool,
}

impl Part {
    /// `Film.mp4` is written as `Film.mp4.<tag>-<process>-<count>.part`. Visible on purpose: if
    /// the machine loses power, the player can see what to delete.
    pub fn beside(target: &Path, tag: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let mut name = target.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{tag}-{}-{n}.part", std::process::id()));
        // A phone's shared folders take finished films and pictures only, nothing half written.
        // Folders of pictures go to the one that takes anything.
        let own = data::paths::cache_base().filter(|d| cfg!(target_os = "android") && target.extension().is_some() && std::fs::create_dir_all(d).is_ok());
        Self { path: own.map_or_else(|| target.with_file_name(&name), |d| d.join(&name)), armed: true }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Moves the finished work to its real name, replacing a file already there.
    pub fn keep_as(mut self, target: &Path) -> std::io::Result<()> {
        // `rename` does not replace a folder on Windows; `Encoder::open` only lets an empty
        // one through.
        if self.path.is_dir() && target.is_dir() {
            std::fs::remove_dir(target)?;
        }
        if std::fs::rename(&self.path, target).is_ok() {
            self.armed = false;
            return Ok(());
        }
        // Another disk, or a phone's shared folder. Dropping `self` removes the original.
        if self.path.is_dir() {
            std::fs::rename(&self.path, target)?;
            self.armed = false;
            return Ok(());
        }
        std::fs::copy(&self.path, target).map(|_| ()).inspect_err(|_| {
            let _ = std::fs::remove_file(target);
        })
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if self.armed {
            let _ = if self.path.is_dir() {
                std::fs::remove_dir_all(&self.path)
            } else {
                std::fs::remove_file(&self.path)
            };
        }
    }
}

/// Frame buffers that go round between the caller and the encoder threads. At most `limit` are
/// in use, which bounds memory and makes a fast renderer wait for a slow encoder.
pub(super) struct Pool {
    state: Mutex<PoolState>,
    returned: Condvar,
    limit: usize,
}

struct PoolState {
    free: Vec<Vec<u8>>,
    used: usize,
}

impl Pool {
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(PoolState { free: Vec::new(), used: 0 }),
            returned: Condvar::new(),
            limit: limit.max(1),
        })
    }

    /// Waits for a free buffer. `check` runs a few times a second so a failed or cancelled
    /// export does not wait for ever.
    pub fn take(self: &Arc<Self>, check: &dyn Fn() -> Result<()>) -> Result<Buffer> {
        let mut state = lock(&self.state);
        loop {
            check()?;
            if state.used < self.limit {
                state.used += 1;
                let data = state.free.pop().unwrap_or_default();
                return Ok(Buffer { data, pool: self.clone() });
            }
            state = self
                .returned
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub fn has_room(&self) -> bool {
        lock(&self.state).used < self.limit
    }
}

/// A frame on loan from a [`Pool`]; dropping it gives it back.
pub(super) struct Buffer {
    pub data: Vec<u8>,
    pool: Arc<Pool>,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let mut state = lock(&self.pool.state);
        state.used -= 1;
        let data = std::mem::take(&mut self.data);
        // Keep a few spares; a burst of frames should not hold its memory for the whole film.
        if state.free.len() < 8 {
            state.free.push(data);
        }
        drop(state);
        self.pool.returned.notify_one();
    }
}

/// The first error from any worker thread, for the caller's next call to report.
#[derive(Clone, Default)]
pub(super) struct Failure(Arc<Mutex<Option<String>>>);

impl Failure {
    pub fn set(&self, error: &anyhow::Error) {
        lock(&self.0).get_or_insert_with(|| format!("{error:#}"));
    }

    pub fn check(&self) -> Result<()> {
        match &*lock(&self.0) {
            Some(e) => bail!("{e}"),
            None => Ok(()),
        }
    }
}
