//! The Shader tab as the agent API ([`super::Provider`], registered in
//! [`super::seams`]): `shader.read`, `shader.set`, `shader.preview` and
//! `shader.code` over `app::shader`, the tab's own read and draw. `shader.set` is
//! `tag.set` at the slot's path (`app::shader::SlotKind::path`), so the
//! write, its undo step and its refusals are the field panel's.
//! docs/apps/studio/rich-editors.md, "Shaders"; docs/apps/studio/agent-api/agent-api.md.

use std::path::PathBuf;

use map::TagId;
use scenario_edit::native_view::code::{self as programs, ProgramCode};
use scenario_edit::native_view::preview::{Coverage, Rig, Setting, Shape, covered};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, def, err, tag_fields};
use crate::App;
use crate::app::shader::{self as model, ShaderRead, Slot, SlotKind, SlotValue};
use crate::app::shader_override::{self as overrides, Key};
use crate::app::tag_api;

/// The shape of a slot row, as `shader.read` lists them and `shader.set`
/// returns one.
const SLOT: &str = r#"{"kind":"bitmap|colour|vector","index":"integer","path":"string","label":"string","value":"as tag.read gives the field","bitmap?":"string","image?":"integer","hex?":"string","vector?":"[number]","used_by":"[{layer, pass, implementation, reads}]"}"#;

const READ: MethodDef = def(
    m::SHADER_READ,
    "A shader instance (shad) as the Shader tab shows it, read with the document's edits: its template, the level of detail shown (0) and how many the template has, its bitmap, colour and vector slots (the compiled postprocess the engine binds; each with its tag.set path and `used_by`, where the template's binding puts it: a texture stage, a combiner constant, a vertex default or constant, per pass and implementation), its animated properties (each with the `path` of its function curve, which `function.read`, `function.set` and `function.sample` take, what it drives and its value at `time` on the preview clock, or why it has none), the passes per layer, `names_known` (false: the template's parameter names are not read, so slots are named by kind and index), why it is read-only, and what did not read",
    r#"{"tag":"string|integer","time?":"number (the preview clock in seconds, default 0)"}"#,
    r#"{"tag":"string","template":"string","lod":"integer","lods":"integer","bitmaps":"[slot]","colours":"[slot]","vectors":"[slot]","time":"number","clock_length":"number (seconds the preview clock loops over)","animations":"[{index, input, period, function_bytes, path, drives:[string], kinds:[string], refusal:string|null, value:number|null, no_value:string|null}]","passes":"{layer: count}","used_by":"{bitmap|colour|vector: [[used_by]]}","names_known":"boolean","names":"string|null","read_only":"string|null","refusals":"[string]"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor"}"#,
);
const SET: MethodDef = def(
    m::SHADER_SET,
    "Write one slot of a shader: `tag.set` at the slot's path with the same value (a bitmap's `\"bitm:name\"` or null, a colour's `\"#aarrggbb\"`, `\"#rrggbb\"` or `{rgba}`, a vector's four numbers), one undo step, refused as tag.set refuses (a read-only tag, a tag of the wrong group, a value that does not fit). Returns the slot as shader.read lists it",
    r#"{"tag":"string|integer","slot":"{kind: bitmap|colour|vector, index: integer}","value":"as tag.set takes for the field"}"#,
    SLOT,
    r##"{"tag":"shad:levels\\test\\shaders\\floor","slot":{"kind":"colour","index":0},"value":"#ffff0000"}"##,
);
const PREVIEW: MethodDef = def(
    m::SHADER_PREVIEW,
    "Draw a shader alone through the native renderer, the viewport's Game mode with no game: on a sphere (the default), a flat square, or an object tag's model in its rest pose, read with the document's edits, written to a PNG outside Git. `passes_drawn` counts the passes drawn; each layer whose passes are left out is in `refusals` with its pass count and why (a program that does not compile, a missing object-function input, fog, a view constant the editor does not give); `time` is the preview clock, in seconds. On an object the shader is drawn only on the faces of the model's materials that are it, and `coverage` says which `materials` (model material indices) and how many triangles of the default variant are `painted` of `total` (triangles, not the pixels `covered` counts). When no material is the shader, it is laid over every face: `materials` is empty and `test_shape` true. An object whose matching materials draw no triangle is REFUSED. `coverage` is null for a sphere, a quad and a Halo 1 shader. The layer plan applies supported pixel and vertex constant bindings at this time. `animation` lists the properties and their scalar values; `base` says why the base look does not draw, which the layers draw over. `lit` puts the Studio light on it as a level's lightmap would, the same for every picture; without it the material is drawn as in a level that has no lightmap. `not_shown` lists the slots whose value cannot change this picture, each with why: the lit surface and the unlit one are different programs that read different slots, and what is read where a lamp shines on it is never drawn. With no renderer the counts still answer and `png` is null",
    r#"{"tag":"string|integer","shape?":"sphere|quad|object","object?":"string|integer (the object tag, for shape object)","lit?":"boolean (default false; not with a rig)","rig?":"neutral (the quad seen square-on by an orthographic camera, lit by nothing, so swatches compare between cards; needs shape quad and a square size, default 256 by 256)","tile?":"number (rig neutral: world units across the quad, default 1, 0.01 to 1000)","size?":"[w, h] (default [320, 240], each 16 to 2048)","time?":"number (the preview clock in seconds, default 0)","out?":"string (a .png path outside Git)"}"#,
    r#"{"png":"string|null","width":"integer","height":"integer","covered":"integer","coverage":"{materials,painted,total,test_shape}|null","shape":"string","time":"number","animation":"[{index, value:number|null, no_value:string|null, drives:[string]}]","passes_drawn":"integer","refusals":"[{layer, passes, why}]","base":"string|null","unresolved":"[string]","lit":"boolean (false too when the material has no pass for a lit surface)","not_shown":"[{path, why}]","notes":"[string]","rig":"{id, lighting, projection, exposure, tile}|null","texels_per_wu":"number|null (the base map's width in texels over `tile`, with a rig)","sha256":"string|null (of the PNG)"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor","shape":"sphere","out":"$OUT/floor.png"}"#,
);

const CODE: MethodDef = def(
    m::SHADER_CODE,
    "The two programs of one pass of a shader as text, read with the document's edits: the vertex program (the world classification the preview draws) and the pixel program, each as its disassembly (`listing`), the WGSL the translator makes of it (`wgsl`) and the translator's `warnings`. `pass` counts the passes across the layers of the first level of detail, in layer order (default 0; `passes` is how many there are, `layer` and `pass_in_layer` where it sits); `implementation` picks one of the pass's implementations (default 0). A program that cannot be translated has its listing, a null `wgsl` and the refusal in `warnings` (a state program); one that does not decode has a null `listing` too. Nothing is written: the text is what the renderer is given, not a map edit",
    r#"{"tag":"string|integer","pass?":"integer (default 0)","implementation?":"integer (default 0)"}"#,
    r#"{"tag":"string","pass":"integer","passes":"integer","layer":"integer","pass_in_layer":"integer","pass_tag":"string|null","implementation":"integer","implementations":"integer","vertex":"{classification, listing: string|null, wgsl: string|null, warnings: [string]}","pixel":"{listing: string|null, wgsl: string|null, warnings: [string]}"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor","pass":0}"#,
);

const OVERRIDE: MethodDef = def(
    m::SHADER_OVERRIDE,
    "Read or edit the WGSL of one pass's program, the text an override of the game's renderer would replace (slice S5). `base` is the pass's vertex and pixel programs linked into one module with `vs_main` and `fs_main`, translated with default options (the game's own program carries the draw's options, so `render.dump` is the exact start for a push); with no `text` the draft is read (null when none), with a string it is set, with null it is discarded. `check` is the draft as the game parses it (naga: parse, validation and the two entry points), with the line and column of a compile error, or null with no draft. `pushed` lists the overrides sent from this draft with their state (queued, sent, loaded, refused with `why`, reverting). A draft is kept in the editor only: it changes how our renderer draws, is never written into a map, and is not a tag edit",
    r#"{"tag":"string|integer","pass?":"integer (default 0)","implementation?":"integer (default 0)","text?":"string|null (set or discard the draft)"}"#,
    r#"{"tag":"string","pass":"integer","implementation":"integer","base":"string|null","base_note":"string|null","text":"string|null","edited":"boolean","check":"null|{ok:true}|{ok:false, error, line:integer|null, column:integer|null}","pushed":"[{program, file, state, why:string|null}]"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor","text":"@vertex fn vs_main() ..."}"#,
);
const PUSH: MethodDef = def(
    m::SHADER_PUSH,
    "Send a pass's draft to the paired game as the override of one of its programs: the draft is checked here (a draft that does not parse is REFUSED with its line), written as `<program>_studio.wgsl` in `dir` (default the game's default override directory, on this machine) and the game is told to read the directory (`render.reload {dir}`) on the next frame of the link. `program` is one of the 16 hex digits `render.programs` lists; the editor cannot derive it, as the game's id hashes a key with draw-time options. Answers once queued; `shader.override`'s `pushed` has the game's answer (`loaded` when it lists the program; whether the program takes the text is `render.overrides`' `applied`, as the game compares its interface). Not paired, or a game without `render.reload`, ends as `refused`. The override changes the game's renderer only, never a map",
    r#"{"tag":"string|integer","pass?":"integer (default 0)","implementation?":"integer (default 0)","program":"string (16 hex digits)","dir?":"string (a directory the game reads)"}"#,
    r#"{"queued":"string (the file)","program":"string","dir":"string"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor","program":"00abcdef01234567"}"#,
);
const REVERT: MethodDef = def(
    m::SHADER_REVERT,
    "Remove the overrides pushed from a pass (or the one named by `program`): the file is deleted and the game told to read the directory again, so the program draws its translation. The draft stays. REFUSED for a program with no override pushed from here. Answers once queued; `shader.override`'s `pushed` loses the entry when the game no longer lists the program",
    r#"{"tag":"string|integer","pass?":"integer (default 0)","implementation?":"integer (default 0)","program?":"string (16 hex digits; default every override of the pass)"}"#,
    r#"{"queued":"[string] (the files)"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor"}"#,
);

/// The pass an override method names, checked to exist.
fn pass_key(app: &mut App, p: &P) -> Result<(Key, programs::PassCode), agent_proto::RpcError> {
    let tag = tag_fields::resolve(app, p)?;
    let pass = p.opt_usize("pass")?.unwrap_or(0);
    let implementation = p.opt_usize("implementation")?.unwrap_or(0);
    let code = app.shader_code(tag, pass, implementation).map_err(failed)?;
    Ok((Key { tag, pass, implementation }, code))
}

fn pushed_json(app: &App, key: &Key) -> Vec<Value> {
    app.shader_overrides
        .pushed_for(key)
        .into_iter()
        .map(|(id, p)| {
            json!({
                "program": overrides::program_text(id),
                "file": p.file.display().to_string(),
                "state": p.state.id(),
                "why": p.state.why(),
            })
        })
        .collect()
}

fn override_json(app: &App, key: &Key, code: &programs::PassCode) -> Value {
    let draft = app.shader_overrides.draft(key);
    let check = draft.map(|t| match overrides::check(t) {
        Ok(()) => json!({"ok": true}),
        Err(e) => json!({"ok": false, "error": e.message, "line": e.line, "column": e.column}),
    });
    json!({
        "tag": tag_name(app, key.tag),
        "pass": key.pass,
        "implementation": key.implementation,
        "base": code.linked.as_ref().ok(),
        "base_note": code.linked.as_ref().err(),
        "text": draft,
        "edited": draft.is_some_and(|d| code.linked.as_deref().ok() != Some(d)),
        "check": check,
        "pushed": pushed_json(app, key),
    })
}

fn override_call(app: &mut App, p: &P) -> Reply {
    let (key, code) = pass_key(app, p)?;
    // The params as sent: a null `text` discards the draft, where `P::get`
    // would read it as no `text` at all.
    match p.0.get("text") {
        None => {}
        Some(Value::Null) => {
            app.shader_overrides.discard(&key);
        }
        Some(Value::String(t)) => app.shader_overrides.set_draft(key, t.clone()),
        Some(_) => return Err(err(code::INVALID_PARAMS, "text: a string, or null to discard")),
    }
    Ok(override_json(app, &key, &code))
}

fn program_of(p: &P) -> Result<u64, agent_proto::RpcError> {
    let s = p.str("program")?;
    overrides::parse_program(s)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("program: {s:?} is not 16 hex digits")))
}

fn push_call(app: &mut App, p: &P) -> Reply {
    let (key, _) = pass_key(app, p)?;
    let program = program_of(p)?;
    let dir = match p.opt_str("dir")? {
        Some(d) => PathBuf::from(d),
        None => agent_proto::hot::default_override_dir(),
    };
    let file = app
        .shader_overrides
        .queue_push(key, program, &dir)
        .map_err(failed)?;
    Ok(json!({
        "queued": file.display().to_string(),
        "program": overrides::program_text(program),
        "dir": dir.display().to_string(),
    }))
}

fn revert_call(app: &mut App, p: &P) -> Reply {
    let (key, _) = pass_key(app, p)?;
    let programs: Vec<u64> = match p.opt_str("program")? {
        Some(_) => vec![program_of(p)?],
        None => app
            .shader_overrides
            .pushed_for(&key)
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    };
    if programs.is_empty() {
        return Err(failed("no override pushed from this pass".into()));
    }
    let mut files = Vec::new();
    for id in programs {
        if app.shader_overrides.pushed(id).is_some_and(|p| p.key != key) {
            return Err(failed(format!(
                "program {} carries the override of another pass",
                overrides::program_text(id)
            )));
        }
        let f = app.shader_overrides.queue_revert(id).map_err(failed)?;
        files.push(f.display().to_string());
    }
    Ok(json!({ "queued": files }))
}

/// The provider: a GPU for the previews, held between calls.
#[derive(Default)]
pub struct Shader {
    gpu: Option<Result<Gpu, String>>,
}

fn failed(e: String) -> agent_proto::RpcError {
    err(code::REFUSED, e)
}

/// A `tag:` name as the Tags tool writes it, or null.
fn tag_name(app: &App, id: TagId) -> Value {
    if id == TagId::NULL {
        return Value::Null;
    }
    let doc = app.shown_tags();
    doc.tag(id).map_or(Value::Null, |t| {
        json!(format!("{}:{}", tags::defs::fourcc_text(t.group), t.name))
    })
}

/// One slot as `shader.read` lists it.
pub(crate) fn slot_json(app: &App, tag: TagId, s: &Slot) -> Value {
    let path = s.path();
    let doc = app.shown_tags();
    let value = tag_api::resolve(doc, tag, &path)
        .map(|(at, _, f)| tag_api::value(doc, tag, at, &f))
        .unwrap_or(Value::Null);
    let mut out = json!({
        "kind": s.kind.id(),
        "index": s.index,
        "path": path,
        "label": s.label(),
        "value": value,
        "used_by": s.used_by.iter().map(model::UsedBy::json).collect::<Vec<_>>(),
    });
    match s.value {
        SlotValue::Bitmap { bitmap, image } => {
            out["bitmap"] = tag_name(app, bitmap);
            out["image"] = json!(image);
        }
        SlotValue::Colour(c) => out["hex"] = json!(format!("#{c:08x}")),
        SlotValue::Vector(v) => out["vector"] = json!(v),
    }
    out
}

fn read_json(app: &App, r: &ShaderRead, time: f64) -> Value {
    let values = r.values_at(time);
    let slots = |k: SlotKind| -> Vec<Value> {
        r.slots(k).iter().map(|s| slot_json(app, r.tag, s)).collect()
    };
    let used_by = |k: SlotKind| -> Vec<Value> {
        r.slots(k)
            .iter()
            .map(|s| json!(s.used_by.iter().map(model::UsedBy::json).collect::<Vec<_>>()))
            .collect()
    };
    let doc = app.shown_tags();
    json!({
        "tag": tag_name(app, r.tag),
        "template": tag_name(app, r.template),
        "lod": r.lod,
        "lods": r.lods,
        "bitmaps": slots(SlotKind::Bitmap),
        "colours": slots(SlotKind::Colour),
        "vectors": slots(SlotKind::Vector),
        "time": time,
        "clock_length": r.clock_length(),
        "animations": r.animations.iter().zip(&values).map(|(a, v)| json!({
            "index": a.index,
            "input": a.input.map(|s| doc.string(s).map_or_else(|| json!(s), |t| json!(t))),
            "period": a.period,
            "function_bytes": a.function_bytes,
            "path": a.path(),
            "drives": a.drives,
            "kinds": a.kinds,
            "refusal": a.refusal(),
            "value": v.as_ref().ok(),
            "no_value": v.as_ref().err(),
        })).collect::<Vec<_>>(),
        "passes": r.passes.iter().map(|(l, n)| (l.to_string(), json!(n))).collect::<serde_json::Map<_, _>>(),
        "used_by": {
            "bitmap": used_by(SlotKind::Bitmap),
            "colour": used_by(SlotKind::Colour),
            "vector": used_by(SlotKind::Vector),
        },
        "names_known": r.names_known,
        "names": (!r.names_known).then_some(model::NAMES_NOT_READ),
        "read_only": r.read_only,
        "refusals": r.problems,
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let tag = tag_fields::resolve(app, p)?;
    let time = clock(p)?;
    let r = app.shader_read(tag).map_err(failed)?;
    Ok(read_json(app, &r, time))
}

/// The slot `shader.set` names.
fn slot_of(p: &P) -> Result<(SlotKind, usize), agent_proto::RpcError> {
    let bad = || err(code::INVALID_PARAMS, "slot: {kind: bitmap|colour|vector, index}");
    let s = p.get("slot").filter(|s| s.is_object()).ok_or_else(bad)?;
    let kind = s
        .get("kind")
        .and_then(Value::as_str)
        .and_then(SlotKind::from_id)
        .ok_or_else(bad)?;
    let index = s
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|i| usize::try_from(i).ok())
        .ok_or_else(bad)?;
    Ok((kind, index))
}

fn set(app: &mut App, p: &P) -> Reply {
    let tag = tag_fields::resolve(app, p)?;
    let (kind, index) = slot_of(p)?;
    let before = app.shader_read(tag).map_err(failed)?;
    let n = before.slots(kind).len();
    if index >= n {
        return Err(err(
            code::INVALID_PARAMS,
            format!("the shader has {n} {} slots", kind.id()),
        ));
    }
    // tag.set itself: the same path, value, refusals and undo step.
    let path = kind.path(index);
    let value = p.get("value").cloned().unwrap_or(Value::Null);
    let action = tag_api::set_field(app.shown_tags(), tag, &path, &value)
        .map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
    tag_fields::perform(app, action)?;
    let after = app.shader_read(tag).map_err(failed)?;
    let s = after
        .slots(kind)
        .get(index)
        .ok_or_else(|| failed(format!("{} {index} did not read back", kind.id())))?;
    Ok(slot_json(app, tag, s))
}

/// The preview clock's time in seconds: `time`, default 0, finite and 0
/// to 86400.
pub(super) fn clock(p: &P) -> Result<f64, agent_proto::RpcError> {
    let t = p.opt_f32("time")?.unwrap_or(0.0);
    if (0.0..=86_400.0).contains(&t) {
        Ok(f64::from(t))
    } else {
        Err(err(code::INVALID_PARAMS, "time is 0 to 86400 seconds"))
    }
}

/// The picture's size: `[w, h]`, each 16 to 2048.
pub(super) fn size(p: &P) -> Result<[u32; 2], agent_proto::RpcError> {
    let Some(v) = p.get("size").filter(|v| !v.is_null()) else {
        return Ok([320, 240]);
    };
    match v.as_array().map(Vec::as_slice) {
        Some([w, h]) => match (w.as_u64(), h.as_u64()) {
            (Some(w), Some(h)) if (16..=2048).contains(&w) && (16..=2048).contains(&h) => {
                Ok([w as u32, h as u32])
            }
            _ => Err(err(code::INVALID_PARAMS, "size is [w, h], each 16 to 2048")),
        },
        _ => Err(err(code::INVALID_PARAMS, "size is [w, h]")),
    }
}

/// The rig `shader.preview` names and the size it draws at: the neutral rig
/// is square, so its default is 256 by 256 and a non-square size is refused.
fn rig_of(p: &P) -> Result<Option<(Rig, [u32; 2])>, agent_proto::RpcError> {
    let Some(name) = p.opt_str("rig")? else {
        if p.has("tile") {
            return Err(err(code::INVALID_PARAMS, "tile: only with rig neutral"));
        }
        return Ok(None);
    };
    if name != "neutral" {
        return Err(err(code::INVALID_PARAMS, format!("rig: neutral, not {name:?}")));
    }
    let tile = p.opt_f32("tile")?.unwrap_or(1.0);
    if !(0.01..=1000.0).contains(&tile) {
        return Err(err(code::INVALID_PARAMS, "tile: 0.01 to 1000 world units"));
    }
    let size = if p.has("size") { size(p)? } else { [256, 256] };
    if size[0] != size[1] {
        return Err(err(code::INVALID_PARAMS, "size: the neutral rig is square"));
    }
    Ok(Some((Rig::Neutral { tile }, size)))
}

/// The shape `shader.preview` names.
pub(super) fn shape_of(app: &mut App, p: &P) -> Result<Shape, agent_proto::RpcError> {
    match p.opt_str("shape")?.unwrap_or("sphere") {
        "sphere" => Ok(Shape::Sphere),
        "quad" | "square" => Ok(Shape::Quad),
        "object" => {
            let want = p
                .get("object")
                .cloned()
                .ok_or_else(|| err(code::INVALID_PARAMS, model::NO_OBJECT))?;
            let id = tag_api::lookup(app.shown_tags(), &want)
                .map_err(|e| err(code::INVALID_PARAMS, format!("object: {e}")))?;
            Ok(Shape::Object(id))
        }
        other => Err(err(
            code::INVALID_PARAMS,
            format!("shape: sphere, quad or object, not {other:?}"),
        )),
    }
}

/// `shader.preview`'s `coverage`: what of an object's model the shader is
/// drawn on, or null off an object. `test_shape`: no material of the model
/// is the shader, so it lies over every face.
pub(super) fn coverage_json(c: Option<&Coverage>) -> Value {
    c.map_or(Value::Null, |c| {
        json!({
            "materials": c.materials,
            "painted": c.painted,
            "total": c.total,
            "test_shape": !c.isolated(),
        })
    })
}

fn program_json(p: &ProgramCode) -> Value {
    json!({"listing": p.listing, "wgsl": p.wgsl, "warnings": p.warnings})
}

fn read_code(app: &mut App, p: &P) -> Reply {
    let tag = tag_fields::resolve(app, p)?;
    let pass = p.opt_usize("pass")?.unwrap_or(0);
    let implementation = p.opt_usize("implementation")?.unwrap_or(0);
    let c = app
        .shader_code(tag, pass, implementation)
        .map_err(failed)?;
    let mut vertex = program_json(&c.vertex);
    vertex["classification"] = json!(programs::VERTEX_CLASSIFICATION);
    Ok(json!({
        "tag": tag_name(app, tag),
        "pass": c.pass,
        "passes": c.passes,
        "layer": c.layer,
        "pass_in_layer": c.pass_in_layer,
        "pass_tag": tag_name(app, c.pass_tag),
        "implementation": c.implementation,
        "implementations": c.implementations,
        "vertex": vertex,
        "pixel": program_json(&c.pixel),
    }))
}

impl Shader {
    fn preview(&mut self, app: &mut App, p: &P) -> Reply {
        let tag = tag_fields::resolve(app, p)?;
        let shape = shape_of(app, p)?;
        let rig = rig_of(p)?;
        if rig.is_some() && shape != Shape::Quad {
            return Err(err(code::INVALID_PARAMS, "rig: neutral draws the quad: shape quad"));
        }
        let size = match rig {
            Some((_, s)) => s,
            None => size(p)?,
        };
        let rig = rig.map(|(r, _)| r);
        let lit = p.bool("lit")?;
        if lit && rig.is_some() {
            return Err(err(code::INVALID_PARAMS, "lit: the neutral rig is lit by nothing"));
        }
        let time = clock(p)?;
        let setting = Setting { shape, time, rig, light: lit.then(|| model::picture_light(shape)) };
        // A tag of one of Halo 1's nine groups answers with its family's look.
        if let Some(group) = super::h1_shaders::tag_group(app, tag) {
            let mut answer = super::h1_shaders::preview(app, tag, group, shape.id(), time);
            answer["coverage"] = Value::Null;
            return Ok(answer);
        }
        let read = app.shader_read(tag).map_err(failed)?;
        let out = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => {
                let stem = tag_name(app, tag)
                    .as_str()
                    .and_then(|n| n.rsplit(['\\', '/', ':']).next())
                    .unwrap_or("shader")
                    .to_owned();
                studio_proto::output_dir()
                    .join("shader")
                    .join(format!("{stem}_{}.png", shape.id()))
            }
        };
        super::docs::outside_git(&out)?;
        let gpu = self
            .gpu
            .get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}")));
        let mut notes = Vec::new();
        let coverage;
        let base_texels;
        let was_lit;
        let (png, width, height, covered_px, passes) = match gpu {
            Ok(g) => {
                let pic = app
                    .shader_picture(&g.device, &g.queue, &read, setting, size)
                    .map_err(failed)?;
                if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir)
                        .map_err(|e| failed(format!("{}: {e}", dir.display())))?;
                }
                crate::headless::write_png(&out, &pic.rgba, pic.width, pic.height)
                    .map_err(|e| failed(format!("{}: {e:#}", out.display())))?;
                let c = covered(&pic.rgba, model::BACKGROUND);
                was_lit = pic.lit;
                coverage = pic.coverage;
                base_texels = pic.base_texels;
                (
                    json!(out.display().to_string()),
                    pic.width,
                    pic.height,
                    c,
                    pic.passes,
                )
            }
            Err(e) => {
                notes.push(format!("no renderer here: {e}"));
                let preview = app.shader_preview_in(tag, setting).map_err(failed)?;
                was_lit = preview.lit;
                base_texels = preview.base_texels;
                let draws = scenario_edit::native_view::preview::material_draws(&preview);
                coverage = preview.coverage;
                (Value::Null, 0, 0, 0, model::PreviewPasses::of(&read, &draws))
            }
        };
        let mut answer = passes.json();
        answer["png"] = png;
        answer["width"] = json!(width);
        answer["height"] = json!(height);
        answer["covered"] = json!(covered_px);
        answer["coverage"] = coverage_json(coverage.as_ref());
        answer["shape"] = json!(shape.id());
        answer["time"] = json!(time);
        answer["animation"] = json!(
            read.animations
                .iter()
                .zip(read.values_at(time))
                .map(|(a, v)| json!({
                    "index": a.index,
                    "value": v.as_ref().ok(),
                    "no_value": v.as_ref().err(),
                    "drives": a.drives,
                }))
                .collect::<Vec<_>>()
        );
        if lit && !was_lit {
            notes.push("the material has no pass for a lit surface, so it is drawn unlit".to_owned());
        }
        answer["lit"] = json!(was_lit);
        answer["not_shown"] = json!(
            read.all_unseen(was_lit)
                .iter()
                .map(|(slot, why)| json!({"path": slot.path(), "why": why}))
                .collect::<Vec<_>>()
        );
        answer["notes"] = json!(notes);
        answer["rig"] = match rig {
            Some(r @ Rig::Neutral { tile }) => json!({
                "id": r.id(),
                "lighting": "flat",
                "projection": "ortho, square-on, image up +y",
                "exposure": 1.0,
                "tile": tile,
            }),
            None => Value::Null,
        };
        answer["texels_per_wu"] = match (rig, base_texels) {
            (Some(Rig::Neutral { tile }), Some([w, _])) => json!(f64::from(w) / f64::from(tile)),
            _ => Value::Null,
        };
        answer["sha256"] = match answer["png"].as_str() {
            Some(path) => std::fs::read(path)
                .map(|bytes| json!(sha256_hex(&bytes)))
                .map_err(|e| failed(format!("{path}: {e}")))?,
            None => Value::Null,
        };
        Ok(answer)
    }
}

impl Provider for Shader {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET, PREVIEW, CODE, OVERRIDE, PUSH, REVERT]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::SHADER_READ => read(app, &p),
            m::SHADER_SET => set(app, &p),
            m::SHADER_PREVIEW => self.preview(app, &p),
            m::SHADER_CODE => read_code(app, &p),
            m::SHADER_OVERRIDE => override_call(app, &p),
            m::SHADER_PUSH => push_call(app, &p),
            m::SHADER_REVERT => revert_call(app, &p),
            _ => return None,
        })
    }
}

/// The lower-case hex SHA-256 of `bytes`.
pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}
