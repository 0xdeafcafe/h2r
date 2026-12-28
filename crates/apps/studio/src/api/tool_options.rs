//! `tool.*` (docs/tools/scenario-edit/scenario-editor.md, "Tool options"): the Level
//! viewport's Sapien-style tool options as the agent API. `tool.options`
//! reads and sets them, `tool.nudge` presses a nudge key on the selection,
//! `tool.drop` rests the selection on the surface below it, `tool.face`
//! turns it to face a point, `tool.place`
//! places a new entry as a click on the level would, and `tool.readout`
//! is the footer's pointer, camera and speed. The window's popover, keys
//! and pointer run the same code ([`crate::viewport::placing`],
//! [`crate::ui::tool_options`]).

use scenario_edit::geometry::{self, Ray};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::Action;
use crate::viewport::placing::{self, Nudge, ToolOptions};

pub struct Tools;

const METHODS: &[MethodDef] = &[
    MethodDef {
        name: m::TOOL_OPTIONS,
        summary: "Read the viewport's tool options, or set any of them: the translate nudge (world units) and angular nudge (degrees) one key press makes, the max nudge slope (degrees from flat; with gravity a nudge onto a steeper surface is refused), gravity (new and nudged entries rest on the surface below), snap to markers (a new entry within a unit of a placement's marker goes onto it), snap to normal (lean from 0 to 1), sink in world units, piece_size [smallest, largest] for Library pieces, ground_align (snap to ground and a slide tilt a placement that turns to the surface's normal), slide (the move gizmo slides the selection over the surface under the pointer), random yaw/pitch/roll on create (yaw a full turn, pitch and roll within 15 degrees), the footer readout, and `seed` for the random turns. Defaults: nudge 0.1, angular 5, slope 45, everything else off, readout on",
        params: r#"{"nudge?":"number > 0","angle_nudge?":"number > 0","max_slope?":"number (0 to 90)","gravity?":"boolean","snap_markers?":"boolean","snap_normal?":"boolean","lean?":"number 0..1","sink?":"number 0..1","piece_size?":"[number,number] 0.1..10","ground_align?":"boolean","slide?":"boolean","random?":"{yaw?,pitch?,roll?: boolean}","readout?":"boolean","seed?":"integer"}"#,
        result: r#"{"nudge":"number","angle_nudge":"number","max_slope":"number","gravity":"boolean","snap_markers":"boolean","snap_normal":"boolean","lean":"number","sink":"number","piece_size":"[number,number]","ground_align":"boolean","slide":"boolean","random":"{yaw,pitch,roll}","readout":"boolean"}"#,
        example: r#"{"gravity":true,"nudge":0.5}"#,
        planned: None,
    },
    MethodDef {
        name: m::TOOL_NUDGE,
        summary: "Press a nudge key on the selected placement, as one undo step: forward, back, left, right (along the camera's heading axis, or the placement's own with `local`), up, down, or yaw_left, yaw_right, pitch_up, pitch_down, roll_left, roll_right. A move with gravity rests on the surface below and is refused (REFUSED) onto a surface steeper than the max nudge slope. Answers the new position and yaw, pitch, roll in degrees",
        params: r#"{"key":"forward|back|left|right|up|down|yaw_left|yaw_right|pitch_up|pitch_down|roll_left|roll_right","local?":"boolean"}"#,
        result: r#"{"block":"string","index":"integer","position":"[x,y,z]","ypr":"[yaw,pitch,roll] degrees"}"#,
        example: r#"{"key":"forward"}"#,
        planned: None,
    },
    MethodDef {
        name: m::TOOL_DROP,
        summary: "Rest every selected placement on the first surface straight below it (gravity, once; the Properties panel's Snap to ground), as one undo step. With `align` (default the `ground_align` option) a placement that turns also tilts to the surface's normal, upright on a wall or ceiling. Answers the primary's new position and the surface's slope in degrees from flat (null with no surface under it), and how many placements came to rest. REFUSED when nothing selected has a surface below it",
        params: r#"{"align?":"boolean"}"#,
        result: r#"{"block":"string","index":"integer","position":"[x,y,z]","slope":"number|null","moved":"integer"}"#,
        example: r#"{}"#,
        planned: None,
    },
    MethodDef {
        name: m::TOOL_FACE,
        summary: "Turn every selected placement to face a point across the level's plane (its yaw; pitch and roll stay), as one undo step: `at`, or the camera's eye (the Properties panel's Face camera). Answers how many turned and the primary's yaw in degrees. REFUSED when no selected placement can turn",
        params: r#"{"at?":"[x,y,z]"}"#,
        result: r#"{"turned":"integer","yaw":"number|null"}"#,
        example: r#"{"at":[10,0,0]}"#,
        planned: None,
    },
    MethodDef {
        name: m::TOOL_PLACE,
        summary: "Place a new entry of `block` as a click on the level would, with the tool options applied (gravity, snap to markers, snap to normal, random turns): `ray` ({origin, dir}) is where the cursor meets the level, or `at` is that point itself (the surface's normal is taken from below it). `like` copies an entry. REFUSED for a kind of object with none to choose from in the level (`tag` brings one in). A Library tag instead of block takes the size range, optional turn in degrees and keep_height, in a single undo step. Answers the entry, where it went and its yaw, pitch, roll in degrees",
        params: r#"{"block?":"string","tag?":"tag:group:path","keep_height?":"boolean","turn?":"degrees","ray?":"{origin:[x,y,z],dir:[x,y,z]}","at?":"[x,y,z]","like?":"integer"}"#,
        result: r#"{"block":"string","index":"integer","position":"[x,y,z]","ypr":"[yaw,pitch,roll] degrees","turned":"boolean","scale?":"number"}"#,
        example: r#"{"block":"starting_locations","at":[0,0,3]}"#,
        planned: None,
    },
    MethodDef {
        name: m::TOOL_READOUT,
        summary: "The viewport status line: the point under the pointer (null off the level or with the readout off), camera eye, fly speed in world units per second, selection count and displayed viewport size in physical pixels. A hidden viewport has no size. A game picture awaiting its camera sample has no eye",
        params: r#"{}"#,
        result: r#"{"pointer":"[x,y,z]|null","camera":"[x,y,z]|null","speed":"number","selected":"integer","viewport":"[width,height]|null","text":"string"}"#,
        example: r#"{}"#,
        planned: None,
    },
];

impl Provider for Tools {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::TOOL_OPTIONS => Some(options(app, &p)),
            m::TOOL_NUDGE => Some(nudge(app, &p)),
            m::TOOL_DROP => Some(drop_selection(app, &p)),
            m::TOOL_FACE => Some(face(app, &p)),
            m::TOOL_PLACE => Some(place(app, &p)),
            m::TOOL_READOUT => Some(Ok(readout(app))),
            _ => None,
        }
    }
}

fn degrees(ypr: [f32; 3]) -> Value {
    json!(ypr.map(f32::to_degrees))
}

fn options_json(o: &ToolOptions) -> Value {
    json!({
        "nudge": o.nudge,
        "angle_nudge": o.angle_nudge,
        "max_slope": o.max_slope,
        "gravity": o.gravity,
        "snap_markers": o.snap_markers,
        "snap_normal": o.snap_normal,
        "lean": if o.snap_normal { o.lean } else { 0.0 },
        "sink": o.sink,
        "piece_size": o.piece_size,
        "ground_align": o.ground_align,
        "slide": o.slide,
        "random": {"yaw": o.random[0], "pitch": o.random[1], "roll": o.random[2]},
        "readout": o.readout,
    })
}

fn flag(p: &P, k: &str) -> Result<Option<bool>, agent_proto::RpcError> {
    match p.get(k) {
        None => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("{k}: expected true or false, not {v}"))),
    }
}

fn positive(p: &P, k: &str) -> Result<Option<f32>, agent_proto::RpcError> {
    match p.opt_f32(k)? {
        Some(v) if v <= 0.0 => Err(err(code::INVALID_PARAMS, format!("{k}: expected a number above 0, not {v}"))),
        other => Ok(other),
    }
}

/// `tool.options`.
fn options(app: &mut App, p: &P) -> Reply {
    // Read every param before setting any: a bad one changes nothing.
    let nudge = positive(p, "nudge")?;
    let angle = positive(p, "angle_nudge")?;
    let slope = match p.opt_f32("max_slope")? {
        Some(v) if !(0.0..=90.0).contains(&v) => {
            return Err(err(code::INVALID_PARAMS, format!("max_slope: expected 0 to 90 degrees, not {v}")));
        }
        other => other,
    };
    let gravity = flag(p, "gravity")?;
    let snap_markers = flag(p, "snap_markers")?;
    let snap_normal = flag(p, "snap_normal")?;
    let lean = p.opt_f32("lean")?;
    let sink = p.opt_f32("sink")?;
    for (name, value) in [("lean", lean), ("sink", sink)] {
        if value.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
            return Err(err(code::INVALID_PARAMS, format!("{name}: expected 0 to 1")));
        }
    }
    if let (Some(on), Some(fraction)) = (snap_normal, lean) && on != (fraction > 0.0) {
        return Err(err(code::INVALID_PARAMS, "snap_normal and lean disagree"));
    }
    let size = match p.get("piece_size") {
        None => None,
        Some(v) => {
            let pair = v.as_array().filter(|a| a.len() == 2)
                .and_then(|a| Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32]))
                .filter(|&[lo, hi]| (0.1..=10.0).contains(&lo) && (lo..=10.0).contains(&hi))
                .ok_or_else(|| err(code::INVALID_PARAMS, "piece_size: expected [smallest, largest] from 0.1 to 10"))?;
            Some(pair)
        }
    };
    let ground_align = flag(p, "ground_align")?;
    let slide = flag(p, "slide")?;
    let readout = flag(p, "readout")?;
    let random = match p.get("random") {
        None => None,
        Some(v) if v.is_object() => {
            let axis = |k| flag(&P(v), k);
            Some([axis("yaw")?, axis("pitch")?, axis("roll")?])
        }
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("random: expected {{yaw?, pitch?, roll?}}, not {v}"))),
    };
    let seed = p.opt_u64("seed")?;
    let o = &mut app.tool_options;
    o.nudge = nudge.unwrap_or(o.nudge);
    o.angle_nudge = angle.unwrap_or(o.angle_nudge);
    o.max_slope = slope.unwrap_or(o.max_slope);
    o.gravity = gravity.unwrap_or(o.gravity);
    o.snap_markers = snap_markers.unwrap_or(o.snap_markers);
    if let Some(fraction) = lean {
        o.snap_normal = fraction > 0.0;
        o.lean = if o.snap_normal { fraction } else { 1.0 };
    } else if let Some(on) = snap_normal {
        o.snap_normal = on;
        o.lean = 1.0;
    }
    o.sink = sink.unwrap_or(o.sink);
    o.piece_size = size.unwrap_or(o.piece_size);
    o.ground_align = ground_align.unwrap_or(o.ground_align);
    o.slide = slide.unwrap_or(o.slide);
    o.readout = readout.unwrap_or(o.readout);
    if let Some(random) = random {
        for (axis, on) in random.into_iter().enumerate() {
            o.random[axis] = on.unwrap_or(o.random[axis]);
        }
    }
    if let Some(seed) = seed {
        o.set_seed(seed);
    }
    Ok(options_json(o))
}

fn selected(app: &App) -> Result<(scenario_edit::BlockKind, usize), agent_proto::RpcError> {
    super::scenario::open(app)?;
    app.session
        .selected()
        .ok_or_else(|| err(code::REFUSED, "nothing is selected: scenario.select a placement first"))
}

fn apply<A: Into<Action>>(app: &mut App, actions: Vec<A>) -> Result<(), agent_proto::RpcError> {
    for action in actions {
        app.perform(action.into(), false).map_err(super::scenario::refused)?;
    }
    Ok(())
}

/// `tool.nudge`.
fn nudge(app: &mut App, p: &P) -> Reply {
    let key = p.str("key")?;
    let key = Nudge::from_id(key).ok_or_else(|| {
        let ids: Vec<_> = Nudge::ALL.iter().map(|n| n.id()).collect();
        err(code::INVALID_PARAMS, format!("key: one of {}, not {key}", ids.join(", ")))
    })?;
    let local = p.bool("local")?;
    let (block, index) = selected(app)?;
    let (position, ypr) =
        crate::ui::tool_options::nudge_result(app, key, local).map_err(|why| err(code::REFUSED, why))?;
    apply(app, vec![Action::GestureSet { position, ypr }, Action::EndGesture])?;
    Ok(json!({
        "block": super::params::block_name(block),
        "index": index,
        "position": position,
        "ypr": degrees(ypr),
    }))
}

/// `tool.drop`: every selected placement, each onto the surface below it
/// ([`Action::SnapToGround`]).
fn drop_selection(app: &mut App, p: &P) -> Reply {
    let align = flag(p, "align")?;
    let (block, index) = selected(app)?;
    apply(app, vec![Action::SnapToGround { align }])?;
    let at = app
        .session
        .selected_transform()
        .ok_or_else(|| err(code::REFUSED, "the selection has no position"))?;
    let slope = placing::drop_to_surface(app.session.world().0, at.position, placing::DROP_LIFT)
        .map(|under| under.normal[2].clamp(-1.0, 1.0).acos().to_degrees());
    // Those now resting on the surface below them.
    let resting = |&(kind, index): &(scenario_edit::BlockKind, usize)| {
        let s = app.session.scenario()?;
        let f = scenario_edit::layout::block(kind).role(scenario_edit::Role::Position)?;
        let p = s.get(kind, index, f.name).ok()?.as_vec3()?;
        let g = app.session.ground_below(p)?;
        ((g[2] - p[2]).abs() <= 1e-4).then_some(())
    };
    let moved = app.session.selection().iter().filter(|e| resting(e).is_some()).count();
    Ok(json!({
        "block": super::params::block_name(block),
        "index": index,
        "position": at.position,
        "slope": slope,
        "moved": moved,
    }))
}

/// `tool.face`: [`Action::FacePoint`].
fn face(app: &mut App, p: &P) -> Reply {
    selected(app)?;
    let at = p.opt_vec3("at")?;
    let turnable = |kind: scenario_edit::BlockKind| {
        let def = scenario_edit::layout::block(kind);
        def.role(scenario_edit::Role::Rotation).is_some() || def.role(scenario_edit::Role::Facing).is_some()
    };
    let turned = app.session.selection().iter().filter(|e| turnable(e.0)).count();
    apply(app, vec![Action::FacePoint(at)])?;
    let yaw = app.session.selected_transform().map(|t| t.ypr()[0].to_degrees());
    Ok(json!({ "turned": turned, "yaw": yaw }))
}

/// `tool.place`.
fn place(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let tag = p.opt_str("tag")?;
    let like = p.opt_usize("like")?;
    let turn = p.opt_f32("turn")?;
    let keep = flag(p, "keep_height")?;
    let kind = if let Some(id) = tag {
        if p.get("block").is_some() || like.is_some() {
            return Err(err(code::INVALID_PARAMS, "give tag or block, not both"));
        }
        id.strip_prefix("tag:").and_then(|rest| rest.split_once(':'))
            .and_then(|(group, _)| ::tags::defs::parse_fourcc(group))
            .and_then(|group| app.placing_block(group))
            .ok_or_else(|| err(code::INVALID_PARAMS, "expected a Library piece tag:group:path"))?
    } else {
        if keep.is_some() || turn.is_some() {
            return Err(err(code::INVALID_PARAMS, "turn and keep_height require a Library tag"));
        }
        let kind = p.block()?;
        if like.is_none()
            && let Some(why) = app.blank_refusal(kind)
        {
            return Err(err(code::REFUSED, why));
        }
        kind
    };
    let world = app.session.world().0;
    let hit = match (p.get("ray"), p.opt_vec3("at")?) {
        (Some(_), Some(_)) | (None, None) => {
            return Err(err(code::INVALID_PARAMS, "give `ray` or `at`, one of them"));
        }
        (Some(r), None) => {
            let ray = Ray {
                origin: super::params::vec3("ray.origin", r.get("origin").unwrap_or(&Value::Null))?,
                dir: super::params::vec3("ray.dir", r.get("dir").unwrap_or(&Value::Null))?,
            };
            if geometry::dot(ray.dir, ray.dir) < 1e-12 {
                return Err(err(code::INVALID_PARAMS, "ray.dir: expected a direction, not [0,0,0]"));
            }
            placing::surface_hit(world, &ray)
                .ok_or_else(|| err(code::REFUSED, "place it on the level: the ray meets nothing"))?
        }
        (None, Some(at)) => {
            let normal = placing::drop_to_surface(world, at, placing::DROP_LIFT)
                .map_or([0.0, 0.0, 1.0], |h| h.normal);
            placing::Hit { point: at, normal }
        }
    };
    let placed = if let Some(asset) = tag {
        let mut placed = app.tool_options.piece(world, app.session.markers(), hit, keep.unwrap_or(false));
        if let Some(turn) = turn {
            placed.turn_by(turn, app.tool_options.snap_normal);
        }
        apply(app, vec![Action::PlacePiece(asset.to_owned(), placed)])?;
        placed
    } else {
        let jitter = app.tool_options.jitter();
        let placed = placing::resolve(&app.tool_options, world, app.session.markers(), hit, jitter);
        apply(app, placing::place_actions(kind, like, placed))?;
        placed
    };
    let index = app
        .session
        .selected()
        .filter(|(k, _)| *k == kind)
        .map(|(_, i)| i)
        .ok_or_else(|| err(code::FAILED, "the entry was not added"))?;
    Ok(json!({
        "block": super::params::block_name(kind),
        "index": index,
        "position": placed.at,
        "ypr": degrees(placed.ypr),
        "turned": placed.turned,
        "scale": app.session.markers().iter().find(|m| m.block == kind && m.index == index).map_or(1.0, |m| m.scale),
    }))
}

/// `tool.readout`.
fn readout(app: &App) -> Value {
    let shown = app.tool_options.shown;
    let pointer = shown.filter(|_| app.tool_options.readout).and_then(|v| v.hit);
    json!({
        "pointer": pointer,
        "camera": crate::ui::tool_options::readout_eye(app),
        "viewport": shown.map(|v| v.pixels),
        "selected": crate::ui::tool_options::selection_count(app),
        "speed": app.fly_speed(),
        "text": crate::ui::tool_options::readout(app),
    })
}
