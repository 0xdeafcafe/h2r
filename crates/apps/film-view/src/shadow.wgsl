// How far each thing is from a lamp, or how high over the floor.

struct See {
    see: mat4x4<f32>,
    eye: vec4<f32>, // w: 1 to keep the height in place of the distance
}

@group(0) @binding(0) var<uniform> see: See;

struct Held {
    @builtin(position) at: vec4<f32>,
    @location(0) place: vec3<f32>,
}

@vertex
fn vs(@location(0) place: vec3<f32>) -> Held {
    var out: Held;
    out.at = see.see * vec4<f32>(place, 1.0);
    out.place = place;
    return out;
}

@fragment
fn fs(held: Held) -> @location(0) vec4<f32> {
    let far = select(distance(held.place, see.eye.xyz), held.place.z, see.eye.w > 0.5);
    return vec4<f32>(far, 0.0, 0.0, 1.0);
}

// The picked thing, for the outline round it.
@fragment
fn fs_mask(held: Held) -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}
