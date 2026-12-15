//! The frame step's scene (docs/engine/frame-scene/frame-scene.md): a `FrameScene`
//! begun at `render_views`, a game view opened from its Rust-built record
//! ([`game_record`]) with its visible clusters and BSP sections, the items
//! of its layers, its lights and its late passes (fog and water,
//! [`record_late`]; the post passes, [`post`]) written into it, and the
//! scene sealed and published after `render_frame_and_present`.
//!
//! Nothing here writes guest memory.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use timeline::host_clock::Instant;

use guest_layout::memory::GuestMemory;
use guest_layout::points;
use engine::render_loop::occlusion::guest::{FRAME, VIEW_INDEX};
use frame_scene::{
    Camera, Cut, DeviceFog, FrameScene, LateInput, LateLayer, LateMaterial, LatePart,
    SceneBuilder, SceneId, Stamp, View, ViewKey, ViewKind,
};
use native_render::skip::{CURRENT_LAYER, LIGHTMAP_LAYER};
use scene_extract::GuestRead;
use scene_extract::extract;

use hooks::{BuildError, Builder, Feature, Manifest};

use crate::particle_births::Batch;

pub const ID: &str = "frame-scene";

/// The game-time record's tick count (`[GAME_TIME] + 8`).
const GAME_TIME_TICK: u32 = 8;

/// Guest memory, read only.
struct Ro<'a>(&'a dyn GuestMemory);

impl GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }

    fn with_sim_objects(&self, f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
        crate::sim_view::with_objects_of(self.0, f)
    }

    fn with_sim_players(&self, f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
        crate::sim_view::with_players_of(self.0, f)
    }

    fn with_tag_store(&self, f: &mut dyn FnMut(&mut sim_tags::TagStore)) -> bool {
        sim_bridge::tag_store::with_shared(f);
        true
    }
}

pub type PresentPayload = Arc<dyn std::any::Any + Send + Sync>;

/// Read-only inputs to the render context's image capture.
pub trait PresentObserver: Send + Sync {
    fn capture(&self, guest: &dyn GuestMemory) -> Option<PresentPayload>;
    fn horizontal_factor(&self) -> f32;
}

#[derive(Clone, Copy)]
pub struct CapturedView {
    pub camera: Camera,
    pub horizontal_factor: f32,
}

pub struct CapturedImage {
    pub views: [Option<CapturedView>; 4],
    pub payload: PresentPayload,
}

struct PresentViews {
    observer: Weak<dyn PresentObserver>,
    image: CapturedImage,
}

/// Detach the completed sample at Swap on the current render owner,
/// including a render resumed on the game thread after worker fallback.
pub fn take_present_image() -> Option<CapturedImage> {
    if !PRESENT_READY.load(Ordering::Acquire) {
        return None;
    }
    with_step(|step| {
        PRESENT_READY.store(false, Ordering::Release);
        step.presentation.take().map(|present| present.image)
    })
}

#[derive(Default)]
struct Step {
    // SceneId can repeat after a snapshot load. A present belongs to one
    // particular begin/seal interval, even when guest frame numbers repeat.
    sequence: u64,
    builder: SceneBuilder,
    // In-progress image metadata outlives the diagnostic seal.
    presentation: Option<PresentViews>,
    /// The tick of the scene sealed last.
    tick: Option<u32>,
    /// The outside menu draws on its own cadence with no simulation tick.
    menu: bool,
    /// The open view's clusters and world state are read: at its base
    /// layer 3, which its layer 1 can precede.
    based: bool,
    /// The object shadow drawing is the open view's last: its groups may
    /// follow.
    shadow_open: bool,
    /// The structure's portal graph for the Rust visibility, decoded once.
    visibility: scene_extract::visibility::GraphCache,
    visibility_lens: VisibilityLens,
    /// Each game view's object-shadow history across frames: the casters'
    /// ranking and fades (`scene_extract::layout::nearby_casters`).
    caster_ranks: scene_extract::layout::nearby_casters::Ranking,
    /// The head-look offset the glue published; `None` draws the game's
    /// own cameras.
    head: Option<HeadLook>,
    /// The game views the scene turned by it, cleared when the next begins.
    head_applied: Vec<HeadApplied>,
}

static STEP: Mutex<Option<Step>> = Mutex::new(None);
/// The view end fitted the open view's camera to the window
/// (`one_frame::game::projection::finish_fitted`): its terms are the lens
/// the view draws through, so the gather needs no other
/// ([`game_record`]). An atomic, not the step's: the view end sets it
/// while it holds the execution context, and takes no lock there.
static CAMERA_FITTED: AtomicBool = AtomicBool::new(false);
static PRESENT_READY: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Arc<FrameScene>>> = Mutex::new(None);
static SEALED: AtomicU64 = AtomicU64::new(0);
static UNSEALED: AtomicU64 = AtomicU64::new(0);
static VIEWS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static LAYERS: AtomicU64 = AtomicU64::new(0);
static LAYER_ITEMS: AtomicU64 = AtomicU64::new(0);
static LAYER_REMAINDER: AtomicU64 = AtomicU64::new(0);
static LAYER_UNREAD: AtomicU64 = AtomicU64::new(0);
/// Per late layer (fog, water): views written, of those the gate held,
/// parts the stage took, and views it took.
static LATE_VIEWS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LATE_GATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LATE_PARTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LATE_DRAWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static POST_VIEWS: AtomicU64 = AtomicU64::new(0);
static POST_EFFECTS: AtomicU64 = AtomicU64::new(0);
/// Post callees' calls with no `render_screen_effects` of their view in
/// the scene.
static POST_UNPLACED: AtomicU64 = AtomicU64::new(0);
/// Calls of the projection-terms fit (`VIEW_PROJECTION_TERMS`) by outcome
/// ([`GuestFit`]), and the last caller it did not recognise.
static GUEST_FIT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static GUEST_FIT_LAST_CALLER: AtomicU64 = AtomicU64::new(0);
/// Calls of the ocean's grid setup (`OCEAN_GRID_ASPECT`): the grid
/// widened to a fitted view's lens, and left retail.
static OCEAN_GRID: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn with_step<R>(f: impl FnOnce(&mut Step) -> R) -> R {
    let mut step = STEP.lock().unwrap_or_else(|e| e.into_inner());
    f(step.get_or_insert_with(Step::default))
}

pub(crate) fn with_builder<R>(f: impl FnOnce(&mut SceneBuilder) -> R) -> R {
    with_step(|step| f(&mut step.builder))
}

/// Horizontal lens used by the view's portal flood and object planes.
#[derive(Clone, Copy, Default)]
pub enum VisibilityLens {
    #[default]
    Retail,
    /// The window fit applied to the guest camera, as factors on its
    /// horizontal terms (the smaller, the wider): `projection` the
    /// window's, `gather` the fixed gather lens's and `frustum` the one
    /// the guest's tangent bounds took, the wider of the two
    /// (docs/engine/native-render/post/high-resolution.md, "Widescreen projection").
    Guest { projection: f32, frustum: f32, gather: f32 },
    /// Extra visible space on the exact-mode display copy.
    Display(f32),
}

/// What the projection-terms fit did with one call: widened the terms,
/// kept retail for a game of several machines, kept retail for a caller
/// that is not a displayed camera (`caller`), or kept retail because the
/// window is 4:3 or the terms were unusable.
#[derive(Clone, Copy, Debug)]
pub enum GuestFit {
    Applied,
    Networked,
    Caller(u32),
    Unchanged,
}

/// Counts one call of the projection-terms fit
/// (`scene_guest_lens_fit_*` in `render.scene`).
pub fn count_guest_fit(fit: GuestFit) {
    let slot = match fit {
        GuestFit::Applied => 0,
        GuestFit::Networked => 1,
        GuestFit::Caller(caller) => {
            GUEST_FIT_LAST_CALLER.store(u64::from(caller), Ordering::Relaxed);
            2
        }
        GuestFit::Unchanged => 3,
    };
    GUEST_FIT[slot].fetch_add(1, Ordering::Relaxed);
}

/// Counts one call of the ocean's grid setup
/// (`scene_guest_lens_ocean_widened` and `_retail` in `render.scene`).
pub fn count_ocean_grid(widened: bool) {
    OCEAN_GRID[usize::from(!widened)].fetch_add(1, Ordering::Relaxed);
}

pub fn set_visibility_lens(lens: VisibilityLens) {
    with_step(|step| step.visibility_lens = lens);
}

/// Whether the view end fitted the open view's camera to the window
/// ([`set_camera_fitted`]). Set for the view and cleared where the view
/// begins, as the lens the view starts with is.
pub fn camera_fitted() -> bool {
    CAMERA_FITTED.load(Ordering::Relaxed)
}

/// Says whether the view end fitted the open view's camera to the window.
/// A fitted camera's terms are the lens the view draws through, so
/// [`game_record`]'s gather takes the camera itself.
pub fn set_camera_fitted(fitted: bool) {
    CAMERA_FITTED.store(fitted, Ordering::Relaxed);
}

/// The head-look offset the head-look glue publishes each view
/// (docs/extensions/game/vr-head-look.md): the drawn camera of the offset's
/// own game views turns by it in [`game_record`], before anything is
/// gathered or drawn, so the gather, the passes and the present metadata
/// all see the turned camera. Nothing simulated does: the game's own
/// camera record, the player's aim and the netcode keep the controller's
/// view, whatever the head does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadLook {
    /// The local player whose view turns.
    pub player: u8,
    /// Yaw about the world's +z, from +x towards +y, radians.
    pub yaw: f32,
    /// Pitch about the camera's right, up positive, radians.
    pub pitch: f32,
}

/// One game view [`game_record`] turned by the head-look offset, in the
/// order the views opened (`render.head.current`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeadApplied {
    /// The view's index among the guest's view records.
    pub view: u8,
    /// The local player whose view turned.
    pub player: u8,
    /// The yaw the view turned by, radians.
    pub yaw: f32,
    /// The pitch the view turned by, radians.
    pub pitch: f32,
    /// The game's own camera the view sealed with, before the turn: what
    /// a projected point is reprojected from (`render_aspect`'s tracked
    /// points, the reticle).
    pub from: Camera,
}

/// Publishes the head-look offset the next views draw with
/// ([`game_record`]); `None` draws the game's own cameras. The glue calls
/// this every view, so an offset set mid-frame applies from the next one.
pub fn set_head_look(head: Option<HeadLook>) {
    with_step(|step| step.head = head);
}

/// The published head-look offset.
pub fn head_look() -> Option<HeadLook> {
    with_step(|step| step.head)
}

/// The game views the last scene turned by the head-look offset.
pub fn head_applied() -> Vec<HeadApplied> {
    with_step(|step| step.head_applied.clone())
}

/// Whether `key` is one of `head`'s own game views: the offset's
/// player's, not the texture camera's (its index carries
/// [`crate::one_frame::VIEW_BIT`]) and not another player's.
fn head_own(head: HeadLook, key: ViewKey) -> bool {
    key.kind == ViewKind::Game
        && key.player == head.player
        && key.view & crate::one_frame::VIEW_BIT == 0
}

/// Whether the director of `key`'s local user is the following camera
/// (`0x23cbb0`, `DirectorKind::Following`): the third-person camera the
/// game installs behind a vehicle, which the immersive eyes take the levelled
/// heading of (docs/extensions/game/vr-head-look.md, "Immersive
/// cameras"). The director record is `CAMERAS + user * CAMERA_LEN`, its
/// update callback at `+0xc`.
fn chase_camera(m: &Ro<'_>, key: ViewKey) -> bool {
    use engine::camera_mode::{CAMERAS, CAMERA_LEN};
    /// `engine::camera_mode::director_kind`'s `Following` callback.
    const FOLLOWING: u32 = 0x0023_cbb0;
    key.player < 4
        && m.read_u32(CAMERAS + u32::from(key.player) * CAMERA_LEN + 0xc) == Some(FOLLOWING)
}

/// `camera` turned by `head` when `key` is one of `head`'s own game
/// views and the offset is not a zero one. The second return is the
/// offset applied, `None` when the view keeps its camera.
fn head_turned(head: HeadLook, key: ViewKey, camera: Camera) -> (Camera, Option<HeadLook>) {
    if head_own(head, key) && (head.yaw != 0.0 || head.pitch != 0.0) {
        (camera.turned(head.yaw, head.pitch), Some(head))
    } else {
        (camera, None)
    }
}

fn tick(m: &Ro<'_>) -> u32 {
    m.read_u32(points::GAME_TIME.base)
        .and_then(|t| m.read_u32(t.checked_add(GAME_TIME_TICK)?))
        .unwrap_or(0)
}

fn id(m: &Ro<'_>) -> SceneId {
    SceneId {
        map_epoch: crate::native_map_work::generation(),
        frame: u64::from(m.read_u32(FRAME).unwrap_or(0)),
        tick: tick(m),
    }
}

/// The game globals (`+8` the mode: 1 a campaign, solo or co-op; 2
/// multiplayer), as the HUD's markers read them (`one_frame::hud::markers`).
const GAME_GLOBALS: u32 = 0x004e_6948;
const GAME_MODE: u32 = 8;
const MODE_CAMPAIGN: u32 = 1;

/// Whether the game is a campaign: the game globals' mode is 1. An
/// unreadable mode is not one.
fn campaign(m: &Ro<'_>) -> bool {
    m.read_u32(GAME_GLOBALS).and_then(|g| m.read_u32(g.checked_add(GAME_MODE)?)) == Some(MODE_CAMPAIGN)
}

fn begin_step(step: &mut Step, m: &Ro<'_>) {
    if step.builder.is_building() {
        UNSEALED.fetch_add(1, Ordering::Relaxed);
    }
    step.sequence = step.sequence.wrapping_add(1);
    crate::object_ledger::begin();
    let scene = id(m);
    step.builder.begin(scene);
    // A wide shot's face claims the scene it can (`native_render::wide_face`).
    native_render::wide_face::on_scene_begin(scene);
    // The renderer's campaign-only work (the live environment probe) keys
    // on the game's mode.
    let _ = step.builder.set_campaign(campaign(m));
    // ...and the Halo 1 reflections on a converted level's marker
    // (docs/engine/native-render/h1-live-reflections.md).
    let _ = step.builder.set_halo1(engine::render::object_lighting::light::halo1_level(m.0));
    step.shadow_open = false;
    step.menu = false;
    step.head_applied.clear();
    native_render::head_seal::seal_reset();
}

/// `render_views`' entry: a new scene. `present` samples the image the
/// scene is drawn for; a scene-lifecycle test opens one with `None`.
pub fn begin(mem: &dyn GuestMemory, present: Option<&Arc<dyn PresentObserver>>) {
    let _t = engine::frame_ledger::time(engine::frame_ledger::Step::SceneBegin);
    let m = Ro(mem);
    let presentation = present.and_then(|observer| {
        let payload = observer.capture(mem)?;
        Some(PresentViews {
            observer: Arc::downgrade(observer),
            image: CapturedImage {
                views: [None; 4],
                payload,
            },
        })
    });
    crate::native_particle_walk::frame_begin();
    with_step(|step| {
        PRESENT_READY.store(presentation.is_some(), Ordering::Release);
        step.presentation = presentation;
        begin_step(step, &m);
    });
}

/// A game view's clear ([`crate::view_setup::game_clear`]) as the frame's
/// opening clear, which fills the frame behind the world and the sky's
/// blended layers. The frame graph clears the whole frame once, so the
/// first game view sets the colour and every later one must clear to the
/// same. A view without a clear, or one whose colour differs (split
/// screen with another fog or sky), is a gap logged once: the frame keeps
/// the clear it has.
fn set_game_clear(builder: &mut SceneBuilder, key: ViewKey, clear: Option<[f32; 4]>) {
    let view = key.view;
    let Some(clear) = clear else {
        logging::gap!((), "one_frame: game view {view} has no clear (context +8 0); the frame's clear is left as it is");
        return;
    };
    let scene = builder.scene().expect("one_frame: game scene is closed");
    let first = scene.views.iter().all(|v| v.key.kind != ViewKind::Game);
    let held = scene.clear_colour;
    if first {
        let set = builder.set_clear_colour(clear);
        set.expect("one_frame: game scene is closed");
    } else if held != Some(clear) {
        // The scene holds one clear colour; a later view's own clear is not
        // applied (a named gap, a panic under `H2_GAPS=panic`).
        logging::gap!(
            (),
            "one_frame: game view {view} clears to {clear:?}, the frame to {held:?}: per-view clears are not drawn"
        );
    }
}

/// Append an overlay camera without gathering a BSP or inheriting a world layer.
pub(crate) fn overlay_view(mem: &dyn GuestMemory, rgba: [f32; 4], menu: bool) {
    let cam = extract::camera(&Ro(mem)).expect("one_frame: unreadable menu camera");
    let key = ViewKey { kind: ViewKind::Alternate, player: u8::MAX, view: 0 };
    with_step(|step| {
        step.menu = menu;
        step.builder.set_clear_colour(rgba).expect("one_frame: menu scene is closed");
        step.builder.open_view(key, cam).expect("one_frame: menu scene is closed");
    });
}

/// Open the game camera for a scene consumed by the campaign loading draw.
pub(crate) fn loading_game_view(mem: &dyn GuestMemory, key: ViewKey, camera: Camera) {
    let clear = crate::view_setup::game_clear(mem)
        .unwrap_or_else(|why| panic!("one_frame: loading view {} clear colour: {why}", key.view));
    with_builder(|builder| {
        set_game_clear(builder, key, clear);
        builder.open_view(key, camera).expect("one_frame: loading scene is closed");
    });
}

/// Open a game view from its Rust-built record and draw the visible BSP
/// sections. The graph consumes the queued stage at this view's opaque slot.
pub(crate) fn game_record(mem: &dyn GuestMemory, key: ViewKey, camera: Camera,
    view: &scene_extract::visibility::guest::ViewInputs) -> scene_extract::visibility::GameSections {
    let m = Ro(mem);
    let clear = crate::view_setup::game_clear(mem)
        .unwrap_or_else(|why| panic!("one_frame: view {} clear colour: {why}", key.view));
    let (visible, observer) = with_step(|step| {
        if !step.builder.is_building() {
            begin_step(step, &m);
        }
        set_game_clear(&mut step.builder, key, clear);
        let epoch = crate::native_map_work::bsp_generation();
        // The headset's eyes carry the head (`native_render::immersive`):
        // the head-look turn is bypassed while a pose is held.
        // A wide shot's claimed scene is gathered by the face's eyes, not the
        // headset's (`native_render::wide_face`); everything else reads the
        // headset's pose.
        let pose = native_render::wide_face::scene_pose(native_render::immersive::latch());
        let player_view = key.kind == ViewKind::Game && key.view == 0;
        if player_view {
            native_render::immersive::set_chase(chase_camera(&m, key));
            // The director advances while no sim ticks run. Give these
            // sealed world views the display planner's menu timing.
            step.menu = pose.is_some() && native_render::immersive::main_menu();
        }
        let head_view = pose.is_none() && step.head.is_some_and(|head| head_own(head, key));
        let camera = match step.head {
            Some(head) if pose.is_none() && head_own(head, key) => {
                // What the view sealed with, for the present-rate refresh's
                // turn since the seal; the gather below widens by its margin.
                native_render::head_seal::seal(key.view, head.player, head.yaw, head.pitch);
                let from = camera;
                let (camera, turned) = head_turned(head, key, camera);
                if let Some(turned) = turned {
                    step.head_applied.push(HeadApplied {
                        view: key.view,
                        player: key.player,
                        yaw: turned.yaw,
                        pitch: turned.pitch,
                        from,
                    });
                }
                camera
            }
            _ => camera,
        };
        // The eyes' two origins and frusta in one camera: the base is the
        // retail aim camera, or the levelled chase camera, times each tracked eye.
        let eyes = pose.filter(|_| player_view).map(|pose| {
            let base = native_render::immersive::base_camera(&camera);
            native_render::immersive::pose_eyes(&base, &pose)
        });
        let cover = eyes.as_ref().map(native_render::immersive::cover);
        let gather_camera = match step.visibility_lens {
            _ if cover.is_some() => cover.unwrap_or(camera),
            // The view's camera already takes the window's lens: the same
            // width the display supplement gave the retail one, on the camera
            // every stage draws with.
            _ if camera_fitted() => camera,
            VisibilityLens::Display(factor) => native_render::camera::display_camera(camera, factor),
            VisibilityLens::Guest { frustum, .. } => native_render::camera::display_camera(camera, frustum),
            VisibilityLens::Retail => camera,
        };
        // The head's motion since the seal (`head_present`) draws within a
        // margin: the gather covers whatever turn the presents may take.
        // A headset's gather adds the reprojection margin (head speed times
        // the timewarp's latency, `immersive::current_margin`) to the
        // present's own, so the clusters, portals and objects it lists hold
        // what the eyes turned that far would show.
        let gather_camera = if cover.is_some() {
            native_render::camera::margin_camera_clamped(
                gather_camera,
                native_render::camera::HEAD_MARGIN + native_render::immersive::current_margin(),
            )
        } else if head_view {
            native_render::camera::margin_camera(gather_camera, native_render::camera::HEAD_MARGIN)
        } else {
            gather_camera
        };
        let limits = gather_limits(&gather_camera);
        // The headset's cover lists several times retail's objects, and the
        // guest's list holds a fixed number: past it the walk drops the
        // objects of the later clusters, which then pop in and out. The
        // native object path reads the Rust list, so its room scales with
        // the flood's pools.
        let view = &scene_extract::visibility::guest::ViewInputs {
            capacity: if cover.is_some() { headset_object_capacity(view.capacity, &limits) } else { view.capacity },
            ..*view
        };
        // The object chooser's LOD and fade distances are the eyes', not
        // the retail camera's the sim left (`native_scene_lists::setup`).
        if player_view {
            native_render::immersive::set_gather_origin(eyes.as_ref());
        }
        let visible = step.visibility.game_sections_with(&m, epoch, &gather_camera, view, limits)
            .unwrap_or_else(|why| match why {
                scene_extract::visibility::Decline::Layout => panic!(
                    "one_frame: view {} BSP visibility: layout check at {}",
                    key.view,
                    scene_extract::visibility::Decline::layout_site()
                ),
                why => panic!("one_frame: view {} BSP visibility: {}", key.view, why),
            });
        if cover.is_some() {
            let count = |why: fn(&scene_extract::visibility::objects::Rejected) -> bool| visible.rejected.iter().filter(|r| why(&r.why)).count();
            native_render::vr_cull::note_gather_objects(
                visible.objects.len(),
                count(|w| matches!(w, scene_extract::visibility::objects::Rejected::Clip)),
                count(|w| matches!(w, scene_extract::visibility::objects::Rejected::ListFull)),
            );
        }
        crate::object_ledger::note_gather(&key.to_string(), crate::object_ledger::GatherNote {
            facts: visible.facts,
            rejected: visible.rejected.clone(),
        });
        step.builder.open_view(key, camera).expect("one_frame: open game view");
        if let Some(eyes) = eyes {
            step.builder.set_view_eyes(eyes).expect("one_frame: game view eyes");
        }
        // The view setup's fog ramps (`0x00025a10`): the context's block,
        // which `environment` wrote for this view.
        let fog = scene_extract::layout::camera::view_fog(&m)
            .unwrap_or_else(|| panic!("one_frame: view {} fog block does not read", key.view));
        step.builder
            .set_view_fog(fog)
            .expect("one_frame: game view fog");
        // The headset's casters are tested against the cover, which holds
        // both eyes' frusta; flat play keeps the retail camera's.
        let casters = scene_extract::layout::nearby_casters::extract(
            &m,
            &caster_camera(cover, gather_camera, camera),
            &mut step.caster_ranks,
            usize::from(key.view),
        );
        step.builder.add_nearby_casters(casters).expect("one_frame: nearby shadow casters");
        step.builder.set_clusters(visible.clusters.iter().copied()).expect("one_frame: game view clusters");
        step.builder.set_cluster_gather(frame_scene::scene::ClusterGather {
            mode: 0, visible: visible.clusters.clone(), structure: visible.clusters.clone(),
            objects: visible.objects.clone(), source: frame_scene::scene::VisibilitySource::Rust,
            start: (visible.start != u16::MAX).then_some(visible.start),
            eye_outside: view.mode == scene_extract::visibility::guest::MODE_OUTSIDE,
            total_clusters: step.visibility.cluster_total(),
        }).expect("one_frame: game visibility");
        crate::native_layers::frame_layer(mem, &mut step.builder, &visible.placements, 1);
        let (scene, view) = step.builder.open().expect("one_frame: missing game view");
        // A host may still need the view's shadow pass for live geometry
        // outside the BSP. The headset selects parts with the gather's cover.
        crate::native_world::draw_scene(mem, scene, view, &visible.placements, cover.map(|_| gather_camera));
        for layer in [5, 8, 20, 7] {
            crate::native_layers::frame_layer(mem, &mut step.builder, &visible.placements, layer);
        }
        (visible, step.presentation.as_ref().and_then(|p| p.observer.upgrade()))
    });
    if let Some(observer) = observer {
        let horizontal_factor = observer.horizontal_factor();
        with_step(|step| {
            if let Some(present) = &mut step.presentation
                && let Some(slot) = present.image.views.get_mut(usize::from(key.view))
            {
                *slot = Some(CapturedView { camera, horizontal_factor });
            }
        });
    }
    visible
}

/// The camera the nearby shadow casters are tested against: the
/// headset's cover while one is held, else the view's own camera.
fn caster_camera(cover: Option<Camera>, gather: Camera, camera: Camera) -> Camera {
    cover.map_or(camera, |_| gather)
}

/// The scene's view index for a guest view index
/// (`crate::one_frame::scene_view`): the texture camera's view is the
/// game record's index with its own bit.
fn scene_view(index: u32) -> u8 {
    crate::one_frame::scene_view(index) as u8
}

/// The open game view (a copy: its ranges index the scene being
/// written).
pub fn open_view(mem: &dyn GuestMemory) -> Option<View> {
    open_kind(mem, ViewKind::Game)
}

/// The open view of `kind` for the current guest view and camera, opened
/// when none is. At a layer-3 draw the view's clusters and world state
/// are read, once: they are layer 3's (its list and its texture
/// accumulation target), and the view can open earlier, at its layer 1.
pub(crate) fn open_kind(mem: &dyn GuestMemory, kind: ViewKind) -> Option<View> {
    let m = Ro(mem);
    let Some(camera) = extract::camera(&m) else {
        NO_CAMERA.fetch_add(1, Ordering::Relaxed);
        return None;
    };
    let key = ViewKey {
        kind,
        player: 0,
        view: scene_view(m.read_u32(VIEW_INDEX).unwrap_or(0)),
    };
    let base = m.read_u32(CURRENT_LAYER) == Some(LIGHTMAP_LAYER);
    with_step(|step| {
        if !step.builder.is_building() {
            // A render this step did not see begin (no `render_views`
            // observer in this plan): the scene starts here.
            begin_step(step, &m);
        }
        if step
            .builder
            .view()
            .is_none_or(|v| v.key != key || v.camera != camera)
        {
            if step.builder.open_view(key, camera).is_err() {
                REFUSED.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            // A game view opened here takes the fog block when it reads;
            // a stage that reads `c[12..17]` names a view without one.
            if kind == ViewKind::Game
                && let Some(fog) = scene_extract::layout::camera::view_fog(&m)
            {
                step.builder
                    .set_view_fog(fog)
                    .expect("one_frame: game view fog");
            }
            VIEWS.fetch_add(1, Ordering::Relaxed);
            step.based = false;
            step.shadow_open = false;
        }
        if base && !step.based {
            step.based = true;
            // The base layer draws from the current list, so it reads: an
            // empty set in its place would leave the world undrawn.
            let clusters = extract::layer_clusters(&m, LIGHTMAP_LAYER)
                .expect("one_frame: the base layer's cluster list did not read");
            // The parts the guest draws past the first shader level: the
            // world draws each with that level's layer-3 pass.
            let levels = extract::layer_levels(&m, LIGHTMAP_LAYER)
                .expect("one_frame: the base layer's levels did not read");
            let set = step
                .builder
                .set_clusters(clusters)
                .and_then(|()| step.builder.set_structure_levels(levels))
                .and_then(|()| step.builder.set_world(extract::world(&m)));
            if set.is_err() {
                REFUSED.fetch_add(1, Ordering::Relaxed);
            }
        }
        Some(step.builder.view()?.clone())
    })
}

/// The current list's `layer` items into the first person's view, for
/// the cut's answer (`native_first_person::build`).
pub(crate) fn first_person_layer(mem: &dyn GuestMemory, layer: u8) {
    layer_items(mem, ViewKind::FirstPerson, u32::from(layer));
}

/// The current list's `layer` items into the open view of `kind` (a
/// layer draw of the scene's world layers or of the first person's).
fn layer_items(mem: &dyn GuestMemory, kind: ViewKind, layer: u32) {
    if open_kind(mem, kind).is_none() {
        return;
    }
    let m = Ro(mem);
    let Ok(layer) = u8::try_from(layer) else {
        return;
    };
    // Every object item takes its owner's lighting: the layer stage's
    // lighting inputs read it, and the lightmap cycle reaches the draw
    // only through it (`frame_scene::LayerInputs`).
    with_step(
        |step| match extract::layer(&m, layer, true, &mut step.builder) {
            Ok(Some(got)) => {
                LAYERS.fetch_add(1, Ordering::Relaxed);
                LAYER_ITEMS.fetch_add(u64::from(got.items), Ordering::Relaxed);
                LAYER_REMAINDER.fetch_add(u64::from(got.remainder), Ordering::Relaxed);
            }
            Ok(None) => {
                LAYER_UNREAD.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {
                REFUSED.fetch_add(1, Ordering::Relaxed);
            }
        },
    );
}

/// The host's own lights for a view: lights with no datum and no `ligh`
/// tag that the scene carries after the game's candidates
/// (docs/extensions/forge/forge-monitor-appearance.md, ML5, the Forge monitors'
/// bodies). Called once a game view, outside the step's lock.
pub type HostLights = fn(&dyn GuestMemory) -> Vec<frame_scene::Light>;

static HOST_LIGHTS: Mutex<Option<HostLights>> = Mutex::new(None);

/// Sets the source of [`HostLights`]; `None` adds none.
pub fn set_host_lights(source: Option<HostLights>) {
    *HOST_LIGHTS.lock().unwrap_or_else(|e| e.into_inner()) = source;
}

fn host_lights(mem: &dyn GuestMemory) -> Vec<frame_scene::Light> {
    let source = *HOST_LIGHTS.lock().unwrap_or_else(|e| e.into_inner());
    source.map(|f| f(mem)).unwrap_or_default()
}

/// The glow lights of a game view
/// (docs/engine/native-render/lighting/glow-lights.md):
/// lights with no datum and no `ligh` tag that the view's glowing objects
/// cast, made from the open view's instances. They are not scene lights:
/// the light host draws them as host lights in frames whose Lighting
/// emits glow alone. Called once a game view, inside the step's lock, so
/// the source must not reach the step.
pub type GlowLights = Arc<dyn Fn(&dyn GuestMemory, &frame_scene::FrameScene, &frame_scene::View) -> Vec<frame_scene::Light> + Send + Sync>;

static GLOW_LIGHTS: Mutex<Option<GlowLights>> = Mutex::new(None);

/// Sets the source of [`GlowLights`]; `None` makes none.
pub fn set_glow_lights(source: Option<GlowLights>) {
    *GLOW_LIGHTS.lock().unwrap_or_else(|e| e.into_inner()) = source;
}

/// The open game view's glow lights ([`GlowLights`]); none with no source
/// or no open view.
pub(crate) fn glow_lights(mem: &dyn GuestMemory) -> Vec<frame_scene::Light> {
    let Some(source) = GLOW_LIGHTS.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Vec::new();
    };
    with_step(|step| match step.builder.open() {
        Some((scene, view)) => source(mem, scene, view),
        None => Vec::new(),
    })
}

/// Publish the flood's candidates to this game view before lighting submits
/// any stages. Return the same scene items in the retail ranking order.
pub(crate) fn frame_lights(
    mem: &dyn GuestMemory,
    candidates: Vec<frame_scene::Light>,
    ranked: &[u32],
) -> (Vec<frame_scene::Light>, Vec<frame_scene::Light>) {
    let host = host_lights(mem);
    with_step(|step| {
        step.builder.add_light_candidates(candidates).expect("one_frame: light candidates without a view");
        step.builder.add_light_candidates(host.clone()).expect("one_frame: host lights without a view");
        let (scene, view) = step.builder.open().expect("one_frame: no light view");
        let selected = ranked.iter().map(|handle| {
            scene.lights_of(view).iter().find(|l| l.handle == *handle)
                .unwrap_or_else(|| panic!("one_frame: ranked light {handle:#x} has no scene item")).clone()
        }).collect();
        (selected, host)
    })
}

/// The game view's key of the guest view being drawn, with a view of
/// that key in the scene: opened when it has none (a late pass with no
/// layer 3 before it this frame). `None` when no view opens.
fn late_key(mem: &dyn GuestMemory) -> Option<ViewKey> {
    let m = Ro(mem);
    let key = ViewKey {
        kind: ViewKind::Game,
        player: 0,
        view: scene_view(m.read_u32(VIEW_INDEX).unwrap_or(0)),
    };
    if let Some(current) = with_step(|step| game_view_of(&step.builder, key.view)) {
        return Some(current);
    }
    if open_kind(mem, ViewKind::Game)?.key != key {
        return None;
    }
    Some(key)
}

/// The scene's latest game view of index `view` (the scene's, `scene_view`).
fn game_view_of(builder: &SceneBuilder, view: u8) -> Option<ViewKey> {
    builder.scene()?.views.iter().rev()
        .find(|v| v.key.kind == ViewKind::Game && v.key.view == view).map(|v| v.key)
}

fn late_index(layer: u8) -> Option<usize> {
    match layer {
        16 => Some(0),
        6 => Some(1),
        _ => None,
    }
}

/// What a late layer's stage reads, copied out of the scene: the layer as
/// written, its resolved materials and the parts it draws.
#[derive(Clone, Debug, PartialEq)]
pub struct LateStage {
    pub key: ViewKey,
    pub state: LateLayer,
    pub materials: Vec<LateMaterial>,
    pub parts: Vec<LatePart>,
}

/// The water end's ocean record of `definition` (its shader `shader`,
/// the implementation's flags `flags`, `clear` the end's second argument):
/// `scene_extract::late::ocean` over guest memory.
pub fn ocean_record(mem: &dyn GuestMemory, definition: u32, shader: u32, flags: u32, clear: bool) -> Option<frame_scene::late::Ocean> {
    scene_extract::late::ocean(&Ro(mem), definition, shader, flags, clear)
}

/// The ocean and the quads the teardown draws, filed in the keyed view:
/// the quads as the scene holds them. `None` when no view opens or the
/// builder refuses.
pub fn set_ocean(mem: &dyn GuestMemory, ocean: frame_scene::late::Ocean, geometry: frame_scene::late::WaterComposite) -> Option<frame_scene::late::WaterComposite> {
    let key = late_key(mem)?;
    with_step(|step| {
        step.builder.set_ocean(key, ocean).ok()?;
        step.builder.set_water_composite(key, geometry).ok().cloned()
    })
}

/// Records the native producer's resolved materials and visible geometry.
pub fn record_late(
    key: ViewKey, layer: u8, draws: bool, device: DeviceFog, items: Option<u32>,
    materials: &[LateMaterial], parts: &[LatePart],
) -> Option<LateStage> {
    let i = late_index(layer)?;
    with_step(|step| {
        let input = LateInput {
            draws,
            device,
            items,
            materials,
            parts,
        };
        let state = match step.builder.set_late(key, layer, input) {
            Ok(s) => s,
            Err(_) => {
                REFUSED.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        };
        LATE_VIEWS[i].fetch_add(1, Ordering::Relaxed);
        if draws {
            LATE_GATED[i].fetch_add(1, Ordering::Relaxed);
        }
        let scene = step.builder.scene()?;
        Some(LateStage {
            key,
            materials: scene.late_materials_of(&state).to_vec(),
            parts: scene.late_parts_of(&state).to_vec(),
            state,
        })
    })
}

/// The stage took the late layer `layer` of the view `key`: the guest
/// skips its parts.
pub fn late_drawn(key: ViewKey, layer: u8) {
    let Some(i) = late_index(layer) else { return };
    with_step(|step| match step.builder.late_drawn(key, layer) {
        Ok(()) => {
            LATE_DRAWN[i].fetch_add(1, Ordering::Relaxed);
            let parts = step.builder.scene().and_then(|s| {
                s.views
                    .iter()
                    .rev()
                    .find(|v| v.key == key)?
                    .late(layer)
                    .cloned()
            });
            LATE_PARTS[i].fetch_add(parts.map_or(0, |l| l.parts.len() as u64), Ordering::Relaxed);
        }
        Err(_) => {
            REFUSED.fetch_add(1, Ordering::Relaxed);
        }
    });
}

/// `render_screen_effects`' entry with its stack bytes: the view's post
/// passes.
pub fn post(mem: &dyn GuestMemory, late: bool, colour: bool) {
    let Some(params) = scene_extract::late::post(&Ro(mem), late, colour) else {
        POST_UNPLACED.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let Some(key) = late_key(mem) else { return };
    with_step(|step| match step.builder.set_post(key, params) {
        Ok(()) => {
            POST_VIEWS.fetch_add(1, Ordering::Relaxed);
        }
        Err(_) => {
            REFUSED.fetch_add(1, Ordering::Relaxed);
        }
    });
}

/// A screen effect `0x0002d140` (its datum, values address, columns and
/// rows), under the view's post passes.
pub fn post_effect(mem: &dyn GuestMemory, datum: u32, values: u32, columns: u32, rows: u32) {
    let effect = scene_extract::late::post_effect(&Ro(mem), datum, values, columns, rows);
    let key = ViewKey {
        kind: ViewKind::Game,
        player: 0,
        view: scene_view(mem.u32(VIEW_INDEX).unwrap_or(0)),
    };
    with_step(|step| match step.builder.push_post_effect(key, effect) {
        Ok(()) => {
            POST_EFFECTS.fetch_add(1, Ordering::Relaxed);
        }
        Err(_) => {
            POST_UNPLACED.fetch_add(1, Ordering::Relaxed);
        }
    });
}

/// Stores the native view's full post plan and returns its scene-owned inputs.
pub(crate) fn record_post(key: ViewKey, params: frame_scene::late::PostParams, colour: Option<[u32; 7]>,
    effects: &[frame_scene::late::PostEffect]) -> (Option<[u32; 7]>, Vec<frame_scene::late::PostEffect>) {
    with_step(|step| {
        step.builder.set_post(key, params).expect("one_frame: post view");
        if let Some(args) = colour {
            step.builder.post_colour(key, args).expect("one_frame: glow view");
        }
        for effect in effects {
            step.builder.push_post_effect(key, *effect).expect("one_frame: screen effect view");
        }
        let scene = step.builder.scene().expect("one_frame: post scene");
        // The last view of `key`, the one `set_post` wrote: a key can open
        // more than one view in a frame (05b's cinematic did).
        let post = scene.views.iter().rev().find(|view| view.key == key)
            .and_then(|view| view.post.as_ref()).expect("one_frame: post parameters");
        (post.colour_pass, scene.post_effects_of(post).to_vec())
    })
}

/// Whether the effects being drawn are the game view's sorted rows
/// ([`set_world_effects`]).
static WORLD_EFFECTS: AtomicBool = AtomicBool::new(false);

/// Marks the effects drawn from here on as the game view's sorted rows
/// (`one_frame::effects::draw`, the rows the dispatch at `0x0002c19a`
/// draws) or, off, as the open view's.
pub(crate) fn set_world_effects(on: bool) {
    WORLD_EFFECTS.store(on, Ordering::Relaxed);
}

/// Adds `item` to its view's effects, after those it has. `Err` when no
/// view is open. The game view's sorted rows are drawn after its first
/// person opened a view (`one_frame::late`), which in the game they
/// precede: they are the world's and go to the game view
/// ([`SceneBuilder::push_world_effect`]). Anything else goes to the open
/// view: the first person's own rows, and the flare pass, which the game
/// draws after the first person.
pub fn push_effect(item: frame_scene::effect::EffectItem) -> Result<(), frame_scene::BuildError> {
    let world = WORLD_EFFECTS.load(Ordering::Relaxed);
    with_step(|step| push_effect_into(&mut step.builder, item, world))
}

fn push_effect_into(
    builder: &mut SceneBuilder,
    item: frame_scene::effect::EffectItem,
    world: bool,
) -> Result<(), frame_scene::BuildError> {
    if world { builder.push_world_effect(item) } else { builder.push_effect(item) }
}

/// Runs `f` with the scene being written and its open view (`None`
/// without one). The step is held for the call: `f` must not come back
/// here.
pub fn with_open<R>(f: impl FnOnce(Option<(&FrameScene, &View)>) -> R) -> R {
    with_step(|step| f(step.builder.open()))
}

/// Runs `f` on the overlay of the scene being written (`FrameScene::overlay`,
/// docs/graphics/retire-d3d.md): `None` with no scene open. The step is
/// held for the call: `f` must not come back here.
pub fn with_overlay<R>(f: impl FnOnce(&mut frame_scene::Overlay) -> R) -> Option<R> {
    with_step(|step| step.builder.overlay_mut().ok().map(f))
}

/// A host which joins the typed scene to the owned device work seen
/// during the same begin/seal interval. Invoked without the builder lock.
#[derive(Clone, Copy)]
pub struct SealObserver {
    pub sealed: fn(u64, Arc<FrameScene>, Vec<Batch>),
    pub reset: fn(),
}

static OBSERVER: Mutex<Option<SealObserver>> = Mutex::new(None);

pub fn set_seal_observer(observer: Option<SealObserver>) {
    *OBSERVER.lock().unwrap_or_else(|e| e.into_inner()) = observer;
}

/// Identifies the scene being built at a guest Swap. A present outside a
/// render frame cannot be joined to the last scene by tick number alone.
pub fn open_identity() -> Option<(u64, SceneId)> {
    with_step(|step| Some((step.sequence, step.builder.scene()?.id)))
}

fn part_event(e: sim_effects::scene::PartEvent) -> frame_scene::effect::PartEvent {
    use frame_scene::effect::PartKind;
    use sim_effects::scene::Kind;
    frame_scene::effect::PartEvent {
        seq: e.seq,
        tick: e.part.tick,
        kind: match e.kind {
            Kind::Decal => PartKind::Decal,
            Kind::Light => PartKind::Light,
            Kind::Flare => PartKind::Flare,
        },
        tag: e.part.tag,
        effect: e.part.definition,
        position: e.part.position,
        direction: e.part.direction,
        scale: e.part.scale,
        guest_made: e.guest_made,
    }
}

/// The seal's publish time on the host's clock (`timeline::host_clock`,
/// the page's `performance.now` in the web worker): the display-rate loop
/// blends between two scenes by it, on both hosts.
fn published_now() -> Option<Instant> {
    Some(Instant::now())
}

/// After `render_frame_and_present`: seal and publish the scene.
pub fn seal() {
    let _t = engine::frame_ledger::time(engine::frame_ledger::Step::Seal);
    // The guest's `Swap`, for the vblank record (`crate::frame_wait`).
    crate::frame_wait::swapped();
    let particles = crate::native_particle_walk::frame_end();
    let sealed = with_step(|step| {
        let id = step.builder.scene()?.id;
        if id.map_epoch != crate::native_map_work::generation() {
            return None;
        }
        let tick = id.tick;
        let ticks_run = step
            .tick
            .map_or(0, |t| tick.wrapping_sub(t).min(u32::from(u8::MAX)) as u8);
        // The visual effect parts the sim made since the last scene
        // (docs/engine/sim-effects/effects-parts.md).
        let _ = step.builder.push_part_events(sim_effects::scene::take().into_iter().map(part_event));
        let scene = step.builder.seal(Stamp {
            published: published_now(),
            ticks_run,
            menu: step.menu,
        })?;
        native_render::part_scene::account(&scene);
        crate::object_ledger::seal(scene.id);
        step.tick = Some(tick);
        // Publish under the same lock that retires the open and sealed scenes.
        // A slow observer may return after a map change.
        let old = LAST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(Arc::clone(&scene));
        Some((step.sequence, scene, old, step.builder.free_list().clone()))
    });
    let Some((sequence, scene, old, free)) = sealed else {
        return;
    };
    announce(sequence, scene, particles, old, free);
}

/// A sealed scene published: counted, told to the observer, and the one it
/// replaces recycled.
fn announce(
    sequence: u64,
    scene: Arc<FrameScene>,
    particles: Vec<Batch>,
    old: Option<Arc<FrameScene>>,
    free: frame_scene::FreeList,
) {
    SEALED.fetch_add(1, Ordering::Relaxed);
    let observer = *OBSERVER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = observer {
        (o.sealed)(sequence, scene, particles);
    }
    if let Some(old) = old {
        free.recycle(old);
    }
}

/// A scene the caller builds from its own state, published as the frame's
/// in place of the guest-read step: Theater's playback of a film's state
/// track (docs/live/theater-state/theater.md). `build` is given the step's builder and
/// the scene's id (the map epoch and the next frame; it sets the tick) and
/// returns the sealed scene. Nothing of the guest is read.
pub fn publish_with(build: impl FnOnce(&mut SceneBuilder, SceneId) -> Option<Arc<FrameScene>>) -> bool {
    let published = with_step(|step| {
        step.sequence = step.sequence.wrapping_add(1);
        let mut id = SceneId { map_epoch: crate::native_map_work::generation(), frame: step.sequence, tick: step.tick.unwrap_or(0) };
        id.tick = id.tick.wrapping_add(1);
        step.menu = false;
        if step.builder.is_building() {
            UNSEALED.fetch_add(1, Ordering::Relaxed);
        }
        let scene = build(&mut step.builder, id)?;
        step.tick = Some(scene.id.tick);
        let old = LAST.lock().unwrap_or_else(|e| e.into_inner()).replace(Arc::clone(&scene));
        Some((step.sequence, scene, old, step.builder.free_list().clone()))
    });
    let Some((sequence, scene, old, free)) = published else {
        return false;
    };
    announce(sequence, scene, Vec::new(), old, free);
    true
}

fn reset_timeline(why: Cut) {
    with_step(|step| {
        if step.builder.is_building() {
            UNSEALED.fetch_add(1, Ordering::Relaxed);
        }
        step.builder.discard(why);
        crate::object_ledger::clear();
        step.visibility_lens = VisibilityLens::Retail;
        step.tick = None;
        LAST.lock().unwrap_or_else(|e| e.into_inner()).take();
    });
    let observer = *OBSERVER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(o) = observer {
        (o.reset)();
    }
}

/// Map activation invalidates renderer pins even before its first frame.
pub(crate) fn map_changed() {
    reset_timeline(Cut::MAP);
    visibility_arms_new_map();
}

/// Snapshot restoration also abandons any guest entry/slot scopes.
pub fn forget() {
    reset_timeline(Cut::LOAD);
    with_step(|step| {
        step.presentation = None;
        PRESENT_READY.store(false, Ordering::Release);
        step.visibility.forget();
    });
    visibility_arms_new_map();
    crate::effects_shadow::forget();
    crate::native_hud::ui_overlay::forget();
}

/// A new map, or a snapshot restore: the gather's setup arm and the light
/// frusta arm learn again.
fn visibility_arms_new_map() {
    crate::native_scene_lists::visibility_setup::new_map();
    engine::light_frusta::arm::new_map();
}

/// The scene sealed last.
pub fn last() -> Option<Arc<FrameScene>> {
    LAST.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|s| s.id.map_epoch == crate::native_map_work::generation())
        .cloned()
}

/// The step's counters, for `render.scene`.
pub fn counters() -> Vec<(&'static str, u64)> {
    vec![
        ("scenes_sealed", SEALED.load(Ordering::Relaxed)),
        ("scenes_unsealed", UNSEALED.load(Ordering::Relaxed)),
        ("scene_views", VIEWS.load(Ordering::Relaxed)),
        ("scene_no_camera", NO_CAMERA.load(Ordering::Relaxed)),
        ("scene_refused_writes", REFUSED.load(Ordering::Relaxed)),
        ("scene_layers", LAYERS.load(Ordering::Relaxed)),
        ("scene_layer_items", LAYER_ITEMS.load(Ordering::Relaxed)),
        (
            "scene_layer_remainder",
            LAYER_REMAINDER.load(Ordering::Relaxed),
        ),
        ("scene_layers_unread", LAYER_UNREAD.load(Ordering::Relaxed)),
        ("scene_fog_views", LATE_VIEWS[0].load(Ordering::Relaxed)),
        ("scene_fog_gate_held", LATE_GATED[0].load(Ordering::Relaxed)),
        ("scene_fog_drawn", LATE_DRAWN[0].load(Ordering::Relaxed)),
        ("scene_fog_parts", LATE_PARTS[0].load(Ordering::Relaxed)),
        ("scene_water_views", LATE_VIEWS[1].load(Ordering::Relaxed)),
        (
            "scene_water_gate_held",
            LATE_GATED[1].load(Ordering::Relaxed),
        ),
        ("scene_water_drawn", LATE_DRAWN[1].load(Ordering::Relaxed)),
        ("scene_water_parts", LATE_PARTS[1].load(Ordering::Relaxed)),
        ("scene_post_views", POST_VIEWS.load(Ordering::Relaxed)),
        ("scene_post_effects", POST_EFFECTS.load(Ordering::Relaxed)),
        ("scene_post_unplaced", POST_UNPLACED.load(Ordering::Relaxed)),
        ("scene_guest_lens_fit_applied", GUEST_FIT[0].load(Ordering::Relaxed)),
        ("scene_guest_lens_fit_networked", GUEST_FIT[1].load(Ordering::Relaxed)),
        ("scene_guest_lens_fit_other_caller", GUEST_FIT[2].load(Ordering::Relaxed)),
        ("scene_guest_lens_fit_unchanged", GUEST_FIT[3].load(Ordering::Relaxed)),
        ("scene_guest_lens_fit_last_caller", GUEST_FIT_LAST_CALLER.load(Ordering::Relaxed)),
        ("scene_guest_lens_ocean_widened", OCEAN_GRID[0].load(Ordering::Relaxed)),
        ("scene_guest_lens_ocean_retail", OCEAN_GRID[1].load(Ordering::Relaxed)),
    ]
    .into_iter()
    .chain(engine::visibility_setup::arm::counters())
    .chain(engine::light_frusta::arm::counters())
    .chain(crate::native_lights::slot_visibility::counters())
    .chain(crate::native_decorators::counters())
    .chain(native_render::decal_scene::counters())
    .chain(native_render::part_scene::counters())
    .chain(native_render::shader_cache::counters())
    .chain(native_render::stage_images::shared_counters())
    .chain(native_render::object_pass_memo_counters())
    .chain(native_render::object_stage_texture_counters())
    .collect()
}

#[derive(Default)]
pub struct FrameSceneStep {
    pub present: Option<Arc<dyn PresentObserver>>,
}

impl Feature for FrameSceneStep {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            ID,
            "The frame step's scene: camera, world and objects extracted for the native renderer",
        ).always_on()
        .doc("docs/engine/frame-scene/frame-scene.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // The scene being written and the last one sealed, both rebuilt
        // every frame from guest memory; a load marks the next one a cut.
        b.snapshot(hooks::SnapshotPolicy::section(Vec::new, |_, _| {
            forget();
            Ok(())
        }));
        let present = self.present.clone();
        b.render_row(
            hooks::render_rows::At::Start,
            hooks::Kind::ObserveBefore,
            "begin the frame scene",
            move |rt, _| begin(&*rt.memory(), present.as_ref()),
        );
        // The frame step's exit, after the present and the render-private
        // stores' `leave` rows (an observe-after runs last at an `At`), so
        // `RENDER_FRAME`'s chain has nothing after its body
        // (docs/engine/sim-bridge/sim-render-split.md, "The scene thread").
        b.render_row(
            hooks::render_rows::At::FrameEnd,
            hooks::Kind::ObserveAfter,
            "frame_scene_seal",
            |_, _| seal(),
        );
        Ok(())
    }
}

/// Widescreen projection, FOV and headset margins can all admit extra
/// portals. Size the native flood for the lens that actually crosses them,
/// or a full pool drops rooms behind windows as the camera turns.
fn gather_limits(camera: &frame_scene::RenderCamera) -> scene_extract::visibility::flood::Limits {
    use scene_extract::visibility::flood::{Lens, Limits};
    Lens::new(camera).map_or(Limits::RETAIL, |lens| Limits::for_window(lens.window))
}

#[cfg(test)]
mod tests {
    #[test]
    fn widescreen_flood_has_room_for_portals_beyond_the_retail_pool() {
        use scene_extract::visibility::flood::Limits;
        let mut camera = frame_scene::RenderCamera { fov: 0.9, ..test_camera() };
        assert_eq!(super::gather_limits(&camera), Limits::RETAIL);
        // Horizontal 80 degrees at 16:9, with the display lens in the
        // projection record. No headset or reprojection margin.
        let sx = 1.0 / 40.0_f32.to_radians().tan();
        camera.viewport = [0, 0, 1080, 1920];
        camera.projection_xy = Some([sx, sx * 16.0 / 9.0, 0.0, 0.0]);
        assert_eq!(super::gather_limits(&camera), Limits::scaled(2));
        camera.projection_xy = Some([2.0, 2.0, 0.0, 0.0]);
        assert_eq!(super::gather_limits(&camera), Limits::RETAIL);
    }

    #[test]
    fn the_casters_are_tested_against_the_cover_only_while_one_is_held() {
        let retail = frame_scene::RenderCamera { fov: 1.0, ..test_camera() };
        let gather = frame_scene::RenderCamera { fov: 2.0, ..retail };
        assert_eq!(super::caster_camera(None, gather, retail), retail);
        assert_eq!(super::caster_camera(Some(gather), gather, retail), gather);
    }

    fn test_camera() -> frame_scene::RenderCamera {
        frame_scene::RenderCamera {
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
    use super::*;

    const GREY: [f32; 4] = [0.25, 0.25, 0.5, 0.0];

    fn game(view: u8) -> ViewKey {
        ViewKey {
            kind: ViewKind::Game,
            player: view,
            view,
        }
    }

    fn camera() -> Camera {
        Camera {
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

    /// The game view's sorted effects and flares are drawn after its first
    /// person opened a view: a projectile's contrail or light volume goes
    /// to the game view, drawn with the world's camera and depth; the first
    /// person's own rows (and the flare pass) go to the open view. Pushed to the open view,
    /// a bolt was drawn under the first person's projection: missing or a
    /// dark streak in first person, right in third person or the death cam.
    #[test]
    fn world_effects_drawn_after_the_first_person_opens_go_to_the_game_view() {
        use frame_scene::effect::{EffectItem, EffectMaterial, Ribbon};
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(game(0), camera()).unwrap();
        b.open_view(ViewKey { kind: ViewKind::FirstPerson, ..game(0) }, camera()).unwrap();
        let material = EffectMaterial { bitmap: 0xe000_0002, image: 0, blend: 3, flags: 0, map_flags: 0 };
        let ribbon = |effect| EffectItem::Ribbon(Ribbon { effect, vertices: vec![0; 48], stride: 24, material });
        push_effect_into(&mut b, ribbon(1), true).unwrap();
        push_effect_into(&mut b, ribbon(2), false).unwrap();
        let s = b.seal(Stamp::default()).unwrap();
        assert_eq!(s.views[0].effects.items(), [ribbon(1)], "the bolt's ribbon is the game view's");
        assert_eq!(s.views[1].effects.items(), [ribbon(2)], "the weapon's own row stays in the first person's");
    }

    /// The first game view's clear is the frame's opening clear, and a
    /// second view that clears to the same colour keeps it: the sky's
    /// blended layers (Ascension's clouds) draw over it, not over black.
    #[test]
    fn the_game_views_clear_colour_opens_the_frame() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        set_game_clear(&mut b, game(0), Some(GREY));
        b.open_view(game(0), camera()).unwrap();
        set_game_clear(&mut b, game(1), Some(GREY));
        assert_eq!(b.scene().unwrap().clear_colour, Some(GREY));
    }

    /// The frame graph clears once per frame: split views that clear to
    /// different colours are a named gap (a panic under `H2_GAPS=panic`);
    /// without the panic the first clear stays.
    #[test]
    #[should_panic(expected = "per-view clears are not drawn")]
    fn split_views_with_other_clears_are_a_named_gap() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        set_game_clear(&mut b, game(0), Some(GREY));
        b.open_view(game(0), camera()).unwrap();
        set_game_clear(&mut b, game(1), Some([0.0, 0.0, 0.0, 0.0]));
    }

    /// The texture camera's view comes before the game record's, under the
    /// same guest view index (0). A late pass in it (the ocean, the post)
    /// files into the open view by that index: read as 0, it found no game
    /// view of the scene and opened one, so the sorted layer 15 that came
    /// after ran in a view the texture view's objects were not queued for.
    /// Read as the scene's (`0x80`), it is the open view.
    #[test]
    fn a_late_pass_in_the_texture_view_files_into_that_view() {
        let texture = ViewKey { kind: ViewKind::Game, player: u8::MAX, view: 0x80 };
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(texture, camera()).unwrap();
        assert_eq!(game_view_of(&b, 0), None, "by the guest's index the scene has no game view yet");
        assert_eq!(game_view_of(&b, crate::one_frame::scene_view(0) as u8), None, "the flag is off");
        crate::one_frame::set_texture_view_for_test(true);
        let found = game_view_of(&b, crate::one_frame::scene_view(0) as u8);
        crate::one_frame::set_texture_view_for_test(false);
        assert_eq!(found, Some(texture));
    }

    #[test]
    #[should_panic(expected = "game view 0 has no clear")]
    fn a_game_view_without_a_clear_is_a_gap() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        set_game_clear(&mut b, game(0), None);
    }

    #[test]
    fn head_look_turns_only_its_own_game_view() {
        let head = HeadLook { player: 0, yaw: 0.5, pitch: 0.2 };
        let (turned, applied) = head_turned(head, game(0), camera());
        let Some(applied) = applied else {
            panic!("the offset's own view turns");
        };
        assert_eq!((applied.yaw, applied.pitch), (0.5, 0.2));
        // The forward's heading is the game's yaw plus the offset's, and
        // its elevation the offset's pitch: the turn preserves length.
        let heading = turned.forward[1].atan2(turned.forward[0]);
        assert!((heading - 0.5).abs() < 1e-5, "{turned:?}");
        assert!((turned.forward[2].asin() - 0.2).abs() < 1e-5, "{turned:?}");
        // Another player's view, a playerless one and the texture camera's
        // (its index carries VIEW_BIT) keep the game's camera.
        for key in [game(1), ViewKey { player: u8::MAX, ..game(0) }, ViewKey {
            view: crate::one_frame::VIEW_BIT,
            ..game(0)
        }] {
            assert_eq!(head_turned(head, key, camera()), (camera(), None), "{key:?}");
        }
        // So does a zero offset: the drawn camera is the game's own.
        let still = HeadLook { player: 0, yaw: 0.0, pitch: 0.0 };
        assert_eq!(head_turned(still, game(0), camera()), (camera(), None));
        // And a view that is not a game view (a menu's).
        let menu = ViewKey { kind: ViewKind::Alternate, player: 0, view: 0 };
        assert_eq!(head_turned(head, menu, camera()), (camera(), None));
    }

    #[test]
    fn the_published_offset_is_read_back_until_the_next_one() {
        let restore = head_look();
        let head = HeadLook { player: 2, yaw: 0.3, pitch: -0.1 };
        set_head_look(Some(head));
        assert_eq!(head_look(), Some(head));
        set_head_look(None);
        assert_eq!(head_look(), None);
        set_head_look(restore);
    }
}

/// The object list's room for a headset gather: retail's `capacity` times
/// how many times `limits` scale retail's flood pools.
pub(crate) fn headset_object_capacity(capacity: usize, limits: &scene_extract::visibility::flood::Limits) -> usize {
    let factor = (limits.nodes / scene_extract::visibility::flood::Limits::RETAIL.nodes).max(1);
    capacity.saturating_mul(factor)
}

#[cfg(test)]
mod headset_capacity_tests {
    use super::*;
    use scene_extract::visibility::flood::Limits;

    #[test]
    fn a_headset_gather_lists_as_many_times_retails_objects_as_its_flood_scales_the_pools() {
        assert_eq!(headset_object_capacity(256, &Limits::RETAIL), 256);
        assert_eq!(headset_object_capacity(256, &Limits::scaled(4)), 1024);
    }
}
