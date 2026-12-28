//! `shader.view`, `shader.edit` and `shader.graph.*`: shaders as nodes and
//! wires ([`super::Provider`], registered in [`super::seams`]). The first
//! two are a retail shader tag (`shad`) on its draft; the rest are shaders
//! of our own, which are files. The documents are `shader-edit`'s
//! (docs/tools/shader-edit/shader-documents.md) and what is open is
//! `app::shader_edit`'s. docs/apps/studio/agent-api/agent-api-methods-assets.md,
//! "Effects and shaders as documents".

use std::path::PathBuf;

use scenario_edit::native_view::preview::{self, Shape};
use serde_json::{Value, json};
use shader_edit::graph::{self, End, Graph, Kind, Loose, NodeId, ObjectBlock, Op, Template, Type};
use shader_edit::instance::{Edit, choices, curve_words};
use studio_proto::{code, method as m};

use super::effect::typed;
use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, def, err, shader, tag_fields};
use crate::App;
use crate::app::graph_picture::{BACKGROUND, Mesh, Painter, Shown, Target};
use crate::app::shader_edit::OpenGraph;

/// The provider, with the device `shader.graph.render` draws on once it
/// has been asked to.
#[derive(Default)]
pub struct ShaderGraph {
    gpu: Option<Result<(Gpu, Painter), String>>,
}

const VIEW: MethodDef = def(
    m::SHADER_VIEW,
    "A shader tag (shad) as nodes and wires, with its unsaved edits: what drives each curve (time or a function of the object), the curves, the slots they and the template use (pictures, colours, numbers), the passes that read them and the shader. Each node has a place in a layout, and each wire its curve as four points. settings are the shader's own values, curves the animated ones with the game's bytes. no_template says why the passes are missing: then the slots still read and change, and nothing is animated or stopped",
    r#"{"tag":"string","lod?":"integer (default 0, the nearest)"}"#,
    r#"{"tag":"string","template":"string|null","no_template":"string|null","nodes":"[{id:time|shader|{object}|{curve}|{slot:{kind,index}}|{pass:{layer,pass}},title,detail,fields:[{label,path,value}],rect:{at:[x,y],size:[w,h]}}]","wires":"[{from,to,into,line:[[x,y],[x,y],[x,y],[x,y]]}]","settings":"[{path,label,value,choices}]","curves":"[{index,words,by,function:[byte]}]","problems":"[string]"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor"}"#,
);

const SHADER_EDIT: MethodDef = def(
    m::SHADER_EDIT,
    "Edit a shader tag, as one undo step: every edit or none. Each has edit: bitmap {slot, path, images}; image {slot, image}; softness {slot, levels}; colour {slot, argb}; vector {slot, value}; curve {curve, function}; drive {curve, by}; animate {slot: {kind, index}, part, by, function}; stop {curve}; setting {path, value}. by is {by: time, seconds} or {by: object, function, range}; a function is the game's bytes; a value is {number}, {whole}, {colour}, {text}, {choice} or {flags}. A drag sends the whole change each time with the same run: its edits are one undo step. A list the shader shares with another tag gets room of its own, which needs map growth on",
    r#"{"tag":"string","edits":"[{edit,...}]","run?":"integer"}"#,
    r#"{"tag":"string","done":"[string] (what each edit did)","problems":"[string]"}"#,
    r#"{"tag":"shad:levels\\test\\shaders\\floor","edits":[{"edit":"colour","slot":0,"argb":4286611584}]}"#,
);

const STATE: &str = r#"{"graph":"integer","name":"string","template":"string|null","path":"string|null","changed":"boolean","can_undo":"boolean","can_redo":"boolean","look":"{cover:solid|cut_out|blend|add,two_sided}","nodes":"[{id,kind,name?,at,values?,title,rect:{at,size},inputs:[{id,label,ty,unwired,at,value?}],outputs:[{id,label,ty,at}]}]","wires":"[{to:{node,port},from:{node,port},line:[[x,y],[x,y],[x,y],[x,y]]}]","problem":"string|null (what stops it compiling)"}"#;

const NEW: MethodDef = def(
    m::SHADER_GRAPH_NEW,
    "Start a shader of our own, from a template, from a shader tag of the open map (with left, what of it no node stands for) or as a surface alone. It is open until it is closed, and has no file until it is saved. Answers it as shader.graph.read does",
    r#"{"template?":"glow_strip|metal|glass|energy_shield|hologram|water|skin","tag?":"shad tag","name?":"string","object?":"object tag to compare with the ball in the Preview pane"}"#,
    STATE,
    r#"{"template":"hologram"}"#,
);

const OPEN: MethodDef = def(
    m::SHADER_GRAPH_OPEN,
    "Open a saved shader graph (.h2shader). One that is open already is the same graph, with its unsaved changes",
    r#"{"path":"string"}"#,
    STATE,
    r#"{"path":"$OUT/strip.h2shader"}"#,
);

const LIST: MethodDef = def(
    m::SHADER_GRAPH_LIST,
    "The shader graphs that are open",
    "{}",
    r#"{"graphs":"[{graph,name,path,changed}]"}"#,
    "{}",
);

const READ: MethodDef = def(
    m::SHADER_GRAPH_READ,
    "A shader graph: its nodes with where they, their inputs and their outputs are, its wires with their curves as four points, and what stops it compiling, if anything",
    r#"{"graph":"integer"}"#,
    STATE,
    r#"{"graph":1}"#,
);

const EDIT: MethodDef = def(
    m::SHADER_GRAPH_EDIT,
    "Edit a shader graph, as one undo step: every edit or none. Each has op: start {template} (null for a surface alone; the name stays); add {kind, at}; remove {nodes}; take_out {nodes} (what fed each goes to what it gave); off {nodes, off}; replace {node, kind}; group {nodes, name} (no name ungroups); bend {to, bends}; move {nodes, by}; arrange {places: [{node, at}]}; name {node, name}; settings {node, kind}; value {node, input, value}; reset {node, input}; connect {from, to}; disconnect {to}; look {look}; rename {name}; paste {clip, by}. A kind is as shader.graph.kinds gives it, an end is {node, port}, a value is {number}, {uv} or {colour}. An edit names nodes by the number they get, one more each time. A drag's edits have the same run and are one undo step. program says whether the shader has to be compiled again; otherwise only its values changed",
    r#"{"graph":"integer","edits":"[{op,...}]","run?":"integer"}"#,
    r#"{"graph":"integer","done":"[string]","changed":"boolean","program":"boolean","nodes":"[integer] (those it made)","problem":"string|null"}"#,
    r#"{"graph":1,"edits":[{"op":"add","kind":{"pulse":{"wave":"smooth"}},"at":[-400,300]}]}"#,
);

const SELECT: MethodDef = def(
    "shader.graph.select",
    "Select and reveal an existing node when its shader graph is drawn, and show its Properties. The node number is from shader.graph.read. problems also opens that graph's Problems pane. above puts the preview above the graph (true) or in the pane beside it (false)",
    r#"{"graph":"integer","node":"integer","problems?":"boolean","above?":"boolean"}"#,
    r#"{"graph":"integer","node":"integer"}"#,
    r#"{"graph":1,"node":3}"#,
);

const UNDO: MethodDef = def(
    m::SHADER_GRAPH_UNDO,
    "Undo a shader graph's last step, or with redo do an undone one again. done is false when there is none",
    r#"{"graph":"integer","redo?":"boolean"}"#,
    r#"{"done":"boolean","can_undo":"boolean","can_redo":"boolean"}"#,
    r#"{"graph":1}"#,
);

const TIDY: MethodDef = def(
    m::SHADER_GRAPH_TIDY,
    "Lay a shader graph out in columns by what feeds what, one undo step. With nodes, only those move; without, all but the surface",
    r#"{"graph":"integer","nodes?":"[integer]"}"#,
    STATE,
    r#"{"graph":1}"#,
);

const COPY: MethodDef = def(
    m::SHADER_GRAPH_COPY,
    "Nodes of a shader graph with the wires among them, for the paste edit in this graph or another. The surface is left out",
    r#"{"graph":"integer","nodes":"[integer]"}"#,
    r#"{"clip":"{nodes,wires}"}"#,
    r#"{"graph":1,"nodes":[1,2]}"#,
);

const KINDS: MethodDef = def(
    m::SHADER_GRAPH_KINDS,
    "The kinds of node to add, best first: those every word of words fits, and, for a wire let go of over the canvas, those it can go to, with the port. gives is what the output it was dragged off gives, takes what the input takes. Neither lists them all in menu order. With them, the templates",
    r#"{"words?":"string","gives?":"number|uv|colour|direction","takes?":"number|uv|colour|direction"}"#,
    r#"{"kinds":"[{kind,label,about,port?,inputs:[{id,label,ty,unwired}],outputs:[{id,label,ty}]}]","templates":"[{template,label,about}]"}"#,
    r#"{"words":"glow","takes":"colour"}"#,
);

const COMPILE: MethodDef = def(
    m::SHADER_GRAPH_COMPILE,
    "A shader graph as WGSL for ick's renderer: the text without its host's part, the pictures and object functions it reads in the order of their bindings, and the values its buffer holds. With show, one output of a node alone",
    r#"{"graph":"integer","show?":"{node,port}"}"#,
    r#"{"graph":"integer","wgsl":"string","pictures":"[{path,repeat}]","functions":"[string]","values":"[[number,number,number,number]]","glows":"boolean","look":"{cover,two_sided}"}"#,
    r#"{"graph":1}"#,
);

const RENDER: MethodDef = def(
    m::SHADER_GRAPH_RENDER,
    "A shader graph drawn on a shape as a PNG: a sphere, a square or an object of the open map, with its unsaved changes. On an object, material is the one of its materials the graph goes on (the answer's materials lists them, with the shader each has now), and without it every one; the others keep their own look. With show, one output of a node alone, as the node's small picture has it. yaw and pitch turn the camera, in degrees. The light and the sky it reflects are a plain room, not a level's. missing is the pictures the open map does not have, which draw grey",
    r#"{"graph":"integer","show?":"{node,port}","shape?":"sphere|quad|object (default sphere)","object?":"string","material?":"integer","size?":"[integer,integer] (each 16 to 2048, default 320 by 240)","time?":"number (seconds)","yaw?":"number","pitch?":"number","out?":"string"}"#,
    r#"{"graph":"integer","png":"string|null","width":"integer","height":"integer","covered":"integer (pixels that are not the background)","shape":"string","time":"number","materials":"[{material,shader}]","missing":"[string]","notes":"[string]"}"#,
    r#"{"graph":1,"size":[96,96],"out":"$OUT/hologram.png"}"#,
);

const SAVE: MethodDef = def(
    m::SHADER_GRAPH_SAVE,
    "Save a shader graph to its file, or to path, which becomes its file. The file is .h2shader",
    r#"{"graph":"integer","path?":"string"}"#,
    r#"{"graph":"integer","path":"string"}"#,
    r#"{"graph":1,"path":"$OUT/strip.h2shader"}"#,
);

const CLOSE: MethodDef = def(
    m::SHADER_GRAPH_CLOSE,
    "Close a shader graph. One with unsaved changes is refused without discard",
    r#"{"graph":"integer","discard?":"boolean"}"#,
    r#"{"closed":"integer"}"#,
    r#"{"graph":1,"discard":true}"#,
);

fn refused(e: impl ToString) -> agent_proto::RpcError {
    err(code::REFUSED, e.to_string())
}

fn value(v: impl serde::Serialize) -> Reply {
    serde_json::to_value(v).map_err(|e| err(code::FAILED, e.to_string()))
}

// ------------------------------------------------------------ a shader tag

fn view(app: &mut App, p: &P) -> Reply {
    let lod = p.opt_u64("lod")?.unwrap_or(0) as usize;
    let tag = tag_fields::resolve(app, p)?;
    let open = app.shader_doc(tag).map_err(refused)?;
    let shader = &open.shader;
    let view = shader.view(lod).map_err(refused)?;
    let places = view.places();
    let mut nodes = Vec::with_capacity(view.nodes.len());
    for (n, rect) in view.nodes.iter().zip(&places) {
        let mut node = value(n)?;
        node["rect"] = json!(rect);
        nodes.push(node);
    }
    let mut wires = Vec::with_capacity(view.wires.len());
    for w in &view.wires {
        let mut wire = value(w)?;
        wire["line"] = json!(view.line(w, &places).map(|line| [line]));
        wires.push(wire);
    }
    let settings: Vec<Value> = shader
        .settings()
        .iter()
        .map(|s| json!({"path": s.path, "label": s.label, "value": s.value, "choices": choices(s.path)}))
        .collect();
    let mut curves = Vec::new();
    for index in 0..shader.curves() {
        let f = shader.curve(index).map_err(refused)?;
        curves.push(json!({
            "index": index,
            "words": curve_words(&f),
            "by": shader.driver(index).map_err(refused)?,
            "function": f.to_bytes(),
        }));
    }
    Ok(json!({
        "tag": p.str("tag")?,
        "template": shader.template_path(),
        "no_template": open.no_template,
        "nodes": nodes,
        "wires": wires,
        "settings": settings,
        "curves": curves,
        "problems": problems(&open.shader, view.problems),
    }))
}

/// What a view could not show, and what of the template did not read.
fn problems(shader: &shader_edit::instance::ShaderTag, view: Vec<String>) -> Vec<String> {
    let mut out = view;
    for p in shader.template().iter().flat_map(|t| &t.problems) {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}

fn edit_shader(app: &mut App, p: &P) -> Reply {
    let edits: Vec<Edit> = typed(p, "edits")?;
    let run = p.opt_u64("run")?;
    let tag = tag_fields::resolve(app, p)?;
    app.edit_shader(tag, &edits, run).map_err(refused)?;
    let done: Vec<String> = edits.iter().map(Edit::label).collect();
    let after = app.shader_doc(tag).map_err(|e| err(code::FAILED, e))?;
    let view = after
        .shader
        .view(0)
        .map_err(|e| err(code::FAILED, e.to_string()))?;
    Ok(
        json!({"tag": p.str("tag")?, "done": done, "problems": problems(&after.shader, view.problems)}),
    )
}

// ----------------------------------------------------------- our own graphs

fn problem(g: &Graph) -> Option<String> {
    g.compile().err().map(|e| e.to_string())
}

fn state(open: &OpenGraph) -> Reply {
    let g = open.doc.graph();
    let mut nodes = Vec::with_capacity(g.nodes.len());
    for (n, shape) in g.nodes.iter().zip(g.shapes()) {
        let mut node = value(n)?;
        let mut inputs = Vec::new();
        for (port, at) in n.kind.inputs().iter().zip(&shape.inputs) {
            let mut input = value(port)?;
            input["at"] = json!(at);
            if let Some(v) = n.value(port.id) {
                input["value"] = json!(v);
            }
            inputs.push(input);
        }
        let mut outputs = Vec::new();
        for (port, at) in n.kind.outputs().iter().zip(&shape.outputs) {
            let mut output = value(port)?;
            output["at"] = json!(at);
            outputs.push(output);
        }
        node["title"] = json!(n.title());
        node["rect"] = json!(shape.rect);
        node["inputs"] = json!(inputs);
        node["outputs"] = json!(outputs);
        nodes.push(node);
    }
    let mut wires = Vec::with_capacity(g.wires.len());
    for w in &g.wires {
        let mut wire = value(w)?;
        wire["line"] = json!(g.line(w));
        wires.push(wire);
    }
    Ok(json!({
        "graph": open.id,
        "name": g.name,
        "template": g.template,
        "path": open.path,
        "changed": open.is_changed(),
        "can_undo": open.doc.can_undo(),
        "can_redo": open.doc.can_redo(),
        "look": g.look,
        "nodes": nodes,
        "wires": wires,
        "groups": g.groups,
        "problem": problem(g),
    }))
}

fn read(app: &App, id: u64) -> Reply {
    state(app.shader_graphs.get(id).map_err(refused)?)
}

fn new(app: &mut App, p: &P) -> Reply {
    let template: Option<Template> = if p.has("template") {
        Some(typed(p, "template")?)
    } else {
        None
    };
    if !p.has("tag") {
        let compare = if let Some(value) = p.get("object") {
            let id = crate::app::tag_api::lookup(app.shown_tags(), value).map_err(refused)?;
            app.graph_mesh(id).map_err(refused)?;
            Some((app.art_map(), id))
        } else { None };
        let made = app.shader_graphs.start(template, p.opt_str("name")?).map_err(refused)?;
        app.shader_graphs.compare = compare.map(|(map, id)| (made, map, id));
        return read(app, made);
    }
    if p.has("object") {
        return Err(err(code::INVALID_PARAMS, "Choose a template or blank graph for an object comparison"));
    }
    if template.is_some() || p.has("name") {
        return Err(err(
            code::INVALID_PARAMS,
            "tag: a graph made from a shader has its name and its nodes",
        ));
    }
    let tag = tag_fields::resolve(app, p)?;
    let id = app.graph_of(tag).map_err(refused)?;
    let mut answer = read(app, id)?;
    answer["left"] = json!(app.shader_graphs.get(id).map_err(refused)?.left);
    Ok(answer)
}

fn open(app: &mut App, p: &P) -> Reply {
    let path = PathBuf::from(p.str("path")?);
    let id = app.shader_graphs.load(&path).map_err(refused)?;
    read(app, id)
}

fn select(app: &mut App, p: &P) -> Reply {
    let graph = p.u64("graph")?;
    let node = u32::try_from(p.u64("node")?)
        .map_err(|_| err(code::INVALID_PARAMS, "node: a number from shader.graph.read"))?;
    let problems = p.bool("problems")?;
    let above = p.has("above").then(|| p.bool("above")).transpose()?;
    app.shader_graphs.pick(graph, NodeId(node), problems).map_err(refused)?;
    if let Some(above) = above {
        app.shader_graphs.stand_above(graph, above).map_err(refused)?;
    }
    Ok(json!({"graph": graph, "node": node}))
}

fn list(app: &App) -> Reply {
    let row = |g: &OpenGraph| json!({"graph": g.id, "name": g.doc.graph().name, "path": g.path, "changed": g.is_changed()});
    Ok(json!({"graphs": app.shader_graphs.all().iter().map(row).collect::<Vec<_>>()}))
}

fn edit(app: &mut App, p: &P) -> Reply {
    let id = p.u64("graph")?;
    let ops: Vec<Op> = typed(p, "edits")?;
    let done = app
        .shader_graphs
        .edit(id, &ops, p.opt_u64("run")?)
        .map_err(refused)?;
    let after = app.shader_graphs.get(id).map_err(refused)?;
    Ok(json!({
        "graph": id,
        "done": ops.iter().map(Op::label).collect::<Vec<_>>(),
        "changed": done.changed,
        "program": done.program,
        "nodes": done.nodes,
        "problem": problem(after.doc.graph()),
    }))
}

fn undo(app: &mut App, p: &P) -> Reply {
    let id = p.u64("graph")?;
    let done = app
        .shader_graphs
        .step(id, p.bool("redo")?)
        .map_err(refused)?;
    let doc = &app.shader_graphs.get(id).map_err(refused)?.doc;
    Ok(json!({"done": done, "can_undo": doc.can_undo(), "can_redo": doc.can_redo()}))
}

fn tidy(app: &mut App, p: &P) -> Reply {
    let id = p.u64("graph")?;
    let nodes: Vec<NodeId> = if p.has("nodes") {
        typed(p, "nodes")?
    } else {
        Vec::new()
    };
    let op = app
        .shader_graphs
        .get(id)
        .map_err(refused)?
        .doc
        .graph()
        .tidy(&nodes);
    app.shader_graphs.edit(id, &[op], None).map_err(refused)?;
    read(app, id)
}

fn copy(app: &App, p: &P) -> Reply {
    let nodes: Vec<NodeId> = typed(p, "nodes")?;
    let open = app.shader_graphs.get(p.u64("graph")?).map_err(refused)?;
    Ok(json!({"clip": open.doc.copy(&nodes)}))
}

fn kinds(p: &P) -> Reply {
    let wire = match (p.has("gives"), p.has("takes")) {
        (false, false) => None,
        (true, false) => Some(Loose::Gives(typed::<Type>(p, "gives")?)),
        (false, true) => Some(Loose::Takes(typed::<Type>(p, "takes")?)),
        (true, true) => return Err(err(code::INVALID_PARAMS, "give one of gives and takes")),
    };
    let mut out = Vec::new();
    for found in graph::find(p.opt_str("words")?.unwrap_or(""), wire) {
        let kind: Kind = found.kind.clone();
        let mut row = value(found)?;
        row["inputs"] = json!(kind.inputs());
        row["outputs"] = json!(kind.outputs());
        out.push(row);
    }
    let templates: Vec<Value> = Template::ALL
        .iter()
        .map(|t| json!({"template": t, "label": t.label(), "about": t.about()}))
        .collect();
    Ok(json!({"kinds": out, "templates": templates}))
}

/// The graph a call names, or with `show` one output of a node of it.
fn shown(app: &App, p: &P) -> Result<Graph, agent_proto::RpcError> {
    let open = app.shader_graphs.get(p.u64("graph")?).map_err(refused)?;
    let g = open.doc.graph();
    if p.has("show") {
        g.showing(&typed::<End>(p, "show")?).map_err(refused)
    } else {
        Ok(g.clone())
    }
}

fn compile(app: &App, p: &P) -> Reply {
    let id = p.u64("graph")?;
    let g = shown(app, p)?;
    let program = g.compile().map_err(refused)?;
    Ok(json!({
        "graph": id,
        "wgsl": program.wgsl,
        "pictures": program.pictures,
        "functions": program.functions,
        "values": g.values(),
        "glows": g.glows(),
        "look": program.look,
    }))
}

/// An angle in degrees, as radians.
fn angle(p: &P, name: &str, or: f32) -> Result<f32, agent_proto::RpcError> {
    Ok(p.opt_f32(name)?.map_or(or, f32::to_radians))
}

impl ShaderGraph {
    fn render(&mut self, app: &mut App, p: &P) -> Reply {
        let id = p.u64("graph")?;
        let g = shown(app, p)?;
        let program = g.compile().map_err(refused)?;
        let shape = shader::shape_of(app, p)?;
        let size = shader::size(p)?;
        let time = shader::clock(p)?;
        let on = match p.opt_u64("material")? {
            Some(m) => Some(u16::try_from(m).map_err(|_| {
                err(
                    code::INVALID_PARAMS,
                    "material is an object's material number",
                )
            })?),
            None => None,
        };
        let mesh = match shape {
            Shape::Sphere => Mesh::ball(),
            Shape::Quad => Mesh::sheet(),
            Shape::Object(object) => app.graph_mesh(object).map_err(refused)?,
        };
        if on.is_some_and(|m| mesh.parts.iter().all(|part| part.material != m)) {
            return Err(refused(
                "no part of this shape has that material: materials lists those it has",
            ));
        }
        let (yaw, pitch) = shape.view();
        let (yaw, pitch) = (angle(p, "yaw", yaw)?, angle(p, "pitch", pitch)?);
        let out = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => studio_proto::output_dir()
                .join("shader")
                .join(format!("graph_{id}_{}.png", shape.id())),
        };
        super::docs::outside_git(&out)?;
        let materials: Vec<Value> = mesh
            .shaders
            .iter()
            .map(|(m, shader)| json!({"material": m, "shader": shader}))
            .collect();
        let mut answer = json!({
            "graph": id, "png": null, "width": 0, "height": 0, "covered": 0,
            "shape": shape.id(), "time": time, "materials": materials, "missing": [], "notes": [],
        });
        let made = self.gpu.get_or_insert_with(|| {
            let gpu = Gpu::new().map_err(|e| format!("{e:#}"))?;
            let painter = Painter::new(&gpu.device, &gpu.queue);
            Ok((gpu, painter))
        });
        let (gpu, painter) = match made {
            Ok(made) => made,
            Err(e) => {
                answer["notes"] = json!([format!("no renderer here: {e}")]);
                return Ok(answer);
            }
        };
        // Another map can have been opened, or a picture changed, since.
        painter.forget_pictures();
        let mut notes = Vec::new();
        for (path, image) in app.graph_images(&painter.wants(&program)) {
            painter.take(&path, image.as_ref().ok());
            notes.extend(image.err());
        }
        let on_gpu = painter.shape(&mesh);
        let camera = preview::framing_fill(mesh.bounds, yaw, pitch, size, 0.86);
        let target = Target::new(&gpu.device, size);
        let block = ObjectBlock {
            seconds: time as f32,
            ..ObjectBlock::default()
        };
        let values = g.values();
        let shown = Shown {
            program: &program,
            values: &values,
            on,
        };
        painter.draw(&target, &on_gpu, Some(shown), &camera, &block, BACKGROUND);
        let failed = |e: String| err(code::FAILED, format!("{}: {e}", out.display()));
        let rgba = crate::headless::read_texture(&gpu.device, &gpu.queue, target.colour())
            .map_err(|e| failed(format!("{e:#}")))?;
        crate::headless::write_png(&out, &rgba, size[0], size[1])
            .map_err(|e| failed(format!("{e:#}")))?;
        answer["png"] = json!(out);
        answer["width"] = json!(size[0]);
        answer["height"] = json!(size[1]);
        answer["covered"] = json!(preview::covered(&rgba, BACKGROUND));
        answer["missing"] = json!(painter.lacks(&program));
        answer["notes"] = json!(notes);
        Ok(answer)
    }
}

fn save(app: &mut App, p: &P) -> Reply {
    let id = p.u64("graph")?;
    let to = p.opt_str("path")?.map(PathBuf::from);
    let path = app.shader_graphs.save(id, to.as_deref()).map_err(refused)?;
    Ok(json!({"graph": id, "path": path}))
}

fn close(app: &mut App, p: &P) -> Reply {
    let id = p.u64("graph")?;
    app.shader_graphs
        .close(id, p.bool("discard")?)
        .map_err(refused)?;
    Ok(json!({"closed": id}))
}

impl Provider for ShaderGraph {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            VIEW,
            SHADER_EDIT,
            NEW,
            OPEN,
            LIST,
            READ,
            EDIT,
            SELECT,
            UNDO,
            TIDY,
            COPY,
            KINDS,
            COMPILE,
            RENDER,
            SAVE,
            CLOSE,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::SHADER_VIEW => view(app, &p),
            m::SHADER_EDIT => edit_shader(app, &p),
            m::SHADER_GRAPH_NEW => new(app, &p),
            m::SHADER_GRAPH_OPEN => open(app, &p),
            m::SHADER_GRAPH_LIST => list(app),
            m::SHADER_GRAPH_READ => p.u64("graph").and_then(|id| read(app, id)),
            m::SHADER_GRAPH_EDIT => edit(app, &p),
            "shader.graph.select" => select(app, &p),
            m::SHADER_GRAPH_UNDO => undo(app, &p),
            m::SHADER_GRAPH_TIDY => tidy(app, &p),
            m::SHADER_GRAPH_COPY => copy(app, &p),
            m::SHADER_GRAPH_KINDS => kinds(&p),
            m::SHADER_GRAPH_COMPILE => compile(app, &p),
            m::SHADER_GRAPH_RENDER => self.render(app, &p),
            m::SHADER_GRAPH_SAVE => save(app, &p),
            m::SHADER_GRAPH_CLOSE => close(app, &p),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests;
