# GPU Cloth Simulation

Real-time cloth in Rust: XPBD physics in wgpu compute shaders, rendered straight
from the same GPU buffers.

![A cloth sheet hanging from two corners beside a sphere](screenshot.png)

## Run

```sh
cargo run --release          # 64x64 particles
cargo run --release -- 100   # 100x100 particles (2 to 512)
```

| Input        | Action         |
|--------------|----------------|
| Left drag    | Orbit camera   |
| Scroll       | Zoom           |
| Space        | Pause          |
| W            | Toggle wind    |
| R            | Reset          |
| Esc          | Quit           |

## Test

```sh
cargo test
cargo bench   # milliseconds per simulated frame
```

The GPU tests need an adapter. On headless Linux a software one works:
`apt install mesa-vulkan-drivers`.

## How it works

Each 60 Hz frame is split into substeps. A substep predicts positions from
velocity, gravity and aerodynamic drag, sweeps the constraints once, then
resolves sphere and ground contacts and corrects velocities.

- **Constraints.** Structural, shear and bending distance constraints with XPBD
  compliance: `dx = -w_i C / (w_a + w_b + compliance / dt^2) * grad C`. With one
  sweep per substep the accumulated multiplier is zero, so it is not stored
  ([Macklin et al., Small Steps, 2019](https://doi.org/10.1145/3309486.3340247)).
- **Parallel solving.** Constraints are greedily coloured into 12 batches in
  which no particle appears twice, giving Gauss-Seidel convergence without
  atomics.
- **Precision.** Velocity is the predicted velocity plus `correction / dt`.
  Recovering it as `(x - x_prev) / dt` loses enough f32 precision at these step
  sizes to visibly slow a falling cloth.
- **Stiffness.** Substeps default to half the grid side (at least 20). Stretch
  concentrates beside the pinned corners.

| File              | Contents                                  |
|-------------------|-------------------------------------------|
| `src/cloth.rs`    | Grid, constraints, colouring              |
| `src/sim.rs`      | Compute pipelines and buffers             |
| `src/sim.wgsl`    | Physics kernels                           |
| `src/render.rs`   | Camera and render pipelines               |
| `src/render.wgsl` | Vertex pulling and shading                |
| `src/main.rs`     | Window, input, frame pacing               |

## Not implemented yet

Mouse pinning and dragging, runtime parameter UI, SDF colliders,
self-collision and GPU timestamp profiling.

## License

MIT, see [LICENSE](LICENSE).
