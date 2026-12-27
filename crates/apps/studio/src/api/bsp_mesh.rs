//! `bsp.mesh.*`: the level editor's BSP tab (docs/apps/studio/bsp-editing.md)
//! as the agent API. The verbs are `mesh.*`'s, scoped to the level's own
//! geometry: pick in the World by a ray (opening the cluster it meets),
//! select (ids, all, none, invert, coplanar, a world box), one op as one
//! undo step with the level collision kept in step, undo and redo, and
//! save into a package. Every edit is an `Action::Bsp` or
//! `Action::Model`, the window's own.
//!
//! BSP surgery (docs/apps/studio/bsp-surgery.md): `select_connected`,
//! `select {lasso}`, `snip`, `transform` and `sealed`, every step keeping
//! the structure sealed or refused whole (`app::bsp_surgery`).

use agent_proto::RpcError;
use geometry_edit::CollisionState;
use geometry_edit::mesh_edit::{DeleteWhat, MergeAt, MeshOp, SelectHow, SelectMode};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::bsp_edit::{BspAction, BspStatus, mode_name};
use crate::app::bsp_surgery::{SealStatus, SurgeryAction};
use geometry_edit::mesh_edit::seal::Seal;
use geometry_edit::{SnipKind, move_matrix};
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
const STATE: &str = r#"{"target":"string|null","geometry":"render|both|null (both while edits rebuild the level collision)","area":"string","local":"boolean","mode":"vert|edge|face","selected":"integer","verts":"integer","faces":"integer","ops":"integer","collision":"{state:file|in_step|pending|stale,removed?,added?}","keep_collision":"boolean","lightmap_stale":"integer","needs_rebake":"boolean","class":"unchanged|in_place|grown_raw|grown_blocks","save_refusal":"string|null","sealed":"{sealed:boolean,open:integer,non_manifold:integer}","instance":"{definition,placement}|null"}"#;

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
        "Select in the open area, in `mode` when given (`mode` alone only switches it): `ids` of the mode's kind with `op` (set, add, remove, toggle; default set), or `all`, `none`, `invert`, `coplanar` (the selected faces grown to the faces joined to them in their plane, within `angle` degrees, default 1, and `distance`, default 0.01), or `box` ({lo, hi} in the area's space, the world for a cluster: a vertex inside, an edge or face with every vertex inside), or `lasso` ({eye, points}: the faces whose every corner, seen from `eye`, falls inside the polygon `points` drawn in a plane in front of it). One undo step",
        r#"{"mode?":"vert|edge|face","ids?":"[integer]","op?":"set|add|remove|toggle","all?":"boolean","none?":"boolean","invert?":"boolean","coplanar?":"boolean","angle?":"number","distance?":"number","box?":"{lo:[x,y,z],hi:[x,y,z]}","lasso?":"{eye:[x,y,z],points:[[x,y,z]]}"}"#,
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
        m::BSP_MESH_REBUILD_COLLISION,
        "Rebuild stale collision, portals and pathfinding for all edited clusters of the open area or whole BSP. One undo step. A refusal leaves the geometry and history unchanged",
        "{}",
        r#"{"bsp":"string (tag id, hex)","collision":"{state:in_step,removed:integer,added:integer}"}"#,
        "{}",
    ),
    def(
        m::BSP_MESH_UNDO,
        "Undo the map's last step (with `redo`, redo it): a geometry edit comes back with its collision rebuild",
        r#"{"redo?":"boolean"}"#,
        STATE,
        "{}",
    ),
    def(
        m::BSP_MESH_SELECT_CONNECTED,
        "BSP surgery: the selected faces grown over shared edges to the connected piece (a tree, a rock, a pillar), stopping at a crease sharper than `angle` degrees (default 60; null never stops), with `concave` (default true) only at a valley where the piece meets the ground, and with `material` (default true) where the material changes. One undo step",
        r#"{"angle?":"number|null","concave?":"boolean","material?":"boolean"}"#,
        STATE,
        r#"{"angle":60}"#,
    ),
    def(
        m::BSP_MESH_SNIP,
        "BSP surgery: snip the selected piece. `to` `instance` (default) makes it a new instanced geometry definition placed where it stood, then moved by `translate` and turned `rotate` degrees about up, and caps the hole. With `copy` the source stays intact. Both instance modes require a closed piece with compilable collision. Give an instance its original role and mark a distinctive landmark with landmark:true. An instance is a piece of its own until bsp.mesh.settle or a save makes it part of the level. `structure` moves it (with `copy`, copies it) within the cluster, caps the old hole and its foot, and stitches a foot landing flat in one face into that face. Edits to the structure keep it sealed and rebuild its collision in step, or the snip is REFUSED with the reason and changes nothing; bsp.mesh.sealed then lists the edges that would have opened. One undo step",
        r#"{"role?":"string (original function)","landmark?":"boolean","to?":"instance|structure","translate?":"[x,y,z]","rotate?":"number","copy?":"boolean"}"#,
        STATE,
        r#"{"to":"instance"}"#,
    ),
    def(
        m::BSP_MESH_JOIN,
        "Snap the second single-placement definition to the first by matching two generated caps in the same BSP. Use cap indices from bsp.mesh.sealed. Replaces both placements with one joined instance, removing both caps and checking the seal and collision. The first placement anchors the result. Session only. One undo step",
        r#"{"first":"integer","first_cap":"integer","second":"integer","second_cap":"integer"}"#,
        STATE,
        r#"{"first":0,"first_cap":0,"second":1,"second_cap":0}"#,
    ),
    def(
        m::BSP_MESH_TRANSFORM,
        "BSP surgery: move the selected piece within the structure by `translate` and `rotate` (degrees about up), or with `copy` place a copy (as bsp.mesh.snip to structure); or with `instance` ({definition, placement}), move that snipped instance's placement, or with `copy` place another. Placements stay rigid with one scale. REFUSED with the reason when the structure would not stay sealed. One undo step",
        r#"{"translate?":"[x,y,z]","rotate?":"number","copy?":"boolean","instance?":"{definition:integer,placement:integer}"}"#,
        STATE,
        r#"{"translate":[0,0,0.5]}"#,
    ),
    def(
        m::BSP_MESH_SETTLE,
        "BSP surgery: set every placed piece (bsp.mesh.snip `to` `instance`, bsp.mesh.join) into the room it was cut from, as faces of it with their materials and texture coordinates. A piece standing flat in a face is stitched into it, any other stays a closed shell. What bsp.mesh.save does first, for the format's own instances are not written. The level collision is rebuilt in step. REFUSED with the reason when there is none or the level would not stay sealed (bsp.mesh.sealed then lists the edges). One undo step, which gives the placed pieces back",
        "{}",
        STATE,
        "{}",
    ),
    def(
        m::BSP_MESH_SEALED,
        "BSP surgery's seal checker over the structure of the open area or the whole BSP (its open clusters, welded by position): `open` edges (one face) and `non_manifold` edges (three or more), each as two end points; `refused`, the edges the last refused surgery would have opened; and the pieces snipped to instances with local bounds, material slots and placements",
        "{}",
        r#"{"sealed":"boolean","open":"integer","non_manifold":"integer","open_edges":"[[[x,y,z],[x,y,z]]]","non_manifold_edges":"[[[x,y,z],[x,y,z]]]","refused":"{open_edges,non_manifold_edges}|null","instances":"[{definition,from,sources:[{map,from,pivot,role,landmark}],faces,bounds:{min,max},materials,crossing,caps:[{center,normal,corners}],placements:[{position,basis,scale}]}]"}"#,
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
    let mut v = state_json(s.as_ref(), app.bsp.keep_collision);
    if let Some(seal) = seal_status(app) {
        let s = &seal.seal;
        v["sealed"] = json!({"sealed": s.is_sealed(), "open": s.open.len(), "non_manifold": s.non_manifold.len()});
    }
    v["instance"] = match app.surgery.instance {
        Some((definition, placement)) => json!({"definition": definition, "placement": placement}),
        None => Value::Null,
    };
    v
}

fn edges_json(s: &Seal) -> Value {
    json!({"open_edges": s.open, "non_manifold_edges": s.non_manifold})
}

/// The seal of the structure of the open area, or of the whole BSP.
fn seal_status(app: &App) -> Option<SealStatus> {
    app.modeling.seal_status().or_else(|| Some(app.modeling.seal_of(app.bsp.whole.as_ref()?.tag)))
}

/// `bsp.mesh.sealed`'s answer.
fn sealed(app: &App) -> Result<Value, RpcError> {
    let seal = seal_status(app)
        .ok_or_else(|| err(code::NO_DOCUMENT, "no area of the level is open (bsp.mesh.pick or area.select)"))?;
    let s = &seal.seal;
    let instances: Vec<Value> = app
        .modeling
        .session
        .snipped()
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let placements: Vec<Value> = d
                .placements
                .iter()
                .map(|p| json!({"position": p.position, "basis": p.basis, "scale": p.scale}))
                .collect();
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for v in d.mesh.vert_ids() {
                let p = d.mesh.position(v);
                for k in 0..3 {
                    min[k] = min[k].min(p[k]);
                    max[k] = max[k].max(p[k]);
                }
            }
            let caps: Vec<Value> = d.caps.iter().map(|&f| json!({
                "center": d.mesh.face_center(f), "normal": d.mesh.face_normal(f), "corners": d.mesh.face_verts(f).len(),
            })).collect();
            let materials: std::collections::BTreeSet<_> = d.mesh.face_ids().map(|f| d.mesh.face_material(f)).collect();
            let sources: Vec<_> = d.sources.iter().map(|s| json!({
                "map": app.session.map_name(), "from": s.from.id(), "pivot": s.pivot,
                "role": s.role, "landmark": s.landmark,
            })).collect();
            json!({
                "sources": sources, "definition": i, "from": d.from.id(), "faces": d.mesh.face_count(),
                "bounds": {"min": min, "max": max}, "materials": materials, "caps": caps, "crossing": d.crossing, "placements": placements,
            })
        })
        .collect();
    Ok(json!({
        "sealed": s.is_sealed(),
        "open": s.open.len(),
        "non_manifold": s.non_manifold.len(),
        "open_edges": s.open,
        "non_manifold_edges": s.non_manifold,
        "refused": seal.refused.as_ref().map(edges_json),
        "instances": instances,
    }))
}

/// The move and turn of `translate` and `rotate`.
fn moved(p: &P) -> Result<[[f32; 4]; 3], RpcError> {
    Ok(move_matrix(p.opt_vec3("translate")?.unwrap_or([0.0; 3]), p.opt_f32("rotate")?.unwrap_or(0.0)))
}

fn surgery(app: &mut App, a: SurgeryAction) -> Result<(), RpcError> {
    run(app, Action::Bsp(BspAction::Surgery(a)))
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

/// Whether a piece can be cut out: an area is open, or the whole BSP is.
fn can_cut(app: &App) -> Result<(), RpcError> {
    if app.bsp.whole.is_some() { Ok(()) } else { open(app).map(|_| ()) }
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
        m::BSP_MESH_REBUILD_COLLISION => {
            if app.bsp.whole.is_none() {
                open(app)?;
            }
            let tag = app.bsp_rebuild_tag().map_err(|why| err(code::REFUSED, why))?;
            run(app, Action::Bsp(BspAction::RebuildCollision(tag)))?;
            let level = app.modeling.session.level_change(tag)
                .ok_or_else(|| err(code::REFUSED, "No rebuilt collision for this BSP"))?;
            Ok(json!({
                "bsp": format!("{:08x}", tag.0),
                "collision": {
                    "state": "in_step",
                    "removed": level.rebuilt.removed,
                    "added": level.rebuilt.added,
                },
            }))
        }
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
            if let Some(l) = p.get("lasso") {
                if !ops.is_empty() {
                    step(app, t, ops, None)?;
                }
                let eye: [f32; 3] = serde_json::from_value(l["eye"].clone())
                    .map_err(|e| err(code::INVALID_PARAMS, format!("lasso.eye: {e}")))?;
                let points: Vec<[f32; 3]> = serde_json::from_value(l["points"].clone())
                    .map_err(|e| err(code::INVALID_PARAMS, format!("lasso.points: {e}")))?;
                let how = select_how(p)?;
                surgery(app, SurgeryAction::SelectLasso { eye, points, how })?;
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
        m::BSP_MESH_SELECT_CONNECTED => {
            can_cut(app)?;
            let c = &mut app.surgery.connected;
            if p.0.get("angle").is_some_and(Value::is_null) {
                c.angle = None;
            } else if let Some(a) = p.opt_f32("angle")? {
                c.angle = Some(a.clamp(0.0, 180.0));
            }
            if p.has("concave") {
                c.concave_only = p.bool("concave")?;
            }
            if p.has("material") {
                c.material = p.bool("material")?;
            }
            surgery(app, SurgeryAction::SelectConnected)?;
            Ok(state(app))
        }
        m::BSP_MESH_SNIP => {
            can_cut(app)?;
            let matrix = moved(p)?;
            let to = match p.opt_str("to")?.unwrap_or("instance") {
                "instance" if p.bool("copy")? => SnipKind::InstanceCopy,
                "instance" => SnipKind::Instance,
                "structure" => SnipKind::Structure { copy: p.bool("copy")? },
                other => return Err(err(code::INVALID_PARAMS, format!("to: {other:?} is not instance or structure"))),
            };
            let role = p.opt_str("role")?.map(str::trim);
            let landmark = p.bool("landmark")?;
            if role == Some("") || (landmark && role.is_none()) {
                return Err(err(code::INVALID_PARAMS, "give the original role of the piece"));
            }
            if role.is_some() && matches!(to, SnipKind::Structure { .. }) {
                return Err(err(code::INVALID_PARAMS, "role applies to a snipped instance"));
            }
            surgery(app, SurgeryAction::Snip { to, matrix, role: role.map(str::to_owned), landmark })?;
            Ok(state(app))
        }
        m::BSP_MESH_JOIN => {
            let first = (p.usize("first")?, p.usize("first_cap")?);
            let second = (p.usize("second")?, p.usize("second_cap")?);
            surgery(app, SurgeryAction::Join { first, second })?;
            Ok(state(app))
        }
        m::BSP_MESH_TRANSFORM => {
            let (matrix, copy) = (moved(p)?, p.bool("copy")?);
            match p.get("instance") {
                Some(v) => {
                    let at = |k: &str| {
                        v.get(k)
                            .and_then(Value::as_u64)
                            .map(|n| n as usize)
                            .ok_or_else(|| err(code::INVALID_PARAMS, format!("instance.{k}: give a whole number")))
                    };
                    let (definition, placement) = (at("definition")?, at("placement")?);
                    surgery(app, SurgeryAction::Place { definition, placement, matrix, copy })?;
                }
                None => {
                    can_cut(app)?;
                    surgery(app, SurgeryAction::Snip { to: SnipKind::Structure { copy }, matrix, role: None, landmark: false })?;
                }
            }
            Ok(state(app))
        }
        m::BSP_MESH_SETTLE => {
            surgery(app, SurgeryAction::Settle)?;
            Ok(state(app))
        }
        m::BSP_MESH_SEALED => sealed(app),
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
    let how = select_how(p)?;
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

/// `op`: how a selection joins the one there.
fn select_how(p: &P) -> Result<SelectHow, RpcError> {
    Ok(match p.opt_str("op")?.unwrap_or("set") {
        "set" => SelectHow::Set,
        "add" => SelectHow::Add,
        "remove" => SelectHow::Remove,
        "toggle" => SelectHow::Toggle,
        other => return Err(err(code::INVALID_PARAMS, format!("op: {other:?} is not set, add, remove or toggle"))),
    })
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
