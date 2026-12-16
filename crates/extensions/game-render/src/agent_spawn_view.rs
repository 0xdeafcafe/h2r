//! A private spectator camera for photographing the currently loaded
//! scenario: `render.spawn_view` at a player starting location, and
//! `render.view` at an explicit eye (docs/extensions/agent/agent-api.md).
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use agent_proto::{RpcError, code};
use agent_proto_render::{CaptureCamera, CurrentView, CurrentViewParams, FlycamParams, FlycamReply, SpawnViewParams, ViewParams, ViewRequest, method};
use guest_layout::{GuestMemory, points};
use engine::render_loop::views::VIEW_STRIDE;
use hooks::Builder;
use serde_json::{Value, json};

use crate::agent_flycam::{Flycam, Placed};
use crate::coop_players::layout::SCENARIO_STARTS;
use crate::spectator_view::{Pose, draw_world_view, drawn_view};

/// Where a selected camera came from, for its reply.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Origin {
    /// `render.spawn_view`: a player starting location.
    Start { index: u32, count: u32 },
    /// `render.view`: an explicit eye.
    Eye,
}

struct View {
    origin: Origin,
    scenario: u32,
    pose: Pose,
    /// Horizontal degrees; `None` keeps the drawn view's own lens.
    fov: Option<f32>,
    /// The current frame's game views draw this view in place of the
    /// game's (set at their start, taken at their end).
    placed: AtomicBool,
    /// A frame drew this view with every stage's work in it.
    drawn: AtomicBool,
}

impl View {
    /// The game views' frame that placed this view has ended. It counts
    /// as drawn only when no stage held its work back for resources still
    /// loading (`render_bridge::frame_wait::held`): the object models,
    /// the sky or the world of a map that has just loaded draw nothing
    /// until they are resident, and that frame is not the scene.
    fn frame_ended(&self, held: Option<&str>) -> bool {
        if !self.placed.swap(false, Ordering::AcqRel) || held.is_some() {
            return false;
        }
        self.drawn.store(true, Ordering::Release);
        true
    }

    /// The pose to draw while the scenario it was chosen in is loaded.
    fn resolve(&self, m: &dyn GuestMemory) -> Option<(Pose, Option<f32>)> {
        (GuestMemory::u32(m, points::SCENARIO.base).ok() == Some(self.scenario))
            .then_some((self.pose, self.fov))
    }

    /// The free camera as a private view.
    fn flown(placed: Placed) -> Self {
        Self {
            origin: Origin::Eye,
            scenario: placed.scenario,
            pose: placed.pose,
            fov: Some(placed.fov),
            placed: AtomicBool::new(false),
            drawn: AtomicBool::new(false),
        }
    }

    fn reply(&self) -> Value {
        match self.origin {
            Origin::Start { index, count } => json!({
                "index": index,
                "count": count,
                "position": self.pose.position,
                "yaw": self.pose.yaw,
            }),
            Origin::Eye => json!({
                "eye": self.pose.position,
                "yaw": self.pose.yaw,
                "pitch": self.pose.pitch,
                "fov": self.fov,
            }),
        }
    }
}

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, message)
}

fn unreadable() -> RpcError {
    RpcError::new(
        code::UNAVAILABLE,
        "no readable player starting location in the current scenario",
    )
}

fn loaded_scenario(m: &dyn GuestMemory) -> Option<u32> {
    m.u32(points::SCENARIO.base).ok().filter(|v| *v != 0)
}

/// An editor game starts in its own process. Keep the launch pose separate
/// from the selected camera, which GAME_ACTIVATE releases on every map.
static OPENING: std::sync::OnceLock<Opening> = std::sync::OnceLock::new();

/// Studio supplies the same pose as `render.view` for the first held draw,
/// before the agent can accept a camera request.
pub fn set_editor_view(json: &str) -> Result<(), String> {
    OPENING.set(Opening::parse(json)?).map_err(|_| "opening view already set".into())
}

/// A parked renderer can load the selected map while Studio still computes
/// the camera. Do not wait on the pipe until the first loaded world draw.
pub fn defer_editor_view(
    read: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
    failed: impl FnOnce(String) + Send + 'static,
) -> Result<(), String> {
    OPENING.set(Opening::deferred(read, failed)).map_err(|_| "opening view already set".into())
}

type OpeningEye = Box<dyn FnOnce() -> Option<ViewRequest> + Send>;

struct Opening {
    request: Mutex<Option<OpeningEye>>,
    taken: AtomicBool,
}

impl Opening {
    fn check(json: &str) -> Result<ViewRequest, String> {
        let request = serde_json::from_str::<ViewParams>(json).map_err(|e| e.to_string())?.check()?;
        if request == ViewRequest::Reset {
            return Err("the opening view needs an eye, yaw and pitch".into());
        }
        Ok(request)
    }

    fn new(request: OpeningEye) -> Self {
        Self { request: Mutex::new(Some(request)), taken: AtomicBool::new(false) }
    }

    fn parse(json: &str) -> Result<Self, String> {
        let request = Self::check(json)?;
        Ok(Self::new(Box::new(move || Some(request))))
    }

    fn deferred(
        read: impl FnOnce() -> Result<Option<String>, String> + Send + 'static,
        failed: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        Self::new(Box::new(move || {
            match read().and_then(|json| json.as_deref().map(Self::check).transpose()) {
                Ok(request) => request,
                Err(error) => {
                    failed(error);
                    None
                }
            }
        }))
    }

    fn take(&self, loaded: bool, views: &SpawnViews, memory: impl FnOnce(ViewRequest) -> Option<View>) {
        if !loaded || self.taken.swap(true, Ordering::AcqRel) {
            return;
        }
        let read = self.request.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(request) = read.and_then(|read| read()) else { return };
        // A newer camera from the tool wins, including a live flight.
        if views.private().is_none() && let Some(view) = memory(request) {
            views.select(Some(Arc::new(view)));
        }
    }
}

/// An explicit eye in the loaded scenario.
fn eye(m: &dyn GuestMemory, request: ViewRequest) -> Result<View, RpcError> {
    let ViewRequest::Pose {
        eye,
        yaw,
        pitch,
        fov,
    } = request
    else {
        return Err(invalid("reset has no pose"));
    };
    let scenario =
        loaded_scenario(m).ok_or_else(|| RpcError::new(code::UNAVAILABLE, "no scenario loaded"))?;
    Ok(View {
        origin: Origin::Eye,
        scenario,
        pose: Pose {
            position: eye,
            yaw,
            pitch,
        },
        fov,
        placed: AtomicBool::new(false),
        drawn: AtomicBool::new(false),
    })
}

/// The view being drawn for `seat`: the private camera while it is selected
/// and its scenario is loaded, else the game's own view record. A private
/// view without a lens of its own keeps the lens the game draws.
fn current(
    m: &dyn GuestMemory,
    seat: u8,
    private: Option<&View>,
) -> Result<CurrentView, RpcError> {
    let drawn = drawn_view(m, seat).and_then(|d| CurrentView::looking(d.eye, d.forward, d.fov));
    if let Some((pose, fov)) = private.and_then(|view| view.resolve(m)) {
        let fov = fov.or(drawn.map(|view| view.fov)).ok_or_else(|| {
            RpcError::new(code::UNAVAILABLE, "no drawn view to take the lens from")
        })?;
        let view = CurrentView::looking(pose.position, pose.axes().0, fov)
            .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "the private view is not finite"))?;
        // Keep the heading and pitch the private view was given.
        return Ok(CurrentView {
            yaw: pose.yaw,
            pitch: pose.pitch,
            private: true,
            ..view
        });
    }
    drawn.ok_or_else(|| {
        RpcError::new(
            code::UNAVAILABLE,
            format!("no view is drawn for seat {seat} (no world, or a cinematic)"),
        )
    })
}

/// Where a flight starts: the view being drawn for seat 0, the private one
/// if there is one, with its lens.
fn flight_start(m: &dyn GuestMemory, private: Option<&View>) -> Result<Placed, RpcError> {
    let view = current(m, 0, private)?;
    let scenario =
        loaded_scenario(m).ok_or_else(|| RpcError::new(code::UNAVAILABLE, "no scenario loaded"))?;
    Ok(Placed {
        scenario,
        pose: Pose { position: view.eye, yaw: view.yaw, pitch: view.pitch },
        fov: view.fov,
    })
}

/// The loaded scenario's player starting locations: the same block the
/// scenario editor calls StartingLocations.
pub struct Starts {
    scenario: u32,
    count: u32,
    data: u32,
}

impl Starts {
    /// The loaded scenario's starts, if it has a readable, nonempty block.
    pub fn read(m: &dyn GuestMemory) -> Option<Self> {
        let scenario = loaded_scenario(m)?;
        let block = scenario.checked_add(SCENARIO_STARTS)?;
        let count = m.u32(block).ok().filter(|&n| n > 0)?;
        let data = m.u32(block.checked_add(4)?).ok()?;
        Some(Self { scenario, count, data })
    }

    /// The standing eye at start `index`: 0.64 above it, level, along its
    /// facing. `None` for an index outside the block or an unreadable or
    /// non-finite start.
    pub fn eye(&self, m: &dyn GuestMemory, index: u32) -> Option<Pose> {
        if index >= self.count || self.data == 0 {
            return None;
        }
        let at = index.checked_mul(0x34)?.checked_add(self.data)?;
        at.checked_add(15)?;
        let mut position = m.vec3(at).ok()?;
        position[2] += 0.64; // Standing eye height, as in Theater's player camera.
        let yaw = m.f32(at + 12).ok()?;
        position.into_iter().chain([yaw]).all(f32::is_finite).then(|| Pose {
            position,
            yaw: yaw.rem_euclid(std::f32::consts::TAU),
            pitch: 0.0,
        })
    }
}

fn spawn(m: &dyn GuestMemory, index: u32, yaw_offset: f32) -> Result<View, RpcError> {
    let starts = Starts::read(m).ok_or_else(unreadable)?;
    if index >= starts.count {
        return Err(invalid(format!("spawn index {index} outside 0..{}", starts.count)));
    }
    let mut pose = starts.eye(m, index).ok_or_else(unreadable)?;
    pose.yaw += yaw_offset;
    if !pose.yaw.is_finite() {
        return Err(unreadable());
    }
    pose.yaw = pose.yaw.rem_euclid(std::f32::consts::TAU);
    Ok(View {
        origin: Origin::Start { index, count: starts.count },
        scenario: starts.scenario,
        pose,
        fov: None,
        placed: AtomicBool::new(false),
        drawn: AtomicBool::new(false),
    })
}

/// The eye view's pose for the display frames
/// (`native_render::live_view`); any other camera, or none, gives the view
/// back to the scene's own. Without the renderer's crate there are no
/// display frames.
fn publish_live(view: Option<&View>) {
    #[cfg(feature = "gpu")]
    native_render::live_view::set(view.filter(|v| v.origin == Origin::Eye).map(|v| {
        let (forward, up) = v.pose.axes();
        native_render::live_view::Eye { position: v.pose.position, forward, up }
    }));
    #[cfg(not(feature = "gpu"))]
    let _ = view;
}

pub struct SpawnViews {
    active: AtomicBool,
    selected: Mutex<Option<Arc<View>>>,
    /// The free camera `render.flycam` flies. It and the selected view
    /// are the one private camera: starting either ends the other.
    fly: Arc<Flycam>,
}

impl Default for SpawnViews {
    fn default() -> Self {
        Self::with_flycam(crate::agent_flycam::shared())
    }
}

/// The views' render-row hooks as core's `agent-frames` observer installs
/// them ([`crate::agent_frames::ViewHooks`]).
pub struct SpawnViewHooks(pub Arc<SpawnViews>);

impl crate::agent_frames::ViewHooks for SpawnViewHooks {
    fn install_hooks(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        self.0.install_hooks(b)
    }
}

impl SpawnViews {
    /// The views with `fly` as their free camera (a test's own).
    pub fn with_flycam(fly: Arc<Flycam>) -> Self {
        Self { active: AtomicBool::new(false), selected: Mutex::new(None), fly }
    }

    /// The private view to draw and report now: the selected one, or the
    /// free camera's pose.
    fn private(&self) -> Option<Arc<View>> {
        let selected = self.selected.lock().unwrap_or_else(|e| e.into_inner()).clone();
        selected.or_else(|| self.fly.placed().map(|placed| Arc::new(View::flown(placed))))
    }

    /// A reset, a map change or a new game releases the camera; a pending
    /// request answers `INTERRUPTED`.
    fn release(&self) {
        self.select(None);
    }

    fn select(&self, view: Option<Arc<View>>) {
        self.fly.stop();
        let mut selected = self.selected.lock().unwrap_or_else(|e| e.into_inner());
        self.active.store(view.is_some(), Ordering::Release);
        publish_live(view.as_deref());
        *selected = view;
    }

    /// `render.view.live`: the placed eye view takes a new pose now. The
    /// guest's next frame draws it, and the display frames between the
    /// guest's frames draw it at once (`native_render::live_view`), so an
    /// editor camera moves at the display rate. Refused unless a
    /// `render.view` eye is selected.
    fn move_to(&self, pose: Pose, fov: Option<f32>) -> Result<Value, RpcError> {
        let current = self.selected.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(current) = current.filter(|v| v.origin == Origin::Eye) else {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "no private eye view to move: place one with render.view first",
            ));
        };
        let view = Arc::new(View {
            origin: Origin::Eye,
            scenario: current.scenario,
            pose,
            fov,
            placed: AtomicBool::new(false),
            // The scenario is the one it was drawn in: not waited for again.
            drawn: AtomicBool::new(current.drawn.load(Ordering::Acquire)),
        });
        self.select(Some(view.clone()));
        Ok(view.reply())
    }

    pub fn install_hooks(
        self: &Arc<Self>,
        b: &mut Builder,
    ) -> Result<(), hooks::BuildError> {
        let scratch = b.guest_alloc(VIEW_STRIDE, runtime::guest::Permissions::RW)?;
        let views = self.clone();
        b.render_row(
            hooks::render_rows::At::Start,
            hooks::Kind::Before,
            "draw agent spawn camera",
            move |rt, records| {
                if let Some(opening) = OPENING.get() && !opening.taken.load(Ordering::Acquire) {
                    opening.take(crate::level_boot::loaded_at().is_some(), &views, |request| {
                        eye(&*rt.memory(), request).ok()
                    });
                }
                if views.active.load(Ordering::Acquire) || views.fly.is_on() {
                    if let Some(view) = views.private() {
                        let drawn = draw_world_view(&mut *rt.memory(), records, scratch, |m, _| {
                            view.resolve(m)
                        });
                        if drawn {
                            // Placement stamp only. The render thread reads the selected
                            // pose and changes only its private view and call context;
                            // the views' end decides whether the frame drew it whole.
                            view.placed.store(true, Ordering::Release);
                            crate::render_agent::CAPTURE.note_drawn_camera(|| {
                                let map = crate::health::loaded_map_name(&*rt.memory()).ok()?;
                                let (forward, up) = view.pose.axes();
                                Some((
                                    map,
                                    CaptureCamera {
                                        position: view.pose.position,
                                        forward,
                                        up,
                                    },
                                ))
                            });
                        }
                    }
                }
            },
        )
        .after_feature("theater-camera")
        .context_only();
        let views = self.clone();
        b.render_row(
            hooks::render_rows::At::End,
            hooks::Kind::ObserveAfter,
            "agent spawn camera drawn",
            move |_, _| {
                let selected = views
                    .selected
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                if let Some(view) = selected {
                    view.frame_ended(render_bridge::frame_wait::held());
                }
            },
        )
        .context_only();
        let views = self.clone();
        b.raw().observe_before(
            &points::GAME_ACTIVATE,
            "release agent spawn camera",
            move |_| {
                views.release();
                crate::render_agent::CAPTURE.clear_drawn_camera();
            },
        );
        Ok(())
    }

    pub fn install_method(self: &Arc<Self>, agent: &agent::Agent) {
        self.install_current(agent);
        self.install_live(agent);
        self.install_flycam(agent);
        // Each places or reads a view in the loaded scenario: during a map
        // load they are refused at once (`code::LOADING`), not held.
        for name in [
            method::RENDER_SPAWN_VIEW,
            method::RENDER_VIEW,
            method::RENDER_VIEW_CURRENT,
            method::RENDER_FLYCAM,
        ] {
            agent.refuse_while_loading(name);
        }
        let views = self.clone();
        agent.add_game_method(
            method::RENDER_SPAWN_VIEW,
            agent::Access::Act,
            move |params, ctx| {
                let request: SpawnViewParams =
                    serde_json::from_value(params).map_err(|err| invalid(err.to_string()))?;
                if request.reset && request.index.is_none() && request.yaw_offset.is_none() {
                    views.select(None);
                    return Ok(json!({ "reset": true }));
                }
                let index = request.index.filter(|_| !request.reset).ok_or_else(|| {
                    invalid("supply index and optional yaw_offset, or reset:true")
                })?;
                let offset = request.yaw_offset.unwrap_or_default();
                if !offset.is_finite() {
                    return Err(invalid("yaw_offset must be finite"));
                }
                let view = ctx.read_guest(|m| spawn(m, index, offset))??;
                views.answer_when_drawn(view, ctx);
                Ok(Value::Null)
            },
        );
        let views = self.clone();
        agent.add_game_method(
            method::RENDER_VIEW,
            agent::Access::Act,
            move |params, ctx| {
                let request = serde_json::from_value::<ViewParams>(params)
                    .map_err(|err| invalid(err.to_string()))?
                    .check()
                    .map_err(invalid)?;
                if request == ViewRequest::Reset {
                    views.release();
                    return Ok(json!({ "reset": true }));
                }
                let view = ctx.read_guest(|m| eye(m, request))??;
                views.answer_when_drawn(view, ctx);
                Ok(Value::Null)
            },
        );
    }

    /// `render.view.live`, answered on the connection when it arrives (a
    /// game method waits for a game boundary, and a camera sent at the
    /// display rate would queue behind them).
    fn install_live(self: &Arc<Self>, agent: &agent::Agent) {
        let views = self.clone();
        agent.add_connection_read(method::RENDER_VIEW_LIVE, move |params| {
            let request = serde_json::from_value::<ViewParams>(params)
                .map_err(|err| invalid(err.to_string()))?
                .check()
                .map_err(invalid)?;
            let ViewRequest::Pose { eye, yaw, pitch, fov } = request else {
                return Err(invalid("render.view.live moves a pose; release the view with render.view {reset: true}"));
            };
            views.move_to(Pose { position: eye, yaw, pitch }, fov)
        });
    }

    /// `render.flycam`: on starts the free camera at the view the game
    /// draws for seat 0 (or the private one); off gives the view back.
    fn install_flycam(self: &Arc<Self>, agent: &agent::Agent) {
        let views = self.clone();
        agent.add_game_method(method::RENDER_FLYCAM, agent::Access::Act, move |params, ctx| {
            let request = if params.is_null() {
                FlycamParams::default()
            } else {
                serde_json::from_value::<FlycamParams>(params).map_err(|err| invalid(err.to_string()))?
            }
            .check()
            .map_err(invalid)?;
            if let Some(speed) = request.speed {
                views.fly.set_speed(speed);
            }
            match request.on {
                Some(true) if !views.fly.is_on() => {
                    let private = views.private();
                    let placed = ctx.read_guest(|m| flight_start(m, private.as_deref()))??;
                    // The free camera replaces a selected private view.
                    views.select(None);
                    views.fly.start(placed);
                }
                Some(false) => views.fly.stop(),
                _ => {}
            }
            serde_json::to_value(views.flycam_reply())
                .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
        });
    }

    fn flycam_reply(&self) -> FlycamReply {
        let placed = self.fly.placed();
        let (yaw, pitch) = placed.map(|p| (p.pose.yaw, p.pose.pitch)).unzip();
        FlycamReply {
            on: placed.is_some(),
            speed: self.fly.speed(),
            eye: placed.map(|p| p.pose.position),
            yaw,
            pitch,
            fov: placed.map(|p| p.fov),
        }
    }

    /// `render.view.current`: read-only, at the tick boundary.
    pub fn install_current(self: &Arc<Self>, agent: &agent::Agent) {
        let views = self.clone();
        agent.add_game_method(
            method::RENDER_VIEW_CURRENT,
            agent::Access::Read,
            move |params, ctx| {
                let request = if params.is_null() {
                    CurrentViewParams::default()
                } else {
                    serde_json::from_value::<CurrentViewParams>(params)
                        .map_err(|err| invalid(err.to_string()))?
                };
                let seat = request.check().map_err(invalid)?;
                let private = views.private();
                let view = ctx.read_guest(|m| current(m, seat, private.as_deref()))??;
                serde_json::to_value(view).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
            },
        );
    }

    /// Selects `view` and answers once the world renderer has drawn it.
    fn answer_when_drawn(self: &Arc<Self>, view: View, ctx: &mut agent::GameCtx<'_>) {
        let mut pending = self.pending(view);
        ctx.defer(agent::DEFER_TICKS_MAX, Box::new(move |_| pending.reply()));
    }

    fn pending(self: &Arc<Self>, view: View) -> Pending {
        let view = Arc::new(view);
        self.select(Some(view.clone()));
        Pending {
            views: self.clone(),
            view,
            accepted: false,
        }
    }
}

/// A timed-out request releases its camera. An interrupted request leaves
/// the replacement camera alone.
struct Pending {
    views: Arc<SpawnViews>,
    view: Arc<View>,
    accepted: bool,
}

impl Pending {
    fn reply(&mut self) -> Option<Result<Value, RpcError>> {
        let current = self
            .views
            .selected
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !current.as_ref().is_some_and(|v| Arc::ptr_eq(v, &self.view)) {
            return Some(Err(RpcError::new(
                code::INTERRUPTED,
                "agent camera replaced, reset or map changed",
            )));
        }
        if !self.view.drawn.load(Ordering::Acquire) {
            return None;
        }
        self.accepted = true;
        Some(Ok(self.view.reply()))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.accepted {
            return;
        }
        let mut current = self
            .views
            .selected
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(|v| Arc::ptr_eq(v, &self.view)) {
            *current = None;
            self.views.active.store(false, Ordering::Release);
            publish_live(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    fn scenario() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(points::SCENARIO.base, 0x1000)
            .put_u32(0x1000 + SCENARIO_STARTS, 2)
            .put_u32(0x1004 + SCENARIO_STARTS, 0x2000)
            .put_f32(0x2034, 8.0)
            .put_f32(0x2038, -2.0)
            .put_f32(0x203c, 3.0)
            .put_f32(0x2040, 1.25);
        m
    }

    #[test]
    fn uses_the_selected_scenario_start_and_facing() {
        let mut m = scenario();
        let v = spawn(&m, 1, -0.25).unwrap();
        assert_eq!(v.origin, Origin::Start { index: 1, count: 2 });
        assert_eq!(v.pose.position, [8.0, -2.0, 3.0_f32 + 0.64]);
        assert_eq!(v.pose.yaw, 1.0);
        assert_eq!(spawn(&m, 2, 0.0).err().unwrap().code, code::INVALID_PARAMS);
        m.put_f32(0x2040, f32::NAN);
        assert_eq!(spawn(&m, 1, 0.0).err().unwrap().code, code::UNAVAILABLE);
        m.put_u32(0x1004 + SCENARIO_STARTS, u32::MAX);
        assert!(spawn(&m, 0, 0.0).is_err());
        assert!(spawn(&FakeGuest::new(), 0, 0.0).is_err());
    }

    #[test]
    fn only_acknowledges_a_drawn_view_and_keeps_the_replacement() {
        let views = Arc::new(SpawnViews::default());
        let select = |index| views.pending(spawn(&scenario(), index, 0.0).unwrap());
        let mut old = select(0);
        assert!(old.reply().is_none());
        let mut current = select(1);
        assert_eq!(old.reply().unwrap().unwrap_err().code, code::INTERRUPTED);
        drop(old);
        current.view.drawn.store(true, Ordering::Release);
        assert_eq!(current.reply().unwrap().unwrap()["index"], 1);
        drop(current);
        assert!(views.active.load(Ordering::Acquire));
        drop(select(0));
        assert!(!views.active.load(Ordering::Acquire));
    }

    /// Zanzibar's parity shot: the view was placed while the object
    /// loader still ran, so the frame drew BSP alone. Such a frame does
    /// not answer; the first frame with nothing held back does.
    #[test]
    fn answers_only_after_a_frame_with_nothing_held_back() {
        let views = Arc::new(SpawnViews::default());
        let mut pending = views.pending(spawn(&scenario(), 0, 0.0).unwrap());
        // A frame that did not place the view does not count.
        assert!(!pending.view.frame_ended(None));
        pending.view.placed.store(true, Ordering::Release);
        assert!(!pending.view.frame_ended(Some("objects")));
        assert!(pending.reply().is_none());
        // The held frame's placement is spent: the next frame places it again.
        assert!(!pending.view.frame_ended(None));
        pending.view.placed.store(true, Ordering::Release);
        assert!(pending.view.frame_ended(None));
        assert_eq!(pending.reply().unwrap().unwrap()["index"], 0);
    }

    fn pose_request(fov: Option<f32>) -> ViewRequest {
        ViewParams {
            eye: Some([4.0, -6.0, 2.5]),
            yaw: Some(std::f32::consts::FRAC_PI_2),
            pitch: Some(-0.3),
            fov,
            reset: false,
        }
        .check()
        .unwrap()
    }

    #[test]
    fn opening_eye_waits_for_a_loaded_draw_before_reading_the_pipe() {
        let views = SpawnViews::with_flycam(Arc::new(Flycam::default()));
        let (tx, rx) = std::sync::mpsc::channel();
        let opening = Opening::deferred(
            move || {
                tx.send(()).unwrap();
                Ok(Some(r#"{"eye":[4,5,6],"yaw":0,"pitch":0}"#.into()))
            },
            |error| panic!("{error}"),
        );
        opening.take(false, &views, |_| panic!("the menu cannot draw the editor eye"));
        assert!(rx.try_recv().is_err());
        views.release();
        opening.take(true, &views, |request| eye(&scenario(), request).ok());
        rx.try_recv().unwrap();
        assert_eq!(views.private().unwrap().pose.position, [4., 5., 6.]);
        views.release();
        opening.take(true, &views, |_| panic!("the next map needs no pipe"));
        assert!(views.private().is_none());
    }

    #[test]
    fn opening_eye_accepts_default_and_rejects_a_bad_pipe() {
        let views = SpawnViews::with_flycam(Arc::new(Flycam::default()));
        let default = Opening::deferred(|| Ok(None), |error| panic!("{error}"));
        default.take(true, &views, |_| panic!("the default keeps the normal view"));
        for bad in [Err("early EOF".to_owned()), Ok(Some(r#"{"reset":true}"#.to_owned()))] {
            let (tx, rx) = std::sync::mpsc::channel();
            let opening = Opening::deferred(move || bad, move |error| tx.send(error).unwrap());
            opening.take(true, &views, |_| panic!("an invalid eye is never selected"));
            assert!(!rx.try_recv().unwrap().is_empty());
        }
        assert!(views.private().is_none());
    }

    #[test]
    fn opening_eye_is_for_the_first_loaded_view_only() {
        let views = SpawnViews::with_flycam(Arc::new(Flycam::default()));
        let opening = Opening::parse(r#"{"eye":[1,2,3],"yaw":0,"pitch":0,"fov":75}"#).unwrap();
        let m = scenario();
        opening.take(false, &views, |_| panic!("the menu has no opening eye"));
        views.release();
        opening.take(true, &views, |request| eye(&m, request).ok());
        let view = views.private().unwrap();
        assert_eq!(view.pose.position, [1., 2., 3.]);
        assert_eq!(view.resolve(&m).unwrap().1, Some(75.));
        views.release();
        opening.take(true, &views, |_| panic!("the next map gets no opening eye"));
        assert!(views.private().is_none());
        assert!(Opening::parse(r#"{"reset":true}"#).is_err());
        assert!(Opening::parse(r#"{"eye":[1,2,3],"yaw":0,"pitch":2}"#).is_err());
    }

    #[test]
    fn an_explicit_eye_needs_a_loaded_scenario() {
        assert_eq!(
            eye(&FakeGuest::new(), pose_request(None))
                .err()
                .unwrap()
                .code,
            code::UNAVAILABLE
        );
        assert_eq!(
            eye(&scenario(), ViewRequest::Reset).err().unwrap().code,
            code::INVALID_PARAMS
        );
        let v = eye(&scenario(), pose_request(Some(90.0))).unwrap();
        assert_eq!(
            (v.origin, v.scenario, v.fov),
            (Origin::Eye, 0x1000, Some(90.0))
        );
        assert_eq!(v.pose.position, [4.0, -6.0, 2.5]);
        assert_eq!(
            (v.pose.yaw, v.pose.pitch),
            (std::f32::consts::FRAC_PI_2, -0.3)
        );
        let reply = v.reply();
        assert_eq!(reply["eye"], json!([4.0, -6.0, 2.5]));
        assert_eq!(reply["fov"], json!(90.0));
        assert!(reply.get("index").is_none());
    }

    #[test]
    fn the_pose_reaches_the_private_view() {
        use crate::spectator_view::{
            WORLD_VIEW_RETURN, blank_view, replace_world_view, vertical_fov,
        };
        const STACK: u32 = 0x5000;
        const ORIGINAL: u32 = 0x6000;
        const SCRATCH: u32 = 0x7000;
        let mut original = blank_view();
        original[8..12].copy_from_slice(&0u32.to_le_bytes());
        let mut guest = scenario();
        guest
            .put_u32(STACK, WORLD_VIEW_RETURN)
            .put_u32(STACK + 12, ORIGINAL)
            .put(ORIGINAL, &original)
            .map(SCRATCH, VIEW_STRIDE);
        let view = eye(&guest, pose_request(Some(90.0))).unwrap();
        assert!(replace_world_view(&mut guest, STACK, 1, SCRATCH, |m, _| {
            view.resolve(m)
        }));
        assert_eq!(guest.u32(STACK + 12).unwrap(), SCRATCH);
        let (forward, up) = view.pose.axes();
        for camera in [0x0c, 0x80] {
            assert_eq!(guest.vec3(SCRATCH + camera).unwrap(), [4.0, -6.0, 2.5]);
            assert_eq!(guest.vec3(SCRATCH + camera + 0x0c).unwrap(), forward);
            assert_eq!(guest.vec3(SCRATCH + camera + 0x18).unwrap(), up);
            assert_eq!(
                guest.f32(SCRATCH + camera + 0x28).unwrap(),
                vertical_fov(90.0)
            );
        }
        // Facing +y and looking down.
        assert!(forward[0].abs() < 1e-6 && forward[1] > 0.9 && forward[2] < 0.0);

        // Another scenario loaded: the view is not drawn.
        guest
            .put_u32(STACK + 12, ORIGINAL)
            .put_u32(points::SCENARIO.base, 0x1100);
        assert!(!replace_world_view(
            &mut guest,
            STACK,
            1,
            SCRATCH,
            |m, _| view.resolve(m)
        ));
        assert_eq!(guest.u32(STACK + 12).unwrap(), ORIGINAL);
    }

    #[test]
    fn a_drawn_eye_answers_with_its_pose() {
        let views = Arc::new(SpawnViews::default());
        let mut pending = views.pending(eye(&scenario(), pose_request(None)).unwrap());
        assert!(views.active.load(Ordering::Acquire));
        assert!(pending.reply().is_none());
        pending.view.drawn.store(true, Ordering::Release);
        let reply = pending.reply().unwrap().unwrap();
        assert_eq!(reply["eye"], json!([4.0, -6.0, 2.5]));
        assert_eq!(reply["fov"], Value::Null);
        drop(pending);
        assert!(
            views.active.load(Ordering::Acquire),
            "an answered view stays"
        );
    }

    /// `render.view.live` moves a placed eye at once, keeps it drawn (the
    /// next move does not wait for a frame) and takes nothing else.
    #[test]
    fn a_live_move_needs_a_placed_eye_and_keeps_it_drawn() {
        let views = Arc::new(SpawnViews::default());
        let to = Pose { position: [1.0, 2.0, 3.0], yaw: 0.5, pitch: -0.1 };
        assert_eq!(views.move_to(to, None).unwrap_err().code, code::UNAVAILABLE, "nothing placed");
        let start = views.pending(spawn(&scenario(), 0, 0.0).unwrap());
        assert_eq!(views.move_to(to, None).unwrap_err().code, code::UNAVAILABLE, "a start is not an eye");
        drop(start);

        let mut placed = views.pending(eye(&scenario(), pose_request(None)).unwrap());
        placed.view.drawn.store(true, Ordering::Release);
        assert!(placed.reply().unwrap().is_ok());
        let moved = views.move_to(to, Some(80.0)).unwrap();
        assert_eq!(moved["eye"], json!([1.0, 2.0, 3.0]));
        assert_eq!(moved["fov"], json!(80.0));
        let now = views.selected.lock().unwrap().clone().unwrap();
        assert_eq!((now.pose, now.scenario, now.fov), (to, 0x1000, Some(80.0)));
        assert!(now.drawn.load(Ordering::Acquire), "a moved view is not waited for again");
        assert!(views.active.load(Ordering::Acquire));
        let again = Pose { position: [9.0, 2.0, 3.0], ..to };
        views.move_to(again, None).unwrap();
        assert_eq!(views.selected.lock().unwrap().clone().unwrap().pose, again);
        views.release();
        assert_eq!(views.move_to(to, None).unwrap_err().code, code::UNAVAILABLE, "released");
    }

    #[test]
    fn reset_releases_the_camera_and_interrupts_a_pending_view() {
        let views = Arc::new(SpawnViews::default());
        let mut pending = views.pending(eye(&scenario(), pose_request(None)).unwrap());
        views.release();
        assert!(!views.active.load(Ordering::Acquire));
        assert_eq!(
            pending.reply().unwrap().unwrap_err().code,
            code::INTERRUPTED
        );
    }

    #[test]
    fn a_map_change_interrupts_a_pending_view() {
        // GAME_ACTIVATE's observer calls `release`; the next pending poll
        // answers INTERRUPTED even if the old view was drawn first.
        let views = Arc::new(SpawnViews::default());
        let mut pending = views.pending(eye(&scenario(), pose_request(Some(70.0))).unwrap());
        pending.view.drawn.store(true, Ordering::Release);
        views.release();
        assert_eq!(
            pending.reply().unwrap().unwrap_err().code,
            code::INTERRUPTED
        );
        drop(pending);
        assert!(!views.active.load(Ordering::Acquire));
        assert!(views.selected.lock().unwrap().is_none());
    }

    /// The game draws seat 0 from a record at (1, 2, 3) facing +y with a
    /// 90 degree lens, in scenario `0x1000`.
    fn drawn() -> FakeGuest {
        const RECORD: u32 = 0x0047_f210;
        let mut m = scenario();
        let camera = RECORD + 0x0c;
        m.put_u32(RECORD, 0)
            .put_u32(RECORD + 8, 0)
            .put_f32(camera, 1.0)
            .put_f32(camera + 4, 2.0)
            .put_f32(camera + 8, 3.0)
            .put_f32(camera + 0x0c, 0.0)
            .put_f32(camera + 0x10, 1.0)
            .put_f32(camera + 0x14, 0.0)
            .put_f32(camera + 0x28, crate::spectator_view::vertical_fov(90.0));
        m
    }

    #[test]
    fn the_current_view_is_the_game_record_without_a_private_camera() {
        let m = drawn();
        let view = current(&m, 0, None).unwrap();
        assert_eq!(view.eye, [1.0, 2.0, 3.0]);
        assert!(!view.private);
        assert!((view.fov - 90.0).abs() < 1e-3);
        assert_eq!(current(&m, 1, None).unwrap_err().code, code::UNAVAILABLE);
        assert_eq!(
            current(&FakeGuest::new(), 0, None).unwrap_err().code,
            code::UNAVAILABLE
        );
        // It replays: the pose passes `render.view`'s check.
        assert!(matches!(
            view.view_params().check(),
            Ok(ViewRequest::Pose { fov: Some(_), .. })
        ));
    }

    #[test]
    fn the_current_view_reports_the_private_camera_while_it_is_loaded() {
        let m = drawn();
        let private = eye(&m, pose_request(Some(60.0))).unwrap();
        let view = current(&m, 0, Some(&private)).unwrap();
        assert!(view.private);
        assert_eq!(view.eye, [4.0, -6.0, 2.5]);
        assert_eq!((view.yaw, view.pitch), (std::f32::consts::FRAC_PI_2, -0.3));
        assert_eq!(view.fov, 60.0);
        // `render.view(render.view.current())` selects the same pose.
        let Ok(ViewRequest::Pose { eye, yaw, pitch, fov }) = view.view_params().check() else {
            panic!("not a pose");
        };
        assert_eq!((eye, yaw, pitch, fov), (view.eye, view.yaw, view.pitch, Some(60.0)));
        // Without a lens of its own it keeps the drawn view's.
        let keep = eye_view(&m, pose_request(None));
        let view = current(&m, 0, Some(&keep)).unwrap();
        assert!(view.private && (view.fov - 90.0).abs() < 1e-3);
        // Another scenario loaded: the private camera is not drawn.
        let mut other = drawn();
        other.put_u32(points::SCENARIO.base, 0x1100);
        let view = current(&other, 0, Some(&private)).unwrap();
        assert!(!view.private);
        assert_eq!(view.eye, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_flight_starts_at_the_drawn_view_and_is_the_private_camera() {
        let m = drawn();
        let fly = Arc::new(Flycam::default());
        let views = SpawnViews::with_flycam(fly.clone());
        let placed = flight_start(&m, views.private().as_deref()).unwrap();
        assert_eq!(placed.pose.position, [1.0, 2.0, 3.0]);
        assert_eq!(placed.scenario, 0x1000);
        assert!((placed.fov - 90.0).abs() < 1e-3);
        fly.start(placed);
        // It is what is drawn, and what render.view.current reports.
        let private = views.private().unwrap();
        assert_eq!(private.resolve(&m).unwrap().0.position, [1.0, 2.0, 3.0]);
        let view = current(&m, 0, Some(&private)).unwrap();
        assert!(view.private);
        assert_eq!(view.eye, [1.0, 2.0, 3.0]);
        assert!((view.fov - 90.0).abs() < 1e-3);
        let reply = views.flycam_reply();
        assert!(reply.on && reply.eye == Some([1.0, 2.0, 3.0]) && reply.fov.is_some());
        // Another scenario loaded: it is not drawn.
        let mut other = drawn();
        other.put_u32(points::SCENARIO.base, 0x1100);
        assert!(views.private().unwrap().resolve(&other).is_none());
    }

    #[test]
    fn a_selected_view_a_reset_and_a_map_change_end_the_flight() {
        let m = drawn();
        let start = |views: &SpawnViews| {
            views.fly.start(flight_start(&m, None).unwrap());
            assert!(views.flycam_reply().on);
        };
        let views = SpawnViews::with_flycam(Arc::new(Flycam::default()));
        start(&views);
        views.select(Some(Arc::new(eye_view(&m, pose_request(None)))));
        assert!(!views.flycam_reply().on, "render.view takes the camera");
        start(&views);
        views.release();
        assert!(!views.flycam_reply().on, "a reset or a new game gives the view back");
        assert!(views.private().is_none());
    }

    fn eye_view(m: &FakeGuest, request: ViewRequest) -> View {
        eye(m, request).unwrap()
    }
}
