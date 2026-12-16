//! Immersive eye cameras (docs/extensions/game/vr-head-look.md,
//! "Immersive cameras"): with a headset pose latched, each eye is the
//! retail aim camera times the tracked eye, drawn through the headset's
//! own off-centre lens on a target of the headset's own size.
//!
//! - **The pose.** [`ImmersivePose`] is the headset's head and both eyes
//!   in LOCAL space, origin recentred, OpenXR axes (+Y up, -Z forward),
//!   metres. [`set_pose`] stores the newest; [`latch`] copies it once per
//!   present, so both eyes and the frame's visibility see one pose.
//! - **The eye.** [`eye_camera`]: the base camera's right/up/back axes
//!   take the XR x/y/z, the position is the base's plus the tracked
//!   position over [`WORLD_UNIT_M`], and the orientation is the tracked
//!   quaternion's axes in that basis, so roll and lean are kept. The lens
//!   is [`lens`]: `projection_xy` from the four field-of-view tangents,
//!   the retail near and far and W-depth untouched.
//! - **The base.** The retail aim camera, except while the director is a
//!   vehicle chase camera ([`set_chase`]): the eyes then stand at the
//!   chase camera's position with its heading only, levelled
//!   ([`chase_base`]). Turning the head swings that chase camera round
//!   like the right stick (the game side turns the aim), so the view is
//!   the chase camera's plus the head's.
//! - **The size.** [`eye_scale`] makes the eye targets the headset's
//!   per-eye extent ([`set_sample`], 2064x2208 until it says), not the window's.
//! - **The HUD.** [`hud_plane`]: the retail HUD art on a head-locked plane
//!   `hud_distance_m` ahead, each eye projecting it through its own lens
//!   and pose; [`reticle_ndc`]: the reticle at the world point the shot
//!   lands, assist included ([`AimPoint`], [`set_aim_point`]); [`scope`]: the zoomed lens
//!   inside the scope ring only. [`HudPlacement`] is what the overlay
//!   stage reads for the eye being walked ([`hud_placement`]).
//! - **The gather.** [`cover`] is one camera whose frustum holds both
//!   eyes' frusta, for the portal flood.

use std::sync::Mutex;

use frame_scene::RenderCamera;
#[cfg(feature = "gpu")]
use gfx::renderer::RenderScale;

/// Metres in a world unit (10 ft) at scale 1; the scale in force is
/// `frame_types::world_scale`.
pub const WORLD_UNIT_M: f32 = frame_types::world_scale::BASE_UNIT_M;

/// The HUD plane in force (`vr_tuning`, set by `content/vr`; the
/// defaults are the values this file held as constants).
fn hud_t() -> vr_tuning::Hud {
    vr_tuning::get().hud
}

/// The scope look in force (`vr_tuning`).
fn scope_t() -> vr_tuning::Scope {
    vr_tuning::get().scope
}

/// The unzoomed vertical field of view the zoom level is read against:
/// retail's 70 degrees horizontal on the 4:3 view.
pub fn zoom_reference_fov() -> f32 {
    2.0 * (35f32.to_radians().tan() * 0.75).atan()
}

/// The label for a zoom magnification: "2x", "8x", or one decimal ("2.5x")
/// when it is not a whole number to the tenth.
pub fn zoom_label(zoom: f32) -> String {
    let tenths = (zoom * 10.0).round() as i64;
    if tenths % 10 == 0 { format!("{}x", tenths / 10) } else { format!("{}.{}x", tenths / 10, tenths % 10) }
}

/// The default per-eye extent in pixels: a Quest 3's recommended one
/// (`frame_types::vr_resolution::RECOMMENDED_EYE`), until a headset says its own.
pub const DEFAULT_EXTENT: (u32, u32) = (
    frame_types::vr_resolution::RECOMMENDED_EYE[0],
    frame_types::vr_resolution::RECOMMENDED_EYE[1],
);

/// One tracked pose: an OpenXR quaternion `[x, y, z, w]` and metres.
pub type Placed = ([f32; 4], [f32; 3]);

/// One eye: orientation, position in metres, and the field of view as
/// the four OpenXR angles in radians `[left, right, up, down]` (left and
/// down are negative for a symmetric view).
pub type EyePose = ([f32; 4], [f32; 3], [f32; 4]);

/// Smooth the authored path independently of headset motion and present rate.
#[derive(Default)]
pub(crate) struct MenuCamera(Option<MenuCameraSample>);

struct MenuCameraSample {
    at: timeline::host_clock::Instant,
    map_epoch: u64,
    target: RenderCamera,
    drawn: RenderCamera,
}

impl MenuCamera {
    pub(crate) fn sample(
        &mut self,
        target: Option<(timeline::host_clock::Instant, RenderCamera)>,
        map_epoch: u64,
        cut: bool,
    ) -> Option<RenderCamera> {
        let previous = self.0.take();
        let (at, target) = target?;
        let drawn = previous
            .filter(|last| {
                !cut && last.map_epoch == map_epoch
                    && !frame_scene::blend::camera_jumped(&last.target, &target)
            })
            .and_then(|last| {
                let elapsed = at.saturating_duration_since(last.at).as_secs_f32();
                // A 50 ms time constant also smooths the 30 Hz stream,
                // where the display planner draws only the newest scene.
                let weight = -(-elapsed / 0.050).exp_m1();
                frame_scene::blend::blend_camera(&last.drawn, &target, weight)
            })
            .unwrap_or(target);
        self.0 = Some(MenuCameraSample { at, map_epoch, target, drawn });
        Some(drawn)
    }
}

/// A stereo pose. Its position and orientation use the coordinate space
/// of the field that carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImmersivePose {
    pub epoch: u32,
    pub id: u64,
    pub time: i64,
    pub head: Placed,
    pub eyes: [EyePose; 2],
}

/// One published headset sample. The eye projections agree across spaces.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub draw_pose: ImmersivePose,
    pub local_pose: ImmersivePose,
    /// The eye targets' size, each eye drawn.
    pub extent: (u32, u32),
    /// The stream's eye, the size each eye is encoded at; smaller than
    /// `extent` when the stream is foveated ([`stream_warp`]). Zero is
    /// `extent`.
    pub encoded: (u32, u32),
    pub generation: u32,
    pub overscan_degrees: f32,
    pub received_at: timeline::host_clock::Instant,
    /// Inset foveation's centre views ([`InsetViews`]); `None` draws each
    /// eye once.
    pub inset: Option<InsetViews>,
}

/// Inset foveation (docs/extensions/game/vr-head-look.md, "Inset
/// foveation"): each eye is drawn a second time from the same pose through
/// `fovs[eye]` (OpenXR angles, radians: left, right, up, down), a
/// sub-window of the eye's own field, on targets of `extent` pixels. The
/// stream packs the two beside the eyes (`gfx::foveation::Warp`) and the
/// headset lays each over its eye's centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsetViews {
    pub fovs: [[f32; 4]; 2],
    pub extent: (u32, u32),
}

/// Source UV rectangle `[left, top, width, height]` for the inset the
/// viewer lays over a finished eye. Match `record_eye_inset` in `record.c`,
/// including its top-down V and the eye's asymmetric projection.
#[cfg(any(feature = "gpu", test))]
pub(crate) fn panel_inset_rect(eye: [f32; 4], inset: [f32; 4]) -> [f32; 4] {
    let [l, r, u, d] = eye.map(f32::tan);
    let [il, ir, iu, id] = inset.map(f32::tan);
    let rect = [(il - l) / (r - l), (u - iu) / (u - d), (ir - il) / (r - l), (iu - id) / (u - d)];
    if rect.iter().all(|v| v.is_finite()) && rect[2] > 0.0 && rect[3] > 0.0 {
        rect
    } else {
        [0.0, 0.0, 1.0, 1.0]
    }
}

impl ImmersivePose {
    /// This pose with each eye's field of view replaced by `fovs[eye]`:
    /// the same eyes looking through another window (an inset).
    pub fn with_eye_fovs(&self, fovs: [[f32; 4]; 2]) -> Self {
        let mut out = *self;
        for (eye, fov) in out.eyes.iter_mut().zip(fovs) {
            eye.2 = fov;
        }
        out
    }
}

/// The sample and mode used for one draw and its asynchronous readback.
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub sample: Sample,
    pub at: timeline::host_clock::Instant,
    pub cinematic: bool,
    /// The immersive main menu, with the tracked eyes on its retail camera.
    pub main_menu: bool,
    /// The foveation the readback's NV12 was warped with (set by the
    /// renderer for an NV12 answer; `None` for RGBA rows, drawn size).
    #[cfg(feature = "gpu")]
    pub warped: Option<gfx::foveation::Foveation>,
    /// The stream's layout for this draw's read (set by the renderer as it
    /// reads): the drawn atlas ([`gfx::foveation::Warp::src_size`]) and
    /// the encoded frame it is warped to, insets included.
    #[cfg(feature = "gpu")]
    pub layout: Option<gfx::foveation::Warp>,
}

struct State {
    sample: Option<Sample>,
    /// The cinematic state the last draw latched.
    drawn_cinematic: bool,
    /// Whether that draw rode the main-menu director.
    drawn_main_menu: bool,
    chase: bool,
    /// The retail main-menu mode is active.
    menu: bool,
    /// A pre-rendered movie covers the scene, including the menu director.
    movie: bool,
    /// A cinematic is playing (retail's cinematic byte, held by `theatre`).
    cinematic: bool,
    theatre: Theatre,
    /// The player's weapon is zoomed (the unit's retail zoom level is 0 or more).
    zoomed: bool,
    /// The player's HUD text colour ([`set_hud_colour`]).
    hud_colour: Option<[f32; 3]>,
    /// Each eye's scope in the walk in progress ([`set_scopes`]).
    scopes: [Option<Scope>; 2],
    extent: (u32, u32),
    encoded: (u32, u32),
    /// Where the shot will land ([`set_aim_point`]).
    aim: Option<AimPoint>,
    /// Where the left weapon's shot will land when dual wielding ([`set_aim_point_left`]).
    aim_left: Option<AimPoint>,
    /// The eye being walked and both eyes' HUD placements.
    eye: Option<usize>,
    hud: [Option<HudPlacement>; 2],
    /// The layers the walk in progress draws apart ([`set_layered`]).
    layered: Layered,
    /// The layers the newest draw used, for its readback ([`last_layered`]).
    drawn_layered: Layered,
    /// Hand aim's rig heading ([`set_rig`]): radians, +yaw turns left.
    rig: Option<f32>,
    /// The retail camera's position the newest [`base_camera`] was given.
    retail_position: Option<[f32; 3]>,
    /// What the newest immersive walk drew ([`note_drawn`]).
    drawn_rig: Option<DrawnRig>,
    /// The camera the walk in progress draws with ([`set_walk_camera`]).
    walk_camera: Option<RenderCamera>,
    /// Both eyes of the two-eye draw in progress ([`begin_eye_draw`]).
    walk_eyes: Option<WalkEyes>,
    /// The walk in progress is an inset's ([`set_inset_walk`]).
    inset_walk: bool,
    /// The midpoint of the latest headset gather's eyes ([`set_gather_origin`]).
    gather_origin: Option<[f32; 3]>,
    /// Two-eye draws begun, the [`WalkEyes::draw`] of the newest.
    eye_draws: u64,
    /// How fast the head turns ([`HeadSpeed`]).
    head_speed: HeadSpeed,
    /// The pickup the retail action chose ([`set_pickup`]).
    pickup: Option<PickupCue>,
    /// What the newest walk did with it ([`place_pickup`]).
    pickup_drawn: PickupDrawn,
}

/// The pickup the retail interaction chose, the one its prompt names
/// (docs/extensions/game/vr-head-look.md, "The pickup cue").
#[derive(Clone, Debug, PartialEq)]
pub struct PickupCue {
    /// The object's datum handle.
    pub object: u32,
    /// The interaction record's kind (1 or 7, the weapon actions).
    pub kind: u16,
    /// Where the object stands, world units.
    pub world: [f32; 3],
    /// A cast from the unit's eye to it hits something nearer.
    pub occluded: bool,
    /// The prompt's text as retail wrote it.
    pub prompt: String,
    /// `Take X` or `Swap Y for X` while a hand is near: drawn under the
    /// bracket, and the prompt line is not drawn beside it. `None`: the
    /// prompt is the label.
    pub label: Option<String>,
}

/// What hides the bracket besides an occluded item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CueFacts {
    /// A UI screen draws (the pause menu, a dialog, a movie).
    pub ui: bool,
    /// A fade draws.
    pub fade: bool,
    /// A scope zooms an eye, or the weapon is zoomed.
    pub zoom: bool,
}

/// What the newest walk did with the cue: why it drew none (`ui`, `fade`,
/// `zoom`, `occluded`, `behind` the eyes) and where each eye stood it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickupDrawn {
    pub hidden: Option<&'static str>,
    pub ndc: [Option<[f32; 2]>; 2],
}

impl PickupDrawn {
    pub const NONE: PickupDrawn = PickupDrawn { hidden: None, ndc: [None; 2] };
}

/// Why the cue is not drawn, in the order the rules apply: a UI screen, a
/// fade, a zoom, then an occluded item. `None`: it is drawn.
pub fn cue_hidden(cue: &PickupCue, facts: CueFacts) -> Option<&'static str> {
    if facts.ui {
        Some("ui")
    } else if facts.fade {
        Some("fade")
    } else if facts.zoom {
        Some("zoom")
    } else if cue.occluded {
        Some("occluded")
    } else {
        None
    }
}

/// How far outside the eye's view (clip units) the bracket still stands.
const CUE_INNER: f32 = 1.0;

/// Sets the pickup the retail action chose, or `None` for none.
pub fn set_pickup(cue: Option<PickupCue>) {
    lock().pickup = cue.filter(|c| c.world.iter().all(|v| v.is_finite()));
}

/// The pickup the sim last set.
pub fn pickup() -> Option<PickupCue> {
    lock().pickup.clone()
}

/// What the newest walk did with the cue.
pub fn pickup_drawn() -> PickupDrawn {
    lock().pickup_drawn
}

/// Where `world` lands in `eye`'s clip space; `None` behind the eye or past
/// [`CUE_INNER`].
pub fn pickup_ndc(eye: &RenderCamera, world: [f32; 3]) -> Option<[f32; 2]> {
    direction_ndc(eye, world, [0.0; 3], 0.0).filter(|n| n.iter().all(|v| v.abs() <= CUE_INNER))
}

/// Stands the bracket in each eye's placement for the walk now starting:
/// each eye projects the one world point through its own pose, so the two
/// brackets part by the item's disparity. `facts` and an occluded item hide
/// it ([`cue_hidden`]).
pub fn place_pickup(eyes: &[RenderCamera; 2], facts: CueFacts) {
    place_pickup_with(eyes, facts, true);
}

/// [`place_pickup`] for an inset walk: the placements only, the drawn
/// report kept the eyes'.
pub fn place_pickup_inset(eyes: &[RenderCamera; 2], facts: CueFacts) {
    place_pickup_with(eyes, facts, false);
}

fn place_pickup_with(eyes: &[RenderCamera; 2], facts: CueFacts, report: bool) {
    let mut s = lock();
    let cue = s.pickup.clone();
    let hidden = cue.as_ref().and_then(|c| cue_hidden(c, facts));
    let ndc: [Option<[f32; 2]>; 2] = std::array::from_fn(|i| match (&cue, hidden) {
        (Some(c), None) => pickup_ndc(&eyes[i], c.world),
        _ => None,
    });
    let hidden = hidden.or_else(|| (cue.is_some() && ndc.iter().all(Option::is_none)).then_some("behind"));
    for (placement, at) in s.hud.iter_mut().zip(ndc) {
        if let Some(p) = placement {
            p.pickup = at;
        }
    }
    if report {
        s.pickup_drawn = PickupDrawn { hidden, ndc };
    }
}

/// The two eyes one stereo or immersive draw walks, for the decisions
/// planned once per draw and shared by its walks (both eyes and a scope's
/// ring): the sun tiles' sizes, the Dynamic cascades
/// (docs/engine/native-render/lighting/vibey-lighting.md, "VR: two eyes").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkEyes {
    pub eyes: [RenderCamera; 2],
    /// Which draw: a new number for every [`begin_eye_draw`], so a plan
    /// keyed by it is shared by that draw's walks and no other.
    pub draw: u64,
    /// One camera whose frustum holds both eyes' ([`cover`]), made once
    /// per draw: the fit for the cascades ([`walk_cover_or`]).
    pub cover: RenderCamera,
    /// In an immersive draw, the [`cover`] widened by `margin`
    /// ([`cull_cover`]): every frustum test of the draw's walks
    /// ([`cull_camera_or`], [`cull_camera_for`]). `None` in a stereo draw,
    /// which culls by the planned camera.
    pub cull: Option<RenderCamera>,
    /// The reprojection margin the cull cover was widened by, radians
    /// ([`current_margin`] when the draw began).
    pub margin: f32,
}

/// What an immersive walk drew from: the retail camera, the base the eyes
/// stand on, the camera aim marks are seen along, both eyes, the aim point
/// and where it landed in each eye. For `vr.rig`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnRig {
    pub retail: RenderCamera,
    pub base: RenderCamera,
    pub sight: RenderCamera,
    pub eyes: [RenderCamera; 2],
    pub aim: AimPoint,
    /// The aim point came from the sim (not the stub on the camera's ray).
    pub aim_from_sim: bool,
    pub reticle: [Option<[f32; 2]>; 2],
}

/// Records what the walk in progress drew from.
pub fn note_drawn(rig: DrawnRig) {
    lock().drawn_rig = Some(rig);
}

/// What the newest immersive walk drew from; `None` before one.
pub fn drawn_rig() -> Option<DrawnRig> {
    lock().drawn_rig
}

/// Whether the sim has given an aim point ([`set_aim_point`]).
pub fn has_aim_point() -> bool {
    lock().aim.is_some()
}

static STATE: Mutex<State> =
    Mutex::new(State { sample: None, drawn_cinematic: false, drawn_main_menu: false, chase: false, menu: false, movie: false, cinematic: false, theatre: Theatre::OFF, zoomed: false, hud_colour: None, scopes: [None; 2], extent: DEFAULT_EXTENT, encoded: DEFAULT_EXTENT, aim: None, aim_left: None, eye: None, hud: [None; 2], layered: Layered::NONE, drawn_layered: Layered::NONE, rig: None, retail_position: None, drawn_rig: None, walk_camera: None, walk_eyes: None, inset_walk: false, gather_origin: None, eye_draws: 0, head_speed: HeadSpeed::NONE, pickup: None, pickup_drawn: PickupDrawn::NONE });

/// Which parts of an immersive frame are drawn on layers of their own
/// instead of into the eyes (docs/extensions/game/vr-head-look.md, "HUD in
/// the headset"). The frame's render record carries the same flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layered {
    /// The HUD's panels go to the mono HUD target ([`crate::hud_layer`]);
    /// the eyes keep the reticle and the tracked markers.
    pub hud: bool,
    /// The first person has its own targets (not built yet).
    pub fp: bool,
}

impl Layered {
    /// Nothing on a layer: the one picture per eye.
    pub const NONE: Layered = Layered { hud: false, fp: false };
}

/// What a frame holds that keeps it from being layered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerFacts {
    /// The frame has a game view (a movie or a menu without a scene has none).
    pub game_view: bool,
    /// A fade draws (retail draws the fade over the HUD).
    pub fade: bool,
    /// A UI screen draws (the pause menu, a dialog, a movie).
    pub ui: bool,
    /// An eye is zoomed through a scope's ring.
    pub scope: bool,
}

/// The layers a frame is drawn with: the HUD is its own layer unless a
/// fade, a UI screen or a scope draws, or there is no game view; in those
/// frames the HUD draws into the eyes as it did before the layer.
pub fn layers_for(facts: LayerFacts) -> Layered {
    Layered { hud: facts.game_view && !facts.fade && !facts.ui && !facts.scope, fp: false }
}

/// Sets the layers the walk now starting draws, and notes them as the
/// newest draw's ([`last_layered`]); [`Layered::NONE`] for a draw with
/// none.
pub fn set_layered(layered: Layered) {
    let mut s = lock();
    s.layered = layered;
    s.drawn_layered = layered;
}

/// The walk ended: nothing is layered until the next [`set_layered`].
pub fn end_layered() {
    lock().layered = Layered::NONE;
}

/// The layers of the walk in progress.
pub fn layered() -> Layered {
    lock().layered
}

/// The layers the newest draw used: what its readback holds.
pub fn last_layered() -> Layered {
    lock().drawn_layered
}

/// Whether the overlay stage now recording draws the HUD layer: a layered
/// walk, on the first eye only (the layer is mono), and not its inset's.
pub fn hud_layer_eye() -> bool {
    let s = lock();
    s.layered.hud && s.eye == Some(0) && !s.inset_walk
}

/// Marks the walks that follow as the insets' (inset foveation): they
/// leave the HUD layer to the eye's own walk.
pub fn set_inset_walk(inset: bool) {
    lock().inset_walk = inset;
}

/// Narrows the two-eye draw's cull to `insets` (the inset walks): the
/// cover of the two, widened by the draw's margin. The draw's plans
/// (keyed by its number) stay the eyes'.
pub fn narrow_eye_cull(insets: &[RenderCamera; 2]) {
    let mut s = lock();
    if let Some(w) = s.walk_eyes.as_mut()
        && w.cull.is_some()
    {
        w.cull = Some(crate::camera::margin_camera_clamped(cover(insets), w.margin));
    }
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Publishes the newest complete sample. A producer that omits its extent
/// keeps the last valid size. A missing sample ends the immersive draw.
pub fn set_sample(sample: Option<Sample>) {
    let mut state = lock();
    match sample {
        Some(s) => {
            // A recenter changes LOCAL's origin. Exclude that jump from
            // angular velocity and the corresponding visibility margin.
            if state.sample.is_some_and(|last| last.draw_pose.epoch != s.draw_pose.epoch) {
                state.head_speed = HeadSpeed::NONE;
            }
            state.head_speed.note(s.received_at, s.draw_pose.head.0);
        }
        None => state.head_speed = HeadSpeed::NONE,
    }
    state.sample = sample.map(|mut sample| {
        if sample.extent.0 > 0 && sample.extent.1 > 0 {
            state.extent = sample.extent;
            state.encoded = if sample.encoded.0 > 0 && sample.encoded.1 > 0 { sample.encoded } else { sample.extent };
        }
        sample.extent = state.extent;
        sample.encoded = state.encoded;
        sample
    });
    if sample.is_none() {
        state.movie = false;
        state.clear_gameplay_overlays();
        state.eye = None;
    }
}

pub fn sample_projection() -> Option<(u32, f32)> {
    lock().sample.map(|sample| (sample.generation, sample.overscan_degrees))
}

/// The recentred pose for the scene step.
pub fn latch() -> Option<ImmersivePose> {
    lock().sample.map(|sample| sample.draw_pose)
}

/// What a draw shows, from the game's state: `(flat, main_menu)`. Flat is
/// the stereo pair on the headset's flat screen (a menu's panel, a cutscene's
/// theatre screen, loading): both eyes ride the retail camera with the IPD
/// only, and no head-placed HUD, reticle, marker, scope or pickup bracket is
/// added. `main_menu` is the immersive main menu (the tracked eyes on the
/// director, `menu.panel` off). The retail menu runs its director with the
/// cinematic bit set, so a menu is flat through `menu` and the byte is
/// not read for it. `cinematic` is the held byte ([`note_cinematic`]).
pub fn presentation(cinematic: bool, menu: bool, menu_up: bool, main_menu_scene: bool, panel: bool) -> (bool, bool) {
    let main_menu = main_menu_scene && !panel;
    // The live menu flag can already be clear when the last sealed
    // menu scene reaches the display thread. Keep that frame on its panel.
    (!main_menu && (main_menu_scene || cinematic || menu || menu_up), main_menu)
}

/// Copy one sample, extent and draw mode for both eyes and their readback.
pub(crate) fn latch_for_draw(menu_up: bool, main_menu_scene: bool) -> Option<Drawn> {
    let mut state = lock();
    // The main menu is a panel like Pause unless the tuning turns that off
    // (`vr_tuning::Menu::panel`).
    let (cinematic, main_menu) = if state.movie {
        (true, false)
    } else {
        presentation(
            state.cinematic,
            state.menu,
            menu_up,
            main_menu_scene && state.sample.is_some(),
            vr_tuning::get().menu.panel,
        )
    };
    state.drawn_cinematic = cinematic;
    state.drawn_main_menu = main_menu;
    state.sample.map(|sample| Drawn {
        sample,
        at: timeline::host_clock::Instant::now(),
        cinematic,
        main_menu,
        #[cfg(feature = "gpu")]
        warped: None,
        #[cfg(feature = "gpu")]
        layout: None,
    })
}

/// The late latch (docs/extensions/game/vr-head-look.md, "Latency"): the
/// draw [`latch_for_draw`] began with, given the newest sample just before
/// its eye passes are recorded. The draw's mode (cinematic, main menu) stays
/// the first latch's; the render record and the timewarp read the pose the
/// eyes were drawn from, which is the one returned.
#[cfg(feature = "gpu")]
pub(crate) fn relatch(drawn: Drawn) -> Drawn {
    let newest = lock().sample;
    newer_draw(drawn, newest, timeline::host_clock::Instant::now())
}

/// [`relatch`]'s choice: `newest` replaces the draw's sample when it is
/// another pose of the same shape (extent, encoded eye, projection
/// generation, overscan and inset views), so the eye targets, the warp and the gather's
/// margin the frame was planned with still hold; otherwise the draw keeps
/// its sample. Either way the latch time is `now`, the moment the pose was
/// last read for the eyes.
#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub(crate) fn newer_draw(drawn: Drawn, newest: Option<Sample>, now: timeline::host_clock::Instant) -> Drawn {
    let same_shape = |s: &Sample| {
        let d = &drawn.sample;
        s.extent == d.extent && s.encoded == d.encoded && s.generation == d.generation && s.overscan_degrees == d.overscan_degrees && s.inset == d.inset
    };
    let sample = match newest {
        Some(s) if (s.local_pose.epoch, s.local_pose.id)
            != (drawn.sample.local_pose.epoch, drawn.sample.local_pose.id) && same_shape(&s) => s,
        _ => drawn.sample,
    };
    Drawn { sample, at: now, ..drawn }
}

/// The stream's warp for eyes drawn at `render` (each eye) under `sample`:
/// to the sample's encoded eye with the stock foveation
/// (`gfx::foveation`, docs/extensions/game/vr-head-look.md "Foveated
/// encoding"), no warp when the sizes match; with `inset` (each eye's
/// inset as drawn, zero for none) the insets ride beside the eyes one to
/// one ("Inset foveation").
#[cfg(feature = "gpu")]
pub fn stream_warp(sample: &Sample, render: (u32, u32), inset: (u32, u32)) -> gfx::foveation::Warp {
    let encoded = if sample.encoded.0 > 0 && sample.encoded.1 > 0 { sample.encoded } else { render };
    gfx::foveation::Warp::with_inset(render, encoded, inset)
}

/// When the GPU finished and the map callback fired for the eye readback
/// of one pose id, as `gfx::readback::ReadStage`s the eye reader reports.
#[cfg(feature = "gpu")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadTimes {
    /// The eye passes and the stream's conversion were submitted to the
    /// GPU (the eye read was queued behind them; [`note_eyes_submitted`]).
    pub submitted: Option<timeline::host_clock::Instant>,
    pub gpu_done: Option<timeline::host_clock::Instant>,
    pub mapped: Option<timeline::host_clock::Instant>,
}

#[cfg(feature = "gpu")]
static READ_TIMES: Mutex<std::collections::VecDeque<(u64, ReadTimes)>> = Mutex::new(std::collections::VecDeque::new());

/// Reads whose times are kept until taken.
// The eye reader (and its stages) is native only.
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
const READ_TIMES_KEPT: usize = 16;

/// Notes one stage of the eye read for `pose_id` ([`take_read_times`]).
// The eye reader (and its stages) is native only.
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub(crate) fn note_read_stage(stage: gfx::readback::ReadStage, pose_id: u64, at: timeline::host_clock::Instant) {
    use gfx::readback::ReadStage;
    with_read_times(pose_id, |entry| match stage {
        ReadStage::GpuDone => entry.gpu_done = Some(at),
        ReadStage::Mapped => entry.mapped = Some(at),
    });
}

/// Notes when the eyes drawn from `pose_id` and the stream's conversion of
/// them were all submitted to the GPU: the eye read is queued behind them
/// ([`ReadTimes::submitted`]). Pose 0 (no headset) is not noted.
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
pub(crate) fn note_eyes_submitted(pose_id: u64, at: timeline::host_clock::Instant) {
    if pose_id != 0 {
        with_read_times(pose_id, |entry| entry.submitted = Some(at));
    }
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
fn with_read_times(pose_id: u64, set: impl FnOnce(&mut ReadTimes)) {
    let mut times = READ_TIMES.lock().unwrap_or_else(|e| e.into_inner());
    let at_pose = match times.iter().position(|(id, _)| *id == pose_id) {
        Some(at) => at,
        None => {
            if times.len() >= READ_TIMES_KEPT {
                times.pop_front();
            }
            times.push_back((pose_id, ReadTimes::default()));
            times.len() - 1
        }
    };
    set(&mut times[at_pose].1);
}

/// The stage times of the eye read for `pose_id`, once (the frame writer's
/// answer asks as the frame is fed).
#[cfg(feature = "gpu")]
pub fn take_read_times(pose_id: u64) -> ReadTimes {
    let mut times = READ_TIMES.lock().unwrap_or_else(|e| e.into_inner());
    times.iter().position(|(id, _)| *id == pose_id).and_then(|at| times.remove(at)).map(|(_, t)| t).unwrap_or_default()
}

/// The exact draw a readback is answering on this worker.
pub fn answered_draw() -> Option<Drawn> {
    ANSWERING.with(std::cell::Cell::get)
}

thread_local! {
    static ANSWERING: std::cell::Cell<Option<Drawn>> = const { std::cell::Cell::new(None) };
}

#[cfg(all(feature = "gpu", any(not(target_arch = "wasm32"), test)))]
pub(crate) fn answering<R>(drawn: Option<Drawn>, f: impl FnOnce() -> R) -> R {
    let before = ANSWERING.with(|a| a.replace(drawn));
    let result = f();
    ANSWERING.with(|a| a.set(before));
    result
}

thread_local! {
    /// The HUD layer's pixels an asynchronous answer carries, set by
    /// [`answering_hud`].
    static ANSWERING_HUD: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with the HUD layer's rows (`HUD_LAYER_SIZE`, RGBA8, premultiplied
/// alpha) of the draw it answers available to [`take_answered_hud`].
pub fn answering_hud<R>(hud: Option<Vec<u8>>, f: impl FnOnce() -> R) -> R {
    let before = ANSWERING_HUD.with(|a| a.replace(hud));
    let out = f();
    ANSWERING_HUD.with(|a| *a.borrow_mut() = before);
    out
}

/// The HUD layer's rows of the draw being answered, once: `None` when the
/// draw had no HUD layer or its readback failed.
pub fn take_answered_hud() -> Option<Vec<u8>> {
    ANSWERING_HUD.with(|a| a.borrow_mut().take())
}

/// Whether a pose is held.
pub fn present() -> bool {
    lock().sample.is_some()
}

#[cfg(feature = "gpu")]
/// The scale that makes a 640x480 guest canvas the latched eye extent.
pub fn eye_scale(extent: (u32, u32)) -> RenderScale {
    RenderScale::between((640, 480), extent).unwrap_or(RenderScale::ONE)
}

/// Records whether the player's view is a vehicle chase camera
/// (`render_bridge::scene_step::game_record`).
pub fn set_chase(chase: bool) {
    lock().chase = chase;
}

/// Whether the last view was a chase camera.
pub fn chase() -> bool {
    lock().chase
}

/// Records whether a cinematic is playing (the game side reads retail's
/// cinematic byte each tick): the eyes then ride the game camera
/// ([`cinematic_eyes`]) and no scope is drawn.
pub fn set_cinematic(cinematic: bool) {
    let mut s = lock();
    s.cinematic = cinematic;
    s.theatre = Theatre::forced(cinematic);
}

/// How long the cutscene byte must stay clear before the theatre screen is
/// left, seconds. A script that stops one cutscene and starts the next in a
/// later tick (or fades out through a gap) would otherwise cut between the
/// screen and the immersive picture for a few frames.
pub const THEATRE_HOLD_S: f64 = 0.5;

/// The cutscene presentation's switch ([`note_cinematic`]): in at once when
/// the byte rises, out only after it has been clear for
/// [`THEATRE_HOLD_S`]. One value decides the draw, the gather's eyes and the
/// panel the headset is told about, so none of them can disagree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theatre {
    on: bool,
    /// When the byte last read clear while the screen stood, seconds.
    clear_since: Option<f64>,
}

impl Theatre {
    pub const OFF: Theatre = Theatre { on: false, clear_since: None };

    fn forced(on: bool) -> Theatre {
        Theatre { on, clear_since: None }
    }

    /// One reading of the cutscene byte at `now` seconds; whether the
    /// theatre stands after it.
    pub fn step(&mut self, byte: bool, now: f64) -> bool {
        if byte {
            *self = Theatre::forced(true);
        } else if self.on {
            let since = *self.clear_since.get_or_insert(now);
            if now - since >= THEATRE_HOLD_S {
                *self = Theatre::OFF;
            }
        }
        self.on
    }
}

/// Reads retail's cutscene byte (the game side's tick) through the
/// theatre's hold ([`Theatre::step`]); [`cinematic`] answers the held value.
pub fn note_cinematic(byte: bool) {
    static START: std::sync::OnceLock<timeline::host_clock::Instant> = std::sync::OnceLock::new();
    let now = START.get_or_init(timeline::host_clock::Instant::now).elapsed().as_secs_f64();
    let mut s = lock();
    let mut theatre = s.theatre;
    s.cinematic = theatre.step(byte, now);
    s.theatre = theatre;
}

/// Records whether the main menu is up (the game side reads retail's game
/// mode at the view hook). Its world view places the eyes on the director.
pub fn set_menu(menu: bool) {
    lock().menu = menu;
}

/// Whether the current world view is on the retail main-menu track.
pub fn main_menu() -> bool {
    lock().menu
}

/// The movie layer overrides the world behind it, even with `menu.panel`
/// disabled. It ends independently of the scripted cinematic hold.
pub fn set_movie(playing: bool) {
    lock().movie = playing;
}

/// Whether the game most recently reported a movie in progress.
pub fn movie() -> bool {
    lock().movie
}

/// Whether the draw in progress uses the immersive main-menu camera.
pub fn drawn_main_menu() -> bool {
    lock().drawn_main_menu
}

/// Whether a cinematic is playing.
pub fn cinematic() -> bool {
    lock().cinematic
}

/// Records whether the player's weapon is zoomed (the unit's retail zoom
/// level, 0 or more; 0xff is off).
pub fn set_zoomed(zoomed: bool) {
    lock().zoomed = zoomed;
}

/// Whether the player's weapon is zoomed.
pub fn zoomed() -> bool {
    lock().zoomed
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(v, v).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}
fn axpy(a: f32, x: [f32; 3], y: [f32; 3]) -> [f32; 3] {
    [y[0] + a * x[0], y[1] + a * x[1], y[2] + a * x[2]]
}

/// `v` rotated by the quaternion `[x, y, z, w]` (normalised first).
fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let q = if n > 1e-6 { [q[0] / n, q[1] / n, q[2] / n, q[3] / n] } else { [0.0, 0.0, 0.0, 1.0] };
    let u = [q[0], q[1], q[2]];
    let t = cross(u, v).map(|x| 2.0 * x);
    let c = cross(u, t);
    [v[0] + q[3] * t[0] + c[0], v[1] + q[3] * t[1] + c[1], v[2] + q[3] * t[2] + c[2]]
}

/// The lens of four OpenXR angles `[left, right, up, down]`:
/// `projection_xy = [2/(r-l), 2/(u-d), (r+l)/(r-l), (u+d)/(u-d)]` over
/// the tangents. `None` for a degenerate or non-finite field.
pub fn lens(fov: [f32; 4]) -> Option<[f32; 4]> {
    let [l, r, u, d] = fov.map(f32::tan);
    let ok = [l, r, u, d].iter().all(|t| t.is_finite()) && r > l && u > d;
    ok.then(|| [2.0 / (r - l), 2.0 / (u - d), (r + l) / (r - l), (u + d) / (u - d)])
}

/// The camera's axes `(right, up, forward)`, orthonormal, as `view` reads
/// them (right is forward x up).
fn basis(camera: &RenderCamera) -> Option<([f32; 3], [f32; 3], [f32; 3])> {
    let f = norm(camera.forward)?;
    let r = norm(cross(f, norm(camera.up)?))?;
    Some((r, cross(r, f), f))
}

/// The eye of `base` (the retail aim camera, or the levelled chase camera) at the
/// tracked `eye`: XR x, y, -z are the base's right, up, forward; the
/// position is the base's plus the metres over [`frame_types::world_scale::unit_m`]; the
/// lens is [`lens`], the retail near, far and guest viewport kept. A base
/// or field that does not read keeps `base`.
pub fn eye_camera(base: &RenderCamera, eye: EyePose) -> RenderCamera {
    eye_camera_at_scale(base, eye, frame_types::world_scale::unit_m())
}

/// An absolute LOCAL eye already includes the head rotation and translation.
pub fn eye_camera_at_scale(base: &RenderCamera, eye: EyePose, metres_per_unit: f32) -> RenderCamera {
    eye_camera_with(base, eye, metres_per_unit, true)
}

/// [`eye_camera_at_scale`], with the pitch limit ([`EYE_PITCH_LIMIT`]) kept
/// or not: a wide shot's up and down faces look exactly along the vertical
/// ([`crate::wide_face`]).
fn eye_camera_with(base: &RenderCamera, eye: EyePose, metres_per_unit: f32, limit: bool) -> RenderCamera {
    let (Some((r, u, f)), Some(xy)) = (basis(base), lens(eye.2)) else { return *base };
    let map = |v: [f32; 3]| axpy(-v[2], f, axpy(v[1], u, [r[0] * v[0], r[1] * v[0], r[2] * v[0]]));
    let (q, p, fov) = (eye.0, eye.1, eye.2);
    let (forward, up) = (map(rotate(q, [0.0, 0.0, -1.0])), map(rotate(q, [0.0, 1.0, 0.0])));
    let (forward, up) = if limit { limit_pitch(forward, up) } else { (forward, up) };
    RenderCamera {
        position: axpy(1.0 / metres_per_unit, map(p), base.position),
        forward,
        up,
        fov: fov[2] - fov[3],
        projection_xy: Some(xy),
        ..*base
    }
}

/// The most an eye's forward may point up or down of level, radians (89
/// degrees): the composed view never flips over the vertical.
pub const EYE_PITCH_LIMIT: f32 = 89.0 * std::f32::consts::PI / 180.0;

/// `forward` and `up` turned about the camera's right axis until `forward`
/// is within [`EYE_PITCH_LIMIT`] of level; unchanged when it already is.
fn limit_pitch(forward: [f32; 3], up: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let Some(f) = norm(forward) else { return (forward, up) };
    let pitch = f[2].clamp(-1.0, 1.0).asin();
    if pitch.abs() <= EYE_PITCH_LIMIT {
        return (forward, up);
    }
    // The camera's right: horizontal, unless it looks straight up or down,
    // where its own up gives it.
    let right = if f[0].hypot(f[1]) > 1e-3 { cross(f, [0.0, 0.0, 1.0]) } else { cross(f, up) };
    let Some(axis) = norm(right) else { return (forward, up) };
    // Rotating by `delta` about `axis` (= right, for a camera upright
    // enough) moves the pitch by `delta`; Rodrigues for `forward` and `up`.
    let delta = pitch.signum() * EYE_PITCH_LIMIT - pitch;
    let (sn, cs) = delta.sin_cos();
    let spin = |v: [f32; 3]| {
        let k = cross(axis, v);
        let d = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
        [0, 1, 2].map(|i| v[i] * cs + k[i] * sn + axis[i] * d * (1.0 - cs))
    };
    (spin(forward), spin(up))
}

/// Both eyes of `pose` on `base`.
pub fn eyes(base: &RenderCamera, pose: &ImmersivePose) -> [RenderCamera; 2] {
    eyes_at_scale(base, pose, frame_types::world_scale::unit_m())
}

/// Both eyes share the same rig origin and world scale for the draw.
pub fn eyes_at_scale(base: &RenderCamera, pose: &ImmersivePose, metres_per_unit: f32) -> [RenderCamera; 2] {
    // A wide shot's face looks where it is asked, however steeply.
    let limit = !crate::wide_face::is_face_id(pose.id);
    pose.eyes.map(|eye| eye_camera_with(base, eye, metres_per_unit, limit))
}

/// Both panel textures use the director's exact framing. The headset
/// projects the panel through its asymmetric lenses when displaying it.
/// Applying those shifts here too would give even the horizon disparity.
/// The distance between the tracked eyes supplies the stereo baseline,
/// centred on the shot regardless of head motion or the recenter origin.
pub fn cinematic_eyes(game: &RenderCamera, pose: &ImmersivePose) -> [RenderCamera; 2] {
    let Some((right, _, _)) = basis(game) else { return [*game; 2] };
    let baseline = [0, 1, 2].map(|i| pose.eyes[1].1[i] - pose.eyes[0].1[i]);
    let half = 0.5 * dot(baseline, baseline).sqrt() / frame_types::world_scale::unit_m();
    if !half.is_finite() {
        return [*game; 2];
    }
    [-half, half].map(|offset| RenderCamera {
        position: axpy(offset, right, game.position),
        ..*game
    })
}

/// The eyes of `pose` on `base` for a cinematic state: the tracked eyes
/// ([`eyes`]) in play, [`cinematic_eyes`] on the game camera in a cutscene.
pub fn eyes_in(base: &RenderCamera, pose: &ImmersivePose, cinematic: bool) -> [RenderCamera; 2] {
    // A wide shot's face is the head's, in a cutscene too.
    if cinematic && !crate::wide_face::is_face_id(pose.id) { cinematic_eyes(base, pose) } else { eyes(base, pose) }
}

/// Whether the draw [`latch_for_draw`] last began is a cinematic: the state
/// the whole draw (both eyes, the sealed pair, the scope and HUD placement)
/// and its render record use, so a tick's [`set_cinematic`] mid-draw cannot
/// put the two eyes, or the eyes and the record, in different states.
pub fn drawn_cinematic() -> bool {
    lock().drawn_cinematic
}

/// The menu gather must use the same director as a panel draw. Otherwise
/// looking away from the panel culls scenery still visible on it.
pub fn pose_eyes(base: &RenderCamera, pose: &ImmersivePose) -> [RenderCamera; 2] {
    let flat = {
        let state = lock();
        state.movie || presentation(state.cinematic, state.menu, false, state.menu, vr_tuning::get().menu.panel).0
    };
    eyes_in(base, pose, flat)
}

/// The least near distance [`cover`] gives, world units: the near plane
/// sits at the eyes, but a lens needs a positive near.
pub const COVER_NEAR_FLOOR: f32 = 1e-3;

/// How fast the head turns, from the headset's newest poses: the rate of
/// the turn between two samples, held at its peak and let go slowly, so a
/// flick keeps its margin through the pause after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadSpeed {
    last: Option<(timeline::host_clock::Instant, [f32; 4])>,
    /// Radians a second.
    pub speed: f32,
}

impl HeadSpeed {
    pub const NONE: HeadSpeed = HeadSpeed { last: None, speed: 0.0 };
    /// Seconds over which a fall in the turn rate is followed.
    pub const RELEASE: f32 = 0.15;

    /// Takes the head orientation `q` (`[x, y, z, w]`) sampled at `at`. A
    /// sample no later than the last, or one that is not a rotation, is
    /// ignored.
    pub fn note(&mut self, at: timeline::host_clock::Instant, q: [f32; 4]) {
        let len = q.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !(len.is_finite() && len > 1e-3) {
            return;
        }
        let q = q.map(|v| v / len);
        if let Some((then, last)) = self.last {
            let dt = at.saturating_duration_since(then).as_secs_f32();
            if dt < 1e-3 {
                return;
            }
            let d = (0..4).map(|i| q[i] * last[i]).sum::<f32>().abs().min(1.0);
            let now = 2.0 * d.acos() / dt;
            self.speed = if now >= self.speed {
                now
            } else {
                self.speed + (now - self.speed) * (1.0 - (-dt / Self::RELEASE).exp())
            };
        }
        self.last = Some((at, q));
    }
}

/// The margin, radians, a cull widens the drawn eyes' cover by on every
/// side: the head's angular `speed` (radians a second) over the headset's
/// reprojection latency, within the tuning's floor and ceiling
/// (`vr_tuning::Cull`).
pub fn reprojection_margin(speed: f32, cull: &vr_tuning::Cull) -> f32 {
    let (lo, hi) = (cull.floor_deg.to_radians(), cull.ceiling_deg.to_radians());
    let m = if speed.is_finite() { speed.max(0.0) * cull.latency_ms * 1e-3 } else { hi };
    m.max(lo).min(hi.max(lo))
}

/// The head's angular speed now, radians a second ([`HeadSpeed`]).
pub fn head_angular_speed() -> f32 {
    lock().head_speed.speed
}

/// [`reprojection_margin`] for the head's speed now and the tuning in force.
pub fn current_margin() -> f32 {
    reprojection_margin(head_angular_speed(), &vr_tuning::get().cull)
}

/// One camera whose frustum holds both eyes' frusta: looking along the
/// eyes' mean forward, symmetric, with the tangents that bound every
/// corner ray of both eyes, set back until both origins sit inside, its
/// near plane through the nearer eye (no nearer than
/// [`COVER_NEAR_FLOOR`], no farther than the eyes' own near). The
/// gather's flood and cull read it in place of the single camera.
pub fn cover(eyes: &[RenderCamera; 2]) -> RenderCamera {
    let (Some(b0), Some(b1)) = (basis(&eyes[0]), basis(&eyes[1])) else { return eyes[0] };
    let sum = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let (Some(f), Some(up)) = (norm(sum(b0.2, b1.2)), norm(sum(b0.1, b1.1))) else { return eyes[0] };
    let Some(r) = norm(cross(f, up)) else { return eyes[0] };
    let u = cross(r, f);
    let mid = [0, 1, 2].map(|i| 0.5 * (eyes[0].position[i] + eyes[1].position[i]));
    let (mut tx, mut ty) = (1e-3f32, 1e-3f32);
    for e in eyes {
        let Some((er, eu, ef)) = basis(e) else { return eyes[0] };
        let [xs, ys, dx, dy] = e.projection_xy.unwrap_or_else(|| {
            let p = e.projection();
            [p[0][0], p[1][1], 0.0, 0.0]
        });
        // Edge rays at the clip corners: view x = (ndc + dx) / xs per unit depth.
        for (nx, ny) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let (vx, vy) = ((nx + dx) / xs, (ny + dy) / ys);
            let d = axpy(vy, eu, axpy(vx, er, ef));
            let dz = dot(d, f);
            if dz <= 1e-4 {
                return eyes[0];
            }
            tx = tx.max((dot(d, r) / dz).abs());
            ty = ty.max((dot(d, u) / dz).abs());
        }
    }
    let mut back = 0.0f32;
    for e in eyes {
        let o = [0, 1, 2].map(|i| e.position[i] - mid[i]);
        back = back.max((dot(o, r).abs() / tx).max(dot(o, u).abs() / ty) - dot(o, f));
    }
    let position = axpy(-back, f, mid);
    // The eyes' depth along the cover: the near plane goes through the
    // nearer, so nothing between the set-back origin and the eyes is cut.
    let at_eyes = eyes.iter().map(|e| dot([0, 1, 2].map(|i| e.position[i] - position[i]), f)).fold(f32::MAX, f32::min);
    let own = eyes[0].near.min(eyes[1].near);
    RenderCamera {
        position,
        forward: f,
        up: u,
        fov: 2.0 * ty.atan(),
        projection_xy: Some([1.0 / tx, 1.0 / ty, 0.0, 0.0]),
        near: at_eyes.min(own).max(COVER_NEAR_FLOOR),
        ..eyes[0]
    }
}

/// The camera a walk's frustum tests read: the [`cover`] of the eyes as
/// drawn (their tracked poses and overscanned fields, the pair
/// `frame_graph::walk_eyes` draws), widened by `margin` radians
/// ([`reprojection_margin`]). One volume for both eyes and the scope ring
/// inside them (docs/extensions/game/vr-head-look.md, "Culling").
pub fn cull_cover(eyes: &[RenderCamera; 2], margin: f32) -> RenderCamera {
    crate::camera::margin_camera_clamped(cover(eyes), margin)
}

/// The gather base: the director in the main menu and cinematics.
/// Gameplay uses the rig heading for hand aim, the levelled chase
/// camera ([`chase_base`]) in vehicles, or the retail aim camera.
pub fn base_camera(retail: &RenderCamera) -> RenderCamera {
    let mut s = lock();
    s.retail_position = Some(retail.position);
    base_camera_in(retail, s.movie || s.cinematic || s.menu, s.chase, s.rig)
}

/// [`base_camera`] for a given director, chase and rig state.
pub fn base_camera_in(retail: &RenderCamera, director: bool, chase: bool, rig: Option<f32>) -> RenderCamera {
    match rig {
        _ if director => *retail,
        Some(rig) if !chase => rig_base(retail, rig),
        // No rig and no chase: the retail camera's heading, still level.
        // Its pitch is the unit's aim, and the eyes' pitch is the head's
        // alone; carrying both turns the view past vertical.
        _ => chase_base(retail),
    }
}

/// [`base_camera`] for the draw in progress ([`drawn_cinematic`]).
pub fn drawn_base_camera(retail: &RenderCamera) -> RenderCamera {
    let mut s = lock();
    s.retail_position = Some(retail.position);
    base_camera_in(retail, s.drawn_cinematic || s.drawn_main_menu, s.chase, s.rig)
}

/// [`eyes_in`] for the draw in progress ([`drawn_cinematic`]).
pub fn drawn_eyes(base: &RenderCamera, pose: &ImmersivePose) -> [RenderCamera; 2] {
    eyes_in(base, pose, drawn_cinematic())
}

/// The camera aim marks are seen along, for the draw in progress: the
/// retail camera, which the controller (or hand aim) aims, except in a
/// chase camera, where the levelled [`chase_base`] stands in.
pub fn sight_camera(retail: &RenderCamera) -> RenderCamera {
    let s = lock();
    if s.drawn_main_menu || (!s.chase && !s.drawn_cinematic) {
        *retail
    } else {
        base_camera_in(retail, s.drawn_cinematic, s.chase, None)
    }
}

/// `retail` at its own position, levelled and turned to the rig heading
/// `rig` (radians, +yaw turns left): the head supplies pitch and roll.
pub fn rig_base(retail: &RenderCamera, rig: f32) -> RenderCamera {
    if !rig.is_finite() {
        return *retail;
    }
    RenderCamera { forward: [rig.cos(), rig.sin(), 0.0], up: [0.0, 0.0, 1.0], ..*retail }
}

/// Sets hand aim's rig heading (`None`: the eyes ride the retail camera,
/// as without hand aim). The heading is the game's own sense of yaw.
pub fn set_rig(rig: Option<f32>) {
    lock().rig = rig.filter(|r| r.is_finite());
}

/// The rig heading, if hand aim holds one.
pub fn rig() -> Option<f32> {
    lock().rig
}

/// Whether the eyes ride the hand-aim rig during gameplay.
pub fn rig_active() -> bool {
    let s = lock();
    s.rig.is_some() && !s.chase && !s.movie && !s.cinematic && !s.menu
}

/// The retail camera's position the newest draw's base was taken from, in
/// world units; what hand aim places the hands from.
pub fn retail_position() -> Option<[f32; 3]> {
    lock().retail_position
}

/// The chase camera `retail` at its own position, levelled: its heading
/// only (no pitch, no roll, +z up; the head supplies those).
pub fn chase_base(retail: &RenderCamera) -> RenderCamera {
    let f = retail.forward;
    let heading = f[1].atan2(f[0]);
    if !heading.is_finite() {
        return *retail;
    }
    RenderCamera { forward: [heading.cos(), heading.sin(), 0.0], up: [0.0, 0.0, 1.0], ..*retail }
}

/// Where a shot will land, in the world: the ray it flies (the shot's own
/// origin, the unit's eye, and its direction after the aim assist) and how
/// far along it the first hit is. The reticle, the scope ring and the HUD's
/// aim marks stand at this point, not on the retail camera's ray: the camera
/// is not where the shot starts, and the assisted direction is not where the
/// camera looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AimPoint {
    pub origin: [f32; 3],
    /// Unit length.
    pub dir: [f32; 3],
    /// World units to the hit; `f32::INFINITY` for a miss (the direction alone).
    pub distance: f32,
}

impl AimPoint {
    /// The point `distance` along `base`'s forward from its position.
    pub fn along(base: &RenderCamera, distance: f32) -> AimPoint {
        AimPoint { origin: base.position, dir: norm(base.forward).unwrap_or(base.forward), distance }
    }

    /// The world point, or `None` for a miss.
    pub fn point(&self) -> Option<[f32; 3]> {
        self.distance.is_finite().then(|| [0, 1, 2].map(|i| self.origin[i] + self.dir[i] * self.distance))
    }
}

/// Sets where the shot lands for the reticle (`None`: `hud.aim_stub` units
/// along the retail camera's ray until the sim gives a point).
pub fn set_aim_point(point: Option<AimPoint>) {
    lock().aim = point.filter(|p| {
        p.distance > 0.0 && p.origin.iter().chain(p.dir.iter()).all(|v| v.is_finite()) && norm(p.dir).is_some()
    });
}

/// Sets where the left weapon's shot lands when dual wielding (`None`:
/// one weapon, one reticle).
pub fn set_aim_point_left(point: Option<AimPoint>) {
    lock().aim_left = point.filter(|p| {
        p.distance > 0.0 && p.origin.iter().chain(p.dir.iter()).all(|v| v.is_finite()) && norm(p.dir).is_some()
    });
}

/// The left weapon's aim point, while the sim gives one.
pub fn aim_point_left() -> Option<AimPoint> {
    lock().aim_left
}

/// The reticle's aim point now: the sim's, or the stub along `base`'s ray.
pub fn aim_point(base: &RenderCamera) -> AimPoint {
    lock().aim.unwrap_or_else(|| AimPoint::along(base, hud_t().aim_stub))
}

/// `q` inverted (a unit quaternion's conjugate).
fn conjugate(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// Where the HUD plane stands in `eye`'s view: `[left, right, bottom, top]`
/// in the eye's clip space. The plane is `hud_width_m` by
/// `hud_height_m` (its angles, `hud.width_deg` by `hud.height_deg`), `hud_distance_m` ahead of `head` and facing it; its
/// four corners go through the eye's pose and its own field of view, so
/// the two eyes see it with the disparity of a surface at that distance.
/// `None` when a corner is not in front of the eye or the field is
/// degenerate.
pub fn hud_plane(head: &Placed, eye: &EyePose) -> Option<[f32; 4]> {
    let [l, r, u, d] = eye.2.map(f32::tan);
    if !([l, r, u, d].iter().all(|t| t.is_finite()) && r > l && u > d) {
        return None;
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for (sx, sy) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)] {
        let on_head = rotate(head.0, [sx * hud_t().width_m(), sy * hud_t().height_m(), -hud_t().distance_m]);
        let world = [0, 1, 2].map(|i| head.1[i] + on_head[i]);
        let v = rotate(conjugate(eye.0), [0, 1, 2].map(|i| world[i] - eye.1[i]));
        if v[2] > -1e-3 {
            return None;
        }
        let (tx, ty) = (v[0] / -v[2], v[1] / -v[2]);
        let (nx, ny) = ((2.0 * tx - (r + l)) / (r - l), (2.0 * ty - (u + d)) / (u - d));
        (x0, x1, y0, y1) = (x0.min(nx), x1.max(nx), y0.min(ny), y1.max(ny));
    }
    Some([x0, x1, y0, y1])
}

/// Where the shot's landing point `aim` (a miss is the direction alone)
/// lands in `eye`'s clip space; each eye projects the one world point
/// through its own pose, so the two reticles converge at that distance.
pub fn reticle_ndc(eye: &RenderCamera, aim: &AimPoint) -> Option<[f32; 2]> {
    direction_ndc(eye, aim.origin, aim.dir, aim.distance)
}

/// Where the point `distance` world units from `origin` along the unit
/// `dir` (infinity: the direction alone) lands in `eye`'s clip space;
/// `None` when it is not in front of the eye.
pub fn direction_ndc(eye: &RenderCamera, origin: [f32; 3], dir: [f32; 3], distance: f32) -> Option<[f32; 2]> {
    let point = if distance.is_finite() {
        [origin[0] + dir[0] * distance, origin[1] + dir[1] * distance, origin[2] + dir[2] * distance, 1.0]
    } else {
        [dir[0], dir[1], dir[2], 0.0]
    };
    let clip = frame_scene::transform(&eye.view_projection(), point);
    (clip[3] > 1e-6 && clip[0].is_finite() && clip[1].is_finite()).then(|| [clip[0] / clip[3], clip[1] / clip[3]])
}

/// A tracked marker (a navpoint or waypoint) is stood in the world only
/// while the game drew it inside this part of its view (clip units); a
/// marker the game pinned to the screen's edge (an arrow for a target off
/// the view) keeps its place on the HUD plane.
pub const MARKER_INNER: f32 = 0.9;

/// The retail aim camera and the eye that draws it: what a tracked marker
/// is placed from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerView {
    pub base: RenderCamera,
    pub eye: RenderCamera,
}

/// One eye's HUD placement: the plane's clip extents
/// ([`hud_plane`]) and the reticle's clip position ([`reticle_ndc`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HudPlacement {
    /// `[left, right, bottom, top]` in the eye's clip space.
    pub plane: [f32; 4],
    pub reticle: Option<[f32; 2]>,
    /// The left weapon's reticle when dual wielding.
    pub reticle_left: Option<[f32; 2]>,
    /// What the tracked markers are placed from ([`Self::marker_shift`]).
    pub markers: Option<MarkerView>,
    /// Where the pickup's bracket stands in this eye's clip space
    /// ([`place_pickup`]); `None`: none is drawn.
    pub pickup: Option<[f32; 2]>,
}

impl HudPlacement {
    /// The placement of a `canvas` (guest pixels, y down) on the plane:
    /// `x' = x * sx + ox`, `y' = y * sy + oy` as `[sx, sy, ox, oy]`, in the
    /// canvas's own pixels, drawn stretched over the eye target.
    pub fn fit(&self, canvas: [f32; 2]) -> [f32; 4] {
        let [xl, xr, yb, yt] = self.plane;
        let (w, h) = (canvas[0], canvas[1]);
        [(xr - xl) * 0.5, (yt - yb) * 0.5, 0.5 * w * (xl + 1.0), 0.5 * h * (1.0 - yt)]
    }

    /// The canvas pixels the reticle moves from the plane's centre to stand
    /// where its world point is seen.
    pub fn reticle_shift(&self, canvas: [f32; 2]) -> [f32; 2] {
        let Some(r) = self.reticle else { return [0.0; 2] };
        let [xl, xr, yb, yt] = self.plane;
        let c = [(xl + xr) * 0.5, (yb + yt) * 0.5];
        [(r[0] - c[0]) * canvas[0] * 0.5, -(r[1] - c[1]) * canvas[1] * 0.5]
    }

    /// The pickup bracket's centre in canvas pixels (the canvas is drawn
    /// stretched over the eye's target, so clip space maps straight on).
    pub fn pickup_at(&self, canvas: [f32; 2]) -> Option<[f32; 2]> {
        let n = self.pickup?;
        Some([(n[0] + 1.0) * 0.5 * canvas[0], (1.0 - n[1]) * 0.5 * canvas[1]])
    }

    /// The canvas pixels the second reticle stands from the first, when
    /// dual wielding (`None` for one weapon or a point not in front of the eye).
    pub fn left_reticle_offset(&self, canvas: [f32; 2]) -> Option<[f32; 2]> {
        let (r, l) = (self.reticle?, self.reticle_left?);
        Some([(l[0] - r[0]) * canvas[0] * 0.5, -(l[1] - r[1]) * canvas[1] * 0.5])
    }

    /// The canvas pixels a tracked marker moves, from where the plane
    /// places it, to stand where the eye sees the world point the game
    /// drew it at. `centre` is the marker's retail screen position in
    /// canvas pixels (the guest's projection of its world point through
    /// the retail camera): it is unprojected to its world ray
    /// ([`RenderCamera::ray`]) and the ray's direction seen by the eye
    /// ([`direction_ndc`]), so a marker holds its world direction as the
    /// head moves. The point's depth is not in what the HUD draws, so it
    /// stands at infinity. `None` leaves the marker on the plane: no view,
    /// a centre outside [`MARKER_INNER`], or a direction behind the eye.
    pub fn marker_shift(&self, canvas: [f32; 2], centre: [f32; 2]) -> Option<[f32; 2]> {
        let view = self.markers.as_ref()?;
        let ndc = [centre[0] / canvas[0] * 2.0 - 1.0, 1.0 - centre[1] / canvas[1] * 2.0];
        if !ndc.iter().all(|v| v.abs() <= MARKER_INNER) {
            return None;
        }
        let (origin, dir) = view.base.ray(ndc);
        let seen = direction_ndc(&view.eye, origin, dir, f32::INFINITY)?;
        let [sx, sy, ox, oy] = self.fit(canvas);
        let want = [(seen[0] + 1.0) * 0.5 * canvas[0], (1.0 - seen[1]) * 0.5 * canvas[1]];
        Some([want[0] - (centre[0] * sx + ox), want[1] - (centre[1] * sy + oy)])
    }
}

/// Both eyes' placements for `pose` on `base`, with `cameras` its eyes
/// ([`eyes`]) and `aim` the reticle's point ([`aim_point`]).
pub fn hud_placements(
    pose: &ImmersivePose,
    base: &RenderCamera,
    cameras: &[RenderCamera; 2],
    aim: &AimPoint,
) -> [Option<HudPlacement>; 2] {
    hud_placements_dual(pose, base, cameras, aim, None)
}

/// [`hud_placements`] with the left weapon's aim point when dual wielding.
pub fn hud_placements_dual(
    pose: &ImmersivePose,
    base: &RenderCamera,
    cameras: &[RenderCamera; 2],
    aim: &AimPoint,
    left: Option<&AimPoint>,
) -> [Option<HudPlacement>; 2] {
    std::array::from_fn(|i| {
        hud_plane(&pose.head, &pose.eyes[i]).map(|plane| HudPlacement {
            plane,
            reticle: reticle_ndc(&cameras[i], aim),
            reticle_left: left.and_then(|l| reticle_ndc(&cameras[i], l)),
            markers: Some(MarkerView { base: *base, eye: cameras[i] }),
            pickup: None,
        })
    })
}

/// Sets both eyes' placements the next walk draws
/// ([`crate::frame_graph::walk_eyes`]).
pub fn set_hud(placements: [Option<HudPlacement>; 2]) {
    lock().hud = placements;
}

/// A panel, movie or menu has no gameplay placements, including when
/// there is no game camera to start an eye walk.
#[cfg(any(feature = "gpu", test))]
pub(crate) fn clear_gameplay_overlays() {
    lock().clear_gameplay_overlays();
}

impl State {
    fn clear_gameplay_overlays(&mut self) {
        self.hud = [None; 2];
        self.scopes = [None; 2];
        self.drawn_rig = None;
        self.pickup_drawn = PickupDrawn::NONE;
    }
}

/// Both eyes' scopes for the walk now starting ([`scopes`]); `None` for an
/// eye without one.
pub fn set_scopes(scopes: [Option<Scope>; 2]) {
    lock().scopes = scopes;
}

/// The player's HUD text colour (RGB, 0 to 1), the zoom label's; `None`
/// when the guest's cannot be read.
pub fn set_hud_colour(colour: Option<[f32; 3]>) {
    lock().hud_colour = colour;
}

/// The HUD text colour last set.
pub fn hud_colour() -> Option<[f32; 3]> {
    lock().hud_colour
}

/// The scope of the eye being walked, `None` unzoomed or outside a walk.
pub fn eye_scope() -> Option<Scope> {
    let s = lock();
    s.eye.and_then(|i| s.scopes[i])
}

/// The eye being walked, or `None` outside an immersive walk.
pub fn set_eye(eye: Option<usize>) {
    lock().eye = eye;
}

/// The camera the eye walk in progress draws with (the eye's, or the
/// scope ring's), `None` outside an immersive walk.
pub fn set_walk_camera(camera: Option<RenderCamera>) {
    lock().walk_camera = camera;
}

/// `planned` for a decision a stage makes from a camera the scene
/// carried (the retail camera the frame sealed with): while an eye walks,
/// the eye's own camera instead, so a cull or an occlusion map follows
/// what the eye draws (docs/extensions/game/vr-head-look.md, "Culling").
pub fn walk_camera_or(planned: RenderCamera) -> RenderCamera {
    lock().walk_camera.unwrap_or(planned)
}

/// The camera the eye walk in progress draws with, `None` outside one:
/// the lens an occlusion test projects onto that eye's depth by. The
/// eye's rows are its camera's as is (`frame_graph::view_inputs`), so no
/// display factor applies.
pub fn walking_camera() -> Option<RenderCamera> {
    lock().walk_camera
}

/// `planned` for a frustum test a stage makes from a camera the scene
/// carried: in an immersive two-eye draw, the drawn eyes' cull cover
/// ([`WalkEyes::cull`]) instead,
/// so a box either eye (or its scope ring) can see is kept. An occlusion
/// test reads the walking eye's own camera ([`walk_camera_or`]): the
/// pyramid it reads is that eye's depth.
pub fn cull_camera_or(planned: RenderCamera) -> RenderCamera {
    lock().walk_eyes.and_then(|w| w.cull).unwrap_or(planned)
}

/// `camera` for a frustum test a stage makes from the camera of an eye
/// (or a scope's ring) in the walk in progress: in an immersive two-eye
/// draw, the drawn eyes' cull cover, so the test keeps what either eye
/// shows and what the headset's reprojection may reveal. Any other camera
/// (a texture camera, a shadow view, the first person's) is its own.
pub fn cull_camera_for(camera: RenderCamera) -> RenderCamera {
    let s = lock();
    match s.walk_eyes {
        Some(WalkEyes { cull: Some(cull), eyes, .. }) if s.walk_camera == Some(camera) || eyes.contains(&camera) => cull,
        _ => camera,
    }
}

/// The one camera a stage recorded for both eyes at once
/// (`Stage::record_stereo`, docs/engine/native-render/stereo-single-pass.md)
/// tests its frustum against, `planned` outside a two-eye draw: in an
/// immersive draw the eyes' cull cover ([`cull_camera_for`] of an eye),
/// in a stereo draw the cover of both eyes ([`WalkEyes::cover`]), so a box
/// either eye shows is kept.
pub fn stereo_cull_camera(planned: RenderCamera) -> RenderCamera {
    let Some(w) = walk_eyes() else { return planned };
    let cull = cull_camera_for(w.eyes[0]);
    if cull != w.eyes[0] { cull } else { w.cover }
}

/// Begins a two-eye draw of `eyes`: until [`end_eye_draw`], every walk
/// of the draw plans its eye-independent work from both eyes
/// ([`walk_eyes`]); an `immersive` draw's frustum tests read its cull
/// cover ([`cull_camera_or`]). The covers are made here, once per draw.
/// Returns the draw's number.
pub fn begin_eye_draw(eyes: [RenderCamera; 2], immersive: bool) -> u64 {
    let cover = cover(&eyes);
    let margin = current_margin();
    let cull = immersive.then(|| crate::camera::margin_camera_clamped(cover, margin));
    if immersive {
        crate::vr_cull::note_draw(crate::vr_cull::over_ceiling(head_angular_speed(), &vr_tuning::get().cull));
    }
    let mut s = lock();
    s.eye_draws += 1;
    let draw = s.eye_draws;
    s.walk_eyes = Some(WalkEyes { eyes, draw, cover, cull, margin });
    draw
}

/// Ends the two-eye draw [`begin_eye_draw`] began.
pub fn end_eye_draw() {
    lock().walk_eyes = None;
}

/// The point the headset's object distances (the model chooser's LOD and
/// fade) are measured from: the midpoint of the eyes the newest headset
/// gather was made for, `None` for any other view or gather.
pub fn set_gather_origin(eyes: Option<&[RenderCamera; 2]>) {
    lock().gather_origin = eyes.map(|e| [0, 1, 2].map(|i| 0.5 * (e[0].position[i] + e[1].position[i])));
}

/// [`set_gather_origin`]'s point: the position an object's distance is
/// taken from, in place of the retail camera's, while a headset plays.
pub fn gather_origin() -> Option<[f32; 3]> {
    lock().gather_origin
}

/// Whether a headset (immersive) two-eye draw is in progress.
pub fn headset_draw() -> bool {
    lock().walk_eyes.is_some_and(|w| w.cull.is_some())
}

/// The two-eye draw in progress; `None` in a flat draw.
pub fn walk_eyes() -> Option<WalkEyes> {
    lock().walk_eyes
}

/// The cameras a once-per-draw decision is made for: both eyes of the
/// two-eye draw in progress, or `planned` (the camera the scene carried)
/// in a flat draw.
pub fn sights_or(planned: RenderCamera) -> Vec<RenderCamera> {
    match walk_eyes() {
        Some(w) => w.eyes.to_vec(),
        None => vec![planned],
    }
}

/// `planned`, or in a two-eye draw the one camera that holds both eyes'
/// frusta ([`cover`]): for a fit that must reach whatever either eye sees.
pub fn walk_cover_or(planned: RenderCamera) -> RenderCamera {
    walk_eyes().map_or(planned, |w| w.cover)
}

/// The HUD placement of the eye being walked; `None` in the floating
/// draw, where the HUD stays on the screen as retail draws it.
pub fn hud_placement() -> Option<HudPlacement> {
    let s = lock();
    s.eye.and_then(|i| s.hud[i])
}

/// The zoom of the retail camera `retail` against the unzoomed field
/// ([`zoom_reference_fov`]); 1 when not zoomed. The sim's weapon zoom
/// level is the exact read; the camera's narrowed field carries it.
pub fn zoom_of(retail: &RenderCamera) -> f32 {
    let z = (zoom_reference_fov() * 0.5).tan() / (retail.fov * 0.5).tan();
    if z.is_finite() && z > 1.02 { z } else { 1.0 }
}

/// A scope on one eye: the ring about the aim ray and the zoom inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scope {
    /// The ring's centre in the eye's clip space (the aim ray's direction).
    pub centre: [f32; 2],
    /// The ring's radius along each clip axis.
    pub radius: [f32; 2],
    pub zoom: f32,
    /// The point of the eye's own clip space the lens shows at the ring's
    /// centre: the centre itself for a zoom ring (the aim ray, magnified in
    /// place), the barrel's direction for a gun's sight ([`crate::sight`]),
    /// whose lens stands at the eyepiece and looks down the barrel.
    pub look: [f32; 2],
    /// The size of the lens's walk against the eye's, per axis (1 for a zoom
    /// ring; a sight's pass is smaller, `sight.lens_scale`).
    pub lens_scale: f32,
    /// Whether the world outside the ring is dimmed ([`Scope::brightness`]):
    /// a zoom ring dims it, a sight leaves it.
    pub dims: bool,
}

/// The scope of `eye` for a zoom above 1: the ring is `scope_ring_rad`
/// about the aim ray's direction. `None` unzoomed or when the aim is not
/// in front of the eye.
pub fn scope(eye: &RenderCamera, base: &RenderCamera, zoom: f32) -> Option<Scope> {
    scope_at(eye, &AimPoint::along(base, f32::INFINITY), zoom)
}

/// [`scope`] with the ring centred on the reticle's world point `aim`,
/// so the reticle stays at the ring's centre in both eyes.
pub fn scope_at(eye: &RenderCamera, aim: &AimPoint, zoom: f32) -> Option<Scope> {
    if zoom <= 1.0 {
        return None;
    }
    let centre = reticle_ndc(eye, aim)?;
    let [xs, ys, ..] = eye.projection_xy?;
    let t = (scope_t().ring_deg * std::f32::consts::PI / 180.0).tan();
    Some(Scope::ring(centre, [xs * t, ys * t], zoom))
}

impl Scope {
    /// A zoom ring: the aim ray at its centre, the lens at full size, the
    /// outside dimmed.
    pub fn ring(centre: [f32; 2], radius: [f32; 2], zoom: f32) -> Scope {
        Scope { centre, radius, zoom, look: centre, lens_scale: 1.0, dims: true }
    }

    /// Whether a clip point is inside the ring.
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let (dx, dy) = ((p[0] - self.centre[0]) / self.radius[0], (p[1] - self.centre[1]) / self.radius[1]);
        dx * dx + dy * dy <= 1.0
    }

    /// The eye's lens magnified by the zoom about the ring's centre:
    /// `ndc' = c + zoom * (ndc - look)`, with `look` the point shown at the
    /// centre (the centre itself for a zoom ring). The camera stays the
    /// eye's, so only the ring's disc is drawn with it.
    pub fn lens(&self, eye: &RenderCamera) -> Option<[f32; 4]> {
        let [xs, ys, dx, dy] = eye.projection_xy?;
        let (z, c) = (self.zoom, self.centre);
        let l = self.look;
        // `+ z * (look - c)` is exactly 0 for a zoom ring (look is c).
        Some([xs * z, ys * z, z * dx + c[0] * (z - 1.0) + z * (l[0] - c[0]), z * dy + c[1] * (z - 1.0) + z * (l[1] - c[1])])
    }

    /// The eye's camera with the scope's lens.
    pub fn camera(&self, eye: &RenderCamera) -> RenderCamera {
        RenderCamera { projection_xy: self.lens(eye).or(eye.projection_xy), ..*eye }
    }

    /// The half-extent in texels of the scope art on an overlay of `size`:
    /// `scope_art_scale` times the lens's.
    pub fn art_half(&self, size: [f32; 2]) -> [f32; 2] {
        [self.radius[0] * 0.5 * size[0] * scope_t().art_scale, self.radius[1] * 0.5 * size[1] * scope_t().art_scale]
    }

    /// Where the zoom label stands on an overlay of `size` texels: the
    /// bottom-right corner of its box and the box's height, inside the
    /// lens at its lower-right rim (`scope_label_right`,
    /// `scope_label_bottom` of the lens's half-extents from its centre,
    /// `scope_label_height` of its half-height tall).
    pub fn label_box(&self, size: [f32; 2]) -> ([f32; 2], f32) {
        let centre = [(self.centre[0] * 0.5 + 0.5) * size[0], (0.5 - self.centre[1] * 0.5) * size[1]];
        let half = [self.radius[0] * 0.5 * size[0], self.radius[1] * 0.5 * size[1]];
        ([centre[0] + scope_t().label_right * half[0], centre[1] + scope_t().label_bottom * half[1]], scope_t().label_height * half[1])
    }

    /// The brightness kept at a clip point outside the lens: `scope_dim`
    /// from `scope_feather` lens radii out, rising to 1 at the lens's
    /// edge (1 inside it).
    pub fn brightness(&self, p: [f32; 2]) -> f32 {
        if !self.dims {
            return 1.0;
        }
        let (dx, dy) = ((p[0] - self.centre[0]) / self.radius[0], (p[1] - self.centre[1]) / self.radius[1]);
        let t = ((dx * dx + dy * dy).sqrt() - 1.0).max(0.0) / scope_t().feather;
        let t = t.clamp(0.0, 1.0);
        1.0 + (scope_t().dim - 1.0) * t * t * (3.0 - 2.0 * t)
    }

    /// The ring on an eye target of `extent` texels: the ellipse
    /// `[centre x, centre y, radius x, radius y]` in texels (y down), and
    /// its bounding box `[x, y, width, height]` clamped to the target.
    /// `None` when the box is empty (the ring is off the target).
    pub fn texels(&self, extent: (u32, u32)) -> Option<([f32; 4], [u32; 4])> {
        let (w, h) = (extent.0 as f32, extent.1 as f32);
        let ring = [
            (self.centre[0] * 0.5 + 0.5) * w,
            (0.5 - self.centre[1] * 0.5) * h,
            self.radius[0] * 0.5 * w,
            self.radius[1] * 0.5 * h,
        ];
        if !ring.iter().all(|v| v.is_finite()) || ring[2] <= 0.0 || ring[3] <= 0.0 {
            return None;
        }
        let edge = |lo: f32, hi: f32, max: u32| (lo.floor().clamp(0.0, max as f32) as u32, hi.ceil().clamp(0.0, max as f32) as u32);
        let (x0, x1) = edge(ring[0] - ring[2], ring[0] + ring[2], extent.0);
        let (y0, y1) = edge(ring[1] - ring[3], ring[1] + ring[3], extent.1);
        (x1 > x0 && y1 > y0).then_some((ring, [x0, y0, x1 - x0, y1 - y0]))
    }
}

/// Both eyes' scopes for the retail camera `retail` (its zoom,
/// [`zoom_of`]) on `base` with `cameras` its eyes ([`eyes`]): the rings
/// the zoomed second walk of each eye is masked to. `None` for an eye when
/// unzoomed or the aim is not in front of it.
pub fn scopes(retail: &RenderCamera, base: &RenderCamera, cameras: &[RenderCamera; 2]) -> [Option<Scope>; 2] {
    crate::sight::over(scopes_in(zoomed(), drawn_cinematic(), retail, cameras, &aim_point(base)), cameras)
}

/// [`scopes`] for an explicit state: no ring unless the weapon is
/// `zoomed` (retail's zoom level) and no cinematic plays; the ring is
/// centred on the reticle's point `aim`.
pub fn scopes_in(
    zoomed: bool,
    cinematic: bool,
    retail: &RenderCamera,
    cameras: &[RenderCamera; 2],
    aim: &AimPoint,
) -> [Option<Scope>; 2] {
    if !zoomed || cinematic {
        return [None; 2];
    }
    let zoom = zoom_of(retail);
    cameras.map(|eye| scope_at(&eye, aim, zoom))
}

/// Where a world direction is seen on `eye` with `scope`: through the
/// zoomed lens inside the ring, through the eye's own outside it.
pub fn seen(eye: &RenderCamera, scope: Option<&Scope>, dir: [f32; 3]) -> Option<[f32; 2]> {
    let at = |cam: &RenderCamera| {
        let clip = frame_scene::transform(&cam.view_projection(), [dir[0], dir[1], dir[2], 0.0]);
        (clip[3] > 1e-6).then(|| [clip[0] / clip[3], clip[1] / clip[3]])
    };
    let plain = at(eye)?;
    match scope {
        Some(s) if s.contains(plain) => at(&s.camera(eye)),
        _ => Some(plain),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retail() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: Some([0.8, 1.2, 0.0, 0.0]),
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1000.0,
        }
    }

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    // Asymmetric: left 40, right 50, up 45, down 35 degrees.
    fn fov() -> [f32; 4] {
        [-40f32, 50.0, 45.0, -35.0].map(f32::to_radians)
    }

    fn pose() -> ImmersivePose {
        ImmersivePose {
            epoch: 0,
            id: 1,
            time: 0,
            head: (ID, [0.0; 3]),
            eyes: [(ID, [-0.032, 0.0, 0.0], fov()), (ID, [0.032, 0.0, 0.0], fov())],
        }
    }

    fn project(cam: &RenderCamera, p: [f32; 3]) -> [f32; 2] {
        let vp = cam.view_projection();
        let h = [p[0], p[1], p[2], 1.0];
        let c = |row: usize| (0..4).map(|k| vp[k][row] * h[k]).sum::<f32>();
        [c(0) / c(3), c(1) / c(3)]
    }

    #[test]
    fn the_four_asymmetric_edge_rays_map_to_the_clip_edges() {
        let cam = eye_camera(&retail(), (ID, [0.0; 3], fov()));
        let [l, r, u, d] = fov().map(f32::tan);
        // Looking along +x with z up: right is -y, up is +z.
        let at = |x: f32, y: f32| axpy(1.0, [1.0, -x, y], cam.position);
        assert!((project(&cam, at(r, 0.0))[0] - 1.0).abs() < 1e-4);
        assert!((project(&cam, at(l, 0.0))[0] + 1.0).abs() < 1e-4);
        assert!((project(&cam, at(0.0, u))[1] - 1.0).abs() < 1e-4);
        assert!((project(&cam, at(0.0, d))[1] + 1.0).abs() < 1e-4);
        assert_eq!((cam.near, cam.far, cam.viewport), (0.0625, 1000.0, [0, 0, 480, 640]));
    }

    #[test]
    fn a_larger_world_scale_puts_the_eyes_fewer_world_units_apart() {
        use frame_types::world_scale;
        let _g = world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let apart = |s: f32| {
            world_scale::set(s);
            let [l, r] = eyes(&retail(), &pose());
            (l.position[1] - r.position[1]).abs()
        };
        let (one, two, half) = (apart(1.0), apart(2.0), apart(0.5));
        world_scale::set(1.0);
        assert!((one * WORLD_UNIT_M - 0.064).abs() < 1e-5);
        assert!((two - one / 2.0).abs() < 1e-6, "{two} {one}");
        assert!((half - one * 2.0).abs() < 1e-6, "{half} {one}");
    }

    #[test]
    fn the_eyes_stand_the_tracked_separation_apart() {
        let [l, r] = eyes(&retail(), &pose());
        // Right is -y: the right eye is 64 mm toward -y.
        assert!(((l.position[1] - r.position[1]) * WORLD_UNIT_M - 0.064).abs() < 1e-5);
        assert_eq!(l.forward, r.forward);
    }

    #[test]
    fn absolute_eyes_compose_the_translated_and_turned_head_once() {
        let base = rig_base(&retail(), std::f32::consts::FRAC_PI_2);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let mut sample = pose();
        sample.head = ([0., h, 0., h], [0.2, 0.1, -0.3]);
        // After the head's quarter turn the eyes' right axis points along LOCAL -Z.
        for (eye, half_ipd) in sample.eyes.iter_mut().zip([-0.032, 0.032]) {
            eye.0 = sample.head.0;
            eye.1 = [0.2, 0.1, -0.3 - half_ipd];
        }
        for scale in [0.5, 2.] {
            let metres = 3.048 * scale;
            for (cam, half_ipd) in eyes_at_scale(&base, &sample, metres).iter().zip([-0.032, 0.032]) {
                let delta = [0.2, 0.3 + half_ipd, 0.1];
                for i in 0..3 {
                    assert!(((cam.position[i] - base.position[i]) * metres - delta[i]).abs() < 1e-5);
                    assert!((cam.forward[i] - [-1., 0., 0.][i]).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn roll_turns_the_up_and_keeps_the_forward() {
        // 90 degrees about the eye's forward axis.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let cam = eye_camera(&retail(), ([0.0, 0.0, h, h], [0.0; 3], fov()));
        assert!((cam.forward[0] - 1.0).abs() < 1e-5);
        // The up leaves +z and lies along the retail right axis.
        assert!(cam.up[2].abs() < 1e-5);
        assert!((cam.up[1].abs() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn lean_moves_the_eye_in_the_aim_basis() {
        // 0.3048 m right, 0.6096 m up, 0.3048 m forward: 0.1, 0.2, 0.1 units.
        let cam = eye_camera(&retail(), (ID, [0.3048, 0.6096, -0.3048], fov()));
        assert!((cam.position[0] - 1.1).abs() < 1e-5);
        assert!((cam.position[1] - 1.9).abs() < 1e-5);
        assert!((cam.position[2] - 3.2).abs() < 1e-5);
    }

    #[test]
    fn the_cover_holds_both_eyes_and_their_frusta() {
        let pair = eyes(&retail(), &pose());
        let c = cover(&pair);
        let inside = |p: [f32; 3]| {
            let vp = c.view_projection();
            let h = [p[0], p[1], p[2], 1.0];
            let k = |row: usize| (0..4).map(|i| vp[i][row] * h[i]).sum::<f32>();
            let w = k(3);
            w > 0.0 && (k(0) / w).abs() <= 1.0001 && (k(1) / w).abs() <= 1.0001
        };
        for e in &pair {
            assert!(inside(e.position), "origin");
            for (nx, ny) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let (o, d) = e.ray([nx, ny]);
                for t in [0.0, 1.0, 50.0] {
                    assert!(inside(axpy(t, d, o)), "ray {nx},{ny} at {t}");
                }
            }
        }
    }

    /// The head turned 45 degrees left of the game's facing, near a wall:
    /// a box just inside either eye's edge, outside the retail camera's
    /// frustum, and a box nearer the eyes than the retail near plane are
    /// kept by the walk's frustum ([`cull_camera_or`], the drawn eyes'
    /// [`cull_cover`]); outside a walk the retail camera culls them.
    #[test]
    fn a_box_inside_either_drawn_eye_but_outside_the_retail_camera_is_kept() {
        use crate::cull::Frustum;
        use crate::world::Aabb;
        let _g = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        frame_types::world_scale::set(1.0);
        let retail = RenderCamera { projection_xy: None, fov: 70f32.to_radians(), ..retail() };
        let (s, c) = (22.5f32.to_radians().sin(), 22.5f32.to_radians().cos());
        let turned = [0.0, s, 0.0, c];
        let mut pose = pose();
        pose.eyes = pose.eyes.map(|(_, p, fov)| (turned, p, fov));
        let pair = eyes(&retail, &pose);
        let tiny = |p: [f32; 3]| Aabb { min: p.map(|v| v - 0.005), max: p.map(|v| v + 0.005) };
        let sides = |cam: &RenderCamera, b: &Aabb| Frustum::sides(&cam.view_projection()).may_see(b);
        let whole = |cam: &RenderCamera, b: &Aabb| Frustum::from_view_projection(&cam.view_projection()).may_see(b);
        // Points just inside each eye's four edges, 0.5 to 20 units out.
        let mut aside = [0usize; 2];
        let mut boxes = Vec::new();
        for (n, e) in pair.iter().enumerate() {
            for ndc in [[-0.97, 0.0], [0.97, 0.0], [0.0, -0.97], [0.0, 0.97], [-0.97, 0.97], [0.97, -0.97]] {
                let (o, d) = e.ray(ndc);
                for t in [0.5, 3.0, 20.0] {
                    let b = tiny(axpy(t, d, o));
                    assert!(whole(e, &b), "inside eye {n} at {ndc:?} {t}");
                    if !sides(&retail, &b) {
                        aside[n] += 1;
                        boxes.push(b);
                    }
                }
            }
        }
        assert!(aside[0] > 0 && aside[1] > 0, "each eye sees past the retail camera: {aside:?}");
        // Nearer the eyes than the retail near (0.0625), straight ahead.
        let near = tiny(axpy(0.02, pair[0].forward, pair[0].position));
        assert!(boxes.iter().all(|b| !sides(&cull_camera_or(retail), b)), "the retail camera culls them");
        begin_eye_draw(pair, false);
        assert_eq!(cull_camera_or(retail), retail, "a stereo draw culls by the planned camera");
        end_eye_draw();
        begin_eye_draw(pair, true);
        let cull = cull_camera_or(retail);
        end_eye_draw();
        assert_eq!(cull, cull_cover(&pair, current_margin()));
        for b in &boxes {
            assert!(sides(&cull, b) && whole(&cull, b), "kept: {b:?}");
        }
        assert!(whole(&cull, &near), "the near plane is at the eyes");
        assert!(!whole(&RenderCamera { near: retail.near, ..cover(&pair) }, &near), "a retail near would cut it");
        assert!(cull.near < retail.near && cull.near >= COVER_NEAR_FLOOR);
    }

    /// The base tests share the chase, cinematic and rig statics.
    fn base_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn chase_at(yaw: f32) -> RenderCamera {
        RenderCamera { forward: [yaw.cos(), yaw.sin(), 0.0], ..retail() }
    }

    #[test]
    fn the_chase_base_is_the_levelled_heading() {
        // Level and upright whatever the chase camera's pitch, at its position.
        let tilted = RenderCamera { forward: [0.0, 0.6, 0.8], ..retail() };
        let b = chase_base(&tilted);
        assert_eq!((b.position, b.up), (tilted.position, [0.0, 0.0, 1.0]));
        assert!(b.forward[2].abs() < 1e-6 && (b.forward[1] - 1.0).abs() < 1e-5, "{:?}", b.forward);
        // The heading is the chase camera's own.
        let b = chase_base(&chase_at(0.5));
        assert!((b.forward[1].atan2(b.forward[0]) - 0.5).abs() < 1e-5);
        // A chase camera that does not read keeps itself.
        let bad = RenderCamera { forward: [f32::NAN, 0.0, 0.0], ..retail() };
        assert!(chase_base(&bad).forward[0].is_nan());
    }

    #[test]
    fn only_a_chase_camera_changes_the_base() {
        let _g = base_lock();
        set_sample(None);
        set_chase(false);
        assert_eq!(base_camera(&retail()), retail());
        set_chase(true);
        assert_eq!(base_camera(&chase_at(1.0)), chase_base(&chase_at(1.0)));
        set_chase(false);
    }

    #[test]
    fn hand_aims_rig_turns_the_base_but_not_in_a_chase_camera_or_a_cinematic() {
        let _g = base_lock();
        set_sample(None);
        set_chase(false);
        set_cinematic(false);
        let tilted = RenderCamera { forward: [0.0, 0.6, 0.8], ..retail() };
        set_rig(Some(0.5));
        let b = base_camera(&tilted);
        assert_eq!((b.position, b.up), (tilted.position, [0.0, 0.0, 1.0]), "the retail position, level");
        assert!((b.forward[1].atan2(b.forward[0]) - 0.5).abs() < 1e-5 && b.forward[2] == 0.0, "the rig's heading");
        assert_eq!(retail_position(), Some(tilted.position));
        assert_eq!(sight_camera(&tilted), tilted, "marks are seen along the retail camera");
        set_chase(true);
        assert_eq!(base_camera(&chase_at(1.0)), chase_base(&chase_at(1.0)));
        set_chase(false);
        set_cinematic(true);
        assert_eq!(base_camera(&tilted), tilted);
        set_cinematic(false);
        set_rig(Some(f32::NAN));
        assert_eq!(rig(), None, "a heading that is not a number is no rig");
        let b = base_camera(&tilted);
        assert!(b.forward[2] == 0.0 && b.up == [0.0, 0.0, 1.0], "no rig: still level, {b:?}");
        set_rig(None);
    }

    /// The eye at head pitch `deg` (up positive) on `base`, XR-style.
    fn eye_at_pitch(base: &RenderCamera, deg: f32) -> RenderCamera {
        let h = deg.to_radians() / 2.0;
        eye_camera(base, ([h.sin(), 0.0, 0.0, h.cos()], [0.0; 3], [-0.8, 0.8, 0.8, -0.8]))
    }

    fn assert_view_sane(eye: &RenderCamera, heading: [f32; 3], what: &str) {
        let f = eye.forward;
        let len = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
        let pitch = (f[2] / len).asin().to_degrees();
        assert!(pitch.abs() <= 89.01, "{what}: pitch {pitch}");
        assert!(f[0] * heading[0] + f[1] * heading[1] > 0.0, "{what}: points behind the heading, {f:?}");
        assert!(eye.up[2] > 0.0, "{what}: flipped, up {:?}", eye.up);
    }

    #[test]
    fn head_pitch_over_a_pitched_unit_never_passes_vertical() {
        // The unit aims 60 degrees down, the head looks 80 up (and the
        // mirror): the base is level, so the eye's pitch is the head's.
        for (unit, head) in [(-60.0_f32, 80.0_f32), (60.0, -80.0)] {
            let u = unit.to_radians();
            let aimed = RenderCamera { forward: [u.cos(), 0.0, u.sin()], ..retail() };
            let base = base_camera_in(&aimed, false, false, None);
            let eye = eye_at_pitch(&base, head);
            let pitch = eye.forward[2].asin().to_degrees();
            assert!((pitch - head).abs() < 0.01, "unit {unit}, head {head}: eye pitch {pitch}");
            assert_view_sane(&eye, [1.0, 0.0, 0.0], "unit and head");
            let eye = eye_at_pitch(&base_camera_in(&aimed, false, false, Some(0.0)), head);
            assert_view_sane(&eye, [1.0, 0.0, 0.0], "rig");
        }
    }

    #[test]
    fn a_composed_pitch_is_held_to_89_degrees() {
        for head in [89.5_f32, 90.0, -89.5, -90.0] {
            let eye = eye_at_pitch(&retail(), head);
            assert_view_sane(&eye, [1.0, 0.0, 0.0], &format!("head {head}"));
            let pitch = eye.forward[2].asin().to_degrees();
            assert!((pitch.abs() - 89.0).abs() < 0.01, "head {head}: {pitch}");
        }
        let eye = eye_at_pitch(&retail(), 80.0);
        assert!((eye.forward[2].asin().to_degrees() - 80.0).abs() < 0.01);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_eye_extent_is_its_own_size() {
        assert_eq!(DEFAULT_EXTENT, (2064, 2208));
        assert_eq!(eye_scale(DEFAULT_EXTENT), RenderScale::between((640, 480), (2064, 2208)).unwrap());
    }

    fn centre(p: [f32; 4]) -> [f32; 2] {
        [(p[0] + p[1]) * 0.5, (p[2] + p[3]) * 0.5]
    }

    #[test]
    fn the_hud_plane_has_the_disparity_of_a_surface_at_two_metres() {
        // Symmetric 45 degree eyes 64 mm apart, the head between them.
        let sym = [-45f32, 45.0, 45.0, -45.0].map(f32::to_radians);
        let head = (ID, [0.0; 3]);
        let left = hud_plane(&head, &(ID, [-0.032, 0.0, 0.0], sym)).unwrap();
        let right = hud_plane(&head, &(ID, [0.032, 0.0, 0.0], sym)).unwrap();
        // tan 45 = 1: a point at depth 2 m shifts by ipd / 2 / depth in clip units.
        let disparity = centre(left)[0] - centre(right)[0];
        assert!((disparity - 0.064 / hud_t().distance_m).abs() < 1e-5, "{disparity}");
        assert!(centre(left)[0] > 0.0 && centre(right)[0] < 0.0);
        // Same height, and the plane spans HUD_WIDTH_M at that distance.
        assert!((centre(left)[1] - centre(right)[1]).abs() < 1e-6);
        assert!(((left[1] - left[0]) - hud_t().width_m() / hud_t().distance_m).abs() < 1e-5);
        // It is head-locked: turn the head 90 degrees and the plane stays put in the view.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let turned = ([0.0, h, 0.0, h], [0.0; 3]);
        let eye = ([0.0, h, 0.0, h], [0.0, 0.0, 0.0], sym);
        let still = hud_plane(&turned, &eye).unwrap();
        let ahead = hud_plane(&head, &(ID, [0.0; 3], sym)).unwrap();
        for i in 0..4 {
            assert!((still[i] - ahead[i]).abs() < 1e-5);
        }
        // A plane behind the eye is not drawn.
        assert!(hud_plane(&([0.0, 1.0, 0.0, 0.0], [0.0; 3]), &(ID, [0.0; 3], sym)).is_none());
    }

    #[test]
    fn the_fit_puts_the_canvas_on_the_plane() {
        let p = HudPlacement { plane: [-0.2, 0.6, -0.3, 0.5], reticle: None, reticle_left: None, markers: None, pickup: None };
        let fit = p.fit([640.0, 480.0]);
        let to_clip = |x: f32, y: f32| [(x * fit[0] + fit[2]) / 320.0 - 1.0, 1.0 - (y * fit[1] + fit[3]) / 240.0];
        let tl = to_clip(0.0, 0.0);
        let br = to_clip(640.0, 480.0);
        assert!((tl[0] + 0.2).abs() < 1e-5 && (tl[1] - 0.5).abs() < 1e-5, "{tl:?}");
        assert!((br[0] - 0.6).abs() < 1e-5 && (br[1] + 0.3).abs() < 1e-5, "{br:?}");
    }

    #[test]
    fn the_reticle_stands_at_the_shots_landing_point_not_on_the_camera_ray() {
        let _g = base_lock();
        let cam = retail();
        let [l, r] = eyes(&cam, &pose());
        // The shot starts at the unit's eye, 0.1 below the camera, and its
        // assist bent it to the left of where the camera looks, 10 units out.
        let dir = norm([1.0, 0.1, -0.01]).unwrap();
        let shot = AimPoint { origin: [1.0, 2.0, 2.9], dir, distance: 10.0 };
        let world = shot.point().unwrap();
        for eye in [&l, &r] {
            let got = reticle_ndc(eye, &shot).unwrap();
            let want = project(eye, world);
            assert!((got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4, "{got:?} {want:?}");
            // On the camera's own ray at that distance it would stand elsewhere.
            let on_camera = reticle_ndc(eye, &AimPoint::along(&cam, 10.0)).unwrap();
            assert!((got[0] - on_camera[0]).abs() > 0.05, "{got:?} vs {on_camera:?}");
        }
        // The scope ring centres on the same point, so the reticle is at its centre.
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..cam };
        let rings = scopes_in(true, false, &narrow, &[l, r], &shot);
        for (eye, ring) in [l, r].iter().zip(rings) {
            assert_eq!(ring.unwrap().centre, reticle_ndc(eye, &shot).unwrap());
        }
        // The placements carry it to the HUD.
        let placed = hud_placements(&pose(), &cam, &[l, r], &shot);
        assert_eq!(placed[0].unwrap().reticle, reticle_ndc(&l, &shot));
    }

    #[test]
    fn the_aim_point_is_the_sims_or_the_stub_along_the_camera() {
        let _g = base_lock();
        let cam = retail();
        set_aim_point(None);
        let stub = aim_point(&cam);
        assert_eq!((stub.origin, stub.dir, stub.distance), (cam.position, [1.0, 0.0, 0.0], hud_t().aim_stub));
        let shot = AimPoint { origin: [0.0; 3], dir: [0.0, 1.0, 0.0], distance: f32::INFINITY };
        set_aim_point(Some(shot));
        assert_eq!(aim_point(&cam), shot, "a miss is the direction alone");
        assert_eq!(shot.point(), None);
        for bad in [
            AimPoint { distance: 0.0, ..shot },
            AimPoint { dir: [0.0; 3], ..shot },
            AimPoint { origin: [f32::NAN, 0.0, 0.0], ..shot },
        ] {
            set_aim_point(Some(bad));
            assert_eq!(aim_point(&cam).distance, hud_t().aim_stub, "{bad:?} is not a point");
        }
        set_aim_point(None);
    }

    #[test]
    fn the_reticles_converge_at_the_hit_distance() {
        let [l, r] = eyes(&retail(), &pose());
        let at = |d: f32| {
            let p = AimPoint::along(&retail(), d);
            (reticle_ndc(&l, &p).unwrap(), reticle_ndc(&r, &p).unwrap())
        };
        // On a hit 10 units (30.48 m) away the two rays cross there: the
        // left eye (32 mm to the left) sees it 32 mm to its right at that
        // depth, through the lens's own scale.
        let [xs, _, ox, _] = lens(fov()).unwrap();
        let depth = 10.0 * WORLD_UNIT_M;
        let (a, b) = at(10.0);
        let expect = |side: f32| xs * (side / depth) - ox;
        assert!((a[0] - expect(0.032)).abs() < 1e-4, "{a:?}");
        assert!((b[0] - expect(-0.032)).abs() < 1e-4, "{b:?}");
        // Nearer hits spread them further; a miss is the direction alone: no disparity.
        let (na, nb) = at(2.0);
        assert!((na[0] - nb[0]) > (a[0] - b[0]) * 4.0);
        let (ia, ib) = at(f32::INFINITY);
        assert!((ia[0] - ib[0]).abs() < 1e-6 && (ia[0] + ox).abs() < 1e-6, "{ia:?} {ib:?}");
        assert!((a[1] - b[1]).abs() < 1e-6);
    }

    /// The reticle is the hit point's own projection in each eye, at any
    /// range: no fixed depth, and the shot's ray, not the camera's (a shot
    /// starting off the camera and bent off its axis, as an assist bends it).
    #[test]
    fn the_reticle_is_the_hit_points_projection_in_each_eye_at_any_range() {
        let eyes = eyes(&retail(), &pose());
        let origin = [1.2, 1.9, 3.1];
        let dir = norm([1.0, 0.07, 0.04]).unwrap();
        for metres in [1.0f32, 10.0, 100.0] {
            let distance = metres / WORLD_UNIT_M;
            let aim = AimPoint { origin, dir, distance };
            let world = [0, 1, 2].map(|i| origin[i] + dir[i] * distance);
            for (n, eye) in eyes.iter().enumerate() {
                let got = reticle_ndc(eye, &aim).unwrap();
                let want = project(eye, world);
                assert!((got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4, "eye {n} at {metres} m: {got:?} vs {want:?}");
            }
            // Each eye sees the point where the other does not: the parallax is real.
            let (l, r) = (reticle_ndc(&eyes[0], &aim).unwrap(), reticle_ndc(&eyes[1], &aim).unwrap());
            assert!(l[0] > r[0], "{metres} m: left eye's point is right of the right eye's");
        }
    }

    #[test]
    fn a_left_weapon_gets_its_own_reticle_and_one_weapon_none() {
        let p = HudPlacement { plane: [-0.2, 0.2, -0.1, 0.1], reticle: Some([0.1, -0.05]), reticle_left: Some([0.0, -0.05]), markers: None, pickup: None };
        // Left of the first by 0.1 clip: 32 canvas px; same height.
        let by = p.left_reticle_offset([640.0, 480.0]).unwrap();
        assert!((by[0] + 32.0).abs() < 1e-4 && by[1].abs() < 1e-4, "{by:?}");
        assert_eq!(HudPlacement { reticle_left: None, ..p }.left_reticle_offset([640.0, 480.0]), None);
        set_aim_point_left(None);
        assert!(aim_point_left().is_none());
        let shot = AimPoint { origin: [0.0; 3], dir: [0.0, 1.0, 0.0], distance: 10.0 };
        set_aim_point_left(Some(shot));
        assert_eq!(aim_point_left(), Some(shot));
        set_aim_point_left(Some(AimPoint { distance: f32::NAN, ..shot }));
        assert!(aim_point_left().is_none(), "a point that is not a distance is none");
    }

    #[test]
    fn the_reticle_shift_lands_the_art_on_the_world_point() {
        let p = HudPlacement { plane: [-0.2, 0.2, -0.1, 0.1], reticle: Some([0.1, -0.05]), reticle_left: None, markers: None, pickup: None };
        // Right 0.1 clip is 32 canvas px; down 0.05 clip is 12 canvas px.
        let s = p.reticle_shift([640.0, 480.0]);
        assert!((s[0] - 32.0).abs() < 1e-4 && (s[1] - 12.0).abs() < 1e-4, "{s:?}");
        assert_eq!(HudPlacement { reticle: None, ..p }.reticle_shift([640.0, 480.0]), [0.0; 2]);
    }

    #[test]
    fn a_scope_zooms_inside_its_ring_only() {
        let eye = eye_camera(&retail(), (ID, [0.0; 3], fov()));
        let base = retail();
        assert_eq!(zoom_of(&RenderCamera { fov: zoom_reference_fov(), ..base }), 1.0);
        let zoom = zoom_of(&RenderCamera { fov: zoom_reference_fov() / 4.0, ..base });
        assert!(zoom > 4.0 && zoom < 4.5, "{zoom}");
        let s = scope(&eye, &base, 4.0).unwrap();
        assert!(scope(&eye, &base, 1.0).is_none());
        let aim = norm(base.forward).unwrap();
        // The aim direction is the ring's centre and stays there zoomed.
        let c = seen(&eye, Some(&s), aim).unwrap();
        assert!((c[0] - s.centre[0]).abs() < 1e-5 && (c[1] - s.centre[1]).abs() < 1e-5);
        // A direction 0.05 rad to the side inside the ring: its offset from the centre x 4.
        let side = |a: f32| norm([a.cos(), -a.sin(), 0.0]).unwrap();
        let plain = seen(&eye, None, side(0.05)).unwrap();
        let zoomed = seen(&eye, Some(&s), side(0.05)).unwrap();
        assert!(((zoomed[0] - c[0]) - 4.0 * (plain[0] - c[0])).abs() < 1e-4, "{plain:?} {zoomed:?}");
        // A direction outside the ring (0.6 rad) is the unzoomed eye's.
        assert!(!s.contains(seen(&eye, None, side(0.6)).unwrap()));
        assert_eq!(seen(&eye, Some(&s), side(0.6)), seen(&eye, None, side(0.6)));
        // The scope's camera is the eye's with only the lens changed.
        let cam = s.camera(&eye);
        assert_eq!((cam.position, cam.forward, cam.up), (eye.position, eye.forward, eye.up));
        assert_ne!(cam.projection_xy, eye.projection_xy);
    }

    #[test]
    fn the_scope_ring_is_an_ellipse_in_texels_and_its_box() {
        let eye = eye_camera(&retail(), (ID, [0.0; 3], fov()));
        let s = scope(&eye, &retail(), 4.0).unwrap();
        let (ring, [x, y, w, h]) = s.texels((1920, 1920)).unwrap();
        // The ring's centre, texels y down, and the radii from the lens.
        assert!((ring[0] - (s.centre[0] * 0.5 + 0.5) * 1920.0).abs() < 1e-2);
        assert!((ring[1] - (0.5 - s.centre[1] * 0.5) * 1920.0).abs() < 1e-2);
        assert!((ring[2] - s.radius[0] * 960.0).abs() < 1e-2 && ring[2] > 0.0);
        // The box holds the ellipse, to the whole texel.
        assert!(x as f32 <= ring[0] - ring[2] && (x + w) as f32 >= ring[0] + ring[2]);
        assert!(y as f32 <= ring[1] - ring[3] && (y + h) as f32 >= ring[1] + ring[3]);
        assert!(w <= (2.0 * ring[2]) as u32 + 2 && h <= (2.0 * ring[3]) as u32 + 2);
        // A ring off the target has no box; one on its edge is clamped.
        let off = Scope { centre: [3.0, 0.0], ..s };
        assert_eq!(off.texels((1920, 1920)), None);
        let edge = Scope { centre: [1.0, 0.0], ..s }.texels((1920, 1920)).unwrap().1;
        assert_eq!(edge[0] + edge[2], 1920);
    }

    #[test]
    fn each_eye_has_a_scope_only_while_zoomed() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let inf = f32::INFINITY;
        let unzoomed = RenderCamera { fov: zoom_reference_fov(), ..base };
        assert_eq!(scopes_in(true, false, &unzoomed, &pair, &AimPoint::along(&base, inf)), [None, None]);
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..base };
        let [l, r] = scopes_in(true, false, &narrow, &pair, &AimPoint::along(&base, inf));
        let (l, r) = (l.unwrap(), r.unwrap());
        // Both rings are about the aim ray's direction, which the eyes
        // place alike (it is at infinity), through the same lens.
        assert!((l.centre[0] - r.centre[0]).abs() < 1e-5 && (l.zoom - r.zoom).abs() < 1e-6);
        assert!(l.zoom > 4.0 && l.zoom < 4.5);
    }

    /// A narrowed camera (a narrower field-of-view row, a vehicle) draws
    /// no ring unless retail's zoom level says the weapon is zoomed, and a
    /// cinematic draws none either.
    #[test]
    fn no_scope_when_unzoomed_or_in_a_cinematic() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..base };
        assert_eq!(scopes_in(false, false, &narrow, &pair, &AimPoint::along(&base, 30.0)), [None, None], "narrow field, not zoomed");
        assert_eq!(scopes_in(true, true, &narrow, &pair, &AimPoint::along(&base, 30.0)), [None, None], "cinematic");
        assert!(scopes_in(true, false, &narrow, &pair, &AimPoint::along(&base, 30.0)).iter().all(Option::is_some));
    }

    /// The ring is centred on the reticle's world point in each eye, so
    /// the reticle sits at its centre and the zoom does not move it.
    #[test]
    fn the_ring_centres_on_the_reticle_in_both_eyes() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..base };
        let rings = scopes_in(true, false, &narrow, &pair, &AimPoint::along(&base, 30.0));
        for (eye, ring) in pair.iter().zip(rings) {
            let ring = ring.unwrap();
            let at = reticle_ndc(eye, &AimPoint::along(&base, 30.0)).unwrap();
            assert_eq!(ring.centre, at);
            let zoomed = ring.camera(eye);
            let seen = reticle_ndc(&zoomed, &AimPoint::along(&base, 30.0)).unwrap();
            assert!((seen[0] - at[0]).abs() < 1e-4 && (seen[1] - at[1]).abs() < 1e-4);
        }
        // The two eyes' rings differ by the disparity at that distance.
        let [l, r] = rings.map(|s| s.unwrap().centre[0]);
        assert!((l - r).abs() > 1e-4);
    }

    /// The lens is 18 degrees across, centred on the hand's ray (off the
    /// camera's own) in each eye: a direction 8 degrees from the ray is in
    /// it, one 10 degrees out is not, the world stays at full brightness
    /// inside and falls to `SCOPE_DIM` well outside, and the aim point
    /// stays where it is through the lens.
    #[test]
    fn the_lens_follows_the_hand_ray_in_each_eye() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..base };
        // The hand's ray, 5 degrees off the camera's forward, hit at 20 units.
        let turn = |deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            AimPoint { origin: base.position, dir: [c, s, 0.0], distance: 20.0 }
        };
        let aim = turn(5.0);
        let rings = scopes_in(true, false, &narrow, &pair, &aim);
        for (eye, ring) in pair.iter().zip(rings) {
            let ring = ring.unwrap();
            assert_eq!(ring.centre, reticle_ndc(eye, &aim).unwrap(), "centred on the aim point");
            for deg in [5.0 - 8.0, 5.0 + 8.0] {
                let p = reticle_ndc(eye, &turn(deg)).unwrap();
                assert!(ring.contains(p), "{deg} degrees is 8 from the ray: inside");
                assert_eq!(ring.brightness(p), 1.0);
            }
            for deg in [5.0 - 10.0, 5.0 + 10.0] {
                assert!(!ring.contains(reticle_ndc(eye, &turn(deg)).unwrap()), "{deg} degrees is 10 from the ray: outside");
            }
            let far = ring.brightness(reticle_ndc(eye, &turn(5.0 + 40.0)).unwrap());
            assert!((far - scope_t().dim).abs() < 1e-6, "{far}");
            let through = reticle_ndc(&ring.camera(eye), &aim).unwrap();
            assert!((through[0] - ring.centre[0]).abs() < 1e-4 && (through[1] - ring.centre[1]).abs() < 1e-4);
        }
        // Moving the hand moves the lens with it.
        let moved = scopes_in(true, false, &narrow, &pair, &turn(-5.0));
        assert!((moved[0].unwrap().centre[0] - rings[0].unwrap().centre[0]).abs() > 0.1);
    }

    /// The label names the magnification: a whole number to the tenth is
    /// shown whole, anything else with one decimal.
    #[test]
    fn the_zoom_label_names_the_magnification() {
        for (zoom, label) in [(2.0, "2x"), (2.03, "2x"), (3.0, "3x"), (4.0, "4x"), (5.96, "6x"), (8.0, "8x"), (10.0, "10x"), (2.5, "2.5x"), (1.66, "1.7x")] {
            assert_eq!(zoom_label(zoom), label, "x{zoom}");
        }
        // What a narrowed retail camera reads as: a quarter field is about 4x.
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..retail() };
        assert!(["4x", "4.1x", "4.2x", "4.3x", "4.4x"].contains(&zoom_label(zoom_of(&narrow)).as_str()), "{}", zoom_label(zoom_of(&narrow)));
    }

    /// The label's box is inside the lens at its lower-right rim, in each
    /// eye, for the widest label (three characters of about 0.55 heights).
    #[test]
    fn the_label_stands_inside_the_lens_at_its_rim() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..base };
        let size = [1920.0, 1920.0];
        for ring in scopes_in(true, false, &narrow, &pair, &AimPoint::along(&base, 30.0)) {
            let ring = ring.unwrap();
            let ([right, bottom], height) = ring.label_box(size);
            let width = 3.0 * 0.55 * height;
            let centre = [(ring.centre[0] * 0.5 + 0.5) * size[0], (0.5 - ring.centre[1] * 0.5) * size[1]];
            let half = [ring.radius[0] * 0.5 * size[0], ring.radius[1] * 0.5 * size[1]];
            for (x, y) in [(right, bottom), (right - width, bottom), (right, bottom - height), (right - width, bottom - height)] {
                let (dx, dy) = ((x - centre[0]) / half[0], (y - centre[1]) / half[1]);
                assert!(dx * dx + dy * dy < 1.0, "corner ({dx}, {dy}) is outside the lens");
            }
            assert!(right > centre[0] && bottom > centre[1], "lower right of the aim point");
            assert!(height > 0.0 && (height - scope_t().label_height * half[1]).abs() < 1e-3);
        }
    }

    /// The brightness eases from 1 at the lens's edge to the dim level
    /// without a step, and never goes under it.
    #[test]
    fn the_dimming_eases_in_outside_the_lens() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let narrow = RenderCamera { fov: zoom_reference_fov() / 4.0, ..base };
        let ring = scopes_in(true, false, &narrow, &pair, &AimPoint::along(&base, 30.0))[0].unwrap();
        let mut prev = 1.0;
        for i in 0..=400 {
            let r = 1.0 + i as f32 * 0.005;
            let b = ring.brightness([ring.centre[0] + ring.radius[0] * r, ring.centre[1]]);
            assert!(b <= prev + 1e-6 && prev - b < 0.05 && b >= scope_t().dim - 1e-6, "{r}: {prev} -> {b}");
            prev = b;
        }
        assert!((prev - scope_t().dim).abs() < 1e-6, "{prev}");
    }

    /// In a cinematic the eyes ride the game camera: its position and
    /// orientation, offset by the IPD only, whatever the head does.
    #[test]
    fn a_cinematic_draws_the_game_camera_for_both_eyes() {
        let _scale = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let game = retail();
        // The head turned 90 degrees about +Y and moved 1 m up: ignored.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let mut p = pose();
        p.head = ([0.0, h, 0.0, h], [0.0, 1.0, 0.0]);
        p.eyes = [(p.head.0, [0.0, 1.0, 0.032], fov()), (p.head.0, [0.0, 1.0, -0.032], fov())];
        let pair = eyes_in(&game, &p, true);
        let [l, r] = pair;
        for e in &pair {
            assert_eq!((e.forward, e.up), (game.forward, game.up), "the game camera's orientation");
            assert!((e.position[2] - game.position[2]).abs() < 1e-6 && (e.position[0] - game.position[0]).abs() < 1e-6);
            assert_eq!(e.projection(), game.projection(), "the director's field of view");
        }
        // 64 mm apart along the game camera's right axis (-y).
        assert!(((l.position[1] - r.position[1]).abs() * WORLD_UNIT_M - 0.064).abs() < 1e-5);
        // Outside a cinematic the tracked eyes carry the head.
        assert_ne!(eyes_in(&game, &p, false)[0].forward, game.forward);
        // An unturned head with the same eye separation gives the same pair.
        let mut q = p;
        q.head = (ID, [0.0; 3]);
        q.eyes = pose().eyes;
        let alike = eyes_in(&game, &q, true);
        assert_eq!((alike[0].position, alike[1].position), (pair[0].position, pair[1].position));
    }

    #[test]
    fn a_panel_keeps_the_authored_lens_and_centres_the_baseline() {
        let mut p = pose();
        // Different lens centres and a tracking origin off the eye midpoint.
        p.eyes[0].2 = [-1.1, 0.7, 0.85, -0.75];
        p.eyes[1].2 = [-0.7, 1.1, 0.75, -0.85];
        p.head.1 = [0.1, 0.15, 0.2];
        let shot = RenderCamera {
            forward: [0.0, 0.0, 1.0], up: [-1.0, 0.0, 0.0],
            projection_xy: Some([1.3, 1.6, 0.04, -0.07]), ..retail()
        };
        let [left, right] = cinematic_eyes(&shot, &p);
        assert_eq!(left.forward, shot.forward, "no gameplay pitch clamp");
        assert!(left.position[1] > shot.position[1] && right.position[1] < shot.position[1]);
        let centre = [0, 1, 2].map(|i| 0.5 * (left.position[i] + right.position[i]));
        assert_eq!(centre, shot.position);
        for eye in [left, right] {
            assert_eq!(eye.projection(), shot.projection());
            assert_eq!(seen(&eye, None, shot.forward), seen(&shot, None, shot.forward));
        }
        p.eyes[1].1[0] = f32::NAN;
        assert_eq!(cinematic_eyes(&shot, &p), [shot; 2]);
    }

    #[test]
    fn a_panel_without_explicit_lens_terms_gathers_its_whole_viewport() {
        let shot = RenderCamera { projection_xy: None, fov: 1.7, ..retail() };
        let pair = cinematic_eyes(&shot, &pose());
        let cull = cover(&pair);
        for eye in pair {
            for corner in [[-1.0, 1.0], [1.0, -1.0]] {
                let (origin, dir) = eye.ray(corner);
                let ndc = project(&cull, axpy(20.0, dir, origin));
                assert!(ndc.iter().all(|v| v.abs() <= 1.00001), "{ndc:?}");
            }
        }
    }

    #[test]
    fn panel_insets_line_up_with_the_viewers_asymmetric_eye_windows() {
        // A 2:1 horizontal split, top quarter to bottom three quarters.
        let eye = [-2.0f32, 1.0, 1.5, -0.5].map(f32::atan);
        let patch = [-0.5f32, 0.5, 1.0, 0.0].map(f32::atan);
        let rect = panel_inset_rect(eye, patch);
        for (got, want) in rect.into_iter().zip([0.5, 0.25, 1.0 / 3.0, 0.5]) {
            assert!((got - want).abs() < 1e-6, "{rect:?}");
        }
        assert_eq!(panel_inset_rect(eye, eye), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(panel_inset_rect([0.0; 4], patch), [0.0, 0.0, 1.0, 1.0]);
    }

    fn cue(world: [f32; 3], occluded: bool) -> PickupCue {
        PickupCue { object: 0xe0a1_0042, kind: 1, world, occluded, prompt: "Hold X to pick up SMG".into(), label: None }
    }

    /// The bracket stands where each eye sees the item's world point: the
    /// eyes part by the disparity of an item 3 units ahead, and a pixel
    /// of the canvas maps back to the clip position.
    #[test]
    fn the_pickup_bracket_stands_at_the_items_point_in_each_eye() {
        let _guard = base_lock();
        let base = retail();
        let pair = eyes(&base, &pose());
        let world = AimPoint::along(&base, 3.0).point().unwrap();
        set_hud(hud_placements(&pose(), &base, &pair, &AimPoint::along(&base, 30.0)));
        set_pickup(Some(cue(world, false)));
        place_pickup(&pair, CueFacts::default());
        let drawn = pickup_drawn();
        assert_eq!(drawn.hidden, None);
        let [l, r] = drawn.ndc.map(|n| n.expect("in front of both eyes"));
        assert_eq!(Some(l), direction_ndc(&pair[0], world, [0.0; 3], 0.0));
        assert_eq!(Some(r), direction_ndc(&pair[1], world, [0.0; 3], 0.0));
        assert!(l[0] > r[0], "the left eye sees a near item right of where the right eye does: {l:?} {r:?}");
        let canvas = [640.0, 480.0];
        for (i, want) in [l, r].into_iter().enumerate() {
            let p = lock().hud[i].unwrap();
            let at = p.pickup_at(canvas).unwrap();
            assert!((at[0] / 640.0 * 2.0 - 1.0 - want[0]).abs() < 1e-5 && (1.0 - at[1] / 480.0 * 2.0 - want[1]).abs() < 1e-5);
        }
        // Behind the eyes: no bracket, and it says why.
        set_pickup(Some(cue([-50.0, 0.0, 0.0], false)));
        place_pickup(&pair, CueFacts::default());
        assert_eq!(pickup_drawn().hidden, Some("behind"));
        assert!(lock().hud.iter().flatten().all(|p| p.pickup.is_none()));
    }

    /// A UI screen, a fade, a zoom and a wall each hide the bracket at
    /// once; nothing set draws none; the cue comes back with the facts.
    #[test]
    fn the_pickup_bracket_hides_under_ui_fade_zoom_and_a_wall() {
        let _guard = base_lock();
        let base = retail();
        let pair = eyes(&base, &pose());
        let world = AimPoint::along(&base, 3.0).point().unwrap();
        let hidden = |c: Option<PickupCue>, facts: CueFacts| {
            set_hud(hud_placements(&pose(), &base, &pair, &AimPoint::along(&base, 30.0)));
            set_pickup(c);
            place_pickup(&pair, facts);
            let shown = lock().hud.iter().flatten().any(|p| p.pickup.is_some());
            (pickup_drawn().hidden, shown)
        };
        let on = CueFacts::default();
        assert_eq!(hidden(Some(cue(world, false)), on), (None, true));
        assert_eq!(hidden(Some(cue(world, false)), CueFacts { ui: true, ..on }), (Some("ui"), false));
        assert_eq!(hidden(Some(cue(world, false)), CueFacts { fade: true, ..on }), (Some("fade"), false));
        assert_eq!(hidden(Some(cue(world, false)), CueFacts { zoom: true, ..on }), (Some("zoom"), false));
        assert_eq!(hidden(Some(cue(world, true)), on), (Some("occluded"), false));
        assert_eq!(hidden(None, on), (None, false), "no candidate, no bracket");
        // A UI screen over a zoom says ui: the first rule.
        assert_eq!(hidden(Some(cue(world, true)), CueFacts { ui: true, fade: true, zoom: true }).0, Some("ui"));
        // Non-finite points are not kept.
        set_pickup(Some(cue([f32::NAN, 0.0, 0.0], false)));
        assert_eq!(pickup(), None);
    }

    #[test]
    fn a_marker_stands_at_its_world_direction_per_eye() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let canvas = [640.0, 480.0];
        let place = |p: &HudPlacement, centre: [f32; 2]| {
            let fit = p.fit(canvas);
            let s = p.marker_shift(canvas, centre).unwrap();
            // Where the marker ends up, back in the eye's clip space.
            [
                (centre[0] * fit[0] + fit[2] + s[0]) / canvas[0] * 2.0 - 1.0,
                1.0 - (centre[1] * fit[1] + fit[3] + s[1]) / canvas[1] * 2.0,
            ]
        };
        let placements = hud_placements(&pose(), &base, &pair, &AimPoint::along(&base, 30.0));
        // A marker the game drew 100 canvas pixels right of the centre.
        let centre = [420.0, 240.0];
        let ndc = [centre[0] / 640.0 * 2.0 - 1.0, 0.0];
        let (origin, dir) = base.ray(ndc);
        for (i, p) in placements.iter().enumerate() {
            let p = p.unwrap();
            let want = direction_ndc(&pair[i], origin, dir, f32::INFINITY).unwrap();
            let got = place(&p, centre);
            assert!((got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4, "{got:?} {want:?}");
        }
        // The world direction holds as the head turns: a head yawed
        // sees it elsewhere than the unturned head does, as the world is.
        let (s, c) = (0.15f32.sin(), 0.15f32.cos());
        let turned = ImmersivePose {
            eyes: [([0.0, s, 0.0, c], [-0.032, 0.0, 0.0], fov()), ([0.0, s, 0.0, c], [0.032, 0.0, 0.0], fov())],
            ..pose()
        };
        let after = hud_placements(&turned, &base, &eyes(&base, &turned), &AimPoint::along(&base, 30.0))[0].unwrap();
        let before = placements[0].unwrap();
        assert!((place(&after, centre)[0] - place(&before, centre)[0]).abs() > 0.1);
        // A marker at the retail centre is where the aim ray is seen.
        let at_aim = place(&before, [320.0, 240.0]);
        let aim = reticle_ndc(&pair[0], &AimPoint::along(&base, f32::INFINITY)).unwrap();
        assert!((at_aim[0] - aim[0]).abs() < 1e-4 && (at_aim[1] - aim[1]).abs() < 1e-4);
    }

    #[test]
    fn a_marker_at_the_views_edge_or_without_a_view_stays_on_the_plane() {
        let base = retail();
        let pair = eyes(&base, &pose());
        let p = hud_placements(&pose(), &base, &pair, &AimPoint::along(&base, 30.0))[0].unwrap();
        let canvas = [640.0, 480.0];
        // An arrow the game pinned to the edge: outside `MARKER_INNER`.
        assert_eq!(p.marker_shift(canvas, [636.0, 240.0]), None);
        assert_eq!(p.marker_shift(canvas, [320.0, 4.0]), None);
        assert!(p.marker_shift(canvas, [330.0, 250.0]).is_some());
        assert_eq!(HudPlacement { markers: None, ..p }.marker_shift(canvas, [330.0, 250.0]), None);
    }

    #[test]
    fn the_menu_camera_smooths_a_30_hz_sample_and_snaps_at_cuts() {
        let mut smoothing = MenuCamera::default();
        let start = timeline::host_clock::Instant::now();
        let first = retail();
        let next = RenderCamera { position: [2.0, 2.0, 3.0], ..first };
        assert_eq!(smoothing.sample(Some((start, first)), 5, false), Some(first));
        let next_at = start + std::time::Duration::from_millis(33);
        let drawn = smoothing.sample(Some((next_at, next)), 5, false).unwrap();
        assert!((1.45..1.55).contains(&drawn.position[0]));
        assert_eq!(smoothing.sample(Some((next_at, next)), 6, true), Some(next));
        assert_eq!(smoothing.sample(None, 6, false), None);
        assert_eq!(smoothing.sample(Some((next_at, first)), 6, false), Some(first));
    }

    #[test]
    fn the_theatre_covers_short_gaps_between_director_shots() {
        let mut theatre = Theatre::OFF;
        assert!(!theatre.step(false, 0.0));
        assert!(theatre.step(true, 1.0));
        assert!(theatre.step(false, 1.5));
        assert!(theatre.step(true, 1.6));
        assert!(theatre.step(false, 2.0));
        assert!(theatre.step(false, 2.0 + THEATRE_HOLD_S - 0.001));
        assert!(!theatre.step(false, 2.0 + THEATRE_HOLD_S));
    }

    #[test]
    fn a_movie_overrides_the_tracked_menu_and_releases_it_on_stop_or_reset() {
        let _guard = base_lock();
        let _scale = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut tuning = vr_tuning::VrTuning::default();
        tuning.menu.panel = false;
        vr_tuning::set(tuning);
        set_cinematic(false);
        set_menu(true);
        let now = timeline::host_clock::Instant::now();
        let mut sample = Sample {
            draw_pose: pose(), local_pose: pose(), extent: DEFAULT_EXTENT, encoded: DEFAULT_EXTENT,
            generation: 0, overscan_degrees: 12.0, received_at: now, inset: None,
        };
        set_sample(Some(sample));
        set_movie(true);
        let film = latch_for_draw(false, true).unwrap();
        let pair = pose_eyes(&retail(), &pose());
        set_movie(false);
        let menu = latch_for_draw(false, true).unwrap();
        set_movie(true);
        set_menu(false);
        let intro = latch_for_draw(false, false).unwrap();
        // A fresh LOCAL space is not a 180-degree head turn.
        sample.received_at += std::time::Duration::from_millis(10);
        sample.draw_pose.epoch = 1;
        sample.local_pose.epoch = 1;
        sample.draw_pose.head.0 = [0.0, 1.0, 0.0, 0.0];
        set_sample(Some(sample));
        let speed = head_angular_speed();
        set_sample(None);
        vr_tuning::reset();
        assert!(film.cinematic && !film.main_menu);
        assert_eq!(pair, cinematic_eyes(&retail(), &pose()));
        assert!(!menu.cinematic && menu.main_menu);
        assert!(intro.cinematic && !intro.main_menu);
        assert!(!movie(), "the next headset must not inherit a movie");
        assert_eq!(speed, 0.0);
    }

    #[test]
    fn only_the_main_menu_world_view_uses_tracked_eyes() {
        let _guard = base_lock();
        let _scale = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_cinematic(false);
        set_rig(Some(1.0));
        set_chase(true);
        set_sample(Some(Sample {
            draw_pose: pose(),
            local_pose: pose(),
            extent: DEFAULT_EXTENT,
            encoded: DEFAULT_EXTENT,
            generation: 0,
            overscan_degrees: 12.0,
            received_at: timeline::host_clock::Instant::now(),
            inset: None,
        }));
        set_menu(true);
        set_cinematic(true);
        assert!(main_menu(), "the world scene must carry the menu stamp");
        let panel = latch_for_draw(true, true).unwrap();
        assert!(!panel.main_menu && panel.cinematic, "the main menu is a panel, drawn flat, by default");
        let camera = RenderCamera { forward: [0.8, 0.0, 0.6], up: [-0.6, 0.0, 0.8], ..retail() };
        assert_eq!(pose_eyes(&camera, &pose()), cinematic_eyes(&camera, &pose()));
        assert_eq!(drawn_eyes(&camera, &pose()), cinematic_eyes(&camera, &pose()));
        let mut tuning = vr_tuning::VrTuning::default();
        tuning.menu.panel = false;
        vr_tuning::set(tuning);
        let drawn = latch_for_draw(true, true).unwrap();
        let gathered = pose_eyes(&camera, &pose());
        vr_tuning::reset();
        assert!(drawn.main_menu, "the menu owns the pointer and draws immersive");
        assert!(!drawn.cinematic);
        assert_eq!(base_camera(&camera), camera, "the gather uses the director");
        let base = drawn_base_camera(&camera);
        assert_eq!(base, camera, "the draw uses the director");
        assert_eq!(gathered, eyes(&camera, &pose()));
        assert_eq!(drawn_eyes(&base, &pose()), eyes(&camera, &pose()));
        assert!(latch_for_draw(false, false).unwrap().cinematic, "loading stays floating");
        set_menu(false);
        set_cinematic(false);
        assert!(latch_for_draw(false, true).unwrap().cinematic, "a queued menu scene stays on its panel");
        let pause = latch_for_draw(true, false).unwrap();
        assert!(pause.cinematic, "Pause stays floating");
        assert!(!pause.main_menu);
        set_cinematic(true);
        assert!(latch_for_draw(false, false).unwrap().cinematic, "a cutscene stays floating");
        set_cinematic(false);
        let play = latch_for_draw(false, false).unwrap();
        assert!(!play.cinematic && !play.main_menu);
        assert!(drawn.main_menu && pause.cinematic, "readback keeps its own draw's mode");
        set_chase(false);
        set_rig(None);
        set_sample(None);
        assert!(latch_for_draw(true, true).is_none());
    }

    /// The late latch takes the newest pose of the same shape, keeps the
    /// first latch's mode, and keeps its own sample when the newest would
    /// change the eyes' size or projection or when there is none.
    #[test]
    fn the_late_latch_takes_the_newest_pose_of_the_same_shape() {
        let sample = |id: u64| Sample {
            draw_pose: ImmersivePose { id, ..pose() },
            local_pose: ImmersivePose { id, ..pose() },
            extent: DEFAULT_EXTENT,
            encoded: DEFAULT_EXTENT,
            generation: 3,
            overscan_degrees: 12.0,
            received_at: timeline::host_clock::Instant::now(),
            inset: None,
        };
        let first = timeline::host_clock::Instant::now();
        let drawn = Drawn {
            sample: sample(7),
            at: first,
            cinematic: true,
            main_menu: false,
            #[cfg(feature = "gpu")]
            warped: None,
            #[cfg(feature = "gpu")]
            layout: None,
        };
        let later = first + std::time::Duration::from_millis(3);
        let late = newer_draw(drawn, Some(sample(9)), later);
        assert_eq!(late.sample.local_pose.id, 9, "the newest pose");
        assert_eq!(late.sample.draw_pose.id, 9);
        assert!(late.cinematic && !late.main_menu, "the first latch's mode");
        assert_eq!(late.at, later, "latched at the last read");
        let resized = Sample { extent: (DEFAULT_EXTENT.0 + 2, DEFAULT_EXTENT.1), ..sample(10) };
        assert_eq!(newer_draw(drawn, Some(resized), later).sample.local_pose.id, 7, "a new size waits for the next draw");
        let reprojected = Sample { generation: 4, ..sample(11) };
        assert_eq!(newer_draw(drawn, Some(reprojected), later).sample.local_pose.id, 7, "a new projection waits too");
        let mut recentered = sample(7);
        recentered.local_pose.epoch = 1;
        recentered.draw_pose.epoch = 1;
        let latched = newer_draw(drawn, Some(recentered), later);
        assert_eq!(latched.sample.local_pose.epoch, 1, "a recenter can reuse the pose id");
        assert_eq!(latched.sample.draw_pose.epoch, 1);
        let kept = newer_draw(drawn, None, later);
        assert_eq!((kept.sample.local_pose.id, kept.at), (7, later), "no sample: the drawn one stays");
        // A reconnected headset's lower id is still the newer sample.
        assert_eq!(newer_draw(drawn, Some(sample(2)), later).sample.local_pose.id, 2);
    }

    #[test]
    fn a_floating_draw_has_no_hud_placement() {
        let _guard = base_lock();
        set_sample(None);
        assert_eq!(hud_placement(), None);
        let p = HudPlacement { plane: [-0.2, 0.2, -0.1, 0.1], reticle: None, reticle_left: None, markers: None, pickup: None };
        set_hud([Some(p), None]);
        set_eye(Some(0));
        assert_eq!(hud_placement(), Some(p));
        set_eye(Some(1));
        assert_eq!(hud_placement(), None);
        set_eye(Some(0));
        let game = retail();
        let pair = eyes(&game, &pose());
        set_scopes(pair.map(|eye| scope(&eye, &game, 2.0)));
        assert!(eye_scope().is_some());
        set_pickup(Some(cue([4.0, 2.0, 3.0], false)));
        place_pickup(&pair, CueFacts::default());
        assert_ne!(pickup_drawn(), PickupDrawn::NONE);
        clear_gameplay_overlays();
        assert_eq!(hud_placement(), None);
        assert_eq!(eye_scope(), None);
        assert_eq!(pickup_drawn(), PickupDrawn::NONE);
        set_pickup(None);
        set_sample(None);
        assert_eq!(hud_placement(), None);
    }

    /// The HUD is its own layer unless a fade, a UI screen or a scope draws,
    /// or the frame has no game view.
    #[test]
    fn the_hud_is_a_layer_unless_a_fade_the_ui_a_scope_or_no_view_draws() {
        let game = LayerFacts { game_view: true, ..Default::default() };
        assert_eq!(layers_for(game), Layered { hud: true, fp: false });
        for facts in [
            LayerFacts { fade: true, ..game },
            LayerFacts { ui: true, ..game },
            LayerFacts { scope: true, ..game },
            LayerFacts::default(),
        ] {
            assert_eq!(layers_for(facts), Layered::NONE, "{facts:?}");
        }
    }

    /// The layers a walk sets are the newest draw's until the next walk, even
    /// after the walk ends.
    #[test]
    fn the_layers_of_a_draw_outlast_its_walk() {
        set_layered(Layered { hud: true, fp: false });
        assert_eq!(layered(), Layered { hud: true, fp: false });
        end_layered();
        assert_eq!(layered(), Layered::NONE);
        assert_eq!(last_layered(), Layered { hud: true, fp: false });
        set_layered(Layered::NONE);
        assert_eq!(last_layered(), Layered::NONE);
    }

    /// A readback's HUD rows are the answer's, once, and only inside it.
    #[test]
    fn an_answers_hud_is_taken_once_inside_the_answer() {
        assert_eq!(take_answered_hud(), None);
        answering_hud(Some(vec![1, 2, 3]), || {
            assert_eq!(take_answered_hud(), Some(vec![1, 2, 3]));
            assert_eq!(take_answered_hud(), None);
        });
        assert_eq!(take_answered_hud(), None);
    }

    /// A stage's planned camera is the eye's while an eye walks.
    #[test]
    fn a_planned_camera_is_the_walking_eyes_while_an_eye_walks() {
        let planned = RenderCamera { fov: 1.0, ..eyes_test_camera() };
        let eye = RenderCamera { fov: 1.8, ..planned };
        set_walk_camera(None);
        assert_eq!(walk_camera_or(planned), planned);
        set_walk_camera(Some(eye));
        assert_eq!(walk_camera_or(planned), eye);
        set_walk_camera(None);
        assert_eq!(walk_camera_or(planned), planned);
    }

    /// A two-eye draw gives its walks both eyes and a number of its own;
    /// outside it the planned camera stands alone.
    #[test]
    fn a_two_eye_draw_plans_from_both_eyes_under_one_number() {
        let planned = eyes_test_camera();
        let eyes = [RenderCamera { position: [0.0, 0.03, 0.0], ..planned }, RenderCamera { position: [0.0, -0.03, 0.0], ..planned }];
        let first = begin_eye_draw(eyes, true);
        assert_eq!(walk_eyes(), Some(WalkEyes { eyes, draw: first, cover: cover(&eyes), cull: Some(cull_cover(&eyes, current_margin())), margin: current_margin() }));
        assert_eq!(sights_or(planned), eyes.to_vec());
        assert_eq!(walk_cover_or(planned), cover(&eyes));
        end_eye_draw();
        assert_eq!(walk_eyes(), None);
        assert_eq!(sights_or(planned), vec![planned]);
        assert_eq!(walk_cover_or(planned), planned);
        let second = begin_eye_draw(eyes, true);
        end_eye_draw();
        assert!(second > first, "every draw is numbered anew");
    }

    fn eyes_test_camera() -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

    /// Both eyes' four corner rays, at every depth from the near plane out,
    /// lie inside the cover and inside the cull cover, with the eyes' fields
    /// asymmetric and set apart by the IPD.
    #[test]
    fn the_cover_holds_both_asymmetric_eye_frusta_to_their_corners() {
        use crate::cull::Frustum;
        use crate::world::Aabb;
        let _g = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        frame_types::world_scale::set(1.0);
        let mut pose = pose();
        // The right eye's field is the left's mirrored: the two differ.
        let [l, r, u, d] = fov();
        pose.eyes[1].2 = [-r, -l, u, d];
        let pair = eyes(&retail(), &pose);
        let tiny = |p: [f32; 3]| Aabb { min: p.map(|v| v - 0.001), max: p.map(|v| v + 0.001) };
        let (cover, cull) = (cover(&pair), cull_cover(&pair, 0.0));
        for (n, e) in pair.iter().enumerate() {
            for ndc in [[-0.999, -0.999], [0.999, -0.999], [-0.999, 0.999], [0.999, 0.999]] {
                let (o, dir) = e.ray(ndc);
                for t in [e.near * 1.01, 0.5, 5.0, 100.0] {
                    let b = tiny(axpy(t, dir, o));
                    for (name, c) in [("cover", &cover), ("cull", &cull)] {
                        assert!(Frustum::from_view_projection(&c.view_projection()).may_see(&b), "{name} holds eye {n} at {ndc:?} {t}");
                        assert!(Frustum::sides(&c.view_projection()).may_see(&b), "{name} sides hold eye {n} at {ndc:?} {t}");
                    }
                }
            }
        }
    }

    /// The reprojection margin is the head's angular speed times the
    /// latency, within the tuning's floor and ceiling; the speed is read
    /// from the head's turn between samples and held at its peak.
    #[test]
    fn the_margin_grows_with_angular_speed_within_its_floor_and_ceiling() {
        let t = vr_tuning::Cull { latency_ms: 100.0, floor_deg: 2.0, ceiling_deg: 25.0 };
        let deg = |m: f32| m.to_degrees();
        assert!((deg(reprojection_margin(0.0, &t)) - 2.0).abs() < 1e-3, "at rest the floor");
        // 100 deg/s over 100 ms is 10 degrees.
        assert!((deg(reprojection_margin(100f32.to_radians(), &t)) - 10.0).abs() < 1e-3);
        let (a, b, c) = (
            reprojection_margin(60f32.to_radians(), &t),
            reprojection_margin(120f32.to_radians(), &t),
            reprojection_margin(240f32.to_radians(), &t),
        );
        assert!(a < b && b < c, "grows with speed");
        assert!((deg(reprojection_margin(1000f32.to_radians(), &t)) - 25.0).abs() < 1e-3, "clamped");
        assert!((deg(reprojection_margin(f32::NAN, &t)) - 25.0).abs() < 1e-3, "an unreadable speed takes the ceiling");
        let slow = vr_tuning::Cull { latency_ms: 50.0, ..t };
        assert!(reprojection_margin(100f32.to_radians(), &slow) < reprojection_margin(100f32.to_radians(), &t));

        let turn = |deg: f32| {
            let h = deg.to_radians() * 0.5;
            [0.0, h.sin(), 0.0, h.cos()]
        };
        let t0 = timeline::host_clock::Instant::now();
        let mut head = HeadSpeed::NONE;
        head.note(t0, turn(0.0));
        assert_eq!(head.speed, 0.0, "one sample has no speed");
        head.note(t0 + std::time::Duration::from_millis(100), turn(9.0));
        assert!((head.speed.to_degrees() - 90.0).abs() < 0.5, "9 degrees in 100 ms is 90 deg/s: {}", head.speed.to_degrees());
        let peak = head.speed;
        head.note(t0 + std::time::Duration::from_millis(200), turn(9.0));
        assert!(head.speed < peak && head.speed > 0.0, "it falls off slowly, not at once");
        head.note(t0 + std::time::Duration::from_millis(200), turn(40.0));
        assert!(head.speed < peak, "a sample no later than the last is ignored");
    }

    /// A cull cover widened by the margin keeps what the eyes turned by the
    /// margin would show; the stages' camera (`cull_camera_for`) is the
    /// cover for an eye's own camera in an immersive draw, and its own
    /// otherwise.
    #[test]
    fn a_stage_culls_an_eyes_camera_by_the_cover_and_other_cameras_by_their_own() {
        use crate::cull::Frustum;
        use crate::world::Aabb;
        let _g = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        frame_types::world_scale::set(1.0);
        let pair = eyes(&retail(), &pose());
        // A box 8 degrees past the cover's side edge, 10 units out.
        let c0 = cover(&pair);
        let edge = (1.0 / c0.projection_xy.unwrap_or([1.0, 1.0, 0.0, 0.0])[0]).atan();
        let (o, f, up) = (c0.position, c0.forward, c0.up);
        let right = cross(f, up);
        let a = edge + 8f32.to_radians();
        let dir = axpy(a.sin(), right, axpy(a.cos(), f, [0.0; 3]));
        let b = {
            let p = axpy(10.0, dir, o);
            Aabb { min: p.map(|v| v - 0.01), max: p.map(|v| v + 0.01) }
        };
        let kept = |c: &RenderCamera| Frustum::sides(&c.view_projection()).may_see(&b);
        assert!(!kept(&cull_cover(&pair, 2f32.to_radians())), "2 degrees of margin does not reach it");
        assert!(kept(&cull_cover(&pair, 12f32.to_radians())), "12 degrees does");

        begin_eye_draw(pair, true);
        let cull = walk_eyes().and_then(|w| w.cull).unwrap();
        set_walk_camera(Some(pair[1]));
        assert_eq!(cull_camera_for(pair[0]), cull, "an eye's camera");
        assert_eq!(cull_camera_for(pair[1]), cull, "the eye walking");
        let zoomed = RenderCamera { fov: 0.2, projection_xy: None, ..pair[0] };
        set_walk_camera(Some(zoomed));
        assert_eq!(cull_camera_for(zoomed), cull, "a scope ring's camera");
        let other = RenderCamera { near: 0.5, ..retail() };
        assert_eq!(cull_camera_for(other), other, "a texture camera is its own");
        set_walk_camera(None);
        end_eye_draw();
        assert_eq!(cull_camera_for(pair[0]), pair[0], "outside a draw");
        begin_eye_draw(pair, false);
        assert_eq!(cull_camera_for(pair[0]), pair[0], "a stereo draw");
        end_eye_draw();
    }
}
