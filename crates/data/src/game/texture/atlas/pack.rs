//! Packing images into atlas sheets (maximal rectangles, best short side fit)
//! and placing more images in the free space of an existing sheet. Images are
//! never rotated: the game's `ImageRegion` has no way to say so.

use serde::{Deserialize, Serialize};

use super::PixelRect;
use super::pixels::{DetectOptions, blit, content_rect, detect_sprites};

/// Largest sheet side the packer makes.
pub const MAX_SHEET: u32 = 16384;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackSort {
    /// Longest side first: usually the tightest.
    #[default]
    LongestSide,
    Area,
    Height,
    Width,
    Name,
    /// The order the images were given in.
    Given,
}

impl PackSort {
    pub const ALL: [PackSort; 6] =
        [PackSort::LongestSide, PackSort::Area, PackSort::Height, PackSort::Width, PackSort::Name, PackSort::Given];

    pub fn label(self) -> &'static str {
        match self {
            PackSort::LongestSide => "Longest side",
            PackSort::Area => "Area",
            PackSort::Height => "Height",
            PackSort::Width => "Width",
            PackSort::Name => "Name",
            PackSort::Given => "As listed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackOptions {
    /// Largest width and height of a sheet.
    pub max_size: u32,
    /// Empty pixels between sprites.
    pub padding: u32,
    /// Edge pixels repeated outwards around each sprite, against bleeding.
    pub extrude: u32,
    pub power_of_two: bool,
    /// Cut transparent borders off first.
    pub trim: bool,
    pub sort: PackSort,
    /// Use more sheets when one is not enough.
    pub split: bool,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self { max_size: 2048, padding: 2, extrude: 0, power_of_two: true, trim: false, sort: PackSort::LongestSide, split: false }
    }
}

/// An image to pack, straight-alpha RGBA8.
#[derive(Clone, Debug)]
pub struct PackImage {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

/// Where one image went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Index into the images given.
    pub index: usize,
    /// The sprite on the sheet (without padding or extruded edges).
    pub rect: PixelRect,
}

/// The layout of one sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPlan {
    pub width: u32,
    pub height: u32,
    /// In the order the images were given.
    pub placements: Vec<Placement>,
}

impl SheetPlan {
    /// Share of the sheet covered by sprites, 0..1.
    pub fn fill(&self) -> f32 {
        let used: u64 = self.placements.iter().map(|p| p.rect.w as u64 * p.rect.h as u64).sum();
        used as f32 / (self.width as u64 * self.height as u64).max(1) as f32
    }
}

/// A packed sheet with its pixels.
#[derive(Clone, Debug)]
pub struct PackedSheet {
    pub plan: SheetPlan,
    pub px: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackError {
    Empty,
    /// One image alone is larger than a sheet.
    TooLarge { name: String, width: u32, height: u32, max: u32 },
    /// They fit one by one, but not together.
    DoesNotFit { placed: usize, total: usize, max: u32 },
    /// No free space of an existing sheet takes this image.
    NoRoom { name: String, width: u32, height: u32 },
}

impl std::fmt::Display for PackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackError::Empty => write!(f, "There are no images to pack."),
            PackError::TooLarge { name, width, height, max } => {
                write!(f, "{name} is {width}×{height}, larger than a {max}×{max} sheet with its padding.")
            }
            PackError::DoesNotFit { placed, total, max } => {
                write!(f, "Only {placed} of {total} images fit on one {max}×{max} sheet.")
            }
            PackError::NoRoom { name, width, height } => {
                write!(f, "No free space on this sheet is large enough for {name} ({width}×{height} with its padding).")
            }
        }
    }
}

impl std::error::Error for PackError {}

/// Free space of a sheet as maximal (overlapping) rectangles.
#[derive(Clone, Debug)]
pub struct FreeSpace {
    free: Vec<PixelRect>,
}

impl FreeSpace {
    pub fn new(width: u32, height: u32) -> Self {
        Self { free: vec![PixelRect { x: 0, y: 0, w: width, h: height }] }
    }

    /// The free space of a sheet that already holds `used`, keeping `margin`
    /// pixels clear around each.
    pub fn around(width: u32, height: u32, used: &[PixelRect], margin: u32) -> Self {
        let mut s = Self::new(width, height);
        for r in used {
            let (x, y) = (r.x.saturating_sub(margin), r.y.saturating_sub(margin));
            s.occupy(PixelRect { x, y, w: r.x + r.w + margin - x, h: r.y + r.h + margin - y });
        }
        s
    }

    pub fn rects(&self) -> &[PixelRect] {
        &self.free
    }

    /// Takes `u` out of the free space.
    pub fn occupy(&mut self, u: PixelRect) {
        let (ux1, uy1) = (u.x + u.w, u.y + u.h);
        let mut next: Vec<PixelRect> = Vec::with_capacity(self.free.len() + 4);
        let mut cut: Vec<PixelRect> = Vec::new();
        for f in self.free.drain(..) {
            let (fx1, fy1) = (f.x + f.w, f.y + f.h);
            if u.x >= fx1 || ux1 <= f.x || u.y >= fy1 || uy1 <= f.y {
                next.push(f);
                continue;
            }
            if u.x > f.x {
                cut.push(PixelRect { w: u.x - f.x, ..f });
            }
            if ux1 < fx1 {
                cut.push(PixelRect { x: ux1, w: fx1 - ux1, ..f });
            }
            if u.y > f.y {
                cut.push(PixelRect { h: u.y - f.y, ..f });
            }
            if uy1 < fy1 {
                cut.push(PixelRect { y: uy1, h: fy1 - uy1, ..f });
            }
        }
        // Only the new pieces can be inside another rectangle.
        let inside = |a: &PixelRect, b: &PixelRect| a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h;
        for (i, c) in cut.iter().enumerate() {
            let covered = next.iter().any(|n| inside(c, n))
                || cut.iter().enumerate().any(|(j, o)| j != i && inside(c, o) && (!inside(o, c) || j < i));
            if !covered {
                next.push(*c);
            }
        }
        self.free = next;
    }

    /// Finds the snuggest place for `w` x `h`, takes it and returns its corner.
    pub fn insert(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let best = self
            .free
            .iter()
            .filter(|f| f.w >= w && f.h >= h)
            .min_by_key(|f| {
                let (dw, dh) = (f.w - w, f.h - h);
                (dw.min(dh), dw.max(dh), f.y, f.x)
            })
            .map(|f| (f.x, f.y))?;
        self.occupy(PixelRect { x: best.0, y: best.1, w, h });
        Some(best)
    }
}

/// Cell of a sprite: its extruded edges plus the padding after it.
fn cell(size: (u32, u32), o: &PackOptions) -> (u32, u32) {
    let k = 2 * o.extrude + o.padding;
    (size.0.saturating_add(k), size.1.saturating_add(k))
}

/// Packs as many of `order` as fit a `w` x `h` sheet.
fn fill(sizes: &[(u32, u32)], order: &[usize], w: u32, h: u32, o: &PackOptions, all: bool) -> (Vec<Placement>, Vec<usize>) {
    // The padding after the last sprite may hang over the edge.
    let mut space = FreeSpace::new(w + o.padding, h + o.padding);
    let (mut placed, mut left) = (Vec::new(), Vec::new());
    for &i in order {
        let (cw, ch) = cell(sizes[i], o);
        match space.insert(cw, ch) {
            Some((x, y)) => placed.push(Placement {
                index: i,
                rect: PixelRect { x: x + o.extrude, y: y + o.extrude, w: sizes[i].0, h: sizes[i].1 },
            }),
            None => {
                left.push(i);
                if all {
                    break;
                }
            }
        }
    }
    (placed, left)
}

/// The smallest sheet that holds all of `order`, if one up to the maximum does.
fn smallest(sizes: &[(u32, u32)], order: &[usize], max: u32, o: &PackOptions) -> Option<SheetPlan> {
    let need = |f: fn(&(u32, u32)) -> u32| order.iter().map(|&i| f(&sizes[i]) + 2 * o.extrude).max().unwrap_or(1);
    let (min_w, min_h) = (need(|s| s.0), need(|s| s.1));
    let area: u64 = order.iter().map(|&i| (sizes[i].0 + 2 * o.extrude) as u64 * (sizes[i].1 + 2 * o.extrude) as u64).sum();
    let attempt = |w: u32, h: u32| {
        let (placements, left) = fill(sizes, order, w, h, o, true);
        left.is_empty().then_some(SheetPlan { width: w, height: h, placements })
    };
    if o.power_of_two {
        let sides: Vec<u32> = (0..=14).map(|s| 1u32 << s).filter(|&s| s <= max).collect();
        let mut tries: Vec<(u32, u32)> = sides
            .iter()
            .flat_map(|&w| sides.iter().map(move |&h| (w, h)))
            .filter(|&(w, h)| w >= min_w && h >= min_h && w as u64 * h as u64 >= area)
            .collect();
        // Smallest first; of equal areas the squarest, then the wider.
        tries.sort_by_key(|&(w, h)| (w as u64 * h as u64, w.max(h) / w.min(h), h));
        return tries.into_iter().find_map(|(w, h)| attempt(w, h));
    }
    let (mut lo, mut hi) = (((area as f64).sqrt().floor() as u32).min(max).max(1), max);
    let side = |s: u32| (s.max(min_w), s.max(min_h));
    let mut best = attempt(side(hi).0, side(hi).1)?;
    while lo < hi {
        let mid = (lo + hi) / 2;
        match attempt(side(mid).0, side(mid).1) {
            Some(p) => {
                best = p;
                hi = mid;
            }
            None => lo = mid + 1,
        }
    }
    // Trim the sheet to what is used.
    let edge = |f: fn(&PixelRect) -> u32| best.placements.iter().map(|p| f(&p.rect) + o.extrude).max().unwrap_or(1);
    (best.width, best.height) = (edge(|r| r.x + r.w), edge(|r| r.y + r.h));
    Some(best)
}

/// Lays out images of the given sizes. `names` is used for sorting and messages.
pub fn plan(sizes: &[(u32, u32)], names: &[&str], opts: &PackOptions) -> Result<Vec<SheetPlan>, PackError> {
    if sizes.is_empty() {
        return Err(PackError::Empty);
    }
    let name = |i: usize| names.get(i).copied().unwrap_or("");
    let mut max = opts.max_size.clamp(1, MAX_SHEET);
    if opts.power_of_two && !max.is_power_of_two() {
        max = max.next_power_of_two() / 2;
    }
    if let Some(i) = (0..sizes.len()).find(|&i| sizes[i].0.max(sizes[i].1).saturating_add(2 * opts.extrude) > max) {
        return Err(PackError::TooLarge { name: name(i).to_string(), width: sizes[i].0, height: sizes[i].1, max });
    }
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    use std::cmp::Reverse;
    match opts.sort {
        PackSort::LongestSide => order.sort_by_key(|&i| Reverse((sizes[i].0.max(sizes[i].1), sizes[i].0.min(sizes[i].1)))),
        PackSort::Area => order.sort_by_key(|&i| Reverse(sizes[i].0 as u64 * sizes[i].1 as u64)),
        PackSort::Height => order.sort_by_key(|&i| Reverse((sizes[i].1, sizes[i].0))),
        PackSort::Width => order.sort_by_key(|&i| Reverse(sizes[i])),
        PackSort::Name => order.sort_by_key(|&i| name(i).to_ascii_lowercase()),
        PackSort::Given => {}
    }
    let mut sheets = Vec::new();
    while !order.is_empty() {
        if let Some(s) = smallest(sizes, &order, max, opts) {
            sheets.push(s);
            break;
        }
        let (placed, left) = fill(sizes, &order, max, max, opts, false);
        if !opts.split {
            return Err(PackError::DoesNotFit { placed: placed.len(), total: sizes.len(), max });
        }
        sheets.push(SheetPlan { width: max, height: max, placements: placed });
        order = left;
    }
    for s in &mut sheets {
        s.placements.sort_by_key(|p| p.index);
    }
    Ok(sheets)
}

/// Cuts transparent borders off an image; a fully transparent one becomes 1x1.
pub fn trim_image(img: &PackImage) -> PackImage {
    let r = content_rect(&img.px, img.width, img.height, 0).unwrap_or(PixelRect { x: 0, y: 0, w: 1, h: 1 });
    let px = super::super::channels::crop(&img.px, img.width, img.height, r.x, r.y, r.w, r.h);
    PackImage { name: img.name.clone(), width: r.w, height: r.h, px }
}

/// Packs images into one or more sheets.
pub fn pack(images: &[PackImage], opts: &PackOptions) -> Result<Vec<PackedSheet>, PackError> {
    let trimmed: Vec<PackImage>;
    let images = if opts.trim {
        trimmed = images.iter().map(trim_image).collect();
        &trimmed
    } else {
        images
    };
    let sizes: Vec<(u32, u32)> = images.iter().map(|i| (i.width, i.height)).collect();
    let names: Vec<&str> = images.iter().map(|i| i.name.as_str()).collect();
    let plans = plan(&sizes, &names, opts)?;
    Ok(plans
        .into_iter()
        .map(|plan| {
            let mut px = vec![0u8; plan.width as usize * plan.height as usize * 4];
            for p in &plan.placements {
                let i = &images[p.index];
                blit(&mut px, (plan.width, plan.height), &i.px, (i.width, i.height), (p.rect.x, p.rect.y), opts.extrude);
            }
            PackedSheet { plan, px }
        })
        .collect())
}

/// Places images in the free space of an existing sheet and draws them there.
/// `used` are the sprites already on it; anything visible outside them is kept
/// clear too. Nothing is drawn unless all fit.
pub fn pack_into(
    sheet: &mut [u8],
    size: (u32, u32),
    used: &[PixelRect],
    images: &[PackImage],
    opts: &PackOptions,
) -> Result<Vec<Placement>, PackError> {
    if images.is_empty() {
        return Err(PackError::Empty);
    }
    let trimmed: Vec<PackImage>;
    let images = if opts.trim {
        trimmed = images.iter().map(trim_image).collect();
        &trimmed
    } else {
        images
    };
    let art = DetectOptions { threshold: 8, gap: 1, min_size: 1, margin: 0 };
    let taken: Vec<PixelRect> = used.iter().copied().chain(detect_sprites(sheet, size.0, size.1, &art, used)).collect();
    let mut space = FreeSpace::around(size.0 + opts.padding, size.1 + opts.padding, &taken, opts.padding);
    let mut order: Vec<usize> = (0..images.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse((images[i].width.max(images[i].height), images[i].width.min(images[i].height))));
    let mut placed = Vec::new();
    for i in order {
        let (cw, ch) = cell((images[i].width, images[i].height), opts);
        let Some((x, y)) = space.insert(cw, ch) else {
            return Err(PackError::NoRoom { name: images[i].name.clone(), width: cw, height: ch });
        };
        let rect = PixelRect { x: x + opts.extrude, y: y + opts.extrude, w: images[i].width, h: images[i].height };
        placed.push(Placement { index: i, rect });
    }
    for p in &placed {
        let i = &images[p.index];
        blit(sheet, size, &i.px, (i.width, i.height), (p.rect.x, p.rect.y), opts.extrude);
    }
    placed.sort_by_key(|p| p.index);
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repeatable spread of sizes.
    fn sizes(n: usize) -> Vec<(u32, u32)> {
        let mut s = 12345u32;
        let mut next = |m: u32| {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            (s >> 16) % m
        };
        (0..n).map(|_| (4 + next(90), 4 + next(120))).collect()
    }

    fn images(sizes: &[(u32, u32)]) -> Vec<PackImage> {
        sizes
            .iter()
            .enumerate()
            .map(|(i, &(w, h))| {
                let px = (0..w * h).flat_map(|p| [i as u8, (p % w) as u8, (p / w) as u8, 255]).collect();
                PackImage { name: format!("img{i}"), width: w, height: h, px }
            })
            .collect()
    }

    fn check(plan: &SheetPlan, o: &PackOptions) {
        let e = o.extrude as i64;
        for (n, a) in plan.placements.iter().enumerate() {
            let r = a.rect;
            assert!(r.x >= o.extrude && r.y >= o.extrude, "{r:?}");
            assert!(r.x + r.w + o.extrude <= plan.width && r.y + r.h + o.extrude <= plan.height, "{r:?} in {}x{}", plan.width, plan.height);
            for b in &plan.placements[n + 1..] {
                // Sprites keep both extruded edges and the padding between them.
                let m = 2 * e + o.padding as i64;
                let (p, q) = (a.rect, b.rect);
                let apart = p.x as i64 + p.w as i64 + m <= q.x as i64
                    || q.x as i64 + q.w as i64 + m <= p.x as i64
                    || p.y as i64 + p.h as i64 + m <= q.y as i64
                    || q.y as i64 + q.h as i64 + m <= p.y as i64;
                assert!(apart, "{p:?} and {q:?} are closer than {m}");
            }
        }
    }

    #[test]
    fn packs_every_sort_without_overlap() {
        let s = sizes(150);
        let names: Vec<String> = (0..s.len()).map(|i| format!("n{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for sort in PackSort::ALL {
            for power_of_two in [true, false] {
                let o = PackOptions { sort, power_of_two, padding: 3, extrude: 1, max_size: 2048, ..Default::default() };
                let p = plan(&s, &names, &o).unwrap();
                assert_eq!(p.len(), 1);
                assert_eq!(p[0].placements.len(), s.len());
                assert!(p[0].placements.iter().enumerate().all(|(i, q)| q.index == i && (q.rect.w, q.rect.h) == s[i]));
                check(&p[0], &o);
                if power_of_two {
                    assert!(p[0].width.is_power_of_two() && p[0].height.is_power_of_two());
                } else {
                    assert!(p[0].fill() > 0.6, "{sort:?} {}", p[0].fill());
                }
            }
        }
    }

    #[test]
    fn exact_fit_uses_the_whole_sheet() {
        let o = PackOptions { padding: 0, max_size: 256, ..Default::default() };
        let p = plan(&[(64, 64); 16], &[], &o).unwrap();
        assert_eq!((p[0].width, p[0].height), (256, 256));
        assert_eq!(p[0].fill(), 1.0);
        // Padding is only between sprites, so one sprite needs none.
        let p = plan(&[(256, 256)], &["a"], &PackOptions { padding: 8, max_size: 256, ..Default::default() }).unwrap();
        assert_eq!((p[0].width, p[0].height), (256, 256));
    }

    #[test]
    fn clear_errors_and_splitting() {
        let o = PackOptions { max_size: 128, padding: 2, ..Default::default() };
        assert_eq!(plan(&[], &[], &o), Err(PackError::Empty));
        let e = plan(&[(8, 8), (300, 20)], &["small", "wide"], &o).unwrap_err();
        assert_eq!(e, PackError::TooLarge { name: "wide".into(), width: 300, height: 20, max: 128 });
        assert!(e.to_string().contains("wide is 300×20"));
        let many = [(60, 60); 9];
        match plan(&many, &[], &o) {
            Err(PackError::DoesNotFit { placed: 4, total: 9, max: 128 }) => {}
            other => panic!("{other:?}"),
        }
        let split = PackOptions { split: true, ..o };
        let p = plan(&many, &[], &split).unwrap();
        assert_eq!(p.iter().map(|s| s.placements.len()).collect::<Vec<_>>(), [4, 4, 1]);
        assert_eq!((p[2].width, p[2].height), (64, 64));
        p.iter().for_each(|s| check(s, &split));
        // A maximum that is no power of two rounds down to one.
        let p = plan(&[(60, 60); 4], &[], &PackOptions { max_size: 200, ..o }).unwrap();
        assert_eq!((p[0].width, p[0].height), (128, 128));
    }

    #[test]
    fn pixels_and_extruded_edges() {
        let imgs = images(&sizes(20));
        let o = PackOptions { extrude: 2, padding: 1, ..Default::default() };
        let s = &pack(&imgs, &o).unwrap()[0];
        let at = |x: u32, y: u32| {
            let i = (y * s.plan.width + x) as usize * 4;
            [s.px[i], s.px[i + 1], s.px[i + 2], s.px[i + 3]]
        };
        for p in &s.plan.placements {
            let (r, i) = (p.rect, p.index as u8);
            assert_eq!(at(r.x, r.y), [i, 0, 0, 255]);
            assert_eq!(at(r.x + r.w - 1, r.y + r.h - 1), [i, (r.w - 1) as u8, (r.h - 1) as u8, 255]);
            assert_eq!(at(r.x - 2, r.y - 1), [i, 0, 0, 255]);
            assert_eq!(at(r.x + r.w + 1, r.y), [i, (r.w - 1) as u8, 0, 255]);
        }
    }

    #[test]
    fn trims_and_fills_free_space() {
        let mut px = vec![0u8; 10 * 10 * 4];
        px[(5 * 10 + 4) * 4..][..8].copy_from_slice(&[1, 2, 3, 255, 1, 2, 3, 255]);
        let img = PackImage { name: "t".into(), width: 10, height: 10, px };
        let t = trim_image(&img);
        assert_eq!((t.width, t.height, t.px.as_slice()), (2, 1, [1, 2, 3, 255, 1, 2, 3, 255].as_slice()));

        let mut sheet = vec![0u8; 64 * 64 * 4];
        let used = [PixelRect { x: 0, y: 0, w: 64, h: 30 }, PixelRect { x: 0, y: 30, w: 30, h: 34 }];
        let o = PackOptions { padding: 2, ..Default::default() };
        let imgs = images(&[(16, 32), (14, 32)]);
        let p = pack_into(&mut sheet, (64, 64), &used, &imgs, &o).unwrap();
        for a in &p {
            assert!(a.rect.x >= 32 && a.rect.y >= 32 && a.rect.x + a.rect.w <= 64 && a.rect.y + a.rect.h <= 64, "{a:?}");
        }
        let before = sheet.clone();
        let e = pack_into(&mut sheet, (64, 64), &used, &images(&[(4, 4), (40, 10)]), &o).unwrap_err();
        assert!(matches!(e, PackError::NoRoom { ref name, .. } if name == "img1"), "{e:?}");
        assert_eq!(sheet, before, "a failed insert draws nothing");

        // Art without a region is not free space.
        let mut sheet = vec![0u8; 64 * 64 * 4];
        blit(&mut sheet, (64, 64), &[255u8; 40 * 40 * 4], (40, 40), (0, 0), 0);
        let p = pack_into(&mut sheet, (64, 64), &[], &images(&[(20, 20)]), &o).unwrap();
        assert!(p[0].rect.x >= 42 || p[0].rect.y >= 42, "{p:?}");
        assert!(pack_into(&mut sheet, (64, 64), &[], &images(&[(30, 30)]), &o).is_err());
    }
}
