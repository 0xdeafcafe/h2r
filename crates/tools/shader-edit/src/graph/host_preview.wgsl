// The host a preview puts ahead of a shader: a plain camera and no fog. The
// game's host maps the same three functions to its own view.

struct GraphPreview {
    clip: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> graph_preview: GraphPreview;

fn graph_clip(world: vec3<f32>) -> vec4<f32> {
    return graph_preview.clip * vec4<f32>(world, 1.0);
}

fn graph_depth(clip: vec4<f32>) -> f32 {
    return clip.z;
}

fn graph_fog(colour: vec3<f32>, world: vec3<f32>, adds: bool) -> vec3<f32> {
    return colour;
}
