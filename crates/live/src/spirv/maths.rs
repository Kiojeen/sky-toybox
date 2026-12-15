//! The arithmetic of shaders on words that hold floats, whole numbers or booleans.

use super::module::{half, to_half};

pub type One = fn(u32) -> u32;
pub type Two = fn(u32, u32) -> u32;
pub type Three = fn(u32, u32, u32) -> u32;
/// All parts of the operands one after the other, and room for the result.
pub type Whole = fn(&[u32], &mut [u32]);

/// Whether an operation on whole vectors gets and gives as many parts as it needs. `n`: its
/// number among the GLSL functions, or the instruction's own.
pub fn fits(n: u32, given: usize, wanted: usize) -> bool {
    match n {
        54..=58 => given >= 1 && wanted == 1,
        60..=62 => given == 1 && wanted == 2,
        63 | 64 => given == 1 && wanted == 4,
        66 | 154 | 155 => wanted == 1,
        67 => wanted == 1 && given.is_multiple_of(2),
        68 => (given, wanted) == (6, 3),
        69 => given == wanted,
        70 => given == 3 * wanted,
        71 => given == 2 * wanted,
        201 => given == 2 * wanted + 2,
        202 | 203 => given == wanted + 2,
        _ => false,
    }
}

fn f(v: u32) -> f32 {
    f32::from_bits(v)
}

macro_rules! floats {
    (|$a:ident| $e:expr) => {
        Some(|a| {
            let $a = f(a);
            f32::to_bits($e)
        })
    };
    (|$a:ident, $b:ident| $e:expr) => {
        Some(|a, b| {
            let ($a, $b) = (f(a), f(b));
            f32::to_bits($e)
        })
    };
    (|$a:ident, $b:ident, $c:ident| $e:expr) => {
        Some(|a, b, c| {
            let ($a, $b, $c) = (f(a), f(b), f(c));
            f32::to_bits($e)
        })
    };
}

macro_rules! compare {
    (|$a:ident, $b:ident| $e:expr) => {
        Some(|a, b| {
            let ($a, $b) = (f(a), f(b));
            u32::from($e)
        })
    };
}

pub fn one(op: u16) -> Option<One> {
    match op {
        // Conversions between floats and whole numbers.
        109 => Some(|a| f(a) as u32),
        110 => Some(|a| f(a) as i32 as u32),
        111 => Some(|a| (a as i32 as f32).to_bits()),
        112 => Some(|a| (a as f32).to_bits()),
        113 | 114 => Some(|a| a),
        126 => Some(|a| (a as i32).wrapping_neg() as u32),
        127 => floats!(|a| -a),
        156 => Some(|a| u32::from(f(a).is_nan())),
        157 => Some(|a| u32::from(f(a).is_infinite())),
        168 => Some(|a| u32::from(a == 0)),
        200 => Some(|a| !a),
        204 => Some(u32::reverse_bits),
        205 => Some(u32::count_ones),
        _ => None,
    }
}

pub fn two(op: u16) -> Option<Two> {
    fn signed(a: u32, b: u32, f: impl Fn(i32, i32) -> i32) -> u32 {
        f(a as i32, b as i32) as u32
    }
    match op {
        128 => Some(u32::wrapping_add),
        129 => floats!(|a, b| a + b),
        130 => Some(u32::wrapping_sub),
        131 => floats!(|a, b| a - b),
        132 => Some(u32::wrapping_mul),
        133 => floats!(|a, b| a * b),
        134 => Some(|a, b| a.checked_div(b).unwrap_or(0)),
        135 => Some(|a, b| signed(a, b, |a, b| a.checked_div(b).unwrap_or(0))),
        136 => floats!(|a, b| a / b),
        137 => Some(|a, b| a.checked_rem(b).unwrap_or(0)),
        138 => Some(|a, b| signed(a, b, |a, b| a.checked_rem(b).unwrap_or(0))),
        // The sign of the second operand, as against the first one's.
        139 => Some(|a, b| signed(a, b, |a, b| a.checked_rem(b).map_or(0, |r| if r != 0 && (r < 0) != (b < 0) { r + b } else { r }))),
        140 => floats!(|a, b| a % b),
        141 => floats!(|a, b| a - b * (a / b).floor()),
        164 | 170 => Some(|a, b| u32::from(a == b)),
        165 | 171 => Some(|a, b| u32::from(a != b)),
        166 => Some(|a, b| a | b),
        167 => Some(|a, b| a & b),
        172 => Some(|a, b| u32::from(a > b)),
        173 => Some(|a, b| u32::from(a as i32 > b as i32)),
        174 => Some(|a, b| u32::from(a >= b)),
        175 => Some(|a, b| u32::from(a as i32 >= b as i32)),
        176 => Some(|a, b| u32::from(a < b)),
        177 => Some(|a, b| u32::from((a as i32) < b as i32)),
        178 => Some(|a, b| u32::from(a <= b)),
        179 => Some(|a, b| u32::from(a as i32 <= b as i32)),
        // Ordered comparisons are false with a NaN, unordered ones true.
        180 => compare!(|a, b| a == b),
        181 => Some(|a, b| u32::from(f(a) == f(b) || unordered(a, b))),
        182 => Some(|a, b| u32::from(f(a) != f(b) && !unordered(a, b))),
        183 => compare!(|a, b| a != b),
        184 => compare!(|a, b| a < b),
        185 => Some(|a, b| u32::from(f(a) < f(b) || unordered(a, b))),
        186 => compare!(|a, b| a > b),
        187 => Some(|a, b| u32::from(f(a) > f(b) || unordered(a, b))),
        188 => compare!(|a, b| a <= b),
        189 => Some(|a, b| u32::from(f(a) <= f(b) || unordered(a, b))),
        190 => compare!(|a, b| a >= b),
        191 => Some(|a, b| u32::from(f(a) >= f(b) || unordered(a, b))),
        194 => Some(|a, b| a.checked_shr(b).unwrap_or(0)),
        195 => Some(|a, b| (a as i32 >> b.min(31)) as u32),
        196 => Some(|a, b| a.checked_shl(b).unwrap_or(0)),
        197 => Some(|a, b| a | b),
        198 => Some(|a, b| a ^ b),
        199 => Some(|a, b| a & b),
        _ => None,
    }
}

fn unordered(a: u32, b: u32) -> bool {
    f(a).is_nan() || f(b).is_nan()
}

/// `OpBitFieldInsert`, `OpBitFieldSExtract`, `OpBitFieldUExtract`.
pub fn bits(op: u16) -> Option<Whole> {
    fn field(count: u32) -> u32 {
        1u32.checked_shl(count).map_or(u32::MAX, |b| b - 1)
    }
    match op {
        201 => Some(|v, o| {
            let n = o.len();
            let (at, count) = (v[2 * n], v[2 * n + 1]);
            for i in 0..n {
                let m = field(count).checked_shl(at).unwrap_or(0);
                o[i] = (v[i] & !m) | (v[n + i].checked_shl(at).unwrap_or(0) & m);
            }
        }),
        202 => Some(|v, o| {
            let n = o.len();
            let (at, count) = (v[n], v[n + 1].min(32));
            for i in 0..n {
                let up = 32 - count;
                o[i] = if count == 0 { 0 } else { (((v[i].checked_shr(at).unwrap_or(0)) << up) as i32 >> up) as u32 };
            }
        }),
        203 => Some(|v, o| {
            let n = o.len();
            let (at, count) = (v[n], v[n + 1]);
            for i in 0..n {
                o[i] = v[i].checked_shr(at).unwrap_or(0) & field(count);
            }
        }),
        _ => None,
    }
}

pub fn ext_one(n: u32) -> Option<One> {
    match n {
        1 => floats!(|a| a.round()),
        2 => floats!(|a| a.round_ties_even()),
        3 => floats!(|a| a.trunc()),
        4 => floats!(|a| a.abs()),
        5 => Some(|a| (a as i32).wrapping_abs() as u32),
        6 => floats!(|a| if a > 0.0 { 1.0 } else if a < 0.0 { -1.0 } else { 0.0 }),
        7 => Some(|a| (a as i32).signum() as u32),
        8 => floats!(|a| a.floor()),
        9 => floats!(|a| a.ceil()),
        10 => floats!(|a| a - a.floor()),
        11 => floats!(|a| a.to_radians()),
        12 => floats!(|a| a.to_degrees()),
        13 => floats!(|a| a.sin()),
        14 => floats!(|a| a.cos()),
        15 => floats!(|a| a.tan()),
        16 => floats!(|a| a.asin()),
        17 => floats!(|a| a.acos()),
        18 => floats!(|a| a.atan()),
        19 => floats!(|a| a.sinh()),
        20 => floats!(|a| a.cosh()),
        21 => floats!(|a| a.tanh()),
        27 => floats!(|a| a.exp()),
        28 => floats!(|a| a.ln()),
        29 => floats!(|a| a.exp2()),
        30 => floats!(|a| a.log2()),
        31 => floats!(|a| a.sqrt()),
        32 => floats!(|a| 1.0 / a.sqrt()),
        _ => None,
    }
}

pub fn ext_two(n: u32) -> Option<Two> {
    match n {
        25 => floats!(|a, b| a.atan2(b)),
        26 => floats!(|a, b| a.powf(b)),
        37 | 79 => floats!(|a, b| a.min(b)),
        38 => Some(|a, b| a.min(b)),
        39 => Some(|a, b| (a as i32).min(b as i32) as u32),
        40 | 80 => floats!(|a, b| a.max(b)),
        41 => Some(|a, b| a.max(b)),
        42 => Some(|a, b| (a as i32).max(b as i32) as u32),
        48 => floats!(|edge, x| if x < edge { 0.0 } else { 1.0 }),
        53 => Some(|a, b| (f(a) * 2f32.powi(b as i32)).to_bits()),
        _ => None,
    }
}

pub fn ext_three(n: u32) -> Option<Three> {
    match n {
        43 | 81 => floats!(|a, lo, hi| a.max(lo).min(hi)),
        44 => Some(|a, lo, hi| a.max(lo).min(hi)),
        45 => Some(|a, lo, hi| (a as i32).max(lo as i32).min(hi as i32) as u32),
        46 => floats!(|a, b, t| a * (1.0 - t) + b * t),
        49 => floats!(|lo, hi, x| {
            let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }),
        50 => floats!(|a, b, c| a * b + c),
        _ => None,
    }
}

fn dot(a: &[u32], b: &[u32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| f(*a) * f(*b)).sum()
}

fn packed(v: &[u32], each: u32, f: impl Fn(u32) -> u32) -> u32 {
    v.iter().enumerate().map(|(i, v)| f(*v) << (i as u32 * each)).fold(0, |a, b| a | b)
}

pub fn ext_whole(n: u32) -> Option<Whole> {
    match n {
        // Packing into one word and back.
        54 => Some(|v, o| o[0] = packed(v, 8, |a| (f(a).clamp(-1.0, 1.0) * 127.0).round() as i8 as u8 as u32)),
        55 => Some(|v, o| o[0] = packed(v, 8, |a| (f(a).clamp(0.0, 1.0) * 255.0).round() as u32)),
        56 => Some(|v, o| o[0] = packed(v, 16, |a| (f(a).clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16 as u32)),
        57 => Some(|v, o| o[0] = packed(v, 16, |a| (f(a).clamp(0.0, 1.0) * 65535.0).round() as u32)),
        58 => Some(|v, o| o[0] = packed(v, 16, |a| u32::from(to_half(f(a))))),
        60 => Some(|v, o| (0..2).for_each(|i| o[i] = (f32::from((v[0] >> (16 * i)) as i16) / 32767.0).clamp(-1.0, 1.0).to_bits())),
        61 => Some(|v, o| (0..2).for_each(|i| o[i] = (f32::from((v[0] >> (16 * i)) as u16) / 65535.0).to_bits())),
        62 => Some(|v, o| (0..2).for_each(|i| o[i] = half((v[0] >> (16 * i)) as u16).to_bits())),
        63 => Some(|v, o| (0..4).for_each(|i| o[i] = (f32::from((v[0] >> (8 * i)) as i8) / 127.0).clamp(-1.0, 1.0).to_bits())),
        64 => Some(|v, o| (0..4).for_each(|i| o[i] = (f32::from((v[0] >> (8 * i)) as u8) / 255.0).to_bits())),
        // Length, distance, cross product, normalise, face forward, reflect, refract.
        66 => Some(|v, o| o[0] = dot(v, v).sqrt().to_bits()),
        67 => Some(|v, o| {
            let (a, b) = v.split_at(v.len() / 2);
            o[0] = a.iter().zip(b).map(|(a, b)| (f(*a) - f(*b)).powi(2)).sum::<f32>().sqrt().to_bits();
        }),
        68 => Some(|v, o| {
            let c = |i: usize, j: usize| (f(v[i]) * f(v[3 + j]) - f(v[j]) * f(v[3 + i])).to_bits();
            (o[0], o[1], o[2]) = (c(1, 2), c(2, 0), c(0, 1));
        }),
        69 => Some(|v, o| {
            let n = 1.0 / dot(v, v).sqrt();
            o.iter_mut().zip(v).for_each(|(o, v)| *o = (f(*v) * n).to_bits());
        }),
        70 => Some(|v, o| {
            let n = o.len();
            let facing = dot(&v[2 * n..], &v[n..2 * n]) < 0.0;
            (0..n).for_each(|i| o[i] = (if facing { f(v[i]) } else { -f(v[i]) }).to_bits());
        }),
        71 => Some(|v, o| {
            let (i, n) = v.split_at(v.len() / 2);
            let d = 2.0 * dot(n, i);
            o.iter_mut().enumerate().for_each(|(k, o)| *o = (f(i[k]) - d * f(n[k])).to_bits());
        }),
        _ => None,
    }
}
