//! The thread that owns the output stream: opens it when something starts to play, closes it
//! when all is quiet, and opens it again when the device goes away.
//!
//! The [`Desk`] lives in the callback while a stream is open and comes back here when the
//! stream is dropped, so closing the stream loses nothing.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, SupportedBufferSize};

use crate::mix::{BLOCK, RATE};

use super::Status;
use super::desk::{Cmd, Desk, Old};
use super::shared::{Pace, Shared};

/// Quiet time after which the stream is closed. Long enough that clicking through a list does
/// not open a stream for every sound.
const IDLE: Duration = Duration::from_secs(4);
/// How often an open stream is looked after.
const TICK: Duration = Duration::from_millis(200);
/// How often sound is taken when there is no device to take it.
const PULL: Duration = Duration::from_millis(5);
/// Time between tries when the device keeps failing.
const RETRY: Duration = Duration::from_millis(500);
/// Frames asked for at a time while somebody plays by hand: 5 ms at 48 kHz. Shorter is not heard
/// as faster and starts to drop out on a busy machine.
const SHORT: u32 = 256;
/// Frames at a time otherwise, where the app has to say.
#[cfg(target_os = "ios")]
const USUAL: u32 = 1024;

pub(super) enum Order {
    /// For the callback.
    Pass(Box<Cmd>),
    /// See whether there is something to play.
    Wake,
}

/// Brings the desk home when the stream drops its callback.
struct Carrier {
    desk: Option<Box<Desk>>,
    home: SyncSender<Box<Desk>>,
}

impl Drop for Carrier {
    fn drop(&mut self) {
        if let Some(d) = self.desk.take() {
            let _ = self.home.try_send(d);
        }
    }
}

/// An open stream; dropping it closes it.
enum Stream {
    Usual { _stream: cpal::Stream },
    #[cfg(target_os = "android")]
    Quick { _stream: super::quick::Quick },
}

struct Line {
    _stream: Stream,
    home: Receiver<Box<Desk>>,
    quiet: Option<Instant>,
    /// Opened for playing by hand.
    short: bool,
}

pub(super) struct Control {
    shared: Arc<Shared>,
    status: Arc<Mutex<Status>>,
    /// Never open a device.
    silent: bool,
    desk: Option<Box<Desk>>,
    tx: SyncSender<Cmd>,
    trash: Receiver<Old>,
    line: Option<Line>,
    /// Sound is taken by the clock and thrown away since this moment, up to this frame.
    pull: Option<(Instant, u64)>,
    tried: Option<Instant>,
}

/// Commands on their way to the callback.
const QUEUE: usize = 256;

impl Control {
    pub fn new(shared: Arc<Shared>, status: Arc<Mutex<Status>>, silent: bool) -> Self {
        let (desk, tx, trash) = Self::desk(&shared);
        Self { shared, status, silent, desk: Some(desk), tx, trash, line: None, pull: None, tried: None }
    }

    fn desk(shared: &Arc<Shared>) -> (Box<Desk>, SyncSender<Cmd>, Receiver<Old>) {
        let (tx, rx) = sync_channel(QUEUE);
        let (trash_tx, trash) = sync_channel(64);
        (Box::new(Desk::new(Arc::clone(shared), rx, trash_tx)), tx, trash)
    }

    /// Runs until the player is dropped.
    pub fn run(mut self, orders: &Receiver<Order>) {
        loop {
            let wait = match (&self.line, &self.pull) {
                (Some(_), _) => Some(TICK),
                (None, Some(_)) => Some(PULL),
                (None, None) => None,
            };
            let first = match wait {
                Some(t) => match orders.recv_timeout(t) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match orders.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                },
            };
            for order in first.into_iter().chain(std::iter::from_fn(|| orders.try_recv().ok())) {
                if let Order::Pass(cmd) = order {
                    self.feed(*cmd);
                }
            }
            self.tend();
            while self.trash.try_recv().is_ok() {}
        }
    }

    fn feed(&mut self, cmd: Cmd) {
        let mut cmd = cmd;
        let start = Instant::now();
        loop {
            match self.tx.try_send(cmd) {
                Ok(()) => return,
                // The desk went down with its stream; `tend` makes a new one.
                Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(back)) => cmd = back,
            }
            match &mut self.desk {
                Some(d) => {
                    while self.trash.try_recv().is_ok() {}
                    d.settle();
                }
                None if start.elapsed() > Duration::from_millis(300) => {
                    // The callback has stopped taking commands.
                    self.shared.broken.store(true, Ordering::Relaxed);
                    self.tend();
                }
                None => {
                    while self.trash.try_recv().is_ok() {}
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    fn tend(&mut self) {
        let hold = self.shared.hold.load(Ordering::Relaxed);
        #[cfg(target_os = "ios")]
        if super::session::came_back() {
            // Opened anew, also if a try during the call failed and the sound went on in silence.
            self.close();
            (self.pull, self.tried) = (None, None);
        }
        if let Some(line) = &mut self.line {
            if hold || self.shared.busy.load(Ordering::Relaxed) {
                line.quiet = None;
            } else {
                line.quiet.get_or_insert_with(Instant::now);
            }
            let longer = hold && !line.short;
            #[cfg(target_os = "ios")]
            let idle = line.quiet.is_some_and(|t| t.elapsed() > IDLE);
            if self.shared.broken.load(Ordering::Relaxed) || longer || line.quiet.is_some_and(|t| t.elapsed() > IDLE) {
                self.close();
                #[cfg(target_os = "ios")]
                if idle {
                    super::session::end();
                }
                if longer {
                    // Nothing went wrong, so there is no reason to wait with the next.
                    self.tried = None;
                }
            }
        }
        let Some(desk) = &mut self.desk else { return };
        if let Some((since, taken)) = &mut self.pull {
            let mut buf = [[0.0f32; 2]; BLOCK];
            let due = (since.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
            // After a pause of the whole machine there is no point in catching up.
            *taken = (*taken).max(due.saturating_sub(u64::from(RATE) / 4));
            while *taken + BLOCK as u64 <= due {
                // Heard when the clock gets to it, not now: several blocks can be due at once.
                let after = Duration::from_secs_f64(*taken as f64 / f64::from(RATE));
                desk.fill(&mut buf, self.shared.at(*since + after));
                *taken += BLOCK as u64;
            }
            if !desk.sounding() {
                self.pull = None;
                desk.settle();
            }
            return;
        }
        desk.settle();
        if !desk.sounding() && (!hold || self.silent) {
            return;
        }
        if !self.silent && self.tried.is_none_or(|t| t.elapsed() > RETRY) {
            self.tried = Some(Instant::now());
            let problem = match self.open(hold) {
                Ok(name) => {
                    self.say(Some(name), None);
                    return;
                }
                Err(e) => format!("{e:#}"),
            };
            self.say(None, Some(problem));
        }
        // Without a device the clock still runs, so a film can be watched in silence.
        if let Some(desk) = &mut self.desk {
            desk.set_rate(RATE);
            self.pull = Some((Instant::now(), 0));
        }
    }

    fn say(&self, device: Option<String>, problem: Option<String>) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = Status { device, problem };
    }

    fn close(&mut self) {
        let Some(line) = self.line.take() else { return };
        let Line { _stream: stream, home, .. } = line;
        drop(stream);
        self.shared.ahead.store(0, Ordering::Relaxed);
        self.take_home(&home);
        self.shared.broken.store(false, Ordering::Relaxed);
        self.shared.busy.store(false, Ordering::Relaxed);
    }

    fn take_home(&mut self, home: &Receiver<Box<Desk>>) {
        self.desk = home.recv_timeout(Duration::from_secs(1)).ok();
        if self.desk.is_none() {
            // The device's driver never let go of the callback. Start over with an empty one.
            let (desk, tx, trash) = Self::desk(&self.shared);
            (self.desk, self.tx, self.trash) = (Some(desk), tx, trash);
        }
    }

    fn open(&mut self, short: bool) -> Result<String> {
        #[cfg(target_os = "android")]
        if short && let Ok(name) = self.start_quick() {
            return Ok(name);
        }
        #[cfg(target_os = "ios")]
        super::session::begin(if short { SHORT } else { USUAL })?;
        let device = cpal::default_host().default_output_device().context("No sound output found")?;
        let name = device.description().map_or_else(|_| "Default output".into(), |d| d.name().to_string());
        let config = device.default_output_config().with_context(|| format!("{name} gives no sound format"))?;
        // Mixes are 48 kHz, so ask for that where the device can do it.
        let config = if config.sample_rate() == RATE {
            config
        } else {
            let same = device.supported_output_configs().ok().into_iter().flatten();
            same.filter(|c| c.channels() == config.channels() && c.sample_format() == config.sample_format())
                .find_map(|c| c.try_with_sample_rate(RATE))
                .unwrap_or(config)
        };
        let format = config.sample_format();
        let frames = match config.buffer_size() {
            SupportedBufferSize::Range { min, max } if short && min <= max => Some(SHORT.clamp(*min, *max)),
            _ => None,
        };
        let cfg: cpal::StreamConfig = config.into();
        if let Some(n) = frames {
            let cfg = cpal::StreamConfig { buffer_size: BufferSize::Fixed(n), ..cfg };
            // A device that will not have it is asked again in its own way.
            if let Ok(name) = self.start(&device, &name, cfg, format, short) {
                return Ok(name);
            }
        }
        self.start(&device, &name, cfg, format, short)
    }

    #[cfg(target_os = "android")]
    fn start_quick(&mut self) -> Result<String> {
        let (home_tx, home) = sync_channel(1);
        let Some(mut desk) = self.desk.take() else { return Err(anyhow!("no player")) };
        desk.set_rate(RATE);
        let fill = Fill::new(Carrier { desk: Some(desk), home: home_tx }, Arc::clone(&self.shared));
        match super::quick::open(fill, &self.shared) {
            Ok(stream) => {
                self.line = Some(Line { _stream: Stream::Quick { _stream: stream }, home, quiet: None, short: true });
                Ok(format!("This device, {} kHz", f64::from(RATE) / 1000.0))
            }
            Err(e) => {
                self.take_home(&home);
                Err(e)
            }
        }
    }

    fn start(&mut self, device: &cpal::Device, name: &str, cfg: cpal::StreamConfig, format: SampleFormat, short: bool) -> Result<String> {
        let (home_tx, home) = sync_channel(1);
        let Some(mut desk) = self.desk.take() else { return Err(anyhow!("no player")) };
        desk.set_rate(cfg.sample_rate);
        let carrier = Carrier { desk: Some(desk), home: home_tx };
        let shared = Arc::clone(&self.shared);
        let stream = match format {
            SampleFormat::F32 => build::<f32>(device, cfg, carrier, shared),
            SampleFormat::I16 => build::<i16>(device, cfg, carrier, shared),
            SampleFormat::U16 => build::<u16>(device, cfg, carrier, shared),
            SampleFormat::I32 => build::<i32>(device, cfg, carrier, shared),
            SampleFormat::F64 => build::<f64>(device, cfg, carrier, shared),
            SampleFormat::I8 => build::<i8>(device, cfg, carrier, shared),
            SampleFormat::U8 => build::<u8>(device, cfg, carrier, shared),
            other => {
                drop(carrier);
                Err(anyhow!("{name} wants {other} samples, which are not supported"))
            }
        }
        .and_then(|s| s.play().context("The sound output does not start").map(|()| s));
        match stream {
            Ok(stream) => {
                self.line = Some(Line { _stream: Stream::Usual { _stream: stream }, home, quiet: None, short });
                Ok(format!("{name}, {} kHz", f64::from(cfg.sample_rate) / 1000.0))
            }
            Err(e) => {
                self.take_home(&home);
                Err(e)
            }
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.close();
    }
}

/// What a device's callback does: has the desk mix into the block the device wants filled.
pub(super) struct Fill {
    carrier: Carrier,
    shared: Arc<Shared>,
    pace: Pace,
    block: [[f32; 2]; BLOCK],
}

impl Fill {
    fn new(carrier: Carrier, shared: Arc<Shared>) -> Self {
        Self { carrier, shared, pace: Pace::default(), block: [[0.0; 2]; BLOCK] }
    }

    /// `ahead` is how long until this block is heard, as the driver says.
    pub fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize, rate: f64, ahead: Duration) {
        let Some(desk) = &mut self.carrier.desk else { return };
        // Some drivers report nonsense; half a second is more than any of them really hold back.
        let ahead = ahead.min(Duration::from_millis(500));
        self.shared.ahead.store((ahead.as_micros() as u32).max(1), Ordering::Relaxed);
        let start = self.pace.next(self.shared.now() + ahead.as_nanos() as u64, (out.len() / channels) as f64 / rate);
        for (n, chunk) in out.chunks_mut(BLOCK * channels).enumerate() {
            let frames = chunk.len() / channels;
            let buf = &mut self.block[..frames];
            desk.fill(buf, start + ((n * BLOCK) as f64 / rate * 1e9) as u64);
            for (f, o) in buf.iter().zip(chunk.chunks_mut(channels)) {
                if let [mono] = o {
                    *mono = T::from_sample((f[0] + f[1]) * 0.5);
                } else {
                    for (c, x) in o.iter_mut().enumerate() {
                        *x = T::from_sample(f.get(c).copied().unwrap_or(0.0));
                    }
                }
            }
        }
    }
}

fn build<T>(device: &cpal::Device, cfg: cpal::StreamConfig, carrier: Carrier, shared: Arc<Shared>) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = usize::from(cfg.channels.max(1));
    let rate = f64::from(cfg.sample_rate.max(1));
    let broken = Arc::clone(&shared);
    let mut fill = Fill::new(carrier, shared);
    let data = move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
        let t = info.timestamp();
        fill.fill(out, channels, rate, t.playback.saturating_duration_since(t.callback));
    };
    let err = move |e: cpal::Error| {
        // Dropouts and changes of route mend themselves.
        if matches!(e.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable) {
            broken.broken.store(true, Ordering::Relaxed);
        }
    };
    device.build_output_stream::<T, _, _>(cfg, data, err, None).context("The sound output cannot be opened")
}
