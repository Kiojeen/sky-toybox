//! Exact-size, supersampled offscreen captures.
use super::*;

/// Offscreen render request for [`AvatarRenderState::begin_capture`] /
/// [`AvatarRenderState::capture_with`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureRequest {
    /// Exact output size in pixels, any aspect ratio (the camera keeps its vertical field of view).
    pub width: u32,
    pub height: u32,
    /// Render at this many times the size and box-filter down (1 = off; 2 or 4 for crisp
    /// edges). Lowered automatically when the GPU cannot hold the larger frame; the factor
    /// used is returned by [`AvatarRenderState::begin_capture`].
    pub supersample: u32,
    /// Backdrop for this capture only; `None` keeps [`AvatarRenderState::background`].
    pub background: Option<BackgroundMode>,
}

#[cfg(test)]
impl CaptureRequest {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            supersample: 1,
            background: None,
        }
    }
}

/// An offscreen frame read back from the GPU.
#[derive(Clone, Debug)]
pub struct CapturedImage {
    pub width: u32,
    pub height: u32,
    /// Row-major RGBA8, straight (not premultiplied) alpha, sRGB as shown in the viewport.
    pub rgba: Vec<u8>,
}

#[cfg(test)]
impl CapturedImage {
    pub fn save_png(&self, path: &std::path::Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::File::create(path)?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header()?;
        writer.write_image_data(&self.rgba)?;
        writer.finish()?;
        Ok(())
    }
}

pub(super) struct CaptureSession {
    pub(super) viewport_targets: RenderTargets,
    pub(super) viewport_size: [u32; 2],
    pub(super) prev_background: BackgroundMode,
    pub(super) out_size: [u32; 2],
    pub(super) supersample: u32,
}

/// sRGB byte to the 0..=1 value the shaders wrote (the viewport shows that value as-is).
pub(super) fn srgb_byte_lut() -> [f32; 256] {
    let mut lut = [0.0f32; 256];
    for (i, v) in lut.iter_mut().enumerate() {
        let u = i as f32 / 255.0;
        *v = if u <= 0.04045 {
            u / 12.92
        } else {
            ((u + 0.055) / 1.055).powf(2.4)
        };
    }
    lut
}

/// Copy a `SCENE_FORMAT` texture back to the CPU as tightly packed sRGB bytes.
pub(super) fn read_texture_bytes(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    size: [u32; 2],
) -> anyhow::Result<Vec<u8>> {
    let [w, h] = size;
    let unpadded_bpr = w * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bpr = unpadded_bpr.div_ceil(align) * align;
    let buf_size = (padded_bpr as u64) * (h as u64);
    if buf_size > device.limits().max_buffer_size {
        anyhow::bail!("{w}x{h} is too large to read back on this GPU");
    }
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("frame_readback"),
        size: buf_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("frame_readback_encoder"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv()
        .map_err(|e| anyhow::anyhow!("readback channel error: {e}"))?
        .map_err(|e| anyhow::anyhow!("buffer map failed: {e:?}"))?;
    let mapped = slice
        .get_mapped_range()
        .map_err(|e| anyhow::anyhow!("get_mapped_range failed: {e:?}"))?;
    let mut out = Vec::with_capacity((unpadded_bpr * h) as usize);
    for row in 0..h as usize {
        let start = row * padded_bpr as usize;
        out.extend_from_slice(&mapped[start..start + unpadded_bpr as usize]);
    }
    drop(mapped);
    staging.unmap();
    Ok(out)
}

/// Turn premultiplied sRGB texels into straight-alpha RGBA8 of the values the viewport
/// shows, box-filtering `ss`x`ss` blocks down to `out` size.
pub(super) fn resolve_capture_pixels(src: &[u8], src_w: u32, out: [u32; 2], ss: u32, keep_alpha: bool) -> Vec<u8> {
    let lut = srgb_byte_lut();
    let [ow, oh] = out;
    let ss = ss.max(1) as usize;
    let inv = 1.0 / (ss * ss) as f32;
    let mut rgba = Vec::with_capacity((ow * oh * 4) as usize);
    for oy in 0..oh as usize {
        for ox in 0..ow as usize {
            let mut acc = [0.0f32; 4];
            for sy in 0..ss {
                let row = (oy * ss + sy) * src_w as usize;
                for sx in 0..ss {
                    let i = (row + ox * ss + sx) * 4;
                    acc[0] += lut[src[i] as usize];
                    acc[1] += lut[src[i + 1] as usize];
                    acc[2] += lut[src[i + 2] as usize];
                    acc[3] += src[i + 3] as f32 / 255.0;
                }
            }
            let a = acc[3] * inv;
            let (scale, alpha) = if keep_alpha {
                (if a > 1e-4 { inv / a } else { 0.0 }, a)
            } else {
                (inv, 1.0)
            };
            for c in &acc[..3] {
                rgba.push(((c * scale).clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            rgba.push((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    rgba
}

impl AvatarRenderState {
#[cfg(test)]
    /// Largest width or height a capture can have on this GPU (before supersampling).
    pub fn max_capture_dimension(device: &wgpu::Device) -> u32 {
        device.limits().max_texture_dimension_2d
    }

    /// Redirect rendering into an offscreen frame of exactly `req.width` x `req.height`
    /// (times the supersampling factor). Render as usual (`render`/`render_scene`), then call
    /// [`Self::finish_capture`]; the viewport and its egui texture are untouched meanwhile.
    ///
    /// Fails when the size is zero or larger than the GPU allows; the supersampling factor is
    /// lowered (down to 1) when the bigger frame would not fit. Returns the factor used.
    pub fn begin_capture(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        req: CaptureRequest,
    ) -> anyhow::Result<u32> {
        if self.capture.is_some() {
            anyhow::bail!("a capture is already in progress");
        }
        let device = &render_state.device;
        let limits = device.limits();
        let max_dim = limits.max_texture_dimension_2d;
        let (w, h) = (req.width, req.height);
        if w == 0 || h == 0 {
            anyhow::bail!("capture size must not be zero");
        }
        if w > max_dim || h > max_dim {
            anyhow::bail!("{w}x{h} is larger than this GPU allows ({max_dim} pixels per side)");
        }
        let fits = |s: u32| {
            let (sw, sh) = (w as u64 * s as u64, h as u64 * s as u64);
            sw <= max_dim as u64
                && sh <= max_dim as u64
                && sw * sh <= MAX_CAPTURE_PIXELS
                && sw.div_ceil(64) * 64 * 4 * sh <= limits.max_buffer_size
        };
        let mut ss = req.supersample.clamp(1, 8);
        while ss > 1 && !fits(ss) {
            ss -= 1;
        }
        if !fits(1) {
            anyhow::bail!("{w}x{h} is too large to capture on this GPU");
        }
        let size = [w * ss, h * ss];
        // Supersampling already smooths edges, so those frames skip MSAA (and its memory).
        let pipelines = if ss > 1 {
            if self.pipelines_single.is_none() {
                self.pipelines_single = Some(build_scene_pipelines(device, &self.sources, 1));
            }
            self.pipelines_single.as_ref().expect("single-sample pipelines")
        } else {
            &self.pipelines
        };
        let targets = create_targets(device, size, pipelines, &self.post_buffer, &self.post_sampler);
        let viewport_targets = std::mem::replace(&mut self.targets, targets);
        let prev_background = self.background;
        if let Some(bg) = req.background {
            self.background = bg;
        }
        self.capture = Some(CaptureSession {
            viewport_targets,
            viewport_size: self.viewport_size,
            prev_background,
            out_size: [w, h],
            supersample: ss,
        });
        self.viewport_size = size;
        Ok(ss)
    }

    /// Read the capture back (straight-alpha RGBA8 at the requested size) and return to the
    /// viewport targets. Alpha is only meaningful with [`BackgroundMode::Transparent`];
    /// otherwise it is 255 everywhere.
    pub fn finish_capture(&mut self, render_state: &egui_wgpu::RenderState) -> anyhow::Result<CapturedImage> {
        let Some(session) = self.capture.take() else {
            anyhow::bail!("no capture in progress");
        };
        let transparent = self.background == BackgroundMode::Transparent;
        let read = read_texture_bytes(
            &render_state.device,
            &render_state.queue,
            &self.targets.output,
            self.targets.size,
        );
        self.targets = session.viewport_targets;
        self.viewport_size = session.viewport_size;
        self.background = session.prev_background;
        let bytes = read?;
        let rgba = resolve_capture_pixels(
            &bytes,
            session.out_size[0] * session.supersample,
            session.out_size,
            session.supersample,
            transparent,
        );
        Ok(CapturedImage {
            width: session.out_size[0],
            height: session.out_size[1],
            rgba,
        })
    }

#[cfg(test)]
    /// [`Self::begin_capture`], `render(self)`, [`Self::finish_capture`] in one call.
    pub fn capture_with(
        &mut self,
        render_state: &egui_wgpu::RenderState,
        req: CaptureRequest,
        render: impl FnOnce(&mut Self),
    ) -> anyhow::Result<CapturedImage> {
        self.begin_capture(render_state, req)?;
        render(self);
        self.finish_capture(render_state)
    }

}
