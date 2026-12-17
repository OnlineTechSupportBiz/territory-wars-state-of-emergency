// Copyright 2026 Online Tech Support LLC
// GPU map compositor. Three draws per frame into an off-screen sRGB texture:
//   1. neutral paper map (pre-rendered base texture)
//   2. owned county triangles (one draw call, owner read from a 4096x1 R8Uint texture)
//   3. county + state line overlay
// The texture is registered with egui and composited under the HUD every frame.
use crate::engine::StateSnap;
use crate::map::{Map, TEX_H, TEX_W};
use eframe::egui::TextureId;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu;
use eframe::wgpu::util::DeviceExt;
use std::num::NonZeroU64;

pub const OUT_W: u32 = 2072;
pub const OUT_H: u32 = 1664;
const OWNER_TEX_W: u32 = 4096;
const MAX_STATES: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUbo {
    scale: [f32; 2],
    offset: [f32; 2],
    size: [f32; 2],
    pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct QuadVertex {
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FillVertex {
    pos: [f32; 2],
    cell: u32,
}

pub struct MapGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    quad_pipeline: wgpu::RenderPipeline,
    fill_pipeline: wgpu::RenderPipeline,
    camera_buf: wgpu::Buffer,
    camera_bg: wgpu::BindGroup,
    owners_tex: wgpu::Texture,
    fill_bg: wgpu::BindGroup,
    colors_buf: wgpu::Buffer,
    base_bg: wgpu::BindGroup,
    overlay_bg: wgpu::BindGroup,
    quad_vb: wgpu::Buffer,
    mesh_vb: wgpu::Buffer,
    mesh_ib: wgpu::Buffer,
    mesh_index_count: u32,
    offscreen_view: wgpu::TextureView,
    tex_id: TextureId,
    map_w: f32,
    map_h: f32,
    #[allow(dead_code)] offscreen_tex: wgpu::Texture,
    #[allow(dead_code)] base_tex: wgpu::Texture,
    #[allow(dead_code)] overlay_tex: wgpu::Texture,
    #[allow(dead_code)] _sampler: wgpu::Sampler,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn hex_to_f32(hex: &str) -> [f32; 3] {
    let h = hex.trim_start_matches('#');
    if h.len() >= 6 {
        let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(255) as f32 / 255.0;
        let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(138) as f32 / 255.0;
        let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(61) as f32 / 255.0;
        [r, g, b]
    } else {
        [1.0, 0.54, 0.24]
    }
}

impl MapGpu {
    pub fn new(rs: &RenderState, map: &Map) -> Self {
        let device = rs.device.clone();
        let queue = rs.queue.clone();

        // Off-screen map texture, registered with egui.
        let offscreen_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cc-map-offscreen"),
            size: wgpu::Extent3d { width: OUT_W, height: OUT_H, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let offscreen_view = offscreen_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let tex_id = rs.renderer.write().register_native_texture(&device, &offscreen_view, wgpu::FilterMode::Linear);

        // Pre-rendered base and line overlay textures.
        let (base_data, line_data) = map.render_textures();
        let make_tex = |label: &str, data: &[u8]| -> wgpu::Texture {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: TEX_W, height: TEX_H, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TEX_W * 4), rows_per_image: Some(TEX_H) },
                wgpu::Extent3d { width: TEX_W, height: TEX_H, depth_or_array_layers: 1 },
            );
            tex
        };
        let base_tex = make_tex("cc-map-base", &base_data);
        let overlay_tex = make_tex("cc-map-lines", &line_data);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cc-map-sampler"),
            mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        // Camera uniform.
        let camera_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cc-camera-ubo"),
            contents: bytemuck::bytes_of(&CameraUbo { scale: [0.0; 2], offset: [0.0; 2], size: [map.width, map.height], pad: [0.0; 2] }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cc-camera-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0, visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let camera_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cc-camera-bg"), layout: &camera_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: camera_buf.as_entire_binding() }],
        });

        // Texture + sampler bind group layout (used by both base and overlay draws).
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cc-tex-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let make_quad_bg = |tex: &wgpu::Texture| {
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cc-quad-bg"), layout: &tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            })
        };
        let base_bg = make_quad_bg(&base_tex);
        let overlay_bg = make_quad_bg(&overlay_tex);

        // Owner ID texture: R8Uint, 4096x1 (row pitch is 256-byte aligned).
        let owners_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cc-owners"), size: wgpu::Extent3d { width: OWNER_TEX_W, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let owners_view = owners_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let colors_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cc-colors-ubo"), size: (MAX_STATES * 16) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        let fill_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cc-fill-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Uint, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: NonZeroU64::new((MAX_STATES * 16) as u64) },
                    count: None,
                },
            ],
        });
        let fill_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cc-fill-bg"), layout: &fill_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&owners_view) },
                wgpu::BindGroupEntry { binding: 1, resource: colors_buf.as_entire_binding() },
            ],
        });

        // Pipelines.
        let quad_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cc-quad-shader"), source: wgpu::ShaderSource::Wgsl(include_str!("map_quad.wgsl").into()),
        });
        let fill_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cc-fill-shader"), source: wgpu::ShaderSource::Wgsl(include_str!("map_fill.wgsl").into()),
        });
        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cc-quad-layout"), bind_group_layouts: &[&camera_bgl, &tex_bgl], push_constant_ranges: &[],
        });
        let fill_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cc-fill-layout"), bind_group_layouts: &[&camera_bgl, &fill_bgl], push_constant_ranges: &[],
        });
        let target = wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8UnormSrgb, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL };
        let quad_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cc-quad-pipeline"),
            layout: Some(&quad_layout),
            vertex: wgpu::VertexState {
                module: &quad_shader, entry_point: Some("vs_quad"), compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<QuadVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 }],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &quad_shader, entry_point: Some("fs_quad"), compilation_options: Default::default(),
                targets: &[Some(target.clone())],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: None, multisample: wgpu::MultisampleState::default(), multiview: None, cache: None,
        });
        let fill_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cc-fill-pipeline"),
            layout: Some(&fill_layout),
            vertex: wgpu::VertexState {
                module: &fill_shader, entry_point: Some("vs_fill"), compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<FillVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32, offset: 8, shader_location: 1 },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fill_shader, entry_point: Some("fs_fill"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8UnormSrgb, blend: Some(wgpu::BlendState::REPLACE), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: None, multisample: wgpu::MultisampleState::default(), multiview: None, cache: None,
        });

        // Mesh buffers.
        let quad_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cc-quad-vb"),
            contents: bytemuck::cast_slice(&[
                QuadVertex { uv: [0.0, 0.0] }, QuadVertex { uv: [1.0, 0.0] }, QuadVertex { uv: [1.0, 1.0] },
                QuadVertex { uv: [0.0, 0.0] }, QuadVertex { uv: [1.0, 1.0] }, QuadVertex { uv: [0.0, 1.0] },
            ]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let (positions, cells, indices) = map.triangulate();
        let verts: Vec<FillVertex> = positions.iter().zip(cells.iter()).map(|(p, &c)| FillVertex { pos: *p, cell: c }).collect();
        let mesh_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cc-fill-vb"), contents: bytemuck::cast_slice(&verts), usage: wgpu::BufferUsages::VERTEX,
        });
        let mesh_ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cc-fill-ib"), contents: bytemuck::cast_slice(&indices), usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            device, queue, quad_pipeline, fill_pipeline, camera_buf, camera_bg, owners_tex, fill_bg, colors_buf,
            base_bg, overlay_bg, quad_vb, mesh_vb, mesh_ib, mesh_index_count: indices.len() as u32,
            offscreen_view, tex_id, map_w: map.width, map_h: map.height,
            offscreen_tex, base_tex, overlay_tex, _sampler: sampler,
        }
    }

    pub fn texture_id(&self) -> TextureId { self.tex_id }

    /// Draw the map for one frame. `cam` uses the same world-space camera as the HUD:
    /// map center (x, y) in 0..map size and zoom factor z.
    pub fn render(&self, owners: &[i32], states: &[StateSnap], map: &Map, cam_x: f32, cam_y: f32, cam_z: f32) {
        let w = OUT_W as f32;
        let h = OUT_H as f32;
        let base_scale = (w / self.map_w).min(h / self.map_h);
        let scale = base_scale * cam_z;
        let off_x = w / 2.0 - cam_x * scale;
        let off_y = h / 2.0 - cam_y * scale;
        let cam = CameraUbo {
            scale: [2.0 * scale / w, -2.0 * scale / h],
            offset: [2.0 * off_x / w - 1.0, 1.0 - 2.0 * off_y / h],
            size: [self.map_w, self.map_h],
            pad: [0.0, 0.0],
        };
        self.queue.write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&cam));

        // Owner IDs, offset by one so neutral is 0.
        let mut owner_bytes = [0u8; OWNER_TEX_W as usize];
        for (i, &o) in owners.iter().take(OWNER_TEX_W as usize).enumerate() {
            owner_bytes[i] = if o >= 0 { (o as u32 + 1).min(255) as u8 } else { 0 };
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.owners_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &owner_bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(OWNER_TEX_W), rows_per_image: Some(1) },
            wgpu::Extent3d { width: OWNER_TEX_W, height: 1, depth_or_array_layers: 1 },
        );

        // Fill colors: state color lightened by troop strength, converted to linear.
        let mut colors = [[0.0f32; 4]; MAX_STATES];
        for s in states.iter().take(MAX_STATES) {
            let Some(info) = map.states.get(s.i) else { continue; };
            let base = hex_to_f32(&info.hex);
            let power = ((s.troops.max(1) as f32 / 300.0).log10() / 1.5).clamp(0.0, 1.0);
            let t = 0.035 + 0.2 * power;
            let target = [1.0, 0.969, 0.871]; // #fff7de
            colors[s.i] = [
                srgb_to_linear(base[0] + (target[0] - base[0]) * t),
                srgb_to_linear(base[1] + (target[1] - base[1]) * t),
                srgb_to_linear(base[2] + (target[2] - base[2]) * t),
                1.0,
            ];
        }
        self.queue.write_buffer(&self.colors_buf, 0, bytemuck::cast_slice(&colors));

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("cc-map-encoder") });
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cc-map-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.offscreen_view, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None,
            });
            rp.set_bind_group(0, &self.camera_bg, &[]);

            // 1. Base map.
            rp.set_pipeline(&self.quad_pipeline);
            rp.set_bind_group(1, &self.base_bg, &[]);
            rp.set_vertex_buffer(0, self.quad_vb.slice(..));
            rp.draw(0..6, 0..1);

            // 2. Owned county fills, all 3,140 cells in one indexed draw.
            rp.set_pipeline(&self.fill_pipeline);
            rp.set_bind_group(1, &self.fill_bg, &[]);
            rp.set_vertex_buffer(0, self.mesh_vb.slice(..));
            rp.set_index_buffer(self.mesh_ib.slice(..), wgpu::IndexFormat::Uint32);
            rp.draw_indexed(0..self.mesh_index_count, 0, 0..1);

            // 3. County + state lines over everything.
            rp.set_pipeline(&self.quad_pipeline);
            rp.set_bind_group(1, &self.overlay_bg, &[]);
            rp.set_vertex_buffer(0, self.quad_vb.slice(..));
            rp.draw(0..6, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
    }
}
