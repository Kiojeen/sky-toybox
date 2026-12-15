//! Outlines of music symbols.

pub use super::glyphs::*;

/// A step of an outline, in font units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seg {
    M(i16, i16),
    L(i16, i16),
    C(i16, i16, i16, i16, i16, i16),
    Z,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Glyph {
    /// How far the next symbol of a line of them would be.
    pub advance: u16,
    /// Left, top, right and bottom of the outline.
    pub bounds: [i16; 4],
    pub path: &'static [Seg],
}

impl Glyph {
    /// Width in staff spaces.
    pub fn wide(&self) -> f32 {
        f32::from(self.advance) / super::glyph::SPACE
    }
}

pub fn digit(n: u8) -> &'static Glyph {
    [&DIGIT_0, &DIGIT_1, &DIGIT_2, &DIGIT_3, &DIGIT_4, &DIGIT_5, &DIGIT_6, &DIGIT_7, &DIGIT_8, &DIGIT_9][usize::from(n % 10)]
}
