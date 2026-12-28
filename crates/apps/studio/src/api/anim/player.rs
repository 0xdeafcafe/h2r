//! The Model tab in the agent API (docs/apps/studio/model-tab.md): a
//! model's variants and region picks (`model.setup.*`), its animations
//! played on it (`anim.play`, `anim.sample`) and clips ported from
//! another graph (`anim.port`). The window and these methods share one
//! state (`app::model_view`), so what one sets the other shows.

use std::path::PathBuf;

use agent_proto::RpcError;
use anim_edit::NodeMapping;
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{Anim, MethodDef, P, Reply, def, err, failed};
use crate::App;
use crate::app::anim::Transport;
use crate::app::anim::player::Entry;
use crate::app::anim::port::PortRequest;
use crate::app::model_view::{self, Garment, Preset, SetupEdit, Shading, ViewState};
use crate::app::object_picture::{ASKED_PLAIN, told};

const SETUP_RESULT: &str = r#"{"tag":"string","hlmt":"string|null","mode":"string","graph":"string|null","variant":"integer|null (shown)","default_variant":"integer|null","variants":"[{index,name,regions:[{region,permutations:[{name,probability,hidden}]}],objects:[{marker,object}]}]","regions":"[{name,permutations:[string],picked:string|null,visible,variant:string|null,overridden}]","nodes":"integer"}"#;

pub(super) const SETUP_READ: MethodDef = def(
    m::MODEL_SETUP_READ,
    "The Model tab's setup of an hlmt, render model, biped, vehicle or weapon: the hlmt's variants (unsaved edits included), the variant shown, and each region of the render model with its permutations and the one drawn (the user's pick, else the variant's likeliest choice including an explicit hide, else the first permutation)",
    r#"{"tag":"string (hlmt, mode, bipd, vehi or weap)"}"#,
    SETUP_RESULT,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

pub(super) const SETUP_SET: MethodDef = def(
    m::MODEL_SETUP_SET,
    "One change to the Model tab's setup. variant, pick, show and reset change what is drawn; save, new, copy, keep, wear, dress, fit, usual, chance, delete and rename write the hlmt's variants block through the Tags tool as one undo step (save writes the regions picked over the variant: the pick is drawn every time, and the region's other choices and their damage states stay at no chance; copy keeps every choice, chance, damage state and child object, or is refused with nothing changed; keep copies the variant shown and writes what the picture shows into the copy, picks and damage; wear makes one permutation what a variant always draws for a region; dress does that for several regions and variants at once; fit puts an object on a point of a variant, or takes it off; usual makes a variant the one the object starts as; chance weights one permutation among a region's choices, null being the choice that draws nothing). A browsed map and a render model alone are refused for writes",
    r#"{"tag":"string","variant?":"integer|null (show it; null: the default)","pick?":"{region: string, permutation: string|null (null hides it)}","show?":"{region: string, visible: boolean}","reset?":"boolean (drop the picks)","save?":"integer (variant to write the picks into)","new?":"string (a variant of this name that draws the picture as it is)","copy?":"{index: integer, name: string}","keep?":"string (the new variant's name)","wear?":"{index: integer, region: string, permutation: string|null}","dress?":"[{index: integer, region: string, permutation: string|null}]","fit?":"{index: integer, marker: string, object: string|null (group:name; null takes it off)}","usual?":"integer","chance?":"{index: integer, region: string, permutation: string|null, probability: number (0 to 1)}","delete?":"integer","rename?":"{index: integer, name: string}"}"#,
    r#"{"said":"string","setup":"{...} (as model.setup.read)"}"#,
    r#"{"tag":"bipd:invented\\stickman","pick":{"region":"one","permutation":"base"}}"#,
);

pub(super) const PLAY: MethodDef = def(
    m::ANIM_PLAY,
    "The Model tab's animation player: choose the animation (from the model's graph and the graphs it inherits, nearest first, then session documents), the frame, play or pause, loop, speed, root motion and an overlay at a weight. Unset params keep their value. The window moves the head while playing; anim.sample draws any frame. With list, the animations, filtered by a substring",
    r#"{"tag":"string (hlmt, mode, bipd, vehi or weap)","animation?":"string|null (a name of the list; null: the rest pose)","frame?":"number","playing?":"boolean","looping?":"boolean","speed?":"number (0.25, 0.5, 1, 2 or 4)","root_motion?":"boolean","overlay?":"{animation: string, weight: number}|null","list?":"boolean (default false)","filter?":"string (with list)"}"#,
    r#"{"tag":"string","animation":"{name,graph,kind,frames,inherited}|null","frame":"number","frames":"integer","playing":"boolean","looping":"boolean","speed":"number","root_motion":"boolean","overlay":"{animation,weight}|null","count":"integer","animations?":"[{name,graph,kind,frames,inherited,mode,class,label}]","notes":"[string]"}"#,
    r#"{"tag":"bipd:invented\\stickman","animation":"combat:idle","frame":1,"list":true}"#,
);

pub(super) const SAMPLE: MethodDef = def(
    m::ANIM_SAMPLE,
    "Draw the Model tab's picture to a PNG outside Git: the model with its picks, posed at a frame of the animation playing (or the one named), seen from a camera preset, textured (the game's renderer in the light of view.object_light, else the quick preview with `plain` saying why, else shaded with a note), shaded or wireframe, with bones and markers drawn over. What the variant carries (a turret, a pack) is drawn where it is fitted unless `fitted` is false. The params apply to this picture only",
    r#"{"tag":"string","animation?":"string|null (default: anim.play's)","frame?":"number (default: the head's)","overlay?":"{animation: string, weight: number}|null","variant?":"integer","picks?":"{region: permutation|null}","shading?":"string (textured, shaded or wireframe)","bones?":"boolean","markers?":"boolean","fitted?":"boolean (default true)","camera?":"string (three_quarter, front, back, left, right or top)","root_motion?":"boolean","plain?":"boolean (textured: true draws the quick preview)","seconds?":"number (as anim.pose)","size?":"[w,h] (default [640,480])","out?":"string"}"#,
    r#"{"tag":"string","animation":"{name,graph,kind,frames,inherited}|null","frame":"number","frames":"integer","shading":"string","picks":"[{region,permutation}]","triangles":"integer","fitted":"[{marker,triangles}]","png":"string","width":"integer","height":"integer","covered":"integer","notes":"[string]","light":"string|null","brightness":"auto|number|null","brightness_used":"number|null (percent)","plain":"string|null","left_out":"[string]","seconds":"number|null (the time in it)","swing":"number|null (seconds what moves in it takes to come round, null when nothing does)"}"#,
    r#"{"tag":"bipd:invented\\stickman","animation":"combat:idle","frame":2,"shading":"shaded","bones":true,"out":"$OUT/sample.png"}"#,
);

pub(super) const PORT: MethodDef = def(
    m::ANIM_PORT,
    "Port animations from one graph to another: nodes map by name (case-insensitive) with map's pairs first, each clip is retargeted for the rest poses (rotation deltas, bone lengths) and opened as a document on the target, then, with save, written into a package as animation items (a clip of the same name replaces the target's; a new one is placed by its name's mode:class:type:action). labels renames clips on the way. preview answers the node table only. A clip made is drawn on the target's model at frame",
    r#"{"from":"string (a jmad, or a model whose graph is used)","to":"string (likewise)","animations":"[string] (source clip names)","map?":"[{source: integer, target: integer|null}]","labels?":"[{from: string, to: string}]","from_model?":"string","to_model?":"string","preview?":"boolean (default false)","save?":"boolean (default false: documents only)","package?":"string (with save; default the working package, else Unsorted `scratch`)","frame?":"number (default 0)","plain?":"boolean (true draws the quick preview)","seconds?":"number (as anim.pose)","size?":"[w,h]","out?":"string"}"#,
    r#"{"from":"string","to":"string","package?":"string|null (with save: where the clips were saved, Unsorted `scratch` when none was chosen)","nodes":"[{source,source_name,target,target_name}]","unmatched_source":"[integer]","unmatched_target":"[integer]","clips":"[{source,name,doc,replaces,saved,item}]","png":"string|null","width":"integer","height":"integer","covered":"integer","notes":"[string]","light":"string|null","brightness":"auto|number|null","brightness_used":"number|null (percent)","plain":"string|null","left_out":"[string]","seconds":"number|null (the time in it)","swing":"number|null (seconds what moves in it takes to come round, null when nothing does)"}"#,
    r#"{"from":"jmad:invented\\stickman","to":"jmad:invented\\stickman","animations":["combat:idle"],"labels":[{"from":"combat:idle","to":"combat:idle_ported"}],"out":"$OUT/port.png"}"#,
);

fn refused(e: String) -> RpcError {
    err(code::REFUSED, e)
}

fn tag_of(app: &mut App, p: &P) -> Result<TagId, RpcError> {
    super::anim_tag(app, p)
}

fn tag_named(app: &mut App, name: &str) -> Result<TagId, RpcError> {
    super::anim_tag(app, &P(&json!({ "tag": name })))
}

fn entry_json(e: &Entry) -> Value {
    json!({
        "name": e.name,
        "graph": e.graph_name,
        "kind": e.kind,
        "frames": e.frames,
        "inherited": e.inherited,
    })
}

fn read_setup(app: &mut App, tag: TagId) -> Reply {
    let setup = app.model_setup(tag).map_err(refused)?;
    Ok(model_view::setup_json(app, &setup))
}

pub(super) fn setup_read(app: &mut App, p: &P) -> Reply {
    let tag = tag_of(app, p)?;
    read_setup(app, tag)
}

/// The one change `params` asks of the setup.
fn setup_edit(params: &Value, p: &P) -> Result<SetupEdit, RpcError> {
    let named = ["variant", "pick", "show", "reset", "save", "new", "copy", "keep", "wear", "dress", "fit", "usual", "chance", "delete", "rename"];
    let given: Vec<&str> = named
        .iter()
        .copied()
        .filter(|k| params.get(*k).is_some())
        .collect();
    let [key] = given.as_slice() else {
        return Err(err(
            code::INVALID_PARAMS,
            format!("give one of {}: {}", named.join(", "), if given.is_empty() { "none given".to_owned() } else { given.join(" and ") }),
        ));
    };
    let bad = |why: &str| err(code::INVALID_PARAMS, format!("{key}: {why}"));
    let field = |k: &str| params.get(*key).and_then(|v| v.get(k));
    let index = |why: &str| {
        field("index")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .ok_or_else(|| bad(why))
    };
    Ok(match *key {
        "variant" => SetupEdit::Select(p.opt_usize("variant")?),
        "pick" => SetupEdit::Pick {
            region: field("region").and_then(Value::as_str).ok_or_else(|| bad("expected {region, permutation}"))?.to_owned(),
            permutation: match field("permutation") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => return Err(bad("permutation: a name or null")),
            },
        },
        "show" => SetupEdit::Show {
            region: field("region").and_then(Value::as_str).ok_or_else(|| bad("expected {region, visible}"))?.to_owned(),
            visible: field("visible").and_then(Value::as_bool).ok_or_else(|| bad("visible: true or false"))?,
        },
        "reset" => SetupEdit::Reset,
        "save" => SetupEdit::Save { index: p.usize("save")? },
        "new" => SetupEdit::New { name: p.str("new")?.to_owned() },
        "keep" => SetupEdit::Keep { name: p.str("keep")?.to_owned() },
        "wear" => SetupEdit::Wear {
            index: index("expected {index, region, permutation}")?,
            region: field("region").and_then(Value::as_str).ok_or_else(|| bad("region: a name"))?.to_owned(),
            permutation: match field("permutation") {
                Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                _ => return Err(bad("permutation: a name, or null for nothing")),
            },
        },
        "dress" => {
            let rows = params.get("dress").and_then(Value::as_array).ok_or_else(|| bad("a list of {index, region, permutation}"))?;
            let one = |v: &Value| {
                Some(Garment {
                    index: usize::try_from(v.get("index")?.as_u64()?).ok()?,
                    region: v.get("region")?.as_str()?.to_owned(),
                    permutation: match v.get("permutation")? {
                        Value::Null => None,
                        name => Some(name.as_str()?.to_owned()),
                    },
                })
            };
            let read = |v| one(v).ok_or_else(|| bad("each is {index, region, permutation}, permutation a name or null for nothing"));
            SetupEdit::Dress(rows.iter().map(read).collect::<Result<_, _>>()?)
        }
        "fit" => SetupEdit::Fit {
            index: index("expected {index, marker, object}")?,
            marker: field("marker").and_then(Value::as_str).ok_or_else(|| bad("marker: a name"))?.to_owned(),
            object: match field("object") {
                Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                _ => return Err(bad("object: a tag as group:name, or null for nothing")),
            },
        },
        "usual" => SetupEdit::Usual { index: p.usize("usual")? },
        "delete" => SetupEdit::Delete { index: p.usize("delete")? },
        "copy" => SetupEdit::Copy {
            index: index("expected {index, name}")?,
            name: field("name").and_then(Value::as_str).ok_or_else(|| bad("expected {index, name}"))?.to_owned(),
        },
        "chance" => SetupEdit::Chance {
            index: index("expected {index, region, permutation, probability}")?,
            region: field("region").and_then(Value::as_str).ok_or_else(|| bad("region: a name"))?.to_owned(),
            permutation: match field("permutation") {
                Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                _ => return Err(bad("permutation: a name, or null for the choice that draws nothing")),
            },
            probability: field("probability").and_then(Value::as_f64).ok_or_else(|| bad("probability: 0 to 1"))? as f32,
        },
        "rename" => SetupEdit::Rename {
            index: index("expected {index, name}")?,
            name: field("name").and_then(Value::as_str).ok_or_else(|| bad("expected {index, name}"))?.to_owned(),
        },
        _ => unreachable!("one of the names above"),
    })
}

pub(super) fn setup_set(app: &mut App, params: &Value) -> Reply {
    let p = P(params);
    let tag = tag_of(app, &p)?;
    let edit = setup_edit(params, &p)?;
    let said = app.model_setup_edit(tag, edit).map_err(refused)?;
    Ok(json!({ "said": said, "setup": read_setup(app, tag)? }))
}

/// The `overlay` param: none, or a name of the list at a weight.
fn overlay(params: &Value, animations: &[Entry]) -> Result<Option<Option<(String, f32)>>, RpcError> {
    let Some(v) = params.get("overlay") else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(Some(None));
    }
    let bad = || err(code::INVALID_PARAMS, "overlay: expected {animation, weight (0 to 1)} or null");
    let name = v.get("animation").and_then(Value::as_str).ok_or_else(bad)?;
    let weight = v
        .get("weight")
        .and_then(Value::as_f64)
        .filter(|w| (0.0..=1.0).contains(w))
        .ok_or_else(bad)? as f32;
    known(animations, name)?;
    Ok(Some(Some((name.to_owned(), weight))))
}

/// `name` is in the list, or an error that says what is.
fn known<'a>(animations: &'a [Entry], name: &str) -> Result<&'a Entry, RpcError> {
    animations.iter().find(|e| e.name == name).ok_or_else(|| {
        let some: Vec<&str> = animations.iter().take(12).map(|e| e.name.as_str()).collect();
        err(
            code::INVALID_PARAMS,
            format!(
                "animation: the model has no {name:?} ({} animations{}{})",
                animations.len(),
                if some.is_empty() { "" } else { ": " },
                some.join(", ")
            ),
        )
    })
}

/// The `animation` param: absent keeps, null is the rest pose.
fn animation(params: &Value, animations: &[Entry]) -> Result<Option<Option<String>>, RpcError> {
    match params.get("animation") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(name)) => Ok(Some(Some(known(animations, name)?.name.clone()))),
        Some(v) => Err(err(code::INVALID_PARAMS, format!("animation: a name or null, not {v}"))),
    }
}

fn frames_of(animations: &[Entry], state: &ViewState) -> usize {
    state
        .animation
        .as_deref()
        .and_then(|n| animations.iter().find(|e| e.name == n))
        .map_or(1, |e| e.frames.max(1))
}

/// Applies the player's params to `state`; the frame is held in the clip.
fn apply_play(params: &Value, p: &P, animations: &[Entry], state: &mut ViewState) -> Result<(), RpcError> {
    if let Some(a) = animation(params, animations)? {
        if a != state.animation {
            state.transport.frame = 0.0;
        }
        state.animation = a;
    }
    if let Some(o) = overlay(params, animations)? {
        state.overlay = o;
    }
    if let Some(speed) = p.opt_f32("speed")? {
        if !Transport::SPEEDS.contains(&speed) {
            return Err(err(code::INVALID_PARAMS, format!("speed: one of {:?}", Transport::SPEEDS)));
        }
        state.transport.speed = speed;
    }
    if p.has("looping") {
        state.transport.looping = p.bool("looping")?;
    }
    if p.has("root_motion") {
        state.root_motion = p.bool("root_motion")?;
    }
    let frames = frames_of(animations, state);
    if let Some(frame) = p.opt_f32("frame")? {
        state.transport.scrub(frame, frames);
    }
    if p.has("playing") {
        state.transport.playing = p.bool("playing")? && state.animation.is_some();
    }
    if state.animation.is_none() {
        state.transport.playing = false;
    }
    let last = frames.saturating_sub(1) as f32;
    state.transport.frame = state.transport.frame.clamp(0.0, last);
    Ok(())
}

pub(super) fn play(app: &mut App, params: &Value) -> Reply {
    let p = P(params);
    let tag = tag_of(app, &p)?;
    let name = p.str("tag")?.to_owned();
    let animations = app.model_view_animations(tag).map_err(refused)?;
    let mut state = app.model_view.state_for(tag).clone();
    apply_play(params, &p, &animations, &mut state)?;
    app.model_view.state = state.clone();
    let frames = frames_of(&animations, &state);
    let current = state.animation.as_deref().and_then(|n| animations.iter().find(|e| e.name == n));
    let mut out = json!({
        "tag": name,
        "animation": current.map(entry_json),
        "frame": state.transport.frame,
        "frames": frames,
        "playing": state.transport.playing,
        "looping": state.transport.looping,
        "speed": state.transport.speed,
        "root_motion": state.root_motion,
        "overlay": state.overlay.as_ref().map(|(a, w)| json!({"animation": a, "weight": w})),
        "count": animations.len(),
        "notes": app.model_view_chain_notes(tag),
    });
    if p.bool("list")? {
        let filter = p.opt_str("filter")?.unwrap_or("").to_lowercase();
        out["animations"] = animations
            .iter()
            .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
            .map(|e| {
                let (mode, class, label) = e.groups();
                let mut row = entry_json(e);
                row["mode"] = json!(mode);
                row["class"] = json!(class);
                row["label"] = json!(label);
                row
            })
            .collect();
    }
    Ok(out)
}

/// The `picks` param of `anim.sample`: region to permutation or null.
fn picks(params: &Value) -> Result<Vec<(String, Option<String>)>, RpcError> {
    let Some(v) = params.get("picks") else {
        return Ok(Vec::new());
    };
    let o = v
        .as_object()
        .ok_or_else(|| err(code::INVALID_PARAMS, "picks: {region: permutation or null}"))?;
    o.iter()
        .map(|(region, perm)| match perm {
            Value::Null => Ok((region.clone(), None)),
            Value::String(s) => Ok((region.clone(), Some(s.clone()))),
            _ => Err(err(code::INVALID_PARAMS, format!("picks.{region}: a permutation or null"))),
        })
        .collect()
}

impl Anim {
    pub(super) fn sample(&mut self, app: &mut App, params: &Value) -> Reply {
        let p = P(params);
        let tag = tag_of(app, &p)?;
        let name = p.str("tag")?.to_owned();
        let asked = super::asked(&p)?;
        let size = asked.size;
        let animations = app.model_view_animations(tag).map_err(refused)?;
        // The params change this picture only: the shared state comes back
        // after it.
        let kept = app.model_view.state_for(tag).clone();
        let mut state = kept.clone();
        if let Some(a) = animation(params, &animations)? {
            state.animation = a;
        }
        if let Some(o) = overlay(params, &animations)? {
            state.overlay = o;
        }
        if p.has("variant") {
            state.variant = p.opt_usize("variant")?;
            state.overrides.clear();
        }
        for (region, perm) in picks(params)? {
            state.overrides.insert(region, perm);
        }
        if let Some(s) = p.opt_str("shading")? {
            state.shading = Shading::parse(s)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("shading: textured, shaded or wireframe, not {s:?}")))?;
        }
        if let Some(c) = p.opt_str("camera")? {
            let preset = Preset::parse(c).ok_or_else(|| {
                let ids: Vec<&str> = Preset::ALL.iter().map(|p| p.id()).collect();
                err(code::INVALID_PARAMS, format!("camera: one of {}, not {c:?}", ids.join(", ")))
            })?;
            state.orbit = preset.into();
        }
        if p.has("bones") {
            state.bones = p.bool("bones")?;
        }
        if p.has("markers") {
            state.markers = p.bool("markers")?;
        }
        if p.has("fitted") {
            state.fitted = p.bool("fitted")?;
        }
        if p.has("root_motion") {
            state.root_motion = p.bool("root_motion")?;
        }
        let frames = frames_of(&animations, &state);
        if let Some(frame) = p.opt_f32("frame")? {
            state.transport.scrub(frame, frames);
        }
        app.model_view.state = state.clone();
        let posed = app.model_view_pose(tag);
        let setup = app.model_setup(tag);
        app.model_view.state = kept;
        let posed = posed.map_err(refused)?;
        let setup = setup.map_err(refused)?;
        let out = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => {
                let stem = name.rsplit(['\\', '/']).next().unwrap_or("model");
                let clip = state.animation.as_deref().unwrap_or("rest").replace(['\\', '/', ':'], "_");
                studio_proto::output_dir()
                    .join("model")
                    .join(format!("{stem}_{clip}_{}.png", posed.frame))
            }
        };
        super::super::docs::outside_git(&out).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
        let mut notes = posed.notes.clone();
        let gpu = match state.shading {
            Shading::Textured => match self.gpu.get_or_insert_with(|| super::Gpu::new().map_err(|e| format!("{e:#}"))) {
                Ok(g) => Some((&g.device, &g.queue)),
                Err(e) => {
                    notes.push(format!("no renderer here ({e})"));
                    None
                }
            },
            _ => None,
        };
        let lit = app.lit();
        let camera = model_view::camera_for(&posed, &state.orbit, size);
        let still = (state.shading == Shading::Textured && gpu.is_some()).then(|| {
            if asked.plain { Err(ASKED_PLAIN.to_owned()) } else { app.posed_still(&posed, camera, size, !lit, asked.seconds) }
        });
        let canvas = model_view::picture(&posed, &state, size, lit, gpu, &mut notes);
        match &still {
            Some(Ok(still)) => {
                let mut over = model_view::raster::Canvas::over(still.size, still.rgba.clone());
                model_view::raster::overlays(&mut over, &posed, &camera, state.bones, state.markers);
                write(&out, &over.rgba, over.width, over.height)?;
            }
            _ => write(&out, &canvas.rgba, canvas.width, canvas.height)?,
        }
        let mut answer = json!({
            "tag": name,
            "animation": posed.entry.as_ref().map(entry_json),
            "frame": posed.frame,
            "frames": frames,
            "shading": state.shading.id(),
            "picks": setup.regions.iter().map(|r| json!({"region": r.name, "permutation": r.picked})).collect::<Vec<_>>(),
            "triangles": posed.piece.triangles(),
            "fitted": posed.things.iter().map(|t| json!({"marker": t.marker, "triangles": t.piece.triangles()})).collect::<Vec<_>>(),
            "png": out.display().to_string(),
            "width": canvas.width,
            "height": canvas.height,
            // Counted on the plain one, which has no floor.
            "covered": canvas.covered(model_view::BACKGROUND),
            "notes": notes,
        });
        for (name, value) in told(still.as_ref()) {
            answer[name] = value;
        }
        Ok(answer)
    }

    pub(super) fn port(&mut self, app: &mut App, params: &Value) -> Reply {
        let p = P(params);
        let from_name = p.str("from")?.to_owned();
        let to_name = p.str("to")?.to_owned();
        let from = tag_named(app, &from_name)?;
        let to = tag_named(app, &to_name)?;
        let from = app.model_graph(from).map_err(|e| err(code::INVALID_PARAMS, format!("from: {e}")))?;
        let to = app.model_graph(to).map_err(|e| err(code::INVALID_PARAMS, format!("to: {e}")))?;
        let animations: Vec<String> = match params.get("animations") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or_else(|| err(code::INVALID_PARAMS, "animations: an array of names"))?,
            _ => return Err(err(code::INVALID_PARAMS, "animations: an array of names is required")),
        };
        let mapping = mapping(&p)?;
        let labels = labels(params)?;
        let preview = p.bool("preview")?;
        let package = if p.bool("save")? && !preview {
            Some(super::super::packages::save_target(app, p.opt_str("package")?)?)
        } else {
            if p.has("package") {
                return Err(err(code::INVALID_PARAMS, "package: only with save"));
            }
            None
        };
        let to_model = p.opt_str("to_model")?.map(str::to_owned);
        let port = app
            .anim_port(PortRequest {
                from,
                to,
                animations: &animations,
                mapping: &mapping,
                labels: &labels,
                from_model: p.opt_str("from_model")?,
                to_model: to_model.as_deref(),
                preview,
                package: package.as_deref(),
            })
            .map_err(failed)?;
        let mut notes = port.notes.clone();
        // The first clip made, on the target's model.
        let mut picture = (Value::Null, 0, 0, 0);
        let mut said = told(None);
        if let Some(doc) = port.clips.first().and_then(|c| c.doc) {
            let frame = p.opt_f32("frame")?.unwrap_or(0.0);
            match app.anim_doc_pose(doc, frame, None, to_model.as_deref()) {
                Ok(answer) => match &answer.model {
                    Some(model) => {
                        let asked = super::asked(&p)?;
                        let out = match p.opt_str("out")? {
                            Some(o) => PathBuf::from(o),
                            None => studio_proto::output_dir()
                                .join("anim")
                                .join(format!("port_{}_{frame}.png", port.clips[0].name.replace(['\\', '/', ':'], "_"))),
                        };
                        match self.picture(app, model, &out, asked) {
                            Ok((w, h, covered, told)) => {
                                picture = (json!(out.display().to_string()), w, h, covered);
                                said = told;
                            }
                            Err(e) => notes.push(e),
                        }
                    }
                    None => notes.extend(answer.notes.iter().cloned()),
                },
                Err(e) => notes.push(format!("the port is not drawn: {e}")),
            }
        } else if preview {
            notes.push("a preview makes no clip to draw: port without preview (and without save) to see it on the target".into());
        }
        let t = &port.transfer;
        let nodes: Vec<Value> = t
            .report
            .nodes
            .iter()
            .map(|row| {
                json!({
                    "source": row.source,
                    "source_name": t.source[row.source].name,
                    "target": row.target,
                    "target_name": row.target.and_then(|i| t.target[i].name.clone()),
                })
            })
            .collect();
        let (png, width, height, covered) = picture;
        let mut answer = json!({
            "from": from_name,
            "to": to_name,
            "package": package,
            "nodes": nodes,
            "unmatched_source": t.report.unmatched_source,
            "unmatched_target": t.report.unmatched_target,
            "clips": port.clips.iter().map(|c| json!({
                "source": c.source,
                "name": c.name,
                "doc": c.doc,
                "replaces": c.replaces,
                "saved": c.saved,
                "item": c.item,
            })).collect::<Vec<_>>(),
            "png": png,
            "width": width,
            "height": height,
            "covered": covered,
            "notes": notes,
        });
        for (name, value) in said {
            answer[name] = value;
        }
        Ok(answer)
    }
}

/// The `map` param, as `anim.retarget` reads it.
fn mapping(p: &P) -> Result<Vec<NodeMapping>, RpcError> {
    super::transfer::mapping(p)
}

/// The `labels` param: `[{from, to}]` renames.
fn labels(params: &Value) -> Result<Vec<(String, String)>, RpcError> {
    let Some(v) = params.get("labels").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let bad = || err(code::INVALID_PARAMS, "labels: an array of {from, to} names");
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|row| {
            let from = row.get("from").and_then(Value::as_str).ok_or_else(bad)?;
            let to = row.get("to").and_then(Value::as_str).ok_or_else(bad)?;
            Ok((from.to_owned(), to.to_owned()))
        })
        .collect()
}

fn write(out: &std::path::Path, rgba: &[u8], width: u32, height: u32) -> Result<(), RpcError> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    crate::headless::write_png(out, rgba, width, height).map_err(|e| err(code::FAILED, format!("{}: {e:#}", out.display())))
}
