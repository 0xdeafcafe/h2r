//! `model.build.parts` and `model.build`: a thing's first model put together
//! of parts of the game's own models and of outlines pulled up
//! (`app/model_build.rs`; docs/apps/studio/design/model.md, "States").
use std::collections::HashMap;

use agent_proto::RpcError;
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::model_build::{Body, Drawn, Pieces, SIZES, TALL};
use crate::app::{edit_lines::tag_ref, tag_api};

/// The provider.
#[derive(Default)]
pub struct ModelBuild;

const PARTS: MethodDef = def(
    m::MODEL_BUILD_PARTS,
    "The parts of a model that model.build can take: each part of its usual look that draws something, with its triangles. of_the_disc says its shape is the game's own, so a package with a piece of it can't be published",
    r#"{"from":"string (an object, or a hlmt)"}"#,
    r#"{"parts":"[{name,triangles}]","of_the_disc":"boolean"}"#,
    r#"{"from":"weap:mine\\pistol"}"#,
);

const BUILD: MethodDef = def(
    m::MODEL_BUILD,
    "Put a model together of pieces and make it the model of an object, as one undo step: what is drawn, what shots hit, what it bumps into, a picture and a shader for each material, and the object's size. A piece is a part of a game model (from, and part by its name; without part, all of it) or an outline on the ground pulled up (outline, its corners in order, and tall), in world units with Z up. at moves it, turn turns it about its own middle in degrees, and size is times as big from its foot. Each piece is a part of the model. The object is one a package adds (tag.new_from). of_the_disc says a piece is the game's own shape, so the package can't be published",
    r#"{"tag":"string (vehi, bipd, weap or another object)","pieces":"[{from,part?} or {outline:[[x,y]],tall}, each with at?:[x,y,z], turn?:degrees, size?:number]"}"#,
    r#"{"hlmt":"string","changes":"[string]","of_the_disc":"boolean"}"#,
    r#"{"tag":"weap:mine\\blade","pieces":[{"from":"weap:mine\\pistol","turn":90},{"outline":[[0,0],[1,0],[1,0.5],[0,0.5]],"tall":0.25,"at":[0,0,1]}]}"#,
);

impl Provider for ModelBuild {
    fn methods(&self) -> Vec<MethodDef> {
        vec![PARTS, BUILD]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MODEL_BUILD_PARTS => Some(parts(app, &p)),
            m::MODEL_BUILD => Some(build(app, &p)),
            _ => None,
        }
    }
}

/// The parts of the model `p` names in `from`.
fn taken(app: &App, p: &P) -> Result<(TagId, Pieces), RpcError> {
    let from = source(app, p)?;
    Ok((from, app.pieces_of(from).map_err(|e| err(code::REFUSED, e))?))
}

fn source(app: &App, p: &P) -> Result<TagId, RpcError> {
    tag_api::lookup(app.shown_tags(), &json!(p.str("from")?)).map_err(|e| err(code::INVALID_PARAMS, format!("from: {e}")))
}

fn parts(app: &mut App, p: &P) -> Reply {
    let (_, from) = taken(app, p)?;
    let list: Vec<Value> = from.list().map(|(name, triangles)| json!({ "name": name, "triangles": triangles })).collect();
    Ok(json!({ "parts": list, "of_the_disc": from.of_the_disc }))
}

/// The corners of an outline.
fn corners(v: &Value) -> Option<Vec<[f32; 2]>> {
    let number = |v: &Value| v.as_f64().map(|c| c as f32).filter(|c| c.is_finite());
    v.as_array()?
        .iter()
        .map(|c| match c.as_array().map(Vec::as_slice) {
            Some([x, y]) => Some([number(x)?, number(y)?]),
            _ => None,
        })
        .collect()
}

fn build(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let bad = |n: usize, why: &str| err(code::INVALID_PARAMS, format!("pieces[{n}]: {why}"));
    let list = p.get("pieces").and_then(Value::as_array).filter(|l| !l.is_empty());
    let list = list.ok_or_else(|| err(code::INVALID_PARAMS, "pieces: expected a list of one or more"))?;
    let mut body = Body::default();
    // A model is read once, however many pieces come from it.
    let mut read: HashMap<TagId, Pieces> = HashMap::new();
    for (n, one) in list.iter().enumerate() {
        let q = P(one);
        if !one.is_object() {
            return Err(bad(n, "expected an object"));
        }
        match (q.has("from"), q.get("outline")) {
            (true, None) => {
                let id = source(app, &q)?;
                if !read.contains_key(&id) {
                    read.insert(id, taken(app, &q)?.1);
                }
                let from = &read[&id];
                let part = match q.opt_str("part")? {
                    None => None,
                    Some(name) => {
                        let have: Vec<&str> = from.list().map(|(name, _)| name).collect();
                        let at = have.iter().position(|h| h.eq_ignore_ascii_case(name));
                        Some(at.ok_or_else(|| bad(n, &format!("it has no part {name} (parts: {})", have.join(", "))))?)
                    }
                };
                body.add(from, part);
            }
            (false, Some(outline)) => {
                let round = corners(outline).ok_or_else(|| bad(n, "outline: expected [[x, y], ...] of finite numbers"))?;
                let tall = q.opt_f32("tall")?.filter(|t| (TALL[0]..=TALL[1]).contains(t));
                let tall = tall.ok_or_else(|| bad(n, &format!("tall: expected a number from {} to {}", TALL[0], TALL[1])))?;
                body.draw_piece(Drawn { round, tall }).map_err(|e| bad(n, &e))?;
            }
            _ => return Err(bad(n, "expected from or outline, and not both")),
        }
        let (at, turn, size) = (q.opt_vec3("at")?, q.opt_f32("turn")?, q.opt_f32("size")?);
        if size.is_some_and(|s| !(SIZES[0]..=SIZES[1]).contains(&s)) {
            return Err(bad(n, &format!("size: expected a number from {} to {}", SIZES[0], SIZES[1])));
        }
        body.change(n, |piece| {
            (piece.at, piece.turn, piece.size) = (at.unwrap_or_default(), turn.unwrap_or_default(), size.unwrap_or(1.0));
        });
    }
    let (hlmt, changes) = app.build_model(tag, &body).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({ "hlmt": tag_ref(&app.tags, hlmt), "changes": changes, "of_the_disc": body.of_the_disc() }))
}
