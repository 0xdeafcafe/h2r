//! Shaders of our own: nodes, wires, and the WGSL they compile to, checked
//! by the front end wgpu reads it with.

use naga::{AddressSpace, TypeInner};
use shader_edit::canvas::{Rect, distance};
use shader_edit::graph::{
    Clip, Combine, Cooked, Cover, Document, End, Graph, HOST_PREVIEW, Hit, Kind, Look, Loose,
    MAX_NODES, MAX_TEXTURES, MAX_VALUES, NodeId, ObjectBlock, ObjectColour, Op, Program, Sum,
    Template, Type, Value, Wave, find, sampler_binding, texture_binding,
};

const SURFACE: NodeId = NodeId(0);

fn document() -> Document {
    Document::open(Graph::new("Test")).expect("a graph")
}

fn add(d: &mut Document, kind: Kind) -> NodeId {
    d.apply(&Op::Add {
        kind,
        at: [0.0, 0.0],
    })
    .expect("a node")
    .nodes[0]
}

fn connect(d: &mut Document, from: (NodeId, &str), to: (NodeId, &str)) {
    d.apply(&Op::Connect {
        from: End::new(from.0, from.1),
        to: End::new(to.0, to.1),
    })
    .expect("a wire");
}

fn refused(d: &mut Document, op: &Op) -> String {
    let before = d.graph().clone();
    let why = d.apply(op).expect_err("a refusal").to_string();
    assert_eq!(*d.graph(), before, "a refusal changes nothing");
    why
}

fn texture(path: &str) -> Kind {
    Kind::Texture {
        picture: path.to_owned(),
        repeat: true,
    }
}

/// Compiles and checks under the preview's host.
fn check(graph: &Graph, what: &str) -> (Program, naga::Module) {
    let program = graph.compile().unwrap_or_else(|e| panic!("{what}: {e}"));
    let source = program.module(HOST_PREVIEW);
    match shaders::validate(&source) {
        Ok((module, _)) => (program, module),
        Err(e) => panic!("{what}: {e}\n{source}"),
    }
}

/// The surface input an output of this type goes to.
fn use_output(d: &mut Document, node: NodeId, port: &str, ty: Type) {
    match ty {
        Type::Number => connect(d, (node, port), (SURFACE, "gloss")),
        Type::Colour => connect(d, (node, port), (SURFACE, "colour")),
        Type::Direction => connect(d, (node, port), (SURFACE, "normal")),
        Type::Uv => {
            let picture = add(d, texture("test/through"));
            connect(d, (node, port), (picture, "uv"));
            connect(d, (picture, "colour"), (SURFACE, "colour"));
        }
    }
}

#[test]
fn every_template_is_a_whole_shader() {
    for t in Template::ALL {
        let graph = t.graph();
        assert!(graph.problems().is_empty(), "{}", t.label());
        assert_eq!(graph.name, t.label());
        let (_, module) = check(&graph, t.label());
        let stages: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(stages, ["vs_object", "fs_main", "fs_glow"]);
        // Every node of it does something.
        let mut d = Document::open(graph).expect("a graph");
        let program = d.graph().compile().expect("a program");
        let ids: Vec<NodeId> = d
            .graph()
            .nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| *id != SURFACE)
            .collect();
        for id in ids {
            d.apply(&Op::Remove { nodes: vec![id] }).expect("a node");
            assert_ne!(
                d.graph().compile().expect("a program").wgsl,
                program.wgsl,
                "{} {id:?}",
                t.label()
            );
            assert!(d.undo());
        }
    }
}

#[test]
fn every_node_and_setting_compiles() {
    let mut kinds = Kind::all();
    kinds.extend(
        [Wave::Smooth, Wave::Triangle, Wave::Saw, Wave::Blink].map(|wave| Kind::Pulse { wave }),
    );
    kinds.extend(
        [
            Sum::Add,
            Sum::Subtract,
            Sum::Multiply,
            Sum::Power,
            Sum::Smaller,
            Sum::Larger,
        ]
        .map(|sum| Kind::Sum { sum }),
    );
    kinds.extend(
        [Combine::Add, Combine::Multiply, Combine::Screen].map(|how| Kind::Combine { how }),
    );
    kinds.extend(
        [
            ObjectColour::Primary,
            ObjectColour::Secondary,
            ObjectColour::Tertiary,
            ObjectColour::Quaternary,
        ]
        .map(|which| Kind::TeamColour { which }),
    );
    kinds.extend([
        texture("test/base"),
        Kind::Texture {
            picture: "test/base".into(),
            repeat: false,
        },
        Kind::Normal {
            picture: "test/bump".into(),
            repeat: true,
        },
        Kind::Detail {
            picture: "test/detail".into(),
        },
        Kind::Object {
            function: "primary_ammunition".into(),
        },
    ]);
    for kind in kinds {
        for out in kind.outputs() {
            let mut d = document();
            let node = add(&mut d, kind.clone());
            use_output(&mut d, node, out.id, out.ty);
            check(d.graph(), &format!("{} {}", kind.label(), out.id));
        }
    }
}

#[test]
fn every_input_takes_a_wire() {
    for kind in Kind::all() {
        for port in kind.inputs() {
            let mut d = document();
            let node = add(&mut d, kind.clone());
            let source = match port.ty {
                Type::Number => (add(&mut d, Kind::Time), "value"),
                Type::Uv => (add(&mut d, Kind::Scroll), "uv"),
                Type::Colour => (add(&mut d, Kind::Colour), "colour"),
                Type::Direction => (
                    add(
                        &mut d,
                        Kind::Normal {
                            picture: "test/bump".into(),
                            repeat: true,
                        },
                    ),
                    "normal",
                ),
            };
            connect(&mut d, source, (node, port.id));
            let out = &kind.outputs()[0];
            use_output(&mut d, node, out.id, out.ty);
            check(d.graph(), &format!("{} {}", kind.label(), port.id));
        }
    }
}

#[test]
fn every_cover_compiles() {
    for cover in [Cover::Solid, Cover::CutOut, Cover::Blend, Cover::Add] {
        let mut d = document();
        d.apply(&Op::Look {
            look: Look {
                cover,
                two_sided: true,
            },
        })
        .expect("a look");
        let (program, _) = check(d.graph(), &format!("{cover:?}"));
        assert_eq!(program.wgsl.contains("discard"), cover == Cover::CutOut);
        assert_eq!(
            cover.is_solid(),
            matches!(cover, Cover::Solid | Cover::CutOut)
        );
    }
}

#[test]
fn a_number_does_for_a_colour_as_a_grey() {
    let mut d = document();
    let time = add(&mut d, Kind::Time);
    connect(&mut d, (time, "value"), (SURFACE, "colour"));
    let (program, _) = check(d.graph(), "a grey");
    assert!(program.wgsl.contains("out.colour = vec3<f32>(n1);"));
}

#[test]
fn the_buffers_are_laid_out_as_the_shader_reads_them() {
    let mut d = document();
    let picture = add(&mut d, texture("test/base"));
    connect(&mut d, (picture, "colour"), (SURFACE, "colour"));
    let (_, module) = check(d.graph(), "layout");
    let layout = |name: &str| {
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .expect("a struct");
        let TypeInner::Struct { members, span } = &ty.inner else {
            panic!("{name} is a struct")
        };
        let members: Vec<(String, u32)> = members
            .iter()
            .map(|m| (m.name.clone().unwrap_or_default(), m.offset))
            .collect();
        (members, *span)
    };
    let (members, span) = layout("GraphObject");
    let at: Vec<(&str, u32)> = members.iter().map(|(n, o)| (n.as_str(), *o)).collect();
    assert_eq!(
        at,
        [
            ("eye", 0),
            ("light", 16),
            ("key_direction", 80),
            ("key_colour", 96),
            ("colours", 112),
            ("state", 176),
            ("functions", 192)
        ]
    );
    assert_eq!(span as usize, ObjectBlock::SIZE);
    assert_eq!(layout("GraphMaterial").1 as usize, MAX_VALUES * 16);

    let mut functions = [0.0; 8];
    functions[5] = 9.0;
    let block = ObjectBlock {
        eye: [1.0, 2.0, 3.0],
        seconds: 4.0,
        light: [[5.0; 3], [0.0; 3], [0.0; 3], [6.0; 3]],
        key_direction: [0.0, 0.0, 1.0],
        key_colour: [7.0; 3],
        colours: [[0.0; 3], [8.0; 3], [0.0; 3], [0.0; 3]],
        health: 0.25,
        shield: 0.5,
        functions,
    };
    let bytes = block.to_bytes();
    assert_eq!(bytes.len(), ObjectBlock::SIZE);
    let float = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
    let read = [0, 12, 16, 64, 88, 96, 128, 176, 180, 212].map(float);
    assert_eq!(read, [1.0, 4.0, 5.0, 6.0, 1.0, 7.0, 8.0, 0.25, 0.5, 9.0]);

    let mut bound: Vec<(u32, u32, bool)> = module
        .global_variables
        .iter()
        .filter_map(|(_, v)| {
            v.binding
                .as_ref()
                .map(|b| (b.group, b.binding, v.space == AddressSpace::Uniform))
        })
        .collect();
    bound.sort_unstable();
    assert_eq!(
        bound,
        [
            (0, 0, true),
            (1, 0, true),
            (1, texture_binding(0), false),
            (1, sampler_binding(0), false),
            (2, 0, false),
            (2, 1, true),
            (2, 2, false),
            (2, 3, false)
        ]
    );
}

#[test]
fn the_same_graph_gives_the_same_text() {
    let build = |order: [usize; 3]| {
        let mut d = document();
        let glow = add(&mut d, Kind::Glow);
        let pulse = add(&mut d, Kind::Pulse { wave: Wave::Smooth });
        let colour = add(&mut d, Kind::Colour);
        let wires = [
            ((glow, "colour"), (SURFACE, "glow")),
            ((pulse, "value"), (glow, "brightness")),
            ((colour, "colour"), (glow, "colour")),
        ];
        for i in order {
            connect(&mut d, wires[i].0, wires[i].1);
        }
        d.graph().clone()
    };
    let graph = build([0, 1, 2]);
    let program = graph.compile().expect("a program");
    assert_eq!(build([2, 1, 0]).compile().expect("a program"), program);
    let text = serde_json::to_string(&graph).expect("text");
    let read: Graph = serde_json::from_str(&text).expect("a graph");
    assert_eq!(read, graph);
    assert_eq!(read.compile().expect("a program"), program);
}

#[test]
fn a_value_changes_the_buffer_and_not_the_program() {
    let mut d = Document::open(Template::GlowStrip.graph()).expect("a graph");
    let (program, values) = (d.graph().compile().expect("a program"), d.graph().values());
    let pulse = d
        .graph()
        .nodes
        .iter()
        .find(|n| matches!(n.kind, Kind::Pulse { .. }))
        .expect("a pulse")
        .id;
    let done = d
        .apply(&Op::Value {
            node: pulse,
            input: "speed".into(),
            value: Value::Number(3.0),
        })
        .expect("a value");
    assert!(done.changed && !done.program);
    assert_eq!(d.graph().compile().expect("a program"), program);
    let slot = d
        .graph()
        .slots()
        .iter()
        .position(|s| s.node == pulse && s.input == "speed")
        .expect("a place");
    let after = d.graph().values();
    assert_eq!(after.len(), MAX_VALUES);
    let differ: Vec<usize> = (0..MAX_VALUES).filter(|&i| after[i] != values[i]).collect();
    assert_eq!(differ, [slot]);
    assert_eq!(after[slot], [3.0, 0.0, 0.0, 0.0]);

    let done = d
        .apply(&Op::Settings {
            node: pulse,
            kind: Kind::Pulse { wave: Wave::Blink },
        })
        .expect("a setting");
    assert!(done.program);
    let done = d
        .apply(&Op::Move {
            nodes: vec![pulse],
            by: [5.0, 0.0],
        })
        .expect("a move");
    assert!(done.changed && !done.program);
}

#[test]
fn a_wire_moves_no_value() {
    let mut d = document();
    let glow = add(&mut d, Kind::Glow);
    let time = add(&mut d, Kind::Time);
    let before = d.graph().slots();
    let text = d.graph().compile().expect("a program").wgsl;
    connect(&mut d, (time, "value"), (glow, "brightness"));
    connect(&mut d, (glow, "colour"), (SURFACE, "glow"));
    assert_eq!(d.graph().slots(), before);
    assert_ne!(d.graph().compile().expect("a program").wgsl, text);
}

#[test]
fn only_what_the_surface_reads_is_in_the_text() {
    let mut d = document();
    let bare = d.graph().compile().expect("a program").wgsl;
    let loose = add(&mut d, texture("test/loose"));
    let program = d.graph().compile().expect("a program");
    assert_eq!(program.wgsl, bare);
    assert!(program.pictures.is_empty());
    connect(&mut d, (loose, "colour"), (SURFACE, "colour"));
    assert_eq!(
        d.graph().compile().expect("a program").pictures[0].path,
        "test/loose"
    );
}

#[test]
fn metal_keeps_its_start_and_edits_tiling_and_tint_without_recompiling() {
    let graph = Template::Metal.graph();
    let node = |name: &str| graph.nodes.iter().find(|n| n.title() == name).unwrap().id;
    let (dirt, paint) = (node("Dirt"), node("Paint"));
    assert_eq!(graph.node(paint).unwrap().value("tint"), Some(Value::Colour(Template::SAND)));
    let mut doc = Document::open(graph).unwrap();
    doc.apply(&Op::Settings { node: dirt, kind: texture("test/dirt") }).unwrap();
    let before = doc.graph().clone();
    let edits = [
        Op::Value { node: dirt, input: "tiling".into(), value: Value::Uv([5.0, 3.0]) },
        Op::Value { node: paint, input: "amount".into(), value: Value::Number(0.4) },
        Op::Rename { name: "Chassis".into() },
    ];
    doc.apply_all(&edits, None).unwrap();
    let saved = serde_json::to_string(doc.graph()).unwrap();
    let read: Graph = serde_json::from_str(&saved).unwrap();
    assert_eq!(read.template, Some(Template::Metal));
    assert_ne!(before.values(), read.values());
    assert_eq!(before.compile().unwrap(), read.compile().unwrap());
    assert!(doc.undo());
    assert_eq!(*doc.graph(), before);
}

#[test]
fn a_picture_not_chosen_yet_binds_nothing() {
    let (program, _) = check(&Template::Metal.graph(), "metal");
    assert!(program.pictures.is_empty());
    assert!(!program.wgsl.contains("graph_picture_0"));
}

#[test]
fn one_picture_used_twice_is_bound_once() {
    let mut d = document();
    let (a, b) = (
        add(&mut d, texture("test/base")),
        add(&mut d, texture("test/base")),
    );
    connect(&mut d, (a, "colour"), (SURFACE, "colour"));
    connect(&mut d, (b, "colour"), (SURFACE, "glow"));
    assert_eq!(d.graph().compile().expect("a program").pictures.len(), 1);
    // Stopping at its edges is another sampler.
    let kind = Kind::Texture {
        picture: "test/base".into(),
        repeat: false,
    };
    d.apply(&Op::Settings { node: b, kind }).expect("a setting");
    let (program, _) = check(d.graph(), "two samplers");
    assert_eq!(program.pictures.len(), 2);
}

#[test]
fn a_wire_that_does_not_fit_is_refused_in_words() {
    let mut d = document();
    let picture = add(&mut d, texture("test/base"));
    let tint = add(&mut d, Kind::Tint);
    let glow = add(&mut d, Kind::Glow);
    let wire = |from: (NodeId, &str), to: (NodeId, &str)| Op::Connect {
        from: End::new(from.0, from.1),
        to: End::new(to.0, to.1),
    };
    assert_eq!(
        refused(&mut d, &wire((picture, "colour"), (SURFACE, "gloss"))),
        "Texture's Colour is a colour and Surface's Gloss takes a number: put a Split between them"
    );
    assert_eq!(
        refused(&mut d, &wire((picture, "colour"), (SURFACE, "normal"))),
        "Texture's Colour is a colour and Surface's Normal takes a direction: a bump map is a Normal map, not a Texture"
    );
    assert_eq!(
        refused(&mut d, &wire((picture, "depth"), (SURFACE, "colour"))),
        "Texture gives no `depth`"
    );
    assert_eq!(
        refused(&mut d, &wire((picture, "colour"), (SURFACE, "depth"))),
        "Surface takes no `depth`"
    );
    connect(&mut d, (tint, "colour"), (glow, "colour"));
    let loops = "that would make these nodes feed each other in a loop";
    assert_eq!(
        refused(&mut d, &wire((glow, "colour"), (tint, "tint"))),
        loops
    );
    assert_eq!(
        refused(&mut d, &wire((tint, "colour"), (tint, "tint"))),
        loops
    );
}

#[test]
fn an_input_has_one_wire_and_keeps_its_value() {
    let mut d = document();
    let (a, b) = (add(&mut d, Kind::Colour), add(&mut d, Kind::Colour));
    let red = Value::Colour([1.0, 0.0, 0.0]);
    d.apply(&Op::Value {
        node: SURFACE,
        input: "colour".into(),
        value: red,
    })
    .expect("a value");
    connect(&mut d, (a, "colour"), (SURFACE, "colour"));
    connect(&mut d, (b, "colour"), (SURFACE, "colour"));
    assert_eq!(d.graph().wires.len(), 1);
    assert_eq!(
        d.graph().source(SURFACE, "colour"),
        Some(&End::new(b, "colour"))
    );
    d.apply(&Op::Disconnect {
        to: End::new(SURFACE, "colour"),
    })
    .expect("a cut");
    let surface = d.graph().surface().expect("a surface");
    assert_eq!(surface.value("colour"), Some(red));
    d.apply(&Op::Reset {
        node: SURFACE,
        input: "colour".into(),
    })
    .expect("a reset");
    assert!(d.graph().surface().expect("a surface").values.is_empty());
}

#[test]
fn a_value_that_does_not_fit_is_refused() {
    let mut d = document();
    let op = |input: &str, value| Op::Value {
        node: SURFACE,
        input: input.into(),
        value,
    };
    assert_eq!(
        refused(&mut d, &op("gloss", Value::Colour([0.0; 3]))),
        "Gloss takes a number, not a colour"
    );
    assert_eq!(
        refused(&mut d, &op("gloss", Value::Number(f32::NAN))),
        "Gloss is not a number"
    );
    let normal = refused(&mut d, &op("normal", Value::Number(0.0)));
    assert_eq!(normal, "Normal takes a wire and has no value of its own");
}

#[test]
fn a_shader_keeps_one_surface() {
    let mut d = document();
    assert_eq!(
        refused(
            &mut d,
            &Op::Add {
                kind: Kind::Surface,
                at: [0.0; 2]
            }
        ),
        "a shader has one surface"
    );
    assert_eq!(
        refused(
            &mut d,
            &Op::Remove {
                nodes: vec![SURFACE]
            }
        ),
        "a shader keeps its surface"
    );
    let node = add(&mut d, Kind::Time);
    assert_eq!(
        refused(
            &mut d,
            &Op::Settings {
                node,
                kind: Kind::Noise
            }
        ),
        "Time cannot become another kind of node"
    );
}

#[test]
fn every_change_undoes_and_a_drag_is_one_step() {
    let mut d = document();
    let node = add(&mut d, Kind::Glow);
    connect(&mut d, (node, "colour"), (SURFACE, "glow"));
    let before = d.graph().clone();
    for i in 1..=5 {
        d.apply_run(
            &Op::Move {
                nodes: vec![node],
                by: [i as f32, 0.0],
            },
            7,
        )
        .expect("a move");
    }
    let after = d.graph().clone();
    assert!(d.undo());
    assert_eq!(*d.graph(), before);
    assert!(d.redo());
    assert_eq!(*d.graph(), after);
    d.apply(&Op::Remove { nodes: vec![node] }).expect("a node");
    assert!(d.graph().wires.is_empty());
    while d.undo() {}
    assert_eq!(*d.graph(), Graph::new("Test"));
    assert!(!d.can_undo() && d.can_redo());
    // What changes nothing is no step.
    assert!(
        !d.apply(&Op::Rename {
            name: "Test ".into()
        })
        .expect("a name")
        .changed
    );
    assert!(d.can_redo());
}

#[test]
fn copied_nodes_keep_their_wires_and_values() {
    let source = Document::open(Template::EnergyShield.graph()).expect("a graph");
    let all: Vec<NodeId> = source.graph().nodes.iter().map(|n| n.id).collect();
    let clip = source.copy(&all);
    assert_eq!(clip.nodes.len(), all.len() - 1, "the surface stays behind");
    let mut d = document();
    let done = d
        .apply(&Op::Paste {
            clip: clip.clone(),
            by: [10.0, 20.0],
        })
        .expect("a paste");
    assert_eq!(done.nodes.len(), clip.nodes.len());
    assert_eq!(d.graph().wires.len(), clip.wires.len());
    let first = d.graph().node(done.nodes[0]).expect("a node");
    assert_eq!(
        (&first.name, &first.values),
        (&clip.nodes[0].name, &clip.nodes[0].values)
    );
    assert_eq!(
        first.at,
        [clip.nodes[0].at[0] + 10.0, clip.nodes[0].at[1] + 20.0]
    );
    // The same nodes twice in one shader are other nodes.
    let again = d.apply(&Op::Paste { clip, by: [0.0; 2] }).expect("a paste");
    assert!(again.nodes.iter().all(|id| !done.nodes.contains(id)));
    check(d.graph(), "pasted");
}

#[test]
fn a_clip_from_elsewhere_is_checked() {
    let source = Document::open(Template::Glass.graph()).expect("a graph");
    let all: Vec<NodeId> = source.graph().nodes.iter().map(|n| n.id).collect();
    let mut clip: Clip = source.copy(&all);
    clip.wires[0].from.port = "nothing".into();
    let why = refused(
        &mut document(),
        &Op::Paste {
            clip: clip.clone(),
            by: [0.0; 2],
        },
    );
    assert!(why.ends_with("gives no `nothing`"), "{why}");
    clip.nodes.remove(0);
    let why = refused(&mut document(), &Op::Paste { clip, by: [0.0; 2] });
    assert_eq!(why, "what was copied has a wire to a node that was not");
}

#[test]
fn a_damaged_file_is_refused() {
    let open = |change: &dyn Fn(&mut Graph)| {
        let mut graph = Template::GlowStrip.graph();
        change(&mut graph);
        assert!(graph.compile().is_err());
        Document::open(graph).expect_err("a refusal").to_string()
    };
    assert_eq!(
        open(&|g| g.format = 9),
        "this shader is saved in form 9, and this build reads form 1"
    );
    assert_eq!(
        open(&|g| g.nodes.swap(0, 1)),
        "two nodes have the same number, or they are out of order"
    );
    assert_eq!(
        open(&|g| g.nodes[1].id = NodeId(0)),
        "two nodes have the same number, or they are out of order"
    );
    assert_eq!(
        open(&|g| g.wires.push(g.wires[0].clone())),
        "an input has more than one wire, or the wires are out of order"
    );
    assert_eq!(
        open(&|g| {
            g.nodes.remove(0);
            g.wires.clear();
        }),
        "this shader has no surface, so it draws nothing"
    );
    assert_eq!(
        open(&|g| g.wires[0].from.node = NodeId(99)),
        "a wire names a node that is not here"
    );
    // Strip picture, glow colour, breathing, tint, glow: the tint reads
    // the glow that reads it.
    let glow = open(&|g| {
        let from = End::new(NodeId(5), "colour");
        g.wires
            .iter_mut()
            .find(|w| w.to == End::new(NodeId(4), "tint"))
            .expect("a wire")
            .from = from;
    });
    assert_eq!(glow, "these nodes feed each other in a loop");
}

#[test]
fn a_node_added_to_a_read_file_takes_a_new_number() {
    let mut json = serde_json::to_value(Template::Metal.graph()).expect("json");
    json.as_object_mut().expect("an object").remove("next");
    let mut d = Document::open(serde_json::from_value(json).expect("a graph")).expect("a graph");
    let last = d.graph().nodes.last().expect("a node").id;
    assert_eq!(add(&mut d, Kind::Time), NodeId(last.0 + 1));
}

#[test]
fn a_shader_past_its_limits_says_which() {
    let mut d = document();
    let mut into = SURFACE;
    for i in 0..=MAX_TEXTURES {
        let sum = add(&mut d, Kind::Combine { how: Combine::Add });
        let picture = add(&mut d, texture(&format!("test/{i}")));
        connect(&mut d, (picture, "colour"), (sum, "a"));
        connect(
            &mut d,
            (sum, "colour"),
            (into, if into == SURFACE { "colour" } else { "b" }),
        );
        into = sum;
    }
    assert_eq!(
        d.graph().compile().expect_err("a limit").to_string(),
        "a shader draws from at most 8 pictures"
    );

    let mut d = document();
    let mut into = (SURFACE, "gloss");
    for i in 0..9 {
        let sum = add(&mut d, Kind::Sum { sum: Sum::Add });
        let function = add(
            &mut d,
            Kind::Object {
                function: format!("function_{i}"),
            },
        );
        connect(&mut d, (function, "value"), (sum, "a"));
        connect(&mut d, (sum, "value"), into);
        into = (sum, "b");
    }
    assert_eq!(
        d.graph().compile().expect_err("a limit").to_string(),
        "a shader reads at most 8 object functions"
    );

    let mut d = document();
    for _ in 0..MAX_VALUES {
        add(&mut d, Kind::Number);
    }
    let why = d.graph().compile().expect_err("a limit").to_string();
    // The surface has six values of its own.
    assert_eq!(
        why,
        "this shader's nodes have 134 values between them, and a shader has at most 128"
    );
    for _ in MAX_VALUES + 1..MAX_NODES {
        add(&mut d, Kind::Time);
    }
    assert_eq!(
        refused(
            &mut d,
            &Op::Add {
                kind: Kind::Time,
                at: [0.0; 2]
            }
        ),
        "a shader has at most 256 nodes"
    );
}

#[test]
fn a_change_is_the_same_as_json() {
    let ops = [
        Op::Add {
            kind: Kind::Pulse { wave: Wave::Saw },
            at: [1.0, 2.0],
        },
        Op::Value {
            node: NodeId(1),
            input: "low".into(),
            value: Value::Number(0.25),
        },
        Op::Connect {
            from: End::new(NodeId(1), "value"),
            to: End::new(SURFACE, "glow"),
        },
        Op::Look {
            look: Look {
                cover: Cover::Add,
                two_sided: true,
            },
        },
        Op::Name {
            node: NodeId(1),
            name: "Beat".into(),
        },
    ];
    let (mut a, mut b) = (document(), document());
    for op in &ops {
        a.apply(op).expect("a change");
        let text = serde_json::to_string(op).expect("json");
        b.apply(&serde_json::from_str(&text).expect("a change"))
            .expect("a change");
    }
    assert_eq!(a.graph(), b.graph());
    let written =
        r#"{"op":"connect","from":{"node":1,"port":"value"},"to":{"node":0,"port":"opacity"}}"#;
    let op: Op = serde_json::from_str(written).expect("a change");
    assert!(a.apply(&op).expect("a wire").program);
    assert_eq!(a.graph().node(NodeId(1)).expect("a node").title(), "Beat");
}

#[test]
fn a_cooked_shader_needs_no_graph() {
    let graph = Template::EnergyShield.graph();
    let cooked = graph.cook().expect("a shader");
    assert_eq!(cooked.program, graph.compile().expect("a program"));
    assert_eq!(cooked.values, graph.values());
    assert!(cooked.glows);
    assert!(!Template::Metal.graph().glows());
    let text = serde_json::to_string(&cooked).expect("json");
    assert_eq!(
        serde_json::from_str::<Cooked>(&text).expect("a shader"),
        cooked
    );
}

// ------------------------------------------------------------------ canvas

#[test]
fn a_pointer_finds_an_end_then_a_node_then_a_wire() {
    let mut d = document();
    let pulse = d
        .apply(&Op::Add {
            kind: Kind::Pulse { wave: Wave::Smooth },
            at: [-400.0, 0.0],
        })
        .expect("a node")
        .nodes[0];
    connect(&mut d, (pulse, "value"), (SURFACE, "opacity"));
    let g = d.graph();
    let shapes = g.shapes();
    let of = |id| shapes.iter().find(|s| s.node == id).expect("a shape");
    let opacity = End::new(SURFACE, "opacity");
    let [.., to] = of(SURFACE).inputs[..] else {
        panic!("the surface has inputs");
    };
    let from = of(pulse).outputs[0];
    assert_eq!(g.hit(to, 6.0), Some(Hit::Input(opacity.clone())));
    assert_eq!(
        g.hit([from[0] + 2.0, from[1]], 6.0),
        Some(Hit::Output(End::new(pulse, "value")))
    );
    assert_eq!(g.hit([-300.0, 10.0], 6.0), Some(Hit::Node(pulse)));

    let line = g.line(&g.wires[0]).expect("a curve");
    assert_eq!(line.len(), 1, "nothing bends it");
    assert_eq!((line[0][0], line[0][3]), (from, to));
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    assert!(distance(&line[0], middle) < 1.0, "the curve is even");
    assert_eq!(g.hit(middle, 6.0), Some(Hit::Wire(opacity)));
    assert_eq!(g.hit([middle[0], middle[1] + 300.0], 6.0), None);

    let dragged = Rect::between([-100.0, 60.0], [-500.0, -20.0]);
    assert_eq!(g.within(dragged), [pulse]);
}

#[test]
fn a_tidy_graph_runs_right_and_covers_nothing() {
    for template in Template::ALL {
        let mut graph = template.graph();
        for n in &mut graph.nodes {
            n.at = [3.0, 4.0];
        }
        let mut d = Document::open(graph).expect("a graph");
        let tidy = d.graph().tidy(&[]);
        assert!(!d.apply(&tidy).expect("a layout").program);
        let (g, shapes) = (d.graph(), d.graph().shapes());
        assert_eq!(g.surface().expect("a surface").at, [3.0, 4.0]);
        for w in &g.wires {
            let at = |id| g.node(id).expect("a node").at[0];
            assert!(at(w.from.node) < at(w.to.node), "{template:?}: {w:?}");
        }
        for (i, a) in shapes.iter().enumerate() {
            for b in &shapes[i + 1..] {
                assert!(!a.rect.meets(&b.rect), "{template:?}: {a:?} {b:?}");
            }
        }
        assert_eq!(g.tidy(&[]), tidy, "a tidy graph stays");
        assert!(d.undo() && !d.can_undo(), "one step");
    }
}

#[test]
fn a_kind_is_found_by_words_and_by_the_wire() {
    let named = |words, wire| -> Vec<_> {
        let found = find(words, wire);
        found.into_iter().map(|f| (f.label, f.port)).collect()
    };
    assert_eq!(find("", None).len(), Kind::all().len());
    assert_eq!(named("sc", None)[0], ("Scroll", None));
    assert_eq!(named("bump", None)[0].0, "Normal map");
    assert_eq!(named("RIM", None), [("Fresnel", None)]);
    assert!(named("scroll bump", None).is_empty());
    let takes_places = named("", Some(Loose::Gives(Type::Uv)));
    assert!(takes_places.contains(&("Texture", Some("uv"))));
    assert!(!takes_places.iter().any(|f| f.0 == "Tint"));
    // A grey does for a colour, after what gives colours.
    let gives = named("", Some(Loose::Takes(Type::Colour)));
    let place = |label| gives.iter().position(|f| f.0 == label);
    assert!(place("Texture") < place("Pulse"));
    assert_eq!(place("Scroll"), None);
}

#[test]
fn a_node_is_shown_alone() {
    let graph = Template::EnergyShield.graph();
    let mut shown = 0;
    for n in &graph.nodes {
        for out in n.kind.outputs() {
            let end = End::new(n.id, out.id);
            if out.ty == Type::Uv {
                assert!(graph.showing(&end).is_err());
                continue;
            }
            let alone = graph.showing(&end).expect("a graph");
            assert!(alone.problems().is_empty());
            check(&alone, out.label);
            shown += 1;
        }
    }
    assert!(shown > 3);
}

#[test]
fn a_batch_is_one_step_or_nothing() {
    let mut d = document();
    let add = Op::Add {
        kind: Kind::Time,
        at: [0.0; 2],
    };
    let remove = Op::Remove {
        nodes: vec![SURFACE],
    };
    let (place, why) = d
        .apply_all(&[add.clone(), remove], None)
        .expect_err("the surface stays");
    assert_eq!((place, &*why.0), (1, "a shader keeps its surface"));
    assert_eq!((d.graph().nodes.len(), d.can_undo()), (1, false));
    let done = d.apply_all(&[add.clone(), add], None).expect("two nodes");
    assert_eq!(done.nodes, [NodeId(1), NodeId(2)]);
    assert!(d.undo() && !d.can_undo());
}

// ------------------------------------------------------------- whole nodes

/// A picture through a tint and a glow to the surface.
fn chain() -> (Document, [NodeId; 3]) {
    let mut d = document();
    let picture = add(&mut d, texture("test/paint"));
    let tint = add(&mut d, Kind::Tint);
    let glow = add(&mut d, Kind::Glow);
    connect(&mut d, (picture, "colour"), (tint, "colour"));
    connect(&mut d, (tint, "colour"), (glow, "colour"));
    connect(&mut d, (glow, "colour"), (SURFACE, "colour"));
    (d, [picture, tint, glow])
}

#[test]
fn nodes_taken_out_leave_their_wires_joined() {
    let (mut d, [picture, tint, glow]) = chain();
    d.apply(&Op::TakeOut {
        nodes: vec![tint, glow],
    })
    .expect("both go");
    assert_eq!(d.graph().nodes.len(), 2);
    assert_eq!(
        d.graph().source(SURFACE, "colour"),
        Some(&End::new(picture, "colour"))
    );
    check(d.graph(), "joined up");
    assert!(d.undo());
    // A picture takes a place and gives a colour, so nothing goes past it.
    d.apply(&Op::TakeOut {
        nodes: vec![picture],
    })
    .expect("it goes");
    assert_eq!(d.graph().source(tint, "colour"), None);
    let why = refused(
        &mut d,
        &Op::TakeOut {
            nodes: vec![SURFACE],
        },
    );
    assert_eq!(why, "a shader keeps its surface");
}

#[test]
fn a_node_that_is_off_is_not_there() {
    let (mut d, [picture, tint, glow]) = chain();
    let off = |nodes: &[NodeId], off| Op::Off {
        nodes: nodes.to_vec(),
        off,
    };
    assert!(d.apply(&off(&[tint, glow], true)).expect("off").program);
    let (program, _) = check(d.graph(), "two off");
    assert!(
        program
            .wgsl
            .contains(&format!("out.colour = n{}.rgb;", picture.0))
    );
    assert!(!program.wgsl.contains(&format!("let n{} =", tint.0)));

    // With nothing wired to it, its own value goes past.
    d.apply(&Op::Disconnect {
        to: End::new(tint, "colour"),
    })
    .expect("cut");
    let slots = d.graph().slots();
    let own = slots
        .iter()
        .position(|s| s.node == tint && s.input == "colour")
        .expect("a value");
    let (program, _) = check(d.graph(), "its own value");
    assert!(
        program
            .wgsl
            .contains(&format!("out.colour = graph_material.values[{own}].xyz;"))
    );
    let why = refused(&mut d, &off(&[SURFACE], true));
    assert!(why.contains("stays on"), "{why}");
}

#[test]
fn a_node_dropped_on_a_wire_goes_into_it() {
    let (mut d, [picture, tint, _]) = chain();
    let split = add(&mut d, Kind::Split);
    let to = End::new(tint, "colour");
    // Numbers do for a colour, so even a split fits there.
    assert!(d.graph().put_into(split, &to).is_some());
    let detail = add(
        &mut d,
        Kind::Detail {
            picture: "test/dirt".to_owned(),
        },
    );
    let ops = d.graph().put_into(detail, &to).expect("it fits");
    d.apply_all(&ops, None).expect("in the middle");
    assert_eq!(
        d.graph().source(detail, "colour"),
        Some(&End::new(picture, "colour"))
    );
    assert_eq!(
        d.graph().source(tint, "colour"),
        Some(&End::new(detail, "colour"))
    );
    assert_eq!(d.graph().put_into(detail, &to), None, "it has wires");
    let pulse = add(&mut d, Kind::Time);
    assert_eq!(d.graph().put_into(pulse, &to), None, "it takes nothing");
}

#[test]
fn another_kind_keeps_what_fits() {
    let (mut d, [_, tint, glow]) = chain();
    d.apply(&Op::Value {
        node: tint,
        input: "tint".to_owned(),
        value: Value::Colour([1.0, 0.0, 0.0]),
    })
    .expect("a tint");
    d.apply(&Op::Replace {
        node: tint,
        kind: Kind::Combine {
            how: Combine::Screen,
        },
    })
    .expect("a combine");
    let g = d.graph();
    assert!(g.node(tint).expect("it").values.is_empty());
    assert!(g.source(tint, "a").is_some(), "its first colour is wired");
    assert_eq!(g.source(glow, "colour"), Some(&End::new(tint, "colour")));
    assert!(g.problems().is_empty());
    let why = refused(
        &mut d,
        &Op::Replace {
            node: tint,
            kind: Kind::Surface,
        },
    );
    assert_eq!(why, "a shader has one surface");
}

#[test]
fn bends_and_groups_are_for_looks_alone() {
    let (mut d, [picture, tint, glow]) = chain();
    let to = End::new(SURFACE, "colour");
    let bent = Op::Bend {
        to: to.clone(),
        bends: vec![[80, 240]],
    };
    assert!(!d.apply(&bent).expect("a bend").program);
    let g = d.graph();
    let wire = g.wires.iter().find(|w| w.to == to).expect("a wire");
    let line = g.line(wire).expect("a curve");
    assert_eq!(line.len(), 2);
    assert_eq!((line[0][3], line[1][0]), ([80.0, 240.0], [80.0, 240.0]));
    assert_eq!(g.hit([80.0, 241.0], 4.0), Some(Hit::Wire(to.clone())));

    let group = |nodes: &[NodeId], name: &str| Op::Group {
        nodes: nodes.to_vec(),
        name: name.to_owned(),
    };
    assert!(
        !d.apply(&group(&[tint, picture], "Paint"))
            .expect("a group")
            .program
    );
    d.apply(&group(&[tint, glow], "Light")).expect("another");
    let names = |d: &Document| -> Vec<(String, usize)> {
        let all = d.graph().groups.iter();
        all.map(|g| (g.name.clone(), g.nodes.len())).collect()
    };
    assert_eq!(
        names(&d),
        [("Paint".to_owned(), 1), ("Light".to_owned(), 2)]
    );
    d.apply(&Op::Remove {
        nodes: vec![picture],
    })
    .expect("gone");
    assert_eq!(names(&d), [("Light".to_owned(), 2)]);
    let text = serde_json::to_string(d.graph()).expect("json");
    let back: Graph = serde_json::from_str(&text).expect("a graph");
    assert_eq!(&back, d.graph());
    d.apply(&group(&[tint, glow], "")).expect("none");
    assert!(d.graph().groups.is_empty());
}

#[test]
fn starting_over_keeps_the_name_and_uses_no_number_again() {
    let (mut d, _) = chain();
    let name = "Door paint";
    d.apply(&Op::Rename { name: name.into() }).expect("named");
    let before = d.graph().clone();
    let last = before.nodes.iter().map(|n| n.id).max().expect("a node");
    for template in [None, Some(Template::Metal)] {
        d.apply(&Op::Start { template }).expect("started");
        let g = d.graph();
        assert_eq!(g.name, name);
        assert!(g.nodes.iter().all(|n| n.id > last), "{template:?}");
        let fresh = template.map_or_else(|| Graph::new(""), Template::graph);
        assert_eq!(g.nodes.len(), fresh.nodes.len());
        assert_eq!((g.wires.len(), g.look), (fresh.wires.len(), fresh.look));
        check(g, "a fresh start");
    }
    let more = d
        .apply(&Op::Add {
            kind: Kind::Time,
            at: [0.0; 2],
        })
        .expect("added");
    assert!(
        d.graph()
            .nodes
            .iter()
            .filter(|n| n.id == more.nodes[0])
            .count()
            == 1
    );
    for _ in 0..3 {
        d.undo();
    }
    assert_eq!(*d.graph(), before);
}
