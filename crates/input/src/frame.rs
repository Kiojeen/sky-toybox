//! A picture of the screen, and a part of it.

/// A rectangle of the desktop picture, in pixels from its top left. The picture of several screens
/// is one, with the top left of the one that reaches furthest up and to the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Area {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// The part of this that lies within a picture of `w` by `h` from the origin, if any.
    pub fn within(self, w: u32, h: u32) -> Option<Area> {
        let x0 = self.x.max(0);
        let y0 = self.y.max(0);
        let x1 = (i64::from(self.x) + i64::from(self.w)).min(i64::from(w));
        let y1 = (i64::from(self.y) + i64::from(self.h)).min(i64::from(h));
        (i64::from(x0) < x1 && i64::from(y0) < y1).then(|| Area::new(x0, y0, (x1 - i64::from(x0)) as u32, (y1 - i64::from(y0)) as u32))
    }
}

/// Pixels of an area, four bytes each: red, green, blue and a fourth that is always 255.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Where the top left lies in the desktop picture.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Most pixels a picture may have: enough for 8K, and a bound for what a faulty tool could send.
pub const MOST_PIXELS: u64 = 8192 * 4608;

impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let n = u64::from(width) * u64::from(height);
        (n <= MOST_PIXELS && rgba.len() as u64 == n * 4).then_some(Self { x: 0, y: 0, width, height, rgba })
    }

    /// One colour all over.
    pub fn filled(width: u32, height: u32, rgb: [u8; 3]) -> Self {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width as usize * height as usize {
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        Self { x: 0, y: 0, width, height, rgba }
    }

    /// A binary PPM (`P6`, 8 bits), which is what screenshot tools can write without compressing.
    pub fn from_ppm(bytes: &[u8]) -> Option<Frame> {
        // Magic, width, height and maximum, separated by white space; comments run to a line end.
        let mut at = 0;
        let mut word = || -> Option<&[u8]> {
            loop {
                while bytes.get(at)?.is_ascii_whitespace() {
                    at += 1;
                }
                if bytes[at] != b'#' {
                    break;
                }
                while *bytes.get(at)? != b'\n' {
                    at += 1;
                }
            }
            let from = at;
            while !bytes.get(at)?.is_ascii_whitespace() {
                at += 1;
            }
            Some(&bytes[from..at])
        };
        let number = |w: Option<&[u8]>| std::str::from_utf8(w?).ok()?.parse::<u32>().ok();
        if word()? != b"P6" {
            return None;
        }
        let (width, height, max) = (number(word())?, number(word())?, number(word())?);
        // One white space character ends the header.
        let data = bytes.get(at + 1..)?;
        let n = u64::from(width) * u64::from(height);
        if max != 255 || n == 0 || n > MOST_PIXELS || (data.len() as u64) < n * 3 {
            return None;
        }
        let mut rgba = Vec::with_capacity(n as usize * 4);
        for p in data[..n as usize * 3].chunks_exact(3) {
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        Some(Frame { x: 0, y: 0, width, height, rgba })
    }

    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        match self.rgba.get(i..i + 3) {
            Some(p) => [p[0], p[1], p[2]],
            None => [0; 3],
        }
    }

    pub fn put(&mut self, x: u32, y: u32, rgb: [u8; 3]) {
        if x < self.width && y < self.height {
            let i = (y as usize * self.width as usize + x as usize) * 4;
            self.rgba[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }

    /// Brightness of a pixel, 0 to 255, as the eye weighs the colours.
    pub fn luma(&self, x: u32, y: u32) -> f32 {
        let [r, g, b] = self.at(x, y);
        0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
    }

    /// A part of the picture, with its place in the desktop picture added to this one's.
    pub fn crop(&self, area: Area) -> Option<Frame> {
        // The area is in the desktop picture, this frame starts somewhere in it.
        let local = Area::new(area.x.saturating_sub(self.x), area.y.saturating_sub(self.y), area.w, area.h).within(self.width, self.height)?;
        let mut rgba = Vec::with_capacity(local.w as usize * local.h as usize * 4);
        for row in 0..local.h {
            let from = ((local.y as usize + row as usize) * self.width as usize + local.x as usize) * 4;
            rgba.extend_from_slice(self.rgba.get(from..from + local.w as usize * 4)?);
        }
        Some(Frame { x: self.x + local.x, y: self.y + local.y, width: local.w, height: local.h, rgba })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_are_cut_where_the_picture_ends() {
        assert_eq!(Area::new(-10, 5, 30, 10).within(100, 100), Some(Area::new(0, 5, 20, 10)));
        assert_eq!(Area::new(90, 90, 30, 30).within(100, 100), Some(Area::new(90, 90, 10, 10)));
        assert_eq!(Area::new(100, 0, 5, 5).within(100, 100), None);
        assert_eq!(Area::new(0, 0, 0, 5).within(100, 100), None);
    }

    #[test]
    fn a_ppm_is_read_and_a_damaged_one_is_not() {
        let mut file = b"P6\n# made by a tool\n2 1\n255\n".to_vec();
        file.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        let f = Frame::from_ppm(&file).unwrap();
        assert_eq!((f.width, f.height, f.at(0, 0), f.at(1, 0)), (2, 1, [1, 2, 3], [4, 5, 6]));
        assert!(Frame::from_ppm(&file[..file.len() - 1]).is_none(), "cut short");
        assert!(Frame::from_ppm(b"P5\n1 1\n255\n\0").is_none(), "grey");
        assert!(Frame::from_ppm(b"P6\n99999999 99999999\n255\n").is_none(), "too large to be true");
        assert!(Frame::from_ppm(b"").is_none());
    }

    #[test]
    fn a_part_keeps_its_place() {
        let mut f = Frame::filled(8, 6, [10, 20, 30]);
        f.put(5, 4, [200, 100, 50]);
        let part = f.crop(Area::new(4, 3, 10, 10)).unwrap();
        assert_eq!((part.x, part.y, part.width, part.height), (4, 3, 4, 3));
        assert_eq!(part.at(1, 1), [200, 100, 50]);
        // A part of a part is still named by the desktop's coordinates.
        let inner = part.crop(Area::new(5, 4, 1, 1)).unwrap();
        assert_eq!((inner.x, inner.y, inner.at(0, 0)), (5, 4, [200, 100, 50]));
        assert!(Frame::new(3, 3, vec![0; 35]).is_none());
    }
}
