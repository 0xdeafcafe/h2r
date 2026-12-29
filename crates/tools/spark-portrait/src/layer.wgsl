// The page as it was last drawn, and him over it.
struct Put {
    rect: vec4<f32>,   // left, top, right, bottom in the target's pixels
    size: vec4<f32>,   // the target's pixels; z how much of him shows, w 1 where the target takes linear light
};
@group(0) @binding(0) var<uniform> put: Put;
@group(0) @binding(1) var picture: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let at = mix(put.rect.xy, put.rect.zw, vec2<f32>(f32(i & 1u), f32(i >> 1u))) / put.size.xy;
    return vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
}

@fragment
fn page(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(picture, vec2<i32>(at.xy), 0);
}

// He lies on whole pixels: each is taken as it is.
@fragment
fn him(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(picture, vec2<i32>(at.xy - put.rect.xy), 0);
    return vec4<f32>(taken(c.rgb), c.a * put.size.z);
}

// sRGB as numbers, as the target takes it.
fn taken(c: vec3<f32>) -> vec3<f32> {
    let light = select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
    return select(c, light, put.size.w > 0.5);
}

struct Ring {
    @builtin(position) at: vec4<f32>,
    @location(0) ink: vec4<f32>,
};

@vertex
fn ring_corner(@location(0) at: vec2<f32>, @location(1) ink: vec4<f32>) -> Ring {
    let p = at / put.size.xy;
    return Ring(vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0), ink);
}

@fragment
fn ring(r: Ring) -> @location(0) vec4<f32> {
    return vec4<f32>(taken(r.ink.rgb), r.ink.a * put.size.z);
}
