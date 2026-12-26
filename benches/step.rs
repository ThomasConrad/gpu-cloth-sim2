//! Wall-clock cost of one 60 Hz frame of simulation at several resolutions.

use gpu_cloth_sim::{cloth::Cloth, gpu::Gpu, sim::Simulation};
use std::time::Instant;

const FRAMES: u32 = 60;

fn main() {
    let gpu = Gpu::headless().expect("no GPU adapter");
    let info = gpu.adapter.get_info();
    println!("adapter: {} ({:?})", info.name, info.device_type);
    for side in [32, 64, 100, 128] {
        let mut sim = Simulation::new(&gpu, &Cloth::hanging(side));
        sim.step(&gpu, 1.0 / 60.0);
        sim.read_positions(&gpu); // Warm up before timing.
        let start = Instant::now();
        for _ in 0..FRAMES {
            sim.step(&gpu, 1.0 / 60.0);
        }
        sim.read_positions(&gpu); // Wait for the GPU to finish.
        let ms = start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES);
        println!("{:>6} particles: {ms:8.2} ms/frame", side * side);
    }
}
