//! Pixel work behind pictures and films: framing, cutting a large picture into tiles, PNG files,
//! the clipboard, and drawing into an image.
use std::path::{Path, PathBuf};

/// Largest render target edge used for one tile of a capture (memory stays bounded at any size).
pub const MAX_TILE_PX: u32 = 2048;
/// Largest capture edge offered.
pub const MAX_OUTPUT_PX: u32 = 8192;

/// The largest rect of aspect `aspect` (w/h) centred in `area`. `None` keeps the whole area.
pub fn frame_rect(area: egui::Rect, aspect: Option<f32>) -> egui::Rect {
    let Some(aspect) = aspect.filter(|a| a.is_finite() && *a > 0.0) else {
        return area;
    };
    let (w, h) = (area.width().max(1.0), area.height().max(1.0));
    let size = if w / h > aspect { egui::vec2(h * aspect, h) } else { egui::vec2(w, w / aspect) };
    egui::Rect::from_center_size(area.center(), size)
}

/// `frame` inside `area` as a window in the area's normalized device coordinates (y up).
pub fn rect_to_ndc(area: egui::Rect, frame: egui::Rect) -> ([f32; 2], [f32; 2]) {
    let nx = |x: f32| (x - area.left()) / area.width().max(1e-3) * 2.0 - 1.0;
    let ny = |y: f32| 1.0 - (y - area.top()) / area.height().max(1e-3) * 2.0;
    ([nx(frame.left()), ny(frame.bottom())], [nx(frame.right()), ny(frame.top())])
}

/// How a `w`×`h` capture at `ss`× supersampling is cut into equally sized render tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct TilePlan {
    /// Tile size in output pixels (the render target is `tile × ss`).
    pub tile: [u32; 2],
    pub ss: u32,
    /// Top-left output pixel of every tile.
    pub origins: Vec<[u32; 2]>,
}

/// Largest frame rendered in one piece (after supersampling), as the renderer's own captures.
pub const MAX_SINGLE_PIXELS: u64 = 48_000_000;

/// The render-target side limit for a `w`×`h` capture at `ss`×: the whole frame when it fits
/// the GPU and [`MAX_SINGLE_PIXELS`] (no tile seams), else [`MAX_TILE_PX`] tiles.
pub fn render_limit(w: u32, h: u32, ss: u32, device_max: u32) -> u32 {
    let (rw, rh) = (w.max(1) * ss.max(1), h.max(1) * ss.max(1));
    if rw.max(rh) <= device_max && rw as u64 * rh as u64 <= MAX_SINGLE_PIXELS {
        rw.max(rh).max(MAX_TILE_PX.min(device_max))
    } else {
        MAX_TILE_PX.min(device_max)
    }
}

/// Splits the output so no render target edge exceeds `max_render` pixels. Supersampling is
/// lowered only if even a one-pixel tile would not fit (it never is in practice).
pub fn plan_tiles(w: u32, h: u32, ss: u32, max_render: u32) -> TilePlan {
    let (w, h) = (w.max(1), h.max(1));
    let ss = ss.clamp(1, (max_render / 64).max(1));
    let max_tile = (max_render / ss).max(1);
    let nx = w.div_ceil(max_tile);
    let ny = h.div_ceil(max_tile);
    let tile = [w.div_ceil(nx), h.div_ceil(ny)];
    let mut origins = Vec::with_capacity((nx * ny) as usize);
    for j in 0..ny {
        for i in 0..nx {
            origins.push([i * tile[0], j * tile[1]]);
        }
    }
    TilePlan { tile, ss, origins }
}

/// The NDC window (inside the frame window `fmin..fmax`) that output pixels
/// `x0..x0+tw`, `y0..y0+th` of a `w`×`h` image cover. Tiles may run past the image edge.
pub fn tile_ndc(
    fmin: [f32; 2],
    fmax: [f32; 2],
    w: u32,
    h: u32,
    origin: [u32; 2],
    tile: [u32; 2],
) -> ([f32; 2], [f32; 2]) {
    let fx = |px: u32| fmin[0] + (px as f32 / w as f32) * (fmax[0] - fmin[0]);
    let fy = |py: u32| fmax[1] - (py as f32 / h as f32) * (fmax[1] - fmin[1]);
    (
        [fx(origin[0]), fy(origin[1] + tile[1])],
        [fx(origin[0] + tile[0]), fy(origin[1])],
    )
}

/// Copies `src` (`sw`×`sh`) into `dst` (`dw`×`dh`) at `at`, clipped to `dst`.
pub fn blit(dst: &mut [u8], dw: u32, dh: u32, src: &[u8], sw: u32, sh: u32, at: [u32; 2]) {
    if at[0] >= dw || at[1] >= dh {
        return;
    }
    let cw = sw.min(dw - at[0]) as usize;
    for y in 0..sh.min(dh - at[1]) {
        let s = (y * sw) as usize * 4;
        let d = (((at[1] + y) * dw + at[0]) as usize) * 4;
        dst[d..d + cw * 4].copy_from_slice(&src[s..s + cw * 4]);
    }
}

/// Forces every pixel opaque.
pub fn make_opaque(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
}

/// Nearest-neighbour-free resize by box-averaging (any ratio); used for thumbnails and GIFs.
pub fn resize_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let (dw, dh) = (dw.max(1), dh.max(1));
    if (sw, sh) == (dw, dh) {
        return src.to_vec();
    }
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        let y0 = (y as u64 * sh as u64 / dh as u64) as u32;
        let y1 = (((y + 1) as u64 * sh as u64).div_ceil(dh as u64) as u32).clamp(y0 + 1, sh);
        for x in 0..dw {
            let x0 = (x as u64 * sw as u64 / dw as u64) as u32;
            let x1 = (((x + 1) as u64 * sw as u64).div_ceil(dw as u64) as u32).clamp(x0 + 1, sw);
            let mut acc = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = ((sy * sw + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += src[p + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    out
}

pub fn encode_png_bytes(w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(rgba)?;
    }
    Ok(bytes)
}

pub fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, encode_png_bytes(w, h, rgba)?)?;
    Ok(())
}

/// `dir/<prefix>_<stamp>`, with `_2`, `_3` and so on when taken.
pub fn unique_capture_stem(dir: &Path, prefix: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = format!("{prefix}_{stamp}");
    let mut candidate = dir.join(&base);
    let mut n = 2;
    while candidate.exists() || candidate.with_extension("png").exists() || candidate.with_extension("gif").exists() {
        candidate = dir.join(format!("{base}_{n}"));
        n += 1;
    }
    candidate
}

/// Shows a file (or folder) in the system file manager; on a phone, offers it to other apps.
pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    let dir = if path.is_dir() { path.to_path_buf() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("explorer");
        if path.is_file() {
            cmd.arg(format!("/select,{}", path.display()));
        } else {
            cmd.arg(&dir);
        }
        cmd.spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if path.is_file() {
            cmd.arg("-R").arg(path);
        } else {
            cmd.arg(&dir);
        }
        cmd.spawn()?;
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = dir;
        phone::share(path);
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android", target_os = "ios"))))]
    {
        std::process::Command::new("xdg-open").arg(&dir).spawn()?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn program_exists(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(name).is_file()))
}

/// Pipes `bytes` into a clipboard helper program.
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android", target_os = "ios"))))]
fn pipe_to(program: &str, args: &[&str], bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("{program} has no input"))?
        .write_all(bytes)?;
    // wl-copy forks to serve the clipboard and returns at once; xclip stays until replaced.
    if program == "wl-copy" {
        let status = child.wait()?;
        anyhow::ensure!(status.success(), "{program} failed");
    }
    Ok(())
}

/// The system's clipboard while the app holds a picture on it.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub type Clip = arboard::Clipboard;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub type Clip = ();

/// Offers a picture to other apps: a phone's clipboard takes no pictures from an app that keeps no
/// file of them, so this one is kept in the gallery.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn copy_image_to_clipboard(_: &mut Option<Clip>, w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<()> {
    let dir = super::DIRS.pictures_dir();
    std::fs::create_dir_all(&dir)?;
    let to = data::paths::timestamped_file(&dir, "Picture", "png");
    std::fs::write(&to, encode_png_bytes(w, h, rgba)?)?;
    phone::share(&to);
    Ok(())
}

/// Puts an image on the system clipboard. On Linux the image stays available after the app
/// quits when `wl-copy` (Wayland) or `xclip` (X11) is installed; otherwise the app's own
/// clipboard connection (`clip`) serves it while the app runs.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn copy_image_to_clipboard(
    clip: &mut Option<Clip>,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> anyhow::Result<()> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let png = encode_png_bytes(w, h, rgba)?;
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && program_exists("wl-copy") {
            return pipe_to("wl-copy", &["--type", "image/png"], &png);
        }
        if std::env::var_os("DISPLAY").is_some() && program_exists("xclip") {
            return pipe_to("xclip", &["-selection", "clipboard", "-t", "image/png", "-i"], &png);
        }
    }
    let _ = program_exists;
    if clip.is_none() {
        *clip = Some(arboard::Clipboard::new().map_err(|e| anyhow::anyhow!("no clipboard: {e}"))?);
    }
    let image = arboard::ImageData {
        width: w as usize,
        height: h as usize,
        bytes: std::borrow::Cow::Borrowed(rgba),
    };
    clip.as_mut()
        .expect("clipboard just created")
        .set_image(image)
        .map_err(|e| anyhow::anyhow!("could not copy the image: {e}"))
}

/// An RGBA canvas to compose cards on.
pub struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Canvas {
    pub fn new(w: u32, h: u32, fill: egui::Color32) -> Self {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            px.extend_from_slice(&fill.to_srgba_unmultiplied());
        }
        Self { w, h, px }
    }

    /// Draws over a picture that is already there.
    pub fn over(w: u32, h: u32, px: Vec<u8>) -> Self {
        debug_assert_eq!(px.len(), (w * h * 4) as usize);
        Self { w, h, px }
    }

    /// Source-over blend of one straight-alpha colour at coverage `cov` (0..1).
    fn blend(&mut self, x: i64, y: i64, c: [u8; 4], cov: f32) {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            return;
        }
        let a = (c[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let o = ((y as u32 * self.w + x as u32) * 4) as usize;
        for k in 0..3 {
            let d = self.px[o + k] as f32;
            self.px[o + k] = (d + (c[k] as f32 - d) * a).round() as u8;
        }
        let da = self.px[o + 3] as f32 / 255.0;
        self.px[o + 3] = ((a + da * (1.0 - a)) * 255.0).round() as u8;
    }

    pub fn fill_rect(&mut self, rect: egui::Rect, color: egui::Color32) {
        let c = color.to_srgba_unmultiplied();
        for y in rect.top().round() as i64..rect.bottom().round() as i64 {
            for x in rect.left().round() as i64..rect.right().round() as i64 {
                self.blend(x, y, c, 1.0);
            }
        }
    }

    /// Anti-aliased filled circle.
    pub fn fill_circle(&mut self, center: egui::Pos2, r: f32, color: egui::Color32) {
        let c = color.to_srgba_unmultiplied();
        for y in (center.y - r - 1.0).floor() as i64..=(center.y + r + 1.0).ceil() as i64 {
            for x in (center.x - r - 1.0).floor() as i64..=(center.x + r + 1.0).ceil() as i64 {
                let d = egui::pos2(x as f32 + 0.5, y as f32 + 0.5).distance(center);
                self.blend(x, y, c, r + 0.5 - d);
            }
        }
    }

    /// Fills a shape given by how far a point lies outside its edge, in pixels, with a smooth edge.
    pub fn fill_shape(&mut self, around: egui::Rect, color: egui::Color32, outside: impl Fn(egui::Pos2) -> f32) {
        let c = color.to_srgba_unmultiplied();
        for y in (around.top() - 1.0).floor() as i64..=(around.bottom() + 1.0).ceil() as i64 {
            for x in (around.left() - 1.0).floor() as i64..=(around.right() + 1.0).ceil() as i64 {
                let cov = 0.5 - outside(egui::pos2(x as f32 + 0.5, y as f32 + 0.5));
                if cov > 0.0 {
                    self.blend(x, y, c, cov);
                }
            }
        }
    }

    /// Draws straight-alpha RGBA pixels scaled into `rect` (bilinear-free box sampling).
    pub fn draw_image(&mut self, rect: egui::Rect, sw: u32, sh: u32, src: &[u8]) {
        let dw = rect.width().round().max(1.0) as u32;
        let dh = rect.height().round().max(1.0) as u32;
        let scaled = resize_rgba(src, sw, sh, dw, dh);
        let (x0, y0) = (rect.left().round() as i64, rect.top().round() as i64);
        for y in 0..dh {
            for x in 0..dw {
                let p = ((y * dw + x) * 4) as usize;
                let c = [scaled[p], scaled[p + 1], scaled[p + 2], scaled[p + 3]];
                self.blend(x0 + x as i64, y0 + y as i64, c, 1.0);
            }
        }
    }

    /// Lays a colour over the picture where `cover`, `w` pixels wide, says how much of each pixel.
    pub fn stamp(&mut self, x: i64, y: i64, w: usize, cover: &[u8], color: egui::Color32) {
        let c = color.to_srgba_unmultiplied();
        for (i, &a) in cover.iter().enumerate().filter(|a| *a.1 > 0) {
            self.blend(x + (i % w) as i64, y + (i / w) as i64, c, f32::from(a) / 255.0);
        }
    }

    /// Draws laid out text in one colour. `galley` is in points of `ctx`, `pos` in pixels.
    pub fn draw_galley(&mut self, ctx: &egui::Context, pos: egui::Pos2, galley: &egui::Galley, color: egui::Color32) {
        let atlas = ctx.fonts_mut(|f| f.image());
        self.glyphs(pos, galley, &atlas, ctx.pixels_per_point().max(0.1), color);
    }

    fn glyphs(&mut self, pos: egui::Pos2, galley: &egui::Galley, atlas: &egui::ColorImage, ppp: f32, color: egui::Color32) {
        let c = color.to_srgba_unmultiplied();
        let [aw, _] = atlas.size;
        for placed in &galley.rows {
            for glyph in &placed.row.glyphs {
                let uv = glyph.uv_rect;
                if uv.is_nothing() {
                    continue;
                }
                let left_top = (placed.pos + glyph.pos.to_vec2() + uv.offset) * ppp;
                let (gx, gy) = ((pos.x + left_top.x).round() as i64, (pos.y + left_top.y).round() as i64);
                for ty in uv.min[1]..uv.max[1] {
                    for tx in uv.min[0]..uv.max[0] {
                        let cov = f32::from(atlas.pixels[ty as usize * aw + tx as usize].a()) / 255.0;
                        if cov > 0.0 {
                            self.blend(gx + i64::from(tx - uv.min[0]), gy + i64::from(ty - uv.min[1]), c, cov);
                        }
                    }
                }
            }
        }
    }

    /// Draws one line of text with egui's own fonts (glyphs come from the font atlas).
    /// `size_px` is the cap-to-descender size in canvas pixels. Returns the drawn width.
    pub fn draw_text(
        &mut self,
        ctx: &egui::Context,
        pos: egui::Pos2,
        text: &str,
        size_px: f32,
        color: egui::Color32,
        max_width: f32,
    ) -> f32 {
        let ppp = ctx.pixels_per_point().max(0.1);
        let mut text = text.to_string();
        loop {
            let (galley, atlas) = ctx.fonts_mut(|f| {
                let g = f.layout_no_wrap(text.clone(), egui::FontId::proportional(size_px / ppp), color);
                (g, f.image())
            });
            let width = galley.size().x * ppp;
            if width > max_width && text.chars().count() > 2 {
                // Shorten with an ellipsis until it fits.
                let mut chars: Vec<char> = text.trim_end_matches('…').chars().collect();
                chars.pop();
                text = chars.into_iter().collect::<String>() + "…";
                continue;
            }
            self.glyphs(pos, &galley, &atlas, ppp, color);
            return width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rect_keeps_aspect_and_fits() {
        let area = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(1600.0, 900.0));
        let vertical = frame_rect(area, Some(9.0 / 16.0));
        assert!((vertical.height() - 900.0).abs() < 1e-3);
        assert!((vertical.width() / vertical.height() - 9.0 / 16.0).abs() < 1e-4);
        assert!(area.contains_rect(vertical));
        let wide = frame_rect(area, Some(21.0 / 9.0));
        assert!((wide.width() - 1600.0).abs() < 1e-3);
        assert!((wide.center() - area.center()).length() < 1e-3);
        assert_eq!(frame_rect(area, None), area);
    }

    #[test]
    fn tiles_cover_the_output_exactly_and_respect_the_limit() {
        for (w, h, ss) in [(1920, 1080, 2), (3840, 2160, 4), (1080, 1920, 1), (7, 5, 4), (2049, 3, 1)] {
            let plan = plan_tiles(w, h, ss, MAX_TILE_PX);
            assert!(plan.tile[0] * plan.ss <= MAX_TILE_PX && plan.tile[1] * plan.ss <= MAX_TILE_PX);
            let mut covered = vec![0u8; (w * h) as usize];
            for o in &plan.origins {
                for y in o[1]..(o[1] + plan.tile[1]).min(h) {
                    for x in o[0]..(o[0] + plan.tile[0]).min(w) {
                        covered[(y * w + x) as usize] += 1;
                    }
                }
            }
            assert!(covered.iter().all(|&c| c == 1), "{w}x{h} every pixel exactly once");
            assert_eq!(plan.ss, ss);
        }
    }

    #[test]
    fn tile_windows_partition_the_frame_window() {
        let (fmin, fmax) = ([-0.5, -1.0], [0.5, 1.0]);
        let plan = plan_tiles(1080, 1920, 4, MAX_TILE_PX);
        let (amin, _) = tile_ndc(fmin, fmax, 1080, 1920, plan.origins[0], plan.tile);
        let last = *plan.origins.last().unwrap();
        let (_, bmax) = tile_ndc(fmin, fmax, 1080, 1920, last, plan.tile);
        assert!((amin[0] - fmin[0]).abs() < 1e-5, "first tile starts at the frame's left");
        assert!(bmax[1] <= fmax[1] + 1e-5);
        // A tile's width in NDC matches its share of the image.
        let (tmin, tmax) = tile_ndc(fmin, fmax, 1080, 1920, [0, 0], plan.tile);
        let share = plan.tile[0] as f32 / 1080.0;
        assert!(((tmax[0] - tmin[0]) - share * (fmax[0] - fmin[0])).abs() < 1e-5);
    }

    #[test]
    fn blit_clips_to_destination() {
        let mut dst = vec![0u8; 4 * 4 * 4];
        let src = vec![9u8; 3 * 3 * 4];
        blit(&mut dst, 4, 4, &src, 3, 3, [2, 2]);
        let set = dst.as_chunks::<4>().0.iter().filter(|p| p[0] == 9).count();
        assert_eq!(set, 4);
    }

    #[test]
    fn common_sizes_render_in_one_piece() {
        for (w, h, ss) in [(1080, 1920, 2), (1920, 1080, 4), (3840, 2160, 2), (1080, 1350, 4)] {
            let plan = plan_tiles(w, h, ss, render_limit(w, h, ss, 8192));
            assert_eq!(plan.origins.len(), 1, "{w}x{h} at {ss}x");
            assert_eq!(plan.ss, ss);
        }
        // Too big for one target: tiles, still at the asked quality.
        let plan = plan_tiles(3840, 2160, 4, render_limit(3840, 2160, 4, 8192));
        assert!(plan.origins.len() > 1);
        assert_eq!(plan.ss, 4);
        // A small GPU limit forces tiles.
        assert!(plan_tiles(1080, 1920, 2, render_limit(1080, 1920, 2, 2048)).origins.len() > 1);
    }
}
