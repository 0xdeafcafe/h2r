//! Scenery placement on a named project.

use serde::Deserialize;
use serde_json::{Value, json};
use studio_proto::{code, method};

use super::{MethodDef, Provider, Reply, err, packages, projects};
use crate::App;
use crate::app::package_doc::scenery;

pub struct Scenery;

impl Provider for Scenery {
    fn methods(&self) -> Vec<MethodDef> {
        vec![MethodDef {
            name: method::SCENERY_PLACE,
            summary: "Place scenery from an extracted map on a named local onto project. Writes one package edit. Positions are world units and rotation is yaw, pitch, roll in radians. The default collision mode is none",
            params: r#"{"project":"string","from":"string","tag":"string","placements":"[{position:[x,y,z],rotation?:[yaw,pitch,roll],scale?:number}]","collision?":"none|keep"}"#,
            result: r#"{"project":"string","tag":"string","palette":"integer","indexes":"[integer]","collision":"none|keep"}"#,
            example: r#"{"project":"mine/orphaned","from":"coagulation","tag":"scen:scenarios/objects/nature/trees/bush_vine/bush_vine_clumpa/bush_vine_clumpa","placements":[{"position":[20,0,-12]}]}"#,
            planned: None,
        }]
    }

    fn call(&mut self, app: &mut App, name: &str, params: &Value) -> Option<Reply> {
        (name == method::SCENERY_PLACE).then(|| place(app, params))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    project: String,
    from: String,
    tag: String,
    placements: Vec<scenery::Placement>,
    #[serde(default)]
    collision: scenery::Collision,
}

fn place(app: &App, params: &Value) -> Reply {
    let request: Request = serde_json::from_value(params.clone())
        .map_err(|why| err(code::INVALID_PARAMS, why.to_string()))?;
    let placed = scenery::place(
        &app.project_roots(),
        &projects::tools(),
        &request.project,
        &request.from,
        &request.tag,
        &request.placements,
        request.collision,
    )
    .map_err(packages::refuse)?;
    app.packages_changed();
    Ok(json!({
        "project": placed.project,
        "tag": placed.tag,
        "palette": placed.palette,
        "indexes": placed.indexes,
        "collision": request.collision,
    }))
}
