//! Globe/map renderer: lat/lon grid mesh morphed between sphere and Web Mercator,
//! textured with the equirectangular land texture.

use crate::data::land::LandTexture;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::f32::consts::PI;
use wgpu::util::DeviceExt;

/// Mesh resolution (segments in longitude / latitude).
const LON_SEGMENTS: u32 = 128;
const LAT_SEGMENTS: u32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    sun: [f32; 4],
    params: [f32; 4],
    morph: [f32; 4],
    overlay: [f32; 4],
}

pub struct GlobeFrame {
    pub view_proj: Mat4,
    pub sun_dir: Vec3,
    pub lighting: bool,
    pub grid: bool,
    pub grid_spacing_deg: f32,
    /// Camera center (the origin of the local frame).
    pub center: crate::geo::LatLon,
    /// Globe → map blend, 0..1.
    pub morph: f32,
    /// Wave height overlay opacity (0 = off).
    pub waves_opacity: f32,
    /// Temperature anomaly overlay opacity (0 = off).
    pub climate_opacity: f32,
}

pub struct GlobeRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    globals_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    encode_gamma: bool,
    wave_tex: wgpu::Texture,
    climate_tex: wgpu::Texture,
}

/// Climate overlay: 2° cells, anomaly range mapped to 0..1.
const CLIMATE_W: u32 = 180;
const CLIMATE_H: u32 = 90;
const CLIMATE_RANGE_C: f32 = 6.0; // -6..+6 °C

/// Wave overlay texture size (0.5° grid) and the height that maps to 1.0.
const WAVE_W: u32 = 720;
const WAVE_H: u32 = 361;
const WAVE_MAX_M: f32 = 15.0;

impl GlobeRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        land: &LandTexture,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("globe"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("projection.wgsl"), include_str!("globe.wgsl")).into()),
        });

        // --- Mesh: vertices are (longitude relative to the camera center, latitude) in radians,
        // so the seam (duplicated column) is always opposite the center.
        let mut vertices: Vec<[f32; 2]> =
            Vec::with_capacity(((LON_SEGMENTS + 1) * (LAT_SEGMENTS + 1)) as usize);
        for j in 0..=LAT_SEGMENTS {
            let lat = -PI / 2.0 + PI * j as f32 / LAT_SEGMENTS as f32;
            for i in 0..=LON_SEGMENTS {
                let lon = -PI + 2.0 * PI * i as f32 / LON_SEGMENTS as f32;
                vertices.push([lon, lat]);
            }
        }
        let row = LON_SEGMENTS + 1;
        let mut indices: Vec<u32> = Vec::with_capacity((LON_SEGMENTS * LAT_SEGMENTS * 6) as usize);
        for j in 0..LAT_SEGMENTS {
            for i in 0..LON_SEGMENTS {
                let a = j * row + i;
                let b = a + 1;
                let c = a + row + 1;
                let d = a + row;
                // Counter-clockwise when seen from outside the sphere.
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("globe vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("globe indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        // --- Land texture with CPU-generated mip chain.
        let mips = build_mips(land);
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("land coverage"),
                size: wgpu::Extent3d {
                    width: land.width,
                    height: land.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: mips.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &mips.concat(),
        );
        let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("land sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        // Wave overlay: R = height / WAVE_MAX_M, G = valid (ocean) mask. Starts empty.
        let wave_tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("wave height"),
                size: wgpu::Extent3d {
                    width: WAVE_W,
                    height: WAVE_H,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &vec![0u8; (WAVE_W * WAVE_H * 2) as usize],
        );
        let wave_view = wave_tex.create_view(&wgpu::TextureViewDescriptor::default());
        // Climate overlay: R = (anomaly + range) / (2 range), G = valid mask. Starts empty.
        let climate_tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("temperature anomaly"),
                size: wgpu::Extent3d {
                    width: CLIMATE_W,
                    height: CLIMATE_H,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &vec![0u8; (CLIMATE_W * CLIMATE_H * 2) as usize],
        );
        let climate_view = climate_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globe globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globe bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globe bg"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&wave_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&climate_view),
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("globe layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("globe pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            globals_buffer,
            bind_group,
            encode_gamma: !color_format.is_srgb(),
            wave_tex,
            climate_tex,
        }
    }

    /// Upload a temperature anomaly grid: 90 rows (lat 89..-89) × 180 cols (lon -179..179), °C.
    pub fn set_climate(&self, queue: &wgpu::Queue, values: &[f32]) {
        if values.len() != (CLIMATE_W * CLIMATE_H) as usize {
            log::warn!("climate grid has unexpected size {}", values.len());
            return;
        }
        let mut data = Vec::with_capacity(values.len() * 2);
        for &a in values {
            if a.is_finite() {
                let x = ((a + CLIMATE_RANGE_C) / (2.0 * CLIMATE_RANGE_C)).clamp(0.0, 1.0);
                data.push((x * 255.0).round() as u8);
                data.push(255);
            } else {
                data.extend_from_slice(&[0, 0]);
            }
        }
        queue.write_texture(
            self.climate_tex.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(CLIMATE_W * 2),
                rows_per_image: Some(CLIMATE_H),
            },
            self.climate_tex.size(),
        );
    }

    /// Upload a wave-height grid (must be WAVE_W × WAVE_H; NaN = land).
    pub fn set_waves(&self, queue: &wgpu::Queue, height: &crate::data::grid::ScalarGrid) {
        if height.width != WAVE_W as usize || height.height != WAVE_H as usize {
            log::warn!("wave grid has unexpected size {}x{}", height.width, height.height);
            return;
        }
        let mut data = Vec::with_capacity(height.values.len() * 2);
        for &h in &height.values {
            if h.is_finite() {
                data.push(((h / WAVE_MAX_M).clamp(0.0, 1.0) * 255.0).round() as u8);
                data.push(255);
            } else {
                data.extend_from_slice(&[0, 0]);
            }
        }
        queue.write_texture(
            self.wave_tex.as_image_copy(),
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WAVE_W * 2),
                rows_per_image: Some(WAVE_H),
            },
            self.wave_tex.size(),
        );
    }

    pub fn prepare(&self, queue: &wgpu::Queue, frame: &GlobeFrame) {
        let g = Globals {
            view_proj: frame.view_proj.to_cols_array_2d(),
            sun: [
                frame.sun_dir.x,
                frame.sun_dir.y,
                frame.sun_dir.z,
                if frame.lighting { 1.0 } else { 0.0 },
            ],
            params: [
                if frame.grid { 1.0 } else { 0.0 },
                frame.grid_spacing_deg,
                if self.encode_gamma { 1.0 } else { 0.0 },
                0.0,
            ],
            morph: [
                frame.center.lon.to_radians(),
                frame.center.lat.to_radians(),
                frame.morph,
                0.0,
            ],
            overlay: [frame.waves_opacity, WAVE_MAX_M, frame.climate_opacity, CLIMATE_RANGE_C],
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&g));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

/// Box-filter mip chain (level 0 first) of the single-channel coverage mask.
fn build_mips(land: &LandTexture) -> Vec<Vec<u8>> {
    let mut levels = vec![land.coverage.clone()];
    let (mut w, mut h) = (land.width as usize, land.height as usize);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let src = levels.last().unwrap();
        let mut dst = vec![0u8; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    sum += src[sy * w + sx] as u32;
                }
                dst[y * nw + x] = ((sum + 2) / 4) as u8;
            }
        }
        levels.push(dst);
        w = nw;
        h = nh;
    }
    levels
}
