//! `bsp.whole.*`: the whole BSP as one editable mesh
//! (docs/apps/studio/bsp-editing.md, "The whole BSP"). Open every cluster
//! together, click or select across them (by ray, box, sphere, normal,
//! grown, shrunk, linked), run any op on the selection of every cluster as
//! one undo step with the level collision rebuilt once, and shape terrain
//! with the edits that read the whole surface: a soft (proportional)
//! move, a raise with falloff, smoothing and rounding off, a brush dab.
//! A live drag (`bsp.whole.drag`, `bsp.whole.drag_end`) is what the
//! viewport's G, R, S and gizmo send; `bsp.whole.key` is its keymap;
//! `bsp.whole.build` is the Geometry tool's operations and
//! `bsp.whole.check` whether the game takes the result (`bsp_build.rs`);
//! `bsp.whole.materials` and `op: set_material` retexture; `bsp.whole.paint`
//! paints a face's base map. Undo and save are `bsp.mesh.undo` and
//! `bsp.mesh.save`: the same map history and the same write (a painted
//! bitmap is saved by `bitmap.save`). Every edit is an `Action::Bsp`.

use agent_proto::RpcError;
use geometry_edit::CollisionState;
use geometry_edit::mesh_edit::{DeleteWhat, Falloff, MeshOp, SelectHow, SelectMode};
use crate::app::mesh_tool::ToolKey;
use geometry_edit::whole::Dab;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, bsp_build, err};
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
const STATE: &str = r#"{"open":"boolean","bsp":"string (tag id, hex)","label":"string","instances":"boolean","clusters":"integer","definitions":"integer","verts":"integer","faces":"integer","mode":"vert|edge|face|null","selected":"integer","selected_clusters":"integer","edited":"integer (clusters whose surface an edit changed)","collision":"{state:file|in_step|pending|stale,removed?,added?}","keep_collision":"boolean","lightmap_stale":"integer","needs_rebake":"boolean","can_undo":"boolean","trying":"{op,error:string|null}|null","save_refusal":"string|null","allow_unverified":"boolean (the person's switch Allow unverified geometry writes)"}"#;

const SHAPE_PARAMS: &str = r#"{"kind":"soft|raise|flatten|smooth|round_off|dab|transform","matrix?":"[[4],[4],[4]] (transform)","translate?":"[x,y,z]","rotate?":"[x,y,z] radians","scale?":"[x,y,z]","pivot?":"[x,y,z]","distance?":"number (raise)","axis?":"[x,y,z]","radius?":"number (0 = the selection alone; default a third of the selection's size)","falloff?":"smooth|linear|sphere|constant","iterations?":"integer","factor?":"number","brush?":"raise|lower|smooth|flatten|pinch","centre?":"[x,y,z]","strength?":"number"}"#;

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
        "The whole BSP: how many clusters and faces, the selection over them, the clusters an edit changed, where the level collision stands, the faces whose lightmap no longer fits (`needs_rebake`: bake them in the Light tool) and why a save would be refused. `open` is false with none open",
        "{}",
        STATE,
        "{}",
    ),
    def(
        m::BSP_WHOLE_PICK,
        "A click in the World across every cluster: the element of `mode` (default the clusters' own, else face) under the ray from `origin` along `dir`, on whichever cluster the ray meets first. `mode` `piece` takes every face joined to the one it meets, over seams, as far as bsp.mesh.select_connected's settings go. `extend` toggles it in the selection; a ray that meets nothing clears the selection. One undo step",
        r#"{"origin":"[x,y,z]","dir":"[x,y,z]","mode?":"vert|edge|face|piece","extend?":"boolean"}"#,
        STATE,
        r#"{"origin":[1,1,2],"dir":[0,0,-1],"mode":"face"}"#,
    ),
    def(
        m::BSP_WHOLE_SELECT,
        "Select over every cluster, one undo step: `all`, `none`, `invert`, `linked` (everything joined to the selection over cluster seams), `grow` or `shrink` (one ring of faces over seams), `room` (every face of one room, by its cluster's number), `normal` ({dir?, angle?, linked?}: faces within `angle` degrees, default 30, of `dir`, default the selected faces' mean normal; `linked` keeps the ones joined to the selection, which picks the top of a hill from one face), `sphere` ({centre, radius, add?, remove?}: the faces whose centre is inside, a paint dab), `box` ({lo, hi, op?, mode?} in the world) or `screen` ({shape, aspect?, op?, mode?, facing?}: a box (two corners) or a lasso (three points or more) on the picture the session's camera makes, in its 0..1, x right and y down; `facing`, default true, takes only what faces the eye)",
        r#"{"all?":"boolean","none?":"boolean","invert?":"boolean","linked?":"boolean","grow?":"boolean","shrink?":"boolean","room?":"integer","normal?":"{dir?:[x,y,z],angle?:number,linked?:boolean}","sphere?":"{centre:[x,y,z],radius:number,add?:boolean,remove?:boolean}","box?":"{lo:[x,y,z],hi:[x,y,z],op?:set|add|remove|toggle,mode?:vert|edge|face}","screen?":"{shape:[[u,v],...],aspect?:number,op?:set|add|remove|toggle,mode?:vert|edge|face,facing?:boolean}"}"#,
        STATE,
        r#"{"normal":{"dir":[0,0,1],"angle":10}}"#,
    ),
    def(
        m::BSP_WHOLE_OP,
        "One op on the selection of every cluster as ONE undo step, the level collision rebuilt once: `move` by `translate`, `extrude` by `distance` along the selected faces' mean normal (or `offset`), `delete`, `merge`, `dissolve`, `flip`, `subdivide` (`cuts`, edge mode), `set_material` (`material`: an index of the BSP's materials, or `shader`: a shader's tag name or id; one the BSP lacks is added to its materials in the same call, bsp.whole.materials), or `ops`, a list of MeshOps as mesh.apply takes them. A transform with no pivot turns about the whole selection's centre. An edit the collision compiler or a portal refuses is REFUSED with the reason and changes nothing",
        r#"{"op?":"move|extrude|delete|merge|dissolve|flip|subdivide|set_material","translate?":"[x,y,z]","distance?":"number","offset?":"[x,y,z]","what?":"faces|edges|verts|only_faces","cuts?":"integer","material?":"integer","shader?":"string","ops?":"[MeshOp]","merge?":"integer"}"#,
        STATE,
        r#"{"op":"move","translate":[0,0,0.25]}"#,
    ),
    def(
        m::BSP_WHOLE_SHAPE,
        "Shape terrain with the edits that read the whole surface, as one undo step with the level collision kept in step. `soft`: the selection moved by `translate`, turned by `rotate`, scaled by `scale` about `pivot` (the selection's centre), and every vertex within `radius` following by the falloff's share (Blender's proportional edit; `falloff` smooth, linear, sphere or constant). `raise`: the selection `distance` along `axis` (its mean normal), the surround following. `smooth`: `iterations` of moving `factor` of the way to the neighbours' centre. `round_off`: smooth with a radius, which bevels a plateau's edge into a dome. `flatten`: the selection laid onto one plane through its centre, facing as its faces do (level when no face is selected), the surround following. `dab`: a brush at `centre` (`brush` raise, lower, smooth, flatten or pinch, `strength`, `radius`, `axis`), on the existing vertices: subdivide first for detail. Vertices on both sides of a cluster seam move together",
        SHAPE_PARAMS,
        STATE,
        r#"{"kind":"raise","distance":2,"radius":3,"falloff":"smooth"}"#,
    ),
    def(
        m::BSP_WHOLE_DRAG,
        "One frame of a live drag, what the viewport's G, R, S and gizmo send: the drag's last frame is taken back and this one made from the surface as the drag found it, so a proportional (soft) edit reads the ground it began on, and the whole drag is one undo step whose level collision is rebuilt when it ends (bsp.whole.drag_end). The params are bsp.whole.shape's, and `kind: transform` with `matrix` (3 rows of 4, about `pivot`, else the origin)",
        SHAPE_PARAMS,
        STATE,
        r#"{"kind":"soft","translate":[0,0,0.5],"radius":3}"#,
    ),
    def(
        m::BSP_WHOLE_DRAG_END,
        "End the live drag: kept, its level collision rebuilt (a rebuild the compiler or a portal refuses takes it back, REFUSED with the reason), or with `cancel` taken back with nothing to redo. Also ends a paint selection's merged dabs",
        r#"{"cancel?":"boolean"}"#,
        STATE,
        "{}",
    ),
    def(
        m::BSP_WHOLE_KEY,
        "A command of the Blender keymap on the whole selection, with the Geometry tool's numbers (bsp.whole.build), one undo step: `vert`, `edge`, `face`, `extrude` (along the whole selection's mean normal), `inset`, `bevel`, `loop_cut` (through the edge under the ray `origin`/`dir`, else the lowest selected edge), `subdivide`, `delete`, `dissolve`, `merge` (at the whole selection's centre, so the copies along a seam meet), `weld`, `fill` (a bridge when two open loops of one area are selected), `duplicate`, `triangulate`, `tris_to_quads`, `flip`, `recalc_normals`, `all`, `deselect`, `invert`, `linked`, `more`, `less`. G, R and S are drags (bsp.whole.drag)",
        r#"{"key":"string","origin?":"[x,y,z]","dir?":"[x,y,z]"}"#,
        STATE,
        r#"{"key":"inset"}"#,
    ),
    def(
        m::BSP_WHOLE_MATERIALS,
        "The BSP's materials, for retexturing: each one's index, shader (tag id and name), the shader's base map (what bsp.whole.paint paints) and how many faces use it; `selected` is the material the selected faces share, or null",
        "{}",
        r#"{"materials":"[{index,shader:string|null,name,base:string|null,base_name:string|null,faces}]","selected":"integer|null"}"#,
        "{}",
    ),
    def(
        m::BSP_WHOLE_PAINT,
        "Paint at the ray (`origin`, `dir`) onto the base map of the face it meets, at the texture coordinate there, with the Textures tool's brush and colour (`size`, `color`, `opacity`, `hardness` set them first). Calls until `end` are one stroke and one undo step of the bitmap (`end` with a ray paints there first); a jump to another bitmap or across a texture seam starts a new stroke. The bitmap is shared by every face whose shader uses it; save it into a package with bitmap.save. A ray that meets nothing paints nothing; a face whose shader has no base map is REFUSED",
        r#"{"origin?":"[x,y,z]","dir?":"[x,y,z]","end?":"boolean","size?":"number","color?":"[r,g,b,a?]|#rrggbb","opacity?":"number","hardness?":"number"}"#,
        r#"{"painted":"{bitmap,name,uv:[u,v],material}|null","stroke":"boolean"}"#,
        r#"{"origin":[1,1,5],"dir":[0,0,-1],"size":2,"color":[255,0,0]}"#,
    ),
    def(
        m::BSP_WHOLE_BUILD,
        "One of the Geometry tool's operations on the selection of every cluster, as one undo step with the level collision rebuilt once: `pull` faces out or in (`taper` narrows the far end, `alone` pulls each along its own normal) or open edges out, `inset` faces, `bevel` edges, `cut` a loop round the ring through the edge under the ray (else the lowest selected edge), `divide` the selected edges, `slice` by a plane, `bridge` two open loops of one area, `fill`, `mirror`, `copy_half` (the half in front of the plane replaces the other), `weld`, `delete`. Numbers left out are the tool's own, and the ones given become the tool's. A pull makes no wall along a seam between two areas, and corners put on one side of a seam are put on the other. With `try` it is one frame of a live try: the last is taken back and this one made from the level as it was, until bsp.whole.drag_end keeps it or, with `cancel`, puts it back. An operation works on what is picked in the mode it is picked in: a level opens in points, and `bsp.whole.key {\"key\":\"face\"}` turns to faces. REFUSED with the reason changes nothing",
        bsp_build::PARAMS,
        STATE,
        r#"{"op":"inset","thickness":0.5}"#,
    ),
    def(
        m::BSP_WHOLE_CHECK,
        "Whether the game takes the level as edited: the edges the edits opened or gave three faces (the file's own are not counted), how full the level is of what the game holds (collision faces, rooms, openings between rooms, drawn corners in the fullest room), and each area whose save would be refused, with the reason",
        "{}",
        bsp_build::CHECK,
        "{}",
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
        "trying": s.trying.as_ref().map(|(op, error)| json!({"op": op.id(), "error": error})),
        "save_refusal": refusal,
    })
}

fn state(app: &mut App) -> Value {
    let s = app.whole_status();
    let refusal = s.as_ref().and_then(|_| app.bsp_save_refusal());
    let mut v = state_json(s.as_ref(), refusal);
    v["allow_unverified"] = json!(app.modeling.allow_unverified);
    v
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

/// The `origin` and `dir` params: a ray, or none.
fn ray(p: &P) -> Result<Option<([f32; 3], [f32; 3])>, RpcError> {
    match (p.opt_vec3("origin")?, p.opt_vec3("dir")?) {
        (Some(_), Some([0.0, 0.0, 0.0])) => Err(err(code::INVALID_PARAMS, "dir: give a direction, not zero")),
        (Some(o), Some(d)) => Ok(Some((o, d))),
        (None, None) => Ok(None),
        _ => Err(err(code::INVALID_PARAMS, "give origin and dir together")),
    }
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
            let extend = p.bool("extend")?;
            let name = p.opt_str("mode")?;
            run(app, if name == Some("piece") {
                WholeAction::PickPiece { origin, dir, extend }
            } else {
                WholeAction::Pick { origin, dir, extend, mode: parse_mode(name)? }
            })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_SELECT => {
            let camera = *app.session.camera();
            run(app, WholeAction::Select(select(p, &camera)?))?;
            Ok(state(app))
        }
        m::BSP_WHOLE_OP => {
            // A shader the BSP lacks gets a slot in the same call.
            if p.opt_str("op")? == Some("set_material")
                && !p.has("ops")
                && let Some(shader) = p.opt_str("shader")?
                && app.bsp.whole.is_some()
                && !app.whole_has_shader(shader)
            {
                let merge = p.opt_u64("merge")?;
                app.whole_op_new_slot(shader, merge).map_err(|why| err(code::REFUSED, why))?;
                return Ok(state(app));
            }
            let (ops, merge) = ops(app, p)?;
            run(app, WholeAction::Op { ops, merge })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_SHAPE => {
            let shape = shape(app, p)?;
            run(app, WholeAction::Shape(shape))?;
            Ok(state(app))
        }
        m::BSP_WHOLE_DRAG => {
            let shape = shape(app, p)?;
            run(app, WholeAction::Drag(shape))?;
            Ok(state(app))
        }
        m::BSP_WHOLE_DRAG_END => {
            run(app, WholeAction::DragEnd { cancel: p.bool("cancel")? })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_KEY => {
            let name = p.str("key")?;
            let key = key_named(name).ok_or_else(|| err(code::INVALID_PARAMS, format!("key: {name:?} is not a command of the keymap (see bsp.whole.key's summary)")))?;
            run(app, WholeAction::Key { key, ray: ray(p)? })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_BUILD => {
            let (op, tools) = bsp_build::tools(&app.bsp.build, p)?;
            let ray = ray(p)?;
            run(app, if p.bool("try")? { WholeAction::Try { op, tools, ray } } else { WholeAction::Build { op, tools, ray } })?;
            Ok(state(app))
        }
        m::BSP_WHOLE_CHECK => {
            let health = app.whole_health().ok_or_else(|| err(code::REFUSED, crate::app::bsp_whole::NOT_OPEN))?;
            Ok(bsp_build::health(&health))
        }
        m::BSP_WHOLE_MATERIALS => {
            let w = app.bsp.whole.clone().ok_or_else(|| err(code::REFUSED, crate::app::bsp_whole::NOT_OPEN))?;
            app.sync_tags();
            let faces = app.whole_material_faces();
            let name_of = |t: map::TagId| app.tags.tag(t).map(|t| t.name.clone());
            let list: Vec<Value> = w
                .materials
                .iter()
                .map(|m| {
                    json!({
                        "index": m.index,
                        "shader": m.shader.map(|t| format!("{:08x}", t.0)),
                        "name": m.name,
                        "base": m.base.map(|t| format!("{:08x}", t.0)),
                        "base_name": m.base.and_then(name_of),
                        "faces": faces.get(&m.index).copied().unwrap_or(0),
                    })
                })
                .collect();
            Ok(json!({ "materials": list, "selected": app.whole_selected_material() }))
        }
        m::BSP_WHOLE_PAINT => {
            if app.bsp.whole.is_none() {
                return Err(err(code::REFUSED, crate::app::bsp_whole::NOT_OPEN));
            }
            if let Some(size) = p.opt_f32("size")? {
                app.textures.brush.size = size.clamp(1.0, 512.0);
            }
            if let Some(o) = p.opt_f32("opacity")? {
                app.textures.brush.opacity = o.clamp(0.0, 1.0);
            }
            if let Some(h) = p.opt_f32("hardness")? {
                app.textures.brush.hardness = h.clamp(0.0, 1.0);
            }
            if let Some(c) = p.get("color") {
                app.textures.fg = super::bitmaps::color_of(c)?;
            }
            let ends = p.bool("end")?;
            if ends && !p.has("origin") && !p.has("dir") {
                run(app, WholeAction::PaintEnd)?;
                return Ok(json!({ "painted": null, "stroke": false }));
            }
            let (origin, dir) = (p.vec3("origin")?, p.vec3("dir")?);
            if dir == [0.0; 3] {
                return Err(err(code::INVALID_PARAMS, "dir: give a direction, not zero"));
            }
            let hit = app.desk().whole_hit(&scenario_edit::geometry::Ray { origin, dir });
            run(app, WholeAction::Paint { origin, dir })?;
            let painted = app.bsp.whole.as_ref().and_then(|w| w.painting).zip(hit).map(|((tag, _), h)| {
                json!({
                    "bitmap": format!("{:08x}", tag.0),
                    "name": app.tags.tag(tag).map(|t| t.name.clone()),
                    "uv": h.uv,
                    "material": h.material,
                })
            });
            if ends {
                run(app, WholeAction::PaintEnd)?;
            }
            Ok(json!({ "painted": painted, "stroke": app.textures.stroke.is_some() }))
        }
        _ => unreachable!("listed in METHODS"),
    }
}

/// `bsp.whole.select`'s one choice.
fn select(p: &P, camera: &scenario_edit::geometry::Camera) -> Result<WholeSelect, RpcError> {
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
    if let Some(n) = p.opt_usize("room")? {
        return Ok(WholeSelect::Room(u32::try_from(n).map_err(|_| err(code::INVALID_PARAMS, "room: a cluster's number"))?));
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
        let how = match (s.bool("add")?, s.bool("remove")?) {
            (_, true) => SelectHow::Remove,
            (true, false) => SelectHow::Add,
            (false, false) => SelectHow::Set,
        };
        return Ok(WholeSelect::Sphere { centre: s.vec3("centre")?, radius: s.opt_f32("radius")?.unwrap_or(1.0).max(0.0), how });
    }
    if let Some(v) = p.get("screen") {
        let b = P(v);
        let shape: Vec<[f32; 2]> = serde_json::from_value(b.get("shape").cloned().unwrap_or(Value::Null))
            .map_err(|_| err(code::INVALID_PARAMS, "screen.shape: [[u, v], ...], two corners or three points or more"))?;
        if shape.len() < 2 {
            return Err(err(code::INVALID_PARAMS, "screen.shape: two corners (a box) or three points or more (a lasso)"));
        }
        return Ok(WholeSelect::Screen {
            camera: *camera,
            aspect: b.opt_f32("aspect")?.unwrap_or(16.0 / 9.0).max(0.01),
            shape,
            mode: parse_mode(b.opt_str("mode")?)?,
            how: select_how(b.opt_str("op")?.unwrap_or("set"), "screen.op")?,
            facing: if b.has("facing") { b.bool("facing")? } else { true },
        });
    }
    if let Some(v) = p.get("box") {
        let b = P(v);
        let how = select_how(b.opt_str("op")?.unwrap_or("set"), "box.op")?;
        return Ok(WholeSelect::Box { lo: b.vec3("lo")?, hi: b.vec3("hi")?, mode: parse_mode(b.opt_str("mode")?)?, how });
    }
    Err(err(code::INVALID_PARAMS, "give all, none, invert, linked, grow, shrink, normal, sphere, box or screen"))
}

fn select_how(s: &str, field: &str) -> Result<SelectHow, RpcError> {
    Ok(match s {
        "set" => SelectHow::Set,
        "add" => SelectHow::Add,
        "remove" => SelectHow::Remove,
        "toggle" => SelectHow::Toggle,
        other => return Err(err(code::INVALID_PARAMS, format!("{field}: {other:?} is not set, add, remove or toggle"))),
    })
}

/// The keymap's commands by the names `bsp.whole.key` takes.
pub const KEYS: [(&str, ToolKey); 24] = [
    ("vert", ToolKey::Vert),
    ("edge", ToolKey::Edge),
    ("face", ToolKey::Face),
    ("extrude", ToolKey::Extrude),
    ("inset", ToolKey::Inset),
    ("bevel", ToolKey::Bevel),
    ("loop_cut", ToolKey::LoopCut),
    ("subdivide", ToolKey::Subdivide),
    ("delete", ToolKey::Delete),
    ("dissolve", ToolKey::Dissolve),
    ("merge", ToolKey::Merge),
    ("weld", ToolKey::Weld),
    ("fill", ToolKey::Fill),
    ("duplicate", ToolKey::Duplicate),
    ("triangulate", ToolKey::Triangulate),
    ("tris_to_quads", ToolKey::TrisToQuads),
    ("flip", ToolKey::Flip),
    ("recalc_normals", ToolKey::RecalcNormals),
    ("all", ToolKey::All),
    ("deselect", ToolKey::Deselect),
    ("invert", ToolKey::Invert),
    ("linked", ToolKey::Linked),
    ("more", ToolKey::More),
    ("less", ToolKey::Less),
];

fn key_named(name: &str) -> Option<ToolKey> {
    KEYS.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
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
    let (normal, _) = app.desk().whole_frame();
    let mode = app
        .desk()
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
                (None, None) => normal.map(|c| c * app.bsp.build.pull),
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
        "set_material" => MeshOp::SetMaterial { material: material_of(app, p)? },
        other => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("op: {other:?} is not move, extrude, delete, merge, dissolve, flip, subdivide or set_material (ops takes any MeshOp)"),
            ));
        }
    };
    Ok((vec![one], merge))
}

/// `set_material`'s material: an index of the BSP's list, or the one
/// whose shader is `shader` (a tag name or a hex id).
fn material_of(app: &App, p: &P) -> Result<u16, RpcError> {
    let list = app.bsp.whole.as_ref().map(|w| w.materials.as_slice()).unwrap_or(&[]);
    if let Some(name) = p.opt_str("shader")? {
        let id = u32::from_str_radix(name.strip_prefix("0x").unwrap_or(name), 16).ok();
        return list
            .iter()
            .find(|m| m.name == name || (id.is_some() && m.shader.map(|t| t.0) == id))
            .map(|m| m.index)
            .ok_or_else(|| {
                err(
                    code::REFUSED,
                    format!("{name:?} is not one of this BSP's {} materials (bsp.whole.materials)", list.len()),
                )
            });
    }
    let k = p.u64("material")?;
    if !list.is_empty() && k as usize >= list.len() {
        return Err(err(code::REFUSED, format!("material {k}: this BSP has {} materials", list.len())));
    }
    Ok(k.min(u64::from(u16::MAX)) as u16)
}

/// `bsp.whole.shape`'s params.
fn shape(app: &mut App, p: &P) -> Result<WholeShape, RpcError> {
    let falloff = falloff(p)?;
    let (normal, centre) = app.desk().whole_frame();
    // A third of the selection's size, when no radius is given.
    let default_radius = || -> f32 {
        let meshes: Vec<_> = app.desk().whole_targets().into_iter().filter_map(|t| app.modeling.session.mesh(t).cloned()).collect();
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
        "flatten" => Ok(WholeShape::Flatten { radius: radius(p)?, falloff }),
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
        "transform" => {
            let matrix: [[f32; 4]; 3] = serde_json::from_value(p.get("matrix").cloned().unwrap_or(Value::Null))
                .map_err(|_| err(code::INVALID_PARAMS, "matrix: three rows of four numbers"))?;
            Ok(WholeShape::Transform { matrix, pivot: p.opt_vec3("pivot")?, radius: p.opt_f32("radius")?.map_or(0.0, |r| r.max(0.0)), falloff })
        }
        other => Err(err(code::INVALID_PARAMS, format!("kind: {other:?} is not soft, raise, flatten, smooth, round_off, dab or transform"))),
    }
}
