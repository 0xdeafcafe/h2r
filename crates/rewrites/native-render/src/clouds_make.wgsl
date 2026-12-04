// Clouds (docs/rewrites/native-render/post/clouds.md, "The noise"): the
// compute passes that make the three noise textures once. Appended to
// `clouds_noise.wgsl`. Each entry point writes one texture, a texel an
// invocation, at the texel's centre.

@group(0) @binding(0) var shape_out: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(1) var detail_out: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(2) var weather_out: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(4, 4, 4)
fn cs_shape(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(shape_out);
    if any(id >= n) {
        return;
    }
    textureStore(shape_out, id, shape_texel((vec3f(id) + 0.5) / vec3f(n)));
}

@compute @workgroup_size(4, 4, 4)
fn cs_detail(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(detail_out);
    if any(id >= n) {
        return;
    }
    textureStore(detail_out, id, detail_texel((vec3f(id) + 0.5) / vec3f(n)));
}

@compute @workgroup_size(8, 8, 1)
fn cs_weather(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(weather_out);
    if any(id.xy >= n) {
        return;
    }
    textureStore(weather_out, id.xy, weather_texel((vec2f(id.xy) + 0.5) / vec2f(n)));
}
