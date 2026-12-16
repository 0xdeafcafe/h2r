//! The Pose stage's backdrop pass (docs/apps/studio/pose-studio.md,
//! "Background"): the game's frame (its colour and depth) into the stage's
//! picture, the background drawn where the frame's depth is clear. There
//! the frame's colour less its clear is added to the background, so what
//! the frame drew over nothing (a glow, an edge's antialiasing, a
//! translucent part with nothing behind it) stays over the background.
//!
//! ```text
//!  frame colour ─┐
//!  frame depth ──┼─► depth clear?  no ─► the frame's colour
//!  background ───┘                 yes ─► background + (colour − clear)
//!                                          (alpha 1 everywhere)
//! ```
//!
//! The Studio sweep is drawn per pixel from the camera's ray: the floor's
//! colour below the eye's level turning into the backdrop's above it, no
//! horizon; and where the ray meets the floor plane (the character's
//! lowest point), the contact shadow: an ellipse under the feet, pushed
//! and stretched away from the key light.

use std::sync::Mutex;

use frame_types::RenderCamera;

use super::pose_background::{Background, Kind};

const WGSL: &str = r"
struct U {
    eye: vec4<f32>, forward: vec4<f32>, right: vec4<f32>, up: vec4<f32>,
    // the view-space slope per NDC unit across and up, width, height
    lens: vec4<f32>,
    // kind (0 sweep, 1 colour, 2 checker, 3 sky), floor shown, shadow, floor z
    kind: vec4<f32>,
    floor: vec4<f32>, wall: vec4<f32>, clear: vec4<f32>,
    // the shadow's middle (x, y), its radius along and across the key
    shadow_at: vec4<f32>,
    // along the key's travel on the ground (x, y)
    shadow_dir: vec4<f32>,
    // the projection's off-centre shift (dx, dy)
    shift: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var colour: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;

@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn backdrop(px: vec2<f32>) -> vec3<f32> {
    if (u.kind.x > 1.5) {
        let cell = max(8.0, floor(u.lens.w / 48.0));
        let c = vec2<i32>(floor(px / cell));
        let odd = ((c.x + c.y) & 1) == 1;
        return select(vec3<f32>(0.16, 0.165, 0.18), vec3<f32>(0.24, 0.245, 0.26), odd);
    }
    if (u.kind.x > 0.5 || u.kind.y < 0.5) {
        return u.wall.rgb;
    }
    let ndc = vec2<f32>(px.x / u.lens.z * 2.0 - 1.0, 1.0 - px.y / u.lens.w * 2.0);
    let d = normalize(u.forward.xyz + u.right.xyz * ((ndc.x + u.shift.x) * u.lens.x) + u.up.xyz * ((ndc.y + u.shift.y) * u.lens.y));
    // Floor to wall by the ray's height: level and below is floor, a
    // little above the eye's level is wall; smooth, so no horizon.
    let sweep = smoothstep(-0.5, 0.15, d.z);
    var c = mix(u.floor.rgb, u.wall.rgb, sweep);
    if (d.z < -0.0001) {
        let t = (u.kind.w - u.eye.z) / d.z;
        if (t > 0.0) {
            let q = u.eye.xy + d.xy * t - u.shadow_at.xy;
            let along = dot(q, u.shadow_dir.xy) / max(u.shadow_at.z, 0.0001);
            let across = dot(q, vec2<f32>(-u.shadow_dir.y, u.shadow_dir.x)) / max(u.shadow_at.w, 0.0001);
            let r = length(vec2<f32>(along, across));
            let s = u.kind.z * (1.0 - smoothstep(0.25, 1.0, r)) * (1.0 - sweep);
            c = c * (1.0 - s);
        }
    }
    return c;
}

@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(pos.xy);
    let f = textureLoad(colour, at, 0).rgb;
    let z = textureLoad(depth, at, 0);
    // The character, or under a sky (kind 3) the frame whole: the sky
    // model is the background.
    if (z < 0.9999999 || u.kind.x > 2.5) {
        return vec4<f32>(f, 1.0);
    }
    return vec4<f32>(clamp(backdrop(pos.xy) + f - u.clear.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
";

/// What the pass needs beyond the background: the view the frame was
/// drawn from, the character's posed bounds and the key light's way.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    pub view: RenderCamera,
    pub bounds: Option<([f32; 3], [f32; 3])>,
    /// Toward the key light.
    pub key: [f32; 3],
}

/// The uniform block, as the shader reads it.
fn uniforms(background: &Background, scene: &Scene, size: [u32; 2]) -> [[f32; 4]; 12] {
    let view = &scene.view;
    // The view's own basis and lens (`RenderCamera::ray`): the ray through
    // NDC (x, y) is forward + right (x + dx) / xs + up (y + dy) / ys.
    let p = view.projection();
    let (xs, ys, dx, dy) = (p[0][0], p[1][1], p[2][0], p[2][1]);
    let f = unit(view.forward);
    let r = unit(cross(f, view.up));
    let up = cross(r, f);
    let kind = match background.kind {
        Kind::Studio => 0.0,
        Kind::Colour => 1.0,
        Kind::Transparent => 2.0,
        Kind::Sky => 3.0,
    };
    let wall = match background.kind {
        Kind::Colour => background.colour,
        _ => background.sweep.wall,
    };
    let (shadow_at, shadow_dir, floor_z, strength) = contact_shadow(scene, background.sweep.shadow);
    let v3 = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    [
        v3(view.position, 1.0),
        v3(f, 0.0),
        v3(r, 0.0),
        v3(up, 0.0),
        [1.0 / xs, 1.0 / ys, size[0] as f32, size[1] as f32],
        [kind, if background.sweep.floor_shown { 1.0 } else { 0.0 }, strength, floor_z],
        v3(background.sweep.floor, 1.0),
        v3(wall, 1.0),
        v3(background.clear(), 1.0),
        shadow_at,
        [shadow_dir[0], shadow_dir[1], 0.0, 0.0],
        [dx, dy, 0.0, 0.0],
    ]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-8 { v.map(|c| c / l) } else { [1.0, 0.0, 0.0] }
}

/// The contact shadow on the floor: its middle and radii (along, across
/// the key's travel), the way along, the floor's height and the shadow's
/// strength. Under the feet as wide as the character's footprint; a key
/// from low pushes it out and stretches it away; a key below the floor
/// casts none.
pub fn contact_shadow(scene: &Scene, shadow: f32) -> ([f32; 4], [f32; 2], f32, f32) {
    let Some((lo, hi)) = scene.bounds else {
        return ([0.0, 0.0, 1.0, 1.0], [1.0, 0.0], 0.0, 0.0);
    };
    let middle = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let height = (hi[2] - lo[2]).max(0.0);
    let foot = ((hi[0] - lo[0]).max(hi[1] - lo[1]) * 0.5).max(height * 0.12);
    let k = scene.key;
    if k[2] <= 0.02 {
        return ([middle[0], middle[1], foot, foot], [1.0, 0.0], lo[2], 0.0);
    }
    let flat = (k[0] * k[0] + k[1] * k[1]).sqrt();
    let way = if flat > 1e-4 { [-k[0] / flat, -k[1] / flat] } else { [1.0, 0.0] };
    // How far the character's middle height falls away along the floor,
    // held to its height so a grazing key does not run off the stage.
    let reach = (height * 0.5 * flat / k[2]).min(height);
    let at = [middle[0] + way[0] * reach * 0.5, middle[1] + way[1] * reach * 0.5, foot + reach * 0.5, foot];
    // A low key spreads the shadow thinner.
    let strength = shadow.clamp(0.0, 1.0) * (0.55 + 0.45 * k[2].clamp(0.0, 1.0));
    (at, way, lo[2], strength)
}

/// Each device's pipeline, by target format.
type Pipelines = Vec<(wgpu::Device, wgpu::TextureFormat, wgpu::RenderPipeline)>;
static PIPELINES: Mutex<Pipelines> = Mutex::new(Vec::new());

fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let mut held = PIPELINES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((.., p)) = held.iter().find(|(d, f, _)| d == device && *f == format) {
        return p.clone();
    }
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("pose backdrop"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
    let p = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("pose backdrop"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    held.push((device.clone(), format, p.clone()));
    p
}

/// The pass recorded on `encoder`: `frame_colour` and `frame_depth` (the
/// game's frame) with `background` behind into `target` (`format`, `size`,
/// no bigger than the frame), every texel written, alpha 1.
#[allow(clippy::too_many_arguments)]
pub fn encode(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    frame_colour: &wgpu::Texture,
    frame_depth: &wgpu::Texture,
    target: &wgpu::TextureView,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    background: &Background,
    scene: &Scene,
) {
    use wgpu::util::DeviceExt;
    let block = uniforms(background, scene, size);
    let bytes: Vec<u8> = block.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("pose backdrop"), contents: &bytes, usage: wgpu::BufferUsages::UNIFORM });
    let colour = frame_colour.create_view(&Default::default());
    let depth = frame_depth.create_view(&wgpu::TextureViewDescriptor { aspect: wgpu::TextureAspect::DepthOnly, ..Default::default() });
    let pipeline = pipeline(device, format);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("pose backdrop"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&colour) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&depth) },
        ],
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("pose backdrop"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    pass.set_pipeline(&pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
    pass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(key: [f32; 3]) -> Scene {
        let view = scenario_edit::native_view::render_camera(&scenario_edit::geometry::Camera::default(), [640, 480]);
        Scene { view, bounds: Some(([-0.2, -0.2, 0.0], [0.2, 0.2, 0.7])), key }
    }

    #[test]
    fn the_contact_shadow_sits_under_a_high_key_and_runs_away_from_a_low_one() {
        let (at, _, z, s) = contact_shadow(&scene([0.0, 0.0, 1.0]), 0.6);
        assert_eq!(z, 0.0);
        assert!(at[0].abs() < 1e-5 && at[1].abs() < 1e-5 && (at[2] - at[3]).abs() < 1e-5, "{at:?}");
        assert!((s - 0.6).abs() < 1e-5);
        // A key from +x, 30 degrees up: the shadow runs toward -x, longer
        // along than across, and fainter.
        let k = [0.866, 0.0, 0.5];
        let (at, way, _, s) = contact_shadow(&scene(k), 0.6);
        assert!(way[0] < -0.99 && at[0] < 0.0 && at[2] > at[3], "{at:?} {way:?}");
        assert!(s < 0.6 && s > 0.3, "{s}");
        // A key below the floor casts none.
        assert_eq!(contact_shadow(&scene([0.0, 0.6, -0.8]), 0.6).3, 0.0);
    }

    #[test]
    fn the_uniform_block_carries_the_kind_and_the_clear() {
        let s = scene([0.0, 0.0, 1.0]);
        let colour = Background::colour([0.0, 0.69, 0.25]);
        let u = uniforms(&colour, &s, [640, 480]);
        assert_eq!(u[5][0], 1.0);
        assert_eq!(&u[7][..3], &[0.0, 0.69, 0.25]);
        assert_eq!(&u[8][..3], &[0.0, 0.69, 0.25]);
        let studio = Background::default();
        let u = uniforms(&studio, &s, [640, 480]);
        assert_eq!((u[5][0], u[5][1]), (0.0, 1.0));
        assert_eq!(&u[8][..3], &studio.sweep.wall);
        assert!((u[4][0] / u[4][1] - 640.0 / 480.0).abs() < 1e-4);
    }
}
