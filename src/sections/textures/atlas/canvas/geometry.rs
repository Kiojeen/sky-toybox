//! Where the sheet is on screen, and the arithmetic of moving and resizing regions on it.

use super::*;

#[derive(Clone, Copy)]
pub struct View {
    pub zoom: f32,
    /// Sheet pixel at the centre of the canvas.
    pub center: Vec2,
    pub fit: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 1.0, center: Vec2::ZERO, fit: true }
    }
}

impl View {
    pub fn zoom_by(&mut self, k: f32) {
        self.zoom = (self.zoom * k).clamp(*ZOOM.start(), *ZOOM.end());
    }

    pub fn texel(&self, area: Rect, p: Pos2) -> Vec2 {
        self.center + (p - area.center()) / self.zoom
    }

    pub fn screen(&self, area: Rect, t: Vec2) -> Pos2 {
        area.center() + (t - self.center) * self.zoom
    }

    pub(super) fn rect(&self, area: Rect, px: [f64; 4]) -> Rect {
        Rect::from_min_max(self.screen(area, vec2(px[0] as f32, px[1] as f32)), self.screen(area, vec2(px[2] as f32, px[3] as f32)))
    }
}

/// What the pointer is doing.
pub enum Drag {
    Pan,
    /// Moving regions from where they were.
    Move { from: Vec2, was: Vec<(u64, [f64; 4])>, key: u64 },
    /// Moving edges: -1 left or top, 1 right or bottom, 0 not that axis.
    Resize { id: u64, x: i8, y: i8, from: Vec2, was: [f64; 4], key: u64 },
    New { from: Vec2 },
    /// Selecting by a frame, on top of what was selected.
    Frame { from: Vec2, had: Vec<u64> },
    /// Escape during a drag: nothing more until the button is released.
    Cancelled,
}

/// A rectangle moved by (dx, dy), kept on the sheet; on whole pixels with `snap`.
pub fn moved(px: [f64; 4], dx: f64, dy: f64, snap: bool, size: (u32, u32)) -> [f64; 4] {
    let axis = |lo: f64, hi: f64, d: f64, max: f64| {
        let len = hi - lo;
        let a = if snap { (lo + d).round() } else { lo + d };
        let a = a.clamp(0.0, (max - len).max(0.0));
        (a, a + len)
    };
    let (x0, x1) = axis(px[0], px[2], dx, f64::from(size.0));
    let (y0, y1) = axis(px[1], px[3], dy, f64::from(size.1));
    [x0, y0, x1, y1]
}

/// A rectangle with the edges named by `x` and `y` moved, at least a pixel large.
pub fn resized(px: [f64; 4], x: i8, y: i8, dx: f64, dy: f64, snap: bool, size: (u32, u32)) -> [f64; 4] {
    let axis = |lo: f64, hi: f64, which: i8, d: f64, max: f64| {
        let s = |v: f64| if snap { v.round() } else { v };
        match which {
            -1 => (s(lo + d).clamp(0.0, (hi - 1.0).max(0.0)), hi),
            1 => (lo, s(hi + d).clamp((lo + 1.0).min(max), max)),
            _ => (lo, hi),
        }
    };
    let (x0, x1) = axis(px[0], px[2], x, dx, f64::from(size.0));
    let (y0, y1) = axis(px[1], px[3], y, dy, f64::from(size.1));
    [x0, y0, x1, y1]
}

/// The pixels a dragged frame covers, on the sheet; `None` while it is empty.
pub(super) fn framed(a: Vec2, b: Vec2, snap: bool, size: (u32, u32)) -> Option<[f64; 4]> {
    let axis = |a: f32, b: f32, max: u32| {
        let (lo, hi) = (f64::from(a.min(b)), f64::from(a.max(b)));
        let (lo, hi) = if snap { (lo.floor(), hi.ceil()) } else { (lo, hi) };
        (lo.clamp(0.0, f64::from(max)), hi.clamp(0.0, f64::from(max)))
    };
    let (x0, x1) = axis(a.x, b.x, size.0);
    let (y0, y1) = axis(a.y, b.y, size.1);
    (x1 - x0 >= 1.0 && y1 - y0 >= 1.0).then_some([x0, y0, x1, y1])
}

pub(super) const HANDLES: [(i8, i8); 8] = [(-1, -1), (1, -1), (1, 1), (-1, 1), (0, -1), (1, 0), (0, 1), (-1, 0)];

pub(super) fn handle_pos(r: Rect, x: i8, y: i8) -> Pos2 {
    let at = |lo: f32, hi: f32, w: i8| match w {
        -1 => lo,
        1 => hi,
        _ => (lo + hi) * 0.5,
    };
    pos2(at(r.left(), r.right(), x), at(r.top(), r.bottom(), y))
}

pub(super) fn handle_shown(r: Rect, (x, y): (i8, i8)) -> bool {
    (x != 0 || r.width() > EDGE_HANDLES) && (y != 0 || r.height() > EDGE_HANDLES)
}

pub(super) fn handle_cursor(x: i8, y: i8) -> CursorIcon {
    match (x, y) {
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        _ if x == y => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

pub(super) fn handle_at(r: Rect, p: Pos2) -> Option<(i8, i8)> {
    HANDLES
        .into_iter()
        .filter(|&h| handle_shown(r, h))
        .map(|(x, y)| (handle_pos(r, x, y).distance(p), (x, y)))
        .filter(|(d, _)| *d <= GRAB)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, h)| h)
}

pub(super) fn corners(r: &PixelRect) -> [f64; 4] {
    [r.x, r.y, r.x + r.w, r.y + r.h].map(f64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (100, 50);

    #[test]
    fn moving_and_resizing_stay_on_the_sheet() {
        let r = [10.0, 10.0, 30.0, 20.0];
        assert_eq!(moved(r, 4.4, -2.6, true, SIZE), [14.0, 7.0, 34.0, 17.0]);
        assert_eq!(moved(r, 500.0, -500.0, true, SIZE), [80.0, 0.0, 100.0, 10.0]);
        assert_eq!(moved([10.25, 0.0, 12.0, 1.0], 0.5, 0.0, false, SIZE)[0], 10.75);
        assert_eq!(resized(r, 1, 0, 3.4, 9.0, true, SIZE), [10.0, 10.0, 33.0, 20.0]);
        assert_eq!(resized(r, -1, -1, 999.0, -999.0, true, SIZE), [29.0, 0.0, 30.0, 20.0]);
        assert_eq!(resized(r, 1, 1, 999.0, -999.0, true, SIZE), [10.0, 10.0, 100.0, 11.0]);
        assert_eq!(resized(r, 1, 0, 0.5, 0.0, false, SIZE)[2], 30.5);
    }

    #[test]
    fn frames_cover_whole_pixels() {
        assert_eq!(framed(vec2(5.5, 5.5), vec2(2.2, 9.1), true, SIZE), Some([2.0, 5.0, 6.0, 10.0]));
        assert_eq!(framed(vec2(-5.0, -5.0), vec2(200.0, 200.0), true, SIZE), Some([0.0, 0.0, 100.0, 50.0]));
        assert_eq!(framed(vec2(-5.0, 5.0), vec2(-1.0, 9.0), true, SIZE), None);
        assert_eq!(framed(vec2(5.0, 5.0), vec2(5.4, 5.4), false, SIZE), None);
    }

    #[test]
    fn handles_are_found() {
        let r = Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 160.0));
        assert_eq!(handle_at(r, pos2(98.0, 103.0)), Some((-1, -1)));
        assert_eq!(handle_at(r, pos2(150.0, 158.0)), Some((0, 1)));
        assert_eq!(handle_at(r, pos2(150.0, 130.0)), None);
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(12.0, 12.0));
        assert_eq!(handle_at(small, pos2(6.0, 0.0)).map(|(x, y)| x != 0 && y != 0), Some(true), "only corners on tiny regions");
    }
}
