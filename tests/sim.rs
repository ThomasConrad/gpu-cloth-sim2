//! Physics and rendering checks on a real adapter (a software one will do).

use gpu_cloth_sim::{
    cloth::Cloth,
    gpu::Gpu,
    render::{Camera, Renderer},
    sim::Simulation,
};

const DT: f32 = 1.0 / 60.0;

fn gpu() -> Gpu {
    Gpu::headless().expect("no GPU adapter; on headless Linux install mesa-vulkan-drivers")
}

fn run(gpu: &Gpu, sim: &mut Simulation, frames: u32) -> Vec<[f32; 4]> {
    for _ in 0..frames {
        sim.step(gpu, DT);
    }
    let positions = sim.read_positions(gpu);
    assert!(
        positions.iter().flatten().all(|v| v.is_finite()),
        "non-finite position after {frames} frames"
    );
    positions
}

fn distance(a: [f32; 4], b: [f32; 4]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// Relative length errors of the rigid (zero-compliance) links, ascending.
fn stretch(cloth: &Cloth, positions: &[[f32; 4]]) -> Vec<f32> {
    let mut errors: Vec<f32> = cloth
        .colors
        .iter()
        .flatten()
        .filter(|c| c.compliance == 0.0)
        .map(|c| {
            let len = distance(positions[c.a as usize], positions[c.b as usize]);
            (len / c.rest - 1.0).abs()
        })
        .collect();
    errors.sort_by(f32::total_cmp);
    errors
}

#[test]
fn free_fall_matches_symplectic_euler() {
    let gpu = gpu();
    let cloth = Cloth::new(8, 8, 1.0, 10.0, &[]);
    let mut sim = Simulation::new(&gpu, &cloth);
    sim.params.damping = 0.0;
    sim.params.wind[3] = 0.0; // No air resistance.
    sim.params.sphere[3] = 0.0;
    let frames = 30;
    let positions = run(&gpu, &mut sim, frames);

    let n = (frames * sim.substeps) as f32;
    let h = DT / sim.substeps as f32;
    let drop = 9.81 * h * h * n * (n + 1.0) / 2.0;
    for (now, start) in positions.iter().zip(&cloth.positions) {
        let expected = [start[0], start[1] - drop, start[2], 1.0];
        assert!(distance(*now, expected) < 2e-3, "{now:?} != {expected:?}");
    }
}

#[test]
fn hanging_cloth_keeps_pins_and_length() {
    let gpu = gpu();
    let cloth = Cloth::hanging(32);
    let mut sim = Simulation::new(&gpu, &cloth);
    sim.params.sphere[3] = 0.0;
    sim.params.ground = -10.0;
    let positions = run(&gpu, &mut sim, 240);

    for pin in [0, 31] {
        assert_eq!(positions[pin], cloth.positions[pin], "pin {pin} moved");
    }
    let lowest = positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
    assert!(lowest < 0.5, "cloth did not fall: lowest point {lowest}");
    let max = *stretch(&cloth, &positions).last().expect("cloth has links");
    println!("max stretch {:.2}%", max * 100.0);
    assert!(max < 0.10, "cloth stretched {:.1}%", max * 100.0);
}

/// At the default resolution only the links beside the pins may give much.
#[test]
fn default_scene_stays_stiff() {
    let gpu = gpu();
    let cloth = Cloth::hanging(64);
    let mut sim = Simulation::new(&gpu, &cloth);
    sim.params.sphere[3] = 0.0;
    let errors = stretch(&cloth, &run(&gpu, &mut sim, 300));
    let p99 = errors[errors.len() * 99 / 100];
    let max = errors[errors.len() - 1];
    println!("p99 stretch {:.2}%, max {:.2}%", p99 * 100.0, max * 100.0);
    assert!(p99 < 0.05, "99th percentile stretch {:.1}%", p99 * 100.0);
    assert!(max < 0.25, "worst link stretched {:.1}%", max * 100.0);
}

#[test]
fn cloth_stays_outside_ground_and_sphere() {
    let gpu = gpu();
    let cloth = Cloth::new(32, 32, 2.0, 1.6, &[]);
    let mut sim = Simulation::new(&gpu, &cloth);
    let [x, y, z, radius] = sim.params.sphere;
    for frame in 1..=180 {
        let positions = run(&gpu, &mut sim, 1);
        for p in &positions {
            assert!(
                p[1] >= sim.params.ground,
                "frame {frame}: below ground {p:?}"
            );
            let from_centre = distance(*p, [x, y, z, 0.0]);
            assert!(
                from_centre >= radius - 1e-4,
                "frame {frame}: inside sphere {p:?}"
            );
        }
    }
    let positions = sim.read_positions(&gpu);
    let draped = positions.iter().filter(|p| p[1] > y).count();
    assert!(draped > 0, "nothing came to rest on the sphere");
}

#[test]
fn wind_pushes_cloth_downwind() {
    let gpu = gpu();
    let mean_z = |wind_z: f32| {
        let mut sim = Simulation::new(&gpu, &Cloth::hanging(24));
        sim.params.sphere[3] = 0.0;
        sim.params.wind[2] = wind_z;
        let positions = run(&gpu, &mut sim, 120);
        positions.iter().map(|p| p[2]).sum::<f32>() / positions.len() as f32
    };
    let (against, calm, with) = (mean_z(-4.0), mean_z(0.0), mean_z(4.0));
    assert!(
        against < calm - 0.05 && with > calm + 0.05,
        "mean z: wind -4 {against}, calm {calm}, wind +4 {with}"
    );
}

#[test]
fn reset_restores_a_reproducible_start() {
    let gpu = gpu();
    let cloth = Cloth::hanging(16);
    let mut sim = Simulation::new(&gpu, &cloth);
    let first = run(&gpu, &mut sim, 60);
    sim.reset(&gpu);
    assert_eq!(sim.read_positions(&gpu), cloth.positions);
    assert_eq!(run(&gpu, &mut sim, 60), first);
}

#[test]
fn renderer_draws_cloth_over_the_scene() {
    let gpu = gpu();
    let mut sim = Simulation::new(&gpu, &Cloth::hanging(16));
    run(&gpu, &mut sim, 1);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&gpu, &sim, format);
    let size = 256;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    renderer.draw(&gpu, &sim, &Camera::default(), &target);

    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(size * size * 4),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size * 4),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    let pixels = gpu.read_buffer(&staging, |bytes| bytes.to_vec());

    // The cloth is the only red surface; the sphere is the only blue one.
    let red = pixels
        .chunks(4)
        .filter(|p| u16::from(p[0]) > 2 * u16::from(p[2]))
        .count();
    let blue = pixels
        .chunks(4)
        .filter(|p| p[2].saturating_sub(p[0]) > 20)
        .count();
    println!("red pixels {red}, blue pixels {blue}");
    assert!(red > 800, "cloth missing: {red} red pixels");
    assert!(blue > 200, "sphere missing: {blue} blue pixels");
}
