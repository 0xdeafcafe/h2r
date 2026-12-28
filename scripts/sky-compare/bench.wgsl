// What the comparison draws round the game's own cloud passes: the clear sky
// of a view, and the levels of the two cubes.
@group(0) @binding(0) var back: texture_2d<f32>;
@group(0) @binding(0) var from_level: texture_2d<f32>;
@group(0) @binding(1) var to_level: texture_storage_2d<rgba8unorm, write>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let v = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return vec4f(v[i], 1.0, 1.0);
}

@fragment
fn fs_back(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    return textureLoad(back, vec2i(pos.xy), 0);
}

@compute @workgroup_size(8, 8, 1)
fn cs_halve(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= textureDimensions(to_level)) {
        return;
    }
    let p = vec2i(id.xy) * 2;
    let sum = textureLoad(from_level, p, 0) + textureLoad(from_level, p + vec2i(1, 0), 0)
        + textureLoad(from_level, p + vec2i(0, 1), 0) + textureLoad(from_level, p + vec2i(1, 1), 0);
    textureStore(to_level, id.xy, sum * 0.25);
}
