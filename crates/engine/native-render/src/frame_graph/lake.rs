//! The lake mirrors (docs/engine/native-render/post/graphics-options.md,
//! "Reflections"): with Reflections at Planar or Full, each game view that
//! draws structure water other than the ocean (a water template's flat
//! part in any layer, [`crate::world::WaterPlane`]: Ivory Tower's and the
//! Delta temple's pools in layer 15; Delta Halo's lake is the ocean's) gets a
//! planar mirror of its largest water planes on screen, at most
//! [`PER_VIEW`].
//!
//! A mirror is the view's opaque world and objects and its sky drawn again
//! ([`super::Walk::lake_mirror`]) under the view's camera as drawn (a
//! display frame's blend, each VR eye its own) reflected about the plane
//! (`mirror::reflected`), with the oblique clip at the water
//! (`mirror::inputs`), into a target sized for its readers
//! (`Targets::lake`, [`target_size`]). It is drawn after the op
//! before the view's first stage that is layer 8 or draws water
//! ([`anchor`]), where the copy is taken (`reflections::plan`), and the
//! water passes read it: the march first, then the mirror at the
//! fragment's pixel moved by the bump's distortion, then the cube
//! (`shaders::psh::ssr::WGSL_LAKE`) or, for a pass that reads a reflection
//! image through the bump (a pool's), the image
//! (`shaders::psh::ssr::WGSL_POOL`).
//!
//! At Full the view's dominant reflective floor (a flat part of a
//! non-water material with a marked cube reflection in layer 8, in
//! practice the floor the player stands on) gets one more mirror of the
//! same kind, in the slot after the water's ([`choose_floor`], [`FLOOR_LIFT`];
//! docs/engine/native-render/post/graphics-options.md, "The floor
//! mirror"): the world's non-water passes read it where their fragment
//! lies on the plane (`shaders::psh::ssr::Floor`). A view's mirrors, water
//! and floor together, are at most [`PER_VIEW`]; water takes the slots
//! first.
//!
//! The mirror's cost is one replay of the view's opaque stages and sky per
//! plane: the world selected against the mirror's own volume
//! (`mirror::frustum_of`), with no GPU cull, and the objects of the view's
//! list the volume meets.

use frame_scene::{RenderCamera, transform};

use super::Cameras;
use crate::options::{Reflections, RenderOptions};
use crate::stage::FrameOp;
use crate::world::{Aabb, WaterPlane};

/// The most lake mirrors a view draws (`shaders::psh::ssr::LAKES`).
pub const PER_VIEW: usize = shaders::psh::ssr::LAKES;

/// Water planes this close in height are one mirror, their screen areas
/// summed.
pub const SAME_HEIGHT: f32 = 0.05;

/// Floor parts this close in height to the first of a group are one
/// plane, their screen areas summed (within
/// `shaders::psh::ssr::FLOOR_TOLERANCE`, which the fragment is read by).
pub const FLOOR_GROUP: f32 = 0.02;

/// The least screen a floor plane covers for a mirror to be drawn for it,
/// in [`screen_area`]'s units (the whole screen is 4): a twentieth of the
/// screen. A floor under that is too little to pay a replay of the view.
pub const FLOOR_MIN_AREA: f32 = 0.2;

/// How far above its plane a floor mirror's clip is, world units: the
/// floor's own parts are coplanar with it and must not draw into the
/// mirror, where the camera sees their back.
pub const FLOOR_LIFT: f32 = 0.02;

/// One lake mirror of a frame: drawn after op `at` for game view `view`
/// into lake target `slot`, the water at `height`, or, with `floor`, the
/// view's reflective floor there (after the water's slots).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LakeMirror {
    pub at: usize,
    pub view: u8,
    pub slot: usize,
    pub height: f32,
    /// All views share the targets. Every reader must allow filtering.
    pub filtered: bool,
    pub floor: bool,
}

/// Halve each filtered axis even below 720p. A smaller scene
/// never allocates a larger mirror. Pixel-addressed passes stay 1:1.
pub(super) fn target_size((w, h): (u32, u32), filtered: bool) -> (u32, u32) {
    if filtered {
        (w.div_ceil(2), h.div_ceil(2))
    } else {
        (w, h)
    }
}

/// A filtered mirror can serve one more display frame at the same
/// projection. The water still samples it with the current wave field.
/// Alternate the two heights so both never skip on the same draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Image {
    pub epoch: u64,
    pub view: u8,
    pub height: f32,
    pub words: [u32; 48],
    pub scissor: Option<gfx::ScissorRect>,
    pub options: RenderOptions,
    pub clear: [f32; 4],
}

#[derive(Default)]
pub(super) struct History([Option<(u64, Image)>; PER_VIEW]);

impl History {
    /// Record only an image that was actually drawn. Even identical
    /// cameras refresh objects, lighting and sky every other frame.
    pub fn reuse(&mut self, draw: u64, slot: usize, image: Option<Image>) -> bool {
        let previous = self.0[slot].take();
        let Some(image) = image else { return false };
        if draw % 2 != slot as u64 && previous.is_some_and(|(at, key)| at + 1 == draw && key == image) {
            return true;
        }
        self.0[slot] = Some((draw, image));
        false
    }
}

/// The frame's lake mirrors: for each game view with water planes and an
/// op before its [`anchor`], the heights [`choose`] picks from the planes
/// of all its stages, at the op before the anchor. None for Retail.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras, options: RenderOptions) -> Vec<LakeMirror> {
    if options.reflections == Reflections::Retail {
        return Vec::new();
    }
    // Each game view's water planes and its anchor, in op order.
    let mut filtered = true;
    let mut views: Vec<(u8, Option<usize>, Vec<WaterPlane>, Vec<WaterPlane>)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        if !slot.slot.in_game_view() {
            continue;
        }
        let planes = stage.water_planes();
        if !planes.is_empty() {
            filtered &= stage.filtered_water_mirrors();
        }
        let floors = stage.reflective_planes();
        let anchors = stage.layer() == Some(super::reflections::LAYER) || !planes.is_empty();
        let n = match views.iter().position(|(v, _, _, _)| *v == slot.view) {
            Some(n) => n,
            None => {
                views.push((slot.view, None, Vec::new(), Vec::new()));
                views.len() - 1
            }
        };
        let (_, anchor, all, all_floors) = &mut views[n];
        if anchors && anchor.is_none() {
            *anchor = Some(i);
        }
        all.extend(planes);
        all_floors.extend(floors);
    }
    let mut out = Vec::new();
    for (view, anchor, planes, floors) in views {
        let Some(at) = anchor.and_then(|i| i.checked_sub(1)) else { continue };
        let Some(camera) = cameras.get(view) else { continue };
        let heights = choose(&camera, &planes);
        for (n, &height) in heights.iter().enumerate() {
            out.push(LakeMirror { at, view, slot: n, height, filtered, floor: false });
        }
        // Water has the slots first; the floor takes one that is left.
        if options.reflections == Reflections::Full
            && heights.len() < PER_VIEW
            && let Some(height) = choose_floor(&camera, &floors, &heights)
        {
            out.push(LakeMirror { at, view, slot: heights.len(), height, filtered, floor: true });
        }
    }
    // A floor mirror is loaded at the view's own pixels
    // (`shaders::psh::ssr::WGSL_FLOOR`), and every view shares the targets:
    // a frame with one keeps them full size.
    if out.iter().any(|m| m.floor) {
        for m in &mut out {
            m.filtered = false;
        }
    }
    out
}

/// Clip only for a single filtered reader. An additional reader could
/// sample another part of the mirror, even from a sloped patch of water.
pub(super) fn scissor(ops: &[FrameOp], cameras: &Cameras, lake: &LakeMirror, size: (u32, u32)) -> Option<gfx::ScissorRect> {
    if !lake.filtered {
        return None;
    }
    let mut readers = ops.iter().filter_map(|op| match op {
        FrameOp::Stage { slot, stage } if slot.view == lake.view && slot.slot.in_game_view() && stage.filtered_water_mirrors() => Some(stage),
        _ => None,
    });
    let stage = readers.next()?;
    if readers.next().is_some() {
        return None;
    }
    stage.water_mirror_scissor(&cameras.get(lake.view)?, lake.height, size)
}

/// Whether op `i` of `ops` is where game view `view`'s mirrors and copy go
/// before: the view's first stage that is layer 8 or draws water
/// ([`crate::stage::Stage::water_planes`]), as [`plan`] anchors them.
pub(crate) fn anchor(lakes: &[LakeMirror], view: u8, i: usize) -> bool {
    lakes.iter().any(|m| m.view == view && m.at + 1 == i)
}

/// The heights of the largest [`PER_VIEW`] water planes on `camera`'s
/// screen, largest first. Planes within [`SAME_HEIGHT`] of each other are
/// one, their areas summed; a plane the camera is not above, or that
/// covers none of the screen, is left out.
pub fn choose(camera: &RenderCamera, planes: &[WaterPlane]) -> Vec<f32> {
    let mut heights: Vec<(f32, f32)> = Vec::new();
    for p in planes {
        if camera.position[2] <= p.height {
            continue;
        }
        let area = screen_area(camera, &p.bounds, p.height);
        if area.is_nan() || area <= 0.0 {
            continue;
        }
        match heights.iter_mut().find(|(h, _)| (h - p.height).abs() <= SAME_HEIGHT) {
            Some((_, a)) => *a += area,
            None => heights.push((p.height, area)),
        }
    }
    heights.sort_by(|a, b| b.1.total_cmp(&a.1));
    heights.into_iter().take(PER_VIEW).map(|(h, _)| h).collect()
}

/// The height of the reflective floor `camera` sees most of: of `floors`
/// (a view's flat reflective parts), the planes the camera is above and
/// that cover some of its screen, parts within [`FLOOR_GROUP`] of the first
/// of a group are one plane, their areas summed; the largest group whose
/// area is at least [`FLOOR_MIN_AREA`], and not at a height `water` already
/// mirrors (within [`SAME_HEIGHT`]). The group's first part's height is
/// the plane.
pub fn choose_floor(camera: &RenderCamera, floors: &[WaterPlane], water: &[f32]) -> Option<f32> {
    let mut groups: Vec<(f32, f32)> = Vec::new();
    for p in floors {
        if camera.position[2] <= p.height || water.iter().any(|w| (w - p.height).abs() <= SAME_HEIGHT) {
            continue;
        }
        let area = screen_area(camera, &p.bounds, p.height);
        if area.is_nan() || area <= 0.0 {
            continue;
        }
        match groups.iter_mut().find(|(h, _)| (h - p.height).abs() <= FLOOR_GROUP) {
            Some((_, a)) => *a += area,
            None => groups.push((p.height, area)),
        }
    }
    groups
        .into_iter()
        .filter(|&(_, a)| a >= FLOOR_MIN_AREA)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| h)
}

/// The screen `camera` sees of the rectangle of `bounds` at `height`, in
/// normalized device units (the whole screen is 4): the rectangle clipped
/// to the space in front of the camera and to the four sides, then its
/// area.
pub fn screen_area(camera: &RenderCamera, bounds: &Aabb, height: f32) -> f32 {
    let vp = camera.view_projection();
    let (lo, hi) = (bounds.min, bounds.max);
    let mut poly: Vec<[f32; 4]> = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]]
        .iter()
        .map(|&[x, y]| transform(&vp, [x, y, height, 1.0]))
        .collect();
    let sides: [fn(&[f32; 4]) -> f32; 5] = [
        |p| p[3] - 1e-4,
        |p| p[3] + p[0],
        |p| p[3] - p[0],
        |p| p[3] + p[1],
        |p| p[3] - p[1],
    ];
    for side in sides {
        poly = clip(&poly, side);
        if poly.len() < 3 {
            return 0.0;
        }
    }
    let ndc: Vec<[f32; 2]> = poly.iter().map(|p| [p[0] / p[3], p[1] / p[3]]).collect();
    let twice: f32 = (0..ndc.len()).map(|i| {
        let (a, b) = (ndc[i], ndc[(i + 1) % ndc.len()]);
        a[0] * b[1] - b[0] * a[1]
    }).sum();
    0.5 * twice.abs()
}

/// `poly` cut to where `side` is not negative (Sutherland-Hodgman, one
/// plane).
fn clip(poly: &[[f32; 4]], side: fn(&[f32; 4]) -> f32) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, a) in poly.iter().enumerate() {
        let b = &poly[(i + 1) % poly.len()];
        let (da, db) = (side(a), side(b));
        if da >= 0.0 {
            out.push(*a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            out.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::program::ViewInputs;
    use crate::stage::{Stage, StageWork};
    use frame_types::{Slot, SlotAt};
    use gfx::external::ExternalAttachments;

    #[test]
    fn stationary_filtered_mirrors_rotate_and_invalidate_on_changes() {
        let image = Image { epoch: 1, view: 0, height: 2.0, words: [0; 48], scissor: None, options: RenderOptions::default(), clear: [0.0; 4] };
        let mut history = History::default();
        for draw in 0..8 {
            let reused = [0, 1].map(|slot| history.reuse(draw, slot, Some(image)));
            assert_eq!(reused, [draw % 2 == 1, draw != 0 && draw % 2 == 0]);
        }
        let mut moved = image;
        moved.words[7] = 1;
        for next in [None, Some(moved), Some(Image { view: 1, ..image }), Some(Image { epoch: 2, ..image }),
            Some(Image { height: 0.5, ..image }), Some(Image { scissor: Some(gfx::ScissorRect::default()), ..image })] {
            assert!(!history.reuse(8, 0, Some(image)));
            assert!(!history.reuse(9, 0, next));
        }
        assert!(!history.reuse(13, 0, Some(image)));
    }

    /// The invented scene: the camera 10 units above the water at z 0,
    /// looking down at 45 degrees along +x with a 1.2 radian lens, so the
    /// screen holds the water from about x 2 to x 53.
    pub(crate) fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0, 0.0, 10.0],
            forward: [1.0, 0.0, -1.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 1000.0,
        }
    }

    fn lake(x: [f32; 2], y: [f32; 2], height: f32) -> WaterPlane {
        WaterPlane { height, bounds: Aabb { min: [x[0], y[0], height], max: [x[1], y[1], height] } }
    }

    /// A tall box standing on the far bank, above and behind the top of
    /// the screen: off the view's screen, so the march cannot find it.
    const TOWER: Aabb = Aabb { min: [150.0, -5.0, 0.0], max: [160.0, 5.0, 120.0] };

    fn ndc(clip: [f32; 4]) -> [f32; 2] {
        [clip[0] / clip[3], clip[1] / clip[3]]
    }

    fn apply(rows: &[[f32; 4]], p: [f32; 3]) -> [f32; 4] {
        std::array::from_fn(|r| rows[r][0] * p[0] + rows[r][1] * p[1] + rows[r][2] * p[2] + rows[r][3])
    }

    /// Looking down at the lake, the tower above the top of the screen is
    /// in the lake's mirror on the far side of the water: through the
    /// mirrored view it lands on the screen's upper half, at the pixel
    /// whose water is its reflection, and the mirror's volume holds it
    /// where the view's does not. The plane is chosen for the view.
    #[test]
    fn the_far_side_of_the_lake_holds_the_tower_above_the_screen() {
        let cam = camera();
        let water = lake([0.0, 200.0], [-100.0, 100.0], 0.0);
        assert_eq!(choose(&cam, &[water]), [0.0]);
        let view = ViewInputs::from_camera(&cam, (640, 480));
        let top = [155.0, 0.0, 50.0];
        let seen = ndc(apply(&view.constants[..4], top));
        assert!(seen[1] > 1.0, "the tower is above the view's screen: {seen:?}");
        let words = super::super::mirror::reflected(&view.constants, water.height);
        let mirrored = super::super::mirror::inputs(&view, &words, water.height, None);
        let rows = &mirrored.constants[..4];
        let shown = ndc(apply(rows, top));
        assert!(shown[0].abs() < 1.0 && shown[1].abs() < 1.0, "in the mirror: {shown:?}");
        assert!(shown[1] > 0.0, "on the far side, the screen's upper half: {shown:?}");
        // The water at that pixel is where the ray from the camera to the
        // tower's reflection crosses the plane.
        let image = [top[0], top[1], -top[2]];
        let t = cam.position[2] / (cam.position[2] - image[2]);
        let crossing = std::array::from_fn(|k| cam.position[k] + (image[k] - cam.position[k]) * t);
        let at = ndc(apply(&view.constants[..4], crossing));
        assert!((at[0] - shown[0]).abs() < 1e-3 && (at[1] - shown[1]).abs() < 1e-3, "{at:?} {shown:?}");
        assert!(crossing[0] > 0.0 && crossing[0] < 200.0, "on the lake: {crossing:?}");
        // The mirror's volume selects the tower; the view's own does not.
        assert!(super::super::mirror::frustum_of(&mirrored).may_see(&TOWER));
        assert!(!crate::cull::Frustum::from_view_projection(&cam.view_projection()).may_see(&TOWER));
    }

    /// The largest planes on screen first, two at most; planes of one
    /// height are one; a plane above the camera or off the screen is none.
    #[test]
    fn the_largest_two_planes_on_screen_are_mirrored() {
        let cam = camera();
        let big = lake([0.0, 60.0], [-40.0, 40.0], 0.0);
        let near_bank = lake([2.0, 6.0], [-1.0, 1.0], 1.0);
        let pond = lake([10.0, 30.0], [-10.0, 10.0], -2.0);
        let same = lake([0.0, 60.0], [40.0, 80.0], 0.02);
        let behind = lake([-60.0, -10.0], [-10.0, 10.0], 3.0);
        let above = lake([0.0, 60.0], [-40.0, 40.0], 12.0);
        assert_eq!(choose(&cam, &[near_bank, pond, big, same, behind, above]), [0.0, -2.0]);
        assert!(screen_area(&cam, &behind.bounds, behind.height) == 0.0, "behind the camera");
        let whole = screen_area(&cam, &lake([-1000.0, 1000.0], [-1000.0, 1000.0], 0.0).bounds, 0.0);
        assert!((whole - 4.0).abs() < 1e-3, "a plane under the whole screen covers all of it: {whole}");
    }

    /// A water part is a plane only flat and spread; templates in a
    /// `water` folder are water.
    #[test]
    fn a_flat_part_of_a_water_template_is_a_plane() {
        let flat = Aabb { min: [0.0, 0.0, 3.0], max: [9.0, 4.0, 3.004] };
        assert!(WaterPlane::of(&flat).is_some_and(|p| (p.height - 3.002).abs() < 1e-5 && p.bounds == flat));
        assert_eq!(WaterPlane::of(&Aabb { max: [9.0, 4.0, 4.0], ..flat }), None, "sloped");
        assert_eq!(WaterPlane::of(&Aabb { max: [0.0, 4.0, 3.0], ..flat }), None, "a line");
        assert_eq!(WaterPlane::of(&Aabb::EMPTY), None);
        assert!(crate::world::is_water_template("shaders\\shader_templates\\water\\water_lake"));
        assert!(!crate::world::is_water_template("shaders\\shader_templates\\opaque\\tex_bump_env"));
        // The pools' and the sea's families; the shore's foam is not one.
        for t in ["water\\water_pool", "water\\water_pool_static", "water\\water_static"] {
            assert!(crate::world::is_water_template(&format!("shaders\\shader_templates\\{t}")), "{t}");
        }
        assert!(!crate::world::is_water_template("shaders\\shader_templates\\transparent\\waves"));
        assert!(!crate::world::is_water_template("shaders\\shader_templates\\transparent\\one_add"));
    }

    struct Probe(Option<u8>, Vec<WaterPlane>, bool);
    impl Stage for Probe {
        fn name(&self) -> &'static str {
            "probe"
        }
        fn layer(&self) -> Option<u8> {
            self.0
        }
        fn filtered_water_mirrors(&self) -> bool {
            self.2
        }
        fn water_planes(&self) -> Vec<WaterPlane> {
            self.1.clone()
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    pub(crate) fn stage(view: u8, layer: Option<u8>, planes: Vec<WaterPlane>) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Probe(layer, planes, false)) }
    }

    pub(crate) fn cameras() -> Cameras {
        Cameras {
            eye_view: false,
            views: vec![(0, camera()), (1, camera())],
            sealed: Vec::new(),
            fog: Vec::new(),
            aux: Vec::new(),
            counts: Default::default(),
        }
    }

    #[test]
    fn only_filtered_readers_can_share_smaller_mirrors() {
        let dedicated = || FrameOp::Stage {
            slot: SlotAt { slot: Slot::Opaque, view: 0 },
            stage: Box::new(Probe(Some(8), vec![lake([0.0, 60.0], [-40.0, 40.0], 0.0)], true)),
        };
        let full = RenderOptions { reflections: Reflections::Full, ..Default::default() };
        let mut ops = vec![stage(0, Some(7), Vec::new()), dedicated()];
        let mirrors = plan(&ops, &cameras(), full);
        assert_eq!(target_size((2560, 1662), mirrors[0].filtered), (1280, 831));
        assert_eq!(target_size((1921, 1081), true), (961, 541));
        assert_eq!(target_size((1280, 720), true), (640, 360));
        assert_eq!(target_size((960, 540), true), (480, 270));
        assert_eq!(target_size((512, 288), true), (256, 144));
        assert_eq!(target_size((1920, 540), true), (960, 270));
        ops.push(stage(1, Some(8), vec![lake([0.0, 60.0], [-40.0, 40.0], 0.0)]));
        let mixed = plan(&ops, &cameras(), full);
        assert_eq!(mixed.len(), 2);
        assert!(mixed.iter().all(|m| target_size((2560, 1662), m.filtered) == (2560, 1662)));
    }

    /// Planar and Full plan the view's mirrors after the op before its
    /// first layer-8 stage, one slot each; Retail, a view without water
    /// and a layer 8 that opens the frame plan none.
    #[test]
    fn mirrors_are_planned_before_the_views_layer_8() {
        let water = lake([0.0, 60.0], [-40.0, 40.0], 0.0);
        let pond = lake([10.0, 30.0], [-10.0, 10.0], -2.0);
        let ops = vec![
            stage(0, Some(7), Vec::new()),
            stage(0, Some(8), vec![water]),
            stage(0, Some(8), vec![pond]),
            stage(1, Some(8), Vec::new()),
        ];
        for reflections in [Reflections::Planar, Reflections::Full] {
            let planned = plan(&ops, &cameras(), RenderOptions { reflections, ..Default::default() });
            assert_eq!(
                planned,
                [LakeMirror { at: 0, view: 0, slot: 0, height: 0.0, filtered: false, floor: false }, LakeMirror { at: 0, view: 0, slot: 1, height: -2.0, filtered: false, floor: false }]
            );
        }
        assert!(plan(&ops, &cameras(), RenderOptions::default()).is_empty(), "Retail");
        assert!(plan(&ops[1..], &cameras(), RenderOptions { reflections: Reflections::Planar, ..Default::default() })
            .iter()
            .all(|m| m.view != 0), "no op before the view's layer 8");
    }

    /// A pool in layer 15 is mirrored like a lake: in a view with layer 8
    /// before the layer-8 stage, in a view with none before the pool's own
    /// stage; a layer 15 with no flat water anchors nothing.
    #[test]
    fn a_pool_in_layer_15_is_mirrored_before_the_first_water_or_layer_8() {
        let pool = lake([0.0, 60.0], [-40.0, 40.0], 0.0);
        let planar = RenderOptions { reflections: Reflections::Planar, ..Default::default() };
        let with_layer_8 = vec![stage(0, Some(7), Vec::new()), stage(0, Some(8), Vec::new()), stage(0, Some(15), vec![pool])];
        assert_eq!(plan(&with_layer_8, &cameras(), planar), [LakeMirror { at: 0, view: 0, slot: 0, height: 0.0, filtered: false, floor: false }]);
        let without = vec![stage(0, Some(7), Vec::new()), stage(0, Some(15), vec![pool])];
        let planned = plan(&without, &cameras(), planar);
        assert_eq!(planned, [LakeMirror { at: 0, view: 0, slot: 0, height: 0.0, filtered: false, floor: false }]);
        assert!(anchor(&planned, 0, 1) && !anchor(&planned, 0, 0) && !anchor(&planned, 1, 1));
        let dry = vec![stage(0, Some(7), Vec::new()), stage(0, Some(15), Vec::new())];
        assert!(plan(&dry, &cameras(), planar).is_empty());
    }
    /// A stage of layer 8 with water planes and reflective floors.
    struct Floors(Option<u8>, Vec<WaterPlane>, Vec<WaterPlane>);
    impl Stage for Floors {
        fn name(&self) -> &'static str {
            "floors"
        }
        fn layer(&self) -> Option<u8> {
            self.0
        }
        fn water_planes(&self) -> Vec<WaterPlane> {
            self.1.clone()
        }
        fn reflective_planes(&self) -> Vec<WaterPlane> {
            self.2.clone()
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    pub(crate) fn floor_stage(view: u8, layer: Option<u8>, water: Vec<WaterPlane>, floors: Vec<WaterPlane>) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Floors(layer, water, floors)) }
    }

    fn full() -> RenderOptions {
        RenderOptions { reflections: Reflections::Full, ..Default::default() }
    }

    /// Full plans the view's largest reflective floor one mirror, after the
    /// water's slots, flagged as a floor; Planar and Retail plan none.
    #[test]
    fn full_mirrors_the_dominant_floor_in_the_slot_after_the_water() {
        let floor = lake([0.0, 60.0], [-40.0, 40.0], 0.0);
        let ops = vec![stage(0, Some(7), Vec::new()), floor_stage(0, Some(8), Vec::new(), vec![floor])];
        assert_eq!(plan(&ops, &cameras(), full()), [LakeMirror { at: 0, view: 0, slot: 0, height: 0.0, filtered: false, floor: true }]);
        for reflections in [Reflections::Retail, Reflections::Planar] {
            assert!(plan(&ops, &cameras(), RenderOptions { reflections, ..Default::default() }).is_empty(), "{reflections:?}");
        }
        // A pond at another height takes slot 0; the floor is slot 1.
        let pond = lake([10.0, 30.0], [-10.0, 10.0], -2.0);
        let with_water = vec![stage(0, Some(7), Vec::new()), floor_stage(0, Some(8), vec![pond], vec![floor])];
        assert_eq!(
            plan(&with_water, &cameras(), full()),
            [LakeMirror { at: 0, view: 0, slot: 0, height: -2.0, filtered: false, floor: false }, LakeMirror { at: 0, view: 0, slot: 1, height: 0.0, filtered: false, floor: true }]
        );
    }

    /// A view's mirrors are at most [`PER_VIEW`] and water takes the slots
    /// first; a floor at a height the water mirrors is the water's.
    #[test]
    fn water_takes_the_slots_before_the_floor() {
        let floor = lake([0.0, 60.0], [-40.0, 40.0], 0.0);
        let (a, b) = (lake([10.0, 30.0], [-10.0, 10.0], -2.0), lake([5.0, 25.0], [-30.0, -10.0], -4.0));
        let full_up = vec![stage(0, Some(7), Vec::new()), floor_stage(0, Some(8), vec![a, b], vec![floor])];
        let planned = plan(&full_up, &cameras(), full());
        assert_eq!(planned.len(), PER_VIEW);
        assert!(planned.iter().all(|m| !m.floor), "{planned:?}");
        let same = vec![stage(0, Some(7), Vec::new()), floor_stage(0, Some(8), vec![floor], vec![floor])];
        assert_eq!(plan(&same, &cameras(), full()), [LakeMirror { at: 0, view: 0, slot: 0, height: 0.0, filtered: false, floor: false }]);
    }

    /// The floor is the largest plane the camera is above, within the
    /// area's minimum; parts at one height are one plane.
    #[test]
    fn the_floor_is_the_largest_plane_the_camera_is_above() {
        let cam = camera();
        let big = lake([0.0, 60.0], [-40.0, 40.0], 0.0);
        let pond = lake([10.0, 30.0], [-10.0, 10.0], -2.0);
        assert_eq!(choose_floor(&cam, &[pond, big], &[]), Some(0.0));
        let ceiling = lake([0.0, 60.0], [-40.0, 40.0], 20.0);
        assert_eq!(choose_floor(&cam, &[ceiling], &[]), None, "a plane above the camera");
        let speck = lake([30.0, 31.0], [0.0, 1.0], 0.0);
        assert_eq!(choose_floor(&cam, &[speck], &[]), None, "under the area's minimum");
        assert!(screen_area(&cam, &speck.bounds, 0.0) < FLOOR_MIN_AREA);
        // Parts at one height (a hair apart) are one plane whose area is
        // theirs summed: each speck is under the minimum, four hundred of
        // them over it.
        let specks: Vec<WaterPlane> = (0..400).map(|n| lake([30.0, 31.0], [0.0, 1.0], 0.0 + 0.00002 * n as f32)).collect();
        assert_eq!(choose_floor(&cam, &specks[..1], &[]), None);
        assert_eq!(choose_floor(&cam, &specks, &[]), Some(0.0));
        assert_eq!(choose_floor(&cam, &[big], &[0.02]), None, "the water's height is the water's");
        assert_eq!(choose_floor(&cam, &[big], &[-2.0]), Some(0.0));
    }
}
