//! Ships layer renderer: one instanced draw for all route segments, one for all ships.

use crate::layers::ships::Ship;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;

/// Ships per row of the "sailed distance" texture.
const SAILED_ROW: u32 = 1024;
const SHIP_SIZE_PT: f32 = 7.0;
const SELECTED_SIZE_PT: f32 = 10.0;
/// Above this many route segments, identical routes are drawn once (without per-ship
/// sailed/remaining split); the selected ship's route is always drawn on its own.
const MAX_PER_SHIP_SEGMENTS: usize = 100_000;
/// `ship` value of a shared (deduplicated) segment: no sailed part.
const SHARED_SEGMENT: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerUniform {
    view_proj: [[f32; 4]; 4],
    morph: [f32; 4],
    viewport: [f32; 4],
    selection: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShipInstance {
    lonlat: [f32; 2],
    heading: f32,
    size: f32,
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SegmentInstance {
    a: [f32; 2],
    b: [f32; 2],
    dist: [f32; 2],
    ship: u32,
}

pub struct ShipsFrame<'a> {
    pub ships: &'a [Ship],
    pub routes_version: u64,
    pub view_proj: Mat4,
    pub center: crate::geo::LatLon,
    pub morph: f32,
    pub altitude: f32,
    pub viewport: [f32; 2],
    pub pixels_per_point: f32,
    /// Index into `ships`.
    pub selected: Option<usize>,
    pub show_all_routes: bool,
}

pub struct ShipsRenderer {
    ship_pipeline: wgpu::RenderPipeline,
    route_pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    sailed_tex: wgpu::Texture,
    ship_buf: wgpu::Buffer,
    ship_count: u32,
    seg_buf: wgpu::Buffer,
    seg_count: u32,
    /// (routes version, selected index) the segment buffer was built for.
    routes_key: Option<(u64, Option<usize>)>,
}

impl ShipsRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ships"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("projection.wgsl"), include_str!("ships.wgsl")).into(),
            ),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ships uniform"),
            size: std::mem::size_of::<LayerUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ships bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let sailed_tex = create_sailed_texture(device, 1);
        let bind_group = create_bind_group(device, &bind_group_layout, &uniform, &sailed_tex);

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ships layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let target = [Some(wgpu::ColorTargetState {
            format: color_format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        // The pass has a depth attachment, so pipelines must declare it; layers don't use it.
        let depth = wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        };
        let make = |label: &str,
                    vs: &str,
                    fs: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState::default(), // no culling: quads flip freely
                depth_stencil: Some(depth.clone()),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &target,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let ship_pipeline = make(
            "ships pipeline",
            "vs_ship",
            "fs_color",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<ShipInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x2, 1 => Float32, 2 => Float32, 3 => Unorm8x4
                ],
            })],
        );
        let route_pipeline = make(
            "routes pipeline",
            "vs_route",
            "fs_route",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SegmentInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Uint32
                ],
            })],
        );

        let empty = |label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            ship_pipeline,
            route_pipeline,
            bind_group_layout,
            bind_group,
            uniform,
            sailed_tex,
            ship_buf: empty("ship instances"),
            ship_count: 0,
            seg_buf: empty("route segments"),
            seg_count: 0,
            routes_key: None,
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &ShipsFrame) {
        let n = f.ships.len();

        // --- Route segments: rebuilt only when routes (or, with many ships, the selection) change.
        let total: usize = f.ships.iter().map(|s| s.route.len().saturating_sub(1)).sum();
        let shared = total > MAX_PER_SHIP_SEGMENTS;
        let key = (f.routes_version, if shared { f.selected } else { None });
        if self.routes_key != Some(key) {
            self.routes_key = Some(key);
            let mut segs = Vec::new();
            if shared {
                // Draw each distinct route once; many ships share the same lane.
                let mut seen = std::collections::HashSet::new();
                for s in f.ships {
                    let (Some(a), Some(b)) = (s.route.first(), s.route.last()) else { continue };
                    let q = |x: f32| (x * 100.0).round() as i32;
                    if seen.insert((q(a.lat), q(a.lon), q(b.lat), q(b.lon), s.route.len())) {
                        push_segments(&mut segs, s, SHARED_SEGMENT);
                    }
                }
                if let Some(i) = f.selected {
                    push_segments(&mut segs, &f.ships[i], i as u32);
                }
            } else {
                for (i, s) in f.ships.iter().enumerate() {
                    push_segments(&mut segs, s, i as u32);
                }
            }
            write_growing(device, queue, &mut self.seg_buf, "route segments", bytemuck::cast_slice(&segs));
            self.seg_count = segs.len() as u32;
        }

        // --- Sailed distance per ship (lets the shader split sailed / remaining route).
        let rows = (n as u32).div_ceil(SAILED_ROW).max(1);
        if self.sailed_tex.height() != rows {
            self.sailed_tex = create_sailed_texture(device, rows);
            self.bind_group =
                create_bind_group(device, &self.bind_group_layout, &self.uniform, &self.sailed_tex);
        }
        let mut sailed = vec![0f32; (rows * SAILED_ROW) as usize];
        for (i, s) in f.ships.iter().enumerate() {
            sailed[i] = s.sailed_nm();
        }
        queue.write_texture(
            self.sailed_tex.as_image_copy(),
            bytemuck::cast_slice(&sailed),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SAILED_ROW * 4),
                rows_per_image: Some(rows),
            },
            self.sailed_tex.size(),
        );

        // --- Ship instances (positions change every frame).
        let ships: Vec<ShipInstance> = f
            .ships
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let selected = f.selected == Some(i);
                let [r, g, b] = if selected { [255, 230, 90] } else { s.kind.color() };
                ShipInstance {
                    lonlat: [s.position.lon.to_radians(), s.position.lat.to_radians()],
                    heading: s.heading_deg.to_radians(),
                    size: if selected { SELECTED_SIZE_PT } else { SHIP_SIZE_PT },
                    color: [r, g, b, 255],
                }
            })
            .collect();
        write_growing(device, queue, &mut self.ship_buf, "ship instances", bytemuck::cast_slice(&ships));
        self.ship_count = ships.len() as u32;

        // Heading probe: a short step along the course, small relative to the view.
        let probe = (f.altitude * 0.05).clamp(1e-5, 0.01);
        let u = LayerUniform {
            view_proj: f.view_proj.to_cols_array_2d(),
            morph: [
                f.center.lon.to_radians(),
                f.center.lat.to_radians(),
                f.morph,
                f.altitude,
            ],
            viewport: [f.viewport[0], f.viewport[1], f.pixels_per_point, probe],
            selection: [
                f.selected.map(|i| i as f32).unwrap_or(-1.0),
                if f.show_all_routes { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.bind_group, &[]);
        if self.seg_count > 0 {
            pass.set_pipeline(&self.route_pipeline);
            pass.set_vertex_buffer(0, self.seg_buf.slice(..));
            pass.draw(0..6, 0..self.seg_count);
        }
        if self.ship_count > 0 {
            pass.set_pipeline(&self.ship_pipeline);
            pass.set_vertex_buffer(0, self.ship_buf.slice(..));
            pass.draw(0..12, 0..self.ship_count);
        }
    }
}

fn push_segments(segs: &mut Vec<SegmentInstance>, s: &Ship, ship: u32) {
    let cum = s.cumulative_nm();
    for k in 1..s.route.len() {
        let (a, b) = (s.route[k - 1], s.route[k]);
        segs.push(SegmentInstance {
            a: [a.lon.to_radians(), a.lat.to_radians()],
            b: [b.lon.to_radians(), b.lat.to_radians()],
            dist: [cum[k - 1], cum[k]],
            ship,
        });
    }
}

fn create_sailed_texture(device: &wgpu::Device, rows: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sailed distance"),
        size: wgpu::Extent3d {
            width: SAILED_ROW,
            height: rows,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    tex: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ships bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

/// Write `data` into `buf`, reallocating (with headroom) when it doesn't fit.
fn write_growing(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buf: &mut wgpu::Buffer,
    label: &str,
    data: &[u8],
) {
    if data.is_empty() {
        return;
    }
    if (data.len() as u64) > buf.size() {
        *buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (data.len() as u64 * 3 / 2).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
    }
    // write_buffer needs a size multiple of 4: all our instance structs are.
    queue.write_buffer(buf, 0, data);
}
