//! Any channel layout to stereo.

use std::f32::consts::FRAC_1_SQRT_2 as H;

/// What one input channel adds to the left and right.
type Gains = &'static [[f32; 2]];

const L: [f32; 2] = [1.0, 0.0];
const R: [f32; 2] = [0.0, 1.0];
const MID: [f32; 2] = [H, H];
const SIDE_L: [f32; 2] = [H, 0.0];
const SIDE_R: [f32; 2] = [0.0, H];
const BASS: [f32; 2] = [0.0, 0.0];

/// Turns interleaved frames into stereo, with the usual ITU-R BS.775 weights: centre and
/// surrounds 3 dB down, the subwoofer channel left out. Channels are in WAV and FMOD order
/// (left, right, centre, sub, back pair, side pair).
#[derive(Clone, Copy, Debug)]
pub struct Downmix {
    channels: usize,
    gains: Gains,
}

impl Downmix {
    pub fn new(channels: u16) -> Self {
        let gains: Gains = match channels {
            0 | 1 => &[[1.0, 1.0]],
            2 => &[L, R],
            3 => &[L, R, MID],
            4 => &[L, R, SIDE_L, SIDE_R],
            5 => &[L, R, MID, SIDE_L, SIDE_R],
            6 => &[L, R, MID, BASS, SIDE_L, SIDE_R],
            7 => &[L, R, MID, BASS, MID, SIDE_L, SIDE_R],
            _ => &[L, R, MID, BASS, SIDE_L, SIDE_R, SIDE_L, SIDE_R],
        };
        Self { channels: usize::from(channels.max(1)), gains }
    }

    /// Frame `i` of `samples`, or silence outside them.
    #[inline]
    pub fn frame(&self, samples: &[f32], i: usize) -> [f32; 2] {
        let at = i * self.channels;
        let Some(f) = samples.get(at..at + self.channels) else { return [0.0; 2] };
        match *f {
            [m] => [m, m],
            [l, r] => [l, r],
            _ => f.iter().zip(self.gains).fold([0.0; 2], |o, (s, g)| [o[0] + s * g[0], o[1] + s * g[1]]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_lands_where_it_should() {
        assert_eq!(Downmix::new(1).frame(&[0.5, 0.25], 1), [0.25, 0.25]);
        assert_eq!(Downmix::new(2).frame(&[0.1, 0.2, 0.3, 0.4], 1), [0.3, 0.4]);
        assert_eq!(Downmix::new(2).frame(&[0.1, 0.2], 1), [0.0, 0.0]);
        // 5.1: centre to both, sub to neither, the left surround only to the left.
        let m = Downmix::new(6);
        assert_eq!(m.frame(&[0.0, 0.0, 1.0, 0.0, 0.0, 0.0], 0), [H, H]);
        assert_eq!(m.frame(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0), [0.0, 0.0]);
        assert_eq!(m.frame(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0], 0), [H, 0.0]);
        // Layouts wider than 7.1 keep their first eight channels.
        assert_eq!(Downmix::new(10).frame(&[1.0; 10], 0)[0], Downmix::new(8).frame(&[1.0; 8], 0)[0]);
    }
}
