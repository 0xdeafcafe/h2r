//! The volumetrics in the frame graph (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Haze and shafts"): under Lighting Dynamic each game view gets one
//! stage after its last stage before the sorted transparents, ahead of the
//! particles' stage there, so the air lies over every opaque surface and
//! under every transparent one. The stage builds the view's grid and
//! composites it ([`crate::volumes_gpu::Volumes::encode`]); its GPU time is
//! `render.frame`'s "volumes grid" and "volumes apply".
//!
//! The 3D sky's bodies draw earlier, in a sky-only stage right after the
//! view's sky (its last [`sky_stages`] op), where the retail sky drew the
//! painted parts they wear, each at its own part's place in the sky's own
//! order: the sky's parts are cut into runs at each body's part (one sky
//! stage per run, [`Stage::bodies_after`] naming the bodies whose part came
//! next), and each body draws, alone, after the run before its part
//! ([`body_runs`]). Every stage after the sky (the planar fog's
//! screen quad, the other fog setups, the weather) then lies over them as
//! it lies over the painted sky. A view with no sky stage puts them before
//! its first fog stage instead ([`body_stages`])
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use frame_scene::{FrameScene, Light, ViewKind};
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, last_stages, nothing, texel_viewport};
use crate::passes::Pass;
use crate::lighting::Lighting;
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};
use crate::volumes::GridCamera;
use crate::volumes_gpu::SkyTinting;

/// The stage's name.
pub const NAME: &str = "volumes";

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
/// - with neither, none: the caller draws them with the air.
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
/// the air, which lie over them (the fog's among them). The fog quad's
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
                        "3D sky: view {view}'s bodies draw after op {sky} {}; over them before the air: [{}]",
                        name(sky),
                        over.join(", ")
                    );
                }
                None => logging::info!(
                    target: "sky_bodies",
                    "3D sky: view {view} has no sky or fog stage this frame; its bodies draw with the air after op {anchor} {}",
                    name(anchor)
                ),
            }
        }
    });
}

/// The chosen lights of game view `view` (Vibey lighting's choice,
/// `light_choice::choose`, whatever the Lighting value), each with its
/// datum.
fn lights_of(scene: &FrameScene, choice: &crate::light_choice::LightChoice, view: u8) -> Vec<(u32, Light)> {
    let Some(index) = scene.views.iter().position(|v| v.key.kind == ViewKind::Game && v.key.view == view) else {
        return Vec::new();
    };
    let Some(chosen) = choice.views.iter().find(|c| c.view as usize == index) else {
        return Vec::new();
    };
    chosen
        .lit
        .iter()
        .filter_map(|&i| scene.lights.get(i as usize))
        .map(|l| (l.handle, l.clone()))
        .take(crate::volumes::MAX_LIGHTS)
        .collect()
}

/// The volumetrics stage of each game view with a usable camera, by the
/// index of the op it follows; none unless `lighting` is Evolved or
/// Dynamic and `vol.on` ([`crate::volumes::runs`]).
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras, scene: &Arc<FrameScene>, lighting: Lighting) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    // Under a Lighting with no grid (Retail), the 3D sky's bodies still draw:
    // a sky-only stage, lit by the sky tag's sun at the level's own time.
    let sky_only = !crate::volumes::runs(lighting);
    if sky_only && crate::sky_bodies::drawn().is_empty() {
        return Vec::new();
    }
    let anchors = last_stages(ops, before_transparents);
    if anchors.is_empty() {
        return Vec::new();
    }
    let bodies = !crate::sky_bodies::drawn().is_empty();
    let skies = if bodies { body_stages(ops) } else { Vec::new() };
    let count = crate::sky_bodies::drawn().len();
    let runs = if bodies { body_runs(ops, count) } else { Vec::new() };
    let split = if bodies { split_views(ops) } else { Vec::new() };
    if bodies {
        note_order(ops, &skies, &anchors);
    }
    let choice = crate::light_choice::choose(scene);
    let cut = scene.cut.0 != 0;
    let mut out: Vec<(usize, SlotAt, Box<dyn Stage>)> = Vec::new();
    for (index, view) in anchors {
        let Some(camera) = cameras.get(view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let lights = if sky_only { Vec::new() } else { lights_of(scene, &choice, view) };
        let planar = cameras.view_fog(view).as_ref().and_then(crate::volumes::planar_row);
        let sky_at = runs.iter().find(|(_, v, _)| *v == view).map(|&(i, _, _)| i);
        // The bodies after the sky (or, with none, before the view's first
        // fog), under the fog, in the live sun (the 3D sky's sun is the clock's
        // under any Lighting and with the grid off).
        // Whether the early stage drew its bodies this frame: with nothing
        // noted yet (the first frame of a map, before the world stage has
        // noted the sun) it draws none, and the view's air then draws them.
        let drew = Arc::new(AtomicBool::new(false));
        // One stage per place; the sky's tint where the unsplit sky had it.
        let places: Vec<(usize, u32)> = runs.iter().filter(|(_, v, _)| *v == view).map(|&(at, _, mask)| (at, mask)).collect();
        let last_sky = skies.iter().find(|(_, v)| *v == view).map(|&(i, _)| i);
        let mut first_body = true;
        for (at, mask, tinting) in tinted_places(&places, split.contains(&view), last_sky) {
            let early = VolumesStage { view, camera, rect, cut, lights: Vec::new(), planar, sky_only: true, live: !sky_only, disc: sky_only, grid_owner: !sky_only, early_sky: false, early_drew: Some(drew.clone()), mask, tinting, first_body: first_body && mask != 0 };
            first_body &= mask == 0;
            out.push((at, SlotAt { slot: Slot::AfterLights, view }, Box::new(early)));
        }
        if sky_only {
            // Neither a sky nor a fog stage: the bodies go with the air's
            // anchor.
            if sky_at.is_none() {
                let late = VolumesStage { view, camera, rect, cut, lights, planar, sky_only: true, live: false, disc: true, grid_owner: false, early_sky: false, early_drew: None, mask: present(count), tinting: SkyTinting::Before, first_body: false };
                out.push((index, SlotAt { slot: Slot::AfterLights, view }, Box::new(late)));
            }
            continue;
        }
        crate::volumes::note_planned(view);
        let main = VolumesStage { view, camera, rect, cut, lights, planar, sky_only: false, live: true, disc: false, grid_owner: false, early_sky: sky_at.is_some(), early_drew: sky_at.map(|_| drew.clone()), mask: present(count), tinting: SkyTinting::Before, first_body: false };
        out.push((index, SlotAt { slot: Slot::AfterLights, view }, Box::new(main)));
    }
    out
}

/// Whether a sky-only stage draws the sun's disc: when it was made to
/// (`disc`, a view with no grid), or when the view's grid stage
/// (`grid_owner`) is skipped in this walk, a two-eye draw without `vol.vr`
/// (the grid stage returns nothing then, and its apply pass is the only
/// other place the disc is drawn). One disc a view and eye, never none and
/// never two.
pub(super) fn disc_here(disc: bool, grid_owner: bool, stereo: bool, vr: bool) -> bool {
    disc || (grid_owner && stereo && !vr)
}

/// One view's grid and apply pass.
struct VolumesStage {
    view: u8,
    /// The view's camera as this walk draws it (a VR eye's own).
    camera: frame_scene::RenderCamera,
    rect: (u32, u32, u32, u32),
    cut: bool,
    lights: Vec<(u32, Light)>,
    /// The level's planar fog from the view's fog block, as density.
    planar: Option<[f32; 4]>,
    /// No grid: only the 3D sky's bodies ([`crate::volumes_gpu::Volumes::encode_sky`]).
    sky_only: bool,
    /// The sky-only stage takes the frame's tint and sun (a Lighting whose
    /// air draws). The 3D sky takes the live sun whatever this says
    /// ([`crate::volumes_gpu::sky_stage_live`]).
    live: bool,
    /// The sky-only stage draws the sun's disc where it lays the air: the view
    /// has no grid and so no apply pass to draw it (one disc, never two).
    disc: bool,
    /// The view has a grid stage whose apply pass would draw the disc: the
    /// early sky stage then draws it itself in a two-eye walk that skips the
    /// grid ([`disc_here`]).
    grid_owner: bool,
    /// The bodies and the tint already drew after the sky.
    early_sky: bool,
    /// The flag the sky-only stage sets when it drew its bodies; the air's
    /// stage reads it, so a frame whose early stage drew nothing is not left
    /// without bodies. `None` for a stage with no early partner.
    early_drew: Option<Arc<AtomicBool>>,
    /// The bodies (bit `i` for body `i`) a sky-only stage draws.
    mask: u32,
    /// Where a sky-only stage lays the sky's tint.
    tinting: SkyTinting,
    /// The view's first stage that draws bodies: at night its hole pass
    /// sets the alpha the later ones lay over
    /// ([`crate::volumes_gpu::Volumes::encode_sky`]).
    first_body: bool,
}

impl Stage for VolumesStage {
    fn name(&self) -> &'static str {
        NAME
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let eyes = crate::immersive::walk_eyes();
        // A two-eye draw has its grid only under `vol.vr`, until measured.
        if eyes.is_some() && !crate::volumes::dials().vr && !self.sky_only {
            return StageWork::Encoded(nothing());
        }
        let (Some(lens), Some(grid)) = (GridCamera::of(&self.camera), GridCamera::of(&crate::immersive::walk_cover_or(self.camera))) else {
            return StageWork::Encoded(nothing());
        };
        let volumes = crate::volumes_gpu::shared_for(&t.device);
        let mut volumes = volumes.lock().unwrap_or_else(|e| e.into_inner());
        // The 3D sky's bodies wear their painted parts' pictures.
        volumes.sync_paint(&t.device, &t.queue);
        let work = crate::volumes_gpu::ViewWork {
            colour: &t.color,
            format: t.color_format,
            depth: &t.depth,
            size: t.size,
            rect: texel_viewport(self.rect, t.size),
            view: self.view,
            lens,
            far: self.camera.far,
            grid,
            draw: eyes.map(|w| w.draw),
            cut: self.cut,
            lights: &self.lights,
            planar: self.planar,
            early_sky: self.early_sky && self.early_drew.as_ref().is_none_or(|d| d.load(Ordering::Relaxed)),
        };
        // The blocks are staged in the submission's upload ring and copied
        // in by the commands, ahead of the passes.
        let stage = |bytes: &[u8]| t.uploads.stage(&t.device, &t.queue, bytes);
        if self.sky_only {
            let disc = disc_here(self.disc, self.grid_owner, eyes.is_some(), crate::volumes::dials().vr);
            let Some((commands, draws)) = volumes.encode_sky(&t.device, &work, &stage, self.live, self.mask, self.tinting, self.first_body, disc) else {
                return StageWork::Encoded(nothing());
            };
            if let Some(drew) = &self.early_drew {
                drew.store(true, Ordering::Relaxed);
            }
            return StageWork::Encoded(ExternalEncoded { ranges: 0, draws, passes: 1, commands });
        }
        let Some((commands, builds)) = volumes.encode(&t.device, &work, &stage) else {
            return StageWork::Encoded(nothing());
        };
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 1, passes: 1 + usize::from(builds), commands })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX: usize = sky_light::sky3d::MAX_BODIES;

    /// Every combination of grid ownership, eyes and `vol.vr`: the sky stage
    /// draws the disc exactly when no apply pass will, so a two-eye walk
    /// without the grid still has its one disc in each eye.
    #[test]
    fn one_disc_whichever_stage_runs() {
        // (disc made, grid owner, stereo, vr, the sky stage draws it)
        for (disc, owner, stereo, vr, drawn) in [
            (true, false, false, false, true),
            (true, false, true, false, true),
            (false, true, false, false, false),
            (false, true, false, true, false),
            (false, true, true, true, false),
            (false, true, true, false, true),
        ] {
            assert_eq!(disc_here(disc, owner, stereo, vr), drawn, "disc {disc} owner {owner} stereo {stereo} vr {vr}");
        }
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

    /// A sky stage that does not mirror but says it draws the sky (a
    /// Halo 3 sky's parts).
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
    /// is not that fog, and a view with neither has none (the air's
    /// anchor).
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

    /// The grid follows each view's last opaque or light stage, never a
    /// transparent one: the transparents draw over the air.
    #[test]
    fn the_air_goes_before_each_views_transparents() {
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
    fn nothing_is_planned_under_retail_or_without_a_camera() {
        let scene = Arc::new(FrameScene::default());
        let cameras = Cameras::of(&scene, None);
        let ops = vec![stage(Slot::Opaque, 0)];
        for lighting in [Lighting::Retail] {
            assert!(plan(&ops, &cameras, &scene, lighting).is_empty(), "{lighting:?}");
        }
        assert!(plan(&ops, &cameras, &scene, Lighting::Dynamic).is_empty(), "no camera for the view, no stage");
    }
}
