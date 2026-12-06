// Clouds (docs/rewrites/native-render/post/clouds.md, "The noise"): the
// compute passes that make the three noise textures once, and the volumes'
// mip levels. Appended to `clouds_noise.wgsl`. Each `cs_` entry point but
// `cs_down` writes one texture's first level, a texel an invocation, at
// the texel's centre.

@group(0) @binding(0) var shape_out: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(1) var detail_out: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(2) var weather_out: texture_storage_2d<rgba8unorm, write>;
// `cs_down`: one mip level of a volume (`down_in`) to the next (`down_out`).
@group(0) @binding(3) var down_in: texture_3d<f32>;
@group(0) @binding(4) var down_out: texture_storage_3d<rgba8unorm, write>;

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

// A texel of the next mip level: the mean of the eight texels of the level
// above it, so the volume still tiles.
@compute @workgroup_size(4, 4, 4)
fn cs_down(@builtin(global_invocation_id) id: vec3u) {
    let n = textureDimensions(down_out);
    if any(id >= n) {
        return;
    }
    let base = vec3i(id * 2u);
    var sum = vec4f(0.0);
    for (var z = 0; z < 2; z++) {
        for (var y = 0; y < 2; y++) {
            for (var x = 0; x < 2; x++) {
                sum += textureLoad(down_in, base + vec3i(x, y, z), 0);
            }
        }
    }
    textureStore(down_out, id, sum * 0.125);
}
