//! `model.file.read` and `model.file.take`: a mesh file as the model of a
//! thing a package makes (`app/mesh_model.rs`;
//! docs/apps/studio/structure-import.md, "In Studio").
use std::path::Path;

use serde_json::{Value, json};
use structure_import::Up;
use structure_import::model::{self as file, Take};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::edit_lines::tag_ref;
use crate::app::mesh_model::Reading;

/// The provider.
#[derive(Default)]
pub struct ModelFile;

const READ: MethodDef = def(
    m::MODEL_FILE_READ,
    "What a mesh file (.glb, .gltf or .obj) would be as a model, before anything is made of it: its size in metres from front to back, side to side and up, the axis that points up, how many metres one unit of the file is, how many bones it has (and with bones, how many of that model's it has), and in changes each thing that is changed to make it a model. refused says why it can't be one. up, metres, mass and bones take it another way; bones names a model whose bones and clips it gets, matched by name",
    r#"{"file":"string (path to .glb, .gltf or .obj)","up?":"y|z","metres?":"number (metres one unit of the file is)","mass?":"number","bones?":"string (a hlmt)"}"#,
    r#"{"file":"string","up":"y|z","metres":"number","size":"[number;3]","triangles":"number","parts":"number","materials":"[string]","bones":"number","matched":"[number;2]|null","changes":"[string]","refused":"string|null"}"#,
    r#"{"file":"$OUT/crate.obj","up":"z","metres":1}"#,
);

const TAKE: MethodDef = def(
    m::MODEL_FILE_TAKE,
    "Make a mesh file the model of an object, as one undo step: what is drawn, what shots hit, what it bumps into, a picture and a shader for each material, and the object's size. The parameters of model.file.read say how it is taken. The object is one a package adds (tag.new_from), as a map file can't name a package's model. Save puts the file in the package",
    r#"{"tag":"string (vehi, bipd, weap or another object)","file":"string (path to .glb, .gltf or .obj)","up?":"y|z","metres?":"number","mass?":"number","bones?":"string (a hlmt)"}"#,
    r#"{"hlmt":"string","changes":"[string]"}"#,
    r#"{"tag":"weap:mine\\pistol","file":"$OUT/crate.obj","up":"z","metres":1}"#,
);

impl Provider for ModelFile {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, TAKE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MODEL_FILE_READ => Some(read(app, &p)),
            m::MODEL_FILE_TAKE => Some(take(app, &p)),
            _ => None,
        }
    }
}

/// The file the call names, taken as it says.
fn reading(app: &App, p: &P) -> Result<Reading, agent_proto::RpcError> {
    let up = match p.opt_str("up")? {
        None => None,
        Some("y") => Some(Up::Y),
        Some("z") => Some(Up::Z),
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("up: y or z, not {other}"))),
    };
    let above = |key: &str| match p.opt_f32(key)? {
        Some(n) if !(n.is_finite() && n > 0.0) => Err(err(code::INVALID_PARAMS, format!("{key}: a number above 0"))),
        n => Ok(n),
    };
    let take = Take { up, scale: above("metres")?.map(file::units), bones: p.opt_str("bones")?.map(str::to_owned), mass: above("mass")?, ..Take::default() };
    app.read_model_file(Path::new(p.str("file")?), &take).map_err(|e| err(code::REFUSED, e))
}

fn read(app: &mut App, p: &P) -> Reply {
    let read = reading(app, p)?;
    let mut said = json!({ "file": read.from, "bones": read.bones, "refused": read.plan.as_ref().err() });
    if let Ok(plan) = &read.plan {
        said["up"] = json!(plan.up);
        said["metres"] = json!(file::metres(plan.scale));
        said["size"] = json!(plan.size.map(file::metres));
        said["triangles"] = json!(plan.model.triangles());
        said["parts"] = json!(plan.model.parts.len());
        said["materials"] = json!(plan.model.paints.iter().map(|p| &p.name).collect::<Vec<_>>());
        said["matched"] = json!(plan.matched);
        said["changes"] = json!(plan.notes);
    }
    Ok(said)
}

fn take(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let read = reading(app, p)?;
    let hlmt = app.bring_model(tag, &read).map_err(|e| err(code::REFUSED, e))?;
    let changes = read.plan.as_ref().map(|plan| plan.notes.clone()).unwrap_or_default();
    Ok(json!({ "hlmt": tag_ref(&app.tags, hlmt), "changes": changes }))
}
