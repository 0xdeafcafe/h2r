//! Reflections: Full in the frame graph (docs/engine/native-render/post/graphics-options.md,
//! "Reflections"). With the row at Full, each game view that draws layer 8
//! gets one stage, `reflection_copy`, before its first layer-8 stage
//! ([`Stage::layer`]): the bound colour and depth are copied into the
//! frame's [`gfx::external::ReflectionCopies`] ([`super::Targets::reflection`]),
//! and the march's uniform for the view's camera is written beside them
//! (`shaders::psh::ssr::View`). The layer-8 passes whose cube fetch is
//! marked (`shaders::psh::PixelOptions::ssr`) read all three; the copy is
//! taken before layer 8 and after everything the march should find, so
//! transparents and dynamic lights are not in it.
//!
//! Glamour's glass boost rides the same view uniform (`March::glass`,
//! `xps_ssr_fetch`): with the row On and Reflections below Full the stage
//! still runs, writes the view with no march steps and the boost, and
//! copies nothing (the frame binds one-texel copies, [`super::Targets::glass_view`]).
//! The marked passes are the env-map layer's cube reflections: glass and
//! visors, and the other env-mapped surfaces the retail layer holds.
//!
//! The lake mirrors ([`super::lake`]) ride the same uniform: with the row
//! at Planar or Full, a frame that draws one plans the stage for every
//! game view that draws layer 8, and for a view whose water comes first
//! (a pool's layer 15 with no layer 8) before that, so each view's lake row (its mirrors'
//! heights and count, `shaders::psh::ssr::Lakes`) is its own, and the
//! group binds the mirrors' colours ([`super::Targets::lake_views`]).
//! Below Full the stage copies nothing and writes no march steps.
//!
//! The live environment probe ([`super::probe`]) rides it too: under Full
//! in a campaign the view the probe is drawn for writes the probe's rows
//! (`shaders::psh::ssr::Probe`), and the group binds the probe's cube
//! ([`super::Targets::probe_view`]); everywhere else the rows say no probe
//! and the group binds a one-texel cube ([`no_probe`]).
//!
//! The march's cost is the [`March`] given to [`plan`]: its step count,
//! bisections and stride. The copy's cost is one colour and one depth
//! texture copy of the scene's size. The stage is timed as
//! `reflection_copy` and the layer-8 stage, which holds the march, as
//! `reflection_march` (`Stage::marches`).

use frame_scene::RenderCamera;
use frame_types::SlotAt;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use shaders::psh::ssr::{Floor, Lakes, March, Probe, View};

use super::{Cameras, guest_rect, nothing, texel_viewport};
use crate::options::{Glamour, Reflections, RenderOptions};
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};

/// The retail layer whose env-map passes are marched.
pub const LAYER: u8 = 8;

/// The copy stage's name in the frame report and the stage timings.
pub const COPY_STAGE: &str = "reflection_copy";

/// The march's cost every view runs with.
pub fn march() -> March {
    March::default()
}

/// The copy stage of each game view that draws layer 8 or a mirrored
/// water plane, by the index of the op it follows (the one before the
/// view's first layer-8 stage, or its mirrors' anchor, `lake::anchor`). Empty
/// unless Reflections is Full, Glamour is On or the frame draws `lakes`
/// (then, below Full, the stage only writes the view: [`glass_march`]).
pub(crate) fn plan(
    ops: &[FrameOp],
    cameras: &Cameras,
    options: RenderOptions,
    march: March,
    lakes: &[super::lake::LakeMirror],
    probes: &[super::probe::ProbePlan],
) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let copy = options.reflections == Reflections::Full;
    if !copy && options.glamour != Glamour::On && lakes.is_empty() && probes.is_empty() {
        return Vec::new();
    }
    let march = March { glass: crate::glamour::glass_boost(options.glamour == Glamour::On), ..if copy { march } else { glass_march(march) } };
    let mut seen: Vec<u8> = Vec::new();
    let mut out = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        // Before the view's first layer-8 stage, or before its mirrors'
        // anchor where that is earlier (a pool's layer 15 in a view with
        // no layer 8).
        let anchors = stage.layer() == Some(LAYER) || super::lake::anchor(lakes, slot.view, i);
        if !anchors || !slot.slot.in_game_view() || seen.contains(&slot.view) {
            continue;
        }
        seen.push(slot.view);
        let Some(before) = i.checked_sub(1) else { continue };
        let Some(camera) = cameras.get(slot.view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        // The planar mirror answers a miss only with this view's own mirror
        // drawn before the pass: the target holds another view's, or the
        // last frame's, otherwise.
        let planar = copy && mirrored_before(ops, i, slot.view);
        let floor = floor_of(lakes, slot.view);
        let lakes = lakes_of(lakes, slot.view, &camera);
        let row = probe_of(probes, slot.view, &camera);
        out.push((before, *slot, Box::new(CopyStage { camera, rect, march, copy, planar, lakes, probe: row, floor }) as Box<dyn Stage>));
    }
    // A Halo 1 level's view with a probe and no layer 8 or water: the
    // stage goes where its probe is drawn, so the passes after it (its
    // sorted glass) read the probe's rows.
    for p in probes {
        if seen.contains(&p.view) {
            continue;
        }
        seen.push(p.view);
        let Some(camera) = cameras.get(p.view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let slot = SlotAt { slot: frame_types::Slot::Opaque, view: p.view };
        let planar = copy && mirrored_before(ops, p.at + 1, p.view);
        let floor = floor_of(lakes, p.view);
        let lakes = lakes_of(lakes, p.view, &camera);
        let row = probe_of(probes, p.view, &camera);
        out.push((p.at, slot, Box::new(CopyStage { camera, rect, march, copy, planar, lakes, probe: row, floor }) as Box<dyn Stage>));
    }
    out
}

/// The stage that writes a Halo 1 level's early rows
/// (docs/engine/native-render/h1-live-reflections.md, "The frame").
pub const EARLY_STAGE: &str = "reflection_view";

/// What one view's early rows hold ([`plan_early`]): the view under its
/// camera with no march steps ([`glass_march`]), no lake mirrors (none is
/// drawn yet), and its probe's rows where the cube was whole before this
/// frame (`ProbePlan::ready`), else none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EarlyRows {
    pub camera: RenderCamera,
    pub rect: (u32, u32, u32, u32),
    pub march: March,
    pub lakes: Lakes,
    pub probe: Probe,
}

/// Each probe's view's early rows, by the op they follow: the op before
/// the view's first stage, so every pass of the view drawn before its
/// faces and its `reflection_copy` (layer 3, the objects) reads the cube
/// the last frames left. A view whose first stage opens the frame has no
/// op to follow: it is named once and gets none, so its early readers
/// find no probe and read their cube.
pub(crate) fn early_rows(ops: &[FrameOp], cameras: &Cameras, march: March, probes: &[super::probe::ProbePlan]) -> Vec<(usize, SlotAt, EarlyRows)> {
    let mut out = Vec::new();
    for p in probes {
        let Some((first, slot)) = ops.iter().enumerate().find_map(|(i, op)| match op {
            FrameOp::Stage { slot, .. } if slot.view == p.view && slot.slot.in_game_view() => Some((i, *slot)),
            _ => None,
        }) else {
            continue;
        };
        let Some(before) = first.checked_sub(1) else {
            logging::error_once!(target: "native_render", "{EARLY_STAGE}: game view {}'s first stage opens the frame; its early rows are not written", p.view);
            continue;
        };
        let Some(camera) = cameras.get(p.view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let probe = if p.ready { Probe { eye: camera.position, drawn: true, centre: p.centre, radius: super::probe::RADIUS } } else { Probe::default() };
        let lakes = Lakes { eye_z: camera.position[2], distortion: shaders::psh::ssr::LAKE_DISTORTION, ..Lakes::default() };
        out.push((before, slot, EarlyRows { camera, rect, march: glass_march(march), lakes, probe }));
    }
    out
}

/// The `reflection_view` stages of a Halo 1 level's frame
/// (`FrameScene::halo1`) at Planar or Full: one per probe ([`early_rows`]),
/// each writing its view's rows into `view` (`super::Targets::early_view`).
/// None for a Halo 2 level or Retail, which plan no probe of this kind.
pub(crate) fn plan_early(
    ops: &[FrameOp],
    cameras: &Cameras,
    halo1: bool,
    march: March,
    probes: &[super::probe::ProbePlan],
    view: Option<&wgpu::Buffer>,
) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let Some(view) = view.filter(|_| halo1) else { return Vec::new() };
    early_rows(ops, cameras, march, probes)
        .into_iter()
        .map(|(at, slot, rows)| (at, slot, Box::new(EarlyStage { rows, view: view.clone() }) as Box<dyn Stage>))
        .collect()
}

/// Writes one view's early rows ([`EarlyRows`]) into the early uniform.
struct EarlyStage {
    rows: EarlyRows,
    view: wgpu::Buffer,
}

impl Stage for EarlyStage {
    fn name(&self) -> &'static str {
        EARLY_STAGE
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let r = &self.rows;
        let rect = texel_viewport(r.rect, t.size);
        let bytes = view_of(&r.camera, rect, r.march).to_bytes_all(&r.lakes, &r.probe);
        // Staged in the submission's arena: no buffer a frame.
        let (staging, at) = t.uploads.stage(&t.device, &t.queue, &bytes);
        let view = self.view.clone();
        StageWork::Encoded(ExternalEncoded {
            ranges: 1,
            draws: 0,
            passes: 0,
            commands: Box::new(move |encoder| encoder.copy_buffer_to_buffer(&staging, at, &view, 0, bytes.len() as u64)),
        })
    }
}

/// Game view `view`'s lake row from the frame's `lakes`: its mirrors'
/// heights by slot, how many, and the camera's height.
pub(crate) fn lakes_of(lakes: &[super::lake::LakeMirror], view: u8, camera: &RenderCamera) -> Lakes {
    let mut row = Lakes { eye_z: camera.position[2], distortion: shaders::psh::ssr::LAKE_DISTORTION, ..Lakes::default() };
    for m in lakes.iter().filter(|m| m.view == view && !m.floor && m.slot < shaders::psh::ssr::LAKES) {
        row.heights[m.slot] = m.height;
        row.count = row.count.max(m.slot as u32 + 1);
    }
    row
}

/// Game view `view`'s floor row from the frame's `lakes`: its floor
/// mirror's height and slot, drawn; none (the march, the probe and the
/// cube) where the view has no floor mirror.
pub(crate) fn floor_of(lakes: &[super::lake::LakeMirror], view: u8) -> Floor {
    match lakes.iter().find(|m| m.view == view && m.floor && m.slot < shaders::psh::ssr::LAKES) {
        Some(m) => Floor { height: m.height, slot: m.slot as u32, on: true, tolerance: shaders::psh::ssr::FLOOR_TOLERANCE },
        None => Floor::default(),
    }
}

/// Game view `view`'s probe rows: the frame's probe ([`super::probe`])
/// when one is drawn for that view, else none (the material's cube).
pub(crate) fn probe_of(probes: &[super::probe::ProbePlan], view: u8, camera: &RenderCamera) -> Probe {
    match probes.iter().find(|p| p.view == view) {
        Some(p) => Probe { eye: camera.position, drawn: true, centre: p.centre, radius: super::probe::RADIUS },
        None => Probe::default(),
    }
}

/// Whether the ocean's mirror of game view `view` is among the ops before
/// op `at`: its pass draws the planar target the view's marched passes
/// would fall back to.
pub(crate) fn mirrored_before(ops: &[FrameOp], at: usize, view: u8) -> bool {
    ops[..at.min(ops.len())].iter().any(|op| matches!(op, FrameOp::Mirror { view: v, .. } if *v == view))
}

/// `march` with no steps: the view a frame without copies writes, whose
/// marching passes find nothing and answer with the cube (and the glass
/// boost).
pub(crate) fn glass_march(march: March) -> March {
    March { steps: 0, ..march }
}

/// Whether `program` reads the march's resources (group 2): its cube
/// reflections are marked ([`crate::program::march_scope`]), or its water
/// reflection image ([`crate::program::pool_scope`]).
pub(crate) fn marches(program: &crate::program::MaterialProgram) -> bool {
    program.pixel_options.ssr != 0 || program.pixel_options.ssr_pool != 0
}

/// The march's bind group layout, one per device: what a marching
/// program's pipeline layout holds as group [`shaders::psh::ssr::GROUP`].
pub(crate) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    shared(device).layout.clone()
}

struct Shared {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    /// What a draw outside a frame with copies binds: a view of all
    /// zeros, whose march finds nothing, so the cube answers as retail's.
    nothing: wgpu::BindGroup,
    /// The probe's sampler: linear, mipmapped.
    sampler: wgpu::Sampler,
    /// The one-texel cube a group binds where no probe is drawn.
    no_probe: wgpu::TextureView,
}

static SHARED: std::sync::Mutex<Vec<std::sync::Arc<Shared>>> = std::sync::Mutex::new(Vec::new());

fn shared(device: &wgpu::Device) -> std::sync::Arc<Shared> {
    use shaders::psh::ssr::{COLOUR_BINDING, DEPTH_BINDING, LAKE_BINDINGS, PROBE_BINDING, PROBE_SAMPLER_BINDING, VIEW_BINDING};
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = all.iter().find(|s| &s.device == device) {
        return s.clone();
    }
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
    let texture = |sample_type| wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("reflection march"),
        entries: &[
            entry(COLOUR_BINDING, texture(wgpu::TextureSampleType::Float { filterable: false })),
            entry(DEPTH_BINDING, texture(wgpu::TextureSampleType::Depth)),
            entry(
                VIEW_BINDING,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(shaders::psh::ssr::UNIFORM_SIZE as u64),
                },
            ),
            entry(LAKE_BINDINGS[0], texture(wgpu::TextureSampleType::Float { filterable: true })),
            entry(LAKE_BINDINGS[1], texture(wgpu::TextureSampleType::Float { filterable: true })),
            entry(
                PROBE_BINDING,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::Cube,
                    multisampled: false,
                },
            ),
            entry(PROBE_SAMPLER_BINDING, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ],
    });
    let texel = |label, format: wgpu::TextureFormat| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor {
                aspect: if format.has_depth_aspect() { wgpu::TextureAspect::DepthOnly } else { wgpu::TextureAspect::All },
                ..Default::default()
            })
    };
    let colour = texel("reflection march: no colour", super::targets::COLOUR_FORMAT);
    let depth = texel("reflection march: no depth", super::targets::DEPTH_FORMAT);
    let view = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("reflection march: no view"),
        size: shaders::psh::ssr::UNIFORM_SIZE as u64,
        usage: wgpu::BufferUsages::UNIFORM,
        mapped_at_creation: false,
    });
    let no_probe = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("reflection march: no probe"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: super::targets::COLOUR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("reflection probe"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let nothing = group_of(device, &layout, &colour, &depth, &view, [&colour, &colour], (&no_probe, &sampler));
    let made = std::sync::Arc::new(Shared { device: device.clone(), layout, nothing, sampler, no_probe });
    all.push(made.clone());
    made
}

fn group_of(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    colour: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    view: &wgpu::Buffer,
    mirrors: [&wgpu::TextureView; 2],
    probe: (&wgpu::TextureView, &wgpu::Sampler),
) -> wgpu::BindGroup {
    use shaders::psh::ssr::{COLOUR_BINDING, DEPTH_BINDING, LAKE_BINDINGS, PROBE_BINDING, PROBE_SAMPLER_BINDING, VIEW_BINDING};
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("reflection march"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: COLOUR_BINDING, resource: wgpu::BindingResource::TextureView(colour) },
            wgpu::BindGroupEntry { binding: DEPTH_BINDING, resource: wgpu::BindingResource::TextureView(depth) },
            wgpu::BindGroupEntry { binding: VIEW_BINDING, resource: view.as_entire_binding() },
            wgpu::BindGroupEntry { binding: LAKE_BINDINGS[0], resource: wgpu::BindingResource::TextureView(mirrors[0]) },
            wgpu::BindGroupEntry { binding: LAKE_BINDINGS[1], resource: wgpu::BindingResource::TextureView(mirrors[1]) },
            wgpu::BindGroupEntry { binding: PROBE_BINDING, resource: wgpu::BindingResource::TextureView(probe.0) },
            wgpu::BindGroupEntry { binding: PROBE_SAMPLER_BINDING, resource: wgpu::BindingResource::Sampler(probe.1) },
        ],
    })
}

thread_local! {
    /// The group the stage recording on this thread binds ([`bind`]).
    static CURRENT: std::cell::RefCell<Option<wgpu::BindGroup>> = const { std::cell::RefCell::new(None) };
}

/// Holds [`bind`]'s group until it is dropped.
pub struct Bound(Option<wgpu::BindGroup>);

impl Drop for Bound {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = self.0.take());
    }
}

/// Until the result is dropped, the marching programs the stage recording
/// on this thread draws bind `t`'s copies (`ExternalAttachments::reflections`).
/// A frame without copies (Reflections below Full) binds a view that finds
/// nothing.
pub fn bind(t: &ExternalAttachments) -> Bound {
    let group = t.reflections.as_ref().map(|c| {
        let s = shared(&t.device);
        group_of(&t.device, &s.layout, &c.colour, &c.depth, &c.view, [&c.mirrors[0], &c.mirrors[1]], (&c.probe, &s.sampler))
    });
    Bound(CURRENT.with(|c| std::mem::replace(&mut *c.borrow_mut(), group)))
}

/// The group a pass that reads the frame's reflections itself binds
/// (the water, `crate::water::gpu`): `t`'s copies, mirrors and probe,
/// else a view that finds nothing.
pub(crate) fn group_for(t: &ExternalAttachments) -> wgpu::BindGroup {
    let s = shared(&t.device);
    match &t.reflections {
        Some(c) => group_of(&t.device, &s.layout, &c.colour, &c.depth, &c.view, [&c.mirrors[0], &c.mirrors[1]], (&c.probe, &s.sampler)),
        None => s.nothing.clone(),
    }
}

/// The one-texel cube a frame's copies bind where it draws no probe
/// (`ReflectionCopies::probe`): the probe row's `drawn` of 0 never reads
/// it.
pub(crate) fn no_probe(device: &wgpu::Device) -> wgpu::TextureView {
    shared(device).no_probe.clone()
}

/// What the rows a stage's marked draws bind hold
/// ([`rows_scope`]): a drawn probe, lake mirrors. Neither (the default)
/// reads the material's cube.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rows {
    pub probe: bool,
    pub mirror: bool,
}

/// What a marked draw's rows offered it where the march finds nothing,
/// as `render.stats` counts them (`reflections.marked_draws`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkedDraws {
    /// The rows held a drawn probe.
    pub probe: u64,
    /// The rows held the view's lake mirrors and no probe.
    pub mirror: u64,
    /// No rows (the group of all zeros, Retail), or rows with neither:
    /// the material's cube.
    pub cube: u64,
}

thread_local! {
    /// The rows the stage recording on this thread binds ([`rows_scope`]).
    static ROWS: std::cell::Cell<Rows> = const { std::cell::Cell::new(Rows { probe: false, mirror: false }) };
}

static MARKED: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// Holds [`rows_scope`]'s value until it is dropped.
pub(crate) struct RowsScope(Rows);

impl Drop for RowsScope {
    fn drop(&mut self) {
        ROWS.set(self.0);
    }
}

/// Until the result is dropped, the stage recording on this thread binds
/// rows holding `rows` (the walk's note of what it gave the stage's
/// `ExternalAttachments::reflections`), which [`bound`] counts its marked
/// draws by.
pub(crate) fn rows_scope(rows: Rows) -> RowsScope {
    RowsScope(ROWS.replace(rows))
}

/// The marked draws made since the start, by what their rows offered
/// ([`MarkedDraws`]): `render.stats`' `reflections.marked_draws`.
pub fn marked_draws() -> MarkedDraws {
    use std::sync::atomic::Ordering::Relaxed;
    MarkedDraws { probe: MARKED[0].load(Relaxed), mirror: MARKED[1].load(Relaxed), cube: MARKED[2].load(Relaxed) }
}

fn count_marked(stage_bound: bool) {
    let rows = if stage_bound { ROWS.get() } else { Rows::default() };
    let n = if rows.probe {
        0
    } else if rows.mirror {
        1
    } else {
        2
    };
    MARKED[n].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The group a program that marches draws with when no stage binds one
/// ([`bound`]): a view that finds nothing. Made with the program.
pub(crate) fn no_march(device: &wgpu::Device) -> wgpu::BindGroup {
    shared(device).nothing.clone()
}

/// The march's group of a draw of a program whose `fallback` is
/// [`no_march`] (`None` for a program that does not march), for its
/// packet: the stage's ([`bind`]), else the fallback.
pub(crate) fn bound(fallback: Option<&wgpu::BindGroup>) -> Option<gfx::BoundGroup> {
    let fallback = fallback?;
    let current = CURRENT.with(|c| c.borrow().clone());
    count_marked(current.is_some());
    let group = current.unwrap_or_else(|| fallback.clone());
    Some(gfx::BoundGroup::new(shaders::psh::ssr::GROUP, group))
}

/// The march's view for `camera` drawing the viewport `rect` (target
/// texels): its basis takes a world direction to view space, its
/// projection is the one the passes draw with, and the depth copy holds
/// `w / far` ([`frame_scene::w_depth`]).
pub fn view_of(camera: &RenderCamera, rect: [f32; 4], march: March) -> View {
    let m = camera.view();
    let p = camera.projection();
    View {
        // `view` looks down -z: the forward row is the third, negated.
        basis: [
            [m[0][0], m[1][0], m[2][0]],
            [m[0][1], m[1][1], m[2][1]],
            [-m[0][2], -m[1][2], -m[2][2]],
        ],
        tangent: [1.0 / p[0][0], 1.0 / p[1][1]],
        centre: [p[2][0], p[2][1]],
        depth_scale: camera.far,
        rect,
        near: camera.near,
        march,
    }
}

struct CopyStage {
    camera: RenderCamera,
    rect: (u32, u32, u32, u32),
    march: March,
    /// Whether the scene is copied (Reflections: Full) or only the view written.
    copy: bool,
    /// Whether the planar mirror answers where the march misses
    /// ([`March::planar`]): Full, with this view's mirror drawn first.
    planar: bool,
    /// The view's lake mirrors ([`lakes_of`]).
    lakes: Lakes,
    /// The view's probe rows ([`probe_of`]).
    probe: Probe,
    /// The view's floor mirror row ([`floor_of`]).
    floor: Floor,
}

impl Stage for CopyStage {
    fn name(&self) -> &'static str {
        COPY_STAGE
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encode_on(t).unwrap_or_else(|why| {
            logging::error_once!(target: "native_render", "reflection copy: {why}; the march finds nothing");
            nothing()
        }))
    }
}

impl CopyStage {
    fn encode_on(&self, t: &ExternalAttachments) -> Result<ExternalEncoded, &'static str> {
        let copies = t.reflections.clone().ok_or("the frame has no copies for these attachments")?;
        let (colour, depth) = (t.color.texture().clone(), t.depth.texture().clone());
        let extent = colour.size();
        if self.copy {
            if depth.size() != extent || copies.colour_texture.size() != extent || copies.depth_texture.size() != extent {
                return Err("the attachments are not the scene's size");
            }
            if colour.format() != copies.colour_texture.format() || depth.format() != copies.depth_texture.format() {
                return Err("the attachments are not the scene's formats");
            }
        }
        let copy = self.copy;
        let rect = texel_viewport(self.rect, t.size);
        let bytes = view_of(&self.camera, rect, March { planar: self.planar, ..self.march }).to_bytes_full(&self.lakes, &self.probe, &self.floor);
        // Staged in the submission's arena: no buffer a frame.
        let (staging, at) = t.uploads.stage(&t.device, &t.queue, &bytes);
        Ok(ExternalEncoded {
            ranges: 1,
            draws: 0,
            passes: 0,
            commands: Box::new(move |encoder| {
                if copy {
                    encoder.copy_texture_to_texture(colour.as_image_copy(), copies.colour_texture.as_image_copy(), extent);
                    encoder.copy_texture_to_texture(depth.as_image_copy(), copies.depth_texture.as_image_copy(), extent);
                }
                encoder.copy_buffer_to_buffer(&staging, at, &copies.view, 0, bytes.len() as u64);
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_types::{Slot, TargetRef};

    struct Probe(Option<u8>);
    impl Stage for Probe {
        fn name(&self) -> &'static str {
            "probe"
        }
        fn layer(&self) -> Option<u8> {
            self.0
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(slot: Slot, view: u8, layer: Option<u8>) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Probe(layer)) }
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    fn cameras() -> Cameras {
        Cameras { eye_view: false, views: vec![(0, camera()), (1, camera())], sealed: Vec::new(), fog: Vec::new(), aux: Vec::new(), counts: Default::default() }
    }

    fn full() -> RenderOptions {
        RenderOptions { reflections: Reflections::Full, ..Default::default() }
    }

    /// Each view's copy is the op before its first layer-8 stage, once.
    #[test]
    fn a_view_is_copied_before_its_first_layer_8_stage() {
        let ops = vec![
            stage(Slot::Opaque, 0, Some(7)),
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            stage(Slot::Opaque, 0, Some(8)),
            stage(Slot::Opaque, 0, Some(8)),
            stage(Slot::Opaque, 1, Some(7)),
            stage(Slot::Opaque, 1, Some(8)),
            stage(Slot::Transparents, 0, Some(8)),
        ];
        let planned = plan(&ops, &cameras(), full(), March::default(), &[], &[]);
        let at: Vec<(usize, u8)> = planned.iter().map(|(i, s, _)| (*i, s.view)).collect();
        assert_eq!(at, [(1, 0), (4, 1)]);
        assert!(planned.iter().all(|(_, _, s)| s.name() == COPY_STAGE));
    }

    /// Nothing is planned for Retail or Planar, for a stage that is not a
    /// layer, for another layer, a layer 8 that opens the frame, or a view
    /// without a camera.
    #[test]
    fn only_full_plans_a_copy_and_only_before_layer_8() {
        let ops = vec![stage(Slot::Opaque, 0, Some(7)), stage(Slot::Opaque, 0, None), stage(Slot::Opaque, 0, Some(8))];
        for reflections in [Reflections::Retail, Reflections::Planar] {
            let options = RenderOptions { reflections, ..Default::default() };
            assert!(plan(&ops, &cameras(), options, March::default(), &[], &[]).is_empty());
        }
        assert_eq!(plan(&ops, &cameras(), full(), March::default(), &[], &[]).len(), 1);
        assert!(plan(&[stage(Slot::Opaque, 0, Some(7))], &cameras(), full(), March::default(), &[], &[]).is_empty());
        assert!(plan(&[stage(Slot::Opaque, 0, Some(8))], &cameras(), full(), March::default(), &[], &[]).is_empty(), "no op before it");
        assert!(plan(&ops, &Cameras { eye_view: false, views: Vec::new(), sealed: Vec::new(), fog: Vec::new(), aux: Vec::new(), counts: Default::default() }, full(), March::default(), &[], &[]).is_empty());
    }

    /// The mirror a view's marched passes fall back to is its own and
    /// before them: another view's, or one after the pass, is not.
    #[test]
    fn the_planar_mirror_is_this_views_and_before_the_pass() {
        let mirror = |view| FrameOp::Mirror { view, words: Box::new([0; 48]), height: 1.0 };
        let ops = vec![stage(Slot::Opaque, 0, Some(7)), mirror(0), stage(Slot::Opaque, 0, Some(8)), mirror(1)];
        assert!(mirrored_before(&ops, 2, 0), "view 0's mirror precedes its layer 8");
        assert!(!mirrored_before(&ops, 2, 1), "view 1's mirror is another view's");
        assert!(!mirrored_before(&ops, 1, 0), "a mirror at the op is not before it");
        assert!(!mirrored_before(&ops, 3, 1), "view 1's mirror is after the pass");
        assert!(mirrored_before(&ops, 99, 1), "ops past the end are all the ops");
        // The plan still copies the view once, with or without the mirror.
        assert_eq!(plan(&ops, &cameras(), full(), March::default(), &[], &[]).len(), 1);
    }

    /// A frame with lake mirrors plans the stage under Planar for every
    /// view that draws layer 8, with no march steps; each view's lake row
    /// holds its own mirrors.
    #[test]
    fn lakes_plan_a_view_only_stage_for_every_view() {
        use super::super::lake::LakeMirror;
        let ops = vec![stage(Slot::Opaque, 0, Some(7)), stage(Slot::Opaque, 0, Some(8)), stage(Slot::Opaque, 1, Some(7)), stage(Slot::Opaque, 1, Some(8))];
        let lakes = [LakeMirror { at: 0, view: 0, slot: 0, height: 2.0, filtered: false, floor: false }, LakeMirror { at: 0, view: 0, slot: 1, height: -1.0, filtered: false, floor: false }];
        let planar = RenderOptions { reflections: Reflections::Planar, ..Default::default() };
        assert_eq!(plan(&ops, &cameras(), planar, March::default(), &lakes, &[]).len(), 2, "both views");
        assert!(plan(&ops, &cameras(), planar, March::default(), &[], &[]).is_empty());
        let c = camera();
        let row = lakes_of(&lakes, 0, &c);
        assert_eq!((row.heights, row.count, row.eye_z), ([2.0, -1.0], 2, c.position[2]));
        assert_eq!(lakes_of(&lakes, 1, &c).count, 0, "view 1 has none");
    }

    /// A floor mirror is the view's floor row, not a lake: the lake row's
    /// count and heights are the water's alone, and the floor row names
    /// the slot after them. A view with none has the default row.
    #[test]
    fn a_floor_mirror_is_the_floor_row_and_not_a_lake() {
        use super::super::lake::LakeMirror;
        let lakes = [
            LakeMirror { at: 0, view: 0, slot: 0, height: -2.0, filtered: false, floor: false },
            LakeMirror { at: 0, view: 0, slot: 1, height: 0.5, filtered: false, floor: true },
        ];
        let row = lakes_of(&lakes, 0, &camera());
        assert_eq!((row.heights[0], row.count), (-2.0, 1), "the water alone: {row:?}");
        let floor = floor_of(&lakes, 0);
        assert_eq!(floor, Floor { height: 0.5, slot: 1, on: true, tolerance: shaders::psh::ssr::FLOOR_TOLERANCE });
        assert_eq!(floor_of(&lakes, 1), Floor::default(), "view 1 has none");
        assert_eq!(floor_of(&lakes[..1], 0), Floor::default(), "water alone is no floor");
    }

    /// A view whose pool (layer 15) is mirrored and that draws no layer 8
    /// gets its stage before the pool's, where its mirror is drawn.
    #[test]
    fn a_pool_with_no_layer_8_plans_the_stage_before_the_pool() {
        use super::super::lake::LakeMirror;
        let ops = vec![stage(Slot::Opaque, 0, Some(7)), stage(Slot::Opaque, 0, Some(15))];
        let lakes = [LakeMirror { at: 0, view: 0, slot: 0, height: 2.0, filtered: false, floor: false }];
        let planar = RenderOptions { reflections: Reflections::Planar, ..Default::default() };
        let planned = plan(&ops, &cameras(), planar, March::default(), &lakes, &[]);
        assert_eq!(planned.iter().map(|(at, slot, _)| (*at, slot.view)).collect::<Vec<_>>(), [(0, 0)]);
        assert!(plan(&ops, &cameras(), planar, March::default(), &[], &[]).is_empty(), "no mirror, no stage");
    }

    /// With Glamour On and Reflections below Full the stage is planned to
    /// write the view only, with no steps and the glass boost; Full keeps
    /// its march; the row Off plans nothing.
    #[test]
    fn glamour_plans_a_view_only_stage_without_the_march() {
        let ops = vec![stage(Slot::Opaque, 0, Some(7)), stage(Slot::Opaque, 0, Some(8))];
        let glamour = RenderOptions { glamour: Glamour::On, ..Default::default() };
        assert_eq!(plan(&ops, &cameras(), glamour, March::default(), &[], &[]).len(), 1);
        assert!(plan(&ops, &cameras(), RenderOptions { glamour: Glamour::Off, ..glamour }, March::default(), &[], &[]).is_empty());
        assert_eq!(glass_march(March::default()).steps, 0);
        assert_eq!(glass_march(March::default()).glass, March::default().glass);
    }

    fn probe_plan(at: usize, view: u8, ready: bool) -> super::super::probe::ProbePlan {
        super::super::probe::ProbePlan { at, view, centre: [4.0, 5.0, 6.0], camera: camera(), faces: vec![0, 1], ready }
    }

    /// A Halo 1 level's early rows go before each probed view's first
    /// stage, with no march steps and no lake rows; the probe's rows only
    /// where the cube was whole before the frame. A view whose first stage
    /// opens the frame gets none.
    #[test]
    fn the_early_stage_precedes_the_views_first_stage_and_writes_no_march() {
        let ops = vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            stage(Slot::Opaque, 0, Some(3)),
            stage(Slot::Opaque, 0, Some(8)),
            stage(Slot::Opaque, 1, Some(3)),
            stage(Slot::Opaque, 1, Some(8)),
        ];
        let probes = [probe_plan(1, 0, true), probe_plan(3, 1, false)];
        let rows = early_rows(&ops, &cameras(), March::default(), &probes);
        assert_eq!(rows.iter().map(|(at, slot, _)| (*at, slot.view)).collect::<Vec<_>>(), [(0, 0), (2, 1)]);
        for (_, _, r) in &rows {
            assert_eq!(r.march.steps, 0, "no march");
            assert_eq!(r.lakes.count, 0, "no lake mirror is drawn yet");
        }
        assert_eq!((rows[0].2.probe.drawn, rows[0].2.probe.centre), (true, [4.0, 5.0, 6.0]), "a whole cube");
        assert!(!rows[1].2.probe.drawn, "a new cube is not read before its faces");
        assert!(early_rows(&ops[1..], &cameras(), March::default(), &probes[..1]).is_empty(), "the view's first stage opens the frame");
        assert!(plan_early(&ops, &cameras(), false, March::default(), &probes, None).is_empty(), "Halo 2");
    }

    /// Retail plans no probe, so no early rows and no stage of the
    /// probe's; at Planar a Halo 1 level's probed views get the late rows
    /// too, with no copy and no march steps, also a view with no layer 8
    /// (at its probe's op).
    #[test]
    fn probes_plan_the_late_rows_at_planar_and_retail_plans_none() {
        let ops = vec![stage(Slot::Opaque, 0, Some(3)), stage(Slot::Opaque, 0, Some(8)), stage(Slot::Opaque, 1, Some(3)), stage(Slot::Opaque, 1, Some(15))];
        let retail = RenderOptions::default();
        assert!(plan(&ops, &cameras(), retail, March::default(), &[], &[]).is_empty());
        assert!(early_rows(&ops, &cameras(), March::default(), &[]).is_empty());
        let planar = RenderOptions { reflections: Reflections::Planar, ..Default::default() };
        let probes = [probe_plan(0, 0, true), probe_plan(2, 1, true)];
        let planned = plan(&ops, &cameras(), planar, March::default(), &[], &probes);
        assert_eq!(planned.iter().map(|(at, slot, s)| (*at, slot.view, s.name())).collect::<Vec<_>>(), [(0, 0, COPY_STAGE), (2, 1, COPY_STAGE)]);
        let row = probe_of(&probes, 1, &camera());
        assert!(row.drawn && row.centre == [4.0, 5.0, 6.0]);
        assert!(!probe_of(&probes, 2, &camera()).drawn);
    }

    /// The march's basis is the camera's: a world direction along the
    /// forward axis is view-space depth, up is up, and the camera's left
    /// is -x.
    #[test]
    fn the_basis_takes_world_directions_to_the_camera() {
        let v = view_of(&camera(), [0.0, 0.0, 640.0, 480.0], March::default());
        let apply = |d: [f32; 3]| v.basis.map(|row| row[0] * d[0] + row[1] * d[1] + row[2] * d[2]);
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(near(apply([1.0, 0.0, 0.0]), [0.0, 0.0, 1.0]), "forward is depth");
        assert!(near(apply([0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]), "world up is view up");
        assert!(near(apply([0.0, 1.0, 0.0]), [-1.0, 0.0, 0.0]), "the camera's left is -x");
        let t = (70f32.to_radians() * 0.5).tan();
        assert!((v.tangent[1] - t).abs() < 1e-5 && (v.tangent[0] - t * 4.0 / 3.0).abs() < 1e-5);
        assert_eq!((v.depth_scale, v.near, v.centre), (1024.0, 0.0625, [0.0, 0.0]));
    }

    /// The march's projection agrees with the camera's: a point the view
    /// projects to the screen's edge is where the march puts it.
    #[test]
    fn the_march_projects_where_the_camera_does() {
        let c = camera();
        let v = view_of(&c, [0.0, 0.0, 640.0, 480.0], March::default());
        let p = [11.0, 2.0 - 10.0 * v.tangent[0] * 0.5, 3.0 + 10.0 * v.tangent[1] * 0.25];
        let clip = frame_scene::transform(&c.view_projection(), [p[0], p[1], p[2], 1.0]);
        let view_p = v.basis.map(|row| row[0] * (p[0] - 1.0) + row[1] * (p[1] - 2.0) + row[2] * (p[2] - 3.0));
        let ndc = [view_p[0] / (view_p[2] * v.tangent[0]) - v.centre[0], view_p[1] / (view_p[2] * v.tangent[1]) - v.centre[1]];
        assert!((ndc[0] - clip[0] / clip[3]).abs() < 1e-5, "{ndc:?} {clip:?}");
        assert!((ndc[1] - clip[1] / clip[3]).abs() < 1e-5, "{ndc:?} {clip:?}");
        assert!((view_p[2] - clip[3]).abs() < 1e-4, "w is the view depth");
    }
}
