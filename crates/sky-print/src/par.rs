//! Splitting work over threads without a thread pool dependency.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use sky_data::game::progress::Progress;

pub fn threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 12)
}

/// `f(0), f(1), … f(n - 1)` in order, computed `grain` items at a time on every core. Stops
/// early (with an error) when the job is cancelled; each grain is one progress step.
pub fn map<T: Send>(n: usize, grain: usize, progress: &Progress, f: impl Fn(usize) -> T + Sync) -> anyhow::Result<Vec<T>> {
    let grain = grain.max(1);
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, Vec<T>)>> = Mutex::new(Vec::new());
    let work = || {
        loop {
            let start = next.fetch_add(grain, Ordering::Relaxed);
            if start >= n || progress.is_cancelled() {
                break;
            }
            let part: Vec<T> = (start..(start + grain).min(n)).map(&f).collect();
            done.lock().unwrap().push((start, part));
            progress.step();
        }
    };
    if n <= grain {
        work();
    } else {
        std::thread::scope(|s| {
            for _ in 0..threads().min(n.div_ceil(grain)) {
                s.spawn(work);
            }
        });
    }
    progress.check_cancelled()?;
    let mut parts = done.into_inner().unwrap();
    parts.sort_unstable_by_key(|p| p.0);
    let mut out = Vec::with_capacity(n);
    for (_, part) in parts {
        out.extend(part);
    }
    Ok(out)
}

/// How many steps [`map`] reports for `n` items.
pub fn steps(n: usize, grain: usize) -> usize {
    n.div_ceil(grain.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_cancels() {
        let p = Progress::default();
        let v = map(1000, 7, &p, |i| i * 2).unwrap();
        assert!(v.iter().enumerate().all(|(i, x)| *x == i * 2));
        p.request_cancel();
        assert!(map(1000, 7, &p, |i| i).is_err());
    }
}
