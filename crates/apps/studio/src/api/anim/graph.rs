//! The animation graph in the agent API: what a creature, a weapon or a
//! vehicle plays in which state, read and edited by name on the tag's
//! draft (docs/tools/anim-edit/animation-documents.md, "The graph").

use anim_edit::graph::{
    ClipRef, DIRECTIONS, Driven, Edit, Graph, Ik, PARTS, Pick, Play, Problem, Set, Type,
};
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, anim_tag, def, err};
use crate::App;

pub(super) const GRAPH: MethodDef = def(
    m::ANIM_GRAPH,
    "An animation graph (jmad) as what it means, with its unsaved edits. Alone: every set (a mode, a weapon class and a weapon type, as combat:rifle:br) with how much it holds, the graphs, sounds and effects it uses, the clips the object plays by itself (suspension, driven), what cannot play as it stands (problems) and the clips nothing plays (unused). With set: that set's states, overlays, transitions and damage clips, each with the clip it plays",
    r#"{"tag":"string","set?":"string (mode:class:type, exact; anim.graph.find looks as the game does)","clips?":"boolean (default false; true lists every clip)"}"#,
    r#"{"tag":"string","sets?":"[{set,path,states,overlays,transitions,damage}] (counts)","clip_count?":"integer","clips?":"[{index,name,type,frames}]","graphs?":"[string] (the others it plays clips of)","sounds?":"[string]","effects?":"[string]","suspension?":"[{name,by,clip}]","driven?":"[{name,by,clip}]","problems?":"[{path,words}]","unused?":"[string]","set?":"string","path?":"string","states?":"[{name,clip:{graph,clip,name}|null}]","overlays?":"[{name,clip}]","transitions?":"[{from,to:[{to,clip,link}]}]","damage?":"[{name,hits:[{from,part,clip}]}]","mode_ik?":"[{marker,attach_to}]","weapon_ik?":"[{marker,attach_to}]"}"#,
    r#"{"tag":"jmad:invented\\stickman"}"#,
);

pub(super) const FIND: MethodDef = def(
    m::ANIM_GRAPH_FIND,
    "The clip the game plays for a state or an overlay with a set asked for. It looks in the exact mode and then any; within each the exact class and then any; within each the exact type and then any. tried lists the sets in that order",
    r#"{"tag":"string","set":"string (mode:class:type)","state?":"string","overlay?":"string (instead of state)"}"#,
    r#"{"tag":"string","found":"{set,path,clip:{graph,clip,name}|null}|null","tried":"[string]"}"#,
    r#"{"tag":"jmad:invented\\stickman","set":"combat:rifle:br","state":"idle"}"#,
);

pub(super) const CLIP: MethodDef = def(
    m::ANIM_GRAPH_CLIP,
    "One clip of an animation graph: its type, frames, the frame it repeats from, its variants, the frame, sound and effect events in it, and every place in the graph that plays it",
    r#"{"tag":"string","clip":"string|integer (its name or index)"}"#,
    r#"{"tag":"string","index":"integer","name":"string","type":"base|overlay|replacement|unknown","frames":"integer","loop_from":"integer","weight":"number","next":"integer|null (the next variant)","first":"integer|null (the first variant)","events":"[{frame,list:frame|sound|effect,index,words}]","uses":"[{path,words}]"}"#,
    r#"{"tag":"jmad:invented\\stickman","clip":"combat:idle"}"#,
);

pub(super) const EDIT: MethodDef = def(
    m::ANIM_GRAPH_EDIT,
    "Edit an animation graph by name, as one undo step: every edit or none. Each edit has do: play {at, clip}; add_state {set, name, clip, overlay?}, which makes the mode, class and type it needs; add_transition {set, from, to: mode:state, clip, link?}; link {at, link}, the moment of the clip being left that a transition waits for (0 none, 1 to 4 for change points A to D, frame events 5 to 8); copy_set {set, to}; rename {at, name}, whose transitions follow; remove {at}, with the transitions that would lead nowhere; add_event {clip, frame, and one of event (primary_key, secondary_key, left_foot, right_foot or a number), sound (with marker?) and effect (places in the graph's lists)}; move_event {clip, list: frame|sound|effect, index, frame}; remove_event {clip, list, index}; loop_from {clip, frame}. at is {set} for a mode, mode:class or mode:class:type, and with a whole set {set, state}, {set, state, to}, {set, overlay}, {set, damage} or {set, damage, from: front|left|right|back, part}. A clip is a name, a number (-1 for none) or {graph, clip}. A list grows past its room only with map growth on",
    r#"{"tag":"string","edits":"[{do,...}]"}"#,
    r#"{"tag":"string","done":"[string] (what each edit did)","problems":"[{path,words}] (what cannot play in the graph after them)"}"#,
    r#"{"tag":"jmad:invented\\stickman","edits":[{"do":"play","at":{"set":"combat:any:any","state":"idle"},"clip":"combat:arm_over"}]}"#,
);

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

fn open(app: &mut App, p: &P) -> Result<(TagId, Graph), agent_proto::RpcError> {
    let tag = anim_tag(app, p)?;
    let graph = app.anim_graph(tag).map_err(|e| err(code::REFUSED, e))?;
    Ok((tag, graph))
}

fn set_param(p: &P) -> Result<Set, agent_proto::RpcError> {
    p.str("set")?
        .parse()
        .map_err(|e| invalid(format!("set: {e}")))
}

fn clip_json(g: &Graph, clip: ClipRef) -> Value {
    if clip.clip == -1 {
        return Value::Null;
    }
    json!({"graph": clip.graph, "clip": clip.clip, "name": g.clip_name(clip)})
}

fn plays_json(g: &Graph, plays: &[Play]) -> Vec<Value> {
    plays
        .iter()
        .map(|p| json!({"name": p.name, "clip": clip_json(g, p.clip)}))
        .collect()
}

fn driven_json(g: &Graph, driven: &[Driven]) -> Vec<Value> {
    driven
        .iter()
        .map(|d| json!({"name": d.name, "by": d.by, "clip": clip_json(g, d.clip)}))
        .collect()
}

fn ik_json(ik: &[Ik]) -> Vec<Value> {
    ik.iter()
        .map(|i| json!({"marker": i.marker, "attach_to": i.attach_to}))
        .collect()
}

fn problems_json(problems: &[Problem]) -> Vec<Value> {
    problems
        .iter()
        .map(|p| json!({"path": p.path, "words": p.words}))
        .collect()
}

/// The names of tags the graph refers to; one the map lacks as its number.
fn tag_names(app: &App, ids: &[u32]) -> Vec<String> {
    let name = |id: &u32| {
        let t = app.shown_tags().tag(TagId(*id));
        t.map_or_else(
            || format!("{id:#010x}"),
            |t| format!("{}:{}", t.group, t.name),
        )
    };
    ids.iter().map(name).collect()
}

fn set_json(g: &Graph, set: &Set, path: &str, kind: &Type) -> Value {
    let transitions: Vec<Value> = kind
        .transitions
        .iter()
        .map(|t| {
            let to: Vec<Value> = t
                .to
                .iter()
                .map(|d| json!({"to": format!("{}:{}", d.mode, d.state), "clip": clip_json(g, d.clip), "link": d.link}))
                .collect();
            json!({"from": t.state, "to": to})
        })
        .collect();
    let damage: Vec<Value> = kind
        .damage
        .iter()
        .map(|d| {
            let sides = d.hits.iter().zip(DIRECTIONS);
            let hits: Vec<Value> = sides
                .flat_map(|(parts, from)| parts.iter().zip(PARTS).map(move |(clip, part)| (from, part, *clip)))
                .filter(|(.., clip)| clip.clip != -1)
                .map(|(from, part, clip)| json!({"from": from, "part": part, "clip": clip_json(g, clip)}))
                .collect();
            json!({"name": d.name, "hits": hits})
        })
        .collect();
    let mode = g.modes.iter().find(|m| m.name == set.mode);
    let class = mode.and_then(|m| m.classes.iter().find(|c| c.name == set.class));
    json!({
        "set": set.to_string(),
        "path": path,
        "states": plays_json(g, &kind.actions),
        "overlays": plays_json(g, &kind.overlays),
        "transitions": transitions,
        "damage": damage,
        "mode_ik": mode.map_or_else(Vec::new, |m| ik_json(&m.ik)),
        "weapon_ik": class.map_or_else(Vec::new, |c| ik_json(&c.ik)),
    })
}

pub(super) fn graph(app: &mut App, p: &P) -> Reply {
    let (_, g) = open(app, p)?;
    let mut out = if p.has("set") {
        let set = set_param(p)?;
        let (path, kind) = g.set(&set).ok_or_else(|| {
            let near = g.sets().into_iter().filter(|(s, ..)| s.mode == set.mode);
            let near: Vec<String> = near.map(|(s, ..)| s.to_string()).collect();
            let there = if near.is_empty() {
                "no set of that mode".to_owned()
            } else {
                near.join(", ")
            };
            invalid(format!("set: the graph has no {set} (it has {there})"))
        })?;
        set_json(&g, &set, &path, kind)
    } else {
        let sets: Vec<Value> = g
            .sets()
            .into_iter()
            .map(|(set, path, kind)| {
                json!({
                    "set": set.to_string(),
                    "path": path,
                    "states": kind.actions.len(),
                    "overlays": kind.overlays.len(),
                    "transitions": kind.transitions.iter().map(|t| t.to.len()).sum::<usize>(),
                    "damage": kind.damage.len(),
                })
            })
            .collect();
        json!({
            "sets": sets,
            "clip_count": g.clips.len(),
            "graphs": tag_names(app, &g.parents),
            "sounds": tag_names(app, &g.sounds),
            "effects": tag_names(app, &g.effects),
            "suspension": driven_json(&g, &g.suspension),
            "driven": driven_json(&g, &g.driven),
            "problems": problems_json(&g.problems()),
            "unused": g.unused().into_iter().map(|i| g.clips[i].name.as_str()).collect::<Vec<_>>(),
        })
    };
    if p.bool("clips")? {
        let clips = g.clips.iter().enumerate();
        out["clips"] = clips
            .map(|(i, c)| json!({"index": i, "name": c.name, "type": c.kind.name(), "frames": c.frames}))
            .collect();
    }
    out["tag"] = json!(p.str("tag")?);
    Ok(out)
}

pub(super) fn find(app: &mut App, p: &P) -> Reply {
    let set = set_param(p)?;
    let (overlay, name) = match (p.opt_str("state")?, p.opt_str("overlay")?) {
        (Some(state), None) => (false, state),
        (None, Some(overlay)) => (true, overlay),
        _ => return Err(invalid("give one of state and overlay")),
    };
    let (_, g) = open(app, p)?;
    let found = g
        .find(&set, overlay, name)
        .map(|f| json!({"set": f.set.to_string(), "path": f.path, "clip": clip_json(&g, f.clip)}));
    let tried: Vec<String> = set.tried().iter().map(Set::to_string).collect();
    Ok(json!({"tag": p.str("tag")?, "found": found, "tried": tried}))
}

pub(super) fn clip(app: &mut App, p: &P) -> Reply {
    let pick: Pick = serde_json::from_value(p.get("clip").cloned().unwrap_or(Value::Null))
        .map_err(|_| invalid("clip: its name or its number"))?;
    let (_, g) = open(app, p)?;
    let i = pick.own(&g).map_err(|e| invalid(format!("clip: {e}")))?;
    let c = &g.clips[i];
    let events: Vec<Value> = c
        .events
        .iter()
        .map(|e| json!({"frame": e.frame, "list": e.what.list(), "index": e.index, "words": e.what.words()}))
        .collect();
    let uses: Vec<Value> = g
        .uses(i)
        .into_iter()
        .map(|u| json!({"path": u.path, "words": u.words}))
        .collect();
    Ok(json!({
        "tag": p.str("tag")?,
        "index": i,
        "name": c.name,
        "type": c.kind.name(),
        "frames": c.frames,
        "loop_from": c.loop_from,
        "weight": c.weight,
        "next": c.next,
        "first": c.first,
        "events": events,
        "uses": uses,
    }))
}

pub(super) fn edit(app: &mut App, p: &P) -> Reply {
    let edits = p.get("edits").cloned().unwrap_or(Value::Null);
    let edits: Vec<Edit> =
        serde_json::from_value(edits).map_err(|e| invalid(format!("edits: {e}")))?;
    let tag = anim_tag(app, p)?;
    let done = app
        .edit_anim_graph(tag, &edits)
        .map_err(|e| err(code::REFUSED, e))?;
    let after = app.anim_graph(tag).map_err(|e| err(code::FAILED, e))?;
    Ok(json!({"tag": p.str("tag")?, "done": done, "problems": problems_json(&after.problems())}))
}
