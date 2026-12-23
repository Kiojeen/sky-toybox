//! The renderer's own textures, sized to the viewport.

use super::{BLOOM_LEVELS, CLOUD_TILE, REACH_FORMAT, DEPTH_FORMAT, HDR_FORMAT, LUM_FORMAT, LUM_SIZE, LevelRenderer, OUTPUT_FORMAT, PREV_DEPTH_FORMAT};

/// One size of the bloom, and the bindings for reading it.
pub(super) struct Bloom {
    pub view: wgpu::TextureView,
    pub bg: wgpu::BindGroup,
}

pub(super) struct Targets {
    pub width: u32,
    pub height: u32,
    /// Opaque scene before fog.
    pub hdr_view: wgpu::TextureView,
    pub depth_view: wgpu::TextureView,
    /// Fogged scene with the sky and the blended objects.
    pub hdr2_view: wgpu::TextureView,
    /// The anti-aliased picture, and its copy that the next frame reads.
    pub taa: wgpu::Texture,
    pub taa_view: wgpu::TextureView,
    pub history: wgpu::Texture,
    /// Depth copied out after the scene pass: the next frame's water reflections march against
    /// it (with `history` as the colour).
    pub prev_depth_view: wgpu::TextureView,
    pub cloud_reach_view: wgpu::TextureView,
    /// Colour and distance of the clouds for one pixel in four, for live views.
    pub cloud_view: wgpu::TextureView,
    pub lum_view: wgpu::TextureView,
    pub bloom: Vec<Bloom>,
    pub output: wgpu::Texture,
    pub output_view: wgpu::TextureView,
    pub atmosphere_bg: wgpu::BindGroup,
    pub taa_bg: wgpu::BindGroup,
    /// Group 2 of the water pipeline: `history` and `prev_depth`.
    pub ssr_bg: wgpu::BindGroup,
    /// The depth of what is solid, for surfaces that fade into it.
    pub solid_bg: wgpu::BindGroup,
    pub cloud_reach_bg: wgpu::BindGroup,
    pub cloud_bg: wgpu::BindGroup,
    pub luminance_bg: wgpu::BindGroup,
    pub adapt_bg: wgpu::BindGroup,
    pub tonemap_bg: wgpu::BindGroup,
}

impl LevelRenderer {
    /// (Re)creates render targets. Returns true when they changed.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let max = device.limits().max_texture_dimension_2d.max(16);
        let (width, height) = (width.clamp(16, max), height.clamp(16, max));
        if self.targets.as_ref().is_some_and(|t| t.width == width && t.height == height) {
            return false;
        }
        // Free the old ones first: two sets of large targets may not fit.
        self.targets = None;
        use wgpu::TextureUsages as U;
        let tex = |label: &str, format: wgpu::TextureFormat, w: u32, h: u32, extra: U| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | extra,
                view_formats: &[],
            });
            let view = t.create_view(&Default::default());
            (t, view)
        };
        let full = |label: &str, format: wgpu::TextureFormat, extra: U| tex(label, format, width, height, extra);
        let (_, hdr_view) = full("hdr", HDR_FORMAT, U::empty());
        let (_, depth_view) = full("depth", DEPTH_FORMAT, U::empty());
        let (_, hdr2_view) = full("hdr composite", HDR_FORMAT, U::empty());
        let (taa, taa_view) = full("taa", HDR_FORMAT, U::COPY_SRC);
        let (history, history_view) = full("taa history", HDR_FORMAT, U::COPY_DST);
        let (_, prev_depth_view) = full("previous depth", PREV_DEPTH_FORMAT, U::empty());
        let (output, output_view) = full("output", OUTPUT_FORMAT, U::COPY_SRC);
        let (_, cloud_reach_view) = tex("cloud reach", REACH_FORMAT, width.div_ceil(CLOUD_TILE), height.div_ceil(CLOUD_TILE), U::empty());
        let (_, cloud_view) = tex("clouds traced", HDR_FORMAT, width.div_ceil(2), height.div_ceil(2), U::empty());
        let (_, lum_view) = tex("luminance", LUM_FORMAT, LUM_SIZE, LUM_SIZE, U::empty());

        use wgpu::BindingResource as R;
        let bg = |label: &str, layout: &wgpu::BindGroupLayout, entries: &[(u32, R)]| {
            let entries: Vec<_> = entries.iter().map(|(binding, r)| wgpu::BindGroupEntry { binding: *binding, resource: r.clone() }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let l = &self.layouts;
        let post_sampler = R::Sampler(&self.clamp_sampler);
        let atmosphere_bg = bg("atmosphere", &l.atmosphere, &[(0, R::TextureView(&hdr_view)), (1, R::TextureView(&depth_view))]);
        let taa_bg = bg("taa", &l.taa, &[
            (0, R::TextureView(&hdr2_view)),
            (1, R::TextureView(&depth_view)),
            (5, R::TextureView(&history_view)),
            (6, post_sampler.clone()),
        ]);
        let ssr_bg = bg("water reflections", &l.ssr, &[
            (0, R::TextureView(&history_view)),
            (1, R::TextureView(&prev_depth_view)),
            (2, post_sampler),
        ]);
        let solid_bg = bg("solid depth", &l.solid, &[(0, R::TextureView(&depth_view))]);
        let cloud_reach_bg = bg("cloud reach", &l.cloud_reach, &[(0, R::TextureView(&cloud_reach_view))]);
        let cloud_bg = bg("clouds traced", &l.cloud_reach, &[(0, R::TextureView(&cloud_view))]);
        let luminance_bg = bg("luminance", &l.luminance, &[(2, R::TextureView(&taa_view))]);
        let adapt_bg = bg("adapt", &l.adapt, &[(2, R::TextureView(&lum_view)), (3, self.adapt_buf.as_entire_binding())]);
        let bloom: Vec<Bloom> = (1..=BLOOM_LEVELS as u32)
            .map(|i| {
                let (_, view) = tex("bloom", HDR_FORMAT, (width >> i).max(1), (height >> i).max(1), U::empty());
                let bg = bg("bloom", &l.bloom, &[(0, R::TextureView(&view)), (6, R::Sampler(&self.clamp_sampler))]);
                Bloom { view, bg }
            })
            .collect();
        let tonemap_bg = bg("tonemap", &l.tonemap, &[
            (2, R::TextureView(&taa_view)),
            (4, R::TextureView(&self.lum1_view)),
            (6, R::Sampler(&self.clamp_sampler)),
        ]);

        self.targets = Some(Targets {
            width,
            height,
            hdr_view,
            depth_view,
            hdr2_view,
            taa,
            taa_view,
            history,
            prev_depth_view,
            cloud_reach_view,
            cloud_view,
            lum_view,
            bloom,
            output,
            output_view,
            atmosphere_bg,
            taa_bg,
            ssr_bg,
            solid_bg,
            cloud_reach_bg,
            cloud_bg,
            luminance_bg,
            adapt_bg,
            tonemap_bg,
        });
        self.temporal.forget_picture();
        true
    }

    pub fn output_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.output_view)
    }
}
