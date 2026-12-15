//! What to encode: size, frame rate, quality, container and codec, sound.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// Sample rate of all sound handed to the encoder, in hertz. Always stereo.
pub const SAMPLE_RATE: u32 = 48_000;

/// Frames per second as a fraction, so 23.976 stays exact over a long film.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fps {
    pub num: u32,
    pub den: u32,
}

impl Fps {
    pub const F23_976: Fps = Fps { num: 24_000, den: 1001 };
    pub const F24: Fps = Fps::whole(24);
    pub const F25: Fps = Fps::whole(25);
    pub const F30: Fps = Fps::whole(30);
    pub const F48: Fps = Fps::whole(48);
    pub const F50: Fps = Fps::whole(50);
    pub const F60: Fps = Fps::whole(60);

    /// The rates offered in the app.
    pub const ALL: [Fps; 7] =
        [Self::F23_976, Self::F24, Self::F25, Self::F30, Self::F48, Self::F50, Self::F60];

    pub const fn whole(num: u32) -> Fps {
        Fps { num, den: 1 }
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.den.max(1))
    }

    /// When frame `n` is shown, in seconds. Also the length of a film of `n` frames.
    pub fn seconds(self, n: u64) -> f64 {
        n as f64 * f64::from(self.den) / f64::from(self.num.max(1))
    }

    /// Sound samples (per channel) that fit in `n` frames, rounded to the nearest.
    pub fn samples(self, n: u64) -> u64 {
        let (num, den) = (u128::from(self.num.max(1)), u128::from(self.den));
        ((u128::from(n) * den * u128::from(SAMPLE_RATE) * 2 + num) / (2 * num)) as u64
    }

    /// "30", "23.976".
    pub fn label(self) -> String {
        if self.den == 1 {
            self.num.to_string()
        } else {
            format!("{:.3}", self.as_f64())
        }
    }
}

impl Default for Fps {
    fn default() -> Self {
        Self::F30
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    /// Small and quick, for checking timing.
    Draft,
    /// Looks like the source at normal viewing distance.
    #[default]
    Good,
    /// For further editing or archiving. Large files.
    Best,
    /// An average video bit rate. Sound is on top of it.
    Bitrate { kbps: u32 },
}

/// Container and video codec.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoFormat {
    #[default]
    Mp4H264,
    Mp4H265,
    /// ProRes 422 HQ in QuickTime.
    MovProRes422,
    /// ProRes 4444 in QuickTime, with the frames' alpha (straight, not premultiplied).
    MovProRes4444,
    WebmVp9,
    Gif,
    /// A folder of numbered PNG files and a WAV file.
    PngSequence,
}

impl VideoFormat {
    pub const ALL: [VideoFormat; 7] = [
        Self::Mp4H264,
        Self::Mp4H265,
        Self::MovProRes422,
        Self::MovProRes4444,
        Self::WebmVp9,
        Self::Gif,
        Self::PngSequence,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4H264 => "MP4 (H.264)",
            Self::Mp4H265 => "MP4 (H.265)",
            Self::MovProRes422 => "ProRes 422 HQ",
            Self::MovProRes4444 => "ProRes 4444",
            Self::WebmVp9 => "WebM (VP9)",
            Self::Gif => "Animated GIF",
            Self::PngSequence => "PNG sequence",
        }
    }

    /// File extension without the dot. Empty for a PNG sequence, which is a folder.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4H264 | Self::Mp4H265 => "mp4",
            Self::MovProRes422 | Self::MovProRes4444 => "mov",
            Self::WebmVp9 => "webm",
            Self::Gif => "gif",
            Self::PngSequence => "",
        }
    }

    pub fn is_folder(self) -> bool {
        self == Self::PngSequence
    }

    pub fn has_sound(self) -> bool {
        self != Self::Gif
    }

    /// Whether transparency in the frames ends up in the file.
    pub fn has_alpha(self) -> bool {
        matches!(self, Self::MovProRes4444 | Self::Gif | Self::PngSequence)
    }

    /// Whether [`Quality`] changes anything.
    pub fn has_quality(self) -> bool {
        matches!(self, Self::Mp4H264 | Self::Mp4H265 | Self::WebmVp9)
    }

    /// Pixels that share one colour sample, across and down. Coded sizes are multiples of this.
    pub(super) fn chroma_step(self) -> (u32, u32) {
        match self {
            Self::Mp4H264 | Self::Mp4H265 | Self::WebmVp9 => (2, 2),
            Self::MovProRes422 => (2, 1),
            Self::MovProRes4444 | Self::Gif | Self::PngSequence => (1, 1),
        }
    }
}

/// What to do with an odd width or height when the codec stores colour for pairs of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OddSize {
    /// Repeat the last column or row once. Nothing is lost.
    #[default]
    Pad,
    /// Drop the last column or row.
    Crop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSettings {
    /// Kilobits per second for both channels. Formats with uncompressed sound ignore it.
    pub kbps: u32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self { kbps: 256 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSettings {
    /// Size of the frames pushed. Only [`OddSize`] changes it on the way to the file.
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    pub quality: Quality,
    pub format: VideoFormat,
    /// `None` makes a silent file.
    pub audio: Option<AudioSettings>,
    pub odd_size: OddSize,
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            fps: Fps::default(),
            quality: Quality::default(),
            format: VideoFormat::default(),
            audio: Some(AudioSettings::default()),
            odd_size: OddSize::default(),
        }
    }
}

impl VideoSettings {
    /// Bytes in one pushed frame.
    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Size of the picture in the file.
    pub fn coded_size(&self) -> (u32, u32) {
        let fit = |n: u32, step: u32| match self.odd_size {
            OddSize::Pad => n.next_multiple_of(step),
            OddSize::Crop => n - n % step,
        };
        let (sx, sy) = self.format.chroma_step();
        (fit(self.width, sx), fit(self.height, sy))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            (16..=16_384).contains(&self.width) && (16..=16_384).contains(&self.height),
            "The picture must be between 16 and 16384 pixels on each side, not {}×{}.",
            self.width,
            self.height
        );
        ensure!(self.fps.num > 0 && self.fps.den > 0, "The frame rate is not set.");
        let fps = self.fps.as_f64();
        ensure!((1.0..=240.0).contains(&fps), "The frame rate must be between 1 and 240, not {fps:.2}.");
        if let Quality::Bitrate { kbps } = self.quality {
            ensure!(
                (100..=800_000).contains(&kbps),
                "The bit rate must be between 100 and 800000 kbit/s, not {kbps}."
            );
        }
        if let Some(a) = self.audio {
            ensure!(
                (64..=512).contains(&a.kbps),
                "The sound bit rate must be between 64 and 512 kbit/s, not {}.",
                a.kbps
            );
        }
        Ok(())
    }
}
