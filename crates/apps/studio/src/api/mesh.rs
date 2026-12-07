//! Read and edit the active render section's selected texture
//! coordinates, unwrap them, and retopologise the mesh
//! (docs/tools/mesh-edit/modeling.md, "Retopology, unwrap and LODs").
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
    r#"{"target":"string","geometry":"render|collision|both","class":"string","moved":"integer"}"#,
    r#"{"projection":"planar"}"#,
);
pub(super) const TRANSFORM: MethodDef = def(
    m::MESH_UV_TRANSFORM,
    "Transform selected UVs by a two-row affine matrix",
    r#"{"matrix":"[[number;3];2]","merge?":"integer","target?":"string"}"#,
    r#"{"target":"string","geometry":"render|collision|both","class":"string","moved":"integer"}"#,
    r#"{"matrix":[[1,0,0.25],[0,1,0]]}"#,
);

pub(super) const UNWRAP: MethodDef = def(
    m::MESH_UV_UNWRAP,
    "Unwrap the selected faces (every face when none is selected): seams at edges flagged seam or sharp and where faces meet at more than `angle` degrees (default 66), charts grown within that angle and cut until each is a disc, each flattened by least squares conformal maps without overlapping itself, scaled to its area and packed into 0 to 1 with `margin` round each (a fraction of the side, default 0.01). Edges between charts are flagged seams; pinned corners keep theirs. One undo step",
    r#"{"angle?":"number","margin?":"number","target?":"string"}"#,
    r#"{"target":"string","geometry":"render|collision|both","class":"string","moved":"integer","faces":"integer"}"#,
    r#"{"angle":66}"#,
);
pub(super) const RETOPO: MethodDef = def(
    m::MESH_RETOPO,
    "Retopologise the selected faces (every face when none is selected): an isotropic remesh into triangles of `edge_length`, or about `faces` of them (within a few percent), keeping the boundary, edges flagged sharp or seam, material and texture seams and edges sharper than `sharp` degrees (default 30); `iterations` passes (default 5). Corners and skins are resampled from the old faces; the new faces are selected. One undo step",
    r#"{"faces?":"integer","edge_length?":"number","sharp?":"number","iterations?":"integer","target?":"string"}"#,
    r#"{"target":"string","geometry":"render|collision|both","class":"string","moved":"integer","faces":"integer"}"#,
    r#"{"faces":2000}"#,
);

/// `op` on the selected faces, or on every face when none is selected.
fn on_faces(app: &App, t: geometry_edit::Target, op: MeshOp) -> Vec<MeshOp> {
    let mesh = app.modeling.session.mesh(t).expect("open target");
    if mesh.selection().faces().any(|f| mesh.is_face(f)) {
        vec![op]
    } else {
        vec![MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, op]
    }
}

/// [`summary`] with the face count.
fn with_faces(app: &App, t: geometry_edit::Target) -> Value {
    let mut v = summary(app, t);
    v["faces"] = json!(app.modeling.session.mesh(t).map_or(0, |m| m.face_count()));
    v
}

pub(super) fn call(app: &mut App, method: &str, p: &P) -> Reply {
    let t = open_target(app, p)?;
    if method == m::MESH_RETOPO {
        let edge_length = p.opt_f32("edge_length")?;
        let faces = match p.opt_u64("faces")? {
            None => None,
            Some(n) => Some(
                u32::try_from(n).map_err(|_| err(code::INVALID_PARAMS, format!("faces: {n} is too many")))?,
            ),
        };
        if edge_length.is_some() == faces.is_some() {
            return Err(err(code::INVALID_PARAMS, "give faces or edge_length, one of them"));
        }
        let sharp = p.opt_f32("sharp")?.unwrap_or(30.0);
        let iterations = match p.opt_u64("iterations")? {
            None => 5,
            Some(n) if (1..=50).contains(&n) => n as u32,
            Some(n) => return Err(err(code::INVALID_PARAMS, format!("iterations: {n} is not 1 to 50"))),
        };
        let ops = on_faces(app, t, MeshOp::Remesh { edge_length, faces, sharp, iterations });
        apply(app, t, ops, None)?;
        return Ok(with_faces(app, t));
    }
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
    if method == m::MESH_UV_UNWRAP {
        let angle = p.opt_f32("angle")?.unwrap_or(66.0);
        let margin = p.opt_f32("margin")?.unwrap_or(0.01);
        let ops = on_faces(app, t, MeshOp::UvUnwrap { angle, margin });
        apply(app, t, ops, None)?;
        return Ok(with_faces(app, t));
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
