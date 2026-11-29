//! Read and edit the active render section's selected texture coordinates.
use super::*;

pub(super) const GET: MethodDef = def(
    m::MESH_UV_GET,
    "Selected texture coordinates in face winding order",
    r#"{"target?":"string"}"#,
    r#"{"target":"string","corners":"[{face,loop,uv}]"}"#,
    "{}",
);
pub(super) const PROJECT: MethodDef = def(
    m::MESH_UV_PROJECT,
    "Project the selected corners in mesh space",
    r#"{"projection":"planar|box|cylindrical","target?":"string"}"#,
    r#"{"target":"string","class":"string","moved":"integer"}"#,
    r#"{"projection":"planar"}"#,
);
pub(super) const TRANSFORM: MethodDef = def(
    m::MESH_UV_TRANSFORM,
    "Transform selected UVs by a two-row affine matrix",
    r#"{"matrix":"[[number;3];2]","merge?":"integer","target?":"string"}"#,
    r#"{"target":"string","class":"string","moved":"integer"}"#,
    r#"{"matrix":[[1,0,0.25],[0,1,0]]}"#,
);

pub(super) fn call(app: &mut App, method: &str, p: &P) -> Reply {
    let t = open_target(app, p)?;
    if t.kind == geometry_edit::TargetKind::Coll {
        return Err(err(code::INVALID_PARAMS, "collision targets have no UVs"));
    }
    if method == m::MESH_UV_GET {
        let mesh = app.modeling.session.mesh(t).expect("open target");
        let mut corners = Vec::new();
        for face in mesh.face_ids() {
            for l in mesh
                .face_loops(face)
                .into_iter()
                .filter(|&l| mesh.uv_selected(l))
            {
                corners.push(json!({"face":face.0,"loop":l.0,"uv":mesh.corner(l).uv}));
            }
        }
        return Ok(json!({"target":t.id(),"corners":corners}));
    }
    let op = if method == m::MESH_UV_PROJECT {
        MeshOp::UvProject {
            projection: serde_json::from_value(json!(p.str("projection")?))
                .map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?,
        }
    } else {
        MeshOp::UvTransform {
            matrix: serde_json::from_value(p.0["matrix"].clone())
                .map_err(|e| err(code::INVALID_PARAMS, format!("matrix: {e}")))?,
        }
    };
    apply(app, t, vec![op], p.opt_u64("merge")?)?;
    Ok(summary(app, t))
}
