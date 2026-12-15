//! RGBA to planar Y'CbCr: BT.709, limited range, colour averaged over the pixels that share a
//! sample. The file is tagged to match, so players undo exactly this.
//!
//! The loops are plain integer code that the compiler turns into SIMD; on x86 a second copy is
//! compiled for AVX2 and picked at run time.

use super::settings::{VideoFormat, VideoSettings};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// 8 bit, colour for every 2×2 pixels.
    Yuv420,
    /// 10 bit little endian, colour for every 2×1 pixels.
    Yuv422P10,
    /// 10 bit little endian, colour for every pixel, then alpha.
    Yuva444P10,
}

impl Layout {
    /// The planar layout a format's encoder takes. `None` for formats that keep RGBA.
    pub fn of(format: VideoFormat) -> Option<Layout> {
        match format {
            VideoFormat::Mp4H264 | VideoFormat::Mp4H265 | VideoFormat::WebmVp9 => Some(Self::Yuv420),
            VideoFormat::MovProRes422 => Some(Self::Yuv422P10),
            VideoFormat::MovProRes4444 => Some(Self::Yuva444P10),
            VideoFormat::Gif | VideoFormat::PngSequence => None,
        }
    }

    /// ffmpeg's name for it.
    pub fn pix_fmt(self) -> &'static str {
        match self {
            Self::Yuv420 => "yuv420p",
            Self::Yuv422P10 => "yuv422p10le",
            Self::Yuva444P10 => "yuva444p10le",
        }
    }

    fn frame_bytes(self, w: usize, h: usize) -> usize {
        match self {
            Self::Yuv420 => w * h * 3 / 2,
            Self::Yuv422P10 => w * h * 4,
            Self::Yuva444P10 => w * h * 8,
        }
    }
}

/// Converts frames of one size. Cheap to copy; holds no buffers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Converter {
    layout: Layout,
    src: (usize, usize),
    dst: (usize, usize),
    threads: usize,
}

impl Converter {
    pub fn new(settings: &VideoSettings, layout: Layout) -> Self {
        let (w, h) = settings.coded_size();
        // One core manages about 1 Gpixel/s; below 1 Mpixel starting threads costs more than
        // it saves.
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let wanted = ((w as usize * h as usize) >> 20).min(6);
        Self {
            layout,
            src: (settings.width as usize, settings.height as usize),
            dst: (w as usize, h as usize),
            threads: wanted.min(cores).max(1),
        }
    }

    pub fn out_bytes(&self) -> usize {
        self.layout.frame_bytes(self.dst.0, self.dst.1)
    }

    /// `rgba` is a whole source frame; `out` is resized to [`Converter::out_bytes`].
    pub fn convert(&self, rgba: &[u8], out: &mut Vec<u8>) {
        assert_eq!(rgba.len(), self.src.0 * self.src.1 * 4);
        out.resize(self.out_bytes(), 0);
        let (w, h) = self.dst;
        // Rows handed to a thread come in pairs, since two of them share colour in 4:2:0.
        let rows = h.div_ceil(2).div_ceil(self.threads) * 2;
        let jobs = self.split(out, w, h, rows);
        if jobs.len() == 1 {
            for job in jobs {
                self.band(rgba, job);
            }
            return;
        }
        std::thread::scope(|s| {
            for job in jobs {
                s.spawn(|| self.band(rgba, job));
            }
        });
    }

    /// One source row of the coded width. Past the last row or column the last one repeats.
    fn row<'a>(&self, rgba: &'a [u8], y: usize, spare: &'a mut Vec<u8>) -> &'a [u8] {
        let (sw, sh) = self.src;
        let from = y.min(sh - 1) * sw * 4;
        let w = self.dst.0;
        if w <= sw {
            return &rgba[from..from + w * 4];
        }
        let row = &rgba[from..from + sw * 4];
        spare.clear();
        spare.extend_from_slice(row);
        spare.extend_from_slice(&row[row.len() - 4..]);
        spare
    }

    /// Cuts the planes into bands of `rows` picture rows.
    fn split<'a>(&self, out: &'a mut [u8], w: usize, h: usize, rows: usize) -> Vec<Band<'a>> {
        // Bytes per picture row in each plane; 4:2:0 colour planes have half a row per row.
        let (a, b, d) = match self.layout {
            Layout::Yuv420 => (w, w / 4, 0),
            Layout::Yuv422P10 => (w * 2, w, 0),
            Layout::Yuva444P10 => (w * 2, w * 2, w * 2),
        };
        // w / 4 would lose half a sample for widths like 18, so count 4:2:0 in pairs of rows.
        let chroma = |rows: usize| match self.layout {
            Layout::Yuv420 => (w / 2) * (rows / 2),
            _ => b * rows,
        };
        let (mut y, rest) = out.split_at_mut(a * h);
        let (mut u, rest) = rest.split_at_mut(chroma(h));
        let (mut v, mut alpha) = rest.split_at_mut(chroma(h));
        let mut bands = Vec::new();
        let mut first = 0;
        while first < h {
            let n = rows.min(h - first);
            let band = Band {
                first,
                y: take(&mut y, a * n),
                u: take(&mut u, chroma(n)),
                v: take(&mut v, chroma(n)),
                a: take(&mut alpha, d * n),
            };
            bands.push(band);
            first += n;
        }
        bands
    }

    fn band(&self, rgba: &[u8], band: Band) {
        let w = self.dst.0;
        let mut spare = (Vec::new(), Vec::new());
        match self.layout {
            Layout::Yuv420 => {
                let rows = band.y.chunks_exact_mut(w * 2);
                let colour = band.u.chunks_exact_mut(w / 2).zip(band.v.chunks_exact_mut(w / 2));
                for (i, (ys, (u, v))) in rows.zip(colour).enumerate() {
                    let top = self.row(rgba, band.first + i * 2, &mut spare.0);
                    let bottom = self.row(rgba, band.first + i * 2 + 1, &mut spare.1);
                    let (y0, y1) = ys.split_at_mut(w);
                    rows420(top, bottom, y0, y1, u, v);
                }
            }
            Layout::Yuv422P10 => {
                let rows = band.y.chunks_exact_mut(w * 2);
                let colour = band.u.chunks_exact_mut(w).zip(band.v.chunks_exact_mut(w));
                for (i, (y, (u, v))) in rows.zip(colour).enumerate() {
                    row422(self.row(rgba, band.first + i, &mut spare.0), y, u, v);
                }
            }
            Layout::Yuva444P10 => {
                let rows = band.y.chunks_exact_mut(w * 2).zip(band.a.chunks_exact_mut(w * 2));
                let colour = band.u.chunks_exact_mut(w * 2).zip(band.v.chunks_exact_mut(w * 2));
                for (i, ((y, a), (u, v))) in rows.zip(colour).enumerate() {
                    row444(self.row(rgba, band.first + i, &mut spare.0), y, u, v, a);
                }
            }
        }
    }
}

/// The part of each plane one thread fills, and the picture row it starts at.
struct Band<'a> {
    first: usize,
    y: &'a mut [u8],
    u: &'a mut [u8],
    v: &'a mut [u8],
    a: &'a mut [u8],
}

fn take<'a>(from: &mut &'a mut [u8], n: usize) -> &'a mut [u8] {
    let (head, tail) = std::mem::take(from).split_at_mut(n);
    *from = tail;
    head
}

/// BT.709 weights scaled to the limited range, in units of 1/32768 so that each fits 16 bits.
struct Weights {
    y: [i32; 3],
    u: [i32; 3],
    v: [i32; 3],
}

const fn weights(y_range: f64, c_range: f64) -> Weights {
    const KR: f64 = 0.2126;
    const KB: f64 = 0.0722;
    const KG: f64 = 1.0 - KR - KB;
    const fn q(x: f64) -> i32 {
        let x = x * 32768.0;
        if x < 0.0 { (x - 0.5) as i32 } else { (x + 0.5) as i32 }
    }
    let (ys, cs) = (y_range / 255.0, c_range / 255.0);
    // Green takes the rounding left over, so greys come out with exactly neutral colour.
    let (ur, ub) = (q(-KR / (2.0 * (1.0 - KB)) * cs), q(0.5 * cs));
    let (vb, vr) = (q(-KB / (2.0 * (1.0 - KR)) * cs), q(0.5 * cs));
    Weights {
        y: [q(KR * ys), q(KG * ys), q(KB * ys)],
        u: [ur, -ur - ub, ub],
        v: [vr, -vr - vb, vb],
    }
}

/// For 8-bit results. 10-bit values are four times as large, which the code gets by shifting
/// the sum two places less.
const W: Weights = weights(219.0, 224.0);

#[inline(always)]
fn rgb(px: &[u8]) -> (i32, i32, i32) {
    let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
    ((v & 255) as i32, (v >> 8 & 255) as i32, (v >> 16 & 255) as i32)
}

#[inline(always)]
fn dot(w: &[i32; 3], (r, g, b): (i32, i32, i32)) -> i32 {
    w[0] * r + w[1] * g + w[2] * b
}

/// Compiles `fn` twice on x86-64, plain and for AVX2, and calls whichever the machine can run.
macro_rules! simd {
    ($(#[$doc:meta])* fn $name:ident($($arg:ident: $ty:ty),*) $body:block) => {
        $(#[$doc])*
        fn $name($($arg: $ty),*) {
            #[inline(always)]
            fn plain($($arg: $ty),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                fn avx2($($arg: $ty),*) {
                    plain($($arg),*)
                }
                if std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY: the feature it is compiled for was just found on this machine.
                    return unsafe { avx2($($arg),*) };
                }
            }
            plain($($arg),*)
        }
    };
}

#[inline(always)]
fn groups<const N: usize>(bytes: &[u8]) -> std::slice::Iter<'_, [u8; N]> {
    bytes.as_chunks().0.iter()
}

#[inline(always)]
fn groups_mut(bytes: &mut [u8]) -> std::slice::IterMut<'_, [u8; 2]> {
    bytes.as_chunks_mut().0.iter_mut()
}

simd! {
    /// Two rows of pixels to two rows of brightness and one of each colour plane.
    fn rows420(top: &[u8], bottom: &[u8], y0: &mut [u8], y1: &mut [u8], u: &mut [u8], v: &mut [u8]) {
        for (src, dst) in [(top, y0), (bottom, y1)] {
            for (px, y) in groups::<4>(src).zip(dst) {
                *y = ((dot(&W.y, rgb(px)) + (16 << 15) + (1 << 14)) >> 15) as u8;
            }
        }
        let pairs = groups::<8>(top).zip(groups::<8>(bottom));
        for ((a, b), (u, v)) in pairs.zip(u.iter_mut().zip(v)) {
            // Red and blue are summed side by side in one number; four bytes cannot spill over.
            let (a, b) = (u64::from_le_bytes(*a), u64::from_le_bytes(*b));
            let (p, q, s, t) = (a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32);
            let red_blue = [p, q, s, t].map(|v| v & 0xFF_00FF).iter().sum::<u32>();
            let green = [p, q, s, t].map(|v| v >> 8 & 0xFF).iter().sum::<u32>();
            let sum = ((red_blue & 0xFFFF) as i32, green as i32, (red_blue >> 16) as i32);
            *u = ((dot(&W.u, sum) + (128 << 17) + (1 << 16)) >> 17) as u8;
            *v = ((dot(&W.v, sum) + (128 << 17) + (1 << 16)) >> 17) as u8;
        }
    }
}

#[inline(always)]
fn put10(dst: &mut [u8; 2], v: i32) {
    *dst = (v as u16).to_le_bytes();
}

simd! {
    fn row422(src: &[u8], y: &mut [u8], u: &mut [u8], v: &mut [u8]) {
        for (px, y) in groups::<4>(src).zip(groups_mut(y)) {
            put10(y, (dot(&W.y, rgb(px)) + (16 << 15) + (1 << 12)) >> 13);
        }
        let colour = groups_mut(u).zip(groups_mut(v));
        for (a, (u, v)) in groups::<8>(src).zip(colour) {
            let (p, q) = (rgb(&a[..4]), rgb(&a[4..]));
            let sum = (p.0 + q.0, p.1 + q.1, p.2 + q.2);
            put10(u, (dot(&W.u, sum) + (128 << 16) + (1 << 13)) >> 14);
            put10(v, (dot(&W.v, sum) + (128 << 16) + (1 << 13)) >> 14);
        }
    }
}

simd! {
    fn row444(src: &[u8], y: &mut [u8], u: &mut [u8], v: &mut [u8], a: &mut [u8]) {
        let planes = groups_mut(y).zip(groups_mut(a));
        let colour = groups_mut(u).zip(groups_mut(v));
        for (px, ((y, a), (u, v))) in groups::<4>(src).zip(planes.zip(colour)) {
            let c = rgb(px);
            put10(y, (dot(&W.y, c) + (16 << 15) + (1 << 12)) >> 13);
            put10(u, (dot(&W.u, c) + (128 << 15) + (1 << 12)) >> 13);
            put10(v, (dot(&W.v, c) + (128 << 15) + (1 << 12)) >> 13);
            // 255 becomes 1023 and 0 stays 0.
            let alpha = i32::from(px[3]);
            put10(a, alpha << 2 | alpha >> 6);
        }
    }
}
