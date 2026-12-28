// The sky's painted clouds alone (docs/engine/native-render/post/clouds.md,
// "In the painting's place"), one face of the clouds' paint cube a dispatch.
// The sky is drawn twice, whole and without the painted clouds the layer
// stands in for; this takes the clouds out from between the two:
//
//   whole  the painted sky as Retail draws it; its alpha is the share of the
//          picture there that is painted cloud: the clouds' own cover, less
//          what the sky's later parts hide of it
//   bare   the same sky with those clouds left out
//   cloud  what the clouds add there, premultiplied, and their cover, so
//          that `bare * (1 - cover) + cloud` is the painted sky again
//
// `clouds::light::painted_alone` holds the same on the CPU, under test.

@group(0) @binding(0) var whole: texture_2d<f32>;
@group(0) @binding(1) var bare: texture_2d<f32>;
@group(0) @binding(2) var cloud: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn cs_paint(@builtin(global_invocation_id) id: vec3u) {
    let sky = textureLoad(whole, id.xy, 0);
    let behind = textureLoad(bare, id.xy, 0).rgb;
    textureStore(cloud, id.xy, vec4f(max(sky.rgb - behind * (1.0 - sky.a), vec3f(0.0)), sky.a));
}
