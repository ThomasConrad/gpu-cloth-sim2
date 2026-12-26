// Cloth, sphere and ground, all generated from storage and uniform buffers.

struct Camera {
    view_proj: mat4x4<f32>,
}

// Prefix of `Params` in sim.wgsl.
struct Params {
    gravity: vec4<f32>,
    wind: vec4<f32>,
    sphere: vec4<f32>,
    dt: f32,
    damping: f32,
    ground: f32,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> params: Params;
@group(0) @binding(2) var<storage, read> pos: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> normals: array<vec4<f32>>;

const PI = 3.14159265;
const SPHERE_SLICES = 32u;
const SPHERE_STACKS = 16u;

struct Vertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
}

fn vertex(world: vec3<f32>, normal: vec3<f32>, color: vec3<f32>) -> Vertex {
    return Vertex(camera.view_proj * vec4(world, 1.0), normal, color);
}

@vertex
fn cloth_vertex(@builtin(vertex_index) i: u32) -> Vertex {
    return vertex(pos[i].xyz, normals[i].xyz, vec3(0.8, 0.25, 0.2));
}

fn corner(i: u32) -> vec2<u32> {
    var corners = array<vec2<u32>, 6>(
        vec2(0u, 0u), vec2(0u, 1u), vec2(1u, 0u),
        vec2(1u, 0u), vec2(0u, 1u), vec2(1u, 1u),
    );
    return corners[i % 6u];
}

@vertex
fn sphere_vertex(@builtin(vertex_index) i: u32) -> Vertex {
    let quad = i / 6u;
    let c = vec2(quad % SPHERE_SLICES, quad / SPHERE_SLICES) + corner(i);
    let theta = f32(c.x) / f32(SPHERE_SLICES) * 2.0 * PI;
    let phi = f32(c.y) / f32(SPHERE_STACKS) * PI;
    let n = vec3(sin(phi) * cos(theta), cos(phi), sin(phi) * sin(theta));
    // Drawn slightly small so resting cloth does not z-fight with it.
    let world = params.sphere.xyz + n * params.sphere.w * 0.97;
    return vertex(world, n, vec3(0.3, 0.45, 0.6));
}

@vertex
fn ground_vertex(@builtin(vertex_index) i: u32) -> Vertex {
    let p = (vec2<f32>(corner(i)) - 0.5) * 8.0;
    return vertex(vec3(p.x, params.ground - 0.005, p.y), vec3(0.0, 1.0, 0.0), vec3(0.35));
}

@fragment
fn shade(v: Vertex) -> @location(0) vec4<f32> {
    // Two-sided Lambert.
    let light = normalize(vec3(0.4, 1.0, 0.6));
    let diffuse = abs(dot(normalize(v.normal), light));
    return vec4(v.color * (0.25 + 0.75 * diffuse), 1.0);
}
