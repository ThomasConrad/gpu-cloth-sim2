//! GPU cloth solver.

use crate::{cloth::Cloth, gpu::Gpu};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

/// Runtime-tunable parameters, laid out as `Params` in `sim.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Params {
    pub gravity: [f32; 4],
    /// `xyz` wind velocity, `w` drag coefficient.
    pub wind: [f32; 4],
    /// `xyz` centre, `w` radius; radius 0 disables the sphere.
    pub sphere: [f32; 4],
    /// Substep length; overwritten by [`Simulation::step`].
    pub dt: f32,
    pub damping: f32,
    /// Height of the ground plane.
    pub ground: f32,
    /// Fraction of tangential motion removed on contact.
    pub friction: f32,
    width: u32,
    height: u32,
    _pad: [u32; 2],
}

impl Default for Params {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0, 0.0],
            wind: [0.0, 0.0, 0.0, 2.0],
            sphere: [0.0, 0.7, 0.2, 0.5],
            dt: 0.0,
            damping: 0.3,
            ground: 0.0,
            friction: 0.2,
            width: 0,
            height: 0,
            _pad: [0; 2],
        }
    }
}

const WORKGROUP_SIZE: u32 = 64;

/// Owns the particle buffers and compute pipelines for one cloth.
pub struct Simulation {
    pub params: Params,
    pub substeps: u32,
    pub(crate) params_buffer: wgpu::Buffer,
    pub(crate) positions: wgpu::Buffer,
    pub(crate) normals: wgpu::Buffer,
    pub(crate) indices: wgpu::Buffer,
    pub(crate) index_count: u32,
    predicted: wgpu::Buffer,
    velocities: wgpu::Buffer,
    initial: Vec<[f32; 4]>,
    state: wgpu::BindGroup,
    colors: Vec<(wgpu::BindGroup, u32)>,
    predict: wgpu::ComputePipeline,
    solve: wgpu::ComputePipeline,
    finalize: wgpu::ComputePipeline,
    update_normals: wgpu::ComputePipeline,
}

impl Simulation {
    pub fn new(gpu: &Gpu, cloth: &Cloth) -> Self {
        let device = &gpu.device;
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        use wgpu::BufferUsages as U;
        let storage = U::STORAGE | U::COPY_DST;
        let zeros = vec![[0.0f32; 4]; cloth.positions.len()];
        let zeros: &[u8] = bytemuck::cast_slice(&zeros);
        let initial = bytemuck::cast_slice(&cloth.positions);

        let params = Params {
            width: cloth.width,
            height: cloth.height,
            ..Params::default()
        };
        let params_buffer = buffer(
            "params",
            bytemuck::bytes_of(&params),
            U::UNIFORM | U::COPY_DST,
        );
        let positions = buffer("positions", initial, storage | U::COPY_SRC);
        let predicted = buffer("predicted", initial, storage);
        let velocities = buffer("velocities", zeros, storage);
        let normals = buffer("normals", zeros, storage);
        let indices = buffer("indices", bytemuck::cast_slice(&cloth.indices), U::INDEX);

        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let rw = wgpu::BufferBindingType::Storage { read_only: false };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries,
            })
        };
        let state_layout = layout(&[
            entry(0, wgpu::BufferBindingType::Uniform),
            entry(1, rw),
            entry(2, rw),
            entry(3, rw),
            entry(4, rw),
        ]);
        let color_layout = layout(&[entry(
            0,
            wgpu::BufferBindingType::Storage { read_only: true },
        )]);

        let state = gpu.bind_group(
            &state_layout,
            &[
                &params_buffer,
                &positions,
                &predicted,
                &velocities,
                &normals,
            ],
        );
        let colors = cloth
            .colors
            .iter()
            .map(|color| {
                let data = buffer("constraints", bytemuck::cast_slice(color), U::STORAGE);
                (gpu.bind_group(&color_layout, &[&data]), color.len() as u32)
            })
            .collect();

        let module = device.create_shader_module(wgpu::include_wgsl!("sim.wgsl"));
        let pipeline = |entry_point, layouts: &[Option<&wgpu::BindGroupLayout>]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let state_only = [Some(&state_layout)];

        Self {
            predict: pipeline("predict", &state_only),
            solve: pipeline("solve", &[Some(&state_layout), Some(&color_layout)]),
            finalize: pipeline("finalize", &state_only),
            update_normals: pipeline("update_normals", &state_only),
            params,
            // Finer grids need more substeps to stay equally stiff.
            substeps: (cloth.width.max(cloth.height) / 2).max(20),
            params_buffer,
            positions,
            normals,
            indices,
            index_count: cloth.indices.len() as u32,
            predicted,
            velocities,
            initial: cloth.positions.clone(),
            state,
            colors,
        }
    }

    /// Advances the cloth by `frame_dt` seconds using `substeps` substeps.
    pub fn step(&mut self, gpu: &Gpu, frame_dt: f32) {
        self.params.dt = frame_dt / self.substeps as f32;
        gpu.queue
            .write_buffer(&self.params_buffer, 0, bytemuck::bytes_of(&self.params));

        let particles = (self.initial.len() as u32).div_ceil(WORKGROUP_SIZE);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &self.state, &[]);
            for _ in 0..self.substeps {
                pass.set_pipeline(&self.predict);
                pass.dispatch_workgroups(particles, 1, 1);
                pass.set_pipeline(&self.solve);
                for (constraints, count) in &self.colors {
                    pass.set_bind_group(1, constraints, &[]);
                    pass.dispatch_workgroups(count.div_ceil(WORKGROUP_SIZE), 1, 1);
                }
                pass.set_pipeline(&self.finalize);
                pass.dispatch_workgroups(particles, 1, 1);
            }
            pass.set_pipeline(&self.update_normals);
            pass.dispatch_workgroups(particles, 1, 1);
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// Returns the cloth to its initial, motionless state.
    pub fn reset(&self, gpu: &Gpu) {
        let initial = bytemuck::cast_slice(&self.initial);
        let zeros = vec![0u8; initial.len()];
        gpu.queue.write_buffer(&self.positions, 0, initial);
        gpu.queue.write_buffer(&self.predicted, 0, initial);
        gpu.queue.write_buffer(&self.velocities, 0, &zeros);
        gpu.queue.write_buffer(&self.normals, 0, &zeros);
    }

    /// Blocking readback of particle positions, for tests and benchmarks.
    pub fn read_positions(&self, gpu: &Gpu) -> Vec<[f32; 4]> {
        let size = self.positions.size();
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.positions, 0, &staging, 0, size);
        gpu.queue.submit([encoder.finish()]);
        gpu.read_buffer(&staging, |bytes| bytemuck::cast_slice(bytes).to_vec())
    }
}
