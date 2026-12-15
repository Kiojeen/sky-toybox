//! A sheet as a sound file.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, bail};
use audio::bank::Pcm;
use audio::player::Live;
use data::game::Progress;

use super::limit::AHEAD;
use super::run::{Ask, Engine};
use super::{Score, Sheet};
use crate::instrument::Loaded;

/// Frames a second of rendered sheets, which is that of films.
pub const fn file_rate() -> u32 {
    48_000
}

/// Longest file, in seconds. Two channels of an hour are 1.4 GB of samples.
const LONGEST: f64 = 3_600.0;

/// Plays the layers that are heard from `from` to `to` ticks, with the last notes ringing out,
/// and returns the sound. It is what [`super::Band`] plays at full volume.
pub fn render(sheet: &Sheet, kits: &HashMap<String, Arc<Loaded>>, range: Option<(u32, u32)>, progress: &Progress) -> Result<Pcm> {
    let rate = file_rate();
    let (from, to) = range.unwrap_or((0, sheet.whole()));
    let mut score = Score::of(sheet, None);
    score.end = f64::from(to);
    score.hits.retain(|h| h.tick >= from && h.tick < to);
    let secs = sheet.secs(f64::from(to.saturating_sub(from)));
    if score.hits.iter().all(|h| score.levels[usize::from(h.slot)] == 0.0) {
        bail!("There are no notes to play");
    }
    if secs > LONGEST {
        bail!("Sheets longer than an hour cannot be turned into sound");
    }
    let (mut engine, tx, _news) = Engine::new(0);
    engine.set_rate(rate);
    let mut tail = 0.0f64;
    for (slot, l) in sheet.layers.iter().enumerate() {
        let kit = kits.get(&l.instrument);
        tail = tail.max(kit.map_or(0.0, |k| k.tail()));
        let _ = tx.send(Ask::Kit(slot, kit.cloned()));
    }
    let _ = tx.send(Ask::Score(Arc::new(score)));
    let _ = tx.send(Ask::Play { from: f64::from(from), lead: 0.0, on: false, serial: 1 });
    let most = ((secs + tail.min(20.0) + 0.5) * f64::from(rate)) as usize;
    progress.set_stage("Playing the sheet", most / rate as usize + 1);
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(most);
    let mut block = [[0.0f32; 2]; 256];
    engine.settle();
    while out.len() < most && engine.sounding() {
        block.fill([0.0; 2]);
        engine.add(&mut block, 0);
        if (out.len() + block.len()) / rate as usize > out.len() / rate as usize {
            progress.step();
            progress.check_cancelled()?;
        }
        out.extend_from_slice(&block);
    }
    // What the limiter held back at the start, and silence at the end beyond the last bar.
    let end = (secs * f64::from(rate)) as usize + AHEAD;
    let last = out.iter().rposition(|f| f[0].abs().max(f[1].abs()) > 1e-5).map_or(0, |i| i + 1);
    out.truncate(last.max(end.min(out.len())));
    out.drain(..AHEAD.min(out.len()));
    Ok(Pcm::new(rate, 2, out.into_iter().flatten().collect()))
}
