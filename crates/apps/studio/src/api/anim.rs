//! Model poses and animation documents in the agent API. The Clip
//! screen and these methods share the Tags tool's animation state
//! (`app::anim`). See docs/apps/studio/agent-api/agent-api.md ("Model poses") and
//! docs/apps/studio/studio-redesign.md ("The animation editor").

use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::models::asked;
use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::anim::{AnimError, AnimInfo, AnimRead, HZ, PoseAnswer};
use crate::app::object_picture::{ASKED_PLAIN, Asked, Floor, Shot, Stood, told};
use tags::anim_keys::{Kind, Tolerance};

#[path = "anim/edit.rs"]
mod edit;
#[path = "anim/save.rs"]
mod save;
#[path = "anim/transfer.rs"]
mod transfer;
#[path = "anim/player.rs"]
mod player;
#[path = "anim/rig.rs"]
mod rig;
#[path = "anim/graph.rs"]
mod graph;
#[path = "anim/clip.rs"]
mod clip;
#[path = "anim/view.rs"]
mod view;
#[path = "anim/mouth.rs"]
mod mouth;

const LIST: MethodDef = def(
    m::ANIM_LIST,
    "A jmad tag of the map the Tags tool shows: every animation with its name, type (base, overlay or replacement), frame count, the codecs of its static and animated streams, whether it is an aim grid (codec 8, whose frames are aim cells, not time) and why any clip does not build; and the map's objects whose hlmt names the graph",
    r#"{"tag":"string"}"#,
    r#"{"tag":"string","nodes":"integer","animations":"[{index,name,type,frames,codecs:[string|null],aim_grid,error}]","users":"[{object,name}]"}"#,
    r#"{"tag":"jmad:invented\\stickman"}"#,
);
const POSE: MethodDef = def(
    m::ANIM_POSE,
    "Sample an animation from a jmad tag or an open document, compose it on the selected model, and draw it to a PNG outside Git. The nodes include local transforms, the driven channels and composed world matrices. An optional overlay uses the engine's scaled-add rule. When no model or renderer is available the transforms still answer",
    r#"{"tag?":"string (with animation)","animation?":"string|integer (its name or index)","doc?":"integer (instead of tag and animation)","frame?":"number (default 0)","base?":"string|integer (base animation for an overlay document)","overlay?":{"animation":"string|integer","weight":"number (0 to 1)"},"model?":"string (an object that uses the graph, by name or 0x... id; default its only one)","plain?":"boolean (default false: the game's renderer in the light of view.object_light; true: the quick preview)","seconds?":"number (default 0: the time on the clock of what moves in its materials; swing in the answer says how long that takes to come round)","size?":"[w,h] (default [640,480])","out?":"string"}"#,
    r#"{"animation":"{index,name,type,frames,codecs,aim_grid,error}","frame":"number","frames":"integer","model":"{object,name,triangles,untextured}|null","nodes":"[{index,name,parent,rotation,translation,scale,has:{rotation,translation,scale},world:[[f,f,f,f];4]|null}]","png":"string|null","width":"integer","height":"integer","covered":"integer","notes":"[string]","light":"string|null (the light it stands in)","brightness":"auto|number|null","brightness_used":"number|null (percent)","plain":"string|null (why it is the quick preview)","left_out":"[string]","seconds":"number|null (the time in it)","swing":"number|null (seconds what moves in it takes to come round, null when nothing does)"}"#,
    r#"{"tag":"jmad:invented\\stickman","animation":"combat:idle","frame":2,"out":"$OUT/pose.png"}"#,
);

const READ: MethodDef = def(
    m::ANIM_READ,
    "Read a jmad clip's keys and reduction measurements or inspect an open document's current keys. For a jmad clip, doc identifies the editable copy with the default tolerance when available. Aim grids have no document. For an open document, keys include interpolation and tangent data",
    r#"{"tag?":"string (with animation)","animation?":"string|integer (its name or index)","doc?":"integer (instead of tag and animation)","tolerance?":{"rotation_degrees?":"number (default 0.1)","translation?":"number (default 0.001)","scale?":"number (default 0.001)"},"keys?":"boolean (default true; false lists key counts only)"}"#,
    r#"{"doc":"integer|null","tag?":"string (jmad clip)","animation?":"{index,name,type,frames,codecs,aim_grid,error} (jmad clip)","name?":"string (document)","status?":"{state:source|edited|new|saved|edited_since_save,source_clip,edited,in_package,saved:{package,source,revision}|null} (document)","revision?":"integer (document)","layers?":"integer (document; anim.clip.layers lists them, and the keys here are those under them)","frame_rate":"number (30)","frames":"integer","duration":"number (seconds)","tolerance?":"{rotation_degrees,translation,scale} (jmad clip)","nodes":"[{index,name,parent,channels:[{kind,moves,key_count,keys?:[{frame,value:[number],interp?,tangent?}]}]}]","reduction?":"{channels,dense_values,keys,max_error:{rotation_degrees,translation,scale}} (jmad clip)","events?":"{frame,sound,effect,decoded} (jmad clip)","notes?":"[string] (jmad clip)"}"#,
    r#"{"tag":"jmad:invented\\stickman","animation":"combat:idle"}"#,
);
const FACE: MethodDef = def(
    m::SOUND_FACE,
    "The face preview: an object (a biped) posed with its graph's talk overlay at the weight a sound's mouth curve gives at one instant, drawn to a PNG outside Git. The weight is the byte of the 30 Hz tick `at_ms` falls in over 255 (0 past the curve's end), from `tag`'s permutation, or `weight` given directly. The overlay is found as the game finds it, mode combat, class any, type any, each exact then any; `overlay` names another of the graph's animations instead. Its frame 0 blends over the idle action's frame 0, else the rest pose. Without `on` only the weight answers",
    r#"{"tag?":"string (a snd!)","range?":"integer","permutation?":"integer","at_ms?":"integer (default: the playhead while that permutation plays, else 0)","weight?":"number (0 to 1, instead of tag)","on?":"string (the object to pose, a tag)","overlay?":"string|integer (an animation of its graph, instead of talk)","plain?":"boolean (as anim.pose)","seconds?":"number (as anim.pose)","size?":"[w,h] (default [640,480])","out?":"string"}"#,
    r#"{"weight":"number","at_ms":"integer|null","tick":"integer|null","ticks":"integer|null","byte":"integer|null","voiced":"boolean","talk?":"string","base?":"string|null","animation?":"{index,name,type,frames,codecs,aim_grid,error}","model?":"{object,name,triangles,untextured}|null","nodes?":"[...] (as anim.pose)","png?":"string|null","width?":"integer","height?":"integer","covered?":"integer","notes?":"[string]","light?":"string|null","plain?":"string|null","left_out?":"[string]","seconds?":"number|null","swing?":"number|null"}"#,
    r#"{"on":"bipd:invented\\stickman","weight":1,"overlay":"combat:arm_over","out":"$OUT/face.png"}"#,
);

fn failed(e: AnimError) -> agent_proto::RpcError {
    match e {
        AnimError::Refused(m) => err(code::REFUSED, m),
        AnimError::Failed(m) => err(code::FAILED, m),
    }
}

/// The `tag` param as an animation graph of the document the Tags tool
/// shows.
fn anim_tag(app: &mut App, p: &P) -> Result<map::TagId, agent_proto::RpcError> {
    super::tag_fields::resolve(app, p)
}

/// The `animation` param (`want`) as an index into `info`'s list: a name
/// or the index itself.
fn find_animation(info: &AnimInfo, want: &Value) -> Result<usize, agent_proto::RpcError> {
    let animations = &info.animations;
    let found = match want {
        Value::String(s) => animations.iter().position(|a| &a.name == s),
        Value::Number(n) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|&i| i < animations.len()),
        _ => None,
    };
    match found {
        Some(i) => Ok(i),
        None => {
            let names: Vec<&str> = animations.iter().map(|a| a.name.as_str()).collect();
            Err(err(
                code::INVALID_PARAMS,
                format!(
                    "animation: there is no {want} (it has: {})",
                    if names.is_empty() {
                        "no animations".to_owned()
                    } else {
                        names.join(", ")
                    }
                ),
            ))
        }
    }
}

fn summary_json(a: &crate::app::anim::AnimSummary) -> Value {
    json!({
        "index": a.index,
        "name": a.name,
        "type": a.kind,
        "frames": a.frames,
        "codecs": a.codecs.map(|c| c.map(|x| x.name())),
        "aim_grid": a.aim_grid,
        "error": a.error,
    })
}

fn user_json(u: &crate::app::anim::ModelUser) -> Value {
    json!({
        "object": format!("{:#010x}", u.object.0),
        "name": u.name,
    })
}

fn answer_json(answer: &PoseAnswer, picture: (&Value, u32, u32, usize)) -> Value {
    let (png, width, height, covered) = picture;
    let model = answer.model.as_ref().map(|m| {
        json!({
            "object": format!("{:#010x}", m.object.0),
            "name": m.name,
            "triangles": m.piece.triangles(),
            "untextured": m.piece.untextured.len(),
        })
    });
    let nodes: Vec<Value> = answer
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            json!({
                "index": i,
                "name": n.name,
                "parent": n.parent,
                "rotation": n.rotation,
                "translation": n.translation,
                "scale": n.scale,
                "has": {
                    "rotation": n.has[0],
                    "translation": n.has[1],
                    "scale": n.has[2],
                },
                // Column-major T·R·S: the outer array is the columns.
                "world": n.world.map(|w| {
                    [w[0].to_vec(), w[1].to_vec(), w[2].to_vec(), w[3].to_vec()]
                }),
            })
        })
        .collect();
    json!({
        "animation": summary_json(&answer.animation),
        "frame": answer.frame,
        "frames": answer.animation.frames,
        "model": model,
        "nodes": nodes,
        "png": png,
        "width": width,
        "height": height,
        "covered": covered,
        "notes": answer.notes,
    })
}

/// The `tolerance` param: degrees of rotation, units of translation and
/// of scale, each defaulting to [`Tolerance::DEFAULT`].
fn tolerance(p: &P) -> Result<Tolerance, agent_proto::RpcError> {
    let Some(v) = p.get("tolerance") else {
        return Ok(Tolerance::DEFAULT);
    };
    let o = v.as_object().ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            format!("tolerance: an object, not {v}"),
        )
    })?;
    let mut t = Tolerance::DEFAULT;
    for (k, v) in o {
        let n = v
            .as_f64()
            .filter(|f| f.is_finite() && *f >= 0.0)
            .ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!("tolerance.{k}: a number of 0 or more, not {v}"),
                )
            })? as f32;
        match k.as_str() {
            "rotation_degrees" => t.rotation = n.to_radians(),
            "translation" => t.translation = n,
            "scale" => t.scale = n,
            _ => {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("tolerance.{k}: rotation_degrees, translation or scale"),
                ));
            }
        }
    }
    Ok(t)
}

fn kind_value(kind: Kind, value: [f32; 4]) -> Value {
    json!(value[..kind.width()].to_vec())
}

fn read_json(tag: &str, r: &AnimRead, doc: Option<u64>, with_keys: bool) -> Value {
    let degrees = |radians: f32| radians.to_degrees();
    let nodes: Vec<Value> = r
        .nodes
        .iter()
        .map(|n| {
            let channels: Vec<Value> = n
                .channels
                .iter()
                .map(|c| {
                    let mut o = json!({
                        "kind": c.kind.name(),
                        "moves": c.moves,
                        "key_count": c.keys.len(),
                    });
                    if with_keys {
                        o["keys"] = c
                            .keys
                            .iter()
                            .map(|k| json!({"frame": k.frame, "value": kind_value(c.kind, k.value)}))
                            .collect();
                    }
                    o
                })
                .collect();
            json!({
                "index": n.index,
                "name": n.name,
                "parent": n.parent,
                "channels": channels,
            })
        })
        .collect();
    json!({
        "tag": tag,
        "doc": doc,
        "animation": summary_json(&r.animation),
        "frame_rate": HZ,
        "frames": r.frames,
        "duration": r.frames as f32 / HZ,
        "tolerance": {
            "rotation_degrees": degrees(r.keys.tolerance.rotation),
            "translation": r.keys.tolerance.translation,
            "scale": r.keys.tolerance.scale,
        },
        "nodes": nodes,
        "reduction": {
            "channels": r.keys.channels.len(),
            "dense_values": r.dense_values,
            "keys": r.keys.key_count(),
            "max_error": {
                "rotation_degrees": degrees(r.max_error[0]),
                "translation": r.max_error[1],
                "scale": r.max_error[2],
            },
        },
        "events": {
            "frame": r.events[0],
            "sound": r.events[1],
            "effect": r.events[2],
            "decoded": false,
        },
        "notes": r.notes,
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let with_keys = if p.has("keys") { p.bool("keys")? } else { true };
    if let Some(doc) = p.opt_u64("doc")? {
        edit::doc_only(p, &["tag", "animation", "tolerance"])?;
        return edit::read(app, doc, with_keys);
    }

    let tag = p.str("tag")?;
    let id = anim_tag(app, p)?;
    let info = app.anim_info(id).map_err(failed)?;
    let animation = find_animation(&info, p.get("animation").unwrap_or(&Value::Null))?;
    let tol = tolerance(p)?;
    let mut answer = app.anim_read(id, animation, tol).map_err(failed)?;
    let doc = if answer.animation.aim_grid {
        None
    } else {
        match app.anim_open_read(id, &answer) {
            Ok(doc) => Some(doc),
            Err(error) => {
                answer.notes.push(format!("Cannot open for editing: {error}"));
                None
            }
        }
    };
    Ok(read_json(tag, &answer, doc, with_keys))
}

fn resolve_overlay(info: &AnimInfo, p: &P) -> Result<Option<(usize, f32)>, agent_proto::RpcError> {
    let Some(value) = p.get("overlay") else {
        return Ok(None);
    };
    let bad = || err(code::INVALID_PARAMS, "overlay: expected {animation, weight (0 to 1)}");
    let object = value.as_object().ok_or_else(bad)?;
    let want = object.get("animation").ok_or_else(bad)?;
    let weight = object
        .get("weight")
        .and_then(Value::as_f64)
        .filter(|f| (0.0..=1.0).contains(f))
        .ok_or_else(|| err(code::INVALID_PARAMS, "overlay.weight: expected a number from 0 to 1"))?
        as f32;
    Ok(Some((find_animation(info, want)?, weight)))
}

/// The provider: a GPU for the renders, held between calls.
#[derive(Default)]
pub struct Anim {
    gpu: Option<Result<Gpu, String>>,
}

impl Provider for Anim {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            LIST,
            POSE,
            READ,
            edit::NEW,
            edit::DUPLICATE,
            edit::KEY,
            edit::CHECK,
            rig::NODES,
            rig::KEY_POSE,
            rig::KEYS,
            graph::GRAPH,
            graph::FIND,
            graph::CLIP,
            graph::EDIT,
            clip::EDIT,
            clip::LAYERS,
            view::VIEW,
            view::DO,
            mouth::SHAPES,
            mouth::AUTO,
            mouth::KEYS,
            mouth::CLIP,
            save::SAVE,
            transfer::RETARGET,
            transfer::IMPORT,
            FACE,
            player::SETUP_READ,
            player::SETUP_SET,
            player::PLAY,
            player::SAMPLE,
            player::PORT,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::ANIM_LIST => self.list(app, &p),
            m::ANIM_READ => read(app, &p),
            m::ANIM_POSE => self.pose(app, &p),
            m::ANIM_NEW => edit::new(app, &p),
            m::ANIM_DUPLICATE => edit::duplicate(app, &p),
            m::ANIM_KEY => edit::key(app, &p),
            m::ANIM_CHECK => edit::check(app, &p),
            m::ANIM_NODES => rig::nodes(app, &p),
            m::ANIM_KEY_POSE => rig::key_pose(app, &p),
            m::ANIM_KEYS => rig::keys(app, &p),
            m::ANIM_GRAPH => graph::graph(app, &p),
            m::ANIM_GRAPH_FIND => graph::find(app, &p),
            m::ANIM_GRAPH_CLIP => graph::clip(app, &p),
            m::ANIM_GRAPH_EDIT => graph::edit(app, &p),
            m::ANIM_CLIP_EDIT => clip::edit(app, &p),
            m::ANIM_CLIP_LAYERS => clip::layers(app, &p),
            m::CLIP_VIEW => view::view(app, &p),
            m::CLIP_DO => view::act(app, &p),
            m::ANIM_MOUTH_SHAPES => mouth::shapes(app, &p),
            m::ANIM_MOUTH_AUTO => mouth::auto(app, &p),
            m::ANIM_MOUTH_KEYS => mouth::keys(app, &p),
            m::ANIM_MOUTH_CLIP => mouth::clip(app, &p),
            m::ANIM_SAVE => save::save(app, &p),
            m::ANIM_RETARGET => transfer::retarget(app, &p),
            m::ANIM_IMPORT => transfer::import(app, &p),
            m::SOUND_FACE => self.face(app, &p),
            m::MODEL_SETUP_READ => player::setup_read(app, &p),
            m::MODEL_SETUP_SET => player::setup_set(app, params),
            m::ANIM_PLAY => player::play(app, params),
            m::ANIM_SAMPLE => self.sample(app, params),
            m::ANIM_PORT => self.port(app, params),
            _ => return None,
        })
    }
}

impl Anim {
    fn list(&mut self, app: &mut App, p: &P) -> Reply {
        let id = anim_tag(app, p)?;
        let info = app.anim_info(id).map_err(failed)?;
        Ok(json!({
            "tag": p.str("tag")?,
            "nodes": info.nodes,
            "animations": info.animations.iter().map(summary_json).collect::<Vec<_>>(),
            "users": info.users.iter().map(user_json).collect::<Vec<_>>(),
        }))
    }

    fn pose(&mut self, app: &mut App, p: &P) -> Reply {
        let frame = p.opt_f32("frame")?.unwrap_or(0.0);
        let model = p.opt_str("model")?;
        let mut answer = if let Some(doc) = p.opt_u64("doc")? {
            edit::doc_only(p, &["tag", "animation"])?;
            if let Some(base) = p.get("base") {
                if p.has("overlay") {
                    return Err(err(code::INVALID_PARAMS, "base and overlay cannot be combined"));
                }
                let tag = app.anim_doc_tag(doc).map_err(failed)?;
                let info = app.anim_info(tag).map_err(failed)?;
                let base = find_animation(&info, base)?;
                app.anim_doc_pose_over(doc, frame, base, model).map_err(failed)?
            } else {
                let overlay = if p.has("overlay") {
                    let tag = app.anim_doc_tag(doc).map_err(failed)?;
                    resolve_overlay(&app.anim_info(tag).map_err(failed)?, p)?
                } else {
                    None
                };
                app.anim_doc_pose(doc, frame, overlay, model).map_err(failed)?
            }
        } else {
            if p.has("base") {
                return Err(err(code::INVALID_PARAMS, "base requires an overlay document"));
            }
            let id = anim_tag(app, p)?;
            let info = app.anim_info(id).map_err(failed)?;
            let animation = find_animation(&info, p.get("animation").unwrap_or(&Value::Null))?;
            let overlay = resolve_overlay(&info, p)?;
            app.anim_pose(id, animation, frame, overlay, model)
                .map_err(failed)?
        };
        let asked = asked(p)?;
        let out = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => {
                let stem = p
                    .opt_str("tag")?
                    .and_then(|tag| tag.rsplit(['\\', '/']).next())
                    .unwrap_or("document");
                let name = answer.animation.name.replace(['\\', '/'], "_");
                studio_proto::output_dir()
                    .join("anim")
                    .join(format!("{stem}_{name}_{}.png", answer.frame))
            }
        };
        // Everything but the picture answers on any machine; the picture
        // says why it is not there.
        let mut notes = answer.notes.clone();
        let mut said = told(None);
        let picture = match &answer.model {
            Some(m) => match self.picture(app, m, &out, asked) {
                Ok((width, height, covered, told)) => {
                    said = told;
                    (json!(out.display().to_string()), width, height, covered)
                }
                Err(e) => {
                    notes.push(e);
                    (Value::Null, 0, 0, 0)
                }
            },
            None => (Value::Null, 0, 0, 0),
        };
        answer.notes = notes;
        let (png, w, h, covered) = picture;
        let mut out = answer_json(&answer, (&png, w, h, covered));
        for (name, value) in said {
            out[name] = value;
        }
        Ok(out)
    }

    /// `sound.face`: the weight from a sound's curve (or given), and the
    /// object posed at it.
    fn face(&mut self, app: &mut App, p: &P) -> Reply {
        let sound_failed = |e: crate::app::audition::SoundError| match e {
            crate::app::audition::SoundError::Refused(m) => err(code::REFUSED, m),
            crate::app::audition::SoundError::Failed(m) => err(code::FAILED, m),
        };
        let (weight, at, info) = match (p.has("tag"), p.opt_f32("weight")?) {
            (true, Some(_)) => {
                return Err(err(code::INVALID_PARAMS, "tag and weight cannot be combined"));
            }
            (false, None) => {
                return Err(err(code::INVALID_PARAMS, "tag (a sound) or weight is needed"));
            }
            (false, Some(w)) => {
                if !(0.0..=1.0).contains(&w) {
                    return Err(err(code::INVALID_PARAMS, "weight: a number from 0 to 1"));
                }
                (w, None, None)
            }
            (true, None) => {
                let id = super::tag_fields::resolve(app, p)?;
                let range = p.opt_usize("range")?.unwrap_or(0);
                let permutation = p.opt_usize("permutation")?.unwrap_or(0);
                let at = match p.opt_u64("at_ms")? {
                    Some(ms) => ms,
                    None => {
                        let s = app.sound_state();
                        let here = s.playing
                            && s.tag == Some(id)
                            && (s.range, s.permutation) == (range, permutation);
                        if here { s.position_ms } else { 0 }
                    }
                };
                let w = app
                    .face_weight(id, range, permutation, at)
                    .map_err(sound_failed)?;
                (w.map_or(0.0, |w| w.weight), Some(at), w)
            }
        };
        let mut out = json!({
            "weight": weight,
            "at_ms": at,
            "tick": info.map(|w| w.tick),
            "ticks": info.map(|w| w.ticks),
            "byte": info.and_then(|w| w.byte),
            "voiced": at.is_none() || info.is_some(),
        });
        let Some(on) = p.get("on").cloned() else {
            return Ok(out);
        };
        let object = super::tag_fields::resolve(app, &P(&json!({ "tag": on })))?;
        let overlay = match p.get("overlay") {
            Some(want) => {
                let graph = app.face_graph(object).map_err(failed)?;
                let info = app.anim_info(graph).map_err(failed)?;
                Some(find_animation(&info, want)?)
            }
            None => None,
        };
        let face = app.face_pose(object, weight, overlay).map_err(failed)?;
        let asked = asked(p)?;
        let png = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => {
                let stem = on.as_str().and_then(|t| t.rsplit(['\\', '/']).next()).unwrap_or("face");
                studio_proto::output_dir()
                    .join("face")
                    .join(format!("{stem}_{:.3}.png", face.weight))
            }
        };
        let mut answer = face.pose;
        let mut said = told(None);
        let picture = match &answer.model {
            Some(m) => match self.picture(app, m, &png, asked) {
                Ok((w, h, covered, told)) => {
                    said = told;
                    (json!(png.display().to_string()), w, h, covered)
                }
                Err(e) => {
                    answer.notes.push(e);
                    (Value::Null, 0, 0, 0)
                }
            },
            None => (Value::Null, 0, 0, 0),
        };
        let (png, w, h, covered) = picture;
        let posed = answer_json(&answer, (&png, w, h, covered));
        if let (Value::Object(o), Value::Object(posed)) = (&mut out, posed) {
            o.extend(posed);
            o.insert("talk".into(), json!(face.talk));
            o.insert("base".into(), json!(face.base));
        }
        for (name, value) in said {
            out[name] = value;
        }
        Ok(out)
    }

    /// The posed model drawn to `out` as `asked`, by the game's renderer
    /// unless it is to be plain: the picture's size, how many pixels it covers
    /// and what the answer says of it; an error names why there is none.
    fn picture(
        &mut self,
        app: &mut App,
        model: &crate::app::anim::PoseModel,
        out: &std::path::Path,
        Asked { size, plain, seconds }: Asked,
    ) -> Result<(u32, u32, usize, [(&'static str, Value); 7]), String> {
        let gpu = self
            .gpu
            .get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}")));
        let gpu = match gpu {
            Ok(g) => g,
            Err(e) => return Err(format!("no renderer here: {e}")),
        };
        super::docs::outside_git(out).map_err(|e| e.to_string())?;
        let lit = app.lit();
        let (rgba, width, height) = crate::app::anim::draw(&gpu.device, &gpu.queue, model, size, lit)?;
        let still = if plain {
            Err(ASKED_PLAIN.to_owned())
        } else {
            let stood = Stood { nodes: Some(model.nodes.clone()), ..Stood::of(&model.piece) };
            let background = crate::app::anim::BACKGROUND;
            // His floor is where his feet are at rest, so that he can leave it.
            let size = [width, height];
            let shot = Shot { camera: model.camera, size, seconds: Some(seconds), flat: !lit, background, floor: Floor::Under, backdrop: None };
            app.object_still(None, &[stood], &shot)
        };
        if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let picture = still.as_ref().map_or(&rgba, |still| &still.rgba);
        crate::headless::write_png(out, picture, width, height)
            .map_err(|e| format!("{}: {e:#}", out.display()))?;
        // Counted on the plain one, which has no floor.
        let covered =
            scenario_edit::native_view::preview::covered(&rgba, crate::app::anim::BACKGROUND);
        Ok((width, height, covered, told(Some(&still))))
    }
}

#[cfg(test)]
#[path = "anim/tests.rs"]
pub(crate) mod tests;
#[cfg(test)]
#[path = "anim/read_tests.rs"]
pub(super) mod read_tests;

#[cfg(test)]
#[path = "anim/graph_tests.rs"]
mod graph_tests;
#[cfg(test)]
#[path = "anim/clip_tests.rs"]
mod clip_tests;
#[cfg(test)]
#[path = "anim/mouth_tests.rs"]
pub(super) mod mouth_tests;
#[cfg(test)]
#[path = "anim/transfer_tests.rs"]
pub(crate) mod transfer_tests;
#[cfg(test)]
#[path = "anim/face_tests.rs"]
mod face_tests;
#[cfg(test)]
#[path = "anim/player_tests.rs"]
mod player_tests;
#[cfg(test)]
#[path = "anim/bumps_tests.rs"]
mod bumps_tests;
#[cfg(test)]
#[path = "anim/start_tests.rs"]
mod start_tests;
#[cfg(test)]
#[path = "anim/wrap_tests.rs"]
mod wrap_tests;
#[cfg(test)]
#[path = "anim/bench_tests.rs"]
mod bench_tests;
#[cfg(test)]
#[path = "anim/own_health_tests.rs"]
mod own_health_tests;
