//! AAC-LC sound for the built-in encoder, by the `rusty_aac` crate.

use anyhow::{Result, anyhow};
use rusty_aac::{AacEncoder, AacEncoderConfig, audio_specific_config_bytes};

use super::settings::SAMPLE_RATE;

/// Samples per channel in one packet.
pub(super) const PACKET: u32 = 1024;

/// All packets of a track. A minute at 256 kbit/s is about 2 MB, so they stay in memory until
/// the pictures they belong beside are written.
#[derive(Default)]
pub(super) struct AacTrack {
    pub data: Vec<u8>,
    pub sizes: Vec<u32>,
    /// Samples the decoder produces before the first real one; the MP4 edit list skips them.
    pub priming: u32,
    /// Real samples per channel.
    pub samples: u64,
    /// The decoder setup stored in the file (AudioSpecificConfig).
    pub config: Vec<u8>,
}

pub(super) struct AacWriter {
    encoder: AacEncoder,
    track: AacTrack,
}

impl AacWriter {
    pub fn new(kbps: u32) -> Self {
        let config = AacEncoderConfig { bitrate_bps: kbps * 1000, ..Default::default() };
        let mut encoder = AacEncoder::new(config);
        // Keeps memory flat. On the test music it also scores better at 192 kbit/s than
        // encoding the clip as a whole, whose bit sharing between frames is less even.
        encoder.set_streaming(true);
        let priming = encoder.priming_samples();
        let config = audio_specific_config_bytes(SAMPLE_RATE, 2);
        Self { encoder, track: AacTrack { priming, config, ..Default::default() } }
    }

    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        // One second at a time, so packets are drained as they form.
        for part in samples.chunks(SAMPLE_RATE as usize * 2) {
            self.encoder
                .push_pcm(part, 2, SAMPLE_RATE)
                .map_err(|e| anyhow!("Could not encode the sound: {e}"))?;
            self.track.samples += part.len() as u64 / 2;
            self.drain();
        }
        Ok(())
    }

    fn drain(&mut self) {
        while let Ok(packet) = self.encoder.next_packet() {
            self.track.sizes.push(packet.data.len() as u32);
            self.track.data.extend_from_slice(&packet.data);
        }
    }

    pub fn finish(mut self) -> AacTrack {
        if self.track.samples > 0 {
            self.encoder.finish();
            self.drain();
        }
        self.track
    }
}
