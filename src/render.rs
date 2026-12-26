//! Draws a [`Simulation`] straight from its GPU buffers.

use crate::{gpu::Gpu, sim::Simulation};
use glam::{
    camera::rh::{proj::directx, view::look_at_mat4},
    Mat4, Vec3,
};
use wgpu::util::DeviceExt;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SPHERE_VERTICES: u32 = 32 * 16 * 6;
const TARGET: Vec3 = Vec3::new(0.0, 0.9, 0.0);

/// Orbit camera around the scene.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.7,
            pitch: 0.3,
            distance: 4.5,
        }
    }
}

impl Camera {
    /// Rotates by the given angles, stopping short of the poles.
    pub fn orbit(&mut self, yaw: f32, pitch: f32) {
        self.yaw += yaw;
        self.pitch = (self.pitch + pitch).clamp(-1.5, 1.5);
    }

    /// Scales the distance to the target, within fixed limits.
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(1.0, 20.0);
    }

    /// Combined view and projection matrix.
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let eye =
            TARGET + Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw) * self.distance;
        directx::perspective(0.8, aspect, 0.1, 100.0) * look_at_mat4(eye, TARGET, Vec3::Y)
    }
}

/// Render pipelines for the cloth, the sphere and the ground.
pub struct Renderer {
    camera: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    cloth: wgpu::RenderPipeline,
    sphere: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    depth: Option<wgpu::Texture>,
}

impl Renderer {
    pub fn new(gpu: &Gpu, sim: &Simulation, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: bytemuck::bytes_of(&Mat4::IDENTITY),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let uniform = wgpu::BufferBindingType::Uniform;
        let ro = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, uniform),
                entry(1, uniform),
                entry(2, ro),
                entry(3, ro),
            ],
        });
        let bind_group = gpu.bind_group(
            &layout,
            &[&camera, &sim.params_buffer, &sim.positions, &sim.normals],
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::include_wgsl!("render.wgsl"));
        let pipeline = |vertex| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("shade"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        Self {
            cloth: pipeline("cloth_vertex"),
            sphere: pipeline("sphere_vertex"),
            ground: pipeline("ground_vertex"),
            camera,
            bind_group,
            depth: None,
        }
    }

    /// Renders one frame into `target`.
    pub fn draw(&mut self, gpu: &Gpu, sim: &Simulation, camera: &Camera, target: &wgpu::Texture) {
        let size = target.size();
        let view_proj = camera.view_proj(size.width as f32 / size.height as f32);
        gpu.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(&view_proj));

        if self.depth.as_ref().is_none_or(|d| d.size() != size) {
            self.depth = Some(gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("depth"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }));
        }
        let color_view = target.create_view(&Default::default());
        let depth_view = self
            .depth
            .as_ref()
            .map(|d| d.create_view(&Default::default()));

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: depth_view.as_ref().map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.ground);
            pass.draw(0..6, 0..1);
            if sim.params.sphere[3] > 0.0 {
                pass.set_pipeline(&self.sphere);
                pass.draw(0..SPHERE_VERTICES, 0..1);
            }
            pass.set_pipeline(&self.cloth);
            pass.set_index_buffer(sim.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..sim.index_count, 0, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_looks_at_the_target() {
        let clip = Camera::default().view_proj(1.5).project_point3(TARGET);
        assert!(
            clip.x.abs() < 1e-5 && clip.y.abs() < 1e-5,
            "target at {clip}"
        );
        assert!(clip.z > 0.0 && clip.z < 1.0, "target depth {}", clip.z);
    }

    #[test]
    fn camera_limits_pitch_and_distance() {
        let mut camera = Camera::default();
        camera.orbit(0.0, 100.0);
        camera.zoom(1000.0);
        assert_eq!((camera.pitch, camera.distance), (1.5, 20.0));
        camera.orbit(0.0, -100.0);
        camera.zoom(0.0);
        assert_eq!((camera.pitch, camera.distance), (-1.5, 1.0));
    }
}
