//! `vr.*` (docs/apps/studio/design/vr.md, "Calls"): what the VR page shows
//! and does, by the same state (`app::vr_desk`). The game is asked between
//! calls and never inside one: `vr.watch` keeps its frames read with no page
//! open, and an edit answers with what the page has, which the game has a
//! frame later.
//!
//! `vr.look`, `vr.comfort`, `vr.controls` and `vr.trial` are in
//! [`super::vr_look`]. `vr.bench.*` and `vr.editor.*` have the A and B sets
//! and their verdicts, the body's camera and the motion recordings.

use std::time::{Duration, Instant};

use agent_proto_vr::{VrFrameRow, VrLane, VrLate, VrRecordingInfo, VrStreamMeasureParams};
use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};
use workspace::vr_tuning::{Pacing, Place};

use super::{MethodDef, P, Provider, Reply, def, err, vr_look};
use crate::App;
use crate::app::vr_desk::frames::{Head, Shown, Told, beside};
use crate::app::vr_desk::hold::{Amount, CM_PER_UNIT, Docs, LookFrom, Model, Moves, Point, Way, held_with};
use crate::app::vr_desk::{Ask, Fitting, See, View};
use crate::play::vr_editor::Row;

const LIVE: &str = "live";
/// The longest `vr.watch`.
const LONGEST_S: u64 = 600;
/// Frames a call lists when it is not told.
const FRAMES: usize = 200;

const METHODS: [MethodDef; 17] = [
    def(
        m::VR_STATUS,
        "What the VR page shows (docs/apps/studio/design/vr.md): the view, the weapon and point in hand, the frames shown in a few numbers and why there are none (`trouble`), whether they are smooth (1 late refresh in 100 or fewer, which is ick's own line and not a measured or a maker's one) and, if not, `whose` fault it is and what to `change`, what is unsaved, and the next steps of Undo and Redo. `headset` is game.vr's status when a window publishes it, else null. Times are of the frames shown: `photon_ms` is null unless the client reports its panel, and with `stand_in` true everything past the encoder is pretended",
        "{}",
        r#"{"view":"string","see":"string","weapon":"string|null","point":"string","model":"none|reading|ready|failed","model_why":"string|null","from":"string","moves":"string","place":"string","fitting":"{on,moving,trouble}","frames":"{shown,against,held,reading,active,stand_in,verdict:{smooth,whose,line,change},refresh_hz,refresh_said,fps,pictures,missed,late,judged_at,photon_ms,lanes_ms,frame,measuring_s,trial,trouble}","unsaved":"[string]","undo":"string|null","redo":"string|null","trouble":"string|null","headset":"object|null"}"#,
        "{}",
    ),
    def(
        m::VR_SHOW,
        "Set what the page shows, each as its control does; answers vr.status. `view` look, weapons, controls or speed; `see` here (the open level through a headset that is not there, no game), or of the running game eye, both, body or wide; `weapon` a name from vr.hold; `point` hand, support, shoulder, muzzle or eyepiece; `from` outside, eye or original; `moves` rest, reload, melee or throw; `place` foot, vehicle or dual; `run` a measurement's id or `live`; `against` an id (null for none); `frame` picks a frame by its row `n` (null lets go) and holds the live strip; `late` the `next` or `previous` late picture; `hold` stops the strip; `page` true opens the page",
        r#"{"view?":"string","see?":"string","weapon?":"string","point?":"string","from?":"string","moves?":"string","place?":"string","run?":"string","against?":"string|null","frame?":"integer|null","late?":"next|previous","hold?":"boolean","page?":"boolean"}"#,
        r#"{"view":"string"}"#,
        r#"{"view":"speed","run":"1","late":"next"}"#,
    ),
    def(
        m::VR_WATCH,
        "Read the running game's eye frames for `seconds` more with no page open (at most 600; 0 stops). REFUSED with no game",
        r#"{"seconds":"integer"}"#,
        r#"{"seconds":"integer"}"#,
        r#"{"seconds":30}"#,
    ),
    def(
        m::VR_FRAMES,
        "The frames shown, the newest last: `n`, the time from the head's position to its last stamp, bytes, the rate, how it ended, and how late it was. `late` lists the late pictures only, each with why. `limit` keeps the last n (default 200)",
        r#"{"limit?":"integer","late?":"boolean"}"#,
        r#"{"total":"integer","frames":"[object]"}"#,
        r#"{"late":true}"#,
    ),
    def(
        m::VR_FRAME,
        "One frame shown, by its `n`, with every hop it has a stamp for: who has it, from and to in milliseconds after the head's position arrived, and the hop's middle time in these frames",
        r#"{"n":"integer"}"#,
        r#"{"frame":"object","spans":"[{hop,lane,does,from_ms,to_ms,ms,usual_ms}]","late":"object|null"}"#,
        r#"{"n":10}"#,
    ),
    def(
        m::VR_MEASURE,
        "Measure the drawing, the encoder and the pacing with no headset: the game's own stand-in sends head positions and takes the stream for `seconds`, and what it gave is kept as a run and shown when it ends (vr.status: `measuring_s`). The link's, the decoder's and the panel's times are what you say they are. `motion` is a recording of the game's (vr.editor.status `vr.recordings`) that moves the head and the hands, the same each time, in place of a head that turns `turn_deg` to each side; null for that. A value left out keeps the page's own. `stop` ends it early. REFUSED with no game",
        r#"{"seconds?":"number","refresh_hz?":"number","link_ms?":"number","link_mbps?":"number","decode_ms?":"number","turn_deg?":"number","eye?":"[integer,2]","motion?":"string|null","stop?":"boolean"}"#,
        r#"{"asked":"object","motion":"string|null"}"#,
        r#"{"seconds":10,"refresh_hz":72}"#,
    ),
    def(m::VR_KEEP, "Keep the live frames as a run and show it. Its id. REFUSED when there are none", "{}", r#"{"id":"string"}"#, "{}"),
    def(
        m::VR_RUNS,
        "The runs kept, the newest first: what took the frames, the refresh, and the pacing that was in force",
        "{}",
        r#"{"runs":"[{id,path,name,ended,stand_in,refresh_hz,clock_rtt_ms,missed,of,pacing}]"}"#,
        "{}",
    ),
    def(m::VR_RENAME, "Give a run another name", r#"{"run":"string","name":"string"}"#, r#"{"name":"string"}"#, r#"{"run":"1","name":"Two on the way"}"#),
    def(m::VR_DELETE, "Delete a run and its file", r#"{"run":"string"}"#, r#"{"deleted":"string"}"#, r#"{"run":"1"}"#),
    def(
        m::VR_COMPARE,
        "Two runs side by side without changing the page: each in a few numbers and each hop's middle time in both. An id or `live`",
        r#"{"run":"string","against":"string"}"#,
        r#"{"run":"object","against":"object","hops":"[{hop,lane,ms,was_ms,change_ms}]"}"#,
        r#"{"run":"live","against":"1"}"#,
    ),
    def(
        m::VR_PACING,
        "The stream's pacing, a row each: the page's value, the file's, and what the game goes by (null until it said). `set` changes rows by their key as one step of Undo, `usual` puts every row back to the built-in values; a solo game takes them at once, and vr.save writes them to content/vr/tuning.vr.yaml",
        r#"{"set?":"{key:number}","usual?":"boolean"}"#,
        r#"{"rows":"[{key,name,does,unit,ends,value,saved,usual,in_force}]","trouble":"string|null"}"#,
        r#"{"set":{"window":3}}"#,
    ),
    def(
        m::VR_HOLD,
        "How a weapon is held: its points in centimetres from the gun's root (forward, left, up) and its other numbers; null for what it has none of. `weapon` brings another in front. `points` moves points, `amounts` sets numbers and `way` holds it in one_hand, two_hands or against the shoulder, all as one step of Undo. `copy_to` holds other weapons like it: their names, or `alike` for every one held the same way. `new` gives the weapon of a tag path (one of `without`: those of the open level with no hold, null until they are read) a hold of its own. `headset` true has the player's left hand move the weapon that is held in the running game until it is false: trigger to take the gun, X to put the left hand's place, Y to take a step back, each a step here. A game that cannot turns it off and says why in vr.status's `fitting`. The game shows the right hand's point at once; the rest is in at the next level load, and the scope at the next build",
        r#"{"weapon?":"string","points?":"{point:[number,3]}","amounts?":"{amount:number}","way?":"string","copy_to?":"[string]|alike","new?":"string","headset?":"boolean"}"#,
        r#"{"weapon":"string","weapons":"[string]","tag":"string","way":"string","changed":"boolean","points":"object","amounts":"object","without":"[string]|null","headset":"boolean"}"#,
        r#"{"weapon":"battle_rifle","points":{"hand":[1,-4,2]},"amounts":{"zoom":2.5}}"#,
    ),
    def(
        m::VR_SETTING,
        "Set one of the game's Video settings (vr.editor.graphics lists them) as a step of Undo. The game keeps it. REFUSED for VR Resolution, which scales the centre, or for a key it does not list",
        r#"{"key":"string","value":"boolean|number"}"#,
        r#"{"asked":"boolean"}"#,
        r#"{"key":"vr.snap","value":true}"#,
    ),
    def(
        m::VR_UNDO,
        "Take back the page's last edit, or with `redo` make it again. With `measurement` undo the last keep, rename or delete on Speed. Measurement edits have no redo. REFUSED when there is no such step",
        r#"{"redo?":"boolean","measurement?":"boolean"}"#,
        r#"{"step":"string"}"#,
        "{}",
    ),
    def(
        m::VR_SAVE,
        "Write what changed into content/vr: the grip and sight files, and the pacing, the reach, comfort, the menu, the HUD and the buttons in tuning.vr.yaml, with their comments kept. The files written. REFUSED when a file changed on the disk since it was read",
        "{}",
        r#"{"files":"[string]"}"#,
        "{}",
    ),
    def(m::VR_DISCARD, "Put everything on the page back to what its files hold, and forget the steps", "{}", r#"{"unsaved":"[string]"}"#, "{}"),
];

pub struct VrApi;

/// Whether `method` changes no package and no document of the map's.
pub(super) fn reads(method: &str) -> bool {
    METHODS.iter().chain(&vr_look::METHODS).any(|d| d.name == method)
}

impl Provider for VrApi {
    fn methods(&self) -> Vec<MethodDef> {
        [&METHODS[..], &vr_look::METHODS].concat()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        reads(method).then(|| {
            let data = app.data_root();
            app.vr_desk.open_here(&data);
            run(app, method, &P(params))
        })
    }
}

pub(super) fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

pub(super) fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

pub(super) fn flag(p: &P, key: &str) -> Result<Option<bool>, agent_proto::RpcError> {
    match p.0.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => p.bool(key).map(Some),
    }
}

/// The object under `key`, empty when it is not given.
pub(super) fn object(p: &P, key: &str) -> Result<Map<String, Value>, agent_proto::RpcError> {
    match p.0.get(key) {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(o)) => Ok(o.clone()),
        Some(_) => Err(invalid(format!("{key} is an object"))),
    }
}

pub(super) fn number(key: &str, v: &Value) -> Result<f32, agent_proto::RpcError> {
    v.as_f64().map(|v| v as f32).filter(|v| v.is_finite()).ok_or_else(|| invalid(format!("{key} is a number")))
}

pub(super) fn needs_game(app: &App) -> Result<(), agent_proto::RpcError> {
    if app.vr_desk.frames.paired() { Ok(()) } else { Err(refused("no game is running (game.status says why)")) }
}

fn shown(app: &App, id: &str) -> Result<Shown, agent_proto::RpcError> {
    if id == LIVE {
        return Ok(Shown::Live);
    }
    app.vr_desk.frames.runs.entry(id).map(|e| Shown::Kept(e.id.clone())).ok_or_else(|| invalid(format!("no run {id} (vr.runs lists them)")))
}

/// To a hundredth: more is noise of the clocks.
fn ms(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn told(t: &Told) -> Value {
    let lanes: Map<String, Value> = VrLane::ALL.iter().zip(t.lanes).map(|(l, v)| (l.name().to_lowercase(), json!(v.map(ms)))).collect();
    let missed: Map<String, Value> = VrLane::ALL.iter().map(|l| (l.name().to_lowercase(), json!(t.judged.missed_by(*l)))).collect();
    let v = t.verdict();
    json!({
        "verdict": {"smooth": v.smooth, "whose": v.whose.map(|l| l.name().to_lowercase()), "line": v.line, "change": v.change},
        "refresh_hz": t.refresh_hz,
        "refresh_said": t.refresh_said,
        "fps": t.fps.map(ms),
        "pictures": t.judged.pictures,
        "refreshes": t.judged.refreshes,
        "missed": t.judged.missed(),
        "missed_by": missed,
        "late": t.judged.late.len(),
        "judged_at": t.judged.at,
        "photon_ms": t.photon.map(|[p50, p95]| json!({"p50": ms(p50), "p95": ms(p95)})),
        "lanes_ms": lanes,
    })
}

fn status(app: &mut App) -> Value {
    let now = Instant::now();
    let desk = &mut app.vr_desk;
    let mut frames = told(&desk.frames.told());
    let f = &desk.frames;
    let more = json!({
        "shown": match &f.shown { Shown::Live => LIVE, Shown::Kept(id) => id.as_str() },
        "against": f.against,
        "held": f.held(),
        "reading": f.paired() && desk.wants_frames(now),
        "active": f.active,
        "stand_in": match &f.shown { Shown::Live => f.live().head.stand_in, Shown::Kept(id) => f.runs.entry(id).is_some_and(|e| e.head.stand_in) },
        "frame": f.picked,
        "measuring_s": f.left(now).map(|t| t.as_secs()),
        "trial": desk.trial.as_ref().map(|t| t.which().trim()),
        "trouble": f.trouble,
    });
    if let (Some(to), Value::Object(from)) = (frames.as_object_mut(), more) {
        to.extend(from);
    }
    let (model, why) = match &desk.hold.model {
        Model::None => ("none", None),
        Model::Reading { .. } => ("reading", None),
        Model::Ready { held, .. } => ("ready", held.lacks.clone()),
        Model::Failed { why, .. } => ("failed", Some(why.clone())),
    };
    json!({
        "view": desk.view.id(),
        "see": desk.see.id(),
        "weapon": desk.hold.weapon,
        "point": desk.hold.point.id(),
        "model": model,
        "model_why": why,
        "from": desk.hold.from.id(),
        "moves": desk.hold.moves.id(),
        "place": desk.place.id(),
        "fitting": {"on": desk.fitting.on, "moving": desk.fitting.moving, "trouble": desk.fitting.trouble},
        "frames": frames,
        "unsaved": desk.unsaved(),
        "undo": desk.step_name(true),
        "redo": desk.step_name(false),
        "trouble": desk.trouble,
        "headset": app.pairing.published.as_ref().map(|w| w["vr"].clone()),
    })
}

fn show(app: &mut App, p: &P) -> Reply {
    // Every param is checked before any of them acts.
    let view = p.opt_str("view")?.map(|v| View::parse(v).ok_or_else(|| invalid("view is look, weapons, controls or speed"))).transpose()?;
    let see = p.opt_str("see")?.map(|v| See::parse(v).ok_or_else(|| invalid("see is here, eye, both, body or wide"))).transpose()?;
    let point = p.opt_str("point")?.map(|v| Point::parse(v).ok_or_else(|| invalid("point is hand, support, shoulder, muzzle or eyepiece"))).transpose()?;
    let from = p.opt_str("from")?.map(|v| LookFrom::parse(v).ok_or_else(|| invalid("from is outside, eye or original"))).transpose()?;
    let moves = p.opt_str("moves")?.map(|v| Moves::parse(v).ok_or_else(|| invalid("moves is rest, reload, melee or throw"))).transpose()?;
    let place = p.opt_str("place")?.map(|v| Place::parse(v).ok_or_else(|| invalid("place is foot, vehicle or dual"))).transpose()?;
    let run = p.opt_str("run")?.map(|id| shown(app, id)).transpose()?;
    let nothing = p.0.get("against").is_some_and(Value::is_null);
    let against = if nothing { None } else { p.opt_str("against")? };
    let against = match against.map(|id| shown(app, id)).transpose()? {
        Some(Shown::Live) => return Err(invalid("against is a kept run")),
        Some(Shown::Kept(id)) => Some(id),
        None => None,
    };
    let lets_go = p.0.get("frame").is_some_and(Value::is_null);
    let frame = if lets_go { None } else { p.opt_u64("frame")? };
    let back = match p.opt_str("late")? {
        None => None,
        Some("next") => Some(false),
        Some("previous") => Some(true),
        Some(_) => return Err(invalid("late is next or previous")),
    };
    if back.is_some() && frame.is_some() {
        return Err(invalid("give one of frame or late"));
    }
    let (hold, page) = (flag(p, "hold")?, flag(p, "page")?);
    let weapon = p.opt_str("weapon")?;
    if let Some(name) = weapon
        && !app.vr_desk.hold.names.iter().any(|n| n == name)
    {
        return Err(invalid(format!("no weapon {name:?} (vr.hold lists them)")));
    }

    let desk = &mut app.vr_desk;
    if let Some(name) = weapon {
        desk.choose_weapon(name).map_err(refused)?;
    }
    if let Some(point) = point {
        if desk.hold.docs().is_none_or(|d| point.at(d).is_none()) {
            return Err(refused(format!("{} has no {}", desk.hold.weapon.as_deref().unwrap_or("nothing"), point.name().to_lowercase())));
        }
        desk.hold.point = point;
    }
    if let Some(run) = run {
        desk.frames.show(run);
    }
    if nothing || against.is_some() {
        desk.frames.against = against;
    }
    desk.view = view.unwrap_or(desk.view);
    desk.see = see.unwrap_or(desk.see);
    desk.hold.from = from.unwrap_or(desk.hold.from);
    desk.place = place.unwrap_or(desk.place);
    if let Some(moves) = moves {
        desk.hold.play(moves, Instant::now());
    }
    if let Some(on) = hold {
        desk.frames.hold(on);
    }
    if let Some(n) = frame {
        if desk.frames.showing().map_err(refused)?.row(n).is_none() {
            return Err(refused(format!("the frames shown have no {n} (vr.frames lists them)")));
        }
        desk.frames.pick(Some(n));
    } else if lets_go {
        desk.frames.pick(None);
    }
    if let Some(back) = back
        && !desk.frames.next_late(back)
    {
        return Err(refused("no late picture that way"));
    }
    if page == Some(true) {
        app.open_page("vr").map_err(refused)?;
    }
    Ok(status(app))
}

fn late(l: &VrLate) -> Value {
    json!({"gap_ms": ms(l.gap_ms), "missed": l.missed, "by": l.why.lane().map(|v| v.name().to_lowercase()), "why": l.why.words()})
}

fn row(r: &VrFrameRow, l: Option<&VrLate>) -> Value {
    json!({
        "n": r.n, "frame": r.frame, "at_ms": r.at_ms, "ms": ms(r.last()), "bytes": r.bytes, "key": r.key, "refresh": r.refresh,
        "rate_mbps": r.rate_mbps, "in_flight": r.in_flight, "pose_to_photon_ms": r.pose_to_photon_ms.map(ms),
        "end": r.end, "end_words": r.end.map(|e| e.words()), "late": l.map(late),
    })
}

fn frames(app: &mut App, p: &P) -> Reply {
    let limit = p.opt_usize("limit")?.unwrap_or(FRAMES);
    let only = flag(p, "late")?.unwrap_or(false);
    let run = app.vr_desk.frames.showing().map_err(refused)?;
    let told = app.vr_desk.frames.told();
    let rows: Vec<Value> = run
        .rows
        .iter()
        .map(|r| (r, told.judged.late_at(r.n)))
        .filter(|(_, l)| !only || l.is_some())
        .map(|(r, l)| row(r, l))
        .collect();
    let from = rows.len().saturating_sub(limit);
    Ok(json!({"total": rows.len(), "frames": &rows[from..]}))
}

fn frame(app: &mut App, p: &P) -> Reply {
    let n = p.u64("n")?;
    let run = app.vr_desk.frames.showing().map_err(refused)?;
    let told = app.vr_desk.frames.told();
    let r = run.row(n).ok_or_else(|| refused(format!("the frames shown have no {n} (vr.frames lists them)")))?;
    let spans: Vec<Value> = r
        .spans()
        .iter()
        .map(|s| {
            json!({
                "hop": s.hop.name(), "lane": s.hop.lane().name().to_lowercase(), "does": s.hop.does(), "from_ms": ms(s.from), "to_ms": ms(s.to),
                "ms": ms(s.ms()), "usual_ms": told.judged.usual_ms(s.hop).map(ms),
            })
        })
        .collect();
    let l = told.judged.late_at(n);
    Ok(json!({"frame": row(r, l), "spans": spans, "late": l.map(late)}))
}

fn measure(app: &mut App, p: &P) -> Reply {
    let mut to = app.vr_desk.frames.ask;
    to.stop = flag(p, "stop")?.unwrap_or(false);
    for (key, place) in [
        ("seconds", &mut to.seconds),
        ("refresh_hz", &mut to.refresh_hz),
        ("link_ms", &mut to.link_ms),
        ("link_mbps", &mut to.link_mbps),
        ("decode_ms", &mut to.decode_ms),
        ("turn_deg", &mut to.turn_deg),
    ] {
        *place = p.opt_f32(key)?.unwrap_or(*place);
    }
    if let Some(eye) = p.0.get("eye").filter(|v| !v.is_null()) {
        to.eye = serde_json::from_value(eye.clone()).map_err(|_| invalid("eye is [width, height] in pixels"))?;
    }
    to.check().map_err(invalid)?;
    let motion = match p.0.get("motion") {
        None => app.vr_desk.frames.motion.clone(),
        Some(Value::Null) => None,
        Some(_) => Some(recording(app, p.str("motion")?)?),
    };
    needs_game(app)?;
    let desk = &mut app.vr_desk;
    desk.frames.ask = VrStreamMeasureParams { stop: false, ..to };
    desk.frames.motion = motion;
    if to.stop {
        desk.stop_trial();
    }
    desk.ask(Ask::Measure(to));
    Ok(json!({"asked": to, "motion": desk.frames.motion.as_ref().map(|m| &m.name)}))
}

/// A motion the running game has kept, by its name.
fn recording(app: &App, name: &str) -> Result<VrRecordingInfo, agent_proto::RpcError> {
    let kept = app.pairing.published.as_ref().map(|w| w["vr"]["recordings"].clone()).unwrap_or_default();
    let kept: Vec<VrRecordingInfo> = serde_json::from_value(kept).unwrap_or_default();
    kept.into_iter().find(|r| r.name == name).ok_or_else(|| refused(format!("the game has kept no motion {name} (vr.editor.status lists them)")))
}

fn head(h: &Head) -> Value {
    json!({
        "name": h.name, "ended": h.ended, "stand_in": h.stand_in, "refresh_hz": h.refresh_hz, "clock_rtt_ms": h.clock_rtt_ms,
        "missed": h.missed, "of": h.of, "pacing": h.pacing,
    })
}

fn compare(app: &mut App, p: &P) -> Reply {
    let (a, b) = (shown(app, p.str("run")?)?, shown(app, p.str("against")?)?);
    let (a, b) = (app.vr_desk.frames.told_of(&a).map_err(refused)?, app.vr_desk.frames.told_of(&b).map_err(refused)?);
    let hops: Vec<Value> = beside(&a, Some(&b))
        .iter()
        .map(|h| {
            json!({
                "hop": h.hop.name(), "lane": h.hop.lane().name().to_lowercase(), "ms": h.ms.map(ms), "was_ms": h.was.map(ms),
                "change_ms": h.ms.zip(h.was).map(|(a, b)| ms(a - b)),
            })
        })
        .collect();
    Ok(json!({"run": told(&a), "against": told(&b), "hops": hops}))
}

fn pacing(app: &mut App, p: &P) -> Reply {
    let set = object(p, "set")?;
    let usual = flag(p, "usual")?.unwrap_or(false);
    let desk = &mut app.vr_desk;
    if usual && !set.is_empty() {
        return Err(invalid("give one of set or usual"));
    }
    if usual {
        desk.put_pacing("Usual pacing", Pacing::default(), false).map_err(invalid)?;
    }
    // One by one a pair of values can be wrong between the two.
    let mut to = desk.pacing.now;
    for (key, v) in &set {
        let v = number(key, v)?;
        to = match to.with(key, v) {
            Ok(next) => next,
            Err(why) if set.len() == 1 => return Err(invalid(why)),
            Err(_) => return Err(invalid(format!("{key} cannot be {v} with the other rows as they are: set them one call at a time"))),
        };
    }
    match set.keys().next() {
        Some(key) if set.len() == 1 => desk.edit_pacing(key, to.value(key).unwrap_or_default(), false).map_err(invalid)?,
        Some(_) => desk.put_pacing("Set the pacing", to, false).map_err(invalid)?,
        None => {}
    }
    let (d, was) = (desk.pacing, Pacing::default());
    let rows: Vec<Value> = Pacing::ROWS
        .iter()
        .map(|r| {
            json!({
                "key": r.key, "name": r.name, "does": r.does, "unit": r.unit, "ends": r.ends, "value": d.now.value(r.key), "saved": d.saved.value(r.key),
                "usual": was.value(r.key), "in_force": d.in_force.and_then(|f| f.value(r.key)),
            })
        })
        .collect();
    Ok(json!({"rows": rows, "trouble": desk.live_trouble}))
}

fn hold(app: &mut App, p: &P) -> Reply {
    let (points, amounts) = (object(p, "points")?, object(p, "amounts")?);
    let way = p.opt_str("way")?.map(|v| Way::parse(v).ok_or_else(|| invalid("way is one_hand, two_hands or shoulder"))).transpose()?;
    let copy = match p.0.get("copy_to") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s == "alike" => Some(None),
        Some(v) => Some(Some(serde_json::from_value::<Vec<String>>(v.clone()).map_err(|_| invalid("copy_to is a list of weapons, or alike"))?)),
    };
    let edits = !points.is_empty() || !amounts.is_empty() || way.is_some();
    let headset = flag(p, "headset")?;
    if let Some(name) = p.opt_str("weapon")? {
        app.vr_desk.choose_weapon(name).map_err(invalid)?;
    }
    if let Some(tag) = p.opt_str("new")? {
        app.vr_new_hold(tag).map_err(refused)?;
    }
    let mut docs = app.vr_desk.hold.docs().cloned().ok_or_else(|| refused("there is no content/vr with weapons here"))?;
    let has = |app: &App, what: &str| refused(format!("{} has no {what}", app.vr_desk.hold.weapon.as_deref().unwrap_or("it")));
    if let Some(way) = way {
        docs = held_with(&docs, way, app.vr_desk.hold.held().map(|h| &**h)).map_err(refused)?;
    }
    for (key, v) in &points {
        let point = Point::parse(key).ok_or_else(|| invalid("points are hand, support, shoulder, muzzle and eyepiece"))?;
        let at = super::params::vec3(key, v)?;
        if !point.put(&mut docs, at.map(|c| c / CM_PER_UNIT)) {
            return Err(has(app, point.id()));
        }
    }
    for (key, v) in &amounts {
        let amount = Amount::parse(key).ok_or_else(|| invalid("amounts are roll_deg, settle_ms, zoom, lens_cm, engage_cm and release_cm"))?;
        if !amount.put(&mut docs, number(key, v)?) {
            return Err(has(app, amount.id()));
        }
    }
    if edits {
        app.vr_desk.settle();
        app.vr_desk.edit_docs("Change the hold", docs, false).map_err(invalid)?;
    }
    if let Some(to) = copy {
        let desk = &mut app.vr_desk;
        match to {
            Some(names) => desk.copy_hold(&names),
            None => desk.copy_to_alike(),
        }
        .map_err(refused)?;
    }
    if let Some(on) = headset.filter(|on| *on != app.vr_desk.fitting.on) {
        app.vr_desk.fitting = Fitting { on, ..Fitting::default() };
    }
    app.vr_lacking();
    let hold = &app.vr_desk.hold;
    let (name, open) = hold.front().ok_or_else(|| refused("no weapon is open"))?;
    let mut said = held(name, open.dirty(), &open.docs, &hold.names);
    said["headset"] = json!(app.vr_desk.fitting.on);
    said["without"] = json!(hold.lacking.tags.as_ref().and_then(|t| t.as_ref().ok()));
    Ok(said)
}

fn held(name: &str, changed: bool, docs: &Docs, names: &[String]) -> Value {
    let points: Map<String, Value> =
        Point::ALL.iter().map(|w| (w.id().to_owned(), json!(w.at(docs).map(|v| v.map(|c| ms(c * CM_PER_UNIT)))))).collect();
    let amounts: Map<String, Value> = Amount::ALL.iter().map(|a| (a.id().to_owned(), json!(a.of(docs).map(ms)))).collect();
    json!({"weapon": name, "weapons": names, "tag": docs.grip.weapon, "way": Way::of(docs).id(), "changed": changed, "points": points, "amounts": amounts})
}

fn setting(app: &mut App, p: &P) -> Reply {
    let key = p.str("key")?;
    if crate::app::vr_desk::fixed_setting(key) {
        return Err(refused(crate::app::vr_desk::FIXED_RESOLUTION));
    }
    let value = p.get("value").filter(|v| v.is_boolean() || v.is_number()).cloned().ok_or_else(|| invalid("value is true, false or a number"))?;
    let row: Row = app.vr_desk.settings.iter().find(|r| r.key == key).cloned().ok_or_else(|| {
        refused(if app.vr_desk.settings.is_empty() { "the settings are the running game's, and there is none".to_owned() } else { format!("{key} is not a Video setting") })
    })?;
    if let Some(why) = row.locked {
        return Err(refused(why));
    }
    app.vr_desk.settle();
    app.vr_desk.edit_setting(&row.label, key, row.value, value);
    Ok(json!({"asked": true}))
}

fn run(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::VR_STATUS => Ok(status(app)),
        m::VR_SHOW => show(app, p),
        m::VR_WATCH => {
            let seconds = p.u64("seconds")?.min(LONGEST_S);
            needs_game(app)?;
            app.vr_desk.watch(Instant::now(), Duration::from_secs(seconds));
            Ok(json!({"seconds": seconds}))
        }
        m::VR_FRAMES => frames(app, p),
        m::VR_FRAME => frame(app, p),
        m::VR_MEASURE => measure(app, p),
        m::VR_KEEP => {
            let in_force = app.vr_desk.pacing.in_force;
            let id = app.vr_desk.frames.keep(in_force).map_err(refused)?;
            Ok(json!({"id": id}))
        }
        m::VR_RUNS => {
            let runs = app.vr_desk.frames.runs.list().iter().map(|e| {
                let mut v = head(&e.head);
                (v["id"], v["path"]) = (json!(e.id), json!(e.path));
                v
            });
            Ok(json!({"runs": runs.collect::<Vec<_>>()}))
        }
        m::VR_RENAME => {
            let name = p.str("name")?;
            app.vr_desk.frames.rename(p.str("run")?, name).map_err(refused)?;
            Ok(json!({"name": name.trim()}))
        }
        m::VR_DELETE => {
            let id = p.str("run")?;
            app.vr_desk.frames.delete(id).map_err(refused)?;
            Ok(json!({"deleted": id}))
        }
        m::VR_COMPARE => compare(app, p),
        m::VR_PACING => pacing(app, p),
        m::VR_HOLD => hold(app, p),
        m::VR_SETTING => setting(app, p),
        m::VR_UNDO => {
            let redo = flag(p, "redo")?.unwrap_or(false);
            if flag(p, "measurement")?.unwrap_or(false) {
                if redo {
                    return Err(invalid("Measurement edits have no redo"));
                }
                let frames = &mut app.vr_desk.frames;
                let step = frames.undo_name().ok_or_else(|| refused("No measurement edit to undo"))?;
                frames.undo_measurement().map_err(refused)?;
                return Ok(json!({"step": step}));
            }
            let step = app.vr_desk.step(!redo).ok_or_else(|| refused(if redo { "nothing to redo" } else { "nothing to undo" }))?;
            Ok(json!({"step": step}))
        }
        m::VR_SAVE => {
            let wrote = app.vr_desk.save().map_err(refused)?;
            Ok(json!({"files": wrote}))
        }
        m::VR_DISCARD => {
            app.vr_desk.discard();
            Ok(json!({"unsaved": app.vr_desk.unsaved()}))
        }
        _ => vr_look::run(app, method, p),
    }
}

/// A `content/vr` of two weapons in `dir`, a game of thirty frames, and a run
/// of them with the id `1`: what the examples are run on.
#[cfg(test)]
pub(crate) fn test_setup(app: &mut App, dir: &std::path::Path) {
    use crate::app::vr_desk::runs::{Run, sample_rows};
    use crate::play::vr_editor::RowKind;
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr");
    let root = dir.join("vr");
    let measurements = dir.join("data").join("studio").join("vr-frames");
    for file in ["tuning.vr.yaml", "grips/battle_rifle.grip.yaml", "grips/smg.grip.yaml", "sights/battle_rifle.sight.yaml"] {
        let to = root.join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from.join(file), to).unwrap();
    }
    let desk = &mut app.vr_desk;
    desk.open(root);
    desk.frames.runs.open(&measurements);
    let head = Head { name: "Kept".into(), ended: 1, stand_in: true, refresh_hz: Some(72.0), ..Head::default() };
    desk.frames.runs.add(Run { head, rows: sample_rows(30) }).unwrap();
    desk.frames.follow(Some(1));
    let live = agent_proto_vr::VrStreamFramesReply { active: true, refresh_hz: Some(72.0), frames: sample_rows(30), next: 30, ..Default::default() };
    assert!(desk.frames.take(live, None, Instant::now()).is_none());
    desk.settings = vec![Row {
        key: "vr.snap".into(),
        label: "Aim assist".into(),
        help: String::new(),
        kind: RowKind::Bool,
        value: json!(false),
        apply: "live".into(),
        pending: false,
        locked: None,
    }];
    desk.edit_pacing("stale_frames", 4.0, false).unwrap();
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::api::Api;
    use crate::play::testing::Temp;

    /// The setup with nothing changed on it.
    pub(crate) fn set(name: &str) -> (Temp, App, Api) {
        let t = Temp::new(name);
        let mut app = App::new();
        test_setup(&mut app, &t.0);
        app.vr_desk.discard();
        app.vr_desk.take_asks();
        (t, app, Api::new())
    }

    #[test]
    fn the_resolution_row_scales_the_readout_but_never_becomes_an_edit() {
        let (_t, mut app, mut api) = set("vr-resolution");
        let mut row = app.vr_desk.settings[0].clone();
        row.key = "graphics.vr_resolution".into();
        row.value = json!(100);
        app.vr_desk.settings_are(&[row.clone()]);
        let ppd = app.vr_desk.centre_ppd().unwrap();
        assert!((ppd - 14.4).abs() < 1e-4);
        row.value = json!(125);
        app.vr_desk.settings_are(&[row.clone()]);
        assert_eq!(app.vr_desk.centre_ppd(), Some(18.0));
        app.vr_desk.edit_setting("Resolution", &row.key, row.value, json!(50));
        for method in [m::VR_SETTING, m::VR_EDITOR_GRAPHICS] {
            let err = api.call(&mut app, method, json!({"key": row.key, "value": 50})).unwrap_err();
            assert_eq!(err.code, code::REFUSED);
            assert_eq!(err.message, crate::app::vr_desk::FIXED_RESOLUTION);
        }
        assert!(!app.vr_desk.can_undo() && app.vr_desk.take_asks().is_empty());
    }

    #[test]
    fn show_changes_nothing_when_any_of_it_is_wrong() {
        let (_t, mut app, mut api) = set("vr-show");
        for bad in [
            json!({"view": "speed", "see": "nose"}),
            json!({"view": "speed", "moves": "dance"}),
            json!({"view": "speed", "run": "9"}),
            json!({"view": "speed", "against": "live"}),
            json!({"view": "speed", "weapon": "banana"}),
            json!({"view": "speed", "frame": 3, "late": "next"}),
        ] {
            assert_eq!(api.call(&mut app, m::VR_SHOW, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
        assert_eq!(app.vr_desk.view, View::Look);
        let v = api.call(&mut app, m::VR_SHOW, json!({"view": "speed", "late": "next"})).unwrap();
        assert_eq!((&v["view"], &v["frames"]["frame"], &v["frames"]["held"]), (&json!("speed"), &json!(10), &json!(true)));
        assert_eq!((&v["frames"]["verdict"]["smooth"], &v["frames"]["verdict"]["whose"]), (&json!(false), &json!("encoder")));
        let v = api.call(&mut app, m::VR_SHOW, json!({"view": "weapons", "from": "original", "moves": "reload"})).unwrap();
        assert_eq!((&v["from"], &v["moves"]), (&json!("original"), &json!("reload")));
        assert_eq!(api.call(&mut app, m::VR_SHOW, json!({"frame": 99})).unwrap_err().code, code::REFUSED);
        assert_eq!(api.call(&mut app, m::VR_SHOW, json!({"weapon": "smg", "point": "eyepiece"})).unwrap_err().code, code::REFUSED);
    }

    #[test]
    fn undo_measurement_restores_the_picked_run_and_frame() {
        let (_t, mut app, mut api) = set("vr-undo-run");
        let pick = json!({"view":"speed","run":"1","frame":10});
        api.call(&mut app, m::VR_SHOW, pick).unwrap();
        api.call(&mut app, m::VR_DELETE, json!({"run":"1"})).unwrap();
        assert!(app.vr_desk.frames.runs.entry("1").is_none());
        let undo = json!({"measurement":true});
        api.call(&mut app, m::VR_UNDO, undo.clone()).unwrap();
        let state = api.call(&mut app, m::VR_STATUS, json!({})).unwrap();
        assert_eq!(state["frames"]["shown"], "1");
        assert_eq!(state["frames"]["frame"], 10);
        assert_eq!(api.call(&mut app, m::VR_UNDO, undo).unwrap_err().code, code::REFUSED);
    }

    #[test]
    fn the_late_frames_say_why_and_who() {
        let (_t, mut app, mut api) = set("vr-late");
        let v = api.call(&mut app, m::VR_FRAMES, json!({"late": true})).unwrap();
        let list = v["frames"].as_array().unwrap();
        assert_eq!(list.iter().map(|f| f["n"].as_u64().unwrap()).collect::<Vec<_>>(), [10, 21]);
        assert_eq!((&list[0]["late"]["by"], &list[1]["late"]["by"]), (&json!("encoder"), &json!("headset")));
        let v = api.call(&mut app, m::VR_FRAME, json!({"n": 10})).unwrap();
        let encode = v["spans"].as_array().unwrap().iter().find(|s| s["hop"] == "Encode").unwrap().clone();
        assert_eq!((&encode["lane"], &encode["usual_ms"]), (&json!("encoder"), &json!(6.0)));
        assert!(encode["ms"].as_f64().unwrap() > 30.0);
    }

    #[test]
    fn a_hold_is_changed_in_centimetres_undone_and_saved() {
        let (t, mut app, mut api) = set("vr-hold");
        let v = api.call(&mut app, m::VR_HOLD, json!({"weapon": "battle_rifle"})).unwrap();
        assert_eq!(v["points"]["hand"], json!([1.0, -4.0, 2.0]));
        assert_eq!(v["points"]["shoulder"], Value::Null);
        let ask = json!({"points": {"hand": [2, -4, 2], "eyepiece": [3, 0, 20]}, "amounts": {"zoom": 3}});
        let v = api.call(&mut app, m::VR_HOLD, ask).unwrap();
        assert_eq!((&v["points"]["hand"], &v["amounts"]["zoom"], &v["changed"]), (&json!([2.0, -4.0, 2.0]), &json!(3.0), &json!(true)));
        assert!(matches!(app.vr_desk.take_asks().as_slice(), [Ask::Grip(_)]), "the game is told of the hand");
        assert_eq!(api.call(&mut app, m::VR_HOLD, json!({"points": {"shoulder": [0, 0, 0]}})).unwrap_err().code, code::REFUSED);

        let v = api.call(&mut app, m::VR_UNDO, json!({})).unwrap();
        assert_eq!(v["step"], "Change the hold");
        let v = api.call(&mut app, m::VR_HOLD, json!({})).unwrap();
        assert_eq!((&v["points"]["hand"], &v["amounts"]["zoom"], &v["changed"]), (&json!([1.0, -4.0, 2.0]), &json!(2.0), &json!(false)));
        api.call(&mut app, m::VR_UNDO, json!({"redo": true})).unwrap();
        let v = api.call(&mut app, m::VR_SAVE, json!({})).unwrap();
        assert_eq!(v["files"].as_array().unwrap().len(), 2, "its grip and its sight");
        let text = std::fs::read_to_string(t.0.join("vr/sights/battle_rifle.sight.yaml")).unwrap();
        assert!(text.starts_with('#') && text.contains("zoom: 3.0"), "{text}");
        assert_eq!(api.call(&mut app, m::VR_STATUS, json!({})).unwrap()["unsaved"], json!([]));
    }

    #[test]
    fn a_hold_is_copied_and_a_motion_the_game_has_not_kept_is_refused() {
        let (_t, mut app, mut api) = set("vr-copy");
        api.call(&mut app, m::VR_HOLD, json!({"weapon": "battle_rifle", "points": {"hand": [2, -4, 2]}})).unwrap();
        api.call(&mut app, m::VR_HOLD, json!({"copy_to": ["smg"]})).unwrap();
        let v = api.call(&mut app, m::VR_HOLD, json!({"weapon": "smg"})).unwrap();
        assert_eq!(v["points"]["hand"], json!([2.0, -4.0, 2.0]));
        assert_eq!(api.call(&mut app, m::VR_UNDO, json!({})).unwrap()["step"], "Copy the hold");
        assert_eq!(api.call(&mut app, m::VR_HOLD, json!({"weapon": "smg"})).unwrap()["changed"], false);
        assert_eq!(api.call(&mut app, m::VR_HOLD, json!({"way": "three_hands"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(api.call(&mut app, m::VR_HOLD, json!({"headset": true})).unwrap()["headset"], true);
        assert_eq!(api.call(&mut app, m::VR_STATUS, json!({})).unwrap()["fitting"], json!({"on": true, "moving": false, "trouble": null}));
        assert_eq!(api.call(&mut app, m::VR_HOLD, json!({"headset": false})).unwrap()["headset"], false);

        assert_eq!(api.call(&mut app, m::VR_MEASURE, json!({"motion": "walk"})).unwrap_err().code, code::REFUSED);
        app.pairing.published = Some(json!({"vr": {"recordings": [{"name": "walk", "path": "", "bytes": 1, "samples": 9, "span_s": 4.0}]}}));
        assert_eq!(api.call(&mut app, m::VR_MEASURE, json!({"motion": "walk"})).unwrap()["motion"], "walk");
    }

    #[test]
    fn pacing_is_set_in_one_step_and_a_wrong_row_changes_none() {
        let (_t, mut app, mut api) = set("vr-pacing");
        for bad in [json!({"set": {"window": 99}}), json!({"set": {"windows": 2}}), json!({"set": {"window": 3, "calm_s": "long"}}), json!({"set": {"window": 3}, "usual": true})] {
            assert_eq!(api.call(&mut app, m::VR_PACING, bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
        assert!(!app.vr_desk.pacing_dirty());
        let v = api.call(&mut app, m::VR_PACING, json!({"set": {"window": 3, "calm_s": 2}})).unwrap();
        let row = |v: &Value, key: &str| v["rows"].as_array().unwrap().iter().find(|r| r["key"] == key).unwrap().clone();
        assert_eq!((&row(&v, "window")["value"], &row(&v, "window")["saved"]), (&json!(3.0), &json!(2.0)));
        assert_eq!(row(&v, "window")["in_force"], Value::Null, "no game has said it");
        api.call(&mut app, m::VR_UNDO, json!({})).unwrap();
        assert!(!app.vr_desk.pacing_dirty(), "both went back in one step");
    }

    #[test]
    fn what_needs_a_game_says_there_is_none() {
        let (_t, mut app, mut api) = set("vr-none");
        app.vr_desk.frames.follow(None);
        for (method, params) in [(m::VR_WATCH, json!({"seconds": 5})), (m::VR_MEASURE, json!({}))] {
            assert_eq!(api.call(&mut app, method, params).unwrap_err().code, code::REFUSED, "{method}");
        }
        assert_eq!(api.call(&mut app, m::VR_MEASURE, json!({"seconds": 1000})).unwrap_err().code, code::INVALID_PARAMS);
        assert!(app.vr_desk.take_asks().is_empty());
        assert_eq!(api.call(&mut app, m::VR_FRAMES, json!({})).unwrap()["total"], 30, "the last game's frames stay");
    }
}
