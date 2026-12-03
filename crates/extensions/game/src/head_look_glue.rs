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

use agent_proto::{
    HeadAppliedView, HeadCurrent, HeadParams, HeadRequest, HeadTestcardParams, HeadTestcardReply, RpcError, VrHand,
    VrHandsReply, VrHandsSetParams, VrPad, VrPose, code, method,
};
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

#[cfg(not(feature = "desktop-runtime"))]
fn published() -> Option<()> {
    None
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
        b.tick()
            .after("overtake head look past the window's edge", move |c| {
                overtake(&c.ctx);
                chase_swing(&c.ctx);
                aim_distance(&c.ctx);
                view_state(&c.ctx);
                Ok(())
            })
            // Both rows write the player's facing; the touch turn lands
            // first, the overtake after it, and after the rows the plan
            // already orders there.
            .after_feature(crate::touch_glue::FEATURE)
            .after_feature(crate::skulls_custom::FEATURE)
            .after_feature(crate::h1_hud_text::FEATURE)
            .after_feature(crate::cheats::FEATURE)
            .after_feature(crate::forge_glue::FEATURE)
            .after_feature(crate::hud_kit::FEATURE);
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

/// One tick's firing-ray distance for the headset's reticle
/// (docs/extensions/game/vr-head-look.md, "HUD in the headset"): player
/// 0's aim ray cast through the collision entry the shot aim casts
/// through ([`crate::aim_hit`]), its hit distance or infinity for a miss
/// handed to the renderer's reticle. Nothing without a headset pose; with
/// no unit or a declined cast the reticle stands at its stub distance.
#[cfg(feature = "gpu")]
fn aim_distance(c: &hooks::TickCtx) {
    if !native_render::immersive::present() {
        return;
    }
    let distance = crate::aim_hit::distance(&mut c.memory(), 0);
    native_render::immersive::set_aim_distance(distance);
}

#[cfg(not(feature = "gpu"))]
fn aim_distance(_: &hooks::TickCtx) {}

/// What the headset's cameras need of the game each tick: whether a
/// cinematic plays (the eyes ride the game camera, no scope) and whether
/// player 0's weapon is zoomed by retail's zoom level (the scope ring).
#[cfg(feature = "gpu")]
fn view_state(c: &hooks::TickCtx) {
    if !native_render::immersive::present() {
        return;
    }
    let m = c.memory();
    native_render::immersive::set_cinematic(crate::aim_hit::cinematic(&*m).unwrap_or(false));
    native_render::immersive::set_menu(
        crate::level_boot::active_mode(&crate::layout_glue::ReadGm(&*m)) == Some(crate::level_boot::MODE_MAINMENU),
    );
    native_render::immersive::set_zoomed(crate::aim_hit::zoomed(&*m, 0).unwrap_or(false));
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

fn to_wire(h: input::hands::Hand) -> VrHand {
    let pose = |p: input::hands::Pose| VrPose { q: p.q, p: p.p };
    VrHand { grip: pose(h.grip), aim: pose(h.aim), v: h.v, w: h.w, ok: h.ok }
}

fn from_wire(h: VrHand) -> input::hands::Hand {
    let pose = |p: VrPose| input::hands::Pose { q: p.q, p: p.p };
    input::hands::Hand { grip: pose(h.grip), aim: pose(h.aim), v: h.v, w: h.w, ok: h.ok }
}

fn pad_to_wire(p: input::backend::headset::PadSample) -> VrPad {
    VrPad { b: p.b, edge: p.edge, lx: p.lx, ly: p.ly, rx: p.rx, ry: p.ry, lt: p.lt, rt: p.rt, lg: p.lg, rg: p.rg }
}

/// `vr.hands`: what the game holds of the headset's controllers now.
fn vr_hands(now: std::time::Instant) -> VrHandsReply {
    let headset = input::backend::headset::Headset::global();
    let pad = headset.newest(now);
    let rumble = headset.rumble();
    VrHandsReply {
        live: input::hands::latched(now).is_some(),
        hands_age_ms: input::hands::age(now).map(|a| a.as_secs_f64() * 1000.0),
        hands: input::hands::latched(now).map(|l| l.hands.map(to_wire)),
        extrapolated: input::hands::at(now).map(|h| h.map(to_wire)),
        pad_age_ms: pad.map(|(_, age)| age.as_secs_f64() * 1000.0),
        pad: pad.map(|(p, _)| pad_to_wire(p)),
        pad_live: pad.is_some_and(|(_, age)| age <= input::hands::HELD_FOR),
        rumble: [rumble.left_motor, rumble.right_motor],
    }
}

/// `vr.hands.set`: the injected sample lands as a post would, in the
/// recentred frame.
fn vr_hands_set(params: VrHandsSetParams, now: std::time::Instant) -> Result<(), String> {
    if params.clear {
        if params.hands.is_some() || params.pad.is_some() {
            return Err("`clear` takes no hands or pad".into());
        }
        input::hands::clear();
        input::backend::headset::Headset::global().clear();
        return Ok(());
    }
    if params.hands.is_none() && params.pad.is_none() {
        return Err("give `hands`, `pad` or `clear`".into());
    }
    let pad = params.pad.map(|p| input::backend::headset::PadSample {
        b: p.b, edge: p.edge, lx: p.lx, ly: p.ly, rx: p.rx, ry: p.ry, lt: p.lt, rt: p.rt, lg: p.lg, rg: p.rg,
    });
    if pad.is_some_and(|p| !p.valid()) {
        return Err("a pad number is not finite".into());
    }
    // Checked before either lands, so a bad request changes nothing.
    let hands = params.hands.map(|h| h.map(from_wire));
    if hands.is_some_and(|h| !h.iter().all(input::hands::Hand::valid)) {
        return Err("a hand has a non-finite number or a zero quaternion".into());
    }
    if let Some(hands) = hands {
        input::hands::set_at(hands, now);
    }
    if let Some(pad) = pad {
        input::backend::headset::Headset::global().push(pad, now, true);
    }
    Ok(())
}

/// The agent API's two methods, on the tick boundary: setting the offset
/// between ticks keeps a scene's views agreed on one pose.
fn install_methods(agent: &agent::Agent) {
    agent.add_game_method(method::RENDER_HEAD, agent::Access::Act, |params, _| {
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
    agent.add_game_method(method::HEAD_TESTCARD, agent::Access::Act, |params, _| {
        let params = serde_json::from_value::<HeadTestcardParams>(params)
            .map_err(|err| invalid(err.to_string()))?;
        let was = crate::head_testcard::set(params.on);
        serde_json::to_value(HeadTestcardReply { on: params.on, was })
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_HANDS, agent::Access::Read, |_, _| {
        serde_json::to_value(vr_hands(std::time::Instant::now()))
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
    agent.add_game_method(method::VR_HANDS_SET, agent::Access::Act, |params, _| {
        let params = serde_json::from_value::<VrHandsSetParams>(params).map_err(|err| invalid(err.to_string()))?;
        vr_hands_set(params, std::time::Instant::now()).map_err(invalid)?;
        Ok(serde_json::Value::Null)
    });
    #[cfg(feature = "gpu")]
    install_projection_methods(agent);
    agent.add_game_method(method::RENDER_HEAD_CURRENT, agent::Access::Read, |_, _| {
        serde_json::to_value(current())
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
}

#[cfg(feature = "gpu")]
fn install_projection_methods(agent: &agent::Agent) {
    use crate::xr_projection;
    use agent_proto::{VrProjectionGeneration, VrProjectionSetParams};

    fn projection_status() -> Result<serde_json::Value, RpcError> {
        serde_json::to_value(crate::xr_projection::status())
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    }

    agent.add_method(method::VR_PROJECTION, agent::Access::Read, |_| projection_status());
    agent.add_method(method::VR_PROJECTION_SET, agent::Access::Act, |params| {
        let params = serde_json::from_value::<VrProjectionSetParams>(params).map_err(|err| invalid(err.to_string()))?;
        let degrees = match (params.overscan_degrees, params.reset) {
            (Some(degrees), false) => degrees,
            (None, true) => ::xr_projection::OVERSCAN_DEGREES,
            _ => return Err(invalid("give `overscan_degrees` or `reset: true`")),
        };
        xr_projection::set(degrees).map_err(invalid)?;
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
        // The stereo draw (H2_HEAD_STEREO; native_render::stereo).
        #[cfg(feature = "gpu")]
        native_render::stereo::set(std::env::var("H2_HEAD_STEREO").is_ok_and(|v| v != "0"));
        if let Some(agent) = agent {
            install_methods(agent);
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the accumulator's statics; one at a time.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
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
    /// a swing of `K * (yaw - dead)` signed, which the ticks spend as aim
    /// turns; inside it nothing; leaving the chase camera turns it back.
    /// The flat head-look request stays empty throughout.
    #[cfg(feature = "gpu")]
    #[test]
    fn immersive_tracking_in_a_chase_camera_swings_the_aim() {
        use crate::head_pose_server::{
            CHASE_LOOK_DEADZONE as DEAD, CHASE_LOOK_K as K, chase_swing, chase_swing_step,
        };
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
        post(1, DEAD * 0.9);
        assert_eq!(chase_swing(), 0.0, "inside the deadzone");
        assert_eq!(chase_swing_step(), 0.0);
        let want = |yaw: f32| yaw.signum() * K * (yaw.abs() - DEAD);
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
        use crate::head_pose_server::{CHASE_LOOK_DEADZONE as DEAD, CHASE_LOOK_K as K, chase_look};
        assert_eq!(chase_look(0.0), None);
        assert_eq!(chase_look(DEAD), None);
        assert_eq!(chase_look(f32::NAN), None);
        assert!((chase_look(DEAD + 0.5).unwrap() - 0.5 * K).abs() < 1e-6);
        assert!((chase_look(-DEAD - 0.5).unwrap() + 0.5 * K).abs() < 1e-6);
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
    fn vr_hands_set_then_read_round_trips_and_clear_forgets() {
        // The hands and pad slots are shared with the pose server's tests.
        let _g = crate::head_pose_server::tests::IMMERSIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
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
}
