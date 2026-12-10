//! The marker skin (docs/formats/game-markers/gametype-markers.md, "The game"): the
//! translucent faces of the game type markers and their X-ray lines, drawn
//! over the world's colour with its depth.
//!
//! The faces are alpha blended and depth tested, never depth written, so a
//! marker behind a nearer wall shows no skin. A line in front of the depth
//! draws at its alpha; a line behind it draws at [`XRAY_ALPHA`] of that, so
//! an author finds a spawn through a wall. A line is a screen-space quad,
//! expanded in the vertex stage from its two endpoints, the view's size in
//! pixels and its width ([`Batch::widths`], pixels at 1080p, scaled by
//! [`pixel_scale`]); its edge falls off over one pixel ([`coverage`]). With the native renderer off
//! ([`plan`]) this pass does not run and the window's world-line pass draws
//! the lines alone.
//!
//! The pass takes plain vertices and a view-projection matrix; it knows
//! nothing of `game-markers`. The game publishes the frame's [`Batch`]
//! ([`publish`]); the frame graph (`frame_graph::markers`) draws it in each
//! game view after the transparents and before the HUD, against the
//! guest's W-buffer depth ([`WDepth`]).
//!
//! A batch also carries the hills' retail strips ([`Batch::hill`]), which
//! the stage draws with the hill look the game publishes for the running
//! map (`publish_hill`, `crate::markers_hill`) before the skin and the
//! lines.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use timeline::host_clock::Instant;

/// What a line behind the world's depth keeps of its alpha.
pub const XRAY_ALPHA: f32 = 0.25;

/// The width of a line that has none, in pixels at 1080p.
pub const DEFAULT_LINE_WIDTH: f32 = 1.5;

/// How far past a line's half-width its quad reaches on every side, in
/// pixels: the room the edge's alpha falls off in.
pub const LINE_FRINGE: f32 = 1.0;

/// The view depth (clip `w`) a line is cut at where it passes behind the eye.
pub const LINE_NEAR_W: f32 = 1e-3;

/// What a width given at 1080p is in pixels on a view `height` pixels high:
/// 1 on a 1080p view or smaller, and growing with a larger (high-DPI) one.
pub fn pixel_scale(height: f32) -> f32 {
    (height / 1080.0).max(1.0)
}

/// How much of a pixel a line covers whose centre is `distance` pixels from
/// the line's axis and whose half-width is `half`: 1 inside, 0 beyond, and
/// a ramp one pixel wide across the edge.
pub fn coverage(distance: f32, half: f32) -> f32 {
    (half - distance + 0.5).clamp(0.0, 1.0)
}

/// A line's segment cut to the front of the eye (`w` above [`LINE_NEAR_W`]),
/// in clip space; none when both ends are behind it.
pub fn clip_near(a: [f32; 4], b: [f32; 4]) -> Option<([f32; 4], [f32; 4])> {
    let lerp = |p: [f32; 4], q: [f32; 4], t: f32| std::array::from_fn(|i| p[i] + (q[i] - p[i]) * t);
    match (a[3] > LINE_NEAR_W, b[3] > LINE_NEAR_W) {
        (false, false) => None,
        (true, true) => Some((a, b)),
        (false, true) => Some((lerp(a, b, (LINE_NEAR_W - a[3]) / (b[3] - a[3])), b)),
        (true, false) => Some((a, lerp(b, a, (LINE_NEAR_W - b[3]) / (a[3] - b[3])))),
    }
}

/// One corner of a line's quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadCorner {
    /// Clip position: `w` is the line's view depth at the corner's foot.
    pub clip: [f32; 4],
    /// Pixels along the line from its first end, and across it.
    pub local: [f32; 2],
}

/// The corners of the quad a line is drawn as, in the order the vertex
/// stage's six indices (0 1 2, 2 1 3) take them. `a` and `b` are the ends in
/// clip space, `view` the view's size in pixels and `half` the line's
/// half-width in pixels. The quad reaches `half + LINE_FRINGE` past the
/// axis and past each end (the ends are round, [`coverage`] of the distance
/// to the segment); its depth is the line's own along its length. None when
/// the line is wholly behind the eye. The vertex stage does the same sums.
pub fn expand_line(a: [f32; 4], b: [f32; 4], view: [f32; 2], half: f32) -> Option<[QuadCorner; 4]> {
    let (a, b) = clip_near(a, b)?;
    let screen = |p: [f32; 4]| [p[0] / p[3] * 0.5 * view[0], p[1] / p[3] * 0.5 * view[1]];
    let (sa, sb) = (screen(a), screen(b));
    let d = [sb[0] - sa[0], sb[1] - sa[1]];
    let len = d[0].hypot(d[1]);
    let dir = if len > 1e-4 { [d[0] / len, d[1] / len] } else { [1.0, 0.0] };
    let normal = [-dir[1], dir[0]];
    let reach = half + LINE_FRINGE;
    let corner = |k: usize| {
        let u = if k & 1 == 1 { len + reach } else { -reach };
        let v = if k & 2 == 2 { reach } else { -reach };
        let s = if len > 1e-4 { (u / len).clamp(0.0, 1.0) } else { 0.0 };
        let w = 1.0 / ((1.0 - s) / a[3] + s / b[3]);
        let z = (a[2] / a[3]) + (b[2] / b[3] - a[2] / a[3]) * s;
        let x = sa[0] + dir[0] * u + normal[0] * v;
        let y = sa[1] + dir[1] * u + normal[1] * v;
        QuadCorner { clip: [x * 2.0 / view[0] * w, y * 2.0 / view[1] * w, z * w, w], local: [u, v] }
    };
    Some([corner(0), corner(1), corner(2), corner(3)])
}

/// One vertex of a face or a line: a world point and a straight RGBA colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub position: [f32; 3],
    pub colour: [f32; 4],
}

/// One vertex of a hill's retail strip (`crate::markers_hill`): a world
/// point, its texture coordinate (`u` less the frame's scroll, `v` 1 at
/// the floor and 0 at the top) and a straight RGBA colour whose alpha
/// the hill's shader scales its colour by.
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct HillVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub colour: [f32; 4],
}

/// The faces and lines of a view's markers, as the pass uploads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    /// Three vertices a face.
    pub tris: Vec<Vertex>,
    /// Two vertices a line.
    pub lines: Vec<Vertex>,
    /// The width of each line in `lines`, in pixels at 1080p; a line past
    /// the end of this list (or all of them, when it is empty) has
    /// [`DEFAULT_LINE_WIDTH`].
    pub widths: Vec<f32>,
    /// Three vertices a face of the hills' retail strips, drawn with the
    /// published hill look (`publish_hill`); none without one.
    pub hill: Vec<HillVertex>,
    /// Seconds of the render clock the strips scroll and animate by.
    pub hill_time: Option<f64>,
}

impl Batch {
    pub fn push_tri(&mut self, points: [[f32; 3]; 3], colour: [f32; 4]) {
        self.tris.extend(points.map(|position| Vertex { position, colour }));
    }

    pub fn push_line(&mut self, a: [f32; 3], b: [f32; 3], colour: [f32; 4]) {
        self.lines.extend([a, b].map(|position| Vertex { position, colour }));
    }

    /// A line `width` pixels wide (at 1080p).
    pub fn push_wide_line(&mut self, a: [f32; 3], b: [f32; 3], colour: [f32; 4], width: f32) {
        self.widths.resize(self.lines.len() / 2, DEFAULT_LINE_WIDTH);
        self.push_line(a, b, colour);
        self.widths.push(width);
    }

    /// The width of line `i`, in pixels at 1080p.
    pub fn line_width(&self, i: usize) -> f32 {
        self.widths.get(i).copied().unwrap_or(DEFAULT_LINE_WIDTH)
    }

    /// `lines` (two vertices a line) with their `widths` after this batch's
    /// own, each keeping its width.
    pub fn append_lines(&mut self, lines: &[Vertex], widths: &[f32]) {
        self.widths.resize(self.lines.len() / 2, DEFAULT_LINE_WIDTH);
        self.lines.extend_from_slice(lines);
        self.widths.extend((0..lines.len() / 2).map(|i| widths.get(i).copied().unwrap_or(DEFAULT_LINE_WIDTH)));
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty() && self.lines.is_empty() && self.hill.is_empty()
    }
}

/// How the guest's depth buffer stores a view's depth: a W-buffer,
/// `floor(w * scale / far) / scale`, nearer smaller (`frame_scene::w_depth`). The
/// pass writes that value for each fragment, so its test meets the world's
/// own. `bias` is how far towards the eye a fragment moves first, in view
/// units, so a face lying on a surface passes the rounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WDepth {
    pub far: f32,
    pub scale: f32,
    pub bias: f32,
}

static PUBLISHED: Mutex<Option<Arc<Batch>>> = Mutex::new(None);
#[cfg(feature = "gpu")]
static HILL: Mutex<Option<Arc<crate::markers_hill::HillLook>>> = Mutex::new(None);

/// The hill look the pass draws a batch's strips ([`Batch::hill`]) with
/// from now on: the running map's, or none (no hill shader in it), when
/// the game draws hills in plain colour and sends no strips.
#[cfg(feature = "gpu")]
pub fn publish_hill(look: Option<Arc<crate::markers_hill::HillLook>>) {
    *HILL.lock().unwrap_or_else(|e| e.into_inner()) = look;
}

/// The published hill look, if any.
#[cfg(feature = "gpu")]
pub fn published_hill() -> Option<Arc<crate::markers_hill::HillLook>> {
    HILL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
static HAS_PUBLISHED: AtomicBool = AtomicBool::new(false);
static DREW: Mutex<Option<Instant>> = Mutex::new(None);

/// How long after the pass last recorded the window's line pass leaves the
/// lines to it.
pub const DREW_FOR: Duration = Duration::from_millis(250);

/// The batch the frame graph draws from now on, in place of the last; none
/// (or an empty batch) when there are no markers.
pub fn publish(batch: Option<Batch>) {
    let batch = batch.filter(|b| !b.is_empty()).map(Arc::new);
    if batch.is_none() && !HAS_PUBLISHED.swap(false, Ordering::AcqRel) {
        return;
    }
    HAS_PUBLISHED.store(batch.is_some(), Ordering::Release);
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = batch;
}

/// The batch to draw, if the game published one.
pub fn published() -> Option<Arc<Batch>> {
    if !HAS_PUBLISHED.load(Ordering::Acquire) {
        return None;
    }
    PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The frame graph recorded the pass for a view. Not noted on wasm32,
/// whose `Instant::now` panics; it has no window line pass to leave the
/// lines to.
pub fn note_drawn() {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    *DREW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

/// Whether the pass recorded within [`DREW_FOR`].
pub fn drawn_recently() -> bool {
    DREW.lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|at| at.elapsed() < DREW_FOR)
}

/// Beyond this distance from the eye (world units) an editor glyph grows
/// with the distance, so it keeps its size on screen (the Draft's rule,
/// `scenario_edit::geometry::GLYPH_NATIVE_DISTANCE`).
pub const EDITOR_GLYPH_DISTANCE: f32 = 40.0;

/// How far towards the eye the editor's markers meet the scene's depth, in
/// view depth (world units): more than [`crate::frame_graph::markers`]'s
/// receiver bias, so a glyph standing on the floor and a volume's wire along
/// a wall are not cut by rounding.
pub const EDITOR_DEPTH_BIAS: f32 = 0.03;

/// One vertex of an editor triangle: a world point, the centre it grows
/// about with the eye's distance (its own position when it keeps its size)
/// and a straight RGBA colour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditorVertex {
    pub position: [f32; 3],
    pub center: [f32; 3],
    pub colour: [f32; 4],
}

/// The editor's placement markers (docs/extensions/agent/agent-api-edit.md,
/// "The placements mark"), in world space with no camera in them. The game
/// publishes them with a lease ([`publish_editor`]); the frame graph draws
/// them in each game view with that view's camera, merged into the marker
/// stage, so they are depth-tested against the scene and the wires have the
/// X-ray look behind it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Editor {
    /// Three vertices a face: the fills, then the glyphs.
    pub tris: Vec<EditorVertex>,
    /// Two vertices a line: the volumes' wires.
    pub lines: Vec<Vertex>,
    /// The width of each line, in pixels at 1080p ([`Batch::widths`]).
    pub widths: Vec<f32>,
}

impl Editor {
    pub fn is_empty(&self) -> bool {
        self.tris.is_empty() && self.lines.is_empty()
    }

    /// A vertex's position seen from `eye`: pushed out from its centre as
    /// the distance passes [`EDITOR_GLYPH_DISTANCE`].
    pub fn grown(vertex: &EditorVertex, eye: [f32; 3]) -> [f32; 3] {
        let d: [f32; 3] = std::array::from_fn(|i| vertex.center[i] - eye[i]);
        let k = ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / EDITOR_GLYPH_DISTANCE).max(1.0);
        std::array::from_fn(|i| vertex.center[i] + (vertex.position[i] - vertex.center[i]) * k)
    }

    /// The faces and lines the pass draws for a view whose eye is `eye`.
    pub fn batch_for(&self, eye: [f32; 3]) -> Batch {
        Batch {
            tris: self
                .tris
                .iter()
                .map(|v| Vertex { position: Self::grown(v, eye), colour: v.colour })
                .collect(),
            lines: self.lines.clone(),
            widths: self.widths.clone(),
            ..Batch::default()
        }
    }
}

static EDITOR: Mutex<Option<(Arc<Editor>, Instant)>> = Mutex::new(None);
static EDITOR_DREW: Mutex<Option<Instant>> = Mutex::new(None);

/// The editor markers the frame graph draws from now on, until `expires`
/// (the editor's mark lease), in place of the last; none clears them.
pub fn publish_editor(editor: Option<(Arc<Editor>, Instant)>) {
    *EDITOR.lock().unwrap_or_else(|e| e.into_inner()) = editor.filter(|(e, _)| !e.is_empty());
}

/// The editor markers to draw at `now`, if the lease still holds.
pub fn published_editor(now: Instant) -> Option<Arc<Editor>> {
    EDITOR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|(_, expires)| now < *expires)
        .map(|(editor, _)| Arc::clone(editor))
}

/// The frame graph recorded the editor markers for a view.
pub fn note_editor_drawn() {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    *EDITOR_DREW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

/// Whether the frame graph recorded the editor markers within
/// [`DREW_FOR`]: the window then leaves them out of its own line pass, so
/// none is drawn twice (and none without depth).
pub fn editor_drawn_recently() -> bool {
    EDITOR_DREW
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|at| at.elapsed() < DREW_FOR)
}

/// Whether the window's world-line pass leaves the marker lines out: the
/// native renderer is on and this pass drew them a moment ago, so a line is
/// never drawn twice. Anywhere the pass does not run (the switch off, a
/// frame the graph does not own) the window draws the lines alone.
pub fn window_skips_lines(native: bool, drew_recently: bool) -> bool {
    native && drew_recently
}

/// What the marker pass draws for a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The translucent faces.
    pub skin: bool,
    /// The lines, with their X-ray look behind the world.
    pub lines: bool,
}

/// `impl.render.native` on: the pass draws the skin and the lines. Off: it
/// draws nothing and the world-line pass draws the lines alone, at full
/// alpha with no depth.
pub fn plan(native: bool, batch: &Batch) -> Plan {
    Plan {
        skin: native && !batch.tris.is_empty(),
        lines: native && !batch.lines.is_empty(),
    }
}

#[cfg(feature = "gpu")]
pub use gpu::{Pass, Prepared, Targets};

#[cfg(feature = "gpu")]
mod gpu {
    use super::{Batch, LINE_FRINGE, LINE_NEAR_W, Vertex, WDepth, XRAY_ALPHA, pixel_scale};

    /// The shader; [`shader`] puts the lines' constants before it.
    const SHADER: &str = "
struct U { m: mat4x4<f32>, scale: vec4<f32>, depth: vec4<f32>, view: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
struct VO { @builtin(position) p: vec4<f32>, @location(0) c: vec4<f32>, @location(1) w: f32 };
struct FO { @location(0) c: vec4<f32>, @builtin(frag_depth) d: f32 };
@vertex fn vs_main(@location(0) pos: vec3<f32>, @location(1) col: vec4<f32>) -> VO {
    var o: VO;
    o.p = u.m * vec4<f32>(pos, 1.0);
    o.c = vec4<f32>(col.rgb, col.a * u.scale.x);
    o.w = o.p.w;
    return o;
}
@fragment fn fs_main(i: VO) -> FO {
    var o: FO;
    o.c = i.c;
    if (u.depth.x > 0.0) {
        o.d = floor(max(i.w - u.depth.z, 0.0) * u.depth.x) / u.depth.y;
    } else {
        o.d = i.p.z;
    }
    return o;
}

// A line: one instance, six vertices, a quad on the screen.
struct LO {
    @builtin(position) p: vec4<f32>,
    @location(0) c: vec4<f32>,
    @location(1) w: f32,
    @location(2) @interpolate(linear) l: vec2<f32>,
    @location(3) @interpolate(flat) e: vec2<f32>,
};
@vertex fn vs_line(
    @builtin(vertex_index) vi: u32,
    @location(0) pa: vec3<f32>,
    @location(1) pb: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) width: f32,
) -> LO {
    var o: LO;
    o.c = vec4<f32>(col.rgb, col.a * u.scale.x);
    o.p = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    o.w = 1.0;
    o.l = vec2<f32>(0.0);
    o.e = vec2<f32>(0.0);
    var a = u.m * vec4<f32>(pa, 1.0);
    var b = u.m * vec4<f32>(pb, 1.0);
    if (a.w <= NEAR && b.w <= NEAR) {
        return o;
    }
    if (a.w <= NEAR) {
        a = mix(a, b, (NEAR - a.w) / (b.w - a.w));
    } else if (b.w <= NEAR) {
        b = mix(b, a, (NEAR - b.w) / (a.w - b.w));
    }
    let hw = width * 0.5;
    let reach = hw + FRINGE;
    let sa = a.xy / a.w * 0.5 * u.view.xy;
    let sb = b.xy / b.w * 0.5 * u.view.xy;
    let d = sb - sa;
    let len = length(d);
    var dir = vec2<f32>(1.0, 0.0);
    if (len > 0.0001) {
        dir = d / len;
    }
    let nrm = vec2<f32>(-dir.y, dir.x);
    var order = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u);
    let k = order[vi];
    let uu = select(-reach, len + reach, (k & 1u) == 1u);
    let vv = select(-reach, reach, (k & 2u) == 2u);
    var s = 0.0;
    if (len > 0.0001) {
        s = clamp(uu / len, 0.0, 1.0);
    }
    let w = 1.0 / ((1.0 - s) / a.w + s / b.w);
    let z = mix(a.z / a.w, b.z / b.w, s);
    let sp = sa + dir * uu + nrm * vv;
    o.p = vec4<f32>(sp * 2.0 / u.view.xy * w, z * w, w);
    o.w = w;
    o.l = vec2<f32>(uu, vv);
    o.e = vec2<f32>(len, hw);
    return o;
}
@fragment fn fs_line(i: LO) -> FO {
    var o: FO;
    let along = i.l.x - clamp(i.l.x, 0.0, i.e.x);
    let dist = length(vec2<f32>(along, i.l.y));
    let cover = clamp(i.e.y - dist + 0.5, 0.0, 1.0);
    o.c = vec4<f32>(i.c.rgb, i.c.a * cover);
    if (u.depth.x > 0.0) {
        o.d = floor(max(i.w - u.depth.z, 0.0) * u.depth.x) / u.depth.y;
    } else {
        o.d = i.p.z;
    }
    return o;
}
";

    /// [`SHADER`] with the line constants set.
    fn shader() -> String {
        format!("const NEAR: f32 = {LINE_NEAR_W:?};
const FRINGE: f32 = {LINE_FRINGE:?};
{SHADER}")
    }

    /// One line as the vertex stage takes it: its two ends, colour and the
    /// width in pixels (already scaled).
    #[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
    #[repr(C)]
    pub(super) struct LineInstance {
        pub a: [f32; 3],
        pub b: [f32; 3],
        pub colour: [f32; 4],
        pub width: f32,
    }

    /// The instances of `batch`'s lines, their widths times `scale`.
    pub(super) fn instances(batch: &Batch, scale: f32) -> Vec<LineInstance> {
        batch
            .lines
            .chunks_exact(2)
            .enumerate()
            .map(|(i, l)| LineInstance {
                a: l[0].position,
                b: l[1].position,
                colour: l[0].colour,
                width: batch.line_width(i) * scale,
            })
            .collect()
    }

    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    #[repr(C)]
    struct Uniform {
        matrix: [f32; 16],
        scale: [f32; 4],
        depth: [f32; 4],
        view: [f32; 4],
    }

    /// The attachments the pass draws over. It loads both and writes only
    /// colour.
    pub struct Targets<'a> {
        pub color: &'a wgpu::TextureView,
        pub depth: &'a wgpu::TextureView,
    }

    /// The marker pass: the skin, the lines in front of the depth and the
    /// lines behind it.
    pub struct Pass {
        layout: wgpu::BindGroupLayout,
        skin: wgpu::RenderPipeline,
        front: wgpu::RenderPipeline,
        behind: wgpu::RenderPipeline,
        stencil: bool,
    }

    /// A batch uploaded for one view: everything `record` needs, made at
    /// prepare so recording is only commands (it can run more than once).
    pub struct Prepared {
        skin: wgpu::RenderPipeline,
        front: wgpu::RenderPipeline,
        behind: wgpu::RenderPipeline,
        full: wgpu::BindGroup,
        xray: wgpu::BindGroup,
        tris: Option<(wgpu::Buffer, u32)>,
        lines: Option<(wgpu::Buffer, u32)>,
        stencil: bool,
    }

    impl Pass {
        /// `reversed_z` is a depth buffer where nearer is greater.
        pub fn new(
            device: &wgpu::Device,
            color_format: wgpu::TextureFormat,
            depth_format: wgpu::TextureFormat,
            reversed_z: bool,
        ) -> Self {
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("markers"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("markers"),
                source: wgpu::ShaderSource::Wgsl(shader().into()),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("markers"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let (near, far) = if reversed_z {
                (wgpu::CompareFunction::GreaterEqual, wgpu::CompareFunction::Less)
            } else {
                (wgpu::CompareFunction::LessEqual, wgpu::CompareFunction::Greater)
            };
            let attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
            let line_attributes =
                wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32];
            let make = |label, line: bool, compare| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some(if line { "vs_line" } else { "vs_main" }),
                        compilation_options: Default::default(),
                        buffers: &[Some(if line {
                            wgpu::VertexBufferLayout {
                                array_stride: std::mem::size_of::<LineInstance>() as u64,
                                step_mode: wgpu::VertexStepMode::Instance,
                                attributes: &line_attributes,
                            }
                        } else {
                            wgpu::VertexBufferLayout {
                                array_stride: std::mem::size_of::<Vertex>() as u64,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &attributes,
                            }
                        })],
                    },
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        // A face is seen from both sides.
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: depth_format,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(compare),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(if line { "fs_line" } else { "fs_main" }),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: color_format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
            Self {
                skin: make("marker skin", false, near),
                front: make("marker lines", true, near),
                behind: make("marker x-ray", true, far),
                layout,
                stencil: depth_format.has_stencil_aspect(),
            }
        }

        /// Uploads `batch` for a view whose world to clip is `matrix`
        /// (column-major). `w` is the guest's W-buffer, or none for a depth
        /// buffer holding the clip depth. `view_px` is the viewport's size in
        /// pixels, which the lines' widths are drawn in. None for an empty
        /// batch.
        pub fn prepare(
            &self,
            device: &wgpu::Device,
            matrix: [[f32; 4]; 4],
            batch: &Batch,
            w: Option<WDepth>,
            view_px: [f32; 2],
        ) -> Option<Prepared> {
            if batch.is_empty() {
                return None;
            }
            let buffer = |label: &str, usage, bytes: &[u8]| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: bytes.len() as u64,
                    usage,
                    mapped_at_creation: true,
                });
                buffer.slice(..).get_mapped_range_mut().expect("mapped at creation").copy_from_slice(bytes);
                buffer.unmap();
                buffer
            };
            let depth = w.map_or([0.0; 4], |w| [w.scale / w.far, w.scale, w.bias, 0.0]);
            let group = |scale: f32| {
                let uniform = Uniform {
                    matrix: std::array::from_fn(|i| matrix[i / 4][i % 4]),
                    scale: [scale, 0., 0., 0.],
                    depth,
                    view: [view_px[0].max(1.0), view_px[1].max(1.0), 0.0, 0.0],
                };
                let buffer = buffer("marker uniform", wgpu::BufferUsages::UNIFORM, bytemuck::bytes_of(&uniform));
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("markers"),
                    layout: &self.layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
                })
            };
            let vertices = |label: &str, v: &[Vertex]| {
                (!v.is_empty()).then(|| {
                    (buffer(label, wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(v)), v.len() as u32)
                })
            };
            let lines = instances(batch, pixel_scale(view_px[1]));
            let lines = (!lines.is_empty()).then(|| {
                (buffer("marker lines", wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&lines)), lines.len() as u32)
            });
            Some(Prepared {
                skin: self.skin.clone(),
                front: self.front.clone(),
                behind: self.behind.clone(),
                full: group(1.0),
                xray: group(XRAY_ALPHA),
                tris: vertices("marker skin", &batch.tris),
                lines,
                stencil: self.stencil,
            })
        }

        /// Records the pass: the skin, the lines in front, then the lines
        /// behind at [`XRAY_ALPHA`], over a depth buffer holding the clip
        /// depth. `matrix` is column-major, world to clip.
        pub fn encode(
            &self,
            device: &wgpu::Device,
            encoder: &mut wgpu::CommandEncoder,
            targets: &Targets,
            matrix: [[f32; 4]; 4],
            batch: &Batch,
            view_px: [f32; 2],
        ) {
            if let Some(prepared) = self.prepare(device, matrix, batch, None, view_px) {
                prepared.record(encoder, targets, None);
            }
        }
    }

    impl Prepared {
        /// GPU draws `record` issues.
        pub fn draws(&self) -> usize {
            usize::from(self.tris.is_some()) + 2 * usize::from(self.lines.is_some())
        }

        /// Records the pass on `targets`, inside `viewport` (`x, y, width,
        /// height` in target pixels) when given.
        pub fn record(&self, encoder: &mut wgpu::CommandEncoder, targets: &Targets, viewport: Option<[f32; 4]>) {
            fn kept<V>() -> wgpu::Operations<V> {
                wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("markers"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: kept(),
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: targets.depth,
                    depth_ops: Some(kept()),
                    stencil_ops: self.stencil.then(kept::<u32>),
                }),
                timestamp_writes: gfx::timing::pass_stamps("markers").render(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some([x, y, w, h]) = viewport {
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
            }
            if let Some((tris, count)) = &self.tris {
                pass.set_pipeline(&self.skin);
                pass.set_bind_group(0, &self.full, &[]);
                pass.set_vertex_buffer(0, tris.slice(..));
                pass.draw(0..*count, 0..1);
            }
            if let Some((lines, count)) = &self.lines {
                pass.set_vertex_buffer(0, lines.slice(..));
                pass.set_pipeline(&self.front);
                pass.set_bind_group(0, &self.full, &[]);
                pass.draw(0..6, 0..*count);
                pass.set_pipeline(&self.behind);
                pass.set_bind_group(0, &self.xray, &[]);
                pass.draw(0..6, 0..*count);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_counts_three_vertices_a_face_and_two_a_line() {
        let mut batch = Batch::default();
        assert!(batch.is_empty());
        batch.push_tri([[0.; 3], [1., 0., 0.], [0., 1., 0.]], [1.; 4]);
        batch.push_line([0.; 3], [1.; 3], [1.; 4]);
        assert_eq!((batch.tris.len(), batch.lines.len()), (3, 2));
    }

    #[test]
    fn with_the_native_renderer_off_nothing_draws_here() {
        let mut batch = Batch::default();
        batch.push_tri([[0.; 3]; 3], [1.; 4]);
        batch.push_line([0.; 3], [1.; 3], [1.; 4]);
        assert_eq!(plan(false, &batch), Plan { skin: false, lines: false });
        assert_eq!(plan(true, &batch), Plan { skin: true, lines: true });
        assert_eq!(plan(true, &Batch::default()), Plan { skin: false, lines: false });
    }

    #[test]
    fn the_window_leaves_the_lines_only_to_a_native_pass_that_drew() {
        assert!(window_skips_lines(true, true));
        assert!(!window_skips_lines(true, false), "the graph did not draw: the lines stay");
        assert!(!window_skips_lines(false, true), "native off: lines only");
        assert!(!window_skips_lines(false, false));
    }

    #[test]
    fn a_published_batch_is_read_back_and_an_empty_one_clears_it() {
        let mut batch = Batch::default();
        batch.push_line([0.; 3], [1.; 3], [1.; 4]);
        publish(Some(batch.clone()));
        assert_eq!(published().as_deref(), Some(&batch));
        publish(Some(Batch::default()));
        assert!(published().is_none());
        publish(Some(batch));
        publish(None);
        assert!(published().is_none());
    }

    fn corner(at: [f32; 3], centre: [f32; 3]) -> EditorVertex {
        EditorVertex { position: at, center: centre, colour: [1.0, 0.5, 0.0, 0.25] }
    }

    #[test]
    fn an_editor_glyph_grows_with_the_eyes_distance_and_a_fill_keeps_its_size() {
        let eye = [0.0; 3];
        let far = corner([1.0, 0.0, -80.0], [0.0, 0.0, -80.0]);
        assert_eq!(Editor::grown(&far, eye), [2.0, 0.0, -80.0]);
        let near = corner([1.0, 0.0, -10.0], [0.0, 0.0, -10.0]);
        assert_eq!(Editor::grown(&near, eye), [1.0, 0.0, -10.0]);
        let fill = corner([1.0, 0.0, -80.0], [1.0, 0.0, -80.0]);
        assert_eq!(Editor::grown(&fill, eye), [1.0, 0.0, -80.0]);
    }

    #[test]
    fn an_editor_batch_is_the_views_faces_and_lines() {
        let editor = Editor {
            tris: vec![corner([1.0, 0.0, -80.0], [0.0, 0.0, -80.0]); 3],
            lines: vec![Vertex { position: [0.0; 3], colour: [1.0; 4] }, Vertex { position: [1.0; 3], colour: [1.0; 4] }],
            widths: vec![3.0],
        };
        let batch = editor.batch_for([0.0; 3]);
        assert_eq!((batch.tris.len(), batch.lines.len()), (3, 2));
        assert_eq!(batch.tris[0].position, [2.0, 0.0, -80.0], "grown for this eye");
        assert_eq!(batch.tris[0].colour, [1.0, 0.5, 0.0, 0.25]);
        assert_eq!(batch.line_width(0), 3.0, "the width travels with the line");
        assert_eq!(editor.batch_for([0.0, 0.0, -80.0]).tris[0].position, [1.0, 0.0, -80.0], "at the glyph: its own size");
    }

    #[test]
    fn the_editor_markers_are_read_back_until_their_lease_ends() {
        let editor = Arc::new(Editor { tris: vec![corner([0.0; 3], [0.0; 3]); 3], lines: Vec::new(), widths: Vec::new() });
        let now = Instant::now();
        publish_editor(Some((Arc::clone(&editor), now + Duration::from_secs(1))));
        assert_eq!(published_editor(now).as_deref(), Some(&*editor));
        assert!(published_editor(now + Duration::from_secs(1)).is_none(), "the lease ended");
        publish_editor(Some((Arc::new(Editor::default()), now + Duration::from_secs(1))));
        assert!(published_editor(now).is_none(), "nothing to draw clears it");
        publish_editor(Some((editor, now + Duration::from_secs(1))));
        publish_editor(None);
        assert!(published_editor(now).is_none());
    }

    fn near(x: f32, y: f32) -> bool {
        (x - y).abs() < 1e-3
    }

    #[test]
    fn a_line_without_a_width_has_the_default_and_a_wide_one_keeps_its_own() {
        let mut batch = Batch::default();
        batch.push_line([0.0; 3], [1.0; 3], [1.0; 4]);
        batch.push_wide_line([0.0; 3], [2.0; 3], [1.0; 4], 3.0);
        batch.push_line([0.0; 3], [3.0; 3], [1.0; 4]);
        assert_eq!(batch.lines.len(), 6);
        assert_eq!(
            (batch.line_width(0), batch.line_width(1), batch.line_width(2), batch.line_width(9)),
            (DEFAULT_LINE_WIDTH, 3.0, DEFAULT_LINE_WIDTH, DEFAULT_LINE_WIDTH)
        );
        let mut more = Batch::default();
        more.push_line([0.0; 3], [1.0; 3], [1.0; 4]);
        more.append_lines(&batch.lines, &batch.widths);
        assert_eq!(more.lines.len(), 8);
        // More's own line, then the batch's: its wide one is line 1 + 1.
        assert_eq!(more.line_width(1), DEFAULT_LINE_WIDTH);
        assert_eq!(more.line_width(1 + 1), 3.0);
        assert_eq!(more.line_width(3), DEFAULT_LINE_WIDTH);
    }

    #[test]
    fn a_width_is_given_at_1080p_and_grows_on_a_larger_view() {
        assert_eq!(pixel_scale(720.0), 1.0);
        assert_eq!(pixel_scale(1080.0), 1.0);
        assert_eq!(pixel_scale(2160.0), 2.0);
    }

    #[test]
    fn an_edge_falls_off_over_one_pixel() {
        // A 2 px line (half-width 1): full to a pixel centre 0.5 from the
        // axis, half at its edge and nothing 0.5 beyond.
        assert_eq!(coverage(0.0, 1.0), 1.0);
        assert_eq!(coverage(0.5, 1.0), 1.0);
        assert!(near(coverage(1.0, 1.0), 0.5));
        assert_eq!(coverage(1.5, 1.0), 0.0);
        assert_eq!(coverage(9.0, 1.0), 0.0);
    }

    #[test]
    fn a_line_is_cut_where_it_passes_behind_the_eye() {
        let front = [0.0, 0.0, 1.0, 2.0];
        let behind = [4.0, 0.0, 1.0, -2.0];
        assert!(clip_near(behind, behind).is_none());
        assert_eq!(clip_near(front, front), Some((front, front)));
        let (a, b) = clip_near(front, behind).unwrap();
        assert_eq!(a, front);
        assert!(near(b[3], LINE_NEAR_W), "cut at the near depth: {b:?}");
        assert!(b[0] > 0.0 && b[0] < 4.0, "on the segment");
        let (a, b) = clip_near(behind, front).unwrap();
        assert_eq!(b, front);
        assert!(near(a[3], LINE_NEAR_W));
    }

    #[test]
    fn a_line_expands_to_a_quad_of_its_width_across_and_reach_beyond_its_ends() {
        // From the left to the right of a 100 by 50 view, 3 px wide.
        let quad = expand_line([-1.0, 0.0, 0.5, 1.0], [1.0, 0.0, 0.5, 1.0], [100.0, 50.0], 1.5).unwrap();
        let reach = 1.5 + LINE_FRINGE;
        for (corner, (u, v)) in quad.iter().zip([(-reach, -reach), (100.0 + reach, -reach), (-reach, reach), (100.0 + reach, reach)]) {
            assert!(near(corner.local[0], u) && near(corner.local[1], v), "{corner:?}");
            // Pixels back to clip: x spans the view's 100, y its 50.
            assert!(near(corner.clip[0], (u - 50.0) / 50.0), "{corner:?}");
            assert!(near(corner.clip[1], v / 25.0), "{corner:?}");
            assert!(near(corner.clip[3], 1.0) && near(corner.clip[2], 0.5));
        }
    }

    #[test]
    fn a_line_across_a_sloped_view_is_widened_square_to_itself() {
        // A diagonal of a square view: the quad's sides stay square to it.
        let quad = expand_line([-1.0, -1.0, 0.0, 1.0], [1.0, 1.0, 0.0, 1.0], [200.0, 200.0], 2.0).unwrap();
        let px = |c: &QuadCorner| [c.clip[0] * 100.0, c.clip[1] * 100.0];
        let (p0, p1, p2) = (px(&quad[0]), px(&quad[1]), px(&quad[2]));
        let along = [p1[0] - p0[0], p1[1] - p0[1]];
        let across = [p2[0] - p0[0], p2[1] - p0[1]];
        assert!((along[0] * across[0] + along[1] * across[1]).abs() < 1e-2, "square to the line");
        assert!(near(across[0].hypot(across[1]), 2.0 * (2.0 + LINE_FRINGE)), "the width and fringe both sides");
    }

    #[test]
    fn a_quads_depth_follows_the_line_through_perspective() {
        // View depth 1 at one end and 3 at the other: a corner past an end
        // keeps that end's depth.
        let quad = expand_line([-1.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 3.0], [100.0, 100.0], 0.5).unwrap();
        assert!(near(quad[0].clip[3], 1.0) && near(quad[1].clip[3], 3.0));
    }

    #[test]
    fn a_line_wholly_behind_the_eye_expands_to_nothing() {
        assert!(expand_line([0.0, 0.0, 0.0, -1.0], [1.0, 0.0, 0.0, -2.0], [100.0, 100.0], 1.0).is_none());
    }

    #[test]
    fn a_point_of_a_line_is_a_quad_and_not_a_nan() {
        let quad = expand_line([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0], [100.0, 100.0], 1.0).unwrap();
        assert!(quad.iter().all(|c| c.clip.iter().all(|n| n.is_finite())));
    }
}

#[cfg(all(test, feature = "gpu"))]
mod gpu_tests {
    use super::gpu::instances;
    use super::*;

    #[test]
    fn the_wire_format_carries_each_lines_width_times_the_display_scale() {
        let mut batch = Batch::default();
        batch.push_wide_line([0.0; 3], [1.0; 3], [1.0, 0.5, 0.25, 1.0], 3.0);
        batch.push_line([1.0; 3], [2.0; 3], [1.0; 4]);
        let lines = instances(&batch, 2.0);
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].width, lines[1].width), (6.0, DEFAULT_LINE_WIDTH * 2.0));
        assert_eq!((lines[0].a, lines[0].b, lines[0].colour), ([0.0; 3], [1.0; 3], [1.0, 0.5, 0.25, 1.0]));
    }
}
