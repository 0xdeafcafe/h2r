//! What `stage.act`, `stage.camera` and `stage.shoot {frames}` do over a game
//! link (docs/apps/studio/content-stage.md, "Looking at one object"): the
//! parsing and refusals of an action on the subject's object, the camera a
//! preset or an `at`/`look` pair makes, and the film of an object over
//! time (a PNG a frame, a contact sheet and the object's state each
//! frame). The calls go through [`Link`], so the tests answer them with the
//! invented game (`play::testing::StageGame`). The API half is
//! `api/stage_act.rs`.

use std::path::PathBuf;

use agent_proto::method;
use agent_proto_render::{FrameCaptureParams, ViewParams};
use content_kit::stage::Layout;
use serde_json::{Value, json};

use super::stage::{Link, SHOT_TICK, tick_of};
use crate::api::stage_checks::Picture;

/// An action on the subject's object.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Play a named clip of the object's own graph.
    Animation { name: String, looped: bool },
    /// Open or close a device or machine: its position, 0 to 1.
    Device { position: f32 },
    /// Hold a weapon's trigger for this many ticks.
    Fire { ticks: u64 },
    /// Set an object function (an export) to a value.
    Function { name: String, value: f32 },
    /// Put a biped in a vehicle's seat.
    Seat { seat: String },
    /// Hold a vehicle's input.
    Drive { throttle: f32, steer: f32, ticks: u64 },
    /// The game's speed (`inspect.time`'s speeds).
    Time { scale: f32 },
}

/// The most ticks one `fire` holds: `probe.weapon` captures 290 and ends
/// with a released step.
pub const FIRE_TICKS: u64 = 285;
/// The most ticks one `drive` holds.
pub const DRIVE_TICKS: u64 = 600;

/// The keys an action takes besides `object` and `action`.
fn keys(action: &str) -> Option<&'static [&'static str]> {
    Some(match action {
        "animation" => &["name", "loop"],
        "device" => &["position"],
        "fire" => &["trigger"],
        "function" => &["name", "value"],
        "seat" => &["seat"],
        "drive" => &["throttle", "steer", "ticks"],
        "time" => &["scale"],
        _ => return None,
    })
}

/// The action names, in the order the docs list them.
pub const ACTIONS: [&str; 7] =
    ["animation", "device", "fire", "function", "seat", "drive", "time"];

fn number(p: &Value, k: &str) -> Result<f32, String> {
    let n = p[k]
        .as_f64()
        .ok_or_else(|| format!("{k}: a number is required"))?;
    if !n.is_finite() {
        return Err(format!("{k}: a finite number"));
    }
    Ok(n as f32)
}

fn text(p: &Value, k: &str) -> Result<String, String> {
    p[k].as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{k}: a non-empty string is required"))
}

fn ticks(p: &Value, k: &str, max: u64) -> Result<u64, String> {
    let n = p[k]
        .as_u64()
        .ok_or_else(|| format!("{k}: a whole number of ticks is required"))?;
    if !(1..=max).contains(&n) {
        return Err(format!("{k}: 1 to {max} ticks (not {n})"));
    }
    Ok(n)
}

impl Action {
    /// `params` of `stage.act`: `action` names it, the rest are its
    /// arguments. A key the action does not take is refused by name.
    pub fn parse(params: &Value) -> Result<Self, String> {
        let name = params["action"]
            .as_str()
            .ok_or_else(|| format!("action: one of {}", ACTIONS.join(", ")))?;
        let allowed = keys(name)
            .ok_or_else(|| format!("action: one of {} (not {name:?})", ACTIONS.join(", ")))?;
        if let Some(map) = params.as_object() {
            for key in map.keys() {
                if key != "object" && key != "action" && !allowed.contains(&key.as_str()) {
                    return Err(format!(
                        "{key}: {name} takes {} (and object)",
                        allowed.join(", ")
                    ));
                }
            }
        }
        Ok(match name {
            "animation" => Self::Animation {
                name: text(params, "name")?,
                looped: match params.get("loop") {
                    None | Some(Value::Null) => false,
                    Some(Value::Bool(b)) => *b,
                    Some(_) => return Err("loop: true or false".into()),
                },
            },
            "device" => {
                let position = number(params, "position")?;
                if !(0.0..=1.0).contains(&position) {
                    return Err(format!("position: 0 (closed) to 1 (open), not {position}"));
                }
                Self::Device { position }
            }
            "fire" => Self::Fire { ticks: ticks(params, "trigger", FIRE_TICKS)? },
            "function" => Self::Function {
                name: text(params, "name")?,
                value: number(params, "value")?,
            },
            "seat" => Self::Seat { seat: text(params, "seat")? },
            "drive" => {
                let (throttle, steer) = (number(params, "throttle")?, number(params, "steer")?);
                for (k, v) in [("throttle", throttle), ("steer", steer)] {
                    if !(-1.0..=1.0).contains(&v) {
                        return Err(format!("{k}: -1 to 1, not {v}"));
                    }
                }
                Self::Drive { throttle, steer, ticks: ticks(params, "ticks", DRIVE_TICKS)? }
            }
            _ => {
                let scale = number(params, "scale")?;
                if ![1.0, 0.5, 0.25, 0.1].iter().any(|s| (s - scale).abs() < 1e-6) {
                    return Err("scale: 1, 0.5, 0.25 or 0.1 (inspect.time's speeds)".into());
                }
                Self::Time { scale }
            }
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Animation { .. } => "animation",
            Self::Device { .. } => "device",
            Self::Fire { .. } => "fire",
            Self::Function { .. } => "function",
            Self::Seat { .. } => "seat",
            Self::Drive { .. } => "drive",
            Self::Time { .. } => "time",
        }
    }
}

/// Why an action did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActError {
    /// The action cannot be done: a named gap, or a thing the object is
    /// not (`REFUSED`).
    Refused(String),
    /// The game's call failed (`FAILED`).
    Failed(String),
}

/// What the game lacks, named: the method an action waits for.
pub fn gap(action: &str, need: &str) -> ActError {
    ActError::Refused(format!(
        "{action}: the game has no method that {need} (not built: stage.act reports it rather than faking it)"
    ))
}

/// The object's kind from its id (`weapon.e1230045` is `weapon`).
fn kind_of(id: &str) -> &str {
    id.split_once('.').map_or("", |(k, _)| k)
}

/// The id's datum, eight hex digits.
fn datum_of(id: &str) -> &str {
    id.split_once('.').map_or(id, |(_, d)| d)
}

/// The actions the game has no method for yet, refused by name: the game
/// does not make a device move, set a function, seat a unit or steer an
/// empty vehicle, and `stage.act` says so rather than faking it.
pub fn unbuilt(action: &Action) -> Result<(), ActError> {
    match action {
        Action::Device { .. } => Err(gap(
            "device",
            "sets a device or machine's position (device_set_position is an hs builtin the engine runs; hs.eval refuses builtins that need objects)",
        )),
        Action::Function { .. } => Err(gap(
            "function",
            "sets an object function's value (only reads: world.object, render.object)",
        )),
        Action::Seat { .. } => Err(gap(
            "seat",
            "puts a unit in a vehicle seat (vehicle_load_magic and unit_enter_vehicle are hs builtins)",
        )),
        Action::Drive { .. } => Err(gap(
            "drive",
            "gives a vehicle with no player in it throttle and steer (input.pad drives the player's own vehicle only, and seat is not built)",
        )),
        _ => Ok(()),
    }
}

/// `stage.act`'s game half for every action but `time` (the API runs that
/// through `inspect.time`): what happened, or why not.
pub fn act(game: &mut dyn Link, object: &str, action: &Action) -> Result<Value, ActError> {
    match action {
        Action::Animation { name, looped } => {
            if *looped {
                return Err(ActError::Refused(
                    "animation: loop is not honoured: world.object.animate points the first channel at the clip from frame 0 at rate 1 and the pose holds its last frame; call again (or use stage.shoot {frames, every} to watch it) instead".into(),
                ));
            }
            let played = game
                .call("world.object.animate", json!({"id": object, "animation": name}))
                .map_err(ActError::Failed)?;
            Ok(json!({
                "action": "animation",
                "object": object,
                "clip": name,
                "found": true,
                "graph": played["graph"],
                "index": played["index"],
                "frames": played["frames"],
                "loop": false,
            }))
        }
        Action::Fire { ticks } => {
            if kind_of(object) != "weapon" {
                return Err(ActError::Refused(format!(
                    "fire: {object} is not a weapon (its id says {:?})",
                    kind_of(object)
                )));
            }
            let steps = json!([{"rt": 1.0, "ticks": ticks}, {"ticks": 5}]);
            let probed = game
                .call(
                    "probe.weapon",
                    json!({
                        "player": 0,
                        "object": datum_of(object),
                        "ticks": ticks + 5,
                        "steps": steps,
                    }),
                )
                .map_err(|why| {
                    ActError::Failed(format!(
                        "{why} (the player must hold the weapon: stage.open {{content: [{{tag, group: weapon}}]}} gives it)"
                    ))
                })?;
            Ok(json!({"action": "fire", "object": object, "held_ticks": ticks, "probe": probed}))
        }
        Action::Device { .. }
        | Action::Function { .. }
        | Action::Seat { .. }
        | Action::Drive { .. } => unbuilt(action).map(|()| Value::Null),
        Action::Time { .. } => Err(ActError::Refused(
            "time: the API sets it through inspect.time, not over a game link".into(),
        )),
    }
}

/// A view the game takes: `render.view`'s words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub eye: [f32; 3],
    /// Radians from +x towards +y.
    pub yaw: f32,
    /// Radians, up is positive.
    pub pitch: f32,
    /// Horizontal lens, degrees.
    pub fov: f32,
}

impl View {
    pub fn params(&self) -> Value {
        serde_json::to_value(ViewParams {
            eye: Some(self.eye),
            yaw: Some(self.yaw),
            pitch: Some(self.pitch),
            fov: Some(self.fov),
            reset: false,
        })
        .unwrap_or(Value::Null)
    }

    pub fn json(&self, name: &str) -> Value {
        json!({"name": name, "eye": self.eye, "yaw": self.yaw, "pitch": self.pitch, "fov": self.fov})
    }
}

/// The lens a camera of `at` takes when `fov` is not given.
pub const DEFAULT_FOV: f32 = 70.0;

fn point(v: &Value, k: &str) -> Result<[f32; 3], String> {
    let bad = || format!("{k}: [x, y, z] in world units");
    let a = v[k].as_array().filter(|a| a.len() == 3).ok_or_else(bad)?;
    let mut out = [0.0; 3];
    for (o, n) in out.iter_mut().zip(a) {
        let n = n.as_f64().filter(|n| n.is_finite()).ok_or_else(bad)?;
        *o = n as f32;
    }
    Ok(out)
}

/// The camera `spec` asks for: `{preset}` (a camera of `bay` by name) or
/// `{at, look?, fov?}` (an eye, the point it looks at, the lens).
/// `focus` is where a camera with no `look` looks: the subject.
pub fn camera(
    layout: &Layout,
    bay: &str,
    spec: &Value,
    focus: [f32; 3],
) -> Result<(String, View), String> {
    let obj = spec
        .as_object()
        .ok_or("camera: an object, {preset} or {at, look?, fov?}")?;
    for key in obj.keys() {
        if !["preset", "at", "look", "fov"].contains(&key.as_str()) {
            return Err(format!("camera.{key}: preset, at, look or fov"));
        }
    }
    let fov = match obj.get("fov") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let f = v.as_f64().ok_or("fov: degrees, 10 to 140")? as f32;
            if !(10.0..=140.0).contains(&f) {
                return Err(format!("fov: 10 to 140 degrees, not {f}"));
            }
            Some(f)
        }
    };
    match (obj.get("preset"), obj.get("at")) {
        (Some(_), Some(_)) => Err("camera: give preset or at, not both".into()),
        (None, None) => Err("camera: give preset, or at (with look and fov)".into()),
        (Some(p), None) => {
            if obj.contains_key("look") {
                return Err("camera: a preset has its own look".into());
            }
            let name = p.as_str().ok_or("preset: a camera's name")?;
            let c = super::stage::cameras(layout, bay, &[name.to_owned()])?
                .into_iter()
                .next()
                .ok_or("preset: no such camera")?;
            Ok((
                c.name,
                View { eye: c.eye, yaw: c.yaw, pitch: c.pitch, fov: fov.unwrap_or(c.fov) },
            ))
        }
        (None, Some(_)) => {
            let eye = point(spec, "at")?;
            let look = if obj.contains_key("look") { point(spec, "look")? } else { focus };
            let d = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
            let flat = d[0].hypot(d[1]);
            if flat < 1e-4 && d[2].abs() < 1e-4 {
                return Err("look: the same point as at".into());
            }
            Ok((
                "at".to_owned(),
                View {
                    eye,
                    yaw: d[1].atan2(d[0]),
                    pitch: d[2].atan2(flat),
                    fov: fov.unwrap_or(DEFAULT_FOV),
                },
            ))
        }
    }
}

/// The most frames one film holds.
pub const MAX_FRAMES: u64 = 64;
/// The most ticks between two frames.
pub const MAX_EVERY: u64 = 600;

/// What `stage.shoot {frames}` takes.
#[derive(Clone, Debug)]
pub struct Film {
    pub bay: String,
    /// The camera, when one is asked for; else the game's current view.
    pub view: Option<(String, View)>,
    pub frames: u64,
    /// Ticks between frames.
    pub every: u64,
    pub out: PathBuf,
    /// The object whose state is read each frame.
    pub object: Option<String>,
    /// A pose node of interest, read from the object's nodes.
    pub node: Option<u64>,
}

/// The object's state, as `world.object` answered it: the fields a lane
/// looks for in an animation, a shader or a physics problem, and the tick
/// they were read at. A field the game does not give is null, named in
/// `missing`.
pub fn state_of(answer: &Value, node: Option<u64>) -> Value {
    let o = answer.get("object").unwrap_or(answer);
    let pick = |names: &[&str]| -> Value {
        names
            .iter()
            .map(|n| &o[*n])
            .chain(names.iter().map(|n| &o["physics"][*n]))
            .find(|v| !v.is_null())
            .cloned()
            .unwrap_or(Value::Null)
    };
    let nodes = pick(&["nodes", "pose"]);
    let node_value = node.map_or(Value::Null, |n| {
        nodes.get(n as usize).cloned().unwrap_or(Value::Null)
    });
    let mut state = json!({
        "tick": tick_of(answer),
        "pos": pick(&["pos", "position"]),
        "velocity": pick(&["velocity", "vel", "linear_velocity"]),
        "functions": pick(&["functions", "function_values"]),
        "animation": pick(&["animation", "anim"]),
        "node": node_value,
    });
    let missing: Vec<&str> = ["pos", "velocity", "functions", "animation"]
        .into_iter()
        .filter(|k| state[*k].is_null())
        .chain(node.filter(|_| state["node"].is_null()).map(|_| "node"))
        .collect();
    state["missing"] = json!(missing);
    state
}

/// Ticks between the last tick the game answered at and the earliest it is
/// asked for next: the request has to arrive before that tick ends.
const LEAD: u64 = 3;
/// The most ticks one call lets pass, so a slowed game answers it in time.
const STRIDE: u64 = 30;

/// `stage.shoot {frames}`: put the camera, and capture a frame every
/// `every` ticks of the running game, reading the object after each. The
/// game is never paused: a held game draws no frame to capture. The view
/// is released whatever happens. Answers the frames (path, tick, state),
/// the contact sheet and the camera.
pub fn film(game: &mut dyn Link, film: &Film) -> Result<Value, String> {
    std::fs::create_dir_all(&film.out).map_err(|e| format!("{}: {e}", film.out.display()))?;
    let done = film_running(game, film);
    let _ = game.call(agent_proto_render::method::RENDER_VIEW, json!({"reset": true}));
    done
}

fn film_running(game: &mut dyn Link, film: &Film) -> Result<Value, String> {
    // Not before the stage's own settling tick: the first frame is of a
    // scene the shots of `stage.shoot` also take.
    game.call(
        method::WAIT,
        json!({"until": {"map_ticks": SHOT_TICK}, "timeout_ms": 60_000}),
    )?;
    if let Some((_, view)) = &film.view {
        game.call(agent_proto_render::method::RENDER_VIEW, view.params())?;
    }
    // Only calls between two frames: the files are read once all are taken,
    // so a short `every` is kept.
    let mut taken = Vec::new();
    let mut next = None;
    for _ in 0..film.frames {
        let asked = FrameCaptureParams { tick: next, ..FrameCaptureParams::default() };
        let shot = game.call(
            agent_proto_render::method::RENDER_CAPTURE,
            serde_json::to_value(&asked).map_err(|e| e.to_string())?,
        )?;
        let tick = shot["tick"].as_u64().ok_or("render.capture answered no tick")?;
        let from = shot["path"].as_str().ok_or("render.capture answered no path")?.to_owned();
        let mut seen = tick.max(tick_of(&shot).unwrap_or(0));
        let state = match &film.object {
            Some(id) => {
                let answer = game.call("world.object", json!({"id": id}))?;
                seen = seen.max(tick_of(&answer).unwrap_or(0));
                state_of(&answer, film.node)
            }
            None => Value::Null,
        };
        taken.push((tick, from, state));
        if taken.len() as u64 == film.frames {
            break;
        }
        let wanted = (tick + film.every).max(seen + LEAD);
        while wanted > seen + STRIDE {
            let to = (seen + STRIDE).min(wanted - LEAD);
            let waited = game.call(method::WAIT, json!({"until": {"tick": to}, "timeout_ms": 60_000}))?;
            seen = tick_of(&waited).unwrap_or(to).max(to);
        }
        next = Some(wanted.max(seen + 1));
    }
    let mut frames = Vec::new();
    let mut pictures = Vec::new();
    for (i, (tick, from, state)) in taken.into_iter().enumerate() {
        let to = film.out.join(format!("{}-film-{i:02}.png", film.bay));
        std::fs::copy(&from, &to).map_err(|e| format!("{from} to {}: {e}", to.display()))?;
        if let Ok(p) = Picture::read(&to) {
            pictures.push(p);
        }
        frames.push(json!({"frame": i, "tick": tick, "path": to, "state": state}));
    }
    let sheet_file = film.out.join(sheet_name(film));
    let sheet_written = contact_sheet(&pictures)
        .map(|s| s.write(&sheet_file).map(|()| sheet_file.clone()))
        .transpose()?;
    Ok(json!({
        "bay": film.bay,
        "object": film.object,
        "camera": film.view.as_ref().map(|(n, v)| v.json(n)),
        "every": film.every,
        "dir": film.out,
        "sheet": sheet_written,
        "frames": frames,
    }))
}

fn sheet_name(film: &Film) -> String {
    format!("{}-film-sheet.png", film.bay)
}

/// The widest a contact sheet cell is.
const CELL_W: u32 = 480;
/// The most columns of a contact sheet.
const COLUMNS: usize = 4;

/// The frames in a grid, left to right and top to bottom, each cell cut
/// down (nearest) to at most [`CELL_W`] wide, a 2-pixel grey gutter
/// between. None with no picture.
pub fn contact_sheet(pictures: &[Picture]) -> Option<Picture> {
    let first = pictures.first()?;
    let step = first.w.div_ceil(CELL_W).max(1);
    let (cw, ch) = ((first.w / step).max(1), (first.h / step).max(1));
    let cols = pictures.len().min(COLUMNS);
    let rows = pictures.len().div_ceil(cols);
    const GUTTER: u32 = 2;
    let w = cols as u32 * (cw + GUTTER) + GUTTER;
    let h = rows as u32 * (ch + GUTTER) + GUTTER;
    let mut sheet = Picture::filled(w, h, [64, 64, 64, 255]);
    for (i, p) in pictures.iter().enumerate() {
        let (ox, oy) = (
            (i % cols) as u32 * (cw + GUTTER) + GUTTER,
            (i / cols) as u32 * (ch + GUTTER) + GUTTER,
        );
        for y in 0..ch {
            for x in 0..cw {
                let (sx, sy) = (x * step, y * step);
                if sx >= p.w || sy >= p.h {
                    continue;
                }
                let s = ((sy * p.w + sx) * 4) as usize;
                let d = (((oy + y) * w + ox + x) * 4) as usize;
                sheet.rgba[d..d + 4].copy_from_slice(&p.rgba[s..s + 4]);
            }
        }
    }
    Some(sheet)
}

#[cfg(test)]
mod tests;
