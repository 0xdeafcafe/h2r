//! `path.*` (docs/tools/path-array/studio-path-tool.md): the Path tool of
//! the World as socket calls, the same functions the pointer and the panel
//! call (`app::path_tool`). A path is named by its id; its recipe is
//! `path_array::PathRecipe` as JSON, with the pieces beside it.

use path_array::{ControlPoint, PathRecipe};
use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::path_tool::{PathDoc, Piece, Placed, Preview, auto_handles};

type Failed = agent_proto::RpcError;

const TOOL: MethodDef = def(
    m::PATH_TOOL,
    "Hold the Path tool, pick a path or change the one in hand. `on` takes the tool or puts it away. `select` picks a placed path by id; \"\" picks none, a new path. `point` picks a control point. `picker` opens or closes the piece picker. `through`, `recipe` and `pieces` (as path.add takes them) change the path in hand: a new one waits for path.add or the panel's Place, a picked one is written at once as one undo step. Answers the tool's state; `off` says why the path in hand cannot be placed. NO_DOCUMENT with no open level, INVALID_PARAMS for an unknown path, point or field, REFUSED in Forge mode or when a write is",
    r#"{"on?":"boolean","select?":"string (a path's id; \"\" picks none)","point?":"integer","picker?":"boolean","through?":"[[x,y,z]]","smooth?":"boolean (default true)","recipe?":"object","pieces?":"[{block,palette?,length?}|{tag,block?,length?}]"}"#,
    r#"{"on":"boolean","selected":"string|null","point":"integer|null","picker":"boolean","recipe":"object","pieces":"[{block,palette,tag,length}]","count":"integer|null","length":"number|null","off":"string|null","paths":"[{id,recipe,pieces,placed,missing}]"}"#,
    r#"{"on":true}"#,
);

const LIST: MethodDef = def(
    m::PATH_LIST,
    "List the paths placed on the open level. Each has its id, its recipe (points, spacing and the rest), the pieces it repeats, its placements (`placed` [{block, index}], in order along the curve) and how many of them were deleted by hand (`missing`). NO_DOCUMENT with no open level",
    r#"{}"#,
    r#"{"paths":"[{id,recipe,pieces,placed,missing}]"}"#,
    r#"{}"#,
);

const PREVIEW: MethodDef = def(
    m::PATH_PREVIEW,
    "Fit a path and answer its placements without writing them. Takes what path.add does, or `id` and the changes path.set would make. Each placement has its position, `ypr` (degrees), scale and `stretch` (how much `scale_to_fit` asked for, which a placement cannot show). `budget` is what each block would hold and why it cannot; `off` is the first reason the path cannot be placed. NO_DOCUMENT with no open level, INVALID_PARAMS for a recipe that cannot be fitted",
    r#"{"id?":"string","through?":"[[x,y,z]]","smooth?":"boolean (default true)","recipe?":"object","pieces?":"[{block,palette?,length?}|{tag,block?,length?}]"}"#,
    r#"{"count":"integer","length":"number","placements":"[{block,palette,position,ypr,scale,stretch,distance}]","budget":"[{block,now,after,max,off}]","off":"string|null"}"#,
    r#"{"through":[[0,0,0],[6,0,0]],"pieces":[{"block":"weapons","palette":0}]}"#,
);

const ADD: MethodDef = def(
    m::PATH_ADD,
    "Repeat pieces along a curve as plain placements, one undo step. The curve is `through` ([[x, y, z]], a smooth curve through the points; straight with `smooth` false) or `recipe.points` ([{position, handle_in, handle_out, tilt, scale}], handles as offsets). `recipe` also takes closed, spacing ({mode: piece_length} | {mode: gap, gap} | {mode: count, count}), align (follow | upright), bank (degrees), start_offset, end_offset, scale_to_fit and offset ([right, up, forward]). `pieces` are palette items used in turn; a `length` left out is the model's. `id` names the path (default path-<n>). The recipe is kept beside the saved map (docs/tools/path-array/studio-path-tool.md). NO_DOCUMENT with no open level; INVALID_PARAMS for a recipe that cannot be fitted, an unknown field or a taken id; REFUSED when nothing fits, a block cannot grow or hold as many, or in Forge mode",
    r#"{"id?":"string","through?":"[[x,y,z]]","smooth?":"boolean (default true)","recipe?":"object","pieces":"[{block,palette?,length?}|{tag,block?,length?}]"}"#,
    r#"{"id":"string","recipe":"object","pieces":"[{block,palette,tag,length}]","placed":"[{block,index}]","missing":"integer"}"#,
    r#"{"through":[[0,0,0],[6,0,0]],"pieces":[{"block":"weapons","palette":0}]}"#,
);

const SET: MethodDef = def(
    m::PATH_SET,
    "Change a placed path and place its pieces again, one undo step. `recipe` changes the fields it gives and keeps the rest; `through` and `pieces` replace the curve and the pieces, as in path.add. The old pieces go and the new ones come in, so a piece moved by hand is put back on the curve. INVALID_PARAMS for an unknown path or field or a recipe that cannot be fitted; REFUSED as path.add, and the path stays as it was",
    r#"{"id":"string","through?":"[[x,y,z]]","smooth?":"boolean (default true)","recipe?":"object","pieces?":"[{block,palette?,length?}|{tag,block?,length?}]"}"#,
    r#"{"id":"string","recipe":"object","pieces":"[{block,palette,tag,length}]","placed":"[{block,index}]","missing":"integer"}"#,
    r#"{"id":"path-1","recipe":{"spacing":{"mode":"count","count":4}}}"#,
);

const REMOVE: MethodDef = def(
    m::PATH_REMOVE,
    "Remove a path and its pieces, one undo step. Undo brings back both, the recipe too. INVALID_PARAMS for an unknown path, REFUSED in Forge mode",
    r#"{"id":"string"}"#,
    r#"{"removed":"integer"}"#,
    r#"{"id":"path-1"}"#,
);

const BAKE: MethodDef = def(
    m::PATH_BAKE,
    "Forget a path's recipe and keep its pieces as plain placements. The scenario does not change, so it is no undo step and Undo does not bring the recipe back. INVALID_PARAMS for an unknown path",
    r#"{"id":"string"}"#,
    r#"{"kept":"integer"}"#,
    r#"{"id":"path-1"}"#,
);

pub struct PathApi;

impl Provider for PathApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![TOOL, LIST, PREVIEW, ADD, SET, REMOVE, BAKE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run = match method {
            m::PATH_TOOL => tool,
            m::PATH_LIST => list,
            m::PATH_PREVIEW => preview,
            m::PATH_ADD => add,
            m::PATH_SET => set,
            m::PATH_REMOVE => remove,
            m::PATH_BAKE => bake,
            _ => return None,
        };
        Some(super::scenario::open(app).map(|_| ()).and_then(|()| {
            app.desk_mut().paths_follow();
            // The palettes a piece's `tag` is looked up in.
            app.sync_tags();
            run(app, &p)
        }))
    }
}

fn invalid(why: impl Into<String>) -> Failed {
    err(code::INVALID_PARAMS, why)
}

fn refused(why: impl Into<String>) -> Failed {
    err(code::REFUSED, why)
}

/// Forge mode refuses a write before what it asks for is read.
fn writes(app: &App) -> Result<(), Failed> {
    app.desk().path_off().map_or(Ok(()), |why| Err(refused(why)))
}

// What a call gives.

const POINT_KEYS: [&str; 5] = ["position", "handle_in", "handle_out", "tilt", "scale"];

/// `base` with the fields `given` has. An unknown field is refused: a
/// spelling mistake would otherwise change nothing and say nothing.
fn recipe_over(base: &PathRecipe, given: &Value) -> Result<PathRecipe, Failed> {
    let given = given.as_object().ok_or_else(|| invalid("recipe: expected an object"))?;
    let mut all = recipe_json(base);
    for (k, v) in given {
        if k == "pieces" {
            return Err(invalid("recipe.pieces: give `pieces` beside the recipe"));
        }
        if !all.contains_key(k) {
            let takes: Vec<&str> = all.keys().map(String::as_str).collect();
            return Err(invalid(format!("recipe.{k}: no such field (it takes: {})", takes.join(", "))));
        }
        all.insert(k.clone(), v.clone());
    }
    for (i, point) in given.get("points").and_then(Value::as_array).into_iter().flatten().enumerate() {
        let unknown = point.as_object().and_then(|p| p.keys().find(|k| !POINT_KEYS.contains(&k.as_str())));
        if let Some(k) = unknown {
            return Err(invalid(format!("recipe.points[{i}].{k}: no such field (it takes: {})", POINT_KEYS.join(", "))));
        }
    }
    let mut recipe: PathRecipe =
        serde_json::from_value(Value::Object(all)).map_err(|e| invalid(format!("recipe: {e}")))?;
    recipe.pieces.clone_from(&base.pieces);
    Ok(recipe)
}

/// `recipe` as JSON without its pieces, which a call gives and gets beside it.
fn recipe_json(recipe: &PathRecipe) -> Map<String, Value> {
    match serde_json::to_value(recipe) {
        Ok(Value::Object(mut map)) => {
            map.remove("pieces");
            map
        }
        _ => Map::new(),
    }
}

/// `base` with the `recipe`, `through` and `pieces` of a call.
fn doc_over(app: &App, p: &P, mut base: PathDoc) -> Result<PathDoc, Failed> {
    if let Some(v) = p.get("recipe") {
        base.recipe = recipe_over(&base.recipe, v)?;
    }
    if let Some(v) = p.get("through") {
        if p.get("recipe").is_some_and(|r| r.get("points").is_some()) {
            return Err(invalid("give `through` or `recipe.points`, not both"));
        }
        let smooth = if p.has("smooth") { p.bool("smooth")? } else { true };
        let at = v.as_array().ok_or_else(|| invalid("through: expected [[x, y, z]]"))?;
        let mut points = Vec::with_capacity(at.len());
        for (i, v) in at.iter().enumerate() {
            let at: Vec<f64> = v.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
            let at: [f64; 3] = at.try_into().map_err(|_| invalid(format!("through[{i}]: expected [x, y, z], not {v}")))?;
            points.push(ControlPoint::corner(at));
        }
        for i in 0..points.len() {
            auto_handles(&mut points, i, base.recipe.closed, smooth);
        }
        base.recipe.points = points;
    }
    if let Some(v) = p.get("pieces") {
        let given = v.as_array().ok_or_else(|| invalid("pieces: expected a list of {block, palette?, length?} or {tag}"))?;
        (base.pieces, base.recipe.pieces) = (Vec::new(), Vec::new());
        for (i, v) in given.iter().enumerate() {
            let name = format!("pieces[{i}]");
            let item = super::place::item_from(app, v, &name)?;
            if item.tag.is_some() {
                return Err(invalid(format!("{name}.tag: no palette lists it yet: place one on the level, then a path repeats it")));
            }
            if item.like.is_some() {
                return Err(invalid(format!("{name}.like: a path repeats palette items, not copies of an entry")));
            }
            let (piece, mut spec) = app.desk().path_piece(item.block, item.palette.unwrap_or(0)).map_err(|why| invalid(format!("{name}: {why}")))?;
            if let Some(length) = v.get("length") {
                spec.length = length.as_f64().ok_or_else(|| invalid(format!("{name}.length: expected a number, not {length}")))?;
            }
            base.pieces.push(piece);
            base.recipe.pieces.push(spec);
        }
    }
    Ok(base)
}

/// Placed path `id`.
fn placed<'a>(app: &'a App, id: &str) -> Result<&'a Placed, Failed> {
    app.path_tool.find(id).ok_or_else(|| {
        let ids: Vec<&str> = app.path_tool.placed().iter().map(|p| p.id.as_str()).collect();
        let has = if ids.is_empty() { "none".to_owned() } else { ids.join(", ") };
        invalid(format!("no path {id:?} on this level (it has: {has})"))
    })
}

// What a call answers.

fn pieces_json(app: &App, doc: &PathDoc) -> Value {
    let one = |(piece, spec): (&Piece, &path_array::PieceSpec)| {
        let tag = app.desk().path_piece_tag(piece).and_then(|id| app.session.scenario()?.tags.get(&id)?.name.clone());
        json!({"block": super::params::block_name(piece.block), "palette": piece.palette, "tag": tag, "length": spec.length})
    };
    doc.pieces.iter().zip(&doc.recipe.pieces).map(one).collect()
}

fn path_json(app: &App, path: &Placed) -> Value {
    let doc = app.path_tool.doc_of(path);
    let entries: Vec<Value> =
        path.entries.iter().map(|(block, index)| json!({"block": super::params::block_name(*block), "index": index})).collect();
    json!({
        "id": path.id,
        "recipe": recipe_json(&doc.recipe),
        "pieces": pieces_json(app, doc),
        "placed": entries,
        "missing": path.missing,
    })
}

fn paths_json(app: &App) -> Value {
    app.path_tool.placed().iter().map(|p| path_json(app, p)).collect()
}

fn state(app: &mut App) -> Value {
    app.desk_mut().path_preview();
    let preview = app.path_tool.preview_made();
    let layout = preview.and_then(|p| p.layout.as_ref().ok());
    let (count, length) = (layout.map(|l| l.placements.len()), layout.map(|l| l.length));
    let off = preview.and_then(Preview::off).map(str::to_owned);
    let t = &app.path_tool;
    json!({
        "on": t.on,
        "selected": t.id,
        "point": t.point,
        "picker": t.picker.is_some(),
        "recipe": recipe_json(&t.doc.recipe),
        "pieces": pieces_json(app, &t.doc),
        "count": count,
        "length": length,
        "off": off,
        "paths": paths_json(app),
    })
}

// The calls.

fn tool(app: &mut App, p: &P) -> Reply {
    if p.has("on") {
        let on = p.bool("on")?;
        app.desk_mut().path_set_tool(on).map_err(refused)?;
    }
    if let Some(id) = p.opt_str("select")? {
        if !id.is_empty() {
            placed(app, id)?;
        }
        app.desk_mut().path_select((!id.is_empty()).then_some(id)).map_err(refused)?;
    }
    if p.has("through") || p.has("recipe") || p.has("pieces") {
        writes(app)?;
        let doc = doc_over(app, p, app.path_tool.doc.clone())?;
        if let Some(id) = app.path_tool.id.clone() {
            doc.layout().map_err(invalid)?;
            app.desk_mut().path_set(&id, doc).map_err(refused)?;
        } else {
            app.path_tool.doc = doc;
            app.path_tool.touch();
        }
        let n = app.path_tool.doc.recipe.points.len();
        app.path_tool.point = app.path_tool.point.filter(|i| *i < n);
    }
    if let Some(i) = p.opt_usize("point")? {
        let n = app.path_tool.doc.recipe.points.len();
        if i >= n {
            return Err(invalid(format!("point {i}: the path in hand has {n}")));
        }
        app.path_tool.point = Some(i);
    }
    if p.has("picker") {
        app.path_tool.picker = p.bool("picker")?.then_some(app.path_tool.doc.pieces.len());
    }
    Ok(state(app))
}

fn list(app: &mut App, _: &P) -> Reply {
    Ok(json!({"paths": paths_json(app)}))
}

fn preview(app: &mut App, p: &P) -> Reply {
    let (base, old) = match p.opt_str("id")? {
        Some(id) => {
            let path = placed(app, id)?;
            (app.path_tool.doc_of(path).clone(), path.entries.clone())
        }
        None => Default::default(),
    };
    let shown = app.desk().path_preview_of(doc_over(app, p, base)?, &old);
    let off = shown.off().map(str::to_owned);
    let layout = shown.layout.as_ref().map_err(|why| invalid(why.clone()))?;
    let placements: Vec<Value> = shown
        .puts()
        .iter()
        .zip(&layout.placements)
        .map(|(put, at)| {
            json!({
                "block": super::params::block_name(put.piece.block),
                "palette": put.piece.palette,
                "position": put.at,
                "ypr": put.ypr.map(f32::to_degrees),
                "scale": put.scale,
                "stretch": at.stretch,
                "distance": at.distance,
            })
        })
        .collect();
    let budget: Vec<Value> = shown
        .budget
        .iter()
        .map(|b| json!({"block": super::params::block_name(b.block), "now": b.now, "after": b.after, "max": b.max, "off": b.off}))
        .collect();
    Ok(json!({"count": placements.len(), "length": layout.length, "placements": placements, "budget": budget, "off": off}))
}

fn add(app: &mut App, p: &P) -> Reply {
    writes(app)?;
    let id = p.opt_str("id")?.map(str::trim);
    match id {
        Some("") => return Err(invalid("id: a path's id cannot be empty")),
        Some(id) if app.path_tool.find(id).is_some() => {
            return Err(invalid(format!("id: path {id:?} is already on this level (path.set changes it)")));
        }
        _ => {}
    }
    let doc = doc_over(app, p, PathDoc::default())?;
    doc.layout().map_err(invalid)?;
    let id = app.desk_mut().path_add(id, doc).map_err(refused)?;
    Ok(path_json(app, placed(app, &id)?))
}

fn set(app: &mut App, p: &P) -> Reply {
    writes(app)?;
    let id = p.str("id")?;
    let base = app.path_tool.doc_of(placed(app, id)?).clone();
    let doc = doc_over(app, p, base)?;
    doc.layout().map_err(invalid)?;
    app.desk_mut().path_set(id, doc).map_err(refused)?;
    Ok(path_json(app, placed(app, id)?))
}

fn remove(app: &mut App, p: &P) -> Reply {
    writes(app)?;
    let id = p.str("id")?;
    placed(app, id)?;
    Ok(json!({"removed": app.desk_mut().path_remove(id).map_err(refused)?}))
}

fn bake(app: &mut App, p: &P) -> Reply {
    writes(app)?;
    let id = p.str("id")?;
    placed(app, id)?;
    Ok(json!({"kept": app.path_bake(id).map_err(refused)?}))
}
