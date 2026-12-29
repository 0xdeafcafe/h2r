//! `asset.new` for a vehicle, a weapon or a skybox, and what its pages do:
//! `asset.documents`, `asset.open`, `asset.state`, `asset.set`, `asset.step`,
//! `asset.mend`, the concept, the model and the marks
//! (docs/apps/studio/new-asset-flow.md). Every method runs what the page's
//! button runs, and is one undo step of the asset's tab.
//!
//! A picture of the game goes to an image maker only from a press in the
//! window, so the picture methods here refuse while one is a reference.

use std::path::Path;

use asset_flow::{Hurt, Start, State, Step, StepId};
use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::asset_docs::{Comparison, TRIES, kind_of, kind_word, step_of, step_word};
use crate::app::shell::{Doc, Page};

/// The `asset.*` provider of the new asset flow.
pub struct AssetFlowApi;

const STATE: &str = r#"{"id":"integer","package":"string","name":"string","kind":"vehicle|weapon|skybox","tab":"string (its key, for doc.open)","step":"string (the page shown)","unsaved":"boolean","asset":"object (the whole document, as assets/<name>/asset.yaml has it)","steps":"[{step,words,state:done|missing|can_wait|borrowed,from,parts:[{name,state,from}],faults:[{words,why,stops,mends}]}]","model":"{triangles,materials,joined,off_ground,holes}|null","model_fault":"string|null","pictures":"[integer] (image jobs that run)","building":"{words,done}|null (the model AI builds)","refused":"string|null (why the last thing asked for was not done)","try_off":"string|null (why it can't go in a level)"}"#;

const METHODS: &[MethodDef] = &[
    def(
        "asset.documents",
        "The assets of the local packages (File > New > Asset): a vehicle, weapon or skybox each with its package, name and kind, whether it is open (`id`), and why one does not read",
        "{}",
        r#"{"assets":"[{package,name,kind,id,why}]"}"#,
        "{}",
    ),
    def(
        "asset.open",
        "Open a saved asset in its tab, on the first step that is missing. Answers its state",
        r#"{"package":"string","name":"string"}"#,
        STATE,
        r#"{"package":"mine","name":"farm_truck"}"#,
    ),
    def(
        "asset.state",
        "An open asset (the one in front without `id`): the document, every step's state, what is missing with whether asset.mend puts it right, and what was measured of the model",
        r#"{"id?":"integer"}"#,
        STATE,
        "{}",
    ),
    def(
        "asset.set",
        "Set any field of the asset's document by its path (`concept.words`, `materials.paint.look`, `physics.marks.driver.at`): an entry of a list by its number, name or `when`, `+` for a new one, null to take one out. One undo step. Refused when the document would not hold together",
        r#"{"id?":"integer","field":"string (the path, dots between)","value":"any"}"#,
        r#"{"id":"integer","field":"string","value":"any (as it was kept)"}"#,
        r#"{"field":"concept.words","value":"a farm truck with a flat bed"}"#,
    ),
    def(
        "asset.step",
        "Show a step's page: concept, model, materials, physics, damage, effects, sounds or try_it; the next one that is missing without `step`. Answers the asset's state",
        r#"{"id?":"integer","step?":"string"}"#,
        STATE,
        r#"{"step":"model"}"#,
    ),
    def(
        "asset.mend",
        "Put right everything a step's Mend buttons can: cut the model down, part the wheels, put marks and ways in. `mended` is how many",
        r#"{"id?":"integer","step":"string"}"#,
        r#"{"mended":"integer","left":"[string] (the faults that are left)"}"#,
        r#"{"step":"model"}"#,
    ),
    def(
        "asset.save",
        "Save the asset in its package, as Save on its tab does",
        r#"{"id?":"integer"}"#,
        r#"{"id":"integer","file":"string (in the package)"}"#,
        "{}",
    ),
    def(
        "asset.like",
        "Add a reference to the concept: `thing`, a vehicle or weapon of the game by its address (`vehi:path`), or `path`, a picture of your own, which is copied into the package. Its picture is not sent anywhere until pictures are asked for, and one of the game's only by the owner's press",
        r#"{"id?":"integer","thing?":"string","path?":"string"}"#,
        r#"{"like":"[string]"}"#,
        r#"{"thing":"vehi:objects\\vehicles\\warthog\\warthog"}"#,
    ),
    def(
        "asset.pictures",
        "Make concept pictures from the words and references, four side by side without `count`; `like` a picture's number makes more like that one. They land in concept.tries, and asset.state has the jobs in `pictures`. Refused while a reference is a picture of the game: the owner's press sends that",
        r#"{"id?":"integer","count?":"integer (1 to 4)","like?":"integer"}"#,
        r#"{"jobs":"[integer]"}"#,
        "{}",
    ),
    def(
        "asset.pick",
        "Pick the concept picture the rest is made from, by its number in concept.tries",
        r#"{"id?":"integer","picture":"integer"}"#,
        r#"{"picked":"integer"}"#,
        r#"{"picture":0}"#,
    ),
    def(
        "asset.concept.draw",
        "Open a blank Picture canvas for the concept, or return to its existing drawing. Save in Picture, then import the returned file as the concept",
        r#"{"id?":"integer"}"#,
        r#"{"tag":"string","path":"string"}"#,
        "{}",
    ),
    def(
        "asset.picture.own",
        "Bring in a picture as the picked concept, four-view model sheet or a material's colours. Set from_game for a picture generated using pictures of the game so it keeps that provenance",
        r#"{"id?":"integer","path":"string (a PNG or JPEG)","as?":"concept|sheet|material","material?":"string","from_game?":"boolean"}"#,
        r#"{"picture":"string (in the package)"}"#,
        r#"{"path":"$OUT/own.png"}"#,
    ),
    def(
        "asset.sheet",
        "Make the model sheet (left, front, top, back) from the picked concept. It lands in concept.sheet",
        r#"{"id?":"integer"}"#,
        r#"{"job":"integer"}"#,
        "{}",
    ),
    def(
        "asset.scale",
        "Say how long one line across the sheet's left view really is: `from` and `to` in the sheet's pixels, `metres` between them. Answers the whole thing's length",
        r#"{"id?":"integer","from":"[x,y]","to":"[x,y]","metres":"number"}"#,
        r#"{"length":"number (metres)"}"#,
        r#"{"from":[40,60],"to":[240,60],"metres":4.6}"#,
    ),
    def(
        "asset.model.file",
        "Import the model from a mesh file (glTF or OBJ), at the size the file says. The file is copied into the package",
        r#"{"id?":"integer","path":"string"}"#,
        STATE,
        r#"{"path":"$OUT/truck.obj"}"#,
    ),
    def(
        "asset.model.shape",
        "Change the model that is there: `turn` it a quarter round, take loose pieces `apart` into parts, `split` one part off what it is joined to, or `cut` it down to a number of triangles. One of them. A model that does not go that low is left as it is, and the refusal says how low it goes",
        r#"{"id?":"integer","turn?":"boolean","apart?":"boolean","split?":"string (a part)","cut?":"integer (triangles)"}"#,
        STATE,
        r#"{"turn":true}"#,
    ),
    def(
        "asset.marks.guess",
        "Put the wheels, seats, lift, muzzle and exhaust marks where the model's parts say they are: only what is missing, or with `again` all of them afresh",
        r#"{"id?":"integer","again?":"boolean"}"#,
        r#"{"marks":"[string]"}"#,
        "{}",
    ),
    def(
        "asset.view",
        "Read or change the asset tab's projection, comparison picture, Show triangles, See through and Missing only controls, and whether Concept shows its main picture or the four views",
        r#"{"id?":"integer","projection?":"perspective|orthographic","comparison?":"hidden|corner|beside","triangles?":"boolean","see_through?":"boolean","missing_only?":"boolean","concept?":"main|sheet","part?":"string|null"}"#,
        r#"{"projection":"perspective|orthographic","comparison":"hidden|corner|beside","triangles":"boolean","see_through":"boolean","missing_only":"boolean","concept":"main|sheet","part":"string|null"}"#,
        "{}",
    ),
    def(
        "asset.marks.copy",
        "Copy the drive settings, wheels, weight and seat marks from another vehicle",
        r#"{"id?":"integer","from":"vehicle tag address"}"#,
        STATE,
        r#"{"from":"vehi:objects\\vehicles\\warthog\\warthog"}"#,
    ),
    def(
        "asset.damage.file",
        "Import a mesh file for a damage state. The asset previews that file at this damage state",
        r#"{"id?":"integer","state":"minor|medium|major|destroyed","path":"string"}"#,
        r#"{"file":"string (in the package)"}"#,
        r#"{"state":"minor","path":"$OUT/truck.obj"}"#,
    ),
    def(
        "asset.damage.preview",
        "Pick the damage state to show in the Damage and Try it pages",
        r#"{"id?":"integer","state":"new|minor|medium|major|destroyed"}"#,
        r#"{"state":"new|minor|medium|major|destroyed"}"#,
        r#"{"state":"minor"}"#,
    ),
    def(
        "asset.attachment.file",
        "Keep a package copy of a sound or effect file and assign it to the named event",
        r#"{"id?":"integer","step":"effects|sounds","when":"string","path":"string"}"#,
        r#"{"file":"string (in the package)"}"#,
        r#"{"step":"sounds","when":"hit","path":"$OUT/hit.wav"}"#,
    ),
    def(
        "asset.try",
        "Put the asset in the open level's draft as one undo step. A second Put replaces the vehicle in place. The first placement uses at in world units or the ground at the camera's aim",
        r#"{"id?":"integer","at?":"[x,y,z]"}"#,
        r#"{"placed":"string","tag":"integer"}"#,
        "{}",
    ),
];

impl Provider for AssetFlowApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        METHODS.iter().any(|m| m.name == method).then(|| run(app, method, &P(params)))
    }
}

fn no(why: impl std::fmt::Display) -> agent_proto::RpcError {
    err(code::REFUSED, why.to_string())
}

fn bad(why: impl std::fmt::Display) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why.to_string())
}

/// `asset.new` with a kind of this flow: made in `package`, else the edit
/// target, and opened.
pub(super) fn make(app: &mut App, p: &P) -> Reply {
    let word = p.str("kind")?;
    let kind = kind_of(word).ok_or_else(|| bad("kind is vehicle, weapon or skybox"))?;
    let name = p.str("name")?.to_owned();
    let package = match p.opt_str("package")? {
        Some(package) => package.to_owned(),
        None => crate::app::package_doc::target(&app.data_root()).ok_or_else(|| no("No package is open to put it in: name one in `package`"))?,
    };
    let start = p.opt_str("from")?.map_or(Start::Scratch, |from| Start::From(from.to_owned()));
    let id = app.asset_make(&package, &name, kind, start).map_err(no)?;
    state(app, id)
}

/// The asset `id` says, else the one in front.
fn which(app: &App, p: &P) -> Result<u64, agent_proto::RpcError> {
    if let Some(id) = p.opt_u64("id")? {
        return app.asset_docs.get(id).map(|o| o.id).map_err(bad);
    }
    match app.front_page() {
        Page::Doc(Doc::Asset(id)) => Ok(id),
        _ => Err(no("No asset is in front: give its id, or open one with asset.open")),
    }
}

fn step(word: &str) -> Result<asset_flow::StepId, agent_proto::RpcError> {
    step_of(word).ok_or_else(|| bad("step is concept, model, materials, physics, damage, effects, sounds or try_it"))
}

fn point(p: &P, key: &str) -> Result<[f32; 2], agent_proto::RpcError> {
    let at = p.get(key).and_then(Value::as_array).map(Vec::as_slice);
    match at {
        Some([x, y]) if x.is_number() && y.is_number() => Ok([x, y].map(|v| v.as_f64().unwrap_or_default() as f32)),
        _ => Err(bad(format!("{key} is [x, y] in the sheet's pixels"))),
    }
}

fn flag(p: &P, key: &str) -> Result<Option<bool>, agent_proto::RpcError> {
    p.get(key).map(|v| v.as_bool().ok_or_else(|| bad(format!("{key} is true or false")))).transpose()
}

fn hurt(word: &str) -> Result<Hurt, agent_proto::RpcError> {
    serde_json::from_value(json!(word)).map_err(|_| bad("Choose minor, medium, major or destroyed"))
}

fn run(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        "asset.documents" => return Ok(list(app)),
        "asset.open" => {
            let id = app.asset_open(p.str("package")?, p.str("name")?).map_err(no)?;
            return state(app, id);
        }
        _ => {}
    }
    let id = which(app, p)?;
    match method {
        "asset.state" => state(app, id),
        "asset.set" => {
            let field = p.str("field")?;
            let value = p.get("value").cloned().unwrap_or(Value::Null);
            let next = asset_flow::set::set(app.asset_docs.get(id).map_err(no)?.asset(), field, value).map_err(bad)?;
            app.asset_edit(id, &format!("Set {field}"), None, next).map_err(no)?;
            let kept = asset_flow::set::get(app.asset_docs.get(id).map_err(no)?.asset(), field);
            Ok(json!({"id": id, "field": field, "value": kept}))
        }
        "asset.step" => {
            let to = match p.opt_str("step")? {
                Some(word) => step(word)?,
                None => app.asset_docs.get(id).map_err(no)?.next_missing(),
            };
            app.asset_step(id, to).map_err(no)?;
            state(app, id)
        }
        "asset.mend" => {
            let at = step(p.str("step")?)?;
            let mended = app.asset_mend_all(id, at).map_err(no)?;
            let all = app.asset_docs.get(id).map_err(no)?.steps();
            let left: Vec<String> = all.into_iter().filter(|s| s.id == at).flat_map(|s| s.faults).map(|f| f.words).collect();
            Ok(json!({"mended": mended, "left": left}))
        }
        "asset.save" => {
            app.asset_save(id).map_err(no)?;
            Ok(json!({"id": id, "file": app.asset_docs.get(id).map_err(no)?.asset().file()}))
        }
        "asset.like" => {
            match (p.opt_str("thing")?, p.opt_str("path")?) {
                (Some(thing), None) => app.asset_like(id, thing.to_owned()),
                (None, Some(path)) => app.asset_like_file(id, Path::new(path)),
                _ => return Err(bad("give `thing` or `path`, one of them")),
            }
            .map_err(no)?;
            Ok(json!({"like": app.asset_docs.get(id).map_err(no)?.asset().concept.like}))
        }
        "asset.pictures" => {
            let count = p.opt_usize("count")?.unwrap_or(TRIES);
            if !(1..=TRIES).contains(&count) {
                return Err(bad(format!("count is 1 to {TRIES}")));
            }
            let jobs = app.asset_pictures(id, count, p.opt_usize("like")?, false).map_err(no)?;
            Ok(json!({"jobs": jobs}))
        }
        "asset.pick" => {
            let n = p.opt_usize("picture")?.ok_or_else(|| bad("say which picture, by its number"))?;
            if n >= app.asset_docs.get(id).map_err(no)?.asset().concept.tries.len() {
                return Err(bad(format!("there is no picture {n}")));
            }
            app.asset_change(id, "Pick a concept", |a| a.concept.picked = Some(n)).map_err(no)?;
            app.asset_docs.get_mut(id).map_err(no)?.looks_at = n;
            Ok(json!({"picked": n}))
        }
        "asset.concept.draw" => {
            let (tag, path) = app.asset_draw_concept(id).map_err(no)?;
            Ok(json!({"tag":tag, "path":path}))
        }
        "asset.picture.own" => {
            let path = Path::new(p.str("path")?);
            let from_game = flag(p, "from_game")?.unwrap_or_default();
            let kept = match p.opt_str("as")?.unwrap_or("concept") {
                "concept" => {
                    let n = app.asset_import_picture(id, path, from_game).map_err(no)?;
                    app.asset_docs.get(id).map_err(no)?.asset().concept.tries[n].picture.clone()
                }
                "sheet" => app.asset_import_sheet(id, path, from_game).map_err(no)?,
                "material" => app.asset_colour(id, p.str("material")?, path).map_err(no)?,
                _ => return Err(bad("as is concept, sheet or material")),
            };
            Ok(json!({"picture": kept}))
        }
        "asset.sheet" => Ok(json!({"job": app.asset_sheet(id, false).map_err(no)?})),
        "asset.scale" => {
            let metres = p.opt_f32("metres")?.ok_or_else(|| bad("say how many metres it is"))?;
            let length = app.asset_scale(id, point(p, "from")?, point(p, "to")?, metres).map_err(no)?;
            Ok(json!({"length": length}))
        }
        "asset.model.file" => {
            app.asset_model_file(id, Path::new(p.str("path")?)).map_err(no)?;
            state(app, id)
        }
        "asset.model.shape" => {
            let on = |key: &str| p.get(key).and_then(Value::as_bool) == Some(true);
            match (on("turn"), on("apart"), p.opt_str("split")?, p.opt_usize("cut")?) {
                (true, false, None, None) => app.asset_model_turned(id),
                (false, true, None, None) => app.asset_apart(id).map(drop),
                (false, false, Some(part), None) => app.asset_split(id, part),
                (false, false, None, Some(most)) => app.asset_cut(id, most),
                _ => return Err(bad("give one of turn, apart, split and cut")),
            }
            .map_err(no)?;
            state(app, id)
        }
        "asset.marks.guess" => {
            let again = p.get("again").and_then(Value::as_bool) == Some(true);
            app.asset_guess(id, again).map_err(no)?;
            let marks: Vec<String> = app.asset_docs.get(id).map_err(no)?.asset().physics.marks.iter().map(|m| m.name.clone()).collect();
            Ok(json!({"marks": marks}))
        }
        "asset.view" => {
            let perspective = match p.opt_str("projection")? {
                Some("perspective") => Some(true),
                Some("orthographic") => Some(false),
                None => None,
                Some(_) => return Err(bad("projection is perspective or orthographic")),
            };
            let (triangles, see_through, missing_only) = (flag(p, "triangles")?, flag(p, "see_through")?, flag(p, "missing_only")?);
            let comparison = p.opt_str("comparison")?
                .map(|word| Comparison::parse(word).ok_or_else(|| bad("comparison is hidden, corner or beside")))
                .transpose()?;
            let sheet = match p.opt_str("concept")? {
                Some("main") => Some(false),
                Some("sheet") => Some(true),
                None => None,
                Some(_) => return Err(bad("concept is main or sheet")),
            };
            let open = app.asset_docs.get_mut(id).map_err(no)?;
            if sheet == Some(true) && open.asset().concept.sheet.is_none() {
                return Err(no("There is no picture of the four views yet".into()));
            }
            let part = match p.get("part") {
                None => open.model_focus.clone(),
                Some(Value::Null) => None,
                Some(Value::String(name)) if open.asset().part(name).is_some() => Some(name.clone()),
                _ => return Err(bad("part must name one of the model's parts or be null")),
            };
            open.perspective = perspective.unwrap_or(open.perspective);
            open.show_triangles = triangles.unwrap_or(open.show_triangles);
            open.see_through = see_through.unwrap_or(open.see_through);
            open.missing_only = missing_only.unwrap_or(open.missing_only);
            open.sheet_shown = sheet.unwrap_or(open.sheet_shown);
            open.model_focus = part;
            open.model_comparison = comparison.unwrap_or(open.model_comparison);
            Ok(json!({
                "projection": if open.perspective { "perspective" } else { "orthographic" },
                "triangles": open.show_triangles, "see_through": open.see_through, "missing_only": open.missing_only,
                "concept": if open.sheet_shown && open.asset().concept.sheet.is_some() { "sheet" } else { "main" },
                "part": open.model_focus,
                "comparison": open.model_comparison.word(),
            }))
        }
        "asset.marks.copy" => {
            app.asset_marks_copy(id, p.str("from")?).map_err(no)?;
            state(app, id)
        }
        "asset.damage.file" => Ok(json!({
            "file": app.asset_damage_file(id, hurt(p.str("state")?)?, Path::new(p.str("path")?)).map_err(no)?
        })),
        "asset.damage.preview" => {
            let word = p.str("state")?;
            app.asset_damage_preview(id, if word == "new" { None } else { Some(hurt(word)?) }).map_err(no)?;
            Ok(json!({"state": word}))
        }
        "asset.attachment.file" => {
            let step = step(p.str("step")?)?;
            if !matches!(step, StepId::Effects | StepId::Sounds) {
                return Err(bad("step is effects or sounds"));
            }
            let file = app.asset_attachment_file(id, step, p.str("when")?, Path::new(p.str("path")?)).map_err(no)?;
            Ok(json!({"file": file}))
        }
        "asset.try" => {
            let tag = app.asset_try_at(id, p.opt_vec3("at")?).map_err(no)?;
            Ok(json!({"placed": app.asset_docs.get(id).map_err(no)?.title(), "tag": tag.0}))
        }
        _ => Err(bad(format!("no method {method}"))),
    }
}

fn list(app: &App) -> Value {
    let all: Vec<Value> = app
        .assets_there()
        .into_iter()
        .map(|a| {
            json!({
                "id": app.asset_docs.find(&a.package, &a.name).map(|o| o.id),
                "kind": a.kind.as_ref().ok().map(|k| kind_word(*k)),
                "why": a.kind.err(),
                "package": a.package,
                "name": a.name,
            })
        })
        .collect();
    json!({"assets": all})
}

fn state_words(state: &State) -> (&'static str, Option<&str>) {
    match state {
        State::Done => ("done", None),
        State::Missing => ("missing", None),
        State::CanWait => ("can_wait", None),
        State::Borrowed(from) => ("borrowed", Some(from)),
    }
}

fn step_json(step: &Step) -> Value {
    let (state, from) = state_words(&step.state);
    let parts: Vec<Value> = step
        .rows
        .iter()
        .map(|(name, s)| {
            let (state, from) = state_words(s);
            json!({"name": name, "state": state, "from": from})
        })
        .collect();
    let mends = |fix: &Option<asset_flow::Fix>| fix.as_ref().is_some_and(|f| !matches!(f, asset_flow::Fix::Go(_) | asset_flow::Fix::Paint(_)));
    let faults: Vec<Value> = step.faults.iter().map(|f| json!({"words": f.words, "why": f.why, "stops": f.stops, "mends": mends(&f.fix)})).collect();
    json!({"step": step_word(step.id), "words": step.id.words(), "state": state, "from": from, "parts": parts, "faults": faults})
}

fn state(app: &App, id: u64) -> Reply {
    let open = app.asset_docs.get(id).map_err(no)?;
    let asset = open.asset();
    let model = open.loaded().map(|l| {
        let f = l.facts(asset);
        json!({"triangles": f.triangles, "materials": f.materials, "joined": f.joined, "off_ground": f.off_ground, "holes": f.holes})
    });
    Ok(json!({
        "id": id,
        "package": open.package,
        "name": asset.name,
        "kind": kind_word(asset.kind),
        "tab": open.key(),
        "step": step_word(open.step),
        "unsaved": open.history.dirty(),
        "asset": serde_json::to_value(asset).map_err(no)?,
        "steps": open.steps().iter().map(step_json).collect::<Vec<_>>(),
        "model": model,
        "model_fault": open.model_fault(),
        "pictures": open.asked.iter().map(|a| a.job).collect::<Vec<_>>(),
        "building": app.asset_ai_work(id).map(|w| json!({"words": w.words, "done": w.done})),
        "refused": open.refused,
        "try_off": app.asset_try_off(id),
    }))
}
