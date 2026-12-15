//! How often the world is drawn while the game needs the same graphics card: as often as keeps
//! this app to its share, from what a picture really costs on this card.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Seconds between two pictures, at the least and at the most.
const SOONEST: f64 = 0.033;
const LATEST: f64 = 0.125;
/// Rest for each second of drawing: the card is this app's for under a third of the time.
const REST: f64 = 2.5;
/// Seconds between two measurements.
const AGAIN: f64 = 1.0;

#[derive(Default)]
pub struct Share {
    /// What the last measured picture took, in microseconds. 0 before the first.
    cost: Arc<AtomicU32>,
    asking: Arc<AtomicBool>,
    asked: f64,
}

impl Share {
    /// Seconds from the start of one picture to the next.
    pub fn gap(&self) -> f64 {
        gap(f64::from(self.cost.load(Ordering::Relaxed)) * 1e-6)
    }

    /// Call right after a picture was handed to the card. wgpu tells when work is done only to
    /// one who asks, and waiting would hold up the window, so a thread asks for this one picture.
    pub fn measure(&mut self, gpu: &egui_wgpu::RenderState, now: f64) {
        if now - self.asked < AGAIN || self.asking.swap(true, Ordering::Relaxed) {
            return;
        }
        self.asked = now;
        let (start, done) = (Instant::now(), Arc::new(AtomicBool::new(false)));
        let (cost, told) = (self.cost.clone(), done.clone());
        gpu.queue.on_submitted_work_done(move || {
            cost.store((start.elapsed().as_micros() as u32).max(1), Ordering::Relaxed);
            told.store(true, Ordering::Relaxed);
        });
        let (device, asking) = (gpu.device.clone(), self.asking.clone());
        let asks = move || {
            while !done.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(1));
                let _ = device.poll(wgpu::PollType::Poll);
            }
            asking.store(false, Ordering::Relaxed);
        };
        if std::thread::Builder::new().name("live cost".into()).spawn(asks).is_err() {
            self.asking.store(false, Ordering::Relaxed);
        }
    }
}

fn gap(cost: f64) -> f64 {
    (cost * (1.0 + REST)).clamp(SOONEST, LATEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dear_pictures_come_less_often() {
        assert_eq!(gap(0.0), SOONEST);
        assert_eq!(gap(0.007), SOONEST);
        assert!((gap(0.02) - 0.07).abs() < 1e-9);
        assert_eq!(gap(3.0), LATEST);
    }
}
