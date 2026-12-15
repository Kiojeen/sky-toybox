//! Animated GIF, written frame by frame so a long clip never sits in memory.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, ensure};

use super::Sink;
use super::control::{Buffer, Canceller, Failure, Pool};
use super::palette::{CLEAR, Quantiser};
use super::settings::{Fps, VideoSettings};

/// Shortest frame time in hundredths of a second. Browsers slow anything quicker down to ten.
const SHORTEST: u64 = 2;

/// Writes a looping GIF. Frames keep the pixels that did not change from the one before, and
/// those closer together than GIF can time are left out without changing the film's length.
pub(super) struct GifWriter<W: Write> {
    out: W,
    size: (usize, usize),
    fps: Fps,
    seen: u64,
    skipped: u64,
    quantiser: Quantiser,
    /// What a viewer sees after the held frame: red, green, blue, and 255 where drawn.
    canvas: Vec<[u8; 4]>,
    /// The newest frame, written once it is known how long it shows and what follows it.
    held: Option<Held>,
}

struct Held {
    start: u64,
    indices: Vec<u8>,
    colours: Vec<[u8; 3]>,
    area: Area,
}

/// Left, top, right and bottom, the last two exclusive.
type Area = [usize; 4];

impl<W: Write> GifWriter<W> {
    pub fn new(mut out: W, width: u32, height: u32, fps: Fps) -> Result<Self> {
        let (w, h) = (u16::try_from(width)?, u16::try_from(height)?);
        out.write_all(b"GIF89a")?;
        out.write_all(&w.to_le_bytes())?;
        out.write_all(&h.to_le_bytes())?;
        // No shared palette, square pixels; then the extension that loops for ever.
        out.write_all(&[0, 0, 0])?;
        out.write_all(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\0\0\0")?;
        let size = (usize::from(w), usize::from(h));
        Ok(Self {
            out,
            size,
            fps,
            seen: 0,
            skipped: 0,
            quantiser: Quantiser::new(),
            canvas: vec![[0; 4]; size.0 * size.1],
            held: None,
        })
    }

    /// When frame `n` starts, in hundredths of a second.
    fn time(&self, n: u64) -> u64 {
        (self.fps.seconds(n) * 100.0).round() as u64
    }

    /// Adds a frame. Pixels with alpha below 128 are see-through.
    pub fn push(&mut self, rgba: &[u8]) -> Result<()> {
        ensure!(rgba.len() == self.canvas.len() * 4, "The frame has the wrong size.");
        let start = self.time(self.seen);
        self.seen += 1;
        if self.held.as_ref().is_some_and(|h| start < h.start + SHORTEST) {
            self.skipped += 1;
            return Ok(());
        }
        // A frame can only draw over the one before. Where this one is see-through and
        // something was drawn, the canvas has to be wiped in between.
        let wipe = {
            let pixels = rgba.as_chunks::<4>().0.iter();
            self.canvas.iter().zip(pixels).any(|(c, p)| c[3] != 0 && p[3] < 128)
        };
        if wipe {
            self.release(start, true)?;
            self.canvas.fill([0; 4]);
        }
        self.quantiser.look_at(rgba);
        let (indices, area) = self.draw(rgba);
        let Some(area) = area.or_else(|| self.held.is_none().then_some([0, 0, 1, 1])) else {
            // Nothing changed: the held frame simply shows for longer.
            return Ok(());
        };
        self.release(start, false)?;
        let colours = self.quantiser.colours().to_vec();
        self.held = Some(Held { start, indices, colours, area });
        Ok(())
    }

    /// Indices for the whole picture, `CLEAR` where the canvas is already right, and the
    /// smallest area holding every change.
    fn draw(&mut self, rgba: &[u8]) -> (Vec<u8>, Option<Area>) {
        let (w, h) = self.size;
        let mut indices = vec![CLEAR; w * h];
        let mut area = [w, h, 0, 0];
        let rows = rgba.chunks_exact(w * 4).zip(self.canvas.chunks_exact_mut(w));
        for (y, ((row, canvas), out)) in rows.zip(indices.chunks_exact_mut(w)).enumerate() {
            let (mut left, mut right) = (w, 0);
            for (x, ((px, shown), out)) in row.as_chunks::<4>().0.iter().zip(canvas).zip(out).enumerate() {
                if px[3] < 128 {
                    continue;
                }
                let index = self.quantiser.index(px, x, y);
                let [r, g, b] = self.quantiser.colours()[usize::from(index)];
                if *shown != [r, g, b, 255] {
                    *shown = [r, g, b, 255];
                    *out = index;
                    left = left.min(x);
                    right = x + 1;
                }
            }
            if right > 0 {
                area = [area[0].min(left), area[1].min(y), area[2].max(right), y + 1];
            }
        }
        (indices, (area[2] > 0).then_some(area))
    }

    /// Writes the held frame, which shows until `end`, and then wipes it if asked.
    fn release(&mut self, end: u64, wipe: bool) -> Result<()> {
        let Some(held) = self.held.take() else { return Ok(()) };
        let (w, h) = self.size;
        // Wiping clears only the area drawn, so it has to be all of it.
        let [left, top, right, bottom] = if wipe { [0, 0, w, h] } else { held.area };
        let delay = (end - held.start).clamp(SHORTEST, u64::from(u16::MAX)) as u16;
        let after: u8 = if wipe { 2 } else { 1 };
        self.out.write_all(&[0x21, 0xF9, 4, after << 2 | 1])?;
        self.out.write_all(&delay.to_le_bytes())?;
        self.out.write_all(&[CLEAR, 0, 0x2C])?;
        for v in [left, top, right - left, bottom - top] {
            self.out.write_all(&(v as u16).to_le_bytes())?;
        }
        // A palette of 256 entries follows.
        self.out.write_all(&[0x87])?;
        let mut table = [0; 768];
        for (to, from) in table.as_chunks_mut::<3>().0.iter_mut().zip(&held.colours) {
            to.copy_from_slice(from);
        }
        self.out.write_all(&table)?;

        let mut pixels = Vec::with_capacity((right - left) * (bottom - top));
        for row in held.indices.chunks_exact(w).take(bottom).skip(top) {
            pixels.extend_from_slice(&row[left..right]);
        }
        let packed = weezl::encode::Encoder::new(weezl::BitOrder::Lsb, 8)
            .encode(&pixels)
            .map_err(|e| anyhow!("Could not compress a GIF frame: {e}"))?;
        self.out.write_all(&[8])?;
        for block in packed.chunks(255) {
            self.out.write_all(&[block.len() as u8])?;
            self.out.write_all(block)?;
        }
        self.out.write_all(&[0])?;
        Ok(())
    }

    /// Ends the file. Returns it with the number of frames left out.
    pub fn finish(mut self) -> Result<(W, u64)> {
        ensure!(self.seen > 0, "There are no frames to save.");
        self.release(self.time(self.seen), false)?;
        self.out.write_all(&[0x3B])?;
        self.out.flush()?;
        Ok((self.out, self.skipped))
    }
}

/// Runs a [`GifWriter`] on its own thread.
pub(super) struct Gif {
    pool: Arc<Pool>,
    stop: Canceller,
    failure: Failure,
    fps: Fps,
    frames: Option<Sender<Buffer>>,
    worker: Option<JoinHandle<Option<u64>>>,
}

impl Gif {
    pub fn new(target: &Path, settings: &VideoSettings, stop: Canceller) -> Result<Self> {
        let file = File::create(target)
            .with_context(|| format!("Could not create {}", target.display()))?;
        let out = BufWriter::with_capacity(1 << 18, file);
        let mut gif = GifWriter::new(out, settings.width, settings.height, settings.fps)?;
        let failure = Failure::default();
        let (frames, queue) = channel::<Buffer>();
        let (stopped, failed) = (stop.clone(), failure.clone());
        let worker = std::thread::Builder::new().name("gif encoder".into()).spawn(move || {
            let run = || -> Result<()> {
                for frame in queue {
                    stopped.check()?;
                    gif.push(&frame.data)?;
                }
                stopped.check()
            };
            run().and_then(|()| gif.finish()).map(|(_, skipped)| skipped).map_err(|e| failed.set(&e)).ok()
        })?;
        Ok(Self {
            pool: Pool::new(4),
            stop,
            failure,
            fps: settings.fps,
            frames: Some(frames),
            worker: Some(worker),
        })
    }

    fn check(&self) -> Result<()> {
        self.stop.check()?;
        self.failure.check()
    }
}

impl Sink for Gif {
    fn sound(&mut self, _: &[f32]) -> Result<()> {
        Ok(())
    }

    fn frame(&mut self, rgba: &[u8]) -> Result<()> {
        let mut buffer = self.pool.take(&|| self.check())?;
        buffer.data.clear();
        buffer.data.extend_from_slice(rgba);
        if let Some(frames) = &self.frames {
            let _ = frames.send(buffer);
        }
        Ok(())
    }

    fn has_room(&self) -> bool {
        self.pool.has_room()
    }

    fn finish(&mut self) -> Result<Vec<String>> {
        self.frames = None;
        let worker = self.worker.take().context("The GIF is already finished.")?;
        let done = worker.join().map_err(|_| anyhow!("The GIF encoder crashed."))?;
        self.check()?;
        let skipped = done.unwrap_or(0);
        let mut notes = Vec::new();
        if skipped > 0 {
            notes.push(format!(
                "GIF shows at most 50 frames a second, so {skipped} of the frames \
                 at {} fps were left out.",
                self.fps.label()
            ));
        }
        Ok(notes)
    }
}

impl Drop for Gif {
    fn drop(&mut self) {
        self.frames = None;
        if let Some(worker) = self.worker.take() {
            self.stop.cancel();
            let _ = worker.join();
        }
    }
}
