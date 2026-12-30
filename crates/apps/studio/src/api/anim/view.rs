//! What the Clip screen shows of an animation graph and what is done there:
//! `clip.view` and `clip.do` go through the same state as a press does
//! (`app::anim::bench`).

use std::collections::BTreeSet;

use anim_edit::Bone;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use tags::anim_keys::Kind;

use super::{MethodDef, P, Reply, anim_tag, def, err, failed, find_animation, summary_json};
use crate::App;
use crate::app::anim::bench::{Act, Hands, KeyAt, ClipPage};
use crate::app::anim::node_label;
use crate::app::anim::sheet::{Of, Row};
use crate::app::anim::view::Clip;

pub(super) const VIEW: MethodDef = def(
    m::CLIP_VIEW,
    "What the Clip screen shows, and what it is told to show: the clip by name or number (or a new one by doc), the frame, what plays, the bones and the keys picked, and what a drag in the picture does. page is the one in front: the clip, the graph of the ways between states, or the table of them. Holding names a weapon for the character's right hand, or null for none. Nothing in the clip changes. clip.do works on what is picked here",
    r#"{"tag?":"string (a jmad; default the one shown last)","page?":"clip|graph|table","clip?":"string|integer (its name or number)","doc?":"integer (instead of clip)","model?":"string (who wears it)","holding?":"string|null (a weapon tag, or none)","over?":"string|integer|null (what an overlay is seen over)","frame?":"number","play?":"boolean","speed?":"number (0.1 to 4)","repeat?":"boolean","range?":"[from,to]|null (frames)","bones?":"[string|integer]","keys?":"[{bone:string|integer,channel:rotation|translation|scale,frame:integer}]","open?":"boolean (the tracks answer with their curves' ends)","only?":"boolean (tracks for what is picked alone)","only_missing_overlays?":"boolean (filter the Also plays pane)","hands?":"{tool?:pick|turn|move|size,key_as_i_go?:boolean,hold?:boolean,mirror?:boolean,snap?:boolean,catch?:boolean,bones?:boolean}"}"#,
    r#"{"tag":"string","page":"clip|graph|table","clip":"{index,name,type,frames,codecs,aim_grid,error}|null","new":"boolean","doc":"integer|null","why":"string|null (it has no keys)","model":"string|null","holding":"string|null","over":"integer|null","frame":"number","frames":"integer","playing":"boolean","speed":"number","repeat":"boolean","range":"[from,to]|null","bones":"[string]","keys":"[{bone,channel,frame}]","hands":"object","tracks":"[{track:moments|sounds|moves|bone|channel,bone?,channel?,name,note,starts?:[{list,index,frame,to,name}],keys?:[integer],range?:[number,number],wrong?}]","said":"string|null","copied":"boolean","only_missing_overlays":"boolean"}"#,
    r#"{"tag":"jmad:invented\\stickman","clip":"combat:idle","frame":1,"bones":["body"]}"#,
);

pub(super) const DO: MethodDef = def(
    m::CLIP_DO,
    "Do what a press on the Clip screen does, to the clip clip.view shows: the bones and the keys picked there, at its frame. One step of Undo. `do` is key; put {bone,tool:turn|move|size,to:[number]} (degrees about X, Y and Z); reach {bone,to:[x,y,z]}; unkey; clear; thin; mirror; copy; paste {across?}; between {shape:step|linear|smooth}; shift {by}; length {frames}; fewer; edit {edit} (an edit of anim.clip.edit); moment {starts:{event:integer}|{sound:string}|{effect:string},frame?}; move_moment and remove_moment {list:frame|sound|effect,index}; repeats {from}; name {name}; playback {kind:base|overlay|replacement} before adding keys or layers; plays {doing?,holding?,weapon?,when?}; new {name,frames?}; duplicate {clip?,name?}; from {doc}; bring {file}",
    r#"{"do":"string","bone?":"string|integer","tool?":"turn|move|size","to?":"[number]","across?":"boolean","shape?":"step|linear|smooth","by?":"integer (frames)","frames?":"integer","edit?":"object","starts?":"{event:integer}|{sound:string}|{effect:string}","frame?":"integer","list?":"frame|sound|effect","index?":"integer","from?":"integer","name?":"string","kind?":"base|overlay|replacement","doing?":"string","holding?":"string","weapon?":"string","when?":"string","clip?":"integer","doc?":"integer","file?":"string"}"#,
    r#"{"did":"string","doc":"integer|null","revision":"integer|null","frames":"integer"}"#,
    r#"{"do":"key"}"#,
);

fn invalid(message: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, message)
}

/// `value` read as a `T`, or what is wrong with it.
fn read<T: DeserializeOwned>(name: &str, value: &Value) -> Result<T, agent_proto::RpcError> {
    serde_json::from_value(value.clone()).map_err(|e| invalid(if name.is_empty() { e.to_string() } else { format!("{name}: {e}") }))
}

fn flag(p: &P, name: &str) -> Result<Option<bool>, agent_proto::RpcError> {
    p.get(name).map(|v| read(name, v)).transpose()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Picked {
    bone: Bone,
    channel: String,
    frame: usize,
}

fn channel(name: &str) -> Result<Kind, agent_proto::RpcError> {
    Kind::ALL.into_iter().find(|k| k.name() == name).ok_or_else(|| invalid(format!("channel: {name:?} (rotation, translation or scale)")))
}

/// Make the graph the call is about the one shown: the one it names, the
/// one the clip it names is of, or the one in front.
fn follow(app: &mut App, p: &P) -> Result<(), agent_proto::RpcError> {
    let tag = match (p.get("tag"), p.opt_u64("doc")?) {
        (Some(_), _) => anim_tag(app, p)?,
        (None, Some(doc)) if app.clip_asked().is_none() => app.anim_doc_tag(doc).map_err(failed)?,
        _ => app.clip_asked().ok_or_else(|| invalid("tag: no animation graph is shown yet"))?,
    };
    app.anim_info(tag).map_err(failed)?;
    app.clip_follow(tag);
    Ok(())
}

pub(super) fn view(app: &mut App, p: &P) -> Reply {
    let page = p.opt_str("page")?;
    let page = page.map(|id| ClipPage::ALL.into_iter().find(|page| page.id() == id).ok_or_else(|| invalid(format!("page: clip, graph or table, not {id}")))).transpose()?;
    follow(app, p)?;
    let info = app.clip_info().ok_or_else(|| err(code::FAILED, "the graph did not read"))?;
    match (p.get("clip"), p.opt_u64("doc")?) {
        (Some(_), Some(_)) => return Err(invalid("doc and clip cannot be combined")),
        (Some(want), None) => {
            let index = find_animation(&info, want)?;
            app.clip_pick(Clip::Retail(index));
        }
        (None, Some(doc)) => {
            if Some(app.anim_doc_tag(doc).map_err(failed)?) != app.clip_graph() {
                return Err(invalid("doc: it is a clip of another graph"));
            }
            let clip = app.anim_doc_clip(doc).map_err(failed)?;
            app.clip_pick(clip.map_or(Clip::Draft(doc), Clip::Retail));
        }
        (None, None) => {}
    }
    if let Some(name) = p.opt_str("model")? {
        let names: Vec<&str> = info.users.iter().map(|u| u.name.as_str()).collect();
        let model = names.iter().position(|n| *n == name).ok_or_else(|| invalid(format!("model: {name:?} (it has: {})", names.join(", "))))?;
        app.clip_wearer(model);
    }
    if let Some(value) = p.0.get("holding") {
        let weapon = if value.is_null() {
            None
        } else {
            Some(crate::app::tag_api::lookup(app.shown_tags(), value).map_err(invalid)?)
        };
        app.clip_hold_weapon(weapon).map_err(|why| err(code::REFUSED, why))?;
    }
    match p.0.get("over") {
        None => {}
        Some(Value::Null) => app.anim.bench.base = None,
        Some(want) => app.anim.bench.base = Some(find_animation(&info, want)?),
    }
    let s = app.clip_showing().ok_or_else(|| err(code::REFUSED, "the graph has no clips"))?;
    pick(app, p, s.doc)?;
    let bench = &mut app.anim.bench;
    if let Some(frame) = p.opt_f32("frame")? {
        bench.head.scrub(frame, s.frames);
    }
    if let Some(range) = p.0.get("range") {
        bench.range = match read::<Option<[usize; 2]>>("range", range)? {
            Some([from, to]) if from.min(to) < s.frames && from != to => Some([from.min(to), from.max(to).min(s.frames - 1)]),
            Some(_) => return Err(invalid(format!("range: two frames of {}", s.frames))),
            None => None,
        };
    }
    if let Some(speed) = p.opt_f32("speed")? {
        if !(0.1..=4.0).contains(&speed) {
            return Err(invalid("speed: 0.1 to 4"));
        }
        bench.head.speed = speed;
    }
    if let Some(looping) = flag(p, "repeat")? {
        bench.head.looping = looping;
    }
    if let Some(play) = flag(p, "play")?
        && play != bench.head.playing
    {
        bench.head.toggle(s.frames);
    }
    if let Some(page) = page {
        bench.page = page;
    }
    if let Some(only) = flag(p, "only")? {
        bench.only = only;
    }
    if let Some(only) = flag(p, "only_missing_overlays")? {
        bench.only_missing_overlays = only;
    }
    if let Some(given) = p.get("hands") {
        // What is not given stays as it is.
        let mut hands = serde_json::to_value(bench.hands).map_err(|e| err(code::FAILED, e.to_string()))?;
        let given = given.as_object().ok_or_else(|| invalid("hands: an object"))?;
        for (name, value) in given {
            hands[name] = value.clone();
        }
        bench.hands = read::<Hands>("hands", &hands)?;
    }
    answer(app, flag(p, "open")?.unwrap_or(false))
}

fn pick(app: &mut App, p: &P, doc: Option<u64>) -> Result<(), agent_proto::RpcError> {
    let (bones, keys) = (p.get("bones"), p.get("keys"));
    if bones.is_none() && keys.is_none() {
        return Ok(());
    }
    let doc = app.anim_doc(doc.ok_or_else(|| err(code::REFUSED, "the clip has no bones to pick"))?).map_err(failed)?;
    let bones = bones.map(|v| read::<Vec<Bone>>("bones", v)).transpose()?;
    let bones = bones.map(|b| b.iter().map(|b| b.find(doc.nodes())).collect::<Result<Vec<_>, _>>()).transpose().map_err(invalid)?;
    let keys = keys.map(|v| read::<Vec<Picked>>("keys", v)).transpose()?;
    let keys = keys
        .map(|keys| {
            let one = |k: &Picked| {
                let at: KeyAt = (k.bone.find(doc.nodes()).map_err(invalid)?, channel(&k.channel)?, k.frame);
                doc.key(at.0, at.1, at.2).map(|_| at).ok_or_else(|| invalid(format!("keys: {} has no {} key at {}", node_label(doc.nodes(), at.0), k.channel, k.frame)))
            };
            keys.iter().map(one).collect::<Result<BTreeSet<_>, _>>()
        })
        .transpose()?;
    let bench = &mut app.anim.bench;
    if let Some(bones) = bones {
        bench.lead = bones.last().copied();
        bench.bones = bones.into_iter().collect();
    }
    if let Some(keys) = keys {
        bench.keys = keys;
    }
    Ok(())
}

fn row_json(row: &Row, name: impl Fn(usize) -> String) -> Value {
    let (track, bone, channel) = match row.of {
        Of::Moments => ("moments", None, None),
        Of::Sounds => ("sounds", None, None),
        Of::Moves => ("moves", None, None),
        Of::Bone(n) => ("bone", Some(n), None),
        Of::Channel(n, k) => ("channel", Some(n), Some(k)),
    };
    let mut out = json!({"track": track, "name": row.name, "note": row.note});
    if let Some(n) = bone {
        out["bone"] = json!(name(n));
        out["keys"] = json!(row.dots.iter().map(|d| d.1).collect::<BTreeSet<_>>());
    } else if row.of != Of::Moves {
        let bars = row.bars.iter().map(|b| json!({"list": b.list, "index": b.id & 0xffff, "frame": b.from, "to": b.to, "name": b.name}));
        out["starts"] = bars.collect();
    }
    if let Some(k) = channel {
        out["channel"] = json!(k.name());
    }
    if let Some(range) = row.range {
        out["range"] = json!(range);
    }
    if let Some(wrong) = &row.wrong {
        out["wrong"] = json!(wrong);
    }
    out
}

fn answer(app: &mut App, open: bool) -> Reply {
    let s = app.clip_showing().ok_or_else(|| err(code::REFUSED, "the graph has no clips"))?;
    let bones = if open { (0..app.clip_info().map_or(0, |i| i.nodes)).collect() } else { BTreeSet::new() };
    let rows = app.clip_rows(&s, &bones, None);
    let doc = s.doc.and_then(|d| app.anim_doc(d).ok());
    let name = |n: usize| doc.map_or_else(|| format!("node {n}"), |d| node_label(d.nodes(), n));
    let bench = &app.anim.bench;
    let keys = bench.keys.iter().map(|(n, k, f)| json!({"bone": name(*n), "channel": k.name(), "frame": f}));
    let mut clip = summary_json(&s.summary);
    if s.retail().is_none() {
        clip["index"] = Value::Null;
    }
    Ok(json!({
        "tag": app.shown_tags().tag(s.tag).map(|t| format!("jmad:{}", t.name)),
        "clip": clip,
        "new": s.retail().is_none(),
        "doc": s.doc,
        "why": s.why,
        "model": s.model,
        "holding": bench.weapon.and_then(|id| crate::app::edit_lines::tag_ref(app.shown_tags(), id)),
        "over": s.base,
        "frame": bench.head.frame,
        "frames": s.frames,
        "playing": bench.head.playing,
        "speed": bench.head.speed,
        "repeat": bench.head.looping,
        "range": bench.range,
        "bones": bench.bones.iter().map(|n| name(*n)).collect::<Vec<_>>(),
        "keys": keys.collect::<Vec<_>>(),
        "hands": bench.hands,
        "tracks": rows.iter().map(|r| row_json(r, name)).collect::<Vec<_>>(),
        "said": bench.said.as_ref().map(|s| match s { Ok(s) | Err(s) => s }),
        "copied": bench.has_copied(),
        "only_missing_overlays": bench.only_missing_overlays,
        "page": bench.page.id(),
    }))
}

pub(super) fn act(app: &mut App, p: &P) -> Reply {
    let act: Act = read("", p.0)?;
    let tag = app.clip_asked().ok_or_else(|| invalid("no animation graph is shown yet: clip.view shows one"))?;
    app.clip_follow(tag);
    let did = app.clip_act(&act).map_err(|e| err(code::REFUSED, e))?;
    // An edit of the graph gives it another key, and its clips again.
    app.clip_follow(tag);
    let s = app.clip_showing();
    // Save is about this clip before the page is next drawn.
    app.clip_hold(s.as_ref());
    let doc = s.as_ref().and_then(|s| s.doc);
    Ok(json!({
        "did": did,
        "doc": doc,
        "revision": doc.and_then(|d| app.anim_doc(d).ok()).map(anim_edit::AnimDoc::revision),
        "frames": s.map_or(0, |s| s.frames),
    }))
}
