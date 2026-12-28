//! The live environment probe (docs/engine/native-render/post/graphics-options.md,
//! "Reflections", "The probe"; docs/engine/native-render/h1-live-reflections.md):
//! a cube of the world and sky around a point near a game view's camera,
//! which the view's marked cube reflections (visors, glass, metal:
//! `shaders::psh::PixelOptions::ssr_probe`) read where the march misses,
//! in place of the material's painted cube.
//!
//! | | Halo 2 level | Halo 1 level (`FrameScene::halo1`) |
//! |---|---|---|
//! | Rows | Full | Planar and Full |
//! | Mode | a campaign (`FrameScene::campaign`) | any |
//! | Views | the first game view that draws layer 8 | every game view ([`sites`]) |
//! | Faces | [`FACES_PER_FRAME`] a frame ([`Schedule::faces`]) | [`FACES_PER_FRAME`] a frame over all views in turn ([`Rota`]) |
//! | VR | each eye's walk its own cube | one cube for both eyes, at the eyes' midpoint ([`Schedules::plan`]) |
//!
//! - The point is the camera's (in a two-eye draw on a Halo 1 level, the
//!   eyes' midpoint), or the head of the nearest character-sized object
//!   the camera frames close up ([`subject`]: a cutscene's close shot, a
//!   marine beside the player).
//! - Each face is the view's opaque world stages and its sky drawn again
//!   ([`super::Walk::probe`], the mirrors' replay, `mirror::Replay::Probe`)
//!   under a 90-degree camera at the point ([`face_camera`]), into a
//!   [`SIZE`] colour and depth, then copied into the cube's face. Objects
//!   join only a world-material probe at Full. A character's own body
//!   would surround its probe, so subject probes keep the world and sky.
//! - A new cube, a cut or a jump of the point past [`JUMP`] draws all six
//!   faces at once; otherwise [`FACES_PER_FRAME`] faces a frame, the whole
//!   cube every three frames for one view, every twelve for four.
//! - The drawn faces' mips are box-filtered ([`Mips`]), so a curved or
//!   distant surface reads a level its footprint picks.
//!
//! The faces are drawn by right-handed cameras whose axes are the cube's
//! with world z turned, so the faces need no turned winding, and a
//! reflection reads the cube at `R` with its z turned
//! (`shaders::psh::ssr::probe_direction`).
//!
//! A selected world material can also request this cube at Planar or
//! Full ([`crate::stage::Stage::live_probe`]). Where the view has no
//! probe of its own, all views together draw one face a frame, including
//! on cuts. [`current`] exposes only complete cubes to the opaque pass.
//! Retail schedules no probe.

use frame_scene::{FrameScene, RenderCamera, ViewKind};
use frame_types::{Slot, SlotAt};

use super::Cameras;
use crate::options::{Reflections, RenderOptions};
use crate::program::ViewInputs;
use crate::stage::FrameOp;

thread_local! {
    static CURRENT: std::cell::RefCell<Option<wgpu::TextureView>> = const { std::cell::RefCell::new(None) };
}

/// The complete cube from this view's preceding frames, only while its
/// requesting world stage records. Mirrors and probe faces use the
/// authored environment, so the probe never reflects itself. Sample at
/// world reflection (x, y, -z). RGB holds the display colour.
pub fn current() -> Option<wgpu::TextureView> {
    CURRENT.with_borrow(Clone::clone)
}

/// Restores the enclosing view's binding on drop.
#[must_use]
pub struct Binding(Option<wgpu::TextureView>);

impl Drop for Binding {
    fn drop(&mut self) {
        CURRENT.replace(self.0.take());
    }
}

/// Scope a completed material probe to a stage's recording thread.
/// Callers outside the frame graph must supply a full, mipmapped cube.
pub fn bind(view: Option<wgpu::TextureView>) -> Binding {
    Binding(CURRENT.replace(view))
}

thread_local! {
    // Multiple material parts of a model share its exact scene sphere.
    static OBJECTS: std::cell::RefCell<std::collections::HashSet<[u32; 4]>> = std::cell::RefCell::default();
}

/// The six inward planes of one probe face and the probe's position.
/// A view only offers the opaque objects it already gathered.
pub struct ObjectCull {
    eye: [f32; 3],
    planes: [[f32; 4]; 6],
}

impl ObjectCull {
    /// `view` is the face's camera as passed to `Stage::record_mirrored`.
    pub fn new(view: &ViewInputs) -> Self {
        let [x, y, z, _] = view.constants[7];
        let planes = super::mirror::frustum_of(view).planes.map(|p| {
            let length = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            if length > 0.0 { p.map(|v| v / length) } else { [0.0; 4] }
        });
        Self { eye: [x, y, z], planes }
    }

    /// Keep objects intersecting this face, excluding the body around
    /// the eye and objects below one texel in diameter at the face centre.
    /// Count distinct accepted bounds for `render.stats`.
    pub fn visible(&self, (c, r): ([f32; 3], f32)) -> bool {
        let [x, y, z] = std::array::from_fn(|i| c[i] - self.eye[i]);
        let d2 = x * x + y * y + z * z;
        if !(r > 0.0 && d2 > r * r && d2 <= (SIZE as f32 * r).powi(2)) {
            return false;
        }
        if self.planes.iter().any(|p| p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3] < -r) {
            return false;
        }
        OBJECTS.with_borrow_mut(|objects| objects.insert([c[0], c[1], c[2], r].map(f32::to_bits)));
        true
    }
}

/// A face's edge, in texels.
pub const SIZE: u32 = 128;
/// The cube's mip levels, [`SIZE`] down to one texel.
pub const LEVELS: u32 = SIZE.ilog2() + 1;
/// The faces drawn a frame once the cube is whole.
pub const FACES_PER_FRAME: usize = 2;
/// A point that moves farther than this between frames (world units)
/// draws all six faces again.
pub const JUMP: f32 = 4.0;
/// The radius of the sphere a fragment's reflection ray is moved onto
/// before the probe is read (`shaders::psh::ssr::Probe::radius`), world
/// units: about the size of a room.
pub const RADIUS: f32 = 4.0;

/// A subject's bounding sphere radius, world units: a character's.
const SUBJECT_RADIUS: (f32, f32) = (0.15, 1.0);
/// The farthest a subject's centre is ahead of the camera, world units.
const SUBJECT_REACH: f32 = 2.0;
/// The widest a subject is off the camera's axis, as a tangent.
const SUBJECT_CONE: f32 = 0.5;
/// How far above its sphere's centre a subject's head is, in radii.
const HEAD_RISE: f32 = 0.6;

/// The probe one walk draws: after op `at`, for game view `view` (whose
/// drawn `camera` gives the faces' near and far planes), from `centre`,
/// the cube's `faces` (0 to 5: +x, -x, +y, -y, +z, -z). `ready`: the cube
/// held a whole image before this frame, so a pass drawn before the faces
/// (under the early rows, `reflections::plan_early`) may read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbePlan {
    pub at: usize,
    pub view: u8,
    pub centre: [f32; 3],
    pub camera: RenderCamera,
    pub faces: Vec<u8>,
    pub ready: bool,
}

/// Which faces a frame draws: all six for a new probe, a cut or a jump of
/// the point, else [`FACES_PER_FRAME`] in turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Schedule {
    next: u8,
    centre: Option<[f32; 3]>,
}

impl Schedule {
    /// The faces of a frame drawn from `centre`; `cut` when the scene is a
    /// cut (a load, a revert, a BSP switch).
    pub fn faces(&mut self, centre: [f32; 3], cut: bool) -> Vec<u8> {
        if self.whole(centre, cut) {
            self.next = 0;
            return (0..6).collect();
        }
        let faces = (0..FACES_PER_FRAME as u8).map(|k| (self.next + k) % 6).collect();
        self.next = (self.next + FACES_PER_FRAME as u8) % 6;
        faces
    }

    /// Whether a frame drawn from `centre` draws all six faces: a new
    /// cube, a `cut` or a jump past [`JUMP`]. Notes the centre.
    pub fn whole(&mut self, centre: [f32; 3], cut: bool) -> bool {
        let moved = self.centre.is_none_or(|c| {
            let d = [c[0] - centre[0], c[1] - centre[1], c[2] - centre[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() > JUMP
        });
        self.centre = Some(centre);
        cut || moved
    }

    /// Whether the cube was drawn in an earlier frame (whole: its first
    /// frame draws all six faces) and not forgotten since.
    pub fn ready(&self) -> bool {
        self.centre.is_some()
    }

    /// The next frame draws all six faces.
    pub fn forget(&mut self) {
        self.centre = None;
    }
}

/// The face budget a Halo 1 level's views share: [`FACES_PER_FRAME`] faces
/// a frame, taken in turn from each view's six (view by view, in the
/// order the frame lists them), so four views draw each cube whole every
/// twelve frames. A view drawing all six this frame ([`Schedule::whole`])
/// takes none of the budget.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rota {
    next: usize,
}

impl Rota {
    /// The faces of each of `whole.len()` views this frame: all six where
    /// `whole` is set, else what the budget gives it.
    pub fn faces(&mut self, whole: &[bool]) -> Vec<Vec<u8>> {
        let mut out: Vec<Vec<u8>> = whole.iter().map(|&w| if w { (0..6).collect() } else { Vec::new() }).collect();
        let slots = 6 * whole.len();
        if slots == 0 {
            return out;
        }
        self.next %= slots;
        let (mut taken, mut tried) = (0, 0);
        while taken < FACES_PER_FRAME && tried < slots {
            let slot = self.next;
            self.next = (self.next + 1) % slots;
            tried += 1;
            if whole[slot / 6] {
                continue;
            }
            out[slot / 6].push((slot % 6) as u8);
            taken += 1;
        }
        out
    }
}

/// Every view's [`Schedule`], a Halo 1 level's shared [`Rota`], and the
/// plans of the two-eye draw in progress: what the probes' faces are
/// chosen from. On a Halo 1 level a two-eye draw's walks share one
/// (`super::Targets::share_probes`), so the second eye's walk (and a
/// scope's ring) reads the cubes the first drew and draws none.
#[derive(Clone, Debug, Default)]
pub struct Schedules {
    views: Vec<(u8, Schedule)>,
    rota: Rota,
    /// Family-only probes share one face, rotating views before faces.
    family_next: usize,
    family_only: bool,
    /// The two-eye draw (`crate::immersive::WalkEyes::draw`) these plans
    /// were made in.
    drawn: Option<(u64, Vec<ProbePlan>)>,
    /// The frames planned (a two-eye draw's later walks are not counted)
    /// and each view's faces drawn ([`Tally`]): what [`Schedules::stats`]
    /// reads.
    frame: u64,
    tallies: Vec<(u8, Tally)>,
}

/// One view's faces since its cube was made: how many were drawn, and the
/// frame ([`Schedules`]' count) each face was last drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tally {
    faces_drawn: u64,
    drawn_at: [Option<u64>; 6],
}

/// One game view's probe as `render.stats` reads it (`reflections.probes`,
/// docs/extensions/agent/agent-api-render.md): the point it is drawn
/// from, the faces drawn since its cube was made, whether every face has
/// been drawn, how many frames old its oldest face is, and the distinct
/// object spheres admitted on its most recent face.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeStats {
    pub view: u8,
    pub centre: [f32; 3],
    pub faces_drawn: u64,
    pub whole: bool,
    pub age_frames: u64,
    pub objects: u64,
    /// Draws each stage recorded into the faces of the probe's last
    /// update, by stage name, in the order they first drew.
    pub stage_draws: Vec<(&'static str, u64)>,
}

impl Schedules {
    fn of(&mut self, view: u8) -> &mut Schedule {
        let n = match self.views.iter().position(|(v, _)| *v == view) {
            Some(n) => n,
            None => {
                self.views.push((view, Schedule::default()));
                self.views.len() - 1
            }
        };
        &mut self.views[n].1
    }

    /// Advance round robin only when a face is actually drawn. Otherwise
    /// an even interval and two views would starve the second player.
    fn family_turn(&mut self, views: usize, interval: u8) -> Option<usize> {
        if interval == 0 || !self.frame.is_multiple_of(u64::from(interval)) {
            return None;
        }
        let turn = self.family_next % views;
        self.family_next = (turn + 1) % views;
        Some(turn)
    }

    /// The probes of `sites` this frame, `cut` when the scene is a cut.
    /// A Halo 2 level's one site keeps its view's [`Schedule::faces`]; a
    /// Halo 1 level's (`halo1`) share the [`Rota`]. Within the two-eye
    /// draw `draw` on a Halo 1 level, the first walk plans and the others
    /// take its centres with no faces: one cube for both eyes. A view with
    /// no site is forgotten. A family-only site spreads even its first
    /// six faces over the shared budget.
    pub(crate) fn plan(&mut self, sites: &[Site], halo1: bool, cut: bool, draw: Option<u64>) -> Vec<ProbePlan> {
        let family_only = sites.first().is_some_and(|s| s.family_only);
        let shared = halo1 || family_only;
        if shared
            && let (Some(d), Some((at, plans))) = (draw, &self.drawn)
            && d == *at
        {
            return sites
                .iter()
                .filter_map(|s| {
                    let p = plans.iter().find(|p| p.view == s.view)?;
                    Some(ProbePlan { at: s.at, view: s.view, centre: p.centre, camera: s.camera, faces: Vec::new(), ready: p.ready })
                })
                .collect();
        }
        for (view, schedule) in &mut self.views {
            if family_only != self.family_only || !sites.iter().any(|s| s.view == *view) {
                schedule.forget();
            }
        }
        self.family_only = family_only;
        let plan = |s: &Site, faces: Vec<u8>, ready: bool| ProbePlan { at: s.at, view: s.view, centre: s.centre, camera: s.camera, faces, ready };
        let plans: Vec<ProbePlan> = if family_only {
            let turn = self.family_turn(sites.len(), crate::hot_params::probe_interval());
            sites.iter().enumerate().map(|(i, s)| {
                // A cut or teleport invalidates all six faces. The main
                // pass uses its authored cube while we refill this one.
                if self.of(s.view).whole(s.centre, cut) {
                    self.tally(s.view).drawn_at.fill(None);
                    self.of(s.view).next = 0;
                }
                let ready = self.tally(s.view).drawn_at.iter().all(Option::is_some);
                let mut faces = Vec::new();
                if Some(i) == turn {
                    let schedule = self.of(s.view);
                    faces.push(schedule.next);
                    schedule.next = (schedule.next + 1) % 6;
                }
                plan(s, faces, ready)
            }).collect()
        } else if halo1 {
            let (mut ready, mut whole) = (Vec::with_capacity(sites.len()), Vec::with_capacity(sites.len()));
            for s in sites {
                let schedule = self.of(s.view);
                ready.push(schedule.ready());
                whole.push(schedule.whole(s.centre, cut));
            }
            let faces = self.rota.faces(&whole);
            sites.iter().zip(faces).zip(ready).map(|((s, f), r)| plan(s, f, r)).collect()
        } else {
            sites
                .iter()
                .map(|s| {
                    let schedule = self.of(s.view);
                    let ready = schedule.ready();
                    plan(s, schedule.faces(s.centre, cut), ready)
                })
                .collect()
        };
        self.drawn = draw.filter(|_| shared).map(|d| (d, plans.clone()));
        self.frame += 1;
        for p in &plans {
            let frame = self.frame;
            let tally = self.tally(p.view);
            tally.faces_drawn += p.faces.len() as u64;
            for &face in &p.faces {
                tally.drawn_at[usize::from(face) % 6] = Some(frame);
            }
        }
        plans
    }

    fn tally(&mut self, view: u8) -> &mut Tally {
        let n = match self.tallies.iter().position(|(v, _)| *v == view) {
            Some(n) => n,
            None => {
                self.tallies.push((view, Tally::default()));
                self.tallies.len() - 1
            }
        };
        &mut self.tallies[n].1
    }

    /// `plans`' probes as `render.stats` reads them ([`ProbeStats`]).
    pub(crate) fn stats(&self, plans: &[ProbePlan]) -> Vec<ProbeStats> {
        plans
            .iter()
            .map(|p| {
                let tally = self.tallies.iter().find(|(v, _)| *v == p.view).map(|(_, t)| *t).unwrap_or_default();
                let oldest = tally.drawn_at.iter().map(|f| f.unwrap_or(0)).min().unwrap_or(0);
                ProbeStats {
                    view: p.view,
                    centre: p.centre,
                    faces_drawn: tally.faces_drawn,
                    whole: tally.drawn_at.iter().all(Option::is_some),
                    age_frames: self.frame.saturating_sub(oldest),
                    objects: 0,
                    stage_draws: Vec::new(),
                }
            })
            .collect()
    }

    /// Game view `view`'s cube was dropped (`super::Targets::end_draw`):
    /// its faces count from 0 again.
    pub(crate) fn drop_view(&mut self, view: u8) {
        self.tallies.retain(|(v, _)| *v != view);
    }
}

/// The probes the last display walk planned ([`publish`]): `None` before
/// any display walk.
static LAST: std::sync::Mutex<Option<Vec<ProbeStats>>> = std::sync::Mutex::new(None);

/// Notes the probes a display walk planned, for `render.stats`
/// ([`stats`]); a walk that plans none notes an empty list.
pub(crate) fn publish(probes: Vec<ProbeStats>) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(probes);
}

/// The probes the last display walk planned: `render.stats`'
/// `reflections.probes`. `None` before any display walk.
pub fn stats() -> Option<Vec<ProbeStats>> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The six faces of a cube (`faces[n]` face `n`'s `size` by `size` RGBA8
/// texels, the GPU's cube order: +x, -x, +y, -y, +z, -z) laid out as an
/// upright cross in world terms: the middle row looks west, north, east
/// and south (world -x, +y, +x, -y), with up (world +z) above north and
/// down below it, world up at the top of each. Each pixel is the texel
/// the GPU's cube addressing picks for its world direction with z turned
/// ([`shaders::psh::ssr::probe_direction`]), as a reflection reads the
/// probe; the six empty cells are clear. Returns the width, the height
/// (`4 size` by `3 size`) and the RGBA8 rows.
pub fn cross(faces: &[Vec<u8>; 6], size: u32) -> (u32, u32, Vec<u8>) {
    // (column, row) of the cell, and its forward and up in world space.
    const CELLS: [((u32, u32), [f32; 3], [f32; 3]); 6] = [
        ((1, 0), [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        ((0, 1), [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ((1, 1), [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ((2, 1), [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ((3, 1), [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        ((1, 2), [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ];
    let (width, height) = (4 * size, 3 * size);
    let mut out = vec![0u8; (width * height * 4) as usize];
    let cross3 = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    for ((col, row), forward, up) in CELLS {
        let right = cross3(forward, up);
        for y in 0..size {
            let t = 1.0 - 2.0 * (y as f32 + 0.5) / size as f32;
            for x in 0..size {
                let s = 2.0 * (x as f32 + 0.5) / size as f32 - 1.0;
                let world: [f32; 3] = std::array::from_fn(|k| forward[k] + s * right[k] + t * up[k]);
                let (face, u, v) = cube_texel(shaders::psh::ssr::probe_direction(world));
                let tx = ((u * size as f32) as u32).min(size - 1);
                let ty = ((v * size as f32) as u32).min(size - 1);
                let from = ((ty * size + tx) * 4) as usize;
                let to = (((row * size + y) * width + col * size + x) * 4) as usize;
                if let Some(texel) = faces[face].get(from..from + 4) {
                    out[to..to + 4].copy_from_slice(texel);
                }
            }
        }
    }
    (width, height, out)
}

/// The face and the face's `(u, v)` in 0..1 the GPU's cube addressing
/// reads along `d` (the major axis picks the face; WebGPU's, D3D's and
/// Vulkan's convention).
fn cube_texel(d: [f32; 3]) -> (usize, f32, f32) {
    let [x, y, z] = d;
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let (face, sc, tc, ma) = if ax >= ay && ax >= az {
        if x > 0.0 { (0, -z, -y, ax) } else { (1, z, -y, ax) }
    } else if ay >= az {
        if y > 0.0 { (2, x, z, ay) } else { (3, x, -z, ay) }
    } else if z > 0.0 {
        (4, x, -y, az)
    } else {
        (5, -x, -y, az)
    };
    (face, 0.5 * (sc / ma + 1.0), 0.5 * (tc / ma + 1.0))
}

/// Where a frame's probe is drawn, before its faces are chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Site {
    pub at: usize,
    pub view: u8,
    pub centre: [f32; 3],
    pub camera: RenderCamera,
    pub family_only: bool,
}

/// A material requesting a shared world probe at Planar or Full.
fn requests(op: &FrameOp) -> bool {
    matches!(op, FrameOp::Stage { slot, stage } if slot.slot == Slot::Opaque && stage.live_probe())
        && crate::hot_params::probe_interval() != 0
}

// Cloud paint and another player's shoreline must not put geometry in
// this view's sky. A material probe can already exist below Full.
fn coastal_world(ops: &[FrameOp], view: u8, world: bool) -> bool {
    world && ops.iter().any(|op| matches!(op, FrameOp::Stage { slot, stage }
        if slot.view == view && slot.slot.in_game_view() && stage.water_probe()))
}

pub(super) fn share_eyes(ops: &[FrameOp], scene: &FrameScene, options: RenderOptions) -> bool {
    scene.halo1 || (options.reflections != Reflections::Retail && ops.iter().any(requests)
        && !(scene.campaign && options.reflections == Reflections::Full))
}

/// Where the frame's probes are drawn, before their faces are chosen.
///
/// A Halo 2 level: before the first game view's first layer-8 stage, from
/// [`subject`]'s head or the camera. Outside a campaign only a generated
/// sea can request this probe, centred on the camera. Both require Full.
///
/// A Halo 1 level (`FrameScene::halo1`): at Planar and Full, in any mode,
/// one for every game view: before the view's first stage that is layer 8
/// or later, or that draws water (where its lake mirrors and its
/// `reflection_copy` go), else after its last opaque stage; from
/// [`subject`]'s head or the camera, which in a two-eye draw (`eyes`) is
/// the eyes' midpoint, so both eyes plan one cube. Retail plans none.
pub(crate) fn sites(
    ops: &[FrameOp],
    cameras: &Cameras,
    options: RenderOptions,
    scene: &FrameScene,
    eyes: Option<&[RenderCamera; 2]>,
) -> Vec<Site> {
    if options.reflections == Reflections::Retail {
        return Vec::new();
    }
    let by_material = ops.iter().any(|op| matches!(op,
        FrameOp::Stage { slot, stage } if slot.slot == Slot::Opaque && stage.material_probes_only()));
    let all_views = scene.halo1 && !by_material;
    if !by_material && !all_views && let Some(site) = halo2_site(ops, cameras, options, scene) {
        return vec![site];
    }
    let mut views: Vec<u8> = Vec::new();
    for op in ops {
        if let FrameOp::Stage { slot, .. } = op
            && slot.slot.in_game_view()
            && (all_views || requests(op))
            && !views.contains(&slot.view)
        {
            views.push(slot.view);
        }
    }
    let mut out = Vec::new();
    for view in views {
        let stages = || {
            ops.iter().enumerate().filter_map(move |(i, op)| match op {
                FrameOp::Stage { slot, stage } if slot.view == view && slot.slot.in_game_view() => Some((i, slot.slot, stage)),
                _ => None,
            })
        };
        let anchor = stages()
            .find(|(_, _, stage)| stage.layer().is_some_and(|l| l >= super::reflections::LAYER) || !stage.water_planes().is_empty())
            .map(|(i, _, _)| i.checked_sub(1));
        let at = match anchor {
            Some(at) => at,
            None => stages().filter(|(_, slot, _)| *slot == Slot::Opaque).map(|(i, _, _)| i).next_back(),
        };
        let Some(at) = at else { continue };
        let Some(camera) = cameras.get(view) else { continue };
        let point = match eyes {
            Some(e) => RenderCamera { position: std::array::from_fn(|k| 0.5 * (e[0].position[k] + e[1].position[k])), ..camera },
            None => camera,
        };
        let centre = if all_views { subject(scene, view, &point).unwrap_or(point.position) } else { point.position };
        out.push(Site { at, view, centre, camera, family_only: !all_views });
    }
    out
}

/// A Halo 2 level's one site ([`sites`]).
fn halo2_site(ops: &[FrameOp], cameras: &Cameras, options: RenderOptions, scene: &FrameScene) -> Option<Site> {
    if options.reflections != Reflections::Full {
        return None;
    }
    // A coastal view may have a sorted water pass without any layer 8
    // parts. Draw its complete cube before the first consumer, including
    // layer 8 when present. Only one view owns the six-face budget.
    if !scene.campaign {
        let (water, view) = ops.iter().enumerate().find_map(|(i, op)| match op {
            FrameOp::Stage { slot, stage } if slot.slot.in_game_view() && stage.water_probe() => Some((i, slot.view)),
            _ => None,
        })?;
        let first = ops[..water].iter().position(|op| matches!(op, FrameOp::Stage { slot, stage }
            if slot.view == view && slot.slot.in_game_view() && stage.layer() == Some(super::reflections::LAYER)
        )).unwrap_or(water);
        let camera = cameras.get(view)?;
        return Some(Site { at: first.checked_sub(1)?, view, centre: camera.position, camera, family_only: false });
    }
    let (i, view) = ops.iter().enumerate().find_map(|(i, op)| match op {
        FrameOp::Stage { slot, stage } if slot.slot.in_game_view() && stage.layer() == Some(super::reflections::LAYER) => {
            Some((i, slot.view))
        }
        _ => None,
    })?;
    let at = i.checked_sub(1)?;
    let camera = cameras.get(view)?;
    let centre = subject(scene, view, &camera).unwrap_or(camera.position);
    Some(Site { at, view, centre, camera, family_only: false })
}

/// The frame's probes and whether they serve only world materials, which
/// require no screen copy or reflection rows in later stages.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras, options: RenderOptions, scene: &FrameScene, targets: &mut super::Targets) -> (Vec<ProbePlan>, bool) {
    let walk = crate::immersive::walk_eyes();
    let eyes = walk.as_ref().map(|w| w.eyes);
    let sites = sites(ops, cameras, options, scene, eyes.as_ref());
    let family_only = sites.first().is_some_and(|s| s.family_only);
    (targets.plan_probes(&sites, scene.halo1 && !family_only, scene.cut.0 != 0, walk.map(|w| w.draw)), family_only)
}

/// The head of the nearest character-sized object game view `view`
/// frames close up: of the view's objects, one whose sphere's radius is a
/// character's ([`SUBJECT_RADIUS`]), whose centre is ahead of `camera` by
/// more than its radius and at most [`SUBJECT_REACH`], within
/// [`SUBJECT_CONE`] of its axis; the head [`HEAD_RISE`] radii above the
/// centre.
pub fn subject(scene: &FrameScene, view: u8, camera: &RenderCamera) -> Option<[f32; 3]> {
    let v = scene.views.iter().find(|v| v.key.kind == ViewKind::Game && v.key.view == view)?;
    let f = camera.forward;
    let length = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
    if length.is_nan() || length <= 1e-6 {
        return None;
    }
    let f = [f[0] / length, f[1] / length, f[2] / length];
    let p = camera.position;
    scene
        .instances_of(v)
        .iter()
        .filter_map(|i| {
            let (c, r) = i.sphere;
            if r < SUBJECT_RADIUS.0 || r > SUBJECT_RADIUS.1 {
                return None;
            }
            let d = [c[0] - p[0], c[1] - p[1], c[2] - p[2]];
            let along = d[0] * f[0] + d[1] * f[1] + d[2] * f[2];
            if along <= r || along > SUBJECT_REACH {
                return None;
            }
            let side = [d[0] - along * f[0], d[1] - along * f[1], d[2] - along * f[2]];
            let side = (side[0] * side[0] + side[1] * side[1] + side[2] * side[2]).sqrt();
            (side <= along * SUBJECT_CONE).then_some((along, [c[0], c[1], c[2] + HEAD_RISE * r]))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, head)| head)
}

/// Face `face`'s camera at `centre`: a right-handed camera with a 90-degree
/// view of a square [`SIZE`], looking along the cube's axis with world z
/// turned, with the cube's face up turned likewise, `view`'s near and far.
/// Texel `(u, v)` of the face is then the world along the cube's direction
/// of that texel with z turned (`shaders::psh::ssr::probe_direction`).
pub fn face_camera(centre: [f32; 3], face: u8, view: &RenderCamera) -> RenderCamera {
    face_camera_of(centre, face, view, SIZE)
}

/// [`face_camera`] for a face `size` texels a side (the clouds' sky cube,
/// `clouds::SkyCube`, is smaller than the probe).
pub fn face_camera_of(centre: [f32; 3], face: u8, view: &RenderCamera, size: u32) -> RenderCamera {
    // The cube's axis and its texel rows' up (minus `tc`'s direction), z
    // turned.
    let (forward, up) = match face {
        0 => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        1 => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        2 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        3 => ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
        4 => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        _ => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    };
    RenderCamera {
        position: centre,
        forward,
        up,
        fov: std::f32::consts::FRAC_PI_2,
        projection_xy: None,
        viewport: [0, 0, size as i16, size as i16],
        near: view.near,
        far: view.far,
    }
}

/// `camera`'s view words (`c[0..12]`) as a game view gives them: the clip
/// rows at the face's guest size, the basis, the position and the
/// viewport.
pub fn face_words(camera: &RenderCamera) -> [u32; 48] {
    face_words_of(camera, SIZE)
}

/// [`face_words`] for a face `size` texels a side.
pub fn face_words_of(camera: &RenderCamera, size: u32) -> [u32; 48] {
    let mut v = crate::model_view::view_inputs(camera, [size, size], [size, size]);
    crate::program::set_game_view_block(&mut v.constants, camera);
    let mut words = [0u32; 48];
    for (w, x) in words.iter_mut().zip(v.constants.iter().flatten()) {
        *w = x.to_bits();
    }
    words
}

/// The game views' probes: each view's cube ([`ProbeTargets`]) with the
/// draw it was last used in, and the [`Schedules`] their faces are chosen
/// by (`super::Targets::plan_probes`, `super::Targets::with_probe`).
#[derive(Default)]
pub(crate) struct ProbeSet {
    pub cubes: Vec<(u8, ProbeTargets, u64)>,
    pub schedules: Schedules,
}

/// One view's probe: its cube, the face's colour and depth, and the mips'
/// pipeline (`super::Targets::with_probe`).
pub(crate) struct ProbeTargets {
    pub cube: wgpu::Texture,
    pub objects: u64,
    /// Draws by stage in the last update's faces ([`ProbeStats::stage_draws`]).
    pub stage_draws: Vec<(&'static str, u64)>,
    /// The cube, all its levels, as the objects sample it.
    pub view: wgpu::TextureView,
    pub colour: super::Target,
    pub depth: super::Target,
    pub mips: Mips,
}

impl ProbeTargets {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("reflection probe"),
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 6 },
            mip_level_count: LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The scene's format: the world's pipelines draw the faces.
            format: super::targets::COLOUR_FORMAT,
            // COPY_SRC: a test reads the faces back.
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = cube.create_view(&wgpu::TextureViewDescriptor {
            label: Some("reflection probe cube"),
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        Self {
            cube,
            objects: 0,
            stage_draws: Vec::new(),
            view,
            colour: super::Target::new(device, "reflection probe face", (SIZE, SIZE), super::targets::COLOUR_FORMAT, 1),
            depth: super::Target::new(device, "reflection probe depth", (SIZE, SIZE), super::targets::DEPTH_FORMAT, 1),
            mips: Mips::new(device),
        }
    }

    /// The bytes the probe holds, for the targets' stats.
    pub(crate) fn bytes(&self) -> u64 {
        use crate::target_stats::texture_bytes;
        let format = super::targets::COLOUR_FORMAT;
        texture_bytes(format, (SIZE, SIZE), LEVELS, 6)
            + texture_bytes(format, (SIZE, SIZE), 1, 1)
            + texture_bytes(super::targets::DEPTH_FORMAT, (SIZE, SIZE), 1, 1)
    }
}

/// The box filter that makes each drawn face's levels from the one above:
/// one compute pass, a dispatch per face and level. The probe's cube and
/// the clouds' sky cube (`clouds::SkyCube`) share it.
pub(crate) struct Mips {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

const MIPS_WGSL: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let p = vec2i(id.xy) * 2;
    let c = textureLoad(src, p, 0) + textureLoad(src, p + vec2i(1, 0), 0)
        + textureLoad(src, p + vec2i(0, 1), 0) + textureLoad(src, p + vec2i(1, 1), 0);
    textureStore(dst, vec2i(id.xy), c * 0.25);
}
"#;

impl Mips {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        const _: () = assert!(matches!(super::targets::COLOUR_FORMAT, wgpu::TextureFormat::Rgba8Unorm), "MIPS_WGSL stores rgba8unorm");
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("reflection probe mips"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: super::targets::COLOUR_FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("reflection probe mips"),
            source: wgpu::ShaderSource::Wgsl(MIPS_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("reflection probe mips"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("reflection probe mips"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, layout }
    }

    /// Levels 1 and on of `faces` of `cube` (a square cube in the scene's
    /// colour format), each from the level above.
    pub(crate) fn encode(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, cube: &wgpu::Texture, faces: &[u8]) -> u32 {
        let level = |face: u8, level: u32| {
            cube.create_view(&wgpu::TextureViewDescriptor {
                label: Some("reflection probe level"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: u32::from(face),
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let mut work = Vec::new();
        for &face in faces {
            for m in 1..cube.mip_level_count() {
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("reflection probe mips"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&level(face, m - 1)) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&level(face, m)) },
                    ],
                });
                work.push((group, (cube.width() >> m).max(1).div_ceil(8)));
            }
        }
        if work.is_empty() {
            return 0;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("reflection probe mips"),
            timestamp_writes: gfx::timing::pass_stamps("reflection probe mips").compute(),
        });
        pass.set_pipeline(&self.pipeline);
        for (group, groups) in &work {
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(*groups, *groups, 1);
        }
        work.len() as u32
    }

    /// Every face's groups of `cube` (levels 1 and on, each from the level
    /// above), made once for a cube that is kept and redrawn often
    /// (`clouds::PaintCube`): [`Self::encode_kept`] then makes nothing.
    pub(crate) fn kept_groups(&self, device: &wgpu::Device, cube: &wgpu::Texture) -> Vec<Vec<wgpu::BindGroup>> {
        let level = |face: u32, level: u32| {
            cube.create_view(&wgpu::TextureViewDescriptor {
                label: Some("clouds paint level"),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: face,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        (0..cube.depth_or_array_layers())
            .map(|face| {
                (1..cube.mip_level_count())
                    .map(|m| {
                        gfx::churn::create_bind_group(device, &wgpu::BindGroupDescriptor {
                            label: Some("clouds paint mips"),
                            layout: &self.layout,
                            entries: &[
                                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&level(face, m - 1)) },
                                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&level(face, m)) },
                            ],
                        })
                    })
                    .collect()
            })
            .collect()
    }

    /// Levels 1 and on of `faces` of a cube `width` texels a side through
    /// its kept groups ([`Self::kept_groups`]): one compute pass, nothing
    /// made. Returns the dispatches.
    pub(crate) fn encode_kept(&self, encoder: &mut wgpu::CommandEncoder, width: u32, groups: &[Vec<wgpu::BindGroup>], faces: &[u8]) -> u32 {
        if faces.is_empty() {
            return 0;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("clouds paint mips"),
            timestamp_writes: gfx::timing::pass_stamps("clouds paint mips").compute(),
        });
        pass.set_pipeline(&self.pipeline);
        let mut dispatches = 0;
        for &face in faces {
            for (i, group) in groups[usize::from(face)].iter().enumerate() {
                let n = (width >> (i + 1)).max(1).div_ceil(8);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(n, n, 1);
                dispatches += 1;
            }
        }
        dispatches
    }
}

/// A probe feeding object passes (late rows) must never capture them.
fn include_objects(late_rows: bool, reflections: Reflections) -> bool {
    !late_rows && reflections == Reflections::Full
}

impl super::Walk<'_, '_> {
    /// Draws the probe's `plan.faces` ([`face_camera`]) into game view
    /// `plan.view`'s cube: for each, its colour cleared to `clear` and its
    /// depth to the far plane, then the view's opaque world, eligible
    /// objects at Full and finally its sky, under the face's view
    /// ([`face_words`], `mirror::Replay::Probe`), the colour copied into
    /// the cube's face; then the drawn faces' mips. A plan with no faces
    /// (the second eye's of a shared cube) draws nothing.
    pub(super) fn probe(
        &mut self,
        ops: &mut [FrameOp],
        plan: &ProbePlan,
        clear: [f32; 4],
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        if plan.faces.is_empty() {
            return;
        }
        let device = self.gpu.device;
        let (cube, colour, depth) = self.targets.with_probe(device, plan.view, |p| (p.cube.clone(), p.colour.clone(), p.depth.clone()));
        // A probe with late rows serves objects themselves. Only the
        // on-demand material probe can include objects without feedback.
        let objects = include_objects(self.probes, self.options.reflections);
        if objects {
            OBJECTS.with_borrow_mut(|seen| seen.clear());
        }
        let into = CubeFaces { cube: &cube, colour: &colour, depth: &depth, size: SIZE, world: true, objects };
        // The faces' world reads the view's mean accumulation
        // (`face_accumulation`), taken from the view's own window of it.
        if let Some(accumulation) = self.target(frame_types::TargetRef::Game(1)) {
            let slot = SlotAt { slot: Slot::Opaque, view: plan.view };
            let window = super::view_window(&self.windows, slot, accumulation.size);
            self.face_accumulation = Some(super::face_accumulation::encode(device, &mut self.encoder, &accumulation, window));
        }
        let stage_draws = self.cube_faces(ops, plan.view, plan.centre, &plan.camera, &plan.faces, &into, clear, inputs);
        self.face_accumulation = None;
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("probe mips") });
        let encoder = &mut self.encoder;
        let dispatches = self.targets.with_probe(device, plan.view, |p| {
            p.objects = if objects { OBJECTS.with_borrow(|seen| seen.len() as u64) } else { 0 };
            p.stage_draws = stage_draws;
            p.mips.encode(device, encoder, &cube, &plan.faces)
        });
        if let Some(scope) = scope {
            scope.close(None);
        }
        if dispatches > 0 {
            self.report.stages += 1;
        }
    }

    /// Draws `faces` of the cube `into.cube` from `centre` ([`face_camera_of`]
    /// at `into.size`, with `camera`'s near and far): for each, `into`'s
    /// colour cleared to `clear` and its depth to the far plane, then, with
    /// `into.world`, game view `view`'s opaque world and, with
    /// `into.objects`, its objects, then its sky, under the face's view
    /// ([`face_words_of`], `mirror::Replay::Probe`), the colour copied into
    /// the cube's face. The live probe draws the world and the sky; the
    /// clouds' sky cube (`crate::clouds::SkyCube`) the sky alone.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cube_faces(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        centre: [f32; 3],
        camera: &RenderCamera,
        faces: &[u8],
        into: &CubeFaces<'_>,
        clear: [f32; 4],
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) -> Vec<(&'static str, u64)> {
        use crate::passes::Pass;
        let size = into.size;
        let mut drew: Vec<(&'static str, u64)> = Vec::new();
        let mut tally = |name: &'static str, draws: u64| match drew.iter_mut().find(|(n, _)| *n == name) {
            Some((_, d)) => *d += draws,
            None => drew.push((name, draws)),
        };
        // The live probe replays the sky tint and any 3D bodies.
        // The clouds' cubes keep the paint they are lit by.
        let places = if into.world { super::sky_stage::replay_places(ops, view) } else { Vec::new() };
        let coast = coastal_world(ops, view, into.world);
        let _reflecting = places.iter().any(|p| p.mask != 0).then(crate::sky_draw::reflect_scope);
        for &face in faces {
            self.clear_lake(into.colour, into.depth, clear);
            let lens = face_camera_of(centre, face, camera, size);
            let words = face_words_of(&lens, size);
            self.into_target = Some((into.colour.clone(), into.depth.clone()));
            for sky in [false, true] {
                if !sky && !into.world {
                    continue;
                }
                for (i, op) in ops.iter_mut().enumerate() {
                    let FrameOp::Stage { slot, stage } = op else { continue };
                    if slot.view != view || !slot.slot.in_game_view() {
                        continue;
                    }
                    let pass = stage.pass();
                    let is_sky = pass == Some(Pass::Sky);
                    let take = if sky {
                        // The paint cube takes the sky's model alone.
                        is_sky && stage.mirrors() && (!crate::clouds::replay().parts_alone() || stage.name() == "objects")
                    } else if slot.slot != Slot::Opaque || is_sky {
                        false
                    } else if pass == Some(Pass::Objects) {
                        into.objects && stage.probe_objects()
                    } else {
                        stage.mirrors()
                    };
                    let replay = super::mirror::Replay::Probe { words: &words, guest: (size, size) };
                    if take {
                        let before = self.report.draws;
                        self.stage_with(*slot, &mut **stage, inputs, Some(replay));
                        tally(stage.name(), self.report.draws - before);
                        if sky {
                            for place in places.iter().filter(|p| p.at == i) {
                                let before = self.report.draws;
                                self.stage_with(*slot, &mut *super::sky_stage::replayed(*place), inputs, Some(replay));
                                tally("sky place", self.report.draws - before);
                            }
                        }
                    }
                    // A generated shoreline can be the entire world in
                    // this view. The static stage may have nothing to replay.
                    if coast && !sky && slot.slot == Slot::Opaque {
                        for (index, group) in stage.probe_groups().iter().enumerate() {
                            let mut live = super::bodies::probe_group(index, group, lens);
                            let before = self.report.draws;
                            self.stage_with(*slot, &mut live, inputs, Some(replay));
                            tally("coast", self.report.draws - before);
                        }
                    }
                }
            }
            self.into_target = None;
            self.encoder.copy_texture_to_texture(
                into.colour.texture.as_image_copy(),
                wgpu::TexelCopyTextureInfo {
                    texture: into.cube,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: u32::from(face) },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            );
        }
        drew
    }

    /// The clouds' sky cube ([`crate::clouds::SkyCube`]) for game view
    /// `view`, when it is due ([`crate::clouds::SkyCube::due`]: never
    /// drawn, a `cut`, or every `SKY_REFRESH` frames): its six faces drawn
    /// from `camera`'s position with the view's sky stages alone
    /// ([`Self::cube_faces`]), then its levels and its numbers. A frame
    /// whose view draws no sky leaves the cube as it is.
    pub(super) fn sky_cube(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        camera: &RenderCamera,
        clear: [f32; 4],
        cut: bool,
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        use crate::clouds::SKY_SIZE;
        use crate::passes::Pass;
        let has_sky = ops.iter().any(|op| match op {
            FrameOp::Stage { slot, stage } => {
                slot.view == view && slot.slot.in_game_view() && stage.mirrors() && stage.pass() == Some(Pass::Sky)
            }
            _ => false,
        });
        if !has_sky {
            return;
        }
        let device = self.gpu.device;
        let (cube, colour, depth) = {
            let sky = self.targets.clouds(device).sky_cube(device);
            // The last numbers' way back to `render.clouds`.
            sky.poll_report(device);
            if !sky.due(cut) {
                return;
            }
            (sky.cube().clone(), sky.colour.clone(), sky.depth.clone())
        };
        let into = CubeFaces { cube: &cube, colour: &colour, depth: &depth, size: SKY_SIZE, world: false, objects: false };
        {
            // The clouds are lit by the sky they stand in, not by the
            // painted ones they stand in for.
            let _replaying = crate::clouds::replay_scope(crate::clouds::Replay::Bare);
            self.cube_faces(ops, view, camera.position, camera, &[0, 1, 2, 3, 4, 5], &into, clear, inputs);
        }
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("clouds sky") });
        let passes = self.targets.clouds(device).sky_cube(device).finish(device, &mut self.encoder);
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.stages += 1;
        self.report.render_passes += passes;
    }

    /// The clouds' paint cube ([`crate::clouds::PaintCube`]) for game view
    /// `view`, whose sky gives its painted clouds: the faces due
    /// ([`crate::clouds::PaintCube::due`]: all six when never drawn or on a
    /// `cut`, else one a frame in turn), each drawn twice from `camera`'s
    /// position with the sky's model alone, whole and without the painted
    /// clouds ([`crate::clouds::replay_scope`], [`Self::cube_faces`]), over
    /// `clear`, the clouds taken out from between the two, and the levels
    /// after them.
    pub(super) fn paint_cube(
        &mut self,
        ops: &mut [FrameOp],
        view: u8,
        camera: &RenderCamera,
        clear: [f32; 4],
        cut: bool,
        inputs: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        use crate::clouds::{PAINT_SIZE, Replay};
        let device = self.gpu.device;
        let (cube, whole, bare, depth, faces) = {
            let paint = self.targets.clouds(device).paint_cube(device);
            let faces = paint.due(cut);
            (paint.cube().clone(), paint.whole.clone(), paint.bare.clone(), paint.depth.clone(), faces)
        };
        // No cloud covers the clear: the alpha starts at none.
        let clear = [clear[0], clear[1], clear[2], 0.0];
        let mut passes = 0;
        for face in faces {
            let face = std::slice::from_ref(face);
            for (replay, colour) in [(Replay::Painted, &whole), (Replay::Clear, &bare)] {
                let into = CubeFaces { cube: &cube, colour, depth: &depth, size: PAINT_SIZE, world: false, objects: false };
                let _replaying = crate::clouds::replay_scope(replay);
                self.cube_faces(ops, view, camera.position, camera, face, &into, clear, inputs);
            }
            passes += self.targets.clouds(device).paint_cube(device).split(&mut self.encoder, face[0]);
        }
        let scope = self.open(gfx::timing::StageKey { mirrored: true, ..gfx::timing::StageKey::frame("clouds paint") });
        passes += self.targets.clouds(device).paint_cube(device).finish(&mut self.encoder, faces);
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.stages += 1;
        self.report.render_passes += passes;
    }
}

/// Where [`super::Walk::cube_faces`] draws: the cube, a face's colour and
/// depth of `size` texels a side, and whether the view's opaque world
/// draws before its sky (`world`) or the sky alone.
pub(super) struct CubeFaces<'c> {
    pub cube: &'c wgpu::Texture,
    pub colour: &'c super::Target,
    pub depth: &'c super::Target,
    pub size: u32,
    pub world: bool,
    pub objects: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{Stage, StageWork};
    use gfx::external::ExternalAttachments;

    struct Layer(Option<u8>);
    impl Stage for Layer {
        fn name(&self) -> &'static str {
            "layer"
        }
        fn layer(&self) -> Option<u8> {
            self.0
        }
        fn live_probe(&self) -> bool {
            self.0.is_none()
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(view: u8, layer: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Layer(Some(layer))) }
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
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

    fn campaign() -> FrameScene {
        FrameScene { campaign: true, ..Default::default() }
    }

    #[test]
    fn only_full_material_probes_include_objects() {
        assert!(include_objects(false, Reflections::Full));
        assert!(!include_objects(true, Reflections::Full), "a visor must not reflect itself");
        assert!(!include_objects(false, Reflections::Planar));
        assert!(!include_objects(false, Reflections::Retail));
    }

    #[test]
    fn face_culling_omits_the_owner_tiny_and_off_face_objects() {
        let main = crate::model_view::view_inputs(&camera(), [SIZE; 2], [SIZE; 2]);
        let words = face_words(&face_camera([4.0, 1.0, 2.0], 0, &camera()));
        let view = super::super::mirror::probe_inputs(&main, &words, (SIZE, SIZE));
        let face = ObjectCull::new(&view);
        OBJECTS.with_borrow_mut(|seen| seen.clear());
        assert!(!face.visible(([4.1, 1.0, 2.0], 0.5)), "encloses eye");
        assert!(!face.visible(([3.0, 1.0, 2.0], 0.1)), "behind");
        assert!(!face.visible(([6.0, 9.0, 2.0], 0.2)), "outside this face");
        assert!(!face.visible(([20.0, 1.0, 2.0], 0.01)), "sub-texel");
        assert!(!face.visible(([f32::NAN, 1.0, 2.0], 0.5)));
        assert!(face.visible(([6.0, 3.1, 2.0], 0.2)), "crosses side plane");
        for _ in 0..3 {
            assert!(face.visible(([9.0, 1.0, 2.0], 0.5)));
        }
        assert_eq!(OBJECTS.with_borrow(|seen| seen.len()), 2, "one object per sphere");
    }

    /// A Halo 2 scene's one site, if any.
    fn site(ops: &[FrameOp], cameras: &Cameras, options: RenderOptions, scene: &FrameScene) -> Option<Site> {
        let mut all = sites(ops, cameras, options, scene, None);
        assert!(all.len() <= 1, "a Halo 2 level plans one probe at most");
        all.pop()
    }

    /// A Halo 1 level's multiplayer scene.
    fn halo1() -> FrameScene {
        FrameScene { halo1: true, ..Default::default() }
    }

    fn row(reflections: Reflections) -> RenderOptions {
        RenderOptions { reflections, ..Default::default() }
    }

    /// A Halo 1 scene plans a probe for every game view at Planar and
    /// Full, in a multiplayer game, before the view's first stage of
    /// layer 8 or later (else after its last opaque stage); Retail plans
    /// none. A Halo 2 scene keeps its rule: Full, a campaign, the first
    /// view with layer 8.
    #[test]
    fn a_halo1_scene_plans_a_probe_per_view_at_planar_and_a_halo2_scene_keeps_its_rule() {
        let ops = vec![stage(0, 3), stage(0, 8), stage(1, 3), stage(1, 15), stage(2, 1), stage(2, 3)];
        let views = Cameras { eye_view: false, views: vec![(0, camera()), (1, camera()), (2, camera())], sealed: Vec::new(), fog: Vec::new(), aux: Vec::new(), counts: Default::default() };
        for reflections in [Reflections::Planar, Reflections::Full] {
            let planned: Vec<(usize, u8)> = sites(&ops, &views, row(reflections), &halo1(), None).iter().map(|s| (s.at, s.view)).collect();
            assert_eq!(planned, [(0, 0), (2, 1), (5, 2)], "{reflections:?}");
        }
        assert!(sites(&ops, &views, row(Reflections::Retail), &halo1(), None).is_empty(), "Retail");
        assert!(sites(&ops, &views, row(Reflections::Planar), &FrameScene::default(), None).is_empty(), "Halo 2 multiplayer at Planar");
        assert!(sites(&ops, &views, row(Reflections::Planar), &campaign(), None).is_empty(), "Halo 2 campaign at Planar");
        let h2: Vec<u8> = sites(&ops, &views, full(), &campaign(), None).iter().map(|s| s.view).collect();
        assert_eq!(h2, [0], "Halo 2 at Full in a campaign: the first view with layer 8");
    }

    #[test]
    fn a_material_requests_a_cube_only_when_needed_and_reuses_a_campaign_probe() {
        let material = |view| FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Layer(None)) };
        let ops = [material(0), material(0), stage(0, 8), stage(1, 3)];
        let scene = FrameScene::default();
        for reflections in [Reflections::Planar, Reflections::Full] {
            let got = sites(&ops, &cameras(), row(reflections), &scene, None);
            assert_eq!(got.len(), 1);
            assert!(got[0].family_only);
            assert_eq!((got[0].view, got[0].at), (0, 1));
        }
        assert!(sites(&ops, &cameras(), row(Reflections::Retail), &scene, None).is_empty());
        assert!(sites(&ops[2..], &cameras(), full(), &scene, None).is_empty());
        let existing = sites(&ops, &cameras(), full(), &campaign(), None);
        assert_eq!(existing.len(), 1);
        assert!(!existing[0].family_only);
    }

    #[test]
    fn a_shared_lightmap_marker_does_not_force_legacy_probes_for_a_material_family() {
        struct Material(bool);
        impl Stage for Material {
            fn name(&self) -> &'static str { "material" }
            fn material_probes_only(&self) -> bool { true }
            fn live_probe(&self) -> bool { self.0 }
            fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
                unreachable!()
            }
        }
        let material = |view, live| FrameOp::Stage {
            slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Material(live)),
        };
        let ops = [material(1, false), material(0, true), stage(1, 8)];
        let got = sites(&ops, &cameras(), full(), &halo1(), None);
        assert_eq!(got.len(), 1);
        assert!(got[0].family_only);
        assert!(sites(&ops[..1], &cameras(), full(), &halo1(), None).is_empty());
    }

    #[test]
    fn a_throttled_cube_does_not_starve_split_screen_views() {
        let mut s = Schedules::default();
        let turns: Vec<_> = (0..8).map(|frame| {
            s.frame = frame;
            assert_eq!(s.family_turn(2, 0), None);
            s.family_turn(2, 2)
        }).collect();
        assert_eq!(turns, [Some(0), None, Some(1), None, Some(0), None, Some(1), None]);
    }

    #[test]
    fn material_cubes_share_one_face_even_on_cuts_and_never_bind_partial_results() {
        let site = |view| Site { at: 0, view, centre: [0.0; 3], camera: camera(), family_only: true };
        let mut views = [site(0), site(1)];
        let mut s = Schedules::default();
        for frame in 0..12 {
            let plans = s.plan(&views, false, false, Some(frame));
            let turn = frame as usize % 2;
            assert_eq!(plans[turn].faces, [frame as u8 / 2]);
            assert!(plans[1 - turn].faces.is_empty());
            assert!(!plans[turn].ready);
            let second_eye = s.plan(&views, false, false, Some(frame));
            assert!(second_eye.iter().all(|p| p.faces.is_empty()));
        }
        let complete = s.plan(&views, false, false, None);
        assert!(complete.iter().all(|p| p.ready));
        views[1].centre[0] = JUMP + 1.0;
        let jumped = s.plan(&views, false, false, None);
        assert!(jumped[0].ready && !jumped[1].ready);
        assert_eq!(jumped[1].faces, [0]);
        let cut = s.plan(&views, false, true, None);
        assert_eq!(cut.iter().map(|p| p.faces.len()).sum::<usize>(), 1);
        assert!(cut.iter().all(|p| !p.ready));
        assert!(s.stats(&cut).iter().all(|p| !p.whole));
        s.plan(&[], false, false, None);
        let back = s.plan(&views, false, false, None);
        assert!(back.iter().all(|p| !p.ready));
    }

    /// Four views share 2 faces a frame in turn once their cubes are
    /// whole: each cube whole every twelve frames, each face once.
    #[test]
    fn four_views_share_two_faces_a_frame_in_turn() {
        let at = |view: u8| Site { at: 0, view, centre: [0.0, 0.0, 0.0], camera: camera(), family_only: false };
        let four: Vec<Site> = (0..4).map(at).collect();
        let mut s = Schedules::default();
        let first = s.plan(&four, true, false, None);
        assert!(first.iter().all(|p| p.faces == [0, 1, 2, 3, 4, 5] && !p.ready), "new cubes are drawn whole, not yet ready");
        let mut drawn = std::collections::BTreeSet::new();
        for frame in 0..12 {
            let plans = s.plan(&four, true, false, None);
            assert!(plans.iter().all(|p| p.ready));
            let faces: Vec<(u8, u8)> = plans.iter().flat_map(|p| p.faces.iter().map(move |&f| (p.view, f))).collect();
            assert_eq!(faces.len(), FACES_PER_FRAME, "frame {frame}: {faces:?}");
            for f in faces {
                assert!(drawn.insert(f), "frame {frame}: {f:?} twice");
            }
        }
        assert_eq!(drawn.len(), 24, "every face of every cube in twelve frames");
        // A view that leaves is forgotten; back, its cube is drawn whole
        // again, outside the budget the others share.
        s.plan(&four[..3], true, false, None);
        let back = s.plan(&four, true, false, None);
        assert_eq!(back[3].faces, [0, 1, 2, 3, 4, 5]);
        assert_eq!(back[..3].iter().map(|p| p.faces.len()).sum::<usize>(), FACES_PER_FRAME);
        // A Halo 2 level's one view keeps two faces a frame of its own.
        let mut h2 = Schedules::default();
        assert_eq!(h2.plan(&four[..1], false, false, None)[0].faces, [0, 1, 2, 3, 4, 5]);
        assert_eq!(h2.plan(&four[..1], false, false, None)[0].faces, [0, 1]);
    }

    /// `render.stats`' probe rows: the faces a view's cube drew, whole
    /// once all six are, and the age of its oldest face in frames; the
    /// second walk of a two-eye draw is not a frame of its own.
    #[test]
    fn the_stats_count_each_views_faces_and_their_age() {
        let site = Site { at: 0, view: 0, centre: [1.0, 2.0, 3.0], camera: camera(), family_only: false };
        let mut s = Schedules::default();
        let p = s.plan(std::slice::from_ref(&site), true, false, None);
        let st = &s.stats(&p)[0];
        assert_eq!((st.view, st.centre, st.faces_drawn, st.whole, st.age_frames, st.objects), (0, [1.0, 2.0, 3.0], 6, true, 0, 0));
        let ages: Vec<(u64, u64)> = (0..3)
            .map(|_| {
                let p = s.plan(std::slice::from_ref(&site), true, false, None);
                let st = &s.stats(&p)[0];
                (st.faces_drawn, st.age_frames)
            })
            .collect();
        assert_eq!(ages, [(8, 1), (10, 2), (12, 2)], "two faces a frame; the oldest is at most three frames old");
        let first = s.plan(std::slice::from_ref(&site), true, false, Some(7));
        let second = s.plan(std::slice::from_ref(&site), true, false, Some(7));
        assert!(second[0].faces.is_empty());
        assert_eq!(s.stats(&second), s.stats(&first), "the second eye's walk draws nothing and is no frame");
        s.drop_view(0);
        assert_eq!((s.stats(&second)[0].faces_drawn, s.stats(&second)[0].whole), (0, false), "a dropped cube counts again");
    }

    /// The cross is upright in world terms: west, north, east and south
    /// across the middle, up above north, down below it, each cell the face
    /// the GPU reads along its directions (z turned), world up at the top.
    #[test]
    fn the_cross_lays_the_faces_out_upright() {
        const N: u32 = 4;
        // Face `f`'s texel at row `y`: red the face, green the row.
        let faces: [Vec<u8>; 6] = std::array::from_fn(|f| (0..N * N).flat_map(|i| [f as u8 * 40, (i / N) as u8, 0, 255]).collect());
        let (w, h, rgba) = cross(&faces, N);
        assert_eq!((w, h, rgba.len()), (4 * N, 3 * N, (16 * N * N * 3) as usize));
        let at = |x: u32, y: u32| -> [u8; 4] { rgba[((y * w + x) * 4) as usize..][..4].try_into().unwrap() };
        let centre = |col: u32, row: u32| at(col * N + N / 2, row * N + N / 2)[0] / 40;
        // World +z is cube -z (5), -z is +z (4); +x 0, -x 1, +y 2, -y 3.
        assert_eq!([centre(1, 0), centre(0, 1), centre(1, 1), centre(2, 1), centre(3, 1), centre(1, 2)], [5, 1, 2, 0, 3, 4]);
        // North's top row is its face's first (the face is drawn with
        // world up at its top); down's bottom row, south, is its last.
        assert_eq!(at(N + 1, N)[1], 0);
        assert_eq!(at(N + 1, 3 * N - 1)[1] as u32, N - 1);
        assert_eq!(at(0, 0), [0; 4], "the empty cells are clear");
    }

    /// The two eyes of one draw plan one cube on a Halo 1 level: the
    /// site's centre is the eyes' midpoint whichever eye's camera the walk
    /// holds, and the second walk of the draw takes the first's centre
    /// with no faces; the next draw plans faces again. A Halo 2 level's
    /// eyes keep a schedule each.
    #[test]
    fn two_eyes_plan_one_cube() {
        let eye = |x: f32| RenderCamera { position: [1.0 + x, 2.0, 3.0], ..camera() };
        let eyes = [eye(-0.25), eye(0.25)];
        let table = |c: RenderCamera| Cameras { eye_view: true, views: vec![(0, c)], sealed: Vec::new(), fog: Vec::new(), aux: Vec::new(), counts: Default::default() };
        let ops = vec![stage(0, 7), stage(0, 8)];
        let left = sites(&ops, &table(eyes[0]), row(Reflections::Planar), &halo1(), Some(&eyes));
        let right = sites(&ops, &table(eyes[1]), row(Reflections::Planar), &halo1(), Some(&eyes));
        assert_eq!(left[0].centre, camera().position, "the eyes' midpoint");
        assert_eq!(left[0].centre, right[0].centre);
        let mut s = Schedules::default();
        let first = s.plan(&left, true, false, Some(7));
        assert_eq!(first[0].faces, [0, 1, 2, 3, 4, 5]);
        let second = s.plan(&right, true, false, Some(7));
        assert_eq!((second.len(), second[0].faces.len(), second[0].centre), (1, 0, first[0].centre), "the second eye reads the first's cube");
        assert_eq!(s.plan(&left, true, false, Some(8))[0].faces, [0, 1], "the next draw");
        let mut h2 = Schedules::default();
        h2.plan(&left, false, false, Some(7));
        assert_eq!(h2.plan(&right, false, false, Some(7))[0].faces, [0, 1], "Halo 2: no sharing");
    }
    /// Full in a campaign: the probe goes before the first game view's
    /// first layer-8 stage, from the camera with no subject.
    #[test]
    fn the_probe_is_drawn_before_the_first_views_layer_8() {
        let ops = vec![stage(0, 7), stage(0, 8), stage(1, 7), stage(1, 8)];
        let s = site(&ops, &cameras(), full(), &campaign()).expect("a site");
        assert_eq!((s.at, s.view, s.centre), (0, 0, camera().position));
        assert!(site(&[stage(0, 8)], &cameras(), full(), &campaign()).is_none(), "no op before it");
        assert!(site(&[stage(0, 7)], &cameras(), full(), &campaign()).is_none(), "no layer 8");
    }

    #[test]
    fn generated_sea_requests_one_complete_cube_only_at_full() {
        struct Ocean;
        impl Stage for Ocean {
            fn name(&self) -> &'static str { "ocean" }
            fn water_probe(&self) -> bool { true }
            fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
                unimplemented!("test: record")
            }
        }
        let sea = |view| FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view }, stage: Box::new(Ocean) };
        let mixed = [stage(0, 7), stage(1, 7), sea(1)];
        assert!(coastal_world(&mixed, 1, true));
        assert!(!coastal_world(&mixed, 0, true));
        assert!(!coastal_world(&mixed, 1, false));
        let scene = FrameScene::default();
        let ops = [stage(0, 7), stage(0, 8), stage(1, 7), stage(1, 8), sea(1), sea(0)];
        let s = site(&ops, &cameras(), full(), &scene).unwrap();
        assert_eq!((s.at, s.view, s.centre, s.family_only), (2, 1, camera().position, false));
        assert_eq!(site(&[stage(0, 7), sea(0)], &cameras(), full(), &scene).unwrap().at, 0);
        for reflections in [Reflections::Retail, Reflections::Planar] {
            assert!(site(&ops, &cameras(), RenderOptions { reflections, ..Default::default() }, &scene).is_none());
        }
    }

    /// Ordinary multiplayer views and rows below Full plan no probe.
    #[test]
    fn multiplayer_and_rows_below_full_plan_no_probe() {
        let ops = vec![stage(0, 7), stage(0, 8)];
        assert!(site(&ops, &cameras(), full(), &FrameScene::default()).is_none(), "multiplayer");
        for reflections in [Reflections::Retail, Reflections::Planar] {
            assert!(site(&ops, &cameras(), RenderOptions { reflections, ..Default::default() }, &campaign()).is_none());
        }
    }

    /// A new probe draws all six faces, then two a frame in turn, the
    /// whole cube every three frames; a cut, a jump of the point or a
    /// forgotten probe draws all six again; a small move does not.
    #[test]
    fn the_schedule_draws_the_cube_whole_then_two_faces_a_frame() {
        let mut s = Schedule::default();
        let p = [0.0, 0.0, 0.0];
        assert_eq!(s.faces(p, false), [0, 1, 2, 3, 4, 5], "a new probe");
        assert_eq!(s.faces(p, false), [0, 1]);
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [2, 3], "a small move");
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [4, 5]);
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [0, 1], "the cube whole every three frames");
        assert_eq!(s.faces([0.5, 0.0, 0.0], true), [0, 1, 2, 3, 4, 5], "a cut");
        assert_eq!(s.faces([0.5, 0.0, 0.0], false), [0, 1]);
        assert_eq!(s.faces([0.5, JUMP + 1.0, 0.0], false), [0, 1, 2, 3, 4, 5], "a jump");
        s.forget();
        assert_eq!(s.faces([0.5, JUMP + 1.0, 0.0], false), [0, 1, 2, 3, 4, 5], "forgotten");
        assert_eq!(FACES_PER_FRAME * 3, 6);
        assert_eq!(LEVELS, 8);
    }

    /// Each face's camera puts the world along the cube's direction of a
    /// texel, z turned, at that texel: the cube's face selection and its
    /// `s`, `t` (the WebGPU and Vulkan table), `sc` right and `tc` down.
    #[test]
    fn a_faces_texel_holds_the_world_along_its_direction_z_turned() {
        let centre = [5.0, -3.0, 2.0];
        // The cube's direction of face `f` at `sc`, `tc` in [-1, 1].
        let direction = |f: u8, sc: f32, tc: f32| -> [f32; 3] {
            match f {
                0 => [1.0, -tc, -sc],
                1 => [-1.0, -tc, sc],
                2 => [sc, 1.0, tc],
                3 => [sc, -1.0, -tc],
                4 => [sc, -tc, 1.0],
                _ => [-sc, -tc, -1.0],
            }
        };
        for f in 0..6u8 {
            let c = face_camera(centre, f, &camera());
            let vp = c.view_projection();
            for (sc, tc) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5), (-0.7, 0.3), (0.9, -0.9)] {
                let d = shaders::psh::ssr::probe_direction(direction(f, sc, tc));
                let p = [centre[0] + 10.0 * d[0], centre[1] + 10.0 * d[1], centre[2] + 10.0 * d[2], 1.0];
                let clip = frame_scene::transform(&vp, p);
                assert!(clip[3] > 0.0, "face {f}: ahead");
                let ndc = [clip[0] / clip[3], clip[1] / clip[3]];
                // u = (sc + 1) / 2 across, v = (tc + 1) / 2 down.
                assert!((ndc[0] - sc).abs() < 1e-4 && (ndc[1] + tc).abs() < 1e-4, "face {f} ({sc}, {tc}): {ndc:?}");
            }
            // An ordinary camera: its basis is right-handed, so its draws
            // keep their winding.
            let words = face_words(&c);
            let row = |r: usize| -> [f32; 3] { std::array::from_fn(|i| f32::from_bits(words[4 * r + i])) };
            let (a, b, k) = (row(4), row(5), row(6));
            let det = a[0] * (b[1] * k[2] - b[2] * k[1]) - a[1] * (b[0] * k[2] - b[2] * k[0]) + a[2] * (b[0] * k[1] - b[1] * k[0]);
            assert!(det > 0.0, "face {f}: {det}");
        }
    }

    /// The subject is the nearest character-sized object close ahead of
    /// the camera, its head above its centre; a wall-sized one, one
    /// behind, one off to the side, one far ahead, or the camera's own
    /// body (the camera inside its sphere) is none.
    #[test]
    fn the_subject_is_the_nearest_character_close_ahead() {
        use frame_scene::{Instance, InstanceKey, SceneBuilder, SceneId, Stamp, ViewKey};
        let c = camera();
        let instance = |centre: [f32; 3], r: f32| Instance {
            key: InstanceKey(1),
            definition: 0,
            model: 0,
            nodes: 0..0,
            sphere: (centre, r),
            lighting: None,
            defaults: None,
            parts: 0..0,
            teleported: false,
        };
        let scene = |instances: Vec<Instance>| {
            let mut b = SceneBuilder::default();
            b.begin(SceneId::default());
            b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, c).unwrap();
            let mut s = (*b.seal(Stamp::default()).expect("a scene")).clone();
            s.views[0].instances = 0..instances.len() as u32;
            s.instances = instances;
            s.campaign = true;
            s
        };
        let near = instance([2.5, 2.0, 3.0], 0.4);
        let farther = instance([2.9, 2.1, 3.0], 0.4);
        let s = scene(vec![farther, near]);
        let head = subject(&s, 0, &c).expect("a subject");
        assert!((head[0] - 2.5).abs() < 1e-6 && (head[2] - (3.0 + HEAD_RISE * 0.4)).abs() < 1e-6, "{head:?}");
        for (what, i) in [
            ("a wall", instance([2.5, 2.0, 3.0], 5.0)),
            ("behind", instance([-0.5, 2.0, 3.0], 0.4)),
            ("to the side", instance([2.0, 3.5, 3.0], 0.4)),
            ("far ahead", instance([9.0, 2.0, 3.0], 0.4)),
            ("its own body", instance([1.1, 2.0, 2.8], 0.4)),
        ] {
            assert_eq!(subject(&scene(vec![i]), 0, &c), None, "{what}");
        }
        assert_eq!(subject(&s, 1, &c), None, "another view");
        let ops = vec![stage(0, 7), stage(0, 8)];
        assert_eq!(site(&ops, &cameras(), full(), &s).map(|s| s.centre), Some(head), "the probe at the head");
    }
}
