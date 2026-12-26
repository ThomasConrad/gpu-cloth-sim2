// XPBD with small substeps: each substep runs predict, one Gauss-Seidel sweep
// over the constraint colours, then finalize. With a single sweep per substep
// the accumulated multiplier is always zero, so none is stored.

struct Params {
    gravity: vec4<f32>,
    wind: vec4<f32>,   // xyz velocity, w drag coefficient
    sphere: vec4<f32>, // xyz centre, w radius
    dt: f32,
    damping: f32,
    ground: f32,
    friction: f32,
    width: u32,
    height: u32,
}

struct Constraint {
    a: u32,
    b: u32,
    rest: f32,
    compliance: f32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> pos: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> predicted: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> vel: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> normals: array<vec4<f32>>;
@group(1) @binding(0) var<storage, read> constraints: array<Constraint>;

@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&pos) { return; }
    let p = pos[i];
    predicted[i] = p;
    if p.w == 0.0 { return; }
    var v = vel[i].xyz;
    let n = normals[i].xyz;
    // Aerodynamic drag acts along the surface normal.
    v += (params.gravity.xyz + params.wind.w * dot(params.wind.xyz - v, n) * n) * params.dt;
    v *= max(0.0, 1.0 - params.damping * params.dt);
    let next = vec4(p.xyz + v * params.dt, p.w);
    pos[i] = next;
    predicted[i] = next;
    vel[i] = vec4(v, 0.0);
}

@compute @workgroup_size(64)
fn solve(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&constraints) { return; }
    let c = constraints[id.x];
    let a = pos[c.a];
    let b = pos[c.b];
    let d = a.xyz - b.xyz;
    let len = length(d);
    let denom = a.w + b.w + c.compliance / (params.dt * params.dt);
    if len < 1e-7 || a.w + b.w == 0.0 { return; }
    let corr = (c.rest - len) / denom * d / len;
    pos[c.a] = vec4(a.xyz + a.w * corr, a.w);
    pos[c.b] = vec4(b.xyz - b.w * corr, b.w);
}

@compute @workgroup_size(64)
fn finalize(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&pos) { return; }
    let p = pos[i];
    if p.w == 0.0 {
        vel[i] = vec4(0.0);
        return;
    }
    var x = p.xyz;
    let guess = predicted[i].xyz;
    let v = vel[i].xyz;
    let old = guess - v * params.dt;

    let from_centre = x - params.sphere.xyz;
    let dist = length(from_centre);
    if dist < params.sphere.w && dist > 1e-7 {
        let n = from_centre / dist;
        x = params.sphere.xyz + n * params.sphere.w;
        let slide = x - old;
        x -= (slide - n * dot(slide, n)) * params.friction;
    }
    if x.y < params.ground {
        x.y = params.ground;
        let slide = x - old;
        x -= vec3(slide.x, 0.0, slide.z) * params.friction;
    }

    pos[i] = vec4(x, p.w);
    // Only the correction is divided by dt: recovering the whole velocity from
    // positions would amplify f32 rounding by 1/dt and slow free fall.
    vel[i] = vec4(v + (x - guess) / params.dt, 0.0);
}

@compute @workgroup_size(64)
fn update_normals(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&pos) { return; }
    let w = params.width;
    let col = i % w;
    let row = i / w;
    // Central differences, one-sided at the borders.
    let dx = pos[i + u32(col + 1u < w)].xyz - pos[i - u32(col > 0u)].xyz;
    let dz = pos[i + w * u32(row + 1u < params.height)].xyz - pos[i - w * u32(row > 0u)].xyz;
    let n = cross(dz, dx);
    normals[i] = vec4(n / max(length(n), 1e-7), 0.0);
}
