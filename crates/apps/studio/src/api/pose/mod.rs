//! `pose.*` (docs/apps/studio/agent-api/agent-api-models.md, "The Pose
//! page"; docs/apps/studio/pose-studio.md): the Pose page as socket calls,
//! the same `app::pose` functions its controls call. A character is an
//! object of the map the Tags tool shows whose model names a graph; its
//! pose is a one-frame document, so every edit is one undo step of it.

use std::path::PathBuf;

use anim_edit::{angles_to_rotation, rotation_to_angles};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::models::size;
use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::anim::{AnimError, FacePose, node_label, parent_of, tree_order};
use crate::app::picture_lacks;
use crate::app::pose::{self, Angle};
use crate::app::pose_stage::Quality;

mod animation;
mod background;
mod brow;
mod controls;
mod curl;
mod lights;
mod matching;
mod thumbnail;

const OPEN: MethodDef = def(
    m::POSE_OPEN,
    "Put a character on the Pose page and bring the page forward: `character` an object tag of the map the Tags tool shows whose model names an animation graph (a biped, a vehicle...). Its pose is a one-frame document on the graph's skeleton, kept while Studio runs: opening it again finds the pose as it was left. `wears` puts the character on the page in one of its model's `looks`, as the bar's Look does; its tag keeps its own. Without either only the characters answer (as the page's picker lists them). REFUSED for an object whose model names no graph or does not use it",
    r#"{"character?":"string (a tag, bipd:<path>)","wears?":"string (one of its looks)"}"#,
    r#"{"characters":"[{tag,name,group,graph}]","character":"{tag,name,group,graph,bones,looks,wears}|null"}"#,
    r#"{"character":"bipd:invented\\stickman"}"#,
);
const GET: MethodDef = def(
    m::POSE_GET,
    "The pose on the page: each bone's local rotation ([x,y,z,w] and `angles` [yaw,pitch,roll] degrees), translation, whether each is posed (keyed) or at the model's rest, its depth, its opposite on the other side, and its posed model-space matrix; the selected bone, the mouth (its weight, what drives it: talk, jaw or none, and the sound it was read from), undo and redo (`undo_step` names the step, as Edit > Undo does), the page's panels and tool (as pose.panel answers), the stage's view, and what drew the stage last (`stage.quality` game or preview, null before the page drew it; `gaps` the parts not as in the game; `why` the preview's reason)",
    "{}",
    r#"{"character":"{tag,name,group,graph,bones}","bones":"[{index,name,parent,depth,opposite,posed:{rotation,translation},rotation,angles,translation,world}]","selected":"integer|null","mouth":"{weight,drive,talk,sound,at_ms,ticks,byte}","can_undo":"boolean","can_redo":"boolean","undo_step":"string|null","panels":"{show,picker,tool,space,bones_hidden}","view":"{yaw,pitch,zoom,background,light} (background as pose.background answers)","stage":"{quality,gaps,why}","notes":"[string]"}"#,
    "{}",
);
const SET: MethodDef = def(
    m::POSE_SET,
    "Pose one bone (`node` by name or index) as the page's dials do: `rotation` a quaternion [x,y,z,w] or `angles` [yaw,pitch,roll] degrees, local to its parent, and `translation` [x,y,z] local; one undo step. `select` makes it the page's selected bone. REFUSED for a bone the skeleton lacks and with nothing to set",
    r#"{"node":"string|integer","rotation?":"[x,y,z,w]","angles?":"[yaw,pitch,roll] (degrees)","translation?":"[x,y,z]","select?":"boolean"}"#,
    r#"{"node":"integer","changed":"integer","bone":"{index,name,...} (as pose.get)"}"#,
    r#"{"node":"arm","angles":[45,0,0]}"#,
);
const RESET: MethodDef = def(
    m::POSE_RESET,
    "Back to the model's rest: `node`'s rotation and translation, or every bone's; one undo step",
    r#"{"node?":"string|integer"}"#,
    r#"{"removed":"integer"}"#,
    r#"{"node":"arm"}"#,
);
const MIRROR: MethodDef = def(
    m::POSE_MIRROR,
    "Mirror the pose across the character's left-right plane (y = 0): with `node`, that bone's turn and move from rest onto the bone on its other side (paired by a l/left or r/right word in their names); without, the whole pose swapped side for side, a bone with no side reflecting its own. One undo step. REFUSED for a bone with no partner",
    r#"{"node?":"string|integer"}"#,
    r#"{"wrote":"[string] (the bones keyed)"}"#,
    "{}",
);
const UNDO: MethodDef = def(
    m::POSE_UNDO,
    "Undo the pose's newest step, or with `redo` redo the one undone last: the step Cmd+Z and Edit > Undo take while the page is in front (`step` names it, as the menu does)",
    r#"{"redo?":"boolean"}"#,
    r#"{"moved":"boolean","can_undo":"boolean","can_redo":"boolean","undo_step":"string|null","redo_step":"string|null"}"#,
    "{}",
);
const PRESETS: MethodDef = def(
    m::POSE_PRESETS,
    "The saved pose presets (kept under the data root, studio/pose-presets.json): each one's name, the character it was made on and its bones",
    "{}",
    r#"{"presets":"[{name,from,bones:[string]}]"}"#,
    "{}",
);
const PRESET_SAVE: MethodDef = def(
    m::POSE_PRESET_SAVE,
    "Keep the pose's posed bones as preset `name` (one of that name is replaced), by bone name. REFUSED with nothing posed",
    r#"{"name":"string"}"#,
    r#"{"name":"string","bones":"integer","path":"string"}"#,
    r#"{"name":"wave"}"#,
);
const PRESET_APPLY: MethodDef = def(
    m::POSE_PRESET_APPLY,
    "Put preset `name` on the character: every bone back to rest, then each of the preset's bones the skeleton has (by name, any case) as the preset holds it; one undo step. `missing` names the preset's bones this skeleton lacks",
    r#"{"name":"string"}"#,
    r#"{"bones":"integer","missing":"[string]"}"#,
    r#"{"name":"wave"}"#,
);
const PRESET_DELETE: MethodDef = def(
    m::POSE_PRESET_DELETE,
    "Forget the saved pose `name` (any case). REFUSED with none of that name. The file is written at once, and it is no undo step",
    r#"{"name":"string"}"#,
    r#"{"deleted":"string"}"#,
    r#"{"name":"wave"}"#,
);
const CLIPS: MethodDef = def(
    m::POSE_CLIPS,
    "The clips whose first frame the character can stand as: the base clips of its graph and of those it inherits from. `query` keeps the names that hold its words",
    r#"{"query?":"string"}"#,
    r#"{"clips":"[{name,frames,graph,inherited}]"}"#,
    "{}",
);
const CLIP_APPLY: MethodDef = def(
    m::POSE_CLIP_APPLY,
    "Stand as clip `name` (one of pose.clips) does in its first frame: every bone back to rest, then each bone the clip holds; one undo step",
    r#"{"name":"string"}"#,
    r#"{"bones":"integer"}"#,
    r#"{"name":"combat:idle"}"#,
);
const MOUTH: MethodDef = def(
    m::POSE_MOUTH,
    "Open the mouth by `weight` (0 closed to 1 open), by hand: the graph's talk overlay at that weight over the pose, else the schematic jaw turn; with neither the mouth does not move and `drive` is none",
    r#"{"weight":"number (0 to 1)"}"#,
    r#"{"weight":"number","drive":"talk|jaw|none","talk":"string"}"#,
    r#"{"weight":0.5}"#,
);
const LIPSYNC: MethodDef = def(
    m::POSE_LIPSYNC,
    "Open the mouth as a sound says it at `at_ms`: the byte of the 30 Hz tick of `sound`'s first permutation's lip-sync curve over 255, as the game reads it (sound.face's weight). An unvoiced sound closes it",
    r#"{"sound":"string (a snd! tag)","at_ms":"integer"}"#,
    r#"{"weight":"number","voiced":"boolean","tick":"integer|null","ticks":"integer|null","byte":"integer|null","drive":"talk|jaw|none"}"#,
    r#"{"sound":"snd!:invented\\line","at_ms":120}"#,
);
const RENDER: MethodDef = def(
    m::POSE_RENDER,
    "Draw the pose as the page's stage does to a PNG outside Git: by the game's renderer (the game's object shaders, its layers around the opaque parts such as an emblem, its post), else by the native preview (base maps, one key light), `quality` saying which and `gaps` what is not as in the game; `renderer` preview draws the preview alone, for a side-by-side. `view` front, side, three_quarter or back framed on the character, default the stage's own orbit; `background` studio, colour, sky or transparent, default the stage's kind, with the stage's settings for it (pose.background): studio the sweep and the contact shadow, colour the one colour, sky the sky of pose.background's `sky` map around the character (a note says why when it does not load), transparent alpha 0 where nothing of the character is (two frames cleared black and white, their difference the alpha; a translucent part keeps its share); `covered` counts the pixels the character covers, the background left out; `light` a light preset's id or a saved rig's name (pose.lights), default the stage's rig. With no renderer here the PNG is null and a note says why",
    r#"{"path?":"string (a .png)","size?":"[w,h] (default [640,480])","view?":"front|side|three_quarter|back","background?":"studio|colour|sky|level|transparent","light?":"string (a pose.lights preset id or saved name)","renderer?":"game|preview (default game)"}"#,
    r#"{"png":"string|null","width":"integer","height":"integer","covered":"integer","quality":"game|preview|null","gaps":"[string]","parts":"{opaque,first,overlay,sorted,sections,colours}|null (the game's layer-3, layer-1, layer-2 and layer-15 parts drawn; sections: each drawn section's parts by layer; colours: the change colours drawn with, null the default)","sky":"{model,scale,camera_share,angle,extent,offset,horizon,turn,turn_auto,near,far,eye,forward,survey:{points,unposed,min,max,in_view,around},drawn,pixels,sections:[{section,parts:[{part,shader}]}]}|null (under a sky by the game's renderer: the sky tag's placement, its model's extent, its horizon colour (what fills where it has no surface; null: none in its tag), the turn its view took and the one it would take left to the sky (degrees), the view of the sky's own frame (level, a third of the frame below the horizon), where the drawn parts' corners stand for it (their world box, how many in the frustum, how many by 45-degree way around the eye, the first ahead, and by height below -10 degrees, to 20, above), how many of its pixels the sky drew, and the parts its layer-15 pass draws)","level":"{spot:{name,kind,position,facing},facing,light,light_way,lit_by_level,spots,sky,eye,forward,far,drawn,pixels,black_cells,gaps}|null (under a level by the game's renderer: the spot the character stands on (on the floor under the one asked for), the facing drawn, the light of the level's floor under it and the lightmap's lighting vector there (null: no lightmapped floor there) and whether it lit the character, how many spots the scenario gives, whether the level's sky loaded, the view of the level's own frame, how many of its pixels the level drew, how many of its 16 by 16 cells are black (holes in its own frame), and what of it does not draw)","notes":"[string]"}"#,
    r#"{"path":"$OUT/pose.png","view":"front"}"#,
);

#[derive(Default)]
pub struct PoseApi {
    gpu: Option<Result<Gpu, String>>,
    /// The game's renderer `pose.render` draws by (`app::pose_stage`), kept
    /// across calls so a character loads once.
    game: crate::app::pose_stage::GameStage,
}

impl Provider for PoseApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            OPEN,
            controls::CHARACTERS,
            thumbnail::THUMBNAIL,
            GET,
            SET,
            controls::IK,
            controls::LOOK,
            controls::SELECT,
            RESET,
            MIRROR,
            UNDO,
            controls::CAMERA,
            controls::PANEL,
            lights::LIGHTS,
            lights::LIGHT,
            background::BACKGROUND,
            background::SKIES,
            background::SPOTS,
            background::SPOT_SAVE,
            PRESETS,
            PRESET_SAVE,
            PRESET_APPLY,
            PRESET_DELETE,
            CLIPS,
            CLIP_APPLY,
            animation::SAVE,
            matching::MATCH,
            MOUTH,
            brow::BROW,
            curl::CURL,
            curl::BLINK,
            LIPSYNC,
            RENDER,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::POSE_OPEN => open(app, &p),
            m::POSE_GET => get(app),
            m::POSE_SET => set(app, &p),
            m::POSE_RESET => reset(app, &p),
            m::POSE_MIRROR => mirror(app, &p),
            m::POSE_UNDO => undo(app, &p),
            m::POSE_PRESETS => presets(app),
            m::POSE_PRESET_SAVE => preset_save(app, &p),
            m::POSE_PRESET_APPLY => preset_apply(app, &p),
            m::POSE_PRESET_DELETE => preset_delete(app, &p),
            m::POSE_CLIPS => clips(app, &p),
            m::POSE_CLIP_APPLY => clip_apply(app, &p),
            m::POSE_ANIMATION_SAVE => animation::save(app, &p),
            m::POSE_MATCH => matching::matching(app, &p),
            m::POSE_MOUTH => mouth(app, &p),
            m::POSE_BROW => brow::brow(app, &p),
            m::POSE_CURL => curl::curl(app, &p),
            m::POSE_BLINK => curl::blink(app, &p),
            m::POSE_LIPSYNC => lipsync(app, &p),
            m::POSE_RENDER => self.render(app, &p),
            m::POSE_CHARACTERS => controls::characters(app, &p),
            m::POSE_THUMBNAIL => thumbnail::thumbnail(app, &p),
            m::POSE_IK => controls::ik(app, &p),
            m::POSE_LOOK => controls::look(app, &p),
            m::POSE_SELECT => controls::select(app, &p),
            m::POSE_CAMERA => controls::camera(app, &p),
            m::POSE_PANEL => controls::panel(app, &p),
            m::POSE_LIGHTS => lights::lights(app),
            m::POSE_LIGHT => lights::light(app, &p),
            m::POSE_BACKGROUND => background::background(app, &p),
            m::POSE_SKIES => background::skies(app, &p),
            m::POSE_SPOTS => background::spots(app, &p),
            m::POSE_SPOT_SAVE => background::spot_save(app, &p),
            _ => return None,
        })
    }
}

fn failed(e: AnimError) -> agent_proto::RpcError {
    match e {
        AnimError::Refused(m) => err(code::REFUSED, m),
        AnimError::Failed(m) => err(code::FAILED, m),
    }
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn tag_text(app: &App, id: map::TagId) -> String {
    match app.shown_tags().tag(id) {
        Some(t) => format!("{}:{}", tags::defs::fourcc_text(t.group), t.name),
        None => format!("{:#010x}", id.0),
    }
}

/// The `node` param: a bone by name or index.
fn node_of(app: &App, p: &P) -> Result<Option<usize>, agent_proto::RpcError> {
    match p.get("node") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .map(|i| app.pose_node(&i.to_string()).map(Some).map_err(failed))
            .unwrap_or_else(|| Err(err(code::INVALID_PARAMS, format!("node: a bone's name or index, not {n}")))),
        Some(Value::String(s)) => app.pose_node(s).map(Some).map_err(failed),
        Some(v) => Err(err(code::INVALID_PARAMS, format!("node: a bone's name or index, not {v}"))),
    }
}

fn floats<const N: usize>(p: &P, key: &str) -> Result<Option<[f32; N]>, agent_proto::RpcError> {
    let Some(v) = p.get(key) else {
        return Ok(None);
    };
    let bad = || err(code::INVALID_PARAMS, format!("{key}: {N} numbers, not {v}"));
    let a = v.as_array().filter(|a| a.len() == N).ok_or_else(bad)?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64().map(|x| x as f32).filter(|x| x.is_finite()).ok_or_else(bad)?;
    }
    Ok(Some(out))
}

fn character_json(app: &App) -> Value {
    match app.pose_character() {
        Ok(c) => json!({
            "tag": tag_text(app, c.object),
            "name": c.name,
            "group": c.group,
            "graph": tag_text(app, c.graph),
            "bones": c.rest.len(),
            "looks": app.pose_looks().map_or_else(|_| Vec::new(), |(looks, _)| looks.names),
            "wears": app.pose_looks().ok().and_then(|(looks, on)| looks.names.get(on).cloned()),
        }),
        Err(_) => Value::Null,
    }
}

/// One bone as `pose.get` lists it.
fn bone_json(app: &App, i: usize, depth: usize, face: Option<&FacePose>) -> Value {
    let nodes = app.pose_nodes().unwrap_or(&[]);
    let (rotation, translation) = app.pose_local(i).unwrap_or(([0.0, 0.0, 0.0, 1.0], [0.0; 3]));
    let posed = app.pose_keyed(i).unwrap_or([false; 2]);
    let world = face.and_then(|f| f.pose.nodes.get(i)).and_then(|n| n.world);
    json!({
        "index": i,
        "name": node_label(nodes, i),
        "parent": parent_of(nodes, i),
        "depth": depth,
        "opposite": pose::opposite(nodes, i).map(|o| node_label(nodes, o)),
        "posed": {"rotation": posed[0], "translation": posed[1]},
        "rotation": rotation,
        "angles": rotation_to_angles(rotation),
        "translation": translation,
        "world": world,
    })
}

fn open(app: &mut App, p: &P) -> Reply {
    // The rows are read from the map file; the tag list names them.
    app.sync_tags();
    let rows = app.pose_characters().map_err(|e| err(code::FAILED, e))?;
    let characters: Vec<Value> = rows
        .iter()
        .map(|r| json!({"tag": tag_text(app, r.object), "name": r.name, "group": r.group, "graph": tag_text(app, r.graph)}))
        .collect();
    if let Some(want) = p.get("character").cloned() {
        let object = super::tag_fields::resolve(app, &P(&json!({ "tag": want })))?;
        app.pose_open(object).map_err(failed)?;
        app.dispatch(crate::app::Action::OpenPage(crate::app::shell::LinkPage::Pose.key().into()));
    }
    if let Some(look) = p.opt_str("wears")? {
        app.pose_wear(look).map_err(refused)?;
    }
    Ok(json!({"characters": characters, "character": character_json(app)}))
}

fn get(app: &mut App) -> Reply {
    app.pose_character().map_err(failed)?;
    let face = app.pose_picture();
    let mut notes = Vec::new();
    let shown = match &face {
        Ok(f) => {
            notes.extend(f.pose.notes.iter().cloned());
            Some(f)
        }
        Err(e) => {
            notes.push(format!("the pose is not drawn: {e}"));
            None
        }
    };
    let nodes = app.pose_nodes().map_err(failed)?.to_vec();
    let bones: Vec<Value> = tree_order(&nodes).into_iter().map(|(i, depth)| bone_json(app, i, depth, shown)).collect();
    let [can_undo, can_redo] = app.pose_history().map_err(failed)?;
    let m = &app.pose.mouth;
    let v = &app.pose.view;
    Ok(json!({
        "character": character_json(app),
        "bones": bones,
        "selected": app.pose.selected,
        "mouth": {
            "weight": m.weight,
            "drive": shown.map(|f| f.drive.kind()),
            "talk": shown.map(|f| f.talk.clone()),
            "sound": m.sound.as_ref().map(|s| tag_text(app, s.0)),
            "at_ms": m.sound.as_ref().map(|_| m.at_ms),
            "ticks": m.ticks,
            "byte": m.byte,
        },
        "can_undo": can_undo,
        "can_redo": can_redo,
        "undo_step": app.pose_step_title(true),
        "panels": controls::panel_json(app),
        "view": {"yaw": v.yaw.to_degrees(), "pitch": v.pitch.to_degrees(), "zoom": v.zoom, "background": background::answer(app), "light": app.pose.light.name()},
        "stage": stage_shown(&app.pose.shown),
        "notes": notes,
    }))
}

fn set(app: &mut App, p: &P) -> Reply {
    let node = node_of(app, p)?.ok_or_else(|| err(code::INVALID_PARAMS, "node is required"))?;
    let rotation = match (floats::<4>(p, "rotation")?, floats::<3>(p, "angles")?) {
        (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "rotation and angles cannot be combined")),
        (Some(q), None) => {
            if q.iter().map(|v| v * v).sum::<f32>() < 1e-12 {
                return Err(err(code::INVALID_PARAMS, "rotation: a zero quaternion"));
            }
            Some(q)
        }
        (None, Some(a)) => Some(angles_to_rotation(a)),
        (None, None) => None,
    };
    let translation = floats::<3>(p, "translation")?;
    let changed = app.pose_set(node, rotation, translation).map_err(failed)?;
    if p.bool("select")? {
        app.pose.selected = Some(node);
    }
    let depth = tree_order(app.pose_nodes().map_err(failed)?).into_iter().find(|n| n.0 == node).map_or(0, |n| n.1);
    let face = app.pose_picture().ok();
    Ok(json!({"node": node, "changed": changed, "bone": bone_json(app, node, depth, face.as_ref())}))
}

fn reset(app: &mut App, p: &P) -> Reply {
    let node = node_of(app, p)?;
    let removed = app.pose_reset(node).map_err(failed)?;
    Ok(json!({"removed": removed}))
}

fn mirror(app: &mut App, p: &P) -> Reply {
    let node = node_of(app, p)?;
    let wrote = app.pose_mirror(node).map_err(failed)?;
    let nodes = app.pose_nodes().map_err(failed)?;
    Ok(json!({"wrote": wrote.iter().map(|&i| node_label(nodes, i)).collect::<Vec<_>>()}))
}

fn undo(app: &mut App, p: &P) -> Reply {
    let moved = app.pose_undo(p.bool("redo")?).map_err(failed)?;
    let [can_undo, can_redo] = app.pose_history().map_err(failed)?;
    Ok(json!({
        "moved": moved,
        "can_undo": can_undo,
        "can_redo": can_redo,
        "undo_step": app.pose_step_title(true),
        "redo_step": app.pose_step_title(false),
    }))
}

fn presets(app: &mut App) -> Reply {
    let presets = app.pose_presets().map_err(|e| err(code::FAILED, e))?;
    let rows: Vec<Value> = presets
        .iter()
        .map(|p| json!({"name": p.name, "from": p.from, "bones": p.nodes.iter().map(|n| n.node.clone()).collect::<Vec<_>>()}))
        .collect();
    Ok(json!({"presets": rows}))
}

fn preset_save(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?.to_owned();
    let saved = app.pose_preset_save(&name).map_err(refused)?;
    let bones = saved.nodes.len();
    let name = saved.name.clone();
    let path = app.data_root().join(pose::PRESETS_FILE);
    Ok(json!({"name": name, "bones": bones, "path": path.display().to_string()}))
}

fn preset_apply(app: &mut App, p: &P) -> Reply {
    let (bones, missing) = app.pose_preset_apply(p.str("name")?).map_err(refused)?;
    Ok(json!({"bones": bones, "missing": missing}))
}

fn preset_delete(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?;
    app.pose_preset_delete(name).map_err(refused)?;
    Ok(json!({"deleted": name}))
}

fn clips(app: &mut App, p: &P) -> Reply {
    let query = p.get("query").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let clips = app.pose_clips().map_err(refused)?;
    let fits = clips.iter().filter(|c| words.iter().all(|w| c.name.to_lowercase().contains(w)));
    let rows: Vec<Value> = fits.map(|c| json!({"name": c.name, "frames": c.frames, "graph": c.graph_name, "inherited": c.inherited})).collect();
    Ok(json!({"clips": rows}))
}

fn clip_apply(app: &mut App, p: &P) -> Reply {
    let bones = app.pose_from_clip(p.str("name")?).map_err(refused)?;
    Ok(json!({"bones": bones}))
}

fn mouth(app: &mut App, p: &P) -> Reply {
    let weight = p.opt_f32("weight")?.ok_or_else(|| err(code::INVALID_PARAMS, "weight is required"))?;
    if !(0.0..=1.0).contains(&weight) {
        return Err(err(code::INVALID_PARAMS, "weight: a number from 0 to 1"));
    }
    app.pose_mouth(weight).map_err(failed)?;
    let face = app.pose_picture().map_err(failed)?;
    Ok(json!({"weight": face.weight, "drive": face.drive.kind(), "talk": face.talk}))
}

fn lipsync(app: &mut App, p: &P) -> Reply {
    let sound = super::tag_fields::resolve(app, &P(&json!({ "tag": p.str("sound")? })))?;
    let at = p.opt_u64("at_ms")?.ok_or_else(|| err(code::INVALID_PARAMS, "at_ms is required"))?;
    let w = app.pose_lipsync(sound, at).map_err(refused)?;
    let face = app.pose_picture().map_err(failed)?;
    Ok(json!({
        "weight": face.weight,
        "voiced": w.is_some(),
        "tick": w.map(|w| w.tick),
        "ticks": w.map(|w| w.ticks),
        "byte": w.and_then(|w| w.byte),
        "drive": face.drive.kind(),
    }))
}

impl PoseApi {
    fn render(&mut self, app: &mut App, p: &P) -> Reply {
        let mut view = app.pose.view;
        if let Some(v) = p.opt_str("view")? {
            let angle = Angle::parse(v).ok_or_else(|| err(code::INVALID_PARAMS, format!("view is front, side or three_quarter, not {v:?}")))?;
            view.turn_to(angle);
            view.frame(None);
        }
        let mut background = app.pose.background;
        if let Some(k) = p.opt_str("background")? {
            background.kind = background::kind(k)?;
        }
        let light = match p.opt_str("light")? {
            Some(l) => app.pose_light_named(l).map_err(|e| err(code::INVALID_PARAMS, e))?.0,
            None => app.pose.light.rig,
        };
        let (light, background) = app.stage_lit(light, background);
        let size = size(p)?;
        let want_game = match p.opt_str("renderer")? {
            None | Some("game") => true,
            Some("preview") => false,
            Some(r) => return Err(err(code::INVALID_PARAMS, format!("renderer is game or preview, not {r:?}"))),
        };
        let face = app.pose_picture().map_err(failed)?;
        let mut notes = face.pose.notes.clone();
        let out = match p.opt_str("path")? {
            Some(o) => PathBuf::from(o),
            None => {
                let stem = app.pose_character().map_err(failed)?.name.rsplit(['\\', '/']).next().unwrap_or("pose").to_owned();
                studio_proto::output_dir().join("pose").join(format!("{stem}.png"))
            }
        };
        let Some(model) = &face.pose.model else {
            notes.push("no model to draw".into());
            return Ok(json!({"png": Value::Null, "width": 0, "height": 0, "covered": 0, "quality": Value::Null, "gaps": [], "parts": Value::Null, "notes": notes}));
        };
        super::docs::outside_git(&out)?;
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}")));
        let gpu = match gpu {
            Ok(g) => g,
            Err(e) => {
                notes.push(format!("no renderer here: {e}"));
                return Ok(json!({"png": Value::Null, "width": 0, "height": 0, "covered": 0, "quality": Value::Null, "gaps": [], "parts": Value::Null, "notes": notes}));
            }
        };
        let camera = view.camera(model, size);
        // The Sky background's sky, loaded on this thread.
        if want_game && background.kind == crate::app::pose_background::Kind::Sky {
            use crate::app::pose_stage::SkyRoute;
            match app.pose_sky_map() {
                None => notes.push("no sky: no map to take it from".to_owned()),
                Some(map) => {
                    if let SkyRoute::Failed(why) = self.game.sky_route(app, &map, &gpu.ctx, true) {
                        notes.push(format!("{map}'s sky did not load: {why}"));
                    }
                }
            }
        }
        // The Level background's level, loaded on this thread.
        if want_game && background.kind == crate::app::pose_background::Kind::Level {
            use crate::app::pose_stage::SkyRoute;
            match app.pose_level_map() {
                None => notes.push("no level: no map to take it from".to_owned()),
                Some(map) => {
                    if let SkyRoute::Failed(why) = self.game.level_route(app, &map, app.pose.spot.as_ref(), &gpu.ctx, true) {
                        notes.push(format!("{map}'s level did not load: {why}"));
                    }
                }
            }
        }
        // The game's renderer first, as the stage draws; the preview when it
        // cannot draw the character, the note saying why.
        let character = app.pose_character().map_err(failed)?.clone();
        let mut game = None;
        if want_game {
            use crate::app::pose_stage::Route;
            match self.game.route_now(app, &character, &gpu.ctx) {
                Route::Game(layer) => match self.game.capture(&gpu.ctx, &layer, model, &camera, background, light, size) {
                    Ok(drawn) => game = Some(drawn),
                    Err(why) => notes.push(format!("shown in preview quality: {why}")),
                },
                Route::Preview(why) => notes.push(format!("shown in preview quality: {why}")),
                Route::Loading => notes.push("shown in preview quality: the game's renderer is loading".to_owned()),
            }
        }
        // Under a sky, what it is drawn from and how much of its frame it drew.
        let sky = if game.is_some() && background.kind == crate::app::pose_background::Kind::Sky { self.game.sky_report(&gpu.ctx, background) } else { None };
        let level = if game.is_some() && background.kind == crate::app::pose_background::Kind::Level { self.game.level_report(&gpu.ctx, background) } else { None };
        let (rgba, width, height, quality, gaps, parts, covered) = match game {
            Some((rgba, w, h, drew)) => (rgba, w, h, Quality::Game, picture_lacks::texts(&drew.gaps), json!({"opaque": drew.opaque, "first": drew.first, "overlay": drew.overlay, "sorted": drew.sorted, "sections": drew.sections, "colours": drew.colours, "frames": drew.frames, "frame": {"stages": drew.report[0], "draws": drew.report[1], "passes": drew.report[2]}}), drew.covered),
            None => {
                let (rgba, w, h) =
                    pose::draw(&gpu.device, &gpu.queue, model, &camera, &background, light, app.lit(), size).map_err(|e| err(code::FAILED, e))?;
                // The preview draws no backdrop pass: its picture is the clear
                // where the character is not (alpha 0 for Transparent).
                let covered = if background.kind == crate::app::pose_background::Kind::Transparent {
                    rgba.chunks_exact(4).filter(|p| p[3] != 0).count()
                } else {
                    scenario_edit::native_view::preview::covered(&rgba, background.clear_f64())
                };
                (rgba, w, h, Quality::Preview, Vec::new(), Value::Null, covered)
            }
        };
        if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
        }
        crate::headless::write_png(&out, &rgba, width, height)
            .map_err(|e| err(code::FAILED, format!("{}: {e:#}", out.display())))?;
        Ok(json!({"png": out.display().to_string(), "width": width, "height": height, "covered": covered, "quality": quality.name(), "gaps": gaps, "parts": parts, "sky": sky, "level": level, "notes": notes}))
    }
}

/// What drew the page's stage last (`pose.get`'s `stage`).
fn stage_shown(shown: &crate::app::pose_stage::Shown) -> Value {
    use crate::app::pose_stage::Shown;
    let (gaps, why) = match shown {
        Shown::Game(gaps) => (picture_lacks::texts(gaps), None),
        Shown::Loading => (Vec::new(), Some("the game's renderer is loading the character")),
        Shown::Preview(why) => (Vec::new(), Some(why.as_str())),
        Shown::None => (Vec::new(), None),
    };
    json!({"quality": shown.quality().map(|q| q.name()), "gaps": gaps, "why": why})
}
