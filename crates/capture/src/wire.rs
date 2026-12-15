//! Little-endian numbers, text and lists, written to a buffer and read back with checks.

use std::fmt;

/// Why a message could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// It ends before it should.
    Short,
    /// A count or a size that cannot be right.
    Size(u64),
    /// A value with no meaning here: what it was for, and the value.
    Value(&'static str, u64),
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Short => write!(f, "the message ends too early"),
            Self::Size(n) => write!(f, "the message claims an impossible size ({n})"),
            Self::Value(what, v) => write!(f, "the message has an unknown {what} ({v})"),
        }
    }
}

impl std::error::Error for Broken {}

pub type Read<T> = Result<T, Broken>;

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

macro_rules! numbers {
    ($($name:ident: $t:ty),*) => {
        impl Writer {
            $(pub fn $name(&mut self, v: $t) { self.0.extend_from_slice(&v.to_le_bytes()); })*
        }
        impl Reader<'_> {
            $(pub fn $name(&mut self) -> Read<$t> {
                const N: usize = std::mem::size_of::<$t>();
                let (head, rest) = self.0.split_first_chunk::<N>().ok_or(Broken::Short)?;
                self.0 = rest;
                Ok(<$t>::from_le_bytes(*head))
            })*
        }
    };
}

numbers!(u8: u8, u16: u16, u32: u32, u64: u64, i32: i32);

impl Writer {
    pub fn flag(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.u64(v.len() as u64);
        self.0.extend_from_slice(v);
    }

    pub fn text(&mut self, v: &str) {
        self.bytes(v.as_bytes());
    }

    pub fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.u32(items.len() as u32);
        for i in items {
            each(self, i);
        }
    }

    pub fn option<T>(&mut self, v: &Option<T>, each: impl FnOnce(&mut Self, &T)) {
        self.flag(v.is_some());
        if let Some(v) = v {
            each(self, v);
        }
    }
}

/// What is left of a message.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn flag(&mut self) -> Read<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(Broken::Value("flag", u64::from(v))),
        }
    }

    pub fn bytes(&mut self) -> Read<&'a [u8]> {
        let n = self.u64()?;
        let len = usize::try_from(n).map_err(|_| Broken::Size(n))?;
        let (head, rest) = self.0.split_at_checked(len).ok_or(Broken::Short)?;
        self.0 = rest;
        Ok(head)
    }

    pub fn text(&mut self) -> Read<String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }

    /// A list whose items take at least `least` bytes each: the count is checked against what is
    /// left before room is made for it.
    pub fn list<T>(&mut self, least: usize, mut each: impl FnMut(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        let n = self.u32()? as usize;
        if n.checked_mul(least.max(1)).is_none_or(|need| need > self.0.len()) {
            return Err(Broken::Size(n as u64));
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(each(self)?);
        }
        Ok(out)
    }

    pub fn option<T>(&mut self, each: impl FnOnce(&mut Self) -> Read<T>) -> Read<Option<T>> {
        if self.flag()? { each(self).map(Some) } else { Ok(None) }
    }

    /// The end of the message: nothing may be left over.
    pub fn end(&self) -> Read<()> {
        if self.0.is_empty() { Ok(()) } else { Err(Broken::Size(self.0.len() as u64)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back_as_they_went() {
        let mut w = Writer::default();
        w.u8(3);
        w.i32(-9);
        w.text("a place");
        w.list(&[1u16, 2, 3], |w, v| w.u16(*v));
        w.option(&Some(7u64), |w, v| w.u64(*v));
        w.option(&None::<u64>, |w, v| w.u64(*v));
        let mut r = Reader(&w.0);
        assert_eq!(r.u8(), Ok(3));
        assert_eq!(r.i32(), Ok(-9));
        assert_eq!(r.text().as_deref(), Ok("a place"));
        assert_eq!(r.list(2, |r| r.u16()), Ok(vec![1, 2, 3]));
        assert_eq!(r.option(|r| r.u64()), Ok(Some(7)));
        assert_eq!(r.option(|r| r.u64()), Ok(None));
        assert_eq!(r.end(), Ok(()));
    }

    #[test]
    fn a_huge_count_is_refused_before_room_is_made() {
        let mut w = Writer::default();
        w.u32(u32::MAX);
        assert_eq!(Reader(&w.0).list(8, |r| r.u64()), Err(Broken::Size(u64::from(u32::MAX))));
        let mut w = Writer::default();
        w.u64(u64::MAX);
        assert!(Reader(&w.0).bytes().is_err());
    }
}
