//! `bsp.whole.*`: the whole BSP as one editable mesh
//! (docs/apps/studio/bsp-editing.md, "The whole BSP"). Open every cluster
//! together, click or select across them (by ray, box, sphere, normal,
//! grown, shrunk, linked), run any op on the selection of every cluster as
//! one undo step with the level collision rebuilt once, and shape terrain
//! with the edits that read the whole surface: a soft (proportional)
//! move, a raise with falloff, smoothing and rounding off, a brush dab.
//! Undo and save are `bsp.mesh.undo` and `bsp.mesh.save`: the same map
//! history and the same write. Every edit is an `Action::Bsp`.

use agent_proto::RpcError;
use geometry_edit::CollisionState;
use geometry_edit::mesh_edit::{DeleteWhat, Falloff, MeshOp, SelectHow, SelectMode};
use geometry_edit::whole::Dab;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::bsp_edit::{BspAction, mode_name};
use crate::app::bsp_whole::{WholeAction, WholeSelect, WholeShape, WholeStatus};
use crate::app::{Action, Refused};

/// The whole BSP's provider.
#[derive(Default)]
pub struct BspWhole;

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef { name, summary, params, result, example, planned: None }
}

/// What every call answers: the whole BSP's state.
const STATE: &str = r#"{"open":"boolean","bsp":"string (tag id, hex)","label":"string","instances":"boolean","clusters":"integer","definitions":"integer","verts":"integer","faces":"integer","mode":"vert|edge|face|null","selected":"integer","selected_clusters":"integer","edited":"integer (clusters whose surface an edit changed)","collision":"{state:file|in_step|pending|stale,removed?,added?}","keep_collision":"boolean","lightmap_stale":"integer","needs_rebake":"boolean","can_undo":"boolean","save_refusal":"string|null"}"#;

const SHAPE_PARAMS: &str = r#"{"kind":"soft|raise|smooth|round_off|dab","translate?":"[x,y,z]","rotate?":"[x,y,z] radians","scale?":"[x,y,z]","pivot?":"[x,y,z]","distance?":"number (raise)","axis?":"[x,y,z]","radius?":"number (0 = the selection alone; default a third of the selection's size)","falloff?":"smooth|linear|sphere|constant","iterations?":"integer","factor?":"number","brush?":"raise|lower|smooth|flatten|pinch","centre?":"[x,y,z]","strength?":"number"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::BSP_WHOLE_OPEN,
        "Open every cluster of a structure BSP (`bsp`, a tag id in hex; default the picked area's, else the first) together as ONE editable mesh. The cluster split stays internal: each cluster is still its own section, and a save writes the changed ones and rebuilds the level collision, portals and pathfinding once. With `instances`, instanced geometry definitions open too (their own collision is not rebuilt: an edit of one is REFUSED while Keep collision in step is on). Clusters in a shared cache open for viewing only",
        r#"{"bsp?":"string","instances?":"boolean"}"#,
        STATE,
        "{}",
    ),
    def(
        m::BSP_WHOLE_CLOSE,
        "Leave the whole BSP. Edited clusters stay open and their edits still save",
        "{}",
        STATE,
        "{}",
    ),
    def(
        m::BSP_WHOLE_STATE,
        "The whole BSP: how many clusters and faces, the selection over them, the clusters an edit changed, where the level collision stands, the faces whose lightmap no longer fits (`needs_rebake`: bake them in the Environment tool) and why a save would be refused. `open` is false with none open",
        "{}",
        STATE,
        "{}",
    ),
    def(
        m::BSP_WHOLE_PICK,
        "A click in the World across every cluster: the element of `mode` (default the clusters' own, else face) under the ray from `origin` along `dir`, on whichever cluster the ray meets first. `extend` toggles it in the selection; a ray that meets nothing clears the selection. One undo step",
        r#"{"origin":"[x,y,z]","dir":"[x,y,z]","mode?":"vert|edge|face","extend?":"boolean"}"#,
        STATE,
        r#"{"origin":[1,1,2],"dir":[0,0,-1],"mode":"face"}"#,
    ),
    def(
        m::BSP_WHOLE_SELECT,
        "Select over every cluster, one undo step: `all`, `none`, `invert`, `linked` (everything joined to the selection over cluster seams), `grow` or `shrink` (one ring of faces over seams), `normal` ({dir?, angle?, linked?}: faces within `angle` degrees, default 30, of `dir`, default the selected faces' mean normal; `linked` keeps the ones joined to the selection, which picks the top of a hill from one face), `sphere` ({centre, radius, add?}: the faces whose centre is inside, a paint dab) or `box` ({lo, hi, op?, mode?} in the world)",
        r#"{"all?":"boolean","none?":"boolean","invert?":"boolean","linked?":"boolean","grow?":"boolean","shrink?":"boolean","normal?":"{dir?:[x,y,z],angle?:number,linked?:boolean}","sphere?":"{centre:[x,y,z],radius:number,add?:boolean}","box?":"{lo:[x,y,z],hi:[x,y,z],op?:set|add|remove|toggle,mode?:vert|edge|face}"}"#,
        STATE,
        r#"{"normal":{"dir":[0,0,1],"angle":10}}"#,
    ),
    def(
        m::BSP_WHOLE_OP,
        "One op on the selection of every cluster as ONE undo step, the level collision rebuilt once: `move` by `translate`, `extrude` by `distance` along the selected faces' mean normal (or `offset`), `delete`, `merge`, `dissolve`, `flip`, `subdivide` (`cuts`, edge mode), `set_material` (`material`: an index of the BSP's materials), or `ops`, a list of MeshOps as mesh.apply takes them. A transform with no pivot turns about the whole selection's centre. An edit the collision compiler or a portal refuses is REFUSED with the reason and changes nothing",
        r#"{"op?":"move|extrude|delete|merge|dissolve|flip|subdivide|set_material","translate?":"[x,y,z]","distance?":"number","offset?":"[x,y,z]","what?":"faces|edges|verts|only_faces","cuts?":"integer","material?":"integer","ops?":"[MeshOp]","merge?":"integer"}"#,
        STATE,
        r#"{"op":"move","translate":[0,0,0.25]}"#,
    ),
    def(
        m::BSP_WHOLE_SHAPE,
        "Shape terrain with the edits that read the whole surface, as one undo step with the level collision kept in step. `soft`: the selection moved by `translate`, turned by `rotate`, scaled by `scale` about `pivot` (the selection's centre), and every vertex within `radius` following by the falloff's share (Blender's proportional edit; `falloff` smooth, linear, sphere or constant). `raise`: the selection `distance` along `axis` (its mean normal), the surround following. `smooth`: `iterations` of moving `factor` of the way to the neighbours' centre. `round_off`: smooth with a radius, which bevels a plateau's edge into a dome. `dab`: a brush at `centre` (`brush` raise, lower, smooth, flatten or pinch, `strength`, `radius`, `axis`), on the existing vertices: subdivide first for detail. Vertices on both sides of a cluster seam move together",
        SHAPE_PARAMS,
        STATE,
        r#"{"kind":"raise","distance":2,"radius":3,"falloff":"smooth"}"#,
    ),
];

impl Provider for BspWhole {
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
fn run(app: &mut App, a: WholeAction) -> Result<(), RpcError> {
    app.perform(Action::Bsp(BspAction::Whole(a)), false).map(|_| ()).map_err(|r| match r {
        Refused::Failed(reason) => err(code::REFUSED, reason),
        other => super::scenario::refused(other),
    })
}

/// The whole BSP's state as JSON.
pub fn state_json(s: Option<&WholeStatus>, refusal: Option<String>) -> Value {
    let Some(s) = s else {
        return json!({ "open": false });
    };
    let collision = match s.collision {
        CollisionState::InStep { removed, added } => json!({"state": "in_step", "removed": removed, "added": added}),
        other => json!({"state": other.name()}),
    };
    json!({
        "open": true,
        "bsp": format!("{:08x}", s.tag.0),
        "label": s.label,
        "instances": s.instances,
        "clusters": s.clusters,
        "definitions": s.definitions,
        "verts": s.verts,
        "faces": s.faces,
        "mode": s.mode.map(mode_name),
        "selected": s.selected,
        "selected_clusters": s.selected_clusters,
        "edited": s.edited,
        "collision": collision,
        "keep_collision": s.keep_collision,
        "lightmap_stale": s.lightmap_stale,
        "needs_rebake": s.lightmap_stale > 0,
        "can_undo": s.can_undo,
        "save_refusal": refusal,
    })
}

fn state(app: &mut App) -> Value {
    let s = app.whole_status();
    let refusal = s.as_ref().and_then(|_| app.bsp_save_refusal());
    state_json(s.as_ref(), refusal)
}

fn parse_mode(v: Option<&str>) -> Result<Option<SelectMode>, RpcError> {
    Ok(match v {
        None => None,
        Some("vert") => Some(SelectMode::Vert),
        Some("edge") => Some(SelectMode::Edge),
        Some("face") => Some(SelectMode::Face),
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("mode: {other:?} is not vert, edge or face"))),
    })
}

fn falloff(p: &P) -> Result<Falloff, RpcError> {
    match p.opt_str("falloff")? {
        None => Ok(Falloff::Smooth),
        Some(s) => Falloff::parse(s)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("falloff: {s:?} is not smooth, linear, sphere or constant"))),
    }
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    app.sync_modeling();
    match method {
        m::BSP_WHOLE_STATE => Ok(state(app)),
        m::BSP_WHOLE_OPEN => {
            let tag = match p.opt_str("bsp")? {
                None => None,
                Some(s) => Some(map::TagId(
                    u32::from_str_radix(s.strip_prefix("0x").unwrap_or(s), 16)
                        .map_err(|_| err(code::INVALID_PARAMS, format!("bsp: {s:?} is not a tag id in hex")))?,
                )),
            };
            run(app, WholeAction::Open { tag, instances: p.bool("instances")? })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_CLOSE => {
            run(app, WholeAction::Close)?;
            Ok(state(app))
        }
        m::BSP_WHOLE_PICK => {
            let (origin, dir) = (p.vec3("origin")?, p.vec3("dir")?);
            if dir == [0.0; 3] {
                return Err(err(code::INVALID_PARAMS, "dir: give a direction, not zero"));
            }
            let mode = parse_mode(p.opt_str("mode")?)?;
            run(app, WholeAction::Pick { origin, dir, extend: p.bool("extend")?, mode })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_SELECT => {
            run(app, WholeAction::Select(select(p)?))?;
            Ok(state(app))
        }
        m::BSP_WHOLE_OP => {
            let (ops, merge) = ops(app, p)?;
            run(app, WholeAction::Op { ops, merge })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_SHAPE => {
            let shape = shape(app, p)?;
            run(app, WholeAction::Shape(shape))?;
            Ok(state(app))
        }
        _ => unreachable!("listed in METHODS"),
    }
}

/// `bsp.whole.select`'s one choice.
fn select(p: &P) -> Result<WholeSelect, RpcError> {
    if p.bool("all")? {
        return Ok(WholeSelect::All);
    }
    if p.bool("none")? {
        return Ok(WholeSelect::None);
    }
    if p.bool("invert")? {
        return Ok(WholeSelect::Invert);
    }
    if p.bool("linked")? {
        return Ok(WholeSelect::Linked);
    }
    if p.bool("grow")? {
        return Ok(WholeSelect::Grow);
    }
    if p.bool("shrink")? {
        return Ok(WholeSelect::Shrink);
    }
    if let Some(v) = p.get("normal") {
        let n = P(v);
        return Ok(WholeSelect::Normal {
            dir: n.opt_vec3("dir")?,
            angle: n.opt_f32("angle")?.unwrap_or(30.0).clamp(0.0, 180.0),
            linked: n.bool("linked")?,
        });
    }
    if let Some(v) = p.get("sphere") {
        let s = P(v);
        return Ok(WholeSelect::Sphere { centre: s.vec3("centre")?, radius: s.opt_f32("radius")?.unwrap_or(1.0).max(0.0), add: s.bool("add")? });
    }
    if let Some(v) = p.get("box") {
        let b = P(v);
        let how = match b.opt_str("op")?.unwrap_or("set") {
            "set" => SelectHow::Set,
            "add" => SelectHow::Add,
            "remove" => SelectHow::Remove,
            "toggle" => SelectHow::Toggle,
            other => return Err(err(code::INVALID_PARAMS, format!("box.op: {other:?} is not set, add, remove or toggle"))),
        };
        return Ok(WholeSelect::Box { lo: b.vec3("lo")?, hi: b.vec3("hi")?, mode: parse_mode(b.opt_str("mode")?)?, how });
    }
    Err(err(code::INVALID_PARAMS, "give all, none, invert, linked, grow, shrink, normal, sphere or box"))
}

/// `bsp.whole.op`'s params as MeshOps and a merge key.
fn ops(app: &App, p: &P) -> Result<(Vec<MeshOp>, Option<u64>), RpcError> {
    let merge = p.opt_u64("merge")?;
    if let Some(v) = p.get("ops") {
        if p.has("op") {
            return Err(err(code::INVALID_PARAMS, "give op or ops, not both"));
        }
        let ops = serde_json::from_value(v.clone()).map_err(|e| err(code::INVALID_PARAMS, format!("ops: {e}")))?;
        return Ok((ops, merge));
    }
    let (normal, _) = app.whole_frame();
    let mode = app
        .whole_targets()
        .first()
        .and_then(|t| app.modeling.session.mesh(*t))
        .map_or(SelectMode::Face, |m| m.selection().mode());
    let one = match p.str("op")? {
        "move" => {
            let d = p.vec3("translate")?;
            MeshOp::Transform { matrix: [[1.0, 0.0, 0.0, d[0]], [0.0, 1.0, 0.0, d[1]], [0.0, 0.0, 1.0, d[2]]], pivot: None }
        }
        "extrude" => {
            let offset = match (p.opt_vec3("offset")?, p.opt_f32("distance")?) {
                (Some(o), None) => o,
                (None, Some(d)) => normal.map(|c| c * d),
                (None, None) => normal.map(|c| c * app.modeling.tool.params.extrude),
                (Some(_), Some(_)) => return Err(err(code::INVALID_PARAMS, "give distance or offset, not both")),
            };
            if mode == SelectMode::Face { MeshOp::ExtrudeFaces { offset } } else { MeshOp::ExtrudeEdges { offset } }
        }
        "delete" => {
            let what = match p.opt_str("what")? {
                None => match mode {
                    SelectMode::Vert => DeleteWhat::Verts,
                    SelectMode::Edge => DeleteWhat::Edges,
                    SelectMode::Face => DeleteWhat::Faces,
                },
                Some(w) => serde_json::from_value(json!(w))
                    .map_err(|_| err(code::INVALID_PARAMS, format!("what: {w:?} is not faces, edges, verts or only_faces")))?,
            };
            MeshOp::Delete { what }
        }
        "merge" => MeshOp::Merge { at: geometry_edit::mesh_edit::MergeAt::Center },
        "dissolve" => MeshOp::Dissolve,
        "flip" => MeshOp::Flip,
        "subdivide" => MeshOp::Subdivide { cuts: p.opt_u64("cuts")?.unwrap_or(1).clamp(1, 16) as u32 },
        "set_material" => MeshOp::SetMaterial { material: p.u64("material")?.min(u64::from(u16::MAX)) as u16 },
        other => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("op: {other:?} is not move, extrude, delete, merge, dissolve, flip, subdivide or set_material (ops takes any MeshOp)"),
            ));
        }
    };
    Ok((vec![one], merge))
}

/// `bsp.whole.shape`'s params.
fn shape(app: &mut App, p: &P) -> Result<WholeShape, RpcError> {
    let falloff = falloff(p)?;
    let (normal, centre) = app.whole_frame();
    // A third of the selection's size, when no radius is given.
    let default_radius = || -> f32 {
        let meshes: Vec<_> = app.whole_targets().into_iter().filter_map(|t| app.modeling.session.mesh(t).cloned()).collect();
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for m in &meshes {
            for v in m.selection().verts().filter(|&v| m.is_vert(v)) {
                let q = m.position(v);
                for k in 0..3 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
        if lo[0] > hi[0] {
            return 1.0;
        }
        let d = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f32>().sqrt();
        (d / 3.0).max(0.5)
    };
    let radius = |p: &P| -> Result<f32, RpcError> { Ok(p.opt_f32("radius")?.map_or_else(default_radius, |r| r.max(0.0))) };
    match p.str("kind")? {
        "soft" => Ok(WholeShape::Soft {
            translate: p.opt_vec3("translate")?.unwrap_or([0.0; 3]),
            rotate: p.opt_vec3("rotate")?.unwrap_or([0.0; 3]),
            scale: p.opt_vec3("scale")?.unwrap_or([1.0; 3]),
            pivot: p.opt_vec3("pivot")?,
            radius: radius(p)?,
            falloff,
        }),
        "raise" => Ok(WholeShape::Raise { distance: p.opt_f32("distance")?.unwrap_or(1.0), axis: p.opt_vec3("axis")?, radius: radius(p)?, falloff }),
        "smooth" => Ok(WholeShape::Smooth {
            iterations: p.opt_u64("iterations")?.unwrap_or(1).clamp(1, 200) as u32,
            factor: p.opt_f32("factor")?.unwrap_or(0.5).clamp(0.0, 1.0),
            radius: p.opt_f32("radius")?.map_or(0.0, |r| r.max(0.0)),
            falloff,
        }),
        "round_off" => Ok(WholeShape::Smooth {
            iterations: p.opt_u64("iterations")?.unwrap_or(8).clamp(1, 200) as u32,
            factor: p.opt_f32("factor")?.unwrap_or(0.5).clamp(0.0, 1.0),
            radius: radius(p)?,
            falloff,
        }),
        "dab" => {
            let kind = p.opt_str("brush")?.unwrap_or("raise");
            let kind = Dab::parse(kind)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("brush: {kind:?} is not raise, lower, smooth, flatten or pinch")))?;
            Ok(WholeShape::Dab {
                kind,
                centre: match p.opt_vec3("centre")? {
                    Some(c) => c,
                    None => centre.ok_or_else(|| err(code::INVALID_PARAMS, "centre: give the dab's place, or select something"))?,
                },
                radius: p.opt_f32("radius")?.unwrap_or(2.0).max(0.01),
                strength: p.opt_f32("strength")?.unwrap_or(0.5),
                falloff,
                axis: p.opt_vec3("axis")?.unwrap_or(normal),
            })
        }
        other => Err(err(code::INVALID_PARAMS, format!("kind: {other:?} is not soft, raise, smooth, round_off or dab"))),
    }
}
