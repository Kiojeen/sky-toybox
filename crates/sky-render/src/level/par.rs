//! Spreading work over the machine's cores with scoped threads.

use anyhow::Result;
use sky_data::game::Progress;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Threads to use. Capped: past this the level loader waits for memory, not for cores.
pub fn workers() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 16)
}

/// `f(0), f(1), .. f(n - 1)` worked out in parallel, in order. Calls `step` after each item and
/// stops early with an error when `progress` is cancelled.
pub fn map<T: Send>(n: usize, progress: &Progress, step: &(dyn Fn() + Sync), f: impl Fn(usize) -> T + Sync) -> Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut out = Vec::new();
        while !progress.is_cancelled() {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= n {
                break;
            }
            out.push((i, f(i)));
            step();
        }
        out
    };
    let mut slots: Vec<Option<T>> = (0..n).map(|_| None).collect();
    std::thread::scope(|s| {
        let handles: Vec<_> = (1..workers().min(n)).map(|_| s.spawn(run)).collect();
        let mut parts = vec![run()];
        for h in handles {
            match h.join() {
                Ok(p) => parts.push(p),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        for (i, v) in parts.into_iter().flatten() {
            slots[i] = Some(v);
        }
    });
    progress.check_cancelled()?;
    Ok(slots.into_iter().flatten().collect())
}

/// Calls `f(i, slab)` for every `len`-long slab of `data` in parallel (the last may be shorter).
pub fn slabs<T: Send>(data: &mut [T], len: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let count = data.len().div_ceil(len.max(1));
    let work = Mutex::new(data.chunks_mut(len.max(1)).enumerate());
    let run = || {
        loop {
            let Some((i, slab)) = work.lock().ok().and_then(|mut w| w.next()) else {
                return;
            };
            f(i, slab);
        }
    };
    std::thread::scope(|s| {
        for _ in 1..workers().min(count) {
            s.spawn(run);
        }
        run();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_keeps_the_order_and_counts_steps() {
        let p = Progress::default();
        p.set_stage("Squares", 1000);
        let v = map(1000, &p, &|| p.step(), |i| i * i).expect("not cancelled");
        assert!(v.iter().enumerate().all(|(i, v)| *v == i * i));
        assert_eq!(p.fraction(), 1.0);
        p.request_cancel();
        assert!(map(10, &p, &|| {}, |i| i).is_err());
    }

    #[test]
    fn slabs_cover_everything_once() {
        let mut v = vec![0usize; 103];
        slabs(&mut v, 10, |i, s| s.iter_mut().for_each(|x| *x += i + 1));
        assert!(v.iter().enumerate().all(|(i, x)| *x == i / 10 + 1));
    }
}
