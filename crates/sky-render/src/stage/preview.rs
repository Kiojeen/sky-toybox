//! Small offscreen mesh previews for the prop browser.
use super::*;

impl AvatarRenderState {
    /// Render a crisp 96x96 3D textured preview thumbnail of a placeable prop/mesh/rock/tree.
    pub fn render_mesh_preview(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &AssetCatalog,
        mesh_name: &str,
        custom_path: Option<&std::path::Path>,
        diffuse_tex_name: &str,
        yaw_rad: f32,
    ) -> Option<Vec<u8>> {
        let mesh = if let Some(cp) = custom_path {
            self.get_or_load_mesh_path(cp)
        } else {
            self.get_or_load_mesh(catalog, mesh_name)
        }?;
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            return None;
        }
        let diffuse = self
            .get_or_load_tex(device, queue, catalog, diffuse_tex_name, false)
            .unwrap_or_else(|| self.white_tex.clone());

        let center = (mesh.bbox_min + mesh.bbox_max) * 0.5;
        let extent = mesh.bbox_max - mesh.bbox_min;
        let radius = (extent.length() * 0.5).max(0.25);
        let dist = radius * 2.55;
        let eye = Vec3::new(dist * 0.52, dist * 0.36, dist * 0.78);
        let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
        let proj = Mat4::perspective_rh(36.0_f32.to_radians(), 1.0, (dist * 0.05).max(0.05), dist * 8.0);
        let frame = FrameUniforms {
            view_proj: (proj * view).to_cols_array_2d(),
            eye_pos: [eye.x, eye.y, eye.z, 1.0],
            sun_dir: [0.55, 0.75, 0.35, 0.0],
            sun_color: [1.15, 1.08, 0.96, 1.0],
            sky_top: [0.22, 0.34, 0.52, 0.55],
            sky_horizon: [0.28, 0.36, 0.48, 0.0],
            ground_color: [0.14, 0.16, 0.22, 0.0],
            style_params: [0.0, 0.0, 96.0, 96.0],
            point_light_pos: [0.0; 4],
            point_light_color: [0.0; 4],
            rim_dir: [0.0, 1.0, 0.0, 0.1],
            rim_color: [0.0; 4],
            bg_top: [0.0; 4],
            bg_bottom: [0.0; 4],
        };
        queue.write_buffer(&self.preview_frame_buf, 0, bytemuck::bytes_of(&frame));

        let model = Mat4::from_rotation_y(yaw_rad) * Mat4::from_translation(-center);
        let mat_u = MaterialUniforms {
            model: model.to_cols_array_2d(),
            tint_color: [0.95, 0.95, 0.95, 0.0],
            primary_dye: [0.0; 4],
            secondary_dye: [0.0; 4],
            flags: [0.0, 0.0, 2.0, 0.0],
            clip_origin_a: [0.0; 4],
            clip_normal_a: [0.0; 4],
            clip_origin_b: [0.0; 4],
            clip_normal_b: [0.0; 4],
            clip_origin_c: [0.0; 4],
            clip_normal_c: [0.0; 4],
            clip_params: [0.0; 4],
            fx_params: [0.0; 4],
        };
        let mat_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_mat_buf"),
            size: std::mem::size_of::<MaterialUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&mat_buf, 0, bytemuck::bytes_of(&mat_u));
        let mat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview_mat_bg"),
            layout: &self.material_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: mat_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&diffuse.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.black_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.black_tex.view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let verts = build_gpu_vertices(&mesh, &mesh.positions, &mesh.normals);
        let vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_vb"),
            size: (verts.len() * std::mem::size_of::<VertexGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vb, 0, bytemuck::cast_slice(&verts));
        let ib = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_ib"),
            size: (mesh.indices.len() * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&ib, 0, bytemuck::cast_slice(&mesh.indices));

        let w = 96u32;
        let h = 96u32;
        let unpadded_bpr = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview_readback"),
            size: (padded_bpr as u64) * (h as u64),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("preview_enc"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.preview_color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.04,
                            g: 0.07,
                            b: 0.13,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.preview_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.preview_pipeline);
            pass.set_bind_group(0, &self.preview_frame_bg, &[]);
            pass.set_bind_group(1, &mat_bg, &[]);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.preview_color_tex,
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
        rx.recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        let srgb_to_u8 = |c: u8| -> u8 {
            let u = c as f32 / 255.0;
            let lin = if u <= 0.04045 {
                u / 12.92
            } else {
                ((u + 0.055) / 1.055).powf(2.4)
            };
            (lin.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        for row in 0..h as usize {
            let s = row * padded_bpr as usize;
            for px in mapped[s..s + unpadded_bpr as usize].as_chunks::<4>().0 {
                rgba.push(srgb_to_u8(px[0]));
                rgba.push(srgb_to_u8(px[1]));
                rgba.push(srgb_to_u8(px[2]));
                rgba.push(255);
            }
        }
        drop(mapped);
        staging.unmap();
        Some(rgba)
    }

#[cfg(test)]
    /// Write the last rendered frame (viewport or open capture) to a PNG, with the colours
    /// the viewport shows. `transparent_bg` keeps alpha (and un-premultiplies the colour).
    pub fn save_screenshot_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &std::path::Path,
        transparent_bg: bool,
    ) -> anyhow::Result<()> {
        let [w, h] = self.targets.size;
        if w == 0 || h == 0 {
            anyhow::bail!("viewport has zero size");
        }
        let bytes = read_texture_bytes(device, queue, &self.targets.output, [w, h])?;
        let image = CapturedImage {
            width: w,
            height: h,
            rgba: resolve_capture_pixels(&bytes, w, [w, h], 1, transparent_bg),
        };
        image.save_png(path)
    }

}
