//! The VR head-look offset's render side
//! (docs/extensions/game/vr-head-look.md): the glue between the offset a
//! producer sets (`input::head_look`) and the frame step that turns the
//! drawn camera by it (`render_bridge::scene_step`).
//!
//! One render row, at each view's start, publishes the offset; from there
//! `scene_step::game_record` turns the offset's own game view with it,
//! before anything is gathered or drawn. Within the window nothing the
//! game simulates — the player's aim, movement, vehicles, netcode —
//! reads the turned camera: the game's own camera record keeps the
//! controller's view, as it does with no head at all. At the window's
//! edge the overtake takes over ([`overtake`]): what the head asks past
//! the limits turns into the player's own facing, the same player-control
//! write touch look makes, so the body follows the head outwards and the
//! view never pins at the edge. The co-op look prediction turns the same
//! views through its own copy of the record; the two offsets compose,
//! each unknown to the other.
//!
//! The offset itself lives in the platform's input crate, so a mouse
//! drag, the agent API (`render.head`) and later a headset over the
//! network are all just producers of it.

use agent_proto::{RpcError, code};
use agent_proto_render::{HeadAppliedView, HeadCurrent, HeadParams, HeadRequest, HeadTestcardParams, HeadTestcardReply};
use agent_proto_vr::{VrHand, VrCaptureParams, VrHandsReply, VrHandsSetParams, VrPad, VrPose, VrPoseSetParams, VrPoseSetReply, VrRigParams, VrScaleReply, VrScaleSetParams, VrStreamFramesParams, VrStreamMeasureParams, VrStreamMetricsParams, VrStreamStartParams, VrStreamStatus, VR_STREAM_PORT, method};
use hooks::{Builder, Feature, Manifest, Registry};

/// The feature's name (`H2_FEATURES=head-look=off` draws the game's own
/// cameras, whatever a producer sets).
pub const FEATURE: &str = "head-look";

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, message)
}

/// The offset the frame step draws with, as the glue publishes it. The
/// light host has no frame step (`render_bridge`'s scene step is the
/// desktop's), so there is nothing to publish: the offset still reads
/// through the agent API and the pose server.
#[cfg(feature = "desktop-runtime")]
fn published() -> Option<render_bridge::scene_step::HeadLook> {
    input::head_look::current().map(|offset| render_bridge::scene_step::HeadLook {
        player: offset.player,
        yaw: offset.yaw,
        pitch: offset.pitch,
    })
}

/// The tick hook.
pub struct HeadLookGlue;

impl Feature for HeadLookGlue {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "Look around with the head, aim with the controller",
        )
        .doc("docs/extensions/game/vr-head-look.md")
        .presentation_only()
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        b.render_row(
            hooks::render_rows::At::View,
            hooks::Kind::ObserveBefore,
            "publish the head-look offset",
            move |_, _| {
                // The light host has no scene step; the row is the same
                // one, with nothing to publish there.
                #[cfg(feature = "desktop-runtime")]
                render_bridge::scene_step::set_head_look(published());
                // The live offset for the present-rate refresh
                // (`native_render::head_seal`): the freshest pose the
                // presents turn toward, until the next view seals with
                // it. The renderer's crate comes with `gpu`; without it
                // there is no present to refresh.
                #[cfg(feature = "gpu")]
                native_render::head_seal::set_live(
                    input::head_look::current().map(|o| (o.player, o.yaw, o.pitch)),
                );
            },
        )
        // Reads no guest memory and writes none: only the frame step's
        // own state.
        .context_only()
        .optional();
        #[cfg(feature = "gpu")]
        b.render_row(
            // The intro and credits can run without a world view or a sim tick.
            hooks::render_rows::At::FrameStart,
            hooks::Kind::ObserveBefore,
            "read the headset's menu and movie modes",
            |rt, _| {
                if native_render::immersive::present() {
                    let m = rt.memory();
                    native_render::immersive::set_movie(crate::movies_glue::playing(&*m).unwrap_or(false));
                    native_render::immersive::set_menu(
                        crate::level_boot::active_mode(&crate::layout_glue::ReadGm(&*m))
                            == Some(crate::level_boot::MODE_MAINMENU),
                    );
                }
            },
        )
        .optional();
        b.tick()
            .after("overtake head look past the window's edge", move |c| {
                overtake(&c.ctx);
                chase_swing(&c.ctx);
                reticle_point(&c.ctx);
                crate::pickup_cue::tick(&c.ctx);
                view_state(&c.ctx);
                Ok(())
            })
            // Both rows write the player's facing; the touch turn lands
            // first, the overtake after it, and after the rows the plan
            // already orders there.
            .after_feature(crate::touch_glue::FEATURE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::feature_ids::H1_HUD_TEXT)
            .after_feature(crate::cheats::FEATURE)
            .after_feature(crate::feature_ids::FORGE)
            .after_feature(crate::hud_kit::FEATURE);
        // A head that turns the player is host input outside the pad record;
        // without one the rows write nothing.
        b.snapshot(hooks::SnapshotPolicy::forbid_while(|| {
            input::head_look::raw().map(|_| "head look is live (host input outside the pad record)".to_string())
        }));
        Ok(())
    }
}

/// The excess of the raw request over the window ([`excess`]): what a
/// producer asked past the limits. `None` when nothing is asked.
fn excess() -> Option<(u8, f32, f32)> {
    let raw = input::head_look::raw()?;
    let view = input::head_look::current()?;
    Some((raw.player, raw.yaw - view.yaw, raw.pitch - view.pitch))
}

/// One tick's overtake: what the raw request asks past the window's edge
/// turns into the player's own facing, exactly as a controller turn does
/// (`touch_glue::turn`, the same player-control write touch look makes),
/// and the request spends it. The body only ever follows the head
/// outwards: a head returning into the window brings no body back with
/// it, and the view comes home to the body the recenter way.
fn overtake(c: &hooks::TickCtx) {
    let Some((player, yaw, pitch)) = excess() else {
        return;
    };
    if yaw == 0.0 && pitch == 0.0 {
        return;
    }
    let mut m = c.memory();
    let locked =
        crate::touch_glue::LOOK_LOCKED + u32::from(player) * crate::touch_glue::LOOK_LOCKED_STRIDE;
    if matches!(m.u8(locked), Ok(0))
        && let Some(pc) = crate::touch_glue::record(&*m, u32::from(player))
    {
        // Our +yaw turns left, as the game's own facing does;
        // `touch_glue::turn` takes a right turn, so the excess goes
        // negated.
        crate::touch_glue::turn(&mut *m, pc, (-f64::from(yaw), f64::from(pitch)));
    }
    // The request spends the excess whether or not the body could take
    // it (the look locked, no record): the view holds the window's edge,
    // and past it nothing extends until the head moves again.
    input::head_look::absorb(yaw, pitch);
}

/// One tick's chase swing (docs/extensions/game/vr-head-look.md,
/// "Immersive cameras"): the headset's head turned past the deadzone in a
/// vehicle chase camera turns player 0's aim by the swing's change, the
/// same player-control write a controller turn makes, so the chase
/// camera swings round behind the aim as it does for the right stick.
fn chase_swing(c: &hooks::TickCtx) {
    let yaw = crate::head_pose_server::chase_swing_step();
    if yaw == 0.0 {
        return;
    }
    let mut m = c.memory();
    if matches!(m.u8(crate::touch_glue::LOOK_LOCKED), Ok(0))
        && let Some(pc) = crate::touch_glue::record(&*m, 0)
    {
        // +yaw turns left; `touch_glue::turn` takes a right turn.
        crate::touch_glue::turn(&mut *m, pc, (-f64::from(yaw), 0.0));
    }
}

/// One tick's landing point of the next shot for the headset's reticle
/// (docs/extensions/game/vr-head-look.md, "HUD in the headset"): player
/// 0's shot ([`crate::aim_hit::shot`]) cast through the collision entry the
/// shot aim casts through ([`crate::aim_hit::point`]). Nothing without a
/// headset pose; with no unit or a declined cast the reticle stands at its
/// stub distance.
#[cfg(feature = "gpu")]
fn reticle_point(c: &hooks::TickCtx) {
    // With hand aim live its row writes the point after it sets the facing;
    // a second write here, cast along the previous facing, made the reticle
    // alternate between two points while the hand moved.
    if !native_render::immersive::present() || native_render::immersive::rig_active() {
        return;
    }
    let point = crate::aim_hit::point(&mut c.memory(), 0);
    native_render::immersive::set_aim_point(point);
    native_render::immersive::set_aim_point_left(crate::aim_hit::left_point(&mut c.memory(), 0));
}

#[cfg(not(feature = "gpu"))]
fn reticle_point(_: &hooks::TickCtx) {}

/// What the headset's cameras need of the game each tick: whether a
/// cinematic plays (the eyes ride the game camera, no scope) and whether
/// player 0's weapon is zoomed by retail's zoom level (the scope ring).
#[cfg(feature = "gpu")]
fn view_state(c: &hooks::TickCtx) {
    if !native_render::immersive::present() {
        return;
    }
    let m = c.memory();
    native_render::immersive::note_cinematic(crate::aim_hit::cinematic(&*m).unwrap_or(false));
    native_render::immersive::set_zoomed(crate::aim_hit::zoomed(&*m, 0).unwrap_or(false));
    // The zoom label's colour: the user's HUD text colour, named once when
    // the guest's cannot be read (the label is then white).
    let colour = crate::superbounce_font::hud_colour(&*m);
    if let Err(why) = &colour {
        static NOTED: std::sync::Once = std::sync::Once::new();
        NOTED.call_once(|| crate::log::note(&format!("vr zoom: the label is white, not the HUD colour: {why}")));
    }
    native_render::immersive::set_hud_colour(colour.ok());
}

#[cfg(not(feature = "gpu"))]
fn view_state(_: &hooks::TickCtx) {}

/// The game views the last scene turned by the offset, as the agent
/// reads them; none without a frame step.
fn applied_views() -> Vec<HeadAppliedView> {
    #[cfg(feature = "desktop-runtime")]
    {
        render_bridge::scene_step::head_applied()
            .into_iter()
            .map(|view| HeadAppliedView {
                view: view.view,
                player: view.player,
                yaw: view.yaw,
                pitch: view.pitch,
            })
            .collect()
    }
    #[cfg(not(feature = "desktop-runtime"))]
    Vec::new()
}

/// `render.head.current`'s reply: the offset a producer set, and the game
/// views the last scene turned by it.
fn current() -> HeadCurrent {
    let (yaw_limit, pitch_limit) = input::head_look::limits();
    let (overtaken_yaw, overtaken_pitch) = input::head_look::overtaken();
    match input::head_look::current() {
        Some(offset) => HeadCurrent {
            enabled: true,
            player: offset.player,
            yaw: offset.yaw,
            pitch: offset.pitch,
            yaw_limit,
            pitch_limit,
            overtaken_yaw,
            overtaken_pitch,
            applied: applied_views(),
        },
        None => HeadCurrent {
            enabled: false,
            player: 0,
            yaw: 0.0,
            pitch: 0.0,
            yaw_limit,
            pitch_limit,
            overtaken_yaw,
            overtaken_pitch,
            applied: Vec::new(),
        },
    }
}

fn to_wire(h: input_hands::hands::Hand) -> VrHand {
    let pose = |p: input_hands::hands::Pose| VrPose { q: p.q, p: p.p };
    VrHand { grip: pose(h.grip), aim: pose(h.aim), v: h.v, w: h.w, ok: h.ok }
}

fn from_wire(h: VrHand) -> input_hands::hands::Hand {
    let pose = |p: VrPose| input_hands::hands::Pose { q: p.q, p: p.p };
    input_hands::hands::Hand { grip: pose(h.grip), aim: pose(h.aim), v: h.v, w: h.w, ok: h.ok }
}

fn pad_to_wire(p: input_hands::headset::PadSample) -> VrPad {
    VrPad { b: p.b, edge: p.edge, lx: p.lx, ly: p.ly, rx: p.rx, ry: p.ry, lt: p.lt, rt: p.rt, lg: p.lg, rg: p.rg, touch: p.touch }
}

/// `vr.hands`: what the game holds of the headset's controllers now.
fn vr_hands(now: timeline::host_clock::Instant) -> VrHandsReply {
    let headset = input_hands::headset::Headset::global();
    let pad = headset.newest(now);
    let rumble = headset.rumble();
    VrHandsReply {
        live: input_hands::hands::latched(now).is_some(),
        hands_age_ms: input_hands::hands::age(now).map(|a| a.as_secs_f64() * 1000.0),
        hands: input_hands::hands::latched(now).map(|l| l.hands.map(to_wire)),
        extrapolated: input_hands::hands::at(now).map(|h| h.map(to_wire)),
        pad_age_ms: pad.map(|(_, age)| age.as_secs_f64() * 1000.0),
        pad: pad.map(|(p, _)| pad_to_wire(p)),
        pad_live: pad.is_some_and(|(_, age)| age <= input_hands::hands::HELD_FOR),
        pad_read_age_ms: headset.read_age(now).map(|a| a.as_secs_f64() * 1000.0),
        gesture_counts: headset.gesture_counts(),
        rumble: [rumble.left_motor, rumble.right_motor],
    }
}

/// `vr.hands.set`: the injected sample lands as a post would, in the
/// recentred frame.
fn vr_hands_set(params: VrHandsSetParams, now: timeline::host_clock::Instant) -> Result<(), String> {
    if params.clear {
        if params.hands.is_some() || params.pad.is_some() {
            return Err("`clear` takes no hands or pad".into());
        }
        input_hands::hands::clear();
        input_hands::hand_admit::clear();
        input_hands::headset::Headset::global().clear();
        return Ok(());
    }
    if params.hands.is_none() && params.pad.is_none() {
        return Err("give `hands`, `pad` or `clear`".into());
    }
    let pad = params.pad.map(pad_from_wire);
    if pad.is_some_and(|p| !p.valid()) {
        return Err("a pad number is not finite".into());
    }
    // Checked before either lands, so a bad request changes nothing.
    // A hand that says `ok` 0 is untracked, as the headset's post takes it
    // (`head_pose_server::parse_immersive`): it needs no usable quaternion,
    // so one tracked hand and one absent one inject together.
    let hands = params.hands.map(|h| h.map(|w| input_hands::hands::untracked_if_absent(from_wire(w))));
    if hands.is_some_and(|h| !h.iter().all(input_hands::hands::Hand::valid)) {
        return Err("a hand has a non-finite number or a zero quaternion".into());
    }
    if let Some(hands) = hands {
        input_hands::hands::set_at(hands, now);
    }
    if let Some(pad) = pad {
        input_hands::headset::Headset::global().push(pad, now, true);
    }
    // The sim takes the injected sample in like a posted one, after
    // everything posted so far (`input_hands::hand_admit`).
    let left_grip = pad.is_some_and(|p| (p.b | p.edge) & input_hands::headset::bit::LEFT_GRIP != 0);
    let right_grip = pad.is_some_and(|p| (p.b | p.edge) & input_hands::headset::bit::RIGHT_GRIP != 0);
    input_hands::hand_admit::submit_next(
        0,
        input_hands::hand_admit::Sample { epoch: 0, id: 0, head: None, hands, left_grip, right_grip, rx: pad.map(|p| p.rx) },
    );
    Ok(())
}

fn pad_from_wire(p: VrPad) -> input_hands::headset::PadSample {
    input_hands::headset::PadSample {
        b: p.b, edge: p.edge, lx: p.lx, ly: p.ly, rx: p.rx, ry: p.ry, lt: p.lt, rt: p.rt, lg: p.lg, rg: p.rg, touch: p.touch,
    }
}

/// `vr.pose.set`: a whole headset sample posted through
/// [`crate::head_pose_server::apply_immersive`], as the headset's own post
/// lands. `clear` forgets the pose, the hands and the pad. Checked before
/// anything lands, so a bad request changes nothing.
fn vr_pose_set(params: VrPoseSetParams) -> Result<VrPoseSetReply, String> {
    use crate::head_pose_server::{BenchSample, EyePose, XrPose, bench_sample, clear_immersive, post_bench};
    if params.clear {
        let rest = VrPoseSetParams { clear: false, ..params };
        if rest != VrPoseSetParams::default() {
            return Err("`clear` takes nothing else".into());
        }
        clear_immersive();
        return Ok(VrPoseSetReply::default());
    }
    let head = params.head.ok_or("give `head` or `clear`")?;
    if params.ipd.is_some_and(|v| !v.is_finite() || v < 0.0) {
        return Err("`ipd` is not a finite length".into());
    }
    let sample = BenchSample {
        head: XrPose { q: head.q, p: head.p },
        eyes: params.eyes.map(|e| e.map(|e| EyePose { q: e.q, p: e.p, fov: e.fov })),
        ipd: params.ipd,
        fov: params.fov,
        extent: params.extent,
        hands: params.hands.map(|h| h.map(from_wire)),
        pad: params.pad.map(pad_from_wire),
    };
    if !bench_sample(sample, 1, 1).valid() {
        return Err(
            "a number is not finite, a quaternion is zero, a fov is not left < right and down < up inside a half turn, or a pad value is not finite"
                .into(),
        );
    }
    let (pose, took) = post_bench(sample);
    Ok(VrPoseSetReply { took, epoch: pose.epoch, id: pose.id })
}

/// `vr.capture`: arms the eye read and defers the reply to its answer.
fn vr_capture_arm(params: VrCaptureParams, ctx: &mut agent::GameCtx<'_>) -> Result<serde_json::Value, RpcError> {
    use crate::vr_capture::View;
    let wide = params.wide().map_err(invalid)?;
    let view = View::parse(&params.view).or(wide.map(|_| View::Eyes)).ok_or_else(|| invalid("`view` is eyes, left, right or wide"))?;
    #[cfg(not(feature = "gpu"))]
    {
        let _ = (view, wide, ctx);
        Err(RpcError::new(code::UNAVAILABLE, "this build has no renderer"))
    }
    #[cfg(feature = "gpu")]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        if !native_render::immersive::present() {
            return Err(RpcError::new(code::UNAVAILABLE, "no headset pose is held; post one with vr.pose.set"));
        }
        let path = match params.out {
            Some(out) => std::path::PathBuf::from(out),
            None => agent_proto::cache_dir()
                .join("frames")
                .join(format!("vr-{}-{}.png", timeline::process_id(), SEQ.fetch_add(1, Ordering::Relaxed) + 1)),
        };
        if let Some(shot) = wide {
            return vr_wide_arm(shot, path, ctx);
        }
        let slot = crate::vr_capture::arm_shrunk(view, path, params.max_px.unwrap_or(0)).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
        let started = timeline::host_clock::Instant::now();
        // The answer comes from the slot (a frame's, or the ask's own
        // timeout once `WAIT` is up wherever the ask is), else from here at
        // `WAIT`: the reply never waits past it for a frame.
        ctx.defer_host_wall(crate::vr_capture::WAIT + std::time::Duration::from_secs(5), move || {
            crate::vr_capture::poll(&slot, started.elapsed()).map(|done| match done {
                Ok(reply) => serde_json::to_value(reply).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string())),
                Err(why) => Err(RpcError::new(code::UNAVAILABLE, why)),
            })
        });
        Ok(serde_json::Value::Null)
    }
}

/// `vr.capture {view: "wide"}`: asks the renderer for the cube faces from the
/// head's centre eye and defers the reply to the PNG (`crate::vr_wide`).
#[cfg(feature = "gpu")]
fn vr_wide_arm(shot: agent_proto_vr::WideShot, path: std::path::PathBuf, ctx: &mut agent::GameCtx<'_>) -> Result<serde_json::Value, RpcError> {
    let pose = native_render::immersive::latch()
        .ok_or_else(|| RpcError::new(code::UNAVAILABLE, "no headset pose is held; post one with vr.pose.set"))?;
    let at = crate::vr_wide::Pose {
        centre: agent_proto_vr::wide::centre_eye([pose.eyes[0].1, pose.eyes[1].1]),
        head_q: pose.head.0,
        epoch: pose.epoch,
        id: pose.id,
    };
    let slot = crate::vr_wide::arm(shot, path, at).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?;
    let started = timeline::host_clock::Instant::now();
    ctx.defer_host_wall(crate::vr_wide::WAIT + std::time::Duration::from_secs(5), move || {
        crate::vr_wide::poll(&slot, started.elapsed()).map(|done| match done {
            Ok(reply) => serde_json::to_value(reply).map_err(|e| RpcError::new(code::UNAVAILABLE, e.to_string())),
            Err(why) => Err(RpcError::new(code::UNAVAILABLE, why)),
        })
    });
    Ok(serde_json::Value::Null)
}

/// `vr.scale` and `vr.scale.set`: the world scale in force, after the
/// clamp when it was set.
fn vr_scale(set: Option<f32>) -> Result<VrScaleReply, String> {
    use frame_types::world_scale as ws;
    if let Some(s) = set {
        if !s.is_finite() {
            return Err("`scale` is not finite".into());
        }
        ws::set(s);
    }
    Ok(VrScaleReply { scale: ws::get(), unit_m: ws::unit_m(), min: ws::MIN, max: ws::MAX })
}

/// The headset service as `vr.stream.status` reports it.
pub(crate) fn vr_stream_status() -> VrStreamStatus {
    let service = crate::head_pose_server::service();
    let (stream, timing) = (crate::head_eyes::sizes(), crate::head_eyes::timing());
    let perf = crate::stream_perf::current(&timing, &stream);
    VrStreamStatus {
        on: service.is_some(),
        opened_by: service.as_ref().map(|s| s.opened_by.to_owned()),
        port: service.as_ref().map(|s| s.port),
        lan: service.as_ref().is_some_and(|s| s.lan),
        #[cfg(feature = "gpu")]
        stereo: native_render::stereo::active(),
        #[cfg(not(feature = "gpu"))]
        stereo: false,
        pose_held: crate::head_pose_server::immersive_pose().is_some(),
        since_ms: service.map(|s| s.since.as_millis() as u64),
        pid: timeline::process_id(),
        stream,
        timing,
        perf,
    }
}

/// `vr.stream.start`: opens the headset service and turns the stereo eyes
/// on, in this process. Open already on the same port is success.
fn vr_stream_start(params: VrStreamStartParams) -> Result<VrStreamStatus, String> {
    vr_stream_open(params, "vr.stream.start")
}

/// [`vr_stream_start`] for `by`, the name `vr.stream.status` reports.
pub(crate) fn vr_stream_open(params: VrStreamStartParams, by: &'static str) -> Result<VrStreamStatus, String> {
    let port = params.port.unwrap_or(VR_STREAM_PORT);
    if port == 0 {
        return Err("`port` is 0".into());
    }
    crate::head_pose_server::open(port, params.lan, by)?;
    #[cfg(feature = "gpu")]
    native_render::stereo::set(true);
    Ok(vr_stream_status())
}

/// A headset plugged in while the game runs, switched to
/// (`crate::vr_headset`): the headset service and stereo eyes as
/// `vr.stream.start` opens them, the `adb reverse` routes for the
/// service's port and the Quest app's (kept for the run, so a reattach
/// finds them), then the Quest app started on the headset.
///
/// With no adb (`adb` false: the headset was found in the USB registry) the
/// service opens on the LAN and nothing is routed or started; the player
/// opens the Quest app.
fn switch_to_vr(serial: &str, adb: bool) -> Result<String, String> {
    let status = vr_stream_open(switch_stream_params(adb), "vr.headset")?;
    let port = status.port.unwrap_or(VR_STREAM_PORT);
    if !adb {
        return Ok(format!("service on {port} on the LAN (no adb): open h2 in the headset"));
    }
    if !crate::head_pose_adb::add_routes(Some(serial), port) {
        return Err(format!("the service is open on {port}, but adb reverse failed on {serial}"));
    }
    crate::head_pose_adb::launch_app(serial)
        .map_err(|why| format!("the service is open on {port} and routed, but {why}"))?;
    Ok(format!("service on {port}, routed, Quest app started"))
}

/// The service a switch opens: loopback for adb's routes, every interface
/// (`vr.stream.start {"lan":true}`) with no adb to route the port.
fn switch_stream_params(adb: bool) -> VrStreamStartParams {
    VrStreamStartParams { lan: !adb, ..VrStreamStartParams::default() }
}

/// `vr.stream.stop`: closes the service, releases the headset's input and
/// turns the stereo eyes back to what `H2_HEAD_STEREO` says.
pub(crate) fn vr_stream_stop() -> VrStreamStatus {
    crate::head_pose_server::close();
    #[cfg(feature = "gpu")]
    native_render::stereo::set(std::env::var("H2_HEAD_STEREO").is_ok_and(|v| v != "0"));
    vr_stream_status()
}

/// The agent API's two methods, on the tick boundary: setting the offset
/// between ticks keeps a scene's views agreed on one pose.
fn install_methods(agent: &agent::Agent) {
    crate::vr_record::install(agent);
    // `vr.capture {view: "wide"}` draws its cube faces through the renderer.
    #[cfg(feature = "gpu")]
    crate::vr_wide::install_native();
    agent.add_game_method(agent_proto_render::method::RENDER_HEAD, agent::Access::Act, |params, _| {
        let request = serde_json::from_value::<HeadParams>(params)
            .map_err(|err| invalid(err.to_string()))?
            .check()
            .map_err(invalid)?;
        match request {
            HeadRequest::Set { player, yaw, pitch } => input::head_look::set(player, yaw, pitch),
            HeadRequest::Reset => input::head_look::recenter(),
        }
        Ok(serde_json::Value::Null)
    });
    agent.add_game_method(agent_proto_render::method::HEAD_TESTCARD, agent::Access::Act, |params, _| {
        let params = serde_json::from_value::<HeadTestcardParams>(params)
            .map_err(|err| invalid(err.to_string()))?;
        let was = crate::head_testcard::set(params.on);
        serde_json::to_value(HeadTestcardReply { on: params.on, was })
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_HANDS, agent::Access::Read, |_, _| {
        serde_json::to_value(vr_hands(timeline::host_clock::Instant::now()))
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_HANDS_SET, agent::Access::Act, |params, _| {
        let params = serde_json::from_value::<VrHandsSetParams>(params).map_err(|err| invalid(err.to_string()))?;
        vr_hands_set(params, timeline::host_clock::Instant::now()).map_err(invalid)?;
        Ok(serde_json::Value::Null)
    });
    agent.add_game_method(method::VR_POSE_SET, agent::Access::Act, |params, _| {
        let params = serde_json::from_value::<VrPoseSetParams>(params).map_err(|err| invalid(err.to_string()))?;
        let reply = vr_pose_set(params).map_err(invalid)?;
        serde_json::to_value(reply).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_BODY, agent::Access::Read, |_, _| {
        serde_json::to_value(crate::vr_body::reply()).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_RIG, agent::Access::Read, |params, ctx| {
        let params = if params.is_null() {
            VrRigParams::default()
        } else {
            serde_json::from_value::<VrRigParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        let encode = |reply| {
            serde_json::to_value(reply).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
        };
        if !params.bones {
            return encode(crate::vr_rig::reply(None));
        }
        // The first person's nodes exist only in the extract: arm the
        // probe and answer after the next one (without them if none comes).
        #[cfg(feature = "gpu")]
        {
            crate::vr_rig::arm_probe();
            let from = timeline::host_clock::Instant::now();
            ctx.defer_host_wall(std::time::Duration::from_secs(10), move || {
                let probe = crate::vr_rig::take_probe();
                (probe.is_some() || from.elapsed() > std::time::Duration::from_secs(3))
                    .then(|| encode(crate::vr_rig::reply(probe)))
            });
            Ok(serde_json::Value::Null)
        }
        #[cfg(not(feature = "gpu"))]
        {
            let _ = ctx;
            encode(crate::vr_rig::reply(None))
        }
    });
    // Read: the only state it can change is the count switch, which costs a
    // CPU recount per eye and alters no output.
    agent.add_method(method::VR_CULL_SNAPSHOT, agent::Access::Read, |params| {
        let params = if params.is_null() {
            agent_proto_vr::VrCullSnapshotParams::default()
        } else {
            serde_json::from_value::<agent_proto_vr::VrCullSnapshotParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        #[cfg(feature = "gpu")]
        let reply = crate::vr_cull_snapshot::reply(params);
        #[cfg(not(feature = "gpu"))]
        let reply = {
            let _ = params;
            agent_proto_vr::VrCullSnapshotReply::default()
        };
        serde_json::to_value(reply).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_CAPTURE, agent::Access::Act, |params, ctx| {
        let params = if params.is_null() {
            VrCaptureParams::default()
        } else {
            serde_json::from_value::<VrCaptureParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        vr_capture_arm(params, ctx)
    });
    let encode = |status: VrStreamStatus| {
        serde_json::to_value(status).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    };
    agent.add_game_method(method::VR_STREAM_START, agent::Access::Act, move |params, _| {
        let params = if params.is_null() {
            VrStreamStartParams::default()
        } else {
            serde_json::from_value::<VrStreamStartParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        encode(vr_stream_start(params).map_err(|why| RpcError::new(code::UNAVAILABLE, why))?)
    });
    agent.add_game_method(method::VR_STREAM_STATUS, agent::Access::Read, move |_, _| encode(vr_stream_status()));
    agent.add_game_method(method::VR_STREAM_METRICS, agent::Access::Read, |params, _| {
        let params = if params.is_null() {
            VrStreamMetricsParams::default()
        } else {
            serde_json::from_value::<VrStreamMetricsParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        serde_json::to_value(crate::head_eyes::metrics(params.limit))
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_STREAM_FRAMES, agent::Access::Read, |params, _| {
        let params = if params.is_null() {
            VrStreamFramesParams::default()
        } else {
            serde_json::from_value::<VrStreamFramesParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        serde_json::to_value(crate::stream_frames::read(params.since, params.limit))
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_STREAM_MEASURE, agent::Access::Act, |params, _| {
        let params = if params.is_null() {
            VrStreamMeasureParams::default()
        } else {
            serde_json::from_value::<VrStreamMeasureParams>(params).map_err(|err| invalid(err.to_string()))?
        };
        params.check().map_err(invalid)?;
        let reply = crate::stand_in::measure(params).map_err(|why| RpcError::new(code::UNAVAILABLE, why))?;
        serde_json::to_value(reply).map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_STREAM_STOP, agent::Access::Act, move |_, _| encode(vr_stream_stop()));
    agent.add_game_method(method::VR_SCALE, agent::Access::Read, |_, _| {
        serde_json::to_value(vr_scale(None).map_err(invalid)?)
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_SCALE_SET, agent::Access::Act, |params, _| {
        let params = serde_json::from_value::<VrScaleSetParams>(params).map_err(|err| invalid(err.to_string()))?;
        serde_json::to_value(vr_scale(Some(params.scale)).map_err(invalid)?)
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_method(agent_proto_vr::method::VR_APP, agent::Access::Act, crate::app_control::call);
    #[cfg(feature = "gpu")]
    install_projection_methods(agent);
    #[cfg(feature = "gpu")]
    crate::vr_grip::install(agent);
    #[cfg(feature = "gpu")]
    crate::vr_fit::install(agent);
    #[cfg(feature = "gpu")]
    crate::vr_tuning::install(agent);
    agent.add_game_method(agent_proto_render::method::RENDER_HEAD_CURRENT, agent::Access::Read, |_, _| {
        serde_json::to_value(current())
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
}

#[cfg(feature = "gpu")]
fn install_projection_methods(agent: &agent::Agent) {
    use crate::xr_projection;
    use agent_proto_vr::{VrProjectionGeneration, VrProjectionSetParams};

    fn projection_status() -> Result<serde_json::Value, RpcError> {
        serde_json::to_value(crate::xr_projection::status())
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    }

    agent.add_method(method::VR_PROJECTION, agent::Access::Read, |_| projection_status());
    agent.add_method(method::VR_PROJECTION_SET, agent::Access::Act, |params| {
        let params = serde_json::from_value::<VrProjectionSetParams>(params).map_err(|err| invalid(err.to_string()))?;
        match (params.overscan_degrees, params.reset) {
            (Some(degrees), false) => xr_projection::set(degrees).map_err(invalid)?,
            (None, true) => xr_projection::reset(),
            _ => return Err(invalid("give `overscan_degrees` or `reset: true`")),
        }
        projection_status()
    });
    #[cfg(target_os = "macos")]
    agent.add_method(method::VR_PROJECTION_RELOAD, agent::Access::Act, |params| {
        let selected = serde_json::from_value::<VrProjectionGeneration>(params).map_err(|err| invalid(err.to_string()))?;
        xr_projection::reload(selected.generation)
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err))?;
        projection_status()
    });
    agent.add_method(method::VR_PROJECTION_REVERT, agent::Access::Act, |params| {
        let selected = serde_json::from_value::<VrProjectionGeneration>(params).map_err(|err| invalid(err.to_string()))?;
        xr_projection::revert(selected.generation).map_err(invalid)?;
        projection_status()
    });
}

/// Adds the head-look glue to `registry`; from then a producer's offset
/// turns the drawn camera of its own view. With the feature off the
/// published offset is cleared and the drawn camera is the game's own.
pub fn install(registry: &mut Registry, agent: Option<&agent::Agent>) -> anyhow::Result<bool> {
    let added = registry
        .add(&HeadLookGlue)
        .map_err(|e| anyhow::anyhow!("head look: {e}"))?;
    if !added {
        #[cfg(feature = "desktop-runtime")]
        render_bridge::scene_step::set_head_look(None);
        logging::info!(target: "head_look", "off (H2_FEATURES); the drawn camera is the game's own");
    } else {
        // The headset's pose server (H2_HEAD_POSE; head_pose_server.rs).
        crate::head_pose_server::start_from_env();
        // A headset plugged in while the game runs switches here
        // (`crate::vr_headset`, vr.on_headset).
        crate::vr_headset::set_vr(crate::vr_headset::Vr {
            on: || crate::head_pose_server::service().is_some(),
            switch: switch_to_vr,
        });
        // The Quest app's pause latch (`app_control`, `POST /app`, `vr.app`).
        registry
            .add(&crate::app_control::AppPause)
            .map_err(|e| anyhow::anyhow!("vr app pause: {e}"))?;
        // The stereo draw (H2_HEAD_STEREO; native_render::stereo).
        #[cfg(feature = "gpu")]
        native_render::stereo::set(std::env::var("H2_HEAD_STEREO").is_ok_and(|v| v != "0"));
        if let Some(agent) = agent {
            install_methods(agent);
        }
        // Hand aim rides the headset's pose post; it is its own feature
        // (`H2_FEATURES=-hand-aim`), on by default.
        crate::hand_aim_glue::install(registry)?;
        // One authority for the hands: the pickup, the Grunt carry and the
        // shield share it.
        crate::hand_authority::install(registry)?;
        // The left hand's pickup rides the same admitted inputs.
        crate::hand_interact::install(registry)?;
        // The left hand's Grunt carry reads what hand aim admitted
        // (`H2_FEATURES=-grunt-carry`), on by default.
        crate::grunt_carry_glue::install(registry)?;
        // The free left hand's middle finger (`H2_FEATURES=-middle-finger`),
        // on by default.
        #[cfg(feature = "gpu")]
        crate::middle_finger::install(registry)?;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    /// Registering the VR methods leaves the renderer's cube drawer in place,
    /// so `vr.capture {view: "wide"}` is no longer refused for want of one;
    /// the method's params read as a wide shot.
    #[cfg(feature = "gpu")]
    #[test]
    fn registering_the_vr_methods_installs_the_cube_drawer_the_wide_shot_asks() {
        let _turn = crate::vr_wide::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        crate::vr_wide::install(None);
        assert!(!crate::vr_wide::available());
        super::install_methods(&agent::Agent::new());
        assert!(crate::vr_wide::available());
        let params: agent_proto_vr::VrCaptureParams = serde_json::from_value(serde_json::json!({"view": "wide", "fov_deg": 120.0})).unwrap();
        let shot = params.wide().unwrap().expect("a wide shot");
        // What the method then arms: the front and the sides, in the headset's space.
        let pose = crate::vr_wide::Pose { centre: [0.0, 1.6, 0.0], head_q: [0.0, 0.0, 0.0, 1.0], epoch: 1, id: 1 };
        native_render::wide_face::cancel("test start");
        let _slot = crate::vr_wide::arm(shot, std::env::temp_dir().join("h2-wide-glue.png"), pose).expect("the drawer takes it");
        assert!(native_render::wide_face::active(), "the renderer's job runs");
        native_render::wide_face::cancel("test over");
        crate::vr_wide::install(None);
    }

    #[test]
    fn a_switch_without_adb_opens_the_service_on_the_lan() {
        assert!(super::switch_stream_params(false).lan);
        assert!(!super::switch_stream_params(true).lan);
        assert_eq!(super::switch_stream_params(false).port, None);
    }

    use super::*;

    /// The tests share the accumulator's statics; one at a time.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    #[cfg(feature = "desktop-runtime")]
    fn the_published_offset_keeps_its_player_and_angles() {
        let _g = lock();
        input::head_look::clear();
        assert_eq!(published(), None, "no producer has spoken");
        input::head_look::set(1, 0.3, -0.2);
        assert_eq!(
            published(),
            Some(render_bridge::scene_step::HeadLook {
                player: 1,
                yaw: 0.3,
                pitch: -0.2
            })
        );
        // The reply the agent reads says the same, with the clamps.
        let current = current();
        assert!(current.enabled);
        assert_eq!(current.player, 1);
        assert!((current.yaw - 0.3).abs() < 1e-6);
        assert!((current.pitch + 0.2).abs() < 1e-6);
        assert_eq!(current.yaw_limit, input::head_look::YAW_LIMIT);
        assert_eq!(current.pitch_limit, input::head_look::PITCH_LIMIT);
        assert!(current.applied.is_empty(), "no scene has drawn");
        input::head_look::clear();
    }

    #[test]
    fn the_excess_is_what_the_window_holds_back() {
        let _g = lock();
        input::head_look::clear();
        assert_eq!(excess(), None, "no producer has spoken");
        input::head_look::set(0, 0.2, -0.1);
        assert_eq!(excess(), Some((0, 0.0, 0.0)), "inside the window");
        input::head_look::set(0, input::head_look::YAW_LIMIT + 0.3, -0.1);
        assert_eq!(
            excess(),
            Some((0, 0.3, 0.0)),
            "past the yaw edge, the ask beyond it"
        );
        input::head_look::clear();
    }

    /// On foot, tracking on or off, the immersive pose never reaches the sim: it
    /// writes no head-look request, so `overtake` has no excess to
    /// spend into the player's facing.
    #[test]
    fn immersive_tracking_leaves_the_player_facing_alone() {
        let _g = lock();
        let _i = crate::head_pose_server::tests::IMMERSIVE_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        input::head_look::clear();
        crate::head_pose_server::clear_immersive();
        #[cfg(feature = "gpu")]
        native_render::immersive::set_chase(false);
        let pose = crate::head_pose_server::parse_immersive(
            br#"{"mode":"immersive","head":{"q":[0,0.7,0,0.7],"p":[0,1.6,0]},
            "eyes":[{"q":[0,0,0,1],"p":[0,1.6,0],"fov":[-0.8,0.8,0.8,-0.8]},
                    {"q":[0,0,0,1],"p":[0,1.6,0],"fov":[-0.8,0.8,0.8,-0.8]}],
            "time":1,"id":1,"epoch":0}"#,
        )
        .expect("parses");
        // Tracking off: nothing asked of the sim.
        assert_eq!(excess(), None);
        assert!(input::head_look::raw().is_none());
        // Tracking on: the pose latches for the renderer, and the
        // head-look accumulator (the only input `overtake` reads) stays
        // exactly as it was.
        assert!(crate::head_pose_server::apply_immersive(pose));
        assert_eq!(crate::head_pose_server::immersive_pose(), Some(pose));
        assert_eq!(excess(), None);
        assert!(input::head_look::raw().is_none());
        assert!(input::head_look::current().is_none());
        crate::head_pose_server::clear_immersive();
    }

    /// In a chase camera the recentred head yaw past the deadzone asks for
    /// a swing of `k * (yaw - dead)` signed, which the ticks spend as aim
    /// turns; inside it nothing; leaving the chase camera turns it back.
    /// The flat head-look request stays empty throughout.
    #[cfg(feature = "gpu")]
    #[test]
    fn immersive_tracking_in_a_chase_camera_swings_the_aim() {
        use crate::head_pose_server::{
            chase_look_deadzone, chase_look_k, chase_swing, chase_swing_step,
        };
        let (dead, k) = (chase_look_deadzone(), chase_look_k());
        let _g = lock();
        let _i = crate::head_pose_server::tests::IMMERSIVE_TEST
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        input::head_look::clear();
        crate::head_pose_server::clear_immersive();
        chase_swing_step();
        // The head turned `yaw` left: an XR quaternion about +Y.
        let post = |id: u64, yaw: f32| {
            let (s, c) = (yaw * 0.5).sin_cos();
            let body = format!(
                r#"{{"mode":"immersive","head":{{"q":[0,{s},0,{c}],"p":[0,1.6,0]}},
                "eyes":[{{"q":[0,0,0,1],"p":[0,1.6,0],"fov":[-0.8,0.8,0.8,-0.8]}},
                        {{"q":[0,0,0,1],"p":[0,1.6,0],"fov":[-0.8,0.8,0.8,-0.8]}}],
                "time":1,"id":{id},"epoch":0}}"#
            );
            let pose = crate::head_pose_server::parse_immersive(body.as_bytes()).expect("parses");
            assert!(crate::head_pose_server::apply_immersive(pose));
        };
        native_render::immersive::set_chase(true);
        post(1, dead * 0.9);
        assert_eq!(chase_swing(), 0.0, "inside the deadzone");
        assert_eq!(chase_swing_step(), 0.0);
        let want = |yaw: f32| yaw.signum() * k * (yaw.abs() - dead);
        post(2, 0.8);
        assert!((chase_swing() - want(0.8)).abs() < 1e-5);
        assert!((chase_swing_step() - want(0.8)).abs() < 1e-5, "the tick takes the change");
        assert_eq!(chase_swing_step(), 0.0, "and only once");
        post(3, -0.8);
        assert!((chase_swing_step() - (want(-0.8) - want(0.8))).abs() < 1e-5);
        // The chase camera ends: the aim turns back by what it took.
        native_render::immersive::set_chase(false);
        post(4, 0.8);
        assert!((chase_swing_step() + want(-0.8)).abs() < 1e-5);
        assert!(input::head_look::raw().is_none(), "never the flat request");
        crate::head_pose_server::clear_immersive();
        chase_swing_step();
    }

    #[test]
    fn the_chase_look_is_an_offset_past_the_deadzone() {
        use crate::head_pose_server::{chase_look, chase_look_deadzone, chase_look_k};
        let (dead, k) = (chase_look_deadzone(), chase_look_k());
        assert_eq!(chase_look(0.0), None);
        assert_eq!(chase_look(dead), None);
        assert_eq!(chase_look(f32::NAN), None);
        assert!((chase_look(dead + 0.5).unwrap() - 0.5 * k).abs() < 1e-6);
        assert!((chase_look(-dead - 0.5).unwrap() + 0.5 * k).abs() < 1e-6);
    }

    #[test]
    fn a_disabled_producer_reports_disabled() {
        let _g = lock();
        input::head_look::clear();
        let current = current();
        assert!(!current.enabled);
        assert_eq!(current.yaw_limit, input::head_look::YAW_LIMIT);
        input::head_look::clear();
    }

    #[test]
    fn vr_scale_set_clamps_and_reads_back() {
        let _g = frame_types::world_scale::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(vr_scale(Some(1.5)).unwrap().scale, 1.5);
        assert_eq!(vr_scale(None).unwrap().scale, 1.5);
        assert_eq!(vr_scale(Some(9.0)).unwrap().scale, 2.0);
        assert_eq!(vr_scale(Some(0.1)).unwrap().scale, 0.5);
        assert!(vr_scale(Some(f32::NAN)).is_err());
        let r = vr_scale(Some(1.0)).unwrap();
        assert!((r.unit_m - 3.048).abs() < 1e-6);
    }

    #[test]
    fn vr_hands_set_then_read_round_trips_and_clear_forgets() {
        // The hands and pad slots are shared with the pose server's tests.
        let _g = crate::head_pose_server::tests::IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let now = timeline::host_clock::Instant::now();
        vr_hands_set(VrHandsSetParams { clear: true, ..Default::default() }, now).unwrap();
        let none = vr_hands(now);
        assert!(!none.live && none.hands.is_none() && none.pad.is_none() && !none.pad_live);
        let at = VrPose { q: [0.0, 0.0, 0.0, 1.0], p: [0.1, 1.0, -0.2] };
        let hand = VrHand { grip: at, aim: at, v: [0.0, 0.0, -2.0], w: [0.0; 3], ok: 3 };
        vr_hands_set(
            VrHandsSetParams {
                hands: Some([hand, hand]),
                pad: Some(VrPad { b: 1, rt: 1.0, ..Default::default() }),
                clear: false,
            },
            now,
        )
        .unwrap();
        let got = vr_hands(now + std::time::Duration::from_millis(20));
        assert!(got.live && got.pad_live);
        assert_eq!(got.hands.unwrap()[1], hand);
        let moved = got.extrapolated.unwrap()[0].grip.p[2];
        assert!((moved - (-0.2 - 0.04)).abs() < 1e-4, "{moved}");
        assert_eq!(got.pad.unwrap().rt, 1.0);
        assert!(vr_hands(now + std::time::Duration::from_secs(2)).hands.is_none(), "silent");
        // A bad request changes nothing.
        let mut bad = hand;
        bad.aim.q = [0.0; 4];
        assert!(vr_hands_set(VrHandsSetParams { hands: Some([hand, bad]), ..Default::default() }, now).is_err());
        assert!(vr_hands_set(VrHandsSetParams::default(), now).is_err());
        vr_hands_set(VrHandsSetParams { clear: true, ..Default::default() }, now).unwrap();
        assert!(!vr_hands(now).live);
    }

    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        crate::head_pose_server::tests::IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get_root(port: u16) -> Option<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(2))).ok()?;
        stream.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n").ok()?;
        let mut head = [0u8; 15];
        stream.read_exact(&mut head).ok()?;
        Some(String::from_utf8_lossy(&head).into_owned())
    }

    fn refused(port: u16) -> bool {
        (0..40).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(25));
            TcpStream::connect(("127.0.0.1", port)).is_err()
        })
    }

    #[test]
    fn enable_and_disable_keep_the_process_and_free_and_retake_the_port() {
        let _g = serial();
        vr_stream_stop();
        let port = crate::head_pose_adb::test_port();
        let off = vr_stream_status();
        assert!(!off.on && off.port.is_none());
        let on = vr_stream_start(VrStreamStartParams { port: Some(port), lan: false }).unwrap();
        assert!(on.on && on.port == Some(port) && !on.lan, "{on:?}");
        assert_eq!((on.pid, on.opened_by.as_deref()), (std::process::id(), Some("vr.stream.start")));
        assert_eq!(get_root(port).as_deref(), Some("HTTP/1.1 200 OK"));
        // The same request again is the same service; another port is a named refusal.
        assert!(vr_stream_start(VrStreamStartParams { port: Some(port), lan: false }).unwrap().on);
        let why = vr_stream_start(VrStreamStartParams { port: Some(port.wrapping_add(1).max(1)), lan: false })
            .unwrap_err();
        assert!(why.contains("already open") && why.contains(&port.to_string()), "{why}");
        let down = vr_stream_stop();
        assert!(!down.on && down.pid == off.pid, "{down:?}");
        assert!(refused(port), "the port is still answering");
        // And it opens again on the same port, in the same process.
        assert!(vr_stream_start(VrStreamStartParams { port: Some(port), lan: false }).unwrap().on);
        assert_eq!(get_root(port).as_deref(), Some("HTTP/1.1 200 OK"));
        vr_stream_stop();
    }

    #[test]
    fn a_port_another_process_holds_is_a_named_failure() {
        let _g = serial();
        vr_stream_stop();
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let why = vr_stream_start(VrStreamStartParams { port: Some(port), lan: false }).unwrap_err();
        assert!(why.contains("in use") && why.contains(&port.to_string()), "{why}");
        assert!(!vr_stream_status().on);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn a_synthetic_pose_reaches_both_eyes_and_disabling_takes_it_back() {
        use agent_proto_vr::VrPoseSetParams;
        let _g = serial();
        vr_stream_stop();
        let port = crate::head_pose_adb::test_port();
        let on = vr_stream_start(VrStreamStartParams { port: Some(port), lan: false }).unwrap();
        assert!(on.stereo, "enabling turns the stereo eyes on before any pose");
        let reply = vr_pose_set(VrPoseSetParams {
            head: Some(VrPose { q: [0.0, 0.0, 0.0, 1.0], p: [0.0, 1.6, 0.0] }),
            ipd: Some(0.07),
            ..Default::default()
        })
        .unwrap();
        assert!(reply.took);
        let drawn = native_render::immersive::latch().expect("the sample reaches the eye draw");
        let [left, right] = drawn.eyes;
        let gap = [0, 1, 2].map(|i| right.1[i] - left.1[i]);
        assert!((gap.iter().map(|v| v * v).sum::<f32>().sqrt() - 0.07).abs() < 1e-4, "{gap:?}");
        assert!(vr_stream_status().pose_held);
        let off = vr_stream_stop();
        assert!(!off.on && !off.pose_held && !off.stereo, "{off:?}");
        assert!(native_render::immersive::latch().is_none(), "the eyes lose the pose");
    }

    #[test]
    fn closing_the_service_releases_the_poses_the_hands_and_the_pad() {
        let _g = serial();
        vr_stream_stop();
        let port = crate::head_pose_adb::test_port();
        vr_stream_start(VrStreamStartParams { port: Some(port), lan: false }).unwrap();
        let at = VrPose { q: [0.0, 0.0, 0.0, 1.0], p: [0.1, 1.0, -0.2] };
        let hand = VrHand { grip: at, aim: at, v: [0.0; 3], w: [0.0; 3], ok: 3 };
        let now = timeline::host_clock::Instant::now();
        vr_hands_set(
            VrHandsSetParams { hands: Some([hand, hand]), pad: Some(VrPad { b: 1, rt: 1.0, ..Default::default() }), clear: false },
            now,
        )
        .unwrap();
        assert!(vr_hands(now).live && vr_hands(now).pad_live);
        vr_stream_stop();
        let held = vr_hands(timeline::host_clock::Instant::now());
        assert!(!held.live && held.hands.is_none() && held.pad.is_none() && !held.pad_live, "{held:?}");
    }
}
