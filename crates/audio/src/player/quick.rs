//! Android's short way to the speaker, for playing by hand. The way every app gets by default
//! holds back about a tenth of a second, which is too late for a finger on a key.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use ndk::audio::{AudioCallbackResult, AudioFormat, AudioPerformanceMode, AudioSharingMode, AudioStream, AudioStreamBuilder, Clockid};

use crate::mix::RATE;

use super::output::Fill;
use super::shared::Shared;

pub(super) struct Quick(AudioStream);

// SAFETY: AAudio's streams may be used from any one thread at a time, and only the thread that
// owns this one starts and drops it. What the callbacks hold is `Send` by their type.
unsafe impl Send for Quick {}

impl Drop for Quick {
    fn drop(&mut self) {
        let _ = self.0.request_stop();
    }
}

/// Opens and starts the stream. `Err` leaves nothing running; `fill` has gone home by then.
pub(super) fn open(mut fill: Fill, shared: &Arc<Shared>) -> Result<Quick> {
    const CHANNELS: usize = 2;
    let broken = Arc::clone(shared);
    // Blocks of the device kept waiting. One more each time the sound broke off.
    let mut dropouts = 0;
    let data = move |s: &AudioStream, out: *mut std::ffi::c_void, frames: i32| {
        let n = usize::try_from(frames).unwrap_or(0);
        if n == 0 || out.is_null() {
            return AudioCallbackResult::Continue;
        }
        let x = s.x_run_count();
        if x > dropouts {
            dropouts = x;
            let _ = s.set_buffer_size_in_frames(s.buffer_size_in_frames() + s.frames_per_burst());
        }
        // SAFETY: the stream was opened with this format and these channels, so the block has
        // room for `frames` pairs of `f32`, and it is ours until the callback returns.
        let out = unsafe { std::slice::from_raw_parts_mut(out.cast::<f32>(), n * CHANNELS) };
        fill.fill(out, CHANNELS, f64::from(RATE), ahead(s));
        AudioCallbackResult::Continue
    };
    let stream = AudioStreamBuilder::new()?
        .performance_mode(AudioPerformanceMode::LowLatency)
        .sharing_mode(AudioSharingMode::Exclusive)
        .format(AudioFormat::PCM_Float)
        .channel_count(CHANNELS as i32)
        .sample_rate(RATE as i32)
        .data_callback(Box::new(data))
        // Told when headphones come or go, among others. The stream is of no use after that.
        .error_callback(Box::new(move |_, _| broken.broken.store(true, Ordering::Relaxed)))
        .open_stream()
        .context("The quick sound output cannot be opened")?;
    if stream.format() != AudioFormat::PCM_Float || stream.channel_count() != CHANNELS as i32 || stream.sample_rate() != RATE as i32 {
        return Err(anyhow!("The quick sound output has another format"));
    }
    let _ = stream.set_buffer_size_in_frames(stream.frames_per_burst() * 2);
    stream.request_start().context("The quick sound output does not start")?;
    Ok(Quick(stream))
}

/// How long until the next frame written is heard.
fn ahead(s: &AudioStream) -> Duration {
    let waiting = s.buffer_size_in_frames();
    let guess = Duration::from_secs_f64(f64::from(waiting.max(0)) / f64::from(RATE));
    let Ok(t) = s.timestamp(Clockid::Monotonic) else { return guess };
    let frames = s.frames_written() - t.frame_position;
    let heard = t.time_nanoseconds as f64 + frames as f64 / f64::from(RATE) * 1e9;
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `now` is a valid place for the answer.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) } != 0 {
        return guess;
    }
    let left = heard - (now.tv_sec as f64 * 1e9 + now.tv_nsec as f64);
    Duration::from_nanos(left.max(0.0) as u64)
}
