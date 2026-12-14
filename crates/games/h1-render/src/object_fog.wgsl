// Only opaque model parts use these entries. World batches and transparent
// parts keep fs_main and the original view layout.
struct ObjectAir {
    atmosphere: SurfaceAtmosphere,
    eye: vec4f,
}

@group(0) @binding(1) var<uniform> object_air: ObjectAir;

struct OpaqueObjectV {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) world: vec3f,
    @location(2) extinction: vec3f,
    @location(3) inscatter: vec3f,
}

@vertex
fn vs_opaque_object(input: ObjectVertex) -> OpaqueObjectV {
    let v = h1_skin(input);
    let air = surface_scatter(object_air.atmosphere, v.world, object_air.eye.xyz);
    return OpaqueObjectV(v.position, v.uv, v.world, air.extinction, air.inscatter);
}

@fragment
fn fs_opaque_object(v: OpaqueObjectV) -> Out {
    let shaded = h1_shade(V(v.position, v.uv, vec2f(0.0), v.world));
    let rgb = surface_display(shaded.colour.rgb, v.extinction, v.inscatter);
    return Out(vec4f(rgb, shaded.colour.a), shaded.depth);
}
