//! `stage.act`, `stage.camera` and `stage.shoot {frames}` (docs/apps/studio/content-stage.md,
//! "Looking at one object"): act on the object `tag.open` stood on the
//! stage, put a camera on it and film it over time. The stand itself is
//! `tag.open {bay, pad, yaw}`, the speed `inspect.time`; this adds only
//! what Studio could not do: the actions, the camera and the film. The game
//! half is `play::stage_act`.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::subject::Scene;
use crate::play::stage;
use crate::play::stage_act::{self as game_side, ActError, Action, Film};

pub(super) const ACT: MethodDef = def(
    m::STAGE_ACT,
    "Act on the object standing on the stage (the subject tag.open stood, or object): animation {name, loop?} plays a named clip of its graph (world.object.animate), fire {trigger} holds a held weapon's trigger that many ticks (probe.weapon), time {scale} sets the game speed (inspect.time: 1, 0.5, 0.25, 0.1), and device {position 0-1}, function {name, value}, seat {seat} and drive {throttle, steer, ticks} are validated and then REFUSED naming the game method each waits for (none exists yet). Each answers what happened (clip found, frames) or why not. REFUSED with no standing object, with no own game, and for loop true (the game's animate plays a clip once)",
    r#"{"action":"animation|device|fire|function|seat|drive|time","object?":"string (an id as world.object spells it; default the subject's)","name?":"string","loop?":"boolean","position?":"number 0-1","trigger?":"integer ticks 1-285","value?":"number","seat?":"string","throttle?":"number -1..1","steer?":"number -1..1","ticks?":"integer 1-600","scale?":"number"}"#,
    r#"{"action":"string","object":"string","clip?":"string","found?":"boolean","graph?":"any","index?":"integer","frames?":"integer","loop?":"boolean","held_ticks?":"integer","probe?":"object","scale?":"number","speed?":"number"}"#,
    r#"{"action":"animation","name":"idle"}"#,
);

pub(super) const CAMERA: MethodDef = def(
    m::STAGE_CAMERA,
    "Put the own game's private view on a camera of the stage: preset (one of the bay's cameras: ground, front, side, orbit-0 to orbit-7, ruler, third) or at [x, y, z] looking at look (default the subject's pad) with fov (degrees, 10-140, default 70 for at). The view stays until a shot, film or render.view {reset} releases it. REFUSED with no own game or when the stage is not its map",
    r#"{"preset?":"string","at?":"[x,y,z]","look?":"[x,y,z]","fov?":"number","bay?":"string"}"#,
    r#"{"bay":"string","camera":"{name,eye,yaw,pitch,fov}"}"#,
    r#"{"preset":"orbit-2"}"#,
);

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

/// The standing object: `object`, else the subject's.
fn object_of(app: &App, p: &P) -> Result<String, RpcError> {
    if let Some(id) = p.opt_str("object")? {
        if id.trim().is_empty() {
            return Err(invalid("object: an id as world.object spells it (weapon.e1230045)"));
        }
        return Ok(id.to_owned());
    }
    let subject = &app.pairing.subject;
    match subject["object"].as_str() {
        Some(id) => Ok(id.to_owned()),
        None => Err(err(
            code::REFUSED,
            format!(
                "no object stands: tag.open a tag first ({})",
                subject["refusal"]
                    .as_str()
                    .or(subject["failure"].as_str())
                    .unwrap_or("tag.subject says what is missing")
            ),
        )),
    }
}

fn act_error(e: ActError) -> RpcError {
    match e {
        ActError::Refused(why) => err(code::REFUSED, why),
        ActError::Failed(why) => err(code::FAILED, why),
    }
}

pub(super) fn act(app: &mut App, p: &P) -> Reply {
    let action = Action::parse(p.0).map_err(invalid)?;
    if let Action::Time { scale } = action {
        let set = super::inspect::time(app, &P(&json!({"speed": scale})))?;
        return Ok(json!({"action": "time", "scale": scale, "speed": set["speed"], "note": set["note"]}));
    }
    // What is not built is refused before a game or an object is wanted.
    if let Err(e) = game_side::unbuilt(&action) {
        return Err(act_error(e));
    }
    let object = object_of(app, p)?;
    let mut game = super::stage::stage_game(app)?;
    game_side::act(&mut game, &object, &action).map_err(act_error)
}

/// Where a camera with no `look` looks: the subject's pad, a little up.
fn focus(app: &App, bay: &str) -> [f32; 3] {
    let pad = match &app.pairing.stand {
        Some(Scene::Stage { bay: b, pad, .. }) if b == bay => Some(*pad),
        _ => content_kit::stage::subject_place(bay).ok().map(|s| s.point),
    };
    let pad = pad.unwrap_or([0.0; 3]);
    [pad[0], pad[1], pad[2] + 0.5]
}

/// The camera `spec` (its keys `preset`, `at`, `look`, `fov`) asks for.
fn view_of(app: &App, bay: &str, spec: &Value) -> Result<(String, game_side::View), RpcError> {
    let layout = stage::layout().map_err(|e| err(code::FAILED, e))?;
    game_side::camera(&layout, bay, spec, focus(app, bay)).map_err(invalid)
}

pub(super) fn camera(app: &mut App, p: &P) -> Reply {
    let bay = stage::bay_or_default(p.opt_str("bay")?).to_owned();
    let mut spec = p.0.clone();
    if let Some(map) = spec.as_object_mut() {
        map.remove("bay");
    }
    let (name, view) = view_of(app, &bay, &spec)?;
    let mut game = super::stage::stage_game(app)?;
    stage::Link::call(&mut game, agent_proto_render::method::RENDER_VIEW, view.params())
        .map_err(|e| err(code::FAILED, e))?;
    Ok(json!({"bay": bay, "camera": view.json(&name)}))
}

/// `stage.shoot {frames}`: the film.
pub(super) fn film(app: &mut App, p: &P) -> Reply {
    let frames = p.u64("frames")?;
    if !(1..=game_side::MAX_FRAMES).contains(&frames) {
        return Err(invalid(format!("frames: 1 to {} (not {frames})", game_side::MAX_FRAMES)));
    }
    let every = p.opt_u64("every")?.unwrap_or(10);
    if !(1..=game_side::MAX_EVERY).contains(&every) {
        return Err(invalid(format!("every: 1 to {} ticks (not {every})", game_side::MAX_EVERY)));
    }
    if p.has("shots") {
        return Err(invalid("shots: a film takes camera, not shots"));
    }
    let bay = stage::bay_or_default(p.opt_str("bay")?).to_owned();
    let spec = p.get("camera").cloned().unwrap_or_else(|| json!({"preset": "front"}));
    let view = view_of(app, &bay, &spec)?;
    let node = p.opt_u64("node")?;
    let out = super::stage::out_dir(p)?;
    super::docs::outside_git(&out.join("shot.png"))?;
    let object = match object_of(app, p) {
        Ok(o) => Some(o),
        // A film of the stage with nothing standing is still a film; the
        // state is then empty and says so.
        Err(_) if !p.has("object") && node.is_none() => None,
        Err(e) => return Err(e),
    };
    let mut game = super::stage::stage_game(app)?;
    let film = Film { bay, view: Some(view), frames, every, out, object, node };
    game_side::film(&mut game, &film).map_err(|e| err(code::FAILED, e))
}
