# Project Status & Current State

## Current Phase: Core simulator working (updated 2026-12-26)

The code was rebuilt from the specs: the sources that issues #2-#4 describe as
complete were never pushed to this repository.

### Done
- Buffers, XPBD compute pipeline, vertex-pulling renderer, window and camera (tasks 001-004)
- Bending constraints, wind drag, GPU normals (tasks 005-007)
- Substeps, ground and sphere collision (parts of tasks 008, 010)
- Unit, GPU physics and offscreen render tests; frame benchmark (parts of tasks 017, 019)

### Open
- Mouse vertex manipulation and parameter controls (tasks 012, 013)
- SDF colliders, self-collision, debug views (tasks 009-011)
- Scene management, scalability, documentation (tasks 014, 016, 018)
- Performance and cross-platform validation on real GPUs (tasks 015, 020):
  so far only run on llvmpipe (software Vulkan, Linux)
