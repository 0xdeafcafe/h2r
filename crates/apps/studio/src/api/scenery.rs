//! Scenery placement on a named project.

use serde_json::{Value, json};
use studio_proto::{code, method};

use super::{MethodDef, P, Provider, Reply, err, packages, projects};
use crate::App;
use crate::app::package_doc::scenery;

pub struct Scenery;

impl Provider for Scenery {
    fn methods(&self) -> Vec<MethodDef> {
        vec![MethodDef {
            name: method::SCENERY_PLACE,
            summary: "Place scenery from an extracted map on a named local onto project. Writes one package edit. Positions are world units and rotation is yaw, pitch, roll in radians. The default collision mode is none",
            params: r#"{"project":"string","from":"string (extracted map name or halo3:<installed map name>)","tag":"string","placements":"[{position:[x,y,z],rotation?:[yaw,pitch,roll],scale?:number}]","collision?":"none|keep"}"#,
            result: r#"{"project":"string","tag":"string","palette":"integer","indexes":"[integer]","collision":"none|keep"}"#,
            example: r#"{"project":"mine/orphaned","from":"coagulation","tag":"scen:scenarios/objects/nature/trees/bush_vine/bush_vine_clumpa/bush_vine_clumpa","placements":[{"position":[20,0,-12]}]}"#,
            planned: None,
        }]
    }

    fn call(&mut self, app: &mut App, name: &str, params: &Value) -> Option<Reply> {
        (name == method::SCENERY_PLACE).then(|| place(app, params))
    }
}

fn place(app: &App, params: &Value) -> Reply {
    let p = P(params);
    let name = p.opt_str("collision")?.unwrap_or("none");
    let collision = match name {
        "none" => scenery::Collision::None,
        "keep" => scenery::Collision::Keep,
        _ => return Err(err(code::INVALID_PARAMS, "collision must be none or keep")),
    };
    let placements = p
        .get("placements")
        .and_then(Value::as_array)
        .ok_or_else(|| err(code::INVALID_PARAMS, "placements must be an array"))?;
    let placements: Vec<_> = placements
        .iter()
        .map(|value| {
            let p = P(value);
            Ok(scenery::Placement {
                position: p.vec3("position")?,
                rotation: p.opt_vec3("rotation")?.unwrap_or([0.0; 3]),
                scale: p.opt_f32("scale")?.unwrap_or(1.0),
            })
        })
        .collect::<Result<_, agent_proto::RpcError>>()?;
    let placed = scenery::place(
        &app.project_roots(),
        &projects::tools(),
        p.str("project")?,
        p.str("from")?,
        p.str("tag")?,
        &placements,
        collision,
    )
    .map_err(packages::refuse)?;
    app.packages_changed();
    Ok(json!({
        "project": placed.project,
        "tag": placed.tag,
        "palette": placed.palette,
        "indexes": placed.indexes,
        "collision": name,
    }))
}
