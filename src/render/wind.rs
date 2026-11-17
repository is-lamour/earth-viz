//! Wind particle renderer: all trail segments in one instanced draw call.

use crate::layers::wind::particles::Segment;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WindUniform {
    view_proj: [[f32; 4]; 4],
    morph: [f32; 4],
    viewport: [f32; 4],
    style: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SegInstance {
    a: [f32; 2],
    b: [f32; 2],
    speed_alpha: [f32; 2],
}

pub struct WindFrame<'a> {
    pub segments: &'a [Segment],
    pub view_proj: Mat4,
    pub center: crate::geo::LatLon,
    pub morph: f32,
    pub altitude: f32,
    pub viewport: [f32; 2],
    pub pixels_per_point: f32,
    pub opacity: f32,
    /// Speed (m/s) per color stop: 5 for wind, ~0.25 for ocean currents.
    pub speed_per_stop: f32,
    /// Line width in points.
    pub width_pt: f32,
}

pub struct WindRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    instances: wgpu::Buffer,
    count: u32,
    scratch: Vec<SegInstance>,
}

impl WindRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wind"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("projection.wgsl"), include_str!("wind.wgsl")).into(),
            ),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wind uniform"),
            size: std::mem::size_of::<WindUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wind bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wind bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wind layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wind pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<SegInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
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
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wind segments"),
            size: 64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            bind_group,
            uniform,
            instances,
            count: 0,
            scratch: Vec::new(),
        }
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &WindFrame) {
        self.scratch.clear();
        self.scratch.extend(f.segments.iter().filter(|s| s.alpha > 0.01).map(|s| SegInstance {
            a: [s.a.lon.to_radians(), s.a.lat.to_radians()],
            b: [s.b.lon.to_radians(), s.b.lat.to_radians()],
            speed_alpha: [s.speed, s.alpha],
        }));
        self.count = self.scratch.len() as u32;
        if self.count > 0 {
            let bytes: &[u8] = bytemuck::cast_slice(&self.scratch);
            if bytes.len() as u64 > self.instances.size() {
                self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("wind segments"),
                    size: (bytes.len() as u64 * 3 / 2).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(&self.instances, 0, bytes);
        }
        let u = WindUniform {
            view_proj: f.view_proj.to_cols_array_2d(),
            morph: [
                f.center.lon.to_radians(),
                f.center.lat.to_radians(),
                f.morph,
                f.altitude,
            ],
            viewport: [f.viewport[0], f.viewport[1], f.pixels_per_point, f.opacity],
            style: [f.speed_per_stop, f.width_pt, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..self.count);
    }
}
