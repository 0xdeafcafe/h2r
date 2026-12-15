//! The planar mirrors (docs/engine/native-render/post/graphics-options.md, "Reflections"):
//! with Reflections at Planar or Full the view's opaque world and objects
//! are drawn again under the view's camera reflected about a water plane.
//! The ocean's (`render_bridge::water_end::ocean::reflection`) draws into
//! target `0x15`, before its sky; a lake's ([`super::lake`]) into a
//! target of the view's size, with the sky.
//!
//! The view is the retail one with three changes ([`inputs`]):
//!
//! - `c[0..12]` are the mirrored view's words: the view's own as the walk
//!   draws it (a display frame's blend, a VR eye) reflected about the
//!   plane ([`reflected`]); for the ocean on the screen block the
//!   reflection's `0x00012fa0` made for target `0x15` ([`ocean_words`]).
//! - `c[2]`, the z row, is a clip-plane row: the world's side of the water
//!   plane at `height` is z in `[0, w]`. The programs are W-buffered, so
//!   their z only clips (`shaders::vsh`, `xvs_fixup`); this makes that clip
//!   the oblique near plane, and the depth stays w. The range's start is
//!   [`OBLIQUE_LO`], the flag the vertex stage reads. The program's
//!   epilogue leaves the row as window z (`z c[10].z / w`), which the
//!   vertex stage takes back to the row before the clip.
//! - Winding is reversed (the camera's basis is mirrored), which
//!   [`flip_winding`] turns for the stage's cull.
//!
//! The clip row is `g / 4 * (0, 0, 1, -height)`: `g` is the w row's
//! length (depth units a world unit adds), so z is a quarter of the
//! distance above the plane in depth units. A point above the plane seen
//! by the mirrored camera (below the plane) is at least that far along
//! the view's depth w, so z stays under w for any field of view under
//! about 150 degrees and the far side of the clip is the range's own.

use frame_scene::Mat4;

use crate::program::ViewInputs;

/// The W-buffer range start that marks an oblique clip: no real range
/// starts below 0. `xvs_fixup` takes z from the program's z row for it.
pub const OBLIQUE_LO: f32 = -1.0;

/// The reflection target's size in guest pixels (`0x15`, 512 by 256).
pub const GUEST: (u32, u32) = (512, 256);

/// The name `render.target`'s `stage` takes for the ocean's mirror: read
/// after it, the bound target (`game:0x15`) holds the world and objects
/// the mirror drew, before the reflection's sky (`sky_reflection`).
pub const MIRROR_STAGE: &str = "ocean_mirror";

/// The share of the distance above the plane z is (see the module).
const SHARE: f32 = 0.25;

/// `request` (the view's inputs on the mirror's target) as the mirrored
/// view gives them: `words` for `c[0..12]`, the clip row for `c[2]`, the
/// guest size `guest` (the ocean's reflection target's, [`GUEST`]; `None`
/// keeps the view's, a lake's) and the oblique range.
pub fn inputs(request: &ViewInputs, words: &[u32; 48], height: f32, guest: Option<(u32, u32)>) -> ViewInputs {
    let mut view = *request;
    for (register, row) in view.constants.iter_mut().zip(words.chunks_exact(4)) {
        *register = std::array::from_fn(|i| f32::from_bits(row[i]));
    }
    view.constants[2] = clip_row(&view.constants[3], height);
    view.guest_size = guest.unwrap_or(request.guest_size);
    let hi = request.w_clip.map_or(request.z_scale, |(range, _)| range[1]);
    view.w_clip = Some(([OBLIQUE_LO, hi], false));
    view
}

/// `request` (the view's inputs on a probe face's target) as a face of
/// the live environment probe gives them (`super::probe`): `words` for
/// `c[0..12]` (the face camera's rows, basis, position and viewport), the
/// face's guest size `guest`, the view's own W-buffer range and fog. No
/// clip plane and no turn: the face camera is an ordinary one.
pub fn probe_inputs(request: &ViewInputs, words: &[u32; 48], guest: (u32, u32)) -> ViewInputs {
    let mut view = *request;
    for (register, row) in view.constants.iter_mut().zip(words.chunks_exact(4)) {
        *register = std::array::from_fn(|i| f32::from_bits(row[i]));
    }
    view.guest_size = guest;
    view.eye_view = false;
    view
}

/// Whether a stage's replay under `view` draws with its winding turned:
/// a mirror's view, whose range starts at [`OBLIQUE_LO`] ([`inputs`]);
/// not a probe face's ([`probe_inputs`]).
pub fn turned(view: &ViewInputs) -> bool {
    view.w_clip.is_some_and(|(range, _)| range[0] == OBLIQUE_LO)
}

/// A replay of the view's stages that [`Stage::mirrors`](crate::stage::Stage::mirrors)
/// on other targets, under another view ([`crate::stage::Stage::record_mirrored`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Replay<'a> {
    /// A planar mirror (the ocean's, a lake's): the mirrored `words`, the
    /// water's `height`, the guest size ([`inputs`]).
    Mirror { words: &'a [u32; 48], height: f32, guest: Option<(u32, u32)>, scissor: Option<gfx::ScissorRect> },
    /// A face of the live environment probe ([`probe_inputs`]).
    Probe { words: &'a [u32; 48], guest: (u32, u32) },
}

impl Replay<'_> {
    /// The replay's view of `request`, the view's own inputs.
    pub(crate) fn inputs(&self, request: &ViewInputs) -> ViewInputs {
        match *self {
            Replay::Mirror { words, height, guest, .. } => inputs(request, words, height, guest),
            Replay::Probe { words, guest } => probe_inputs(request, words, guest),
        }
    }
}

/// The view volume of the mirrored view `words` (`c[0..12]`): the four
/// sides and the front of its x, y and w rows (`-w <= x, y <= w`, `w >=
/// 0`, as [`crate::cull::Frustum::sides`]; the programs' own depth range
/// is the clip), and the water's side of the plane at `height`. What
/// the world's and the objects' parts are chosen by for the mirror: the
/// view's own volume lacks what the mirrored camera sees (looking down
/// drops the walls above the screen).
pub fn frustum(words: &[u32; 48], height: f32) -> crate::cull::Frustum {
    let row = |r: usize| -> [f32; 4] { std::array::from_fn(|i| f32::from_bits(words[4 * r + i])) };
    let (x, y, w) = (row(0), row(1), row(3));
    let add = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|i| a[i] + b[i]) };
    let sub = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|i| a[i] - b[i]) };
    crate::cull::Frustum {
        planes: [add(w, x), sub(w, x), add(w, y), sub(w, y), w, [0.0, 0.0, 1.0, -height]],
    }
}

/// [`frustum`] of a mirrored view's inputs ([`inputs`]): the sides and
/// front of its x, y and w rows, and its clip row `c[2]` (the water's
/// side of the plane). What a stage drawing in a mirror culls its parts
/// and objects by.
pub fn frustum_of(view: &ViewInputs) -> crate::cull::Frustum {
    let c = &view.constants;
    let (x, y, w) = (c[0], c[1], c[3]);
    let add = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|i| a[i] + b[i]) };
    let sub = |a: [f32; 4], b: [f32; 4]| -> [f32; 4] { std::array::from_fn(|i| a[i] - b[i]) };
    crate::cull::Frustum { planes: [add(w, x), sub(w, x), add(w, y), sub(w, y), w, c[2]] }
}

/// Tighten the four side planes to the pixels a mirror can contribute.
/// c10 and c11 map clip coordinates to the guest viewport, including
/// split-screen offsets. Convert the attachment scissor back to that
/// space. One guest pixel covers raster rounding and the half-pixel shift.
pub fn frustum_in(view: &ViewInputs, size: (u32, u32), rect: gfx::ScissorRect) -> crate::cull::Frustum {
    let mut frustum = frustum_of(view);
    let c = &view.constants;
    for (axis, start, length, guest, physical) in [
        (0, rect.x, rect.width, view.guest_size.0, size.0),
        (1, rect.y, rect.height, view.guest_size.1, size.1),
    ] {
        let (scale, offset) = (c[10][axis], c[11][axis]);
        if physical == 0 || guest == 0 || !scale.is_finite() || !offset.is_finite() || scale == 0.0 {
            continue;
        }
        let ratio = guest as f32 / physical as f32;
        let a = (start as f32 * ratio - 1.0 - offset) / scale;
        let b = (start.saturating_add(length) as f32 * ratio + 1.0 - offset) / scale;
        // A negative viewport scale (normally Y) exchanges the two sides.
        let lo = a.min(b).max(-1.0);
        let hi = a.max(b).min(1.0);
        frustum.planes[2 * axis] = std::array::from_fn(|i| c[axis][i] - lo * c[3][i]);
        frustum.planes[2 * axis + 1] = std::array::from_fn(|i| hi * c[3][i] - c[axis][i]);
    }
    frustum
}

/// The reflection about the plane `z = height`, column-major.
fn reflection(height: f32) -> Mat4 {
    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 0.0, 2.0 * height, 1.0]]
}

/// `row` (a clip row over world points) applied after `m`: `row · m`.
fn row_times(row: [f32; 4], m: &Mat4) -> [f32; 4] {
    std::array::from_fn(|j| (0..4).map(|k| row[k] * m[j][k]).sum())
}

/// The view's own `c[0..12]` (`constants`, as the frame graph gives the
/// view's stages) reflected about the plane `z = height`: the words of a
/// lake's mirror. The clip rows `c[0..3]` take the reflected point
/// (`row · M`), the camera's basis `c[4..6]` turns its world z, its
/// position `c[7]` is its reflection, and the viewport `c[8..11]` is the
/// view's. The mirrored camera is the view's as drawn: a display frame's
/// blend, each VR eye its own.
pub fn reflected(constants: &[[f32; 4]], height: f32) -> [u32; 48] {
    let m = reflection(height);
    let mut c: [[f32; 4]; 12] = std::array::from_fn(|r| constants.get(r).copied().unwrap_or([0.0; 4]));
    for row in &mut c[0..4] {
        *row = row_times(*row, &m);
    }
    for row in &mut c[4..7] {
        row[2] = -row[2];
    }
    c[7][2] = 2.0 * height - c[7][2];
    let mut words = [0u32; 48];
    for (w, v) in words.iter_mut().zip(c.iter().flatten()) {
        *w = v.to_bits();
    }
    words
}

/// The ocean's mirrored view: `view` (the view's `c[0..12]` as the walk
/// draws it) reflected about the plane at `height` ([`reflected`]), on
/// the screen block `c[8..12]` of `words`, the ones the reflection's
/// `0x00012fa0` made for target `0x15`'s 512 by 256 window, which the
/// water's fetch of the target is made for.
///
/// The guest's own rows are not the view's reflection. `0x0003bd00`
/// negates the world-z column of the camera's world-to-view matrix (the
/// rotation's reflection) but sets only its third translation word, to
/// `2h - t` (`render_bridge::water_end::ocean::reflection::mirrored`),
/// where a reflection about `z = h` adds `2h` times that column to all
/// three. Its image is the world reflected about another plane, one that
/// moves with the camera. Retail draws only the sky there, far enough
/// not to show it; the world is not.
pub fn ocean_words(view: &[[f32; 4]], words: &[u32; 48], height: f32) -> [u32; 48] {
    let mut out = reflected(view, height);
    out[32..].copy_from_slice(&words[32..]);
    out
}

/// The z row for the plane at world height `height`, given the w row
/// `w`: z is [`SHARE`] of the height above the plane, in depth units.
pub fn clip_row(w: &[f32; 4], height: f32) -> [f32; 4] {
    let g = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    let k = g * SHARE;
    [0.0, 0.0, k, -k * height]
}

/// `winding` with its turn: a mirrored view's front faces are the other
/// winding's.
pub fn flip_winding(winding: wgpu::FrontFace) -> wgpu::FrontFace {
    match winding {
        wgpu::FrontFace::Cw => wgpu::FrontFace::Ccw,
        wgpu::FrontFace::Ccw => wgpu::FrontFace::Cw,
    }
}

/// Which mirror a replay drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ocean,
    Lake,
    /// A view's reflective floor ([`super::lake::LakeMirror::floor`]),
    /// counted with the lakes.
    Floor,
}

/// What a mirror's replay of the world and objects drew: each stage's
/// name and its draws.
#[derive(Default)]
struct Drew {
    stages: Vec<(&'static str, u64)>,
}

/// Each mirror kind's last replay: 0 none yet, 1 it drew, 2 it drew
/// nothing. A change is logged, so an empty mirror is never silent.
static LAST: [std::sync::atomic::AtomicU8; 3] =
    [std::sync::atomic::AtomicU8::new(0), std::sync::atomic::AtomicU8::new(0), std::sync::atomic::AtomicU8::new(0)];

impl Drew {
    fn add(&mut self, stage: &'static str, draws: u64) {
        self.stages.push((stage, draws));
    }

    fn total(&self) -> u64 {
        self.stages.iter().map(|(_, n)| n).sum()
    }

    /// `name draws, ...`, or `no stage that mirrors`.
    fn list(&self) -> String {
        if self.stages.is_empty() {
            return "no stage that mirrors".to_owned();
        }
        self.stages.iter().map(|(name, n)| format!("{name} {n}")).collect::<Vec<_>>().join(", ")
    }

    /// Counts the replay (`timeline::native::Mirror`) and logs when the
    /// mirror goes from drawing to drawing nothing, or back: the stages'
    /// draws, the water's height and the mirrored camera's position
    /// (`c[7]` of `words`).
    fn note(&self, kind: Kind, height: f32, words: &[u32; 48]) {
        use timeline::native::Mirror;
        let total = self.total();
        let (replays, draws, empty, name) = match kind {
            Kind::Ocean => (Mirror::OceanReplays, Mirror::OceanDraws, Mirror::OceanEmpty, "ocean"),
            Kind::Lake => (Mirror::LakeReplays, Mirror::LakeDraws, Mirror::LakeEmpty, "lake"),
            Kind::Floor => (Mirror::LakeReplays, Mirror::LakeDraws, Mirror::LakeEmpty, "floor"),
        };
        replays.count(1);
        draws.count(total);
        if total == 0 {
            empty.count(1);
        }
        let state = if total == 0 { 2 } else { 1 };
        if LAST[kind as usize].swap(state, std::sync::atomic::Ordering::Relaxed) == state {
            return;
        }
        let eye: [f32; 3] = std::array::from_fn(|i| f32::from_bits(words[28 + i]));
        if total == 0 {
            logging::warn!(
                target: "native_render",
                "{name} mirror: the replay drew nothing ({}); water height {height}, mirrored eye {eye:?}",
                self.list()
            );
        } else {
            logging::info!(
                target: "native_render",
                "{name} mirror: the replay drew {total} ({}); water height {height}, mirrored eye {eye:?}",
                self.list()
            );
        }
    }
}

impl super::Walk<'_, '_> {
    /// Draws the stages of `ops` (the frame before the mirror) that
    /// [`Stage::mirrors`](crate::stage::Stage::mirrors) in game view
    /// `view`'s opaque slot, under the ocean's mirrored view `words`, on
    /// the bound colour with a cleared depth of its size. The bound pair
    /// is the reflection's, a colour with no depth.
    pub(super) fn mirror(
        &mut self,
        ops: &mut [crate::stage::FrameOp],
        view: u8,
        words: &[u32; 48],
        height: f32,
        inputs: &dyn Fn(frame_types::SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        let (colour, depth) = self.bound;
        if depth != frame_types::TargetRef::None {
            logging::error_once!(target: "native_render", "frame graph: the ocean's mirror on bound depth {depth:?}; it draws nothing");
            return;
        }
        let Some(c) = self.target(colour) else {
            logging::error_once!(target: "native_render", "frame graph: the ocean's mirror with no colour bound; it draws nothing");
            return;
        };
        let d = self.targets.unbound_depth(self.gpu.device, c.size);
        self.clear_depth(&d);
        let mut drew = Drew::default();
        for op in ops.iter_mut() {
            let crate::stage::FrameOp::Stage { slot, stage } = op else { continue };
            if slot.view != view || slot.slot != frame_types::Slot::Opaque || !stage.mirrors() {
                continue;
            }
            let before = self.report.draws;
            self.stage_with(*slot, &mut **stage, inputs, Some(Replay::Mirror { words, height, guest: Some(GUEST), scissor: None }));
            drew.add(stage.name(), self.report.draws - before);
        }
        drew.note(Kind::Ocean, height, words);
        // `render.target` after the stage [`MIRROR_STAGE`]: the target with
        // the mirror's world and objects, before the sky draws over it.
        if crate::target_tap::waiting() {
            self.tap(Some(MIRROR_STAGE));
        }
    }

    /// Draws lake mirror `lake` ([`super::lake`]) into its target: game
    /// view `view`'s opaque stages that mirror, then its sky, under the
    /// view's camera reflected about the plane at `lake.height`
    /// ([`reflected`]), at the view's guest size, on the lake's colour of
    /// the scene's size and its own depth, cleared first to `clear`.
    pub(super) fn lake_mirror(
        &mut self,
        ops: &mut [crate::stage::FrameOp],
        lake: &super::lake::LakeMirror,
        clear: [f32; 4],
        inputs: &dyn Fn(frame_types::SlotAt, (u32, u32)) -> ViewInputs,
        cameras: &super::Cameras,
        cut: bool,
    ) {
        let size = self.targets.size();
        let (colour, depth) = self.targets.lake(self.gpu.device, lake.slot, lake.filtered);
        let request = inputs(frame_types::SlotAt { slot: frame_types::Slot::Opaque, view: lake.view }, size);
        let words = reflected(&request.constants, lake.height);
        let scissor = super::lake::scissor(ops, cameras, lake, colour.size);
        let reusable = lake.filtered && !cut && !request.eye_view && self.source == gfx::timing::Source::Display
            && !self.watch.recording && self.tree.is_none() && !crate::target_tap::waiting();
        let image = reusable.then_some(super::lake::Image {
            epoch: self.report.id.map_epoch, view: lake.view, height: lake.height, words, scissor, options: self.options, clear,
        });
        if self.targets.reuse_lake(lake.slot, image) {
            return;
        }
        self.clear_lake(&colour, &depth, clear);
        if scissor.is_some_and(gfx::ScissorRect::is_empty) {
            return;
        }
        // A floor's own parts lie in its plane: the clip is lifted above
        // them, so they do not draw into the mirror, where the camera sees
        // their back.
        let clip = if lake.floor { lake.height + super::lake::FLOOR_LIFT } else { lake.height };
        self.into_target = Some((colour, depth));
        let mut drew = Drew::default();
        // Tint the painted sky under the mirror's rays. Only a replay
        // with 3D bodies replaces painted parts of the model.
        let places = super::sky_stage::replay_places(ops, lake.view);
        let _reflecting = places.iter().any(|p| p.mask != 0).then(crate::sky_draw::reflect_scope);
        for sky in [false, true] {
            for (i, op) in ops.iter_mut().enumerate() {
                let crate::stage::FrameOp::Stage { slot, stage } = op else { continue };
                if slot.view != lake.view || !slot.slot.in_game_view() || !stage.mirrors() {
                    continue;
                }
                let is_sky = stage.pass() == Some(crate::passes::Pass::Sky);
                let take = if sky { is_sky } else { slot.slot == frame_types::Slot::Opaque && !is_sky };
                if take {
                    let before = self.report.draws;
                    let replay = Replay::Mirror { words: &words, height: clip, guest: None, scissor };
                    self.stage_with(*slot, &mut **stage, inputs, Some(replay));
                    if !sky {
                        drew.add(stage.name(), self.report.draws - before);
                    } else {
                        for place in places.iter().filter(|p| p.at == i) {
                            self.stage_with(*slot, &mut *super::sky_stage::replayed(*place), inputs, Some(replay));
                        }
                    }
                }
            }
        }
        self.into_target = None;
        drew.note(if lake.floor { Kind::Floor } else { Kind::Lake }, lake.height, &words);
    }

    /// Clears a lake mirror's colour to `clear` and its depth to the far
    /// plane.
    pub(super) fn clear_lake(&mut self, colour: &super::Target, depth: &super::Target, clear: [f32; 4]) {
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("lake clear") });
        let stencil = depth.format.has_stencil_aspect().then_some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(0),
            store: wgpu::StoreOp::Store,
        });
        let [r, g, b, a] = clear.map(f64::from);
        let _ = self.encoder.get().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lake mirror clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: stencil,
            }),
            timestamp_writes: gfx::timing::pass_stamps("lake mirror clear").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.render_passes += 1;
    }

    /// Clears `depth` to the far plane and the stencil to 0, leaving the
    /// colour.
    fn clear_depth(&mut self, depth: &super::Target) {
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("clear") });
        let stencil = depth.format.has_stencil_aspect().then_some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(0),
            store: wgpu::StoreOp::Store,
        });
        let _ = self.encoder.get().begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("mirror depth clear"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: stencil,
            }),
            timestamp_writes: gfx::timing::pass_stamps("mirror depth clear").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.render_passes += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::RenderCamera;

    /// A camera at `eye` looking along +x, depth along it in units of
    /// `g`: the w row is `g * (1, 0, 0)` less the eye's part.
    fn request(g: f32) -> ViewInputs {
        let mut constants = [[0.0; 4]; crate::program::VIEW_CONSTANTS];
        constants[3] = [g, 0.0, 0.0, 0.0];
        constants[2] = constants[3];
        ViewInputs { constants, guest_size: (640, 480), size: (1280, 960), z_scale: 100.0, eye_view: false, w_clip: Some(([2.0, 90.0], false)) }
    }

    #[test]
    fn a_filtered_mirror_culls_only_outside_the_sampled_part_of_the_view() {
        let mut view = request(1.0);
        view.constants[0] = [1.0, 0.0, 0.0, 0.0];
        view.constants[1] = [0.0, 1.0, 0.0, 0.0];
        view.constants[2] = [0.0, 0.0, 1.0, 0.0];
        view.constants[3] = [0.0, 0.0, 0.0, 1.0];
        // Right half of the 640 x 480 guest, at half resolution.
        view.constants[10] = [160.0, -240.0, 0.0, 0.0];
        view.constants[11] = [480.5, 240.5, 0.0, 0.0];
        let rect = gfx::ScissorRect { x: 240, y: 120, width: 80, height: 120 };
        let f = frustum_in(&view, (320, 240), rect);
        let sees = |p| f.may_see(&crate::world::Aabb { min: p, max: p });
        assert!(sees([0.5, -0.5, 0.5]));
        assert!(sees([0.0, 0.0, 0.5]));
        assert!(!sees([-0.5, -0.5, 0.5]));
        assert!(!sees([0.5, 0.5, 0.5]));
        assert!(!sees([0.5, -0.5, -0.5]));
        assert_eq!(frustum_in(&view, (320, 240), gfx::ScissorRect { x: 0, y: 0, width: 320, height: 240 }), frustum_of(&view));
    }

    fn words(w_row: [f32; 4]) -> [u32; 48] {
        let mut words = [0u32; 48];
        for (i, v) in w_row.iter().enumerate() {
            words[12 + i] = v.to_bits();
        }
        words[0] = 1.0f32.to_bits();
        words
    }

    /// z at a world point for the clip row, as the vertex program makes it.
    fn z(row: [f32; 4], p: [f32; 3]) -> f32 {
        row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]
    }

    #[test]
    fn the_mirror_takes_the_words_the_oblique_row_and_the_targets_size() {
        let v = inputs(&request(3.0), &words([3.0, 4.0, 0.0, 7.0]), 2.0, Some(GUEST));
        assert_eq!(v.constants[0][0], 1.0, "c[0] from the words");
        assert_eq!(v.constants[3], [3.0, 4.0, 0.0, 7.0]);
        assert_eq!(v.guest_size, GUEST);
        assert_eq!((v.size, v.z_scale), ((1280, 960), 100.0), "the target's own size and depth scale");
        assert_eq!(v.w_clip, Some(([OBLIQUE_LO, 90.0], false)), "the range's far end is the view's");
        let lake = inputs(&request(3.0), &words([3.0, 4.0, 0.0, 7.0]), 2.0, None);
        assert_eq!(lake.guest_size, (640, 480), "a lake's mirror keeps the view's guest size");
    }

    /// A camera at `position` looking along `forward`, z up.
    fn camera(position: [f32; 3], forward: [f32; 3]) -> RenderCamera {
        RenderCamera {
            position,
            forward,
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 500.0,
        }
    }

    fn clip(rows: &[[f32; 4]], p: [f32; 3]) -> [f32; 4] {
        std::array::from_fn(|r| rows[r][0] * p[0] + rows[r][1] * p[1] + rows[r][2] * p[2] + rows[r][3])
    }

    fn rows_of(words: &[u32; 48]) -> Vec<[f32; 4]> {
        (0..12).map(|r| std::array::from_fn(|i| f32::from_bits(words[4 * r + i]))).collect()
    }

    fn near(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-3 * (1.0 + y.abs()))
    }

    /// A lake's words are the view's own with the point reflected: a point
    /// above the water lands, through them, where its reflection lands
    /// through the view's; the camera's position is reflected and its
    /// viewport kept.
    #[test]
    fn a_lakes_words_are_the_views_reflected_about_the_plane() {
        let view = ViewInputs::from_camera(&camera([0.0, 0.0, 10.0], [1.0, 0.0, -0.5]), (640, 480));
        let mut constants = view.constants;
        constants[7] = [0.0, 0.0, 10.0, 767.8125];
        let h = 2.0;
        let w = reflected(&constants, h);
        let rows = rows_of(&w);
        let p = [30.0, 4.0, 25.0];
        let image = [30.0, 4.0, 2.0 * h - 25.0];
        assert!(near(clip(&rows, p), clip(&constants, image)));
        assert_eq!(rows[7][2], 2.0 * h - 10.0, "the camera's reflection");
        assert_eq!((rows[10], rows[11]), (constants[10], constants[11]), "the view's viewport");
    }

    /// `c[8..12]` as `0x00012fa0` makes them for target 0x15's window
    /// (top 0, left 0, bottom 256, right 512), the rest of the guest's
    /// words `junk`: none of its rows may reach the mirror.
    fn guest_words(junk: u32) -> [u32; 48] {
        let mut words = [junk; 48];
        let screen = crate::program::viewport_constants([0, 0, 256, 512]);
        for (w, v) in words[32..].iter_mut().zip(screen.iter().flatten()) {
            *w = v.to_bits();
        }
        words
    }

    /// The ocean's words are the drawn view's reflected about the water,
    /// on the guest's screen block: a point above the water lands, through
    /// them, where its reflection lands through the view's rows, whatever
    /// the guest's rows were; `c[8..12]` are the guest's.
    #[test]
    fn the_oceans_words_are_the_drawn_views_reflection_on_the_targets_window() {
        let h = 2.0;
        let cam = camera([3.0, -4.0, 62.0], [0.2, -1.0, -0.12]);
        let mut constants = ViewInputs::from_camera(&cam, (640, 480)).constants;
        crate::program::set_game_view_block(&mut constants, &cam);
        let guest = guest_words(0x7fc0_0000);
        let words = ocean_words(&constants, &guest, h);
        let rows = rows_of(&words);
        for p in [[0.0, -300.0, h + 50.0], [40.0, -150.0, h + 15.0], [-20.0, -600.0, h + 1.0]] {
            let image = [p[0], p[1], 2.0 * h - p[2]];
            assert!(near(clip(&rows, p), clip(&constants, image)), "{p:?}");
        }
        assert_eq!(rows[7][2], 2.0 * h - 62.0, "the camera's reflection");
        assert_eq!(words[32..], guest[32..], "target 0x15's window");
    }

    /// Delta Halo's lake (05a) through the ocean's words on target 0x15:
    /// the far shore's cliff and the bank nearer in are kept all of the
    /// way up and land on the target; nothing under the water is kept.
    #[test]
    fn the_far_shore_is_on_the_oceans_target() {
        let h = 2.0;
        let mut cam = camera([0.0, 0.0, 62.0], [0.0, -1.0, -0.12]);
        cam.far = 8000.0;
        let view = ViewInputs::from_camera(&cam, (640, 480));
        let mut constants = view.constants;
        crate::program::set_game_view_block(&mut constants, &cam);
        let mirrored = inputs(&view, &ocean_words(&constants, &guest_words(0), h), h, Some(GUEST));
        for p in [[0.0, -300.0, h + 1.0], [0.0, -300.0, h + 50.0], [0.0, -300.0, h + 100.0], [0.0, -150.0, h + 15.0]] {
            assert!(kept(&mirrored, p), "{p:?} is in the mirror");
        }
        for p in [[0.0, -300.0, h - 1.0], [0.0, -150.0, h - 5.0]] {
            assert!(!kept(&mirrored, p), "{p:?} is under the water");
        }
    }

    /// The mirror's volume of its inputs is the words' volume.
    #[test]
    fn the_volume_of_the_inputs_is_the_words() {
        let view = ViewInputs::from_camera(&camera([0.0, 0.0, 10.0], [1.0, 0.0, -0.5]), (640, 480));
        let w = reflected(&view.constants, 2.0);
        let v = inputs(&view, &w, 2.0, None);
        assert_eq!(frustum_of(&v).planes[..5], frustum(&w, 2.0).planes[..5]);
        let up = frustum_of(&v).planes[5];
        assert!(up[2] > 0.0 && (up[3] / up[2] + 2.0).abs() < 1e-4, "the water's side of z = 2: {up:?}");
    }

    /// A box above the plane clips in, a box below it clips out, and a
    /// point on the plane is the edge: z is 0 there, whatever the camera.
    #[test]
    fn nothing_below_the_plane_is_in_and_the_world_above_it_is() {
        let height = 2.0;
        let row = clip_row(&[3.0, 4.0, 0.0, 7.0], height);
        for x in [-5.0, 0.0, 9.0] {
            for y in [-4.0, 1.0, 6.0] {
                assert_eq!(z(row, [x, y, height]), 0.0, "on the plane");
                for dz in [0.01, 1.0, 40.0] {
                    assert!(z(row, [x, y, height + dz]) > 0.0, "above by {dz}");
                    assert!(z(row, [x, y, height - dz]) < 0.0, "below by {dz}");
                }
            }
        }
    }

    /// The row's scale is the w row's length: z grows with the height as
    /// fast as a quarter of the depth units a world unit adds.
    #[test]
    fn z_is_a_quarter_of_the_height_in_depth_units() {
        let row = clip_row(&[3.0, 4.0, 0.0, 0.0], 0.0);
        assert_eq!(row, [0.0, 0.0, 5.0 * SHARE, 0.0]);
        // Depth w of a point d ahead of a camera on the plane's far side
        // is at least z for any plane-side point within a 150 degree view.
        let (g, d) = (5.0, 10.0);
        let above = 4.0 * d;
        assert!(z(clip_row(&[g, 0.0, 0.0, 0.0], 0.0), [0.0, 0.0, above]) <= g * d);
    }

    /// The mirror's volume is the mirrored view's own: rows `x`, `y` and
    /// `w` of the words, whatever the view's selection saw, and only the
    /// water's side of the plane.
    #[test]
    fn the_mirrors_volume_is_the_mirrored_views_and_the_waters_side() {
        use crate::world::Aabb;
        // A view looking along +x: depth w = x, clip x = -y, clip y = z.
        let mut words = [0u32; 48];
        let rows: [[f32; 4]; 4] = [[0.0, -1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0; 4], [1.0, 0.0, 0.0, 0.0]];
        for (r, row) in rows.iter().enumerate() {
            for (i, v) in row.iter().enumerate() {
                words[4 * r + i] = v.to_bits();
            }
        }
        let f = frustum(&words, 2.0);
        let bx = |min: [f32; 3], max: [f32; 3]| Aabb { min, max };
        assert!(f.may_see(&bx([4.0, -1.0, 3.0], [5.0, 1.0, 4.0])), "ahead, above the plane");
        assert!(!f.may_see(&bx([-5.0, -1.0, 3.0], [-4.0, 1.0, 4.0])), "behind the mirrored camera");
        assert!(!f.may_see(&bx([4.0, 30.0, 3.0], [5.0, 31.0, 4.0])), "off to the side");
        assert!(!f.may_see(&bx([4.0, -1.0, -9.0], [5.0, 1.0, 1.9])), "wholly below the plane");
        assert!(f.may_see(&bx([4.0, -1.0, 1.0], [5.0, 1.0, 3.0])), "across the plane");
        // Above the view's own top edge (clip y beyond w): the mirrored
        // view sees it only when its own rows say so; the volume has no
        // other source.
        assert!(!f.may_see(&bx([4.0, -1.0, 40.0], [5.0, 1.0, 41.0])), "above the screen");
        assert!(f.may_see(&bx([100.0, -1.0, 40.0], [101.0, 1.0, 41.0])), "far enough ahead it is on the screen");
    }

    /// A probe face's inputs are the face's words with the view's own
    /// range and no clip row: its replay is not turned, a mirror's is.
    #[test]
    fn a_probe_face_keeps_the_range_and_is_not_turned() {
        let face = ViewInputs::from_camera(&camera([0.0, 0.0, 10.0], [0.0, 1.0, 0.0]), (128, 128));
        let mut words = [0u32; 48];
        for (w, v) in words.iter_mut().zip(face.constants.iter().flatten()) {
            *w = v.to_bits();
        }
        let v = probe_inputs(&request(3.0), &words, (128, 128));
        assert_eq!(v.constants[..12], face.constants[..12]);
        assert_eq!((v.guest_size, v.w_clip), ((128, 128), request(3.0).w_clip));
        assert!(!turned(&v), "a probe face");
        assert!(turned(&inputs(&request(3.0), &words, 2.0, None)), "a mirror");
        assert!(!turned(&request(3.0)), "the view");
    }

    /// What the rasterizer keeps of a world point through a mirror as the
    /// translated programs draw it: the clip rows, the epilogue to window
    /// coordinates (`mul oPos.xyz, r12, c[10]`, then `* 1/w + c[11]`), and
    /// the vertex stage's fixup (`shaders::vsh::interp::fixup_w_buffer`).
    fn kept(view: &ViewInputs, p: [f32; 3]) -> bool {
        let c = &view.constants;
        let r = clip(&c[..4], p);
        let window: [f32; 4] = [
            r[0] * c[10][0] / r[3] + c[11][0],
            r[1] * c[10][1] / r[3] + c[11][1],
            r[2] * c[10][2] / r[3] + c[11][2],
            r[3],
        ];
        let surface = [view.guest_size.0 as f32, view.guest_size.1 as f32];
        let (range, clamp) = view.w_clip.expect("a mirror's range");
        let q = shaders::vsh::interp::fixup_w_buffer(window, surface, view.z_scale, range, clamp);
        q[3] > 0.0 && q[2] >= 0.0 && q[2] <= q[3] && q[0].abs() <= q[3] && q[1].abs() <= q[3]
    }

    /// Delta Halo's lake (05a): the eye 60 units above the water, looking
    /// across it at the cliffs on the far shore and the bank nearer in. A
    /// cliff's face a hundred units high, 300 ahead, and the bank 150 ahead
    /// and 15 high are in the mirror as the programs draw it, all of the way
    /// up; nothing under the water is. The clip row's z leaves the program
    /// as window z (times `c[10].z`, over w): read as the row itself, it
    /// kept only a sliver at the waterline, `4 d² / far` high (45 units at
    /// 300 ahead, 11 at 150, for this far plane).
    #[test]
    fn the_far_shore_is_in_the_mirror_through_the_programs_epilogue() {
        let h = 2.0;
        let mut cam = camera([0.0, 0.0, 62.0], [0.0, -1.0, -0.12]);
        cam.far = 8000.0;
        let view = ViewInputs::from_camera(&cam, (640, 480));
        let mut constants = view.constants;
        crate::program::set_game_view_block(&mut constants, &cam);
        let mirrored = inputs(&view, &reflected(&constants, h), h, None);
        for p in [[0.0, -300.0, h + 1.0], [0.0, -300.0, h + 50.0], [0.0, -300.0, h + 100.0], [0.0, -150.0, h + 15.0]] {
            assert!(kept(&mirrored, p), "{p:?} is in the mirror");
        }
        for p in [[0.0, -300.0, h - 1.0], [0.0, -150.0, h - 5.0]] {
            assert!(!kept(&mirrored, p), "{p:?} is under the water");
        }
    }

    /// Where the programs' epilogue puts world point `p` under the rows
    /// `c` (`c[0..4]` clip, `c[10..12]` the viewport): window x and y in
    /// guest pixels, the render target's texel space scaled.
    fn window(c: &[[f32; 4]], p: [f32; 3]) -> [f32; 2] {
        let r = clip(&c[..4], p);
        [r[0] * c[10][0] / r[3] + c[11][0], r[1] * c[10][1] / r[3] + c[11][1]]
    }

    /// Delta's temple pool (05a, about (-114, -326, 25)): a point above the
    /// water lands in the lake mirror's target at the very pixel where the
    /// view sees the water on the ray to its reflection, which is the
    /// pixel the pool's fetch (`xps_ssr_fetch_pool`, at the fragment's
    /// pixel) reads. Up is down in the mirror: a pillar's top lands
    /// farther from the waterline than its foot, on the other side of it
    /// from where the view draws them. A wall facing the camera winds the
    /// other way in the mirror, the ground's top face the same way, so the
    /// mirror's turned cull (`flip_winding`, `InheritedCull::turned`)
    /// keeps the wall and drops the ground seen from below.
    #[test]
    fn a_point_above_the_pool_lands_where_the_view_sees_its_reflection() {
        let h = 25.0;
        let eye = [-125.0, -340.0, 33.0];
        let cam = camera(eye, [0.6, 0.8, -0.45]);
        let mut constants = ViewInputs::from_camera(&cam, (640, 480)).constants;
        crate::program::set_game_view_block(&mut constants, &cam);
        let words = reflected(&constants, h);
        let mirror = rows_of(&words);
        let foot = [-108.0, -318.0, h + 0.5];
        let top = [-108.0, -318.0, h + 6.0];
        for p in [foot, top, [-100.0, -330.0, h + 2.0]] {
            let image = [p[0], p[1], 2.0 * h - p[2]];
            // The water point on the eye's ray to the image.
            let t = (eye[2] - h) / (eye[2] - image[2]);
            let water: [f32; 3] = std::array::from_fn(|i| eye[i] + (image[i] - eye[i]) * t);
            let (m, v) = (window(&mirror, p), window(&constants, water));
            assert!((m[0] - v[0]).abs() < 0.01 && (m[1] - v[1]).abs() < 0.01, "{p:?}: mirror {m:?}, view's water {v:?}");
        }
        // The view draws the top above the foot; the mirror below it.
        let up_in_view = window(&constants, foot)[1] - window(&constants, top)[1];
        let up_in_mirror = window(&mirror, foot)[1] - window(&mirror, top)[1];
        assert!(up_in_view.abs() > 1.0 && up_in_view.signum() == -up_in_mirror.signum(), "view {up_in_view}, mirror {up_in_mirror}");
        // Screen windings: a wall facing the camera, which the mirror shows
        // from the front too, winds the other way in the mirror (its image
        // is upside down), so the mirror's cull takes the other winding as
        // front. The ground's top face winds as in the view (a horizontal
        // face keeps its x and y), so under the turned winding it is a back
        // face and culled: the mirror shows no grass seen from below.
        let area = |c: &[[f32; 4]], tri: [[f32; 3]; 3]| {
            let [a, b, d] = tri.map(|p| window(c, p));
            (b[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (b[1] - a[1])
        };
        let wall = [[-108.0, -318.0, h + 1.0], [-105.6, -319.8, h + 1.0], [-108.0, -318.0, h + 4.0]];
        assert!(area(&constants, wall) * area(&mirror, wall) < 0.0, "a wall's winding turns");
        let ground = [[-110.0, -322.0, h + 0.2], [-106.0, -322.0, h + 0.2], [-108.0, -318.0, h + 0.2]];
        assert!(area(&constants, ground) * area(&mirror, ground) > 0.0, "the ground's stays, and the turned cull drops it");
    }

    #[test]
    fn winding_turns_both_ways() {
        assert_eq!(flip_winding(wgpu::FrontFace::Cw), wgpu::FrontFace::Ccw);
        assert_eq!(flip_winding(flip_winding(wgpu::FrontFace::Ccw)), wgpu::FrontFace::Ccw);
    }
}
