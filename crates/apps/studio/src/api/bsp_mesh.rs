//! `bsp.mesh.*`: the level editor's BSP tab (docs/apps/studio/bsp-editing.md)
//! as the agent API. The verbs are `mesh.*`'s, scoped to the level's own
//! geometry: pick in the World by a ray (opening the cluster it meets),
//! select (ids, all, none, invert, coplanar, a world box), one op as one
//! undo step with the level collision kept in step, undo and redo, and
//! save into a package. Every edit is an `Action::Bsp` or
//! `Action::Model`, the window's own.

use agent_proto::RpcError;
use geometry_edit::CollisionState;
use geometry_edit::mesh_edit::{DeleteWhat, MergeAt, MeshOp, SelectHow, SelectMode};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::bsp_edit::{BspAction, BspStatus, mode_name};
use crate::app::modeling::ModelAction;
use crate::app::{Action, Doc, Refused};

/// The BSP tab's provider.
#[derive(Default)]
pub struct BspMesh;

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef { name, summary, params, result, example, planned: None }
}

/// What every call answers: the open area's state.
const STATE: &str = r#"{"target":"string|null","geometry":"render|both|null (both while edits rebuild the level collision)","area":"string","local":"boolean","mode":"vert|edge|face","selected":"integer","verts":"integer","faces":"integer","ops":"integer","collision":"{state:file|in_step|pending|stale,removed?,added?}","keep_collision":"boolean","lightmap_stale":"integer","needs_rebake":"boolean","class":"unchanged|in_place|grown_raw|grown_blocks","save_refusal":"string|null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::BSP_MESH_STATE,
        "The BSP tab's open area: its select mode and selection, counts, where its level collision stands (`file`, `in_step` with the surfaces taken out and put in, `pending` mid-drag, `stale`), whether Keep collision in step is on, the faces whose lightmap no longer fits (`needs_rebake`: bake them in the Environment tool), the write class and why a save would be refused. `target` is null with no area open",
        "{}",
        STATE,
        "{}",
    ),
    def(
        m::BSP_MESH_PICK,
        "A click in the World: the element of `mode` (default the open area's, else face) under the ray from `origin` along `dir`, on the open area or, nearer, on the cluster the ray meets, which opens for editing with Keep collision in step as the tab has it. `extend` toggles it in the selection; a ray that meets nothing clears the selection. One undo step",
        r#"{"origin":"[x,y,z]","dir":"[x,y,z]","mode?":"vert|edge|face","extend?":"boolean"}"#,
        STATE,
        r#"{"origin":[1,1,2],"dir":[0,0,-1],"mode":"face"}"#,
    ),
    def(
        m::BSP_MESH_SELECT,
        "Select in the open area, in `mode` when given (`mode` alone only switches it): `ids` of the mode's kind with `op` (set, add, remove, toggle; default set), or `all`, `none`, `invert`, `coplanar` (the selected faces grown to the faces joined to them in their plane, within `angle` degrees, default 1, and `distance`, default 0.01), or `box` ({lo, hi} in the area's space, the world for a cluster: a vertex inside, an edge or face with every vertex inside). One undo step",
        r#"{"mode?":"vert|edge|face","ids?":"[integer]","op?":"set|add|remove|toggle","all?":"boolean","none?":"boolean","invert?":"boolean","coplanar?":"boolean","angle?":"number","distance?":"number","box?":"{lo:[x,y,z],hi:[x,y,z]}"}"#,
        STATE,
        r#"{"all":true}"#,
    ),
    def(
        m::BSP_MESH_OP,
        "One op on the selection as one undo step: `move` by `translate`, `extrude` by `distance` along the selected faces' normal (or `offset`), `delete` (`what`: faces, edges, verts, only_faces; default the mode's kind), `merge` (`at`: center, first, last, or a point), `dissolve`, `flip`; or `ops`, a list of MeshOps as mesh.apply takes them. The structure's level collision is rebuilt with it while Keep collision in step is on; an edit the collision compiler or a portal refuses is REFUSED with the reason and changes nothing",
        r#"{"op?":"move|extrude|delete|merge|dissolve|flip","translate?":"[x,y,z]","distance?":"number","offset?":"[x,y,z]","what?":"faces|edges|verts|only_faces","at?":"center|first|last|[x,y,z]","ops?":"[MeshOp]","merge?":"integer"}"#,
        STATE,
        r#"{"op":"move","translate":[0,0,0.25]}"#,
    ),
    def(
        m::BSP_MESH_UNDO,
        "Undo the map's last step (with `redo`, redo it): a geometry edit comes back with its collision rebuild",
        r#"{"redo?":"boolean"}"#,
        STATE,
        "{}",
    ),
    def(
        m::BSP_MESH_SAVE,
        "Save the level geometry edits: into `package` (default the edit target, else scratch) as a `map-patch` item, the patch from the disc map to the map with the geometry edits (`maps/<map>/geometry.ppf` or `.bps` and its base file); a map saved to a file or a map package of its own saves whole there. REFUSED with the reason: no edits, Allow unverified geometry writes off, an edit the format cannot hold, a shared cache",
        r#"{"package?":"string"}"#,
        r#"{"saved":"boolean","to":"string","patch":"string|null","bytes":"integer"}"#,
        "{}",
    ),
];

impl Provider for BspMesh {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !METHODS.iter().any(|d| d.name == method) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

/// An action, its failure REFUSED with the app's reason.
fn run(app: &mut App, a: Action) -> Result<(), RpcError> {
    app.perform(a, false).map(|_| ()).map_err(|r| match r {
        Refused::Failed(reason) => err(code::REFUSED, reason),
        other => super::scenario::refused(other),
    })
}

/// The open area's state as JSON.
pub fn state_json(s: Option<&BspStatus>, keep: bool) -> Value {
    let Some(s) = s else {
        return json!({ "target": null, "geometry": null, "keep_collision": keep });
    };
    let collision = match s.collision {
        CollisionState::InStep { removed, added } => json!({"state": "in_step", "removed": removed, "added": added}),
        other => json!({"state": other.name()}),
    };
    json!({
        "target": s.target.id(),
        "geometry": s.geometry().name(),
        "area": s.label,
        "local": s.local,
        "mode": mode_name(s.mode),
        "selected": s.selected,
        "verts": s.verts,
        "faces": s.faces,
        "ops": s.ops,
        "collision": collision,
        "keep_collision": s.keep_collision,
        "lightmap_stale": s.lightmap_stale,
        "needs_rebake": s.lightmap_stale > 0,
        "class": s.class,
        "save_refusal": s.save_refusal,
    })
}

fn state(app: &mut App) -> Value {
    let s = app.bsp_status();
    state_json(s.as_ref(), app.bsp.keep_collision)
}

fn parse_mode(p: &P) -> Result<Option<SelectMode>, RpcError> {
    Ok(match p.opt_str("mode")? {
        None => None,
        Some("vert") => Some(SelectMode::Vert),
        Some("edge") => Some(SelectMode::Edge),
        Some("face") => Some(SelectMode::Face),
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("mode: {other:?} is not vert, edge or face"))),
    })
}

/// The open area, or why there is none.
fn open(app: &App) -> Result<geometry_edit::Target, RpcError> {
    app.modeling
        .session
        .active
        .filter(|t| matches!(t.kind, geometry_edit::TargetKind::Cluster | geometry_edit::TargetKind::InstanceDef))
        .ok_or_else(|| err(code::NO_DOCUMENT, "no area of the level is open (bsp.mesh.pick or area.select)"))
}

/// `ops` on the open area as one undo step.
fn step(app: &mut App, t: geometry_edit::Target, ops: Vec<MeshOp>, merge: Option<u64>) -> Result<(), RpcError> {
    if merge.is_none() {
        run(app, Action::Model(ModelAction::Seal))?;
    }
    run(app, Action::Model(ModelAction::Apply { target: t, ops, merge }))
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    app.sync_modeling();
    match method {
        m::BSP_MESH_STATE => Ok(state(app)),
        m::BSP_MESH_PICK => {
            let (origin, dir) = (p.vec3("origin")?, p.vec3("dir")?);
            if dir == [0.0; 3] {
                return Err(err(code::INVALID_PARAMS, "dir: give a direction, not zero"));
            }
            let mode = parse_mode(p)?;
            run(app, Action::Bsp(BspAction::Pick { origin, dir, extend: p.bool("extend")?, mode }))?;
            Ok(state(app))
        }
        m::BSP_MESH_SELECT => {
            let t = open(app)?;
            let mut ops = Vec::new();
            if let Some(mode) = parse_mode(p)? {
                ops.push(MeshOp::Mode { mode });
            }
            if p.bool("coplanar")? {
                if !ops.is_empty() {
                    step(app, t, ops, None)?;
                }
                let (angle, distance) = (p.opt_f32("angle")?, p.opt_f32("distance")?);
                if let Some(a) = angle {
                    app.bsp.coplanar.angle = a.clamp(0.0, 180.0);
                }
                if let Some(d) = distance {
                    app.bsp.coplanar.distance = d.max(0.0);
                }
                run(app, Action::Bsp(BspAction::SelectCoplanar))?;
                return Ok(state(app));
            }
            let chooses = ["ids", "all", "none", "invert", "box"].iter().any(|k| p.has(k));
            if chooses || ops.is_empty() {
                ops.push(select_op(app, t, p)?);
            }
            step(app, t, ops, None)?;
            Ok(state(app))
        }
        m::BSP_MESH_OP => {
            let t = open(app)?;
            let ops = op(app, t, p)?;
            step(app, t, ops, p.opt_u64("merge")?)?;
            Ok(state(app))
        }
        m::BSP_MESH_UNDO => {
            let doc = Doc::Map;
            run(app, if p.bool("redo")? { Action::RedoDoc(doc) } else { Action::UndoDoc(doc) })?;
            Ok(state(app))
        }
        m::BSP_MESH_SAVE => {
            let package = p.opt_str("package")?.map(str::to_owned);
            app.save_bsp(package.as_deref())
                .map(|s| json!({"saved": true, "to": s.to, "patch": s.patch, "bytes": s.bytes}))
                .map_err(|why| err(code::REFUSED, why))
        }
        _ => unreachable!("listed in METHODS"),
    }
}

/// `bsp.mesh.select`'s one choice as a MeshOp.
fn select_op(app: &App, t: geometry_edit::Target, p: &P) -> Result<MeshOp, RpcError> {
    if p.bool("all")? {
        return Ok(MeshOp::SelectAll);
    }
    if p.bool("none")? {
        return Ok(MeshOp::SelectNone);
    }
    if p.bool("invert")? {
        return Ok(MeshOp::SelectInvert);
    }
    let how = match p.opt_str("op")?.unwrap_or("set") {
        "set" => SelectHow::Set,
        "add" => SelectHow::Add,
        "remove" => SelectHow::Remove,
        "toggle" => SelectHow::Toggle,
        other => return Err(err(code::INVALID_PARAMS, format!("op: {other:?} is not set, add, remove or toggle"))),
    };
    if let Some(b) = p.get("box") {
        let corner = |k: &str| -> Result<[f32; 3], RpcError> {
            serde_json::from_value(b[k].clone()).map_err(|e| err(code::INVALID_PARAMS, format!("box.{k}: {e}")))
        };
        let (lo, hi) = (corner("lo")?, corner("hi")?);
        let mesh = app.modeling.session.mesh(t).expect("open");
        let mode = parse_mode(p)?.unwrap_or(mesh.selection().mode());
        return Ok(MeshOp::Select { ids: box_ids(mesh, mode, lo, hi), how });
    }
    match p.get("ids") {
        Some(v) => Ok(MeshOp::Select {
            ids: serde_json::from_value(v.clone()).map_err(|e| err(code::INVALID_PARAMS, format!("ids: {e}")))?,
            how,
        }),
        None => Err(err(code::INVALID_PARAMS, "give ids, all, none, invert, coplanar or box")),
    }
}

/// The elements of `mode`'s kind inside the world box `lo` to `hi`: a
/// vertex inside it, an edge or a face with every vertex inside.
pub fn box_ids(mesh: &geometry_edit::mesh_edit::Mesh, mode: SelectMode, lo: [f32; 3], hi: [f32; 3]) -> Vec<u32> {
    let inside = |v| {
        let q = mesh.position(v);
        (0..3).all(|k| q[k] >= lo[k].min(hi[k]) && q[k] <= lo[k].max(hi[k]))
    };
    match mode {
        SelectMode::Vert => mesh.vert_ids().filter(|&v| inside(v)).map(|v| v.0).collect(),
        SelectMode::Edge => mesh.edge_ids().filter(|&e| mesh.edge_verts(e).into_iter().all(inside)).map(|e| e.0).collect(),
        SelectMode::Face => mesh.face_ids().filter(|&f| mesh.face_verts(f).into_iter().all(inside)).map(|f| f.0).collect(),
    }
}

/// `bsp.mesh.op`'s params as MeshOps.
fn op(app: &App, t: geometry_edit::Target, p: &P) -> Result<Vec<MeshOp>, RpcError> {
    if let Some(v) = p.get("ops") {
        if p.has("op") {
            return Err(err(code::INVALID_PARAMS, "give op or ops, not both"));
        }
        return serde_json::from_value(v.clone()).map_err(|e| err(code::INVALID_PARAMS, format!("ops: {e}")));
    }
    let mesh = app.modeling.session.mesh(t).expect("open");
    let one = match p.str("op")? {
        "move" => {
            let d = p.vec3("translate")?;
            MeshOp::Transform { matrix: [[1.0, 0.0, 0.0, d[0]], [0.0, 1.0, 0.0, d[1]], [0.0, 0.0, 1.0, d[2]]], pivot: None }
        }
        "extrude" => {
            let offset = match (p.opt_vec3("offset")?, p.opt_f32("distance")?) {
                (Some(o), None) => o,
                (None, Some(d)) => crate::app::mesh_tool::extrude_offset(mesh, d),
                (None, None) => crate::app::mesh_tool::extrude_offset(mesh, app.modeling.tool.params.extrude),
                (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "give distance or offset, not both")),
            };
            if mesh.selection().mode() == SelectMode::Face {
                MeshOp::ExtrudeFaces { offset }
            } else {
                MeshOp::ExtrudeEdges { offset }
            }
        }
        "delete" => {
            let what = match p.opt_str("what")? {
                None => match mesh.selection().mode() {
                    SelectMode::Vert => DeleteWhat::Verts,
                    SelectMode::Edge => DeleteWhat::Edges,
                    SelectMode::Face => DeleteWhat::Faces,
                },
                Some(w) => serde_json::from_value(json!(w))
                    .map_err(|_| err(code::INVALID_PARAMS, format!("what: {w:?} is not faces, edges, verts or only_faces")))?,
            };
            MeshOp::Delete { what }
        }
        "merge" => {
            let at = match p.get("at") {
                None => MergeAt::Center,
                Some(v) if v.is_array() => MergeAt::Cursor(
                    serde_json::from_value(v.clone()).map_err(|e| err(code::INVALID_PARAMS, format!("at: {e}")))?,
                ),
                Some(v) => serde_json::from_value(v.clone())
                    .map_err(|_| err(code::INVALID_PARAMS, format!("at: {v} is not center, first, last or a point")))?,
            };
            MeshOp::Merge { at }
        }
        "dissolve" => MeshOp::Dissolve,
        "flip" => MeshOp::Flip,
        other => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("op: {other:?} is not move, extrude, delete, merge, dissolve or flip (ops takes any MeshOp)"),
            ));
        }
    };
    Ok(vec![one])
}
