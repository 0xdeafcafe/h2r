//! The 3D sky in the frame graph (docs/engine/native-render/notes/2026-12-07-3d-sky.md):
//! the sky's bodies, the painted sky's tint for the live sun and the moving
//! sun's disc, each drawn by [`crate::sky_draw::SkyDraw::encode_sky`].
//!
//! The bodies draw in a stage right after the view's sky (its last
//! [`sky_stages`] op), where the retail sky drew the painted parts they
//! wear, each at its own part's place in the sky's own order: the sky's
//! parts are cut into runs at each body's part (one sky stage per run,
//! [`Stage::bodies_after`] naming the bodies whose part came next), and each
//! body draws, alone, after the run before its part ([`body_runs`]). Every
//! stage after the sky (the planar fog's screen quad, the other fog setups,
//! the weather) then lies over them as it lies over the painted sky. A view
//! with no sky stage puts them before its first fog stage instead
//! ([`body_stages`]).
//!
//! Under Lighting Dynamic (`live`) the tint and the sun are the frame's, and
//! each view has one more stage at its last stage before the sorted
//! transparents ([`before_transparents`]): the sun's disc, over the fog the
//! stages between laid, and the whole sky draw where no stage before it
//! drew. The 3D sky follows the clock under every Lighting setting.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, last_stages, nothing, texel_viewport};
use crate::lighting::Lighting;
use crate::passes::Pass;
use crate::program::ViewInputs;
use crate::sky_draw::{SkyCamera, SkyDisc, SkyTinting};
use crate::stage::{FrameOp, Stage, StageWork};

/// The stage's name.
pub const NAME: &str = "sky bodies";

/// The slots before a view's sorted transparents (the particles' anchor).
pub(super) fn before_transparents(slot: Slot) -> bool {
    matches!(slot, Slot::Opaque | Slot::AfterOpaque | Slot::AfterLights)
}

/// For each game view, the index of its last sky stage before its
/// transparents: a stage that draws the view's own sky
/// ([`Stage::draws_sky`]: the sky's model, as `probe` finds it; not the
/// reflection of the sky).
pub(super) fn sky_stages(ops: &[FrameOp]) -> Vec<(usize, u8)> {
    let mut out: Vec<(usize, u8)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        if !before_transparents(slot.slot) || !stage.draws_sky() {
            continue;
        }
        match out.iter_mut().find(|(_, v)| *v == slot.view) {
            Some(last) => last.0 = i,
            None => out.push((i, slot.view)),
        }
    }
    out
}

/// Every body (`MAX_BODIES` bits).
const ALL_BODIES: u32 = (1 << sky_light::sky3d::MAX_BODIES) - 1;

/// The bodies the frame draws (`count` of them, the first bits): the mask
/// the planner schedules, so a sky of one body plans no stage for the empty
/// slots.
fn present(count: usize) -> u32 {
    ALL_BODIES & ((1u32 << count.min(sky_light::sky3d::MAX_BODIES)) - 1)
}

/// Where the 3D sky's bodies draw: for each game view, each op after which
/// some bodies draw, with their mask, in op order. A sky run that names
/// bodies ([`Stage::bodies_after`]) is followed by those bodies, each at the
/// place of its own part in the sky's order. A body no run names (its part
/// is not in the sky) draws with the rest where [`body_stages`] puts them,
/// as does a view whose sky stages name none.
pub(super) fn body_runs(ops: &[FrameOp], count: usize) -> Vec<(usize, u8, u32)> {
    let mut out: Vec<(usize, u8, u32)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        let mask = stage.bodies_after();
        if mask != 0 && before_transparents(slot.slot) && stage.draws_sky() {
            out.push((i, slot.view, mask));
        }
    }
    for (at, view) in body_stages(ops) {
        let named = out.iter().filter(|(_, v, _)| *v == view).fold(0, |m, (_, _, b)| m | b);
        let left = present(count) & !named;
        if left != 0 {
            out.push((at, view, left));
        }
    }
    out.sort_by_key(|&(i, v, _)| (i, v));
    out
}

/// The views whose sky is cut into runs that name bodies.
pub(super) fn split_views(ops: &[FrameOp]) -> Vec<u8> {
    let mut out = Vec::new();
    for op in ops {
        if let FrameOp::Stage { slot, stage } = op
            && before_transparents(slot.slot)
            && stage.draws_sky()
            && stage.bodies_after() != 0
            && !out.contains(&slot.view)
        {
            out.push(slot.view);
        }
    }
    out
}

/// A view's body stages `places` (op index and bodies, in order) with where
/// each lays the sky's tint. A sky in one stage lays it before its bodies,
/// over the sky drawn so far. A sky cut into runs (`split`) lays it once,
/// after the last of its stages (`last_sky`, the op of its last run) and its
/// bodies, so every run takes the tint exactly as the unsplit sky did, at any
/// hour; the bodies are divided by it, so it leaves them as they were. A
/// last run that no body follows has a stage of its own with no bodies.
pub(super) fn tinted_places(places: &[(usize, u32)], split: bool, last_sky: Option<usize>) -> Vec<(usize, u32, SkyTinting)> {
    if !split {
        return places.iter().enumerate().map(|(n, &(at, mask))| (at, mask, if n == 0 { SkyTinting::Before } else { SkyTinting::Later })).collect();
    }
    let mut out: Vec<(usize, u32, SkyTinting)> = places.iter().map(|&(at, mask)| (at, mask, SkyTinting::Later)).collect();
    match (out.last_mut(), last_sky) {
        (Some(last), Some(sky)) if last.0 >= sky => last.2 = SkyTinting::After,
        (_, Some(sky)) => out.push((sky, 0, SkyTinting::After)),
        (Some(last), None) => last.2 = SkyTinting::After,
        (None, None) => {}
    }
    out
}

/// For each game view, the index of the op the 3D sky's bodies follow, so
/// every screen fog the view lays after it (the planar fog's quad, the other
/// setup's strip, the weather) lies over them as it lies over the painted
/// sky (docs/graphics/retire-d3d-r5.md, "The sky and the fog"):
///
/// - the view's last sky stage ([`sky_stages`]), where the painted parts
///   they wear drew; a Halo 1 or Halo 3 sky draws after the fog, so its
///   bodies do too, unfogged as the painted sky is;
/// - with no sky stage, the view's last stage before its first fog-pass
///   stage (`Pass::Fog`, ahead of the transparents), so that fog still lies
///   over them;
/// - with neither, none: the caller draws them at the anchor.
pub(super) fn body_stages(ops: &[FrameOp]) -> Vec<(usize, u8)> {
    let mut out = sky_stages(ops);
    let mut views: Vec<u8> = Vec::new();
    for op in ops {
        if let FrameOp::Stage { slot, .. } = op
            && before_transparents(slot.slot)
            && !views.contains(&slot.view)
        {
            views.push(slot.view);
        }
    }
    for view in views {
        if out.iter().any(|(_, v)| *v == view) {
            continue;
        }
        let mut last: Option<usize> = None;
        for (i, op) in ops.iter().enumerate() {
            let FrameOp::Stage { slot, stage } = op else { continue };
            if slot.view != view || !before_transparents(slot.slot) {
                continue;
            }
            if stage.pass() == Some(Pass::Fog) {
                if let Some(at) = last {
                    out.push((at, view));
                }
                break;
            }
            last = Some(i);
        }
    }
    out
}

/// Logs once, the first frame the 3D sky's bodies draw, where they go in
/// each view: the stage they follow and the view's stages after it up to
/// the anchor, which lie over them (the fog's among them). The fog quad's
/// colour is logged by its own stage.
fn note_order(ops: &[FrameOp], skies: &[(usize, u8)], anchors: &[(usize, u8)]) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let name = |i: usize| match &ops[i] {
            FrameOp::Stage { stage, .. } => format!("{} ({:?})", stage.name(), stage.pass()),
            _ => String::from("?"),
        };
        for &(anchor, view) in anchors {
            match skies.iter().find(|(_, v)| *v == view) {
                Some(&(sky, _)) => {
                    let over: Vec<String> = (sky + 1..=anchor)
                        .filter(|&i| matches!(&ops[i], FrameOp::Stage { slot, .. } if slot.view == view))
                        .map(name)
                        .collect();
                    logging::info!(
                        target: "sky_bodies",
                        "3D sky: view {view}'s bodies draw after op {sky} {}; over them before the anchor: [{}]",
                        name(sky),
                        over.join(", ")
                    );
                }
                None => logging::info!(
                    target: "sky_bodies",
                    "3D sky: view {view} has no sky or fog stage this frame; its bodies draw at the anchor after op {anchor} {}",
                    name(anchor)
                ),
            }
        }
    });
}

/// The sky stages of each game view with a usable camera, by the index of
/// the op each follows: the bodies after the sky (or, with none, before the
/// view's first fog), and under Lighting Dynamic or a 3D sky the sun's disc at the
/// view's last stage before its transparents. None with no 3D sky and no
/// live sun to draw.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras, lighting: Lighting) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    // The frame's own tint and sun, not the level's own hour.
    // A mesh-only 3D sky has no analytic bodies to schedule its sun.
    let live = crate::sky_draw::sky_stage_live(matches!(lighting, Lighting::Dynamic), crate::day_cycle::sky_3d());
    // A far model's layer is laid by the sky stage, with bodies or none.
    let far = has_far_layer(ops);
    let bodies = !crate::sky_bodies::drawn().is_empty() || far;
    if !bodies && !live {
        return Vec::new();
    }
    let anchors = last_stages(ops, before_transparents);
    if anchors.is_empty() {
        return Vec::new();
    }
    let skies = if bodies { body_stages(ops) } else { Vec::new() };
    let count = crate::sky_bodies::drawn().len();
    let runs = if bodies { body_runs(ops, count) } else { Vec::new() };
    let split = if bodies { split_views(ops) } else { Vec::new() };
    if bodies {
        note_order(ops, &skies, &anchors);
    }
    let mut out: Vec<(usize, SlotAt, Box<dyn Stage>)> = Vec::new();
    for (index, view) in anchors {
        let Some(camera) = cameras.get(view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let sky_at = runs.iter().find(|(_, v, _)| *v == view).map(|&(i, _, _)| i);
        // Whether the early stages drew their bodies this frame: with nothing
        // noted yet (the first frame of a map, before the world stage has
        // noted the sun) they draw none, and the view's anchor stage then
        // draws them.
        let drew = Arc::new(AtomicBool::new(false));
        // One stage per place; the sky's tint where the unsplit sky had it.
        let places: Vec<(usize, u32)> = runs.iter().filter(|(_, v, _)| *v == view).map(|&(at, _, mask)| (at, mask)).collect();
        let last_sky = skies.iter().find(|(_, v)| *v == view).map(|&(i, _)| i);
        let mut first_body = true;
        for (at, mask, tinting) in tinted_places(&places, split.contains(&view), last_sky) {
            let early = SkyStage { camera, rect, live, mask, tinting, first_body: first_body && mask != 0, disc: SkyDisc::Off, early_drew: Some(drew.clone()), early: true };
            first_body &= mask == 0;
            out.push((at, SlotAt { slot: Slot::AfterLights, view }, Box::new(early)));
        }
        // Neither a sky nor a fog stage puts the bodies with the anchor;
        // under a live Lighting the anchor also lays the sun's disc.
        if sky_at.is_none() && !live {
            let late = SkyStage { camera, rect, live, mask: present(count), tinting: SkyTinting::Before, first_body: false, disc: SkyDisc::Off, early_drew: None, early: false };
            out.push((index, SlotAt { slot: Slot::AfterLights, view }, Box::new(late)));
        } else if live {
            let anchor = SkyStage {
                camera,
                rect,
                live,
                mask: present(count),
                tinting: SkyTinting::Before,
                first_body: false,
                disc: SkyDisc::With,
                early_drew: sky_at.map(|_| drew.clone()),
                early: false,
            };
            out.push((index, SlotAt { slot: Slot::AfterLights, view }, Box::new(anchor)));
        }
    }
    out
}

impl super::Walk<'_, '_> {
    /// Draws a far-model stage ([`Stage::far_layer`]) on the walk's far
    /// layer, not the scene's: a colour and depth of the scene's size,
    /// cleared at the view's first far stage and published for the sky stage
    /// ([`crate::sky_far_layer`]). The level's colour and depth are not
    /// bound, so the models neither hide nor are hidden by the level.
    pub(super) fn far_stage(
        &mut self, slot: SlotAt, stage: &mut dyn Stage, view: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        let (colour, depth) = self.targets.far_layer(self.gpu.device);
        if self.far_view != Some(slot.view) {
            self.clear_lake(&colour, &depth, [0.0; 4]);
            self.far_view = Some(slot.view);
        }
        let outer = self.into_target.replace((colour.clone(), depth.clone()));
        self.stage(slot, stage, view);
        self.into_target = outer;
        crate::sky_far_layer::publish(self.gpu.device, &colour, &depth);
    }
}

/// Whether the frame's ops hold a far-model stage ([`Stage::far_layer`]):
/// the sky stage then composites it whatever its bodies.
pub(super) fn has_far_layer(ops: &[FrameOp]) -> bool {
    ops.iter().any(|op| matches!(op, FrameOp::Stage { stage, .. } if stage.far_layer()))
}

/// One view's sky draw at one place.
struct SkyStage {
    /// The view's camera as this walk draws it (a VR eye's own).
    camera: frame_scene::RenderCamera,
    rect: (u32, u32, u32, u32),
    /// The stage takes the frame's tint and sun (Lighting Dynamic), not the
    /// level's own hour.
    live: bool,
    /// The bodies (bit `i` for body `i`) the stage draws.
    mask: u32,
    /// Where the stage lays the sky's tint.
    tinting: SkyTinting,
    /// The view's first stage that draws bodies: at night its hole pass
    /// sets the alpha the later ones lay over
    /// ([`crate::sky_draw::SkyDraw::encode_sky`]).
    first_body: bool,
    /// The sun's disc, which the anchor stage lays.
    disc: SkyDisc,
    /// The flag the stages after the sky set when they drew their bodies; the
    /// anchor stage reads it, so a frame whose early stages drew nothing is
    /// not left without bodies, and draws only the disc when they did. `None`
    /// for a stage with no early partner.
    early_drew: Option<Arc<AtomicBool>>,
    /// The stage is one of the early ones (after the sky), which set
    /// `early_drew`.
    early: bool,
}

impl Stage for SkyStage {
    fn name(&self) -> &'static str {
        NAME
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let eyes = crate::immersive::walk_eyes();
        // The anchor stage (the disc, and the bodies where no early stage drew
        // them) draws in neither eye of a two-eye draw.
        if eyes.is_some() && self.disc != SkyDisc::Off {
            return StageWork::Encoded(nothing());
        }
        let Some(lens) = SkyCamera::of(&self.camera) else {
            return StageWork::Encoded(nothing());
        };
        let sky = crate::sky_draw::shared_for(&t.device);
        let mut sky = sky.lock().unwrap_or_else(|e| e.into_inner());
        // The 3D sky's bodies wear their painted parts' pictures.
        sky.sync_paint(&t.device, &t.queue);
        let far = crate::sky_far_layer::take(&t.device);
        let work = crate::sky_draw::ViewWork { colour: &t.color, format: t.color_format, depth: &t.depth, size: t.size, rect: texel_viewport(self.rect, t.size), lens, far };
        // The block is staged in the submission's upload ring and copied in
        // by the commands, ahead of the passes.
        let stage = |bytes: &[u8]| t.uploads.stage(&t.device, &t.queue, bytes);
        // The anchor lays only its disc where the early stages drew the rest.
        let disc = match (&self.early_drew, self.disc) {
            (Some(drew), SkyDisc::With) if drew.load(Ordering::Relaxed) => SkyDisc::Only,
            (_, disc) => disc,
        };
        let Some(commands) = sky.encode_sky(&t.device, &work, &stage, self.live, self.mask, self.tinting, self.first_body, disc) else {
            return StageWork::Encoded(nothing());
        };
        if self.early
            && let Some(drew) = &self.early_drew
        {
            drew.store(true, Ordering::Relaxed);
        }
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 2, passes: 1, commands })
    }
}

/// The stage's name in a replay.
pub const REPLAY_NAME: &str = "sky bodies (replay)";

/// One stage of the 3D sky as a replay of the view's sky lays it: after op
/// `at`, the bodies of `mask`, where `tinting` lays the sky's tint, whether
/// it is the replay's first stage with bodies and whether it lays the sun's
/// disc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Replayed {
    pub at: usize,
    pub mask: u32,
    pub tinting: SkyTinting,
    pub first_body: bool,
    pub disc: SkyDisc,
}

/// The stages [`plan`] would make for one view, as a replay lays them:
/// `places` (op, bodies) as [`body_runs`] gives them, the tint where
/// [`tinted_places`] puts it, the first stage with bodies the one that sets
/// the night's alpha, and the sun's disc with the last (the replay has no
/// anchor stage after the fog).
fn replay_core(places: &[(usize, u32)], split: bool, last_sky: Option<usize>) -> Vec<Replayed> {
    let tinted = tinted_places(places, split, last_sky);
    let n = tinted.len();
    let mut first = true;
    tinted
        .into_iter()
        .enumerate()
        .map(|(k, (at, mask, tinting))| {
            let stage = Replayed { at, mask, tinting, first_body: first && mask != 0, disc: if k + 1 == n { SkyDisc::With } else { SkyDisc::Off } };
            first &= mask == 0;
            stage
        })
        .collect()
}

/// [`replay_places`] for `count` bodies drawn and a live sky tint.
fn replay_places_of(ops: &[FrameOp], view: u8, count: usize, tinted: bool) -> Vec<Replayed> {
    if count == 0 {
        // A painted sky has no body runs. The main view tints it at
        // the anchor, but a reflection ends after its last sky draw.
        if !tinted {
            return Vec::new();
        }
        let last = ops.iter().rposition(|op| {
            matches!(op, FrameOp::Stage { slot, stage }
                if slot.view == view && before_transparents(slot.slot) && stage.mirrors() && stage.draws_sky())
        });
        return last.map_or_else(Vec::new, |at| replay_core(&[(at, 0)], false, Some(at)));
    }
    let places: Vec<(usize, u32)> = body_runs(ops, count).into_iter().filter(|&(_, v, _)| v == view).map(|(at, _, mask)| (at, mask)).collect();
    if places.is_empty() {
        return Vec::new();
    }
    let last_sky = body_stages(ops).into_iter().find(|&(_, v)| v == view).map(|(i, _)| i);
    replay_core(&places, split_views(ops).contains(&view), last_sky)
}

/// The sky stages a replay of game view `view`'s sky lays (a lake's
/// mirror, the live probe's face), each after the op it names: the same
/// places, order and tint as the view's own ([`plan`]), so a reflection
/// shows the live bodies, the tint for the sun, the air and the disc, under
/// its own rays ([`replayed`]). The original sky needs a stage only
/// when the live sun has moved away from the painted one.
pub(crate) fn replay_places(ops: &[FrameOp], view: u8) -> Vec<Replayed> {
    let count = crate::sky_bodies::drawn().len();
    replay_places_of(ops, view, count, count == 0 && crate::atmosphere::noted_tint().is_some())
}

/// The ocean's reflection's runs of the sky (`masks`, the bodies each names,
/// [`Stage::bodies_after`]) with the 3D sky's stages after them, as
/// [`replay_places`] makes them: bodies no run names go after the last.
fn reflected_places(masks: &[u32], count: usize) -> Vec<Replayed> {
    if masks.is_empty() || count == 0 {
        return Vec::new();
    }
    let mut places: Vec<(usize, u32)> = masks.iter().enumerate().filter(|(_, m)| **m != 0).map(|(i, m)| (i, *m)).collect();
    let named = places.iter().fold(0, |m, (_, b)| m | b);
    let left = present(count) & !named;
    let last = masks.len() - 1;
    if left != 0 {
        match places.iter_mut().find(|(i, _)| *i == last) {
            Some(place) => place.1 |= left,
            None => places.push((last, left)),
        }
    }
    replay_core(&places, named != 0, Some(last))
}

/// The 3D sky's stages for the ocean's reflection: its sky is a run of ops
/// per run of the sky's parts, `masks` naming the bodies each is followed by
/// (`bodies_after`), and each entry of the answer is the stage to push right
/// after that run, drawing under the reflection's own `words`. Empty with no
/// bodies drawn.
pub fn reflected(words: &[u32; 48], masks: &[u32]) -> Vec<Option<Box<dyn Stage>>> {
    let mut out: Vec<Option<Box<dyn Stage>>> = masks.iter().map(|_| None).collect();
    for place in reflected_places(masks, crate::sky_bodies::drawn().len()) {
        if let Some(at) = out.get_mut(place.at) {
            *at = Some(Box::new(ReplaySky { words: Some(*words), place }));
        }
    }
    out
}

/// One stage of a replay ([`Replayed`]), for the mirror's or the probe's walk.
pub(crate) fn replayed(place: Replayed) -> Box<dyn Stage> {
    Box::new(ReplaySky { words: None, place })
}

/// The viewport `(x, y, width, height)`, guest pixels, that a game view's
/// `c[10]` and `c[11]` hold (the inverse of `program::viewport_constants`).
fn viewport_of(c10: [f32; 4], c11: [f32; 4]) -> [f32; 4] {
    let (w, h) = (2.0 * c10[0], -2.0 * c10[1]);
    let centre = crate::program::PIXEL_CENTRE;
    [c11[0] - centre - 0.5 * w, c11[1] - centre - 0.5 * h, w, h]
}

/// The 3D sky's stage in a replay: a mirror's or a probe face's
/// ([`Stage::record_mirrored`], rays from the replay's own view rows and
/// viewport), or the ocean's reflection's ([`Stage::record`], rays from its
/// own `words`, the whole target).
struct ReplaySky {
    words: Option<[u32; 48]>,
    place: Replayed,
}

impl Stage for ReplaySky {
    fn name(&self) -> &'static str {
        REPLAY_NAME
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let Some(words) = &self.words else { return StageWork::Encoded(nothing()) };
        let row = |r: usize| -> [f32; 4] { std::array::from_fn(|i| f32::from_bits(words[4 * r + i])) };
        replay_work(t, [row(0), row(1), row(3)], None, self.place)
    }

    fn record_mirrored(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let c = &view.constants;
        replay_work(t, [c[0], c[1], c[3]], Some((view.guest_size, viewport_of(c[10], c[11]))), self.place)
    }
}

/// A replay stage's work: the sky draw under rays from the view rows `rows`
/// (x, y, w), in `viewport` (the guest's size and the viewport in its
/// pixels) or on the whole target.
fn replay_work(t: &ExternalAttachments, rows: [[f32; 4]; 3], viewport: Option<((u32, u32), [f32; 4])>, place: Replayed) -> StageWork {
    let Some(lens) = SkyCamera::of_clip(rows[0], rows[1], rows[2]) else { return StageWork::Encoded(nothing()) };
    let rect = match viewport {
        Some(((gw, gh), [x, y, w, h])) if gw > 0 && gh > 0 => {
            let (kx, ky) = (t.size.0 as f32 / gw as f32, t.size.1 as f32 / gh as f32);
            [x * kx, y * ky, w * kx, h * ky]
        }
        _ => [0.0, 0.0, t.size.0 as f32, t.size.1 as f32],
    };
    if !(rect[2] > 0.0 && rect[3] > 0.0) {
        return StageWork::Encoded(nothing());
    }
    let sky = crate::sky_draw::shared_for(&t.device);
    let mut sky = sky.lock().unwrap_or_else(|e| e.into_inner());
    sky.sync_paint(&t.device, &t.queue);
    // A replayed (mirrored) view walks no far stages: its sky shows no far
    // models (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "The
    // far layer and the fit").
    let work = crate::sky_draw::ViewWork { colour: &t.color, format: t.color_format, depth: &t.depth, size: t.size, rect, lens, far: None };
    let stage = |bytes: &[u8]| t.uploads.stage(&t.device, &t.queue, bytes);
    match sky.encode_sky(&t.device, &work, &stage, true, place.mask, place.tinting, place.first_body, place.disc) {
        Some(commands) => StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 2, passes: 1, commands }),
        None => StageWork::Encoded(nothing()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = sky_light::sky3d::MAX_BODIES;

    /// A replay lays the stages the view has, in its places and with its
    /// tint: bodies named by runs after those runs, the tint once after the
    /// last; the first stage with bodies sets the night's alpha and the last
    /// lays the disc.
    #[test]
    fn a_replay_has_the_views_stages_with_the_tint_once_and_the_disc_last() {
        let (ring, moon, moon2) = (1, 2, 4);
        let ops = vec![
            stage(Slot::Opaque, 0),
            run(Slot::AfterLights, 0, ring),
            run(Slot::AfterLights, 0, moon),
            run(Slot::AfterLights, 0, moon2),
            fog(Slot::AfterLights, 0),
        ];
        let got = replay_places_of(&ops, 0, MAX, true);
        let kinds: Vec<_> = got.iter().map(|r| (r.at, r.mask, r.tinting, r.first_body, r.disc)).collect();
        assert_eq!(
            kinds,
            [
                (1, ring, SkyTinting::Later, true, SkyDisc::Off),
                (2, moon, SkyTinting::Later, false, SkyDisc::Off),
                (3, moon2, SkyTinting::After, false, SkyDisc::With),
            ]
        );
        assert!(replay_places_of(&ops, 1, MAX, true).is_empty(), "another view has no sky here");
        // A sky in one run with no body named: the bodies go after it, the
        // tint before them, the disc with them.
        let ops = vec![stage(Slot::Opaque, 0), run(Slot::AfterLights, 0, 0), fog(Slot::AfterLights, 0)];
        let got = replay_places_of(&ops, 0, 2, false);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].at, got[0].mask, got[0].tinting, got[0].first_body, got[0].disc), (1, 0b11, SkyTinting::Before, true, SkyDisc::With));
    }

    #[test]
    fn a_reflection_tints_the_original_sky_once_after_its_last_mirrored_run() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            run(Slot::AfterLights, 0, 0),
            run(Slot::AfterLights, 0, 0),
            sky(Slot::AfterLights, 0, false),
            run(Slot::AfterLights, 1, 0),
            fog(Slot::AfterLights, 0),
        ];
        assert_eq!(replay_places_of(&ops, 0, 0, true), [
            Replayed { at: 2, mask: 0, tinting: SkyTinting::Before, first_body: false, disc: SkyDisc::With }
        ]);
        assert!(replay_places_of(&ops, 0, 0, false).is_empty(), "at the authored sun the painting stands");
        assert!(replay_places_of(&ops, 2, 0, true).is_empty(), "no sky in this view");
    }

    /// The ocean's reflection puts the sky's stages after its runs the same
    /// way: bodies a run names after it, the rest after the last run.
    #[test]
    fn the_oceans_reflection_lays_the_bodies_after_its_runs() {
        let got = reflected_places(&[1, 2, 0], 3);
        let kinds: Vec<_> = got.iter().map(|r| (r.at, r.mask, r.tinting, r.disc)).collect();
        assert_eq!(kinds, [(0, 1, SkyTinting::Later, SkyDisc::Off), (1, 2, SkyTinting::Later, SkyDisc::Off), (2, 4, SkyTinting::After, SkyDisc::With)]);
        // No run names a body: all after the last, the tint first.
        let got = reflected_places(&[0, 0], 3);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].at, got[0].mask, got[0].tinting, got[0].disc), (1, 7, SkyTinting::Before, SkyDisc::With));
        // A last run that names bodies takes the rest too.
        let got = reflected_places(&[1, 2], 3);
        assert_eq!(got.last().map(|r| (r.at, r.mask, r.tinting)), Some((1, 6, SkyTinting::After)));
        assert!(reflected_places(&[], 3).is_empty() && reflected_places(&[1], 0).is_empty());
    }

    /// The viewport a view's registers hold is the one they were made from.
    #[test]
    fn the_viewport_is_read_back_from_its_registers() {
        let [_, _, c10, c11] = crate::program::viewport_constants([30, 100, 270, 420]);
        assert_eq!(viewport_of(c10, c11), [100.0, 30.0, 320.0, 240.0]);
        let [_, _, c10, c11] = crate::program::viewport_constants([0, 0, 128, 128]);
        assert_eq!(viewport_of(c10, c11), [0.0, 0.0, 128.0, 128.0]);
    }

    struct Plain;
    impl Stage for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(slot: Slot, view: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Plain) }
    }

    /// A stage of the sky pass; `mirrors` the sky's model (the objects'
    /// late run), not its reflection; `after` the bodies that follow it.
    struct Sky {
        mirrors: bool,
        after: u32,
    }
    impl Stage for Sky {
        fn name(&self) -> &'static str {
            "sky"
        }
        fn pass(&self) -> Option<Pass> {
            Some(Pass::Sky)
        }
        fn mirrors(&self) -> bool {
            self.mirrors
        }
        fn bodies_after(&self) -> u32 {
            self.after
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn sky(slot: Slot, view: u8, mirrors: bool) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Sky { mirrors, after: 0 }) }
    }

    /// A run of the sky's parts followed by the bodies in `mask`.
    fn run(slot: Slot, view: u8, mask: u32) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Sky { mirrors: true, after: mask }) }
    }

    /// Each body draws at its own part's place in the sky's order. The
    /// Coagulation order ring, fogband, stars, cloudcover, glow, sun_volume,
    /// moon, moon2 is cut into runs at the body parts: [] ring, [fogband..
    /// sun_volume] moon, [] moon2, so the stages come out as the ring body,
    /// the run, the moon body, the moon2 body (the trailing run holds no
    /// part and makes no stage).
    #[test]
    fn each_body_draws_at_its_own_parts_place_in_the_skys_order() {
        let (ring, moon, moon2) = (1, 2, 4);
        let ops = vec![
            stage(Slot::Opaque, 0),
            run(Slot::AfterLights, 0, ring),
            run(Slot::AfterLights, 0, moon),
            run(Slot::AfterLights, 0, moon2),
            fog(Slot::AfterLights, 0),
        ];
        assert_eq!(body_runs(&ops, MAX), [(1, 0, ring), (2, 0, moon), (3, 0, moon2)]);
        // A body no run names draws with the rest, after the last sky stage.
        let ops = vec![stage(Slot::Opaque, 0), run(Slot::AfterLights, 0, ring), run(Slot::AfterLights, 0, 0), fog(Slot::AfterLights, 0)];
        let runs = body_runs(&ops, MAX);
        assert_eq!(runs[0], (1, 0, ring));
        assert_eq!(runs[1], (2, 0, ALL_BODIES & !ring));
        // A sky that names none: all the bodies after its last stage.
        let ops = vec![stage(Slot::Opaque, 0), sky(Slot::AfterLights, 0, true), fog(Slot::AfterLights, 0)];
        assert_eq!(body_runs(&ops, MAX), [(1, 0, ALL_BODIES)]);
    }

    /// A sky of one body plans no stage for the empty slots: a run that
    /// names the body leaves none after it, and a sky that names none gives
    /// the one body only.
    #[test]
    fn a_one_body_sky_plans_no_stage_for_empty_slots() {
        let ring = 1;
        let ops = vec![stage(Slot::Opaque, 0), run(Slot::AfterLights, 0, ring), run(Slot::AfterLights, 0, 0), fog(Slot::AfterLights, 0)];
        assert_eq!(body_runs(&ops, 1), [(1, 0, ring)]);
        let ops = vec![stage(Slot::Opaque, 0), sky(Slot::AfterLights, 0, true), fog(Slot::AfterLights, 0)];
        assert_eq!(body_runs(&ops, 1), [(1, 0, 1)]);
        assert_eq!(present(2), 3);
        assert_eq!(present(MAX + 1), ALL_BODIES);
    }

    /// The sky's tint is laid once, after the last run and the bodies, so
    /// every run takes it as the unsplit sky did; the bodies take its
    /// inverse. With the Coagulation order the last run (the clouds after
    /// the ring) gets its own tint-only stage.
    #[test]
    fn the_tint_reaches_each_run_of_a_split_sky() {
        use SkyTinting::*;
        // Runs at ops 1..=4: the bodies after the first three; op 4 is the
        // last run, with no body after it.
        let places = [(1, 2), (2, 4), (3, 1)];
        let out = tinted_places(&places, true, Some(4));
        assert_eq!(out, [(1, 2, Later), (2, 4, Later), (3, 1, Later), (4, 0, After)]);
        // Where the last run is a body's, that stage lays it after the body.
        assert_eq!(tinted_places(&places, true, Some(3)), [(1, 2, Later), (2, 4, Later), (3, 1, After)]);
        // Exactly one stage tints, and it is the last, after every run.
        for last in [3, 4] {
            let out = tinted_places(&places, true, Some(last));
            assert_eq!(out.iter().filter(|(_, _, t)| *t == After).count(), 1);
            assert!(out.iter().all(|&(at, _, _)| at <= out.last().unwrap().0));
            assert_eq!(out.last().unwrap().2, After);
        }
        // An unsplit sky lays it before its bodies, as before.
        assert_eq!(tinted_places(&[(1, ALL_BODIES)], false, Some(1)), [(1, ALL_BODIES, Before)]);
    }

    /// The bodies follow each view's sky model, so the fog and the rest
    /// after it lie over them; the sky's reflection and a sky among the
    /// transparents are not it, and a view with no sky has none.
    #[test]
    fn the_bodies_follow_each_views_sky() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            sky(Slot::AfterLights, 0, false),
            sky(Slot::AfterLights, 0, true),
            stage(Slot::AfterLights, 0),
            stage(Slot::Opaque, 1),
            sky(Slot::Transparents, 1, true),
            stage(Slot::Opaque, 2),
            sky(Slot::Opaque, 2, true),
        ];
        assert_eq!(sky_stages(&ops), [(2, 0), (7, 2)]);
    }

    /// A fog-pass stage (the planar quad, the strip, a fan).
    struct Fog;
    impl Stage for Fog {
        fn name(&self) -> &'static str {
            "fog"
        }
        fn pass(&self) -> Option<Pass> {
            Some(Pass::Fog)
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn fog(slot: Slot, view: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Fog) }
    }

    /// A sky stage that does not mirror but says it draws the sky.
    struct OwnSky;
    impl Stage for OwnSky {
        fn name(&self) -> &'static str {
            "own sky"
        }
        fn pass(&self) -> Option<Pass> {
            Some(Pass::Sky)
        }
        fn draws_sky(&self) -> bool {
            true
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    /// A stage that draws a game's own sky is the sky though it does not
    /// mirror; the reflection of a sky still is not.
    #[test]
    fn a_games_own_sky_stage_is_the_sky() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            sky(Slot::AfterLights, 0, false),
            FrameOp::Stage { slot: SlotAt { slot: Slot::AfterLights, view: 0 }, stage: Box::new(OwnSky) },
            fog(Slot::AfterLights, 0),
        ];
        assert_eq!(sky_stages(&ops), [(2, 0)]);
    }

    /// With a sky stage the bodies follow it, the fog after it over them
    /// (a Halo 1 or Halo 3 sky drawn after the fog has them after the
    /// fog too, unfogged as the painted sky is).
    #[test]
    fn with_a_sky_the_bodies_follow_it_whichever_side_of_the_fog() {
        let before_fog = vec![stage(Slot::Opaque, 0), sky(Slot::AfterLights, 0, true), fog(Slot::AfterLights, 0)];
        assert_eq!(body_stages(&before_fog), [(1, 0)]);
        let after_fog = vec![stage(Slot::Opaque, 0), fog(Slot::AfterLights, 0), sky(Slot::AfterLights, 0, true)];
        assert_eq!(body_stages(&after_fog), [(2, 0)]);
    }

    /// A view with no sky stage puts the bodies before its first fog
    /// stage, so the fog lies over them; a fan among the transparents
    /// is not that fog, and a view with neither has none (the
    /// anchor's place).
    #[test]
    fn with_no_sky_the_bodies_go_before_the_views_first_fog() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            stage(Slot::AfterLights, 0),
            fog(Slot::AfterLights, 0),
            fog(Slot::AfterLights, 0),
            stage(Slot::Opaque, 1),
            fog(Slot::Transparents, 1),
            stage(Slot::Opaque, 2),
            stage(Slot::AfterLights, 2),
            fog(Slot::AfterLights, 3),
        ];
        assert_eq!(body_stages(&ops), [(1, 0)]);
    }

    /// One view's sky does not place another view's bodies.
    #[test]
    fn each_view_has_its_own_place() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            sky(Slot::AfterLights, 0, true),
            fog(Slot::AfterLights, 0),
            stage(Slot::Opaque, 1),
            stage(Slot::AfterLights, 1),
            fog(Slot::AfterLights, 1),
        ];
        assert_eq!(body_stages(&ops), [(1, 0), (4, 1)]);
    }

    /// The anchor follows each view's last opaque or light stage, never a
    /// transparent one: the transparents draw over the sky.
    #[test]
    fn the_anchor_goes_before_each_views_transparents() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            stage(Slot::AfterLights, 0),
            stage(Slot::Transparents, 0),
            stage(Slot::Opaque, 1),
            stage(Slot::Transparents, 1),
        ];
        assert_eq!(last_stages(&ops, before_transparents), [(1, 0), (3, 1)]);
    }

    #[test]
    fn nothing_is_planned_without_bodies_or_a_live_lighting_or_a_camera() {
        let scene = Arc::new(frame_scene::FrameScene::default());
        let cameras = Cameras::of(&scene, None);
        let ops = vec![stage(Slot::Opaque, 0)];
        assert!(plan(&ops, &cameras, Lighting::Retail).is_empty(), "no 3D sky, no live sun");
        assert!(plan(&ops, &cameras, Lighting::Dynamic).is_empty(), "no camera for the view, no stage");
    }
}
