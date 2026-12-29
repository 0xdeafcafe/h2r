//! A retail shader as a document, over invented tags.

use map::FourCC;
use shader_edit::instance::{
    Driver, Edit, GlowEdit, GlowPart, NodeId, Part, PassAt, Plain, SHAD, SPAS, STEM, ShaderTag,
    Slot, SlotKind, SlotValue, Swing, Template, Wire, choices, not_seen,
};
use tags::defs::{self, Defs, Record, Str, StructDef, Target, Val};
use tags::effects::function::{Function, FunctionType};
use tags::repo::{Body, LooseTag, Region, TagKey, Tree};
use tags::shader::IndexRange;

tag_defs_data::install_for_tests!();

const BITM: FourCC = FourCC(*b"bitm");

fn def(group: FourCC, path: &str) -> &'static StructDef {
    let d = Defs::builtin().group(group).expect("a definition");
    if path.is_empty() {
        d
    } else {
        d.child(path).expect("a block")
    }
}

fn row(group: FourCC, path: &str, fields: &[(&str, Val)]) -> Record {
    let mut r = defs::default_record(def(group, path));
    for (name, v) in fields {
        r.set(name, v.clone()).expect("a field");
    }
    r
}

fn int(v: i64) -> Val {
    Val::Int(v)
}

fn range(start: u16, count: u8) -> Val {
    int(i64::from(IndexRange { start, count }.encode()))
}

fn picture(name: &str) -> Val {
    Val::Datum(Target::Key(TagKey::new(BITM, name)))
}

fn reference(group: FourCC, name: &str) -> Val {
    Val::Ref {
        group: group.as_u32(),
        target: Target::Key(TagKey::new(group, name)),
    }
}

fn tag(group: FourCC, name: &str, record: &Record) -> LooseTag {
    defs::encode(
        def(group, ""),
        TagKey::new(group, name),
        record,
        Region::Metadata,
    )
    .expect("a tag")
}

/// A colour's word on the final combiner's c0, read as one of the five
/// component modes.
const FINAL: i64 = 0x200;
/// The first colour of the second stage: a glow's, in a pass of one.
const LIT: i64 = 0x40;
/// c22 whole, and v10's colour.
const TILE: i64 = 13 << 5 | 0x10 | 4;
const TINT: i64 = 4 << 5 | 10;

/// Two passes, in layers 1 and 3 of four.
fn stem() -> LooseTag {
    stem_of("passes\\lit")
}

/// The same, whose first pass is `lit`.
fn stem_of(lit: &str) -> LooseTag {
    let first = if lit.contains("self_illumination") {
        LIT
    } else {
        FINAL
    };
    let binding = |target: i64, lanes: i64, source: i64| {
        row(
            STEM,
            "postprocess.bindings",
            &[
                ("target", int(target)),
                ("lane_mask", int(lanes)),
                ("source", int(source)),
            ],
        )
    };
    let implementation = |b: Val, p: Val, v: Val| {
        row(
            STEM,
            "postprocess.implementations",
            &[
                ("bitmaps", b),
                ("pixel_constants", p),
                ("vertex_constants", v),
            ],
        )
    };
    let pass = |name: &str, at: Val| {
        row(
            STEM,
            "postprocess.passes",
            &[("pass", reference(SPAS, name)), ("implementations", at)],
        )
    };
    let layer = |r: Val| row(STEM, "postprocess.layers", &[("passes", r)]);
    let compiled = row(
        STEM,
        "postprocess",
        &[
            (
                "lods",
                Val::Block(vec![row(
                    STEM,
                    "postprocess.lods",
                    &[("layers", range(0, 4)), ("layer_mask", int(0b1010))],
                )]),
            ),
            (
                "layers",
                Val::Block(vec![
                    layer(range(0, 0)),
                    layer(range(0, 1)),
                    layer(range(1, 0)),
                    layer(range(1, 1)),
                ]),
            ),
            (
                "passes",
                Val::Block(vec![
                    pass(lit, range(0, 1)),
                    pass("passes\\glow", range(1, 1)),
                ]),
            ),
            (
                "implementations",
                Val::Block(vec![
                    implementation(range(0, 2), range(2, 2), range(4, 2)),
                    implementation(range(6, 1), range(7, 1), range(8, 0)),
                ]),
            ),
            (
                "bindings",
                Val::Block(vec![
                    binding(0, 0, 0),
                    binding(1, 0, 1),
                    binding(first, 4, 0),
                    binding(first, 3, 1),
                    binding(TILE, 0, 0),
                    binding(TINT, 0, 1),
                    binding(0, 0, 1),
                    binding(0x440, 4, 0),
                ]),
            ),
        ],
    );
    tag(
        STEM,
        "templates\\plain_metal",
        &row(STEM, "", &[("postprocess", Val::Block(vec![compiled]))]),
    )
}

/// A pass whose slot 0 is at stage 2 and slot 1 at stage 3.
fn spas(key: &TagKey) -> Option<LooseTag> {
    spas_of(key, &[("textures", range(0, 2))])
}

/// The same, with the fields of its one implementation.
fn spas_of(key: &TagKey, implementation: &[(&str, Val)]) -> Option<LooseTag> {
    let texture = |slot: i64, stage: i64| {
        row(
            SPAS,
            "postprocess.texture_bindings",
            &[("slot", int(slot)), ("stage", int(stage))],
        )
    };
    let compiled = row(
        SPAS,
        "postprocess",
        &[
            (
                "implementations",
                Val::Block(vec![row(
                    SPAS,
                    "postprocess.implementations",
                    implementation,
                )]),
            ),
            (
                "texture_bindings",
                Val::Block(vec![texture(0, 2), texture(1, 3)]),
            ),
        ],
    );
    Some(tag(
        SPAS,
        &key.path,
        &row(SPAS, "", &[("postprocess", Val::Block(vec![compiled]))]),
    ))
}

fn template() -> Template {
    Template::read(&stem(), &mut spas).expect("a template")
}

fn compiled(extra: &[(&str, Val)]) -> Record {
    let p = |path: &str, fields: &[(&str, Val)]| row(SHAD, &format!("postprocess.{path}"), fields);
    let mut fields = vec![
        (
            "template",
            Val::Datum(Target::Key(TagKey::new(STEM, "templates\\plain_metal"))),
        ),
        (
            "bitmaps",
            Val::Block(vec![
                p(
                    "bitmaps",
                    &[
                        ("bitmap", picture("art\\plate_dif")),
                        ("lod_offset", Val::Float(-0.5)),
                    ],
                ),
                p("bitmaps", &[("bitmap", picture("art\\plate_detail"))]),
            ]),
        ),
        (
            "colors",
            Val::Block(vec![
                p("colors", &[("color", int(0xff80_4020))]),
                p("colors", &[("color", int(0x4000_0000))]),
            ]),
        ),
        (
            "vectors",
            Val::Block(vec![
                p("vectors", &[("vector", Val::floats(&[2.0, 2.0, 0.0, 0.0]))]),
                p(
                    "vectors",
                    &[("vector", Val::floats(&[0.5, 0.25, 0.125, 0.0]))],
                ),
            ]),
        ),
        (
            "parameter_bitmaps",
            Val::Block(
                (0..5)
                    .map(|k| {
                        p(
                            "parameter_bitmaps",
                            &[("bitmap_index", int(if k == 0 { 0 } else { -1 }))],
                        )
                    })
                    .collect(),
            ),
        ),
        (
            "parameter_colors",
            Val::Block(vec![p("parameter_colors", &[]); 2]),
        ),
        (
            "parameter_scalars",
            Val::Block(vec![p("parameter_scalars", &[]); 6]),
        ),
    ];
    fields.extend_from_slice(extra);
    row(SHAD, "postprocess", &fields)
}

fn shad(extra: &[(&str, Val)]) -> LooseTag {
    let image = |name: &str, k: i64| {
        row(
            SHAD,
            "bitmap_images",
            &[("bitmap", picture(name)), ("image", int(k))],
        )
    };
    let record = row(
        SHAD,
        "",
        &[
            ("template", reference(STEM, "templates\\plain_metal")),
            ("material_name", Val::text("hard_metal_thick")),
            (
                "parameters",
                Val::Block(vec![row(
                    SHAD,
                    "parameters",
                    &[("base_map", reference(BITM, "art\\plate_dif"))],
                )]),
            ),
            ("postprocess", Val::Block(vec![compiled(extra)])),
            (
                "bitmap_images",
                Val::Block(vec![
                    image("art\\plate_dif", 0),
                    image("art\\plate_detail", 0),
                    image("art\\plate_detail", 1),
                ]),
            ),
        ],
    );
    tag(SHAD, "weapons\\blade\\blade_metal", &record)
}

fn open(tag: LooseTag) -> ShaderTag {
    ShaderTag::open(tag, Some(template())).expect("a shader")
}

fn curve(kind: FunctionType, flags: u8, range: [f32; 2], words: &[f32], last: u32) -> Vec<u8> {
    let mut unknown_0c = [0; 8];
    unknown_0c[4..].copy_from_slice(&last.to_le_bytes());
    Function {
        kind,
        flags,
        sub_types: [0; 2],
        range,
        unknown_0c,
        payload: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
    .to_bytes()
}

/// Rising from `from` to `to`.
fn rise(from: f32, to: f32) -> Vec<u8> {
    curve(
        FunctionType::Transition,
        0,
        [from, to],
        &[0.0, 1.0, 0.0, 1.0],
        0,
    )
}

/// From orange to white.
fn colours() -> Vec<u8> {
    curve(
        FunctionType::Transition,
        0x20,
        [f32::from_bits(0xffff_8000), 0.0],
        &[0.0, 1.0, 0.0, 1.0],
        0xffff_ffff,
    )
}

/// A shader whose picture 0 changes image and slides, as a cloud's does.
fn sliding() -> LooseTag {
    let p = |path: &str, fields: &[(&str, Val)]| row(SHAD, &format!("postprocess.{path}"), fields);
    let layer = |r: Val| p("layers", &[("passes", r)]);
    let animation = |target: i64, one: i64| {
        p(
            "animations",
            &[("target", int(target)), ("param_1", int(one))],
        )
    };
    let reference = |property: i64, component: i64| {
        p(
            "property_refs",
            &[("property", int(property)), ("component", int(component))],
        )
    };
    let property = |f: Vec<u8>| {
        p(
            "properties",
            &[("input_b", Val::Float(4.0)), ("function", Val::Data(f))],
        )
    };
    shad(&[
        (
            "lods",
            Val::Block(vec![p(
                "lods",
                &[("layer_mask", int(0b10)), ("layers", range(0, 4))],
            )]),
        ),
        (
            "layers",
            Val::Block(vec![
                layer(range(0, 0)),
                layer(range(0, 1)),
                layer(range(1, 0)),
                layer(range(1, 0)),
            ]),
        ),
        (
            "passes",
            Val::Block(vec![p("passes", &[("implementations", range(0, 1))])]),
        ),
        (
            "implementations",
            Val::Block(vec![p(
                "implementations",
                &[
                    ("bitmap_animations", range(1, 1)),
                    ("vertex_constant_animations", range(0, 1)),
                ],
            )]),
        ),
        (
            "animations",
            Val::Block(vec![animation(TILE & 0xff, TILE >> 8), animation(0, 0)]),
        ),
        (
            "property_ranges",
            Val::Block(vec![p(
                "property_ranges",
                &[("property_refs", range(0, 3))],
            )]),
        ),
        (
            "property_refs",
            Val::Block(vec![reference(0, 0), reference(1, 4), reference(2, 5)]),
        ),
        (
            "properties",
            Val::Block(vec![
                property(rise(0.0, 8.0)),
                property(rise(0.0, 1.0)),
                property(rise(0.0, -1.0)),
            ]),
        ),
    ])
}

fn tree(tag: &LooseTag) -> &Tree {
    match &tag.body {
        Body::Tree(t) => t,
        Body::Alias { .. } => panic!("an alias"),
    }
}

#[test]
fn an_untouched_shader_writes_the_bytes_it_read() {
    let mut tag = sliding();
    // Bytes nothing understands, in the root's padding.
    if let Body::Tree(t) = &mut tag.body {
        t.nodes[0].bytes[0x18] = 0xab;
        t.nodes[0].bytes[0x4f] = 0xcd;
        t.nodes[0].align = 16;
    }
    let doc = open(tag.clone());
    assert_eq!(doc.write().unwrap(), tag);
    assert!(doc.changes().is_empty());
}

#[test]
fn an_edit_put_back_by_hand_writes_the_same_bytes() {
    let mut tag = sliding();
    if let Body::Tree(t) = &mut tag.body {
        t.nodes[0].bytes[0x18] = 0xab;
    }
    let mut doc = open(tag.clone());
    assert!(
        doc.apply(&Edit::Colour {
            slot: 0,
            argb: 0xff00_ff00
        })
        .unwrap()
    );
    assert_ne!(doc.write().unwrap(), tag);
    let edited = open(doc.write().unwrap());
    // Through the writer, not the kept copy: everything but the colour is
    // where it was.
    assert_eq!(
        tree(&edited.write().unwrap()).nodes[0].bytes,
        tree(&tag).nodes[0].bytes
    );
    let mut back = edited;
    assert!(
        back.apply(&Edit::Colour {
            slot: 0,
            argb: 0xff80_4020
        })
        .unwrap()
    );
    assert_eq!(
        defs::canonical(&back.write().unwrap()),
        defs::canonical(&tag)
    );
}

#[test]
fn one_edit_changes_one_field_and_undo_puts_the_tag_back() {
    let tag = shad(&[]);
    let mut doc = open(tag.clone());
    assert!(
        !doc.apply(&Edit::Colour {
            slot: 0,
            argb: 0xff80_4020
        })
        .unwrap()
    );
    assert!(!doc.can_undo());
    assert!(
        doc.apply(&Edit::Colour {
            slot: 0,
            argb: 0xff10_2030
        })
        .unwrap()
    );
    let changes = doc.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "postprocess[0].colors[0].color");
    assert!(doc.undo());
    assert_eq!(doc.write().unwrap(), tag);
    assert!(doc.redo());
    assert_eq!(doc.changes(), changes);
}

#[test]
fn a_slot_says_what_its_edits_put_in_it() {
    let mut doc = open(shad(&[]));
    let (bitmap, colour, vector) = (
        Slot::new(SlotKind::Bitmap, 0),
        Slot::new(SlotKind::Colour, 0),
        Slot::new(SlotKind::Vector, 0),
    );
    for edit in [
        Edit::Softness {
            slot: 0,
            levels: -1.5,
        },
        Edit::Colour {
            slot: 0,
            argb: 0x80ff_4020,
        },
        Edit::Vector {
            slot: 0,
            value: [4.0, 3.0, 2.0, 1.0],
        },
    ] {
        doc.apply(&edit).unwrap();
    }
    assert!(matches!(
        doc.value(bitmap),
        Some(SlotValue::Bitmap { path: Some(_), softness, .. }) if softness == -1.5
    ));
    assert_eq!(doc.value(colour), Some(SlotValue::Colour(0x80ff_4020)));
    assert_eq!(
        doc.value(vector),
        Some(SlotValue::Vector([4.0, 3.0, 2.0, 1.0]))
    );
    assert_eq!(doc.value(Slot::new(SlotKind::Vector, 99)), None);
}

#[test]
fn a_drag_is_one_undo_step() {
    let tag = shad(&[]);
    let mut doc = open(tag.clone());
    for k in 1..20 {
        doc.apply_run(
            &Edit::Softness {
                slot: 0,
                levels: k as f32 / 10.0,
            },
            7,
        )
        .unwrap();
    }
    doc.apply(&Edit::Image { slot: 1, image: 1 }).unwrap();
    assert!(doc.undo() && doc.undo() && !doc.undo());
    assert_eq!(doc.write().unwrap(), tag);
}

#[test]
fn arrays_the_tag_shares_stay_shared_after_an_edit_elsewhere() {
    // Two lists of the same bytes are one array in the tag.
    let p = |path: &str, fields: &[(&str, Val)]| row(SHAD, &format!("postprocess.{path}"), fields);
    let tag = shad(&[
        (
            "layers",
            Val::Block(vec![p("layers", &[("passes", range(0, 1))])]),
        ),
        (
            "passes",
            Val::Block(vec![p("passes", &[("implementations", range(0, 1))])]),
        ),
    ]);
    let mut doc = open(tag.clone());
    doc.apply(&Edit::Vector {
        slot: 0,
        value: [4.0, 4.0, 0.0, 0.0],
    })
    .unwrap();
    assert_eq!(
        tree(&doc.write().unwrap()).nodes.len(),
        tree(&tag).nodes.len()
    );
}

#[test]
fn slots_are_named_and_wired_to_what_reads_them() {
    let doc = open(shad(&[]));
    assert_eq!(doc.name(Slot::new(SlotKind::Bitmap, 0)), "Base map");
    assert_eq!(doc.name(Slot::new(SlotKind::Bitmap, 1)), "Bitmap 1");
    let view = doc.view(0).unwrap();
    assert!(view.problems.is_empty(), "{:?}", view.problems);
    let lit = NodeId::Pass { layer: 1, pass: 0 };
    let wire = |from: NodeId, into: &str| Wire {
        from,
        to: lit.clone(),
        into: into.to_owned(),
    };
    for w in [
        wire(
            NodeId::Slot(Slot::new(SlotKind::Bitmap, 0)),
            "texture stage 2",
        ),
        wire(
            NodeId::Slot(Slot::new(SlotKind::Bitmap, 1)),
            "texture stage 3",
        ),
        wire(
            NodeId::Slot(Slot::new(SlotKind::Colour, 0)),
            "final combiner c0",
        ),
        wire(
            NodeId::Slot(Slot::new(SlotKind::Vector, 0)),
            "vertex constant c22",
        ),
        wire(
            NodeId::Slot(Slot::new(SlotKind::Vector, 1)),
            "vertex default v10",
        ),
    ] {
        assert!(view.wires.contains(&w), "no {w:?}");
    }
    let node = view.node(&lit).unwrap();
    assert_eq!(
        (node.title.as_str(), node.detail.as_str()),
        ("Layer 1, pass 0", "lit")
    );
    assert_eq!(view.wires_to(&NodeId::Shader).count(), 2);
    let base = view
        .node(&NodeId::Slot(Slot::new(SlotKind::Bitmap, 0)))
        .unwrap();
    assert_eq!(base.detail, "plate dif");
    assert_eq!(base.fields[0].path, "postprocess[0].bitmaps[0].bitmap");
}

#[test]
fn a_slot_is_named_by_what_its_passes_do_with_it() {
    let shine = "passes\\default_environment_map_tangent_space";
    let program = "programs\\stencil_env_bumped_tangentspace";
    let mut read = |key: &TagKey| {
        let vertex = ("vertex_shader", reference(FourCC(*b"vrtx"), program));
        spas_of(key, &[("textures", range(0, 2)), vertex])
    };
    let template = Template::read(&stem_of(shine), &mut read).expect("a template");
    let doc = ShaderTag::open(shad(&[]), Some(template)).expect("a shader");
    let names = doc.names();
    let of = |kind, index| names.of(Slot::new(kind, index)).expect("a slot");
    // The shader's own name for a picture comes first.
    assert_eq!(of(SlotKind::Bitmap, 0).name, "Base map");
    assert_eq!(of(SlotKind::Bitmap, 1).name, "Reflection map");
    // Numbers that are a colour say so.
    let tint = of(SlotKind::Vector, 1);
    assert_eq!(tint.name, "Reflection tint, head on");
    assert!(tint.known && tint.colour && tint.lanes.is_empty());
    // What no table knows keeps its number.
    let other = of(SlotKind::Vector, 0);
    assert_eq!(other.name, "Vector 0");
    assert!(!other.known && other.lanes.is_empty());
    assert_eq!(doc.name(Slot::new(SlotKind::Vector, 1)), tint.name);
    // A list of changes calls the value at a path what the form does.
    let at = |path| ShaderTag::field_name(&names, path);
    assert_eq!(at("postprocess[0].vectors[1].vector").as_deref(), Some("Reflection tint, head on"));
    assert_eq!(at("postprocess[0].bitmaps[0].image").as_deref(), Some("Base map, which image"));
    assert_eq!(at("parameters[0].specular_color").as_deref(), Some("Specular colour"));
    assert_eq!(at("postprocess[0].parameter_colors[1].color").as_deref(), Some("Specular colour"));
    assert_eq!(at("postprocess[0].properties[0].function").as_deref(), Some("What moves 1"));
    assert_eq!(at("postprocess[0].vectors[99].vector"), None);
    assert_eq!(at("template"), None);
}

#[test]
fn a_moving_picture_shows_what_moves_it() {
    let doc = open(sliding());
    let view = doc.view(0).unwrap();
    let base = NodeId::Slot(Slot::new(SlotKind::Bitmap, 0));
    let into: Vec<(&NodeId, &str)> = view
        .wires_to(&base)
        .map(|w| (&w.from, w.into.as_str()))
        .collect();
    assert_eq!(
        into,
        [
            (&NodeId::Curve(0), "image"),
            (&NodeId::Curve(1), "offset across"),
            (&NodeId::Curve(2), "offset down"),
        ]
    );
    assert!(view.wires.contains(&Wire {
        from: NodeId::Time,
        to: NodeId::Curve(1),
        into: "every 4 s".into()
    }));
    assert_eq!(
        view.node(&NodeId::Curve(0)).unwrap().detail,
        "0 to 8, rising"
    );
}

#[test]
fn a_new_picture_takes_its_parameter_and_its_images_with_it() {
    let mut doc = open(shad(&[]));
    doc.apply(&Edit::Bitmap {
        slot: 0,
        path: Some("art\\new_dif".into()),
        images: 2,
    })
    .unwrap();
    let r = doc.record();
    assert_eq!(
        r.at("postprocess[0].bitmaps[0].bitmap"),
        Some(&picture("art\\new_dif"))
    );
    assert_eq!(
        r.at("parameters[0].base_map"),
        Some(&reference(BITM, "art\\new_dif"))
    );
    let images: Vec<String> = match r.at("bitmap_images") {
        Some(Val::Block(list)) => list
            .iter()
            .map(|i| {
                format!(
                    "{} {}",
                    defs::show(i.get("bitmap").unwrap()),
                    defs::show(i.get("image").unwrap())
                )
            })
            .collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        images,
        [
            "art\\plate_detail.bitm 0",
            "art\\plate_detail.bitm 1",
            "art\\new_dif.bitm 0",
            "art\\new_dif.bitm 1"
        ]
    );
    assert!(doc.undo());
    assert!(doc.changes().is_empty());
}

#[test]
fn a_setting_changes_with_the_copy_the_tag_keeps() {
    let mut doc = open(shad(&[]));
    let set = |path: &str, value| Edit::Setting {
        path: path.into(),
        value,
    };
    doc.apply(&set("parameters[0].lightmap_emission", Plain::Number(3.0)))
        .unwrap();
    assert_eq!(
        doc.record().at("postprocess[0].parameter_scalars[0].value"),
        Some(&Val::Float(3.0))
    );
    doc.apply(&set("material_name", Plain::Text("brittle_glass".into())))
        .unwrap();
    assert_eq!(
        doc.record().at("material_name"),
        Some(&Val::String(Str::Text("brittle_glass".into())))
    );
    assert_eq!(choices("lod_bias_select").len(), 8);
    assert!(
        doc.apply(&set("lod_bias_select", Plain::Choice(8)))
            .is_err()
    );
    assert!(
        doc.apply(&set("material_name", Plain::Number(1.0)))
            .is_err()
    );
    assert!(doc.apply(&set("nothing", Plain::Number(1.0))).is_err());
}

#[test]
fn a_setting_the_picture_does_not_show_says_so() {
    let doc = open(shad(&[]));
    for setting in doc.settings() {
        let light = setting.path.starts_with("parameters[0].");
        assert_eq!(not_seen(setting.path).is_some(), light, "{}", setting.path);
    }
    assert!(not_seen("parameters[0].specular_color").unwrap().contains("Colours and Numbers"));
}

#[test]
fn animating_a_colour_reaches_every_pass_that_reads_it() {
    let tag = shad(&[]);
    let mut doc = open(tag.clone());
    let by = Driver::Object {
        function: "shield_vitality".into(),
        range: None,
    };
    let slot = Slot::new(SlotKind::Colour, 0);
    doc.apply(&Edit::Animate {
        slot,
        part: Part::Colour,
        by: by.clone(),
        function: colours(),
    })
    .unwrap();

    // Read again from the tag it writes.
    let read = open(doc.write().unwrap());
    assert_eq!(read.curves(), 1);
    assert_eq!(read.driver(0).unwrap(), by);
    assert_eq!(read.curve(0).unwrap().to_bytes(), colours());
    let r = read.record();
    assert_eq!(
        r.at("postprocess[0].lods[0].layer_mask"),
        Some(&int(0b1010))
    );
    let view = read.view(0).unwrap();
    let into: Vec<&str> = view
        .wires_to(&NodeId::Slot(slot))
        .map(|w| w.into.as_str())
        .collect();
    assert_eq!(
        into,
        ["combiner stage 1 c1, colour", "final combiner c0, colour"]
    );
    assert_eq!(
        view.node(&NodeId::Curve(0)).unwrap().detail,
        "#ff8000 to #ffffff, rising"
    );

    // The alpha beside it is another slot's, so it can still move.
    let mut doc = read;
    let alpha = Slot::new(SlotKind::Colour, 1);
    let time = Driver::Time { seconds: 2.0 };
    doc.apply(&Edit::Animate {
        slot: alpha,
        part: Part::Alpha,
        by: time.clone(),
        function: rise(0.0, 1.0),
    })
    .unwrap();
    assert_eq!(doc.curves(), 2);

    // Stopping both, in either order, leaves the tag as it was.
    doc.apply(&Edit::Stop { curve: 0 }).unwrap();
    assert_eq!(doc.driver(0).unwrap(), time);
    doc.apply(&Edit::Stop { curve: 0 }).unwrap();
    assert_eq!(
        defs::canonical(&doc.write().unwrap()),
        defs::canonical(&tag)
    );
}

#[test]
fn animating_one_number_of_a_vector_leaves_the_others() {
    let mut doc = open(shad(&[]));
    let slot = Slot::new(SlotKind::Vector, 1);
    let time = Driver::Time { seconds: 1.0 };
    doc.apply(&Edit::Animate {
        slot,
        part: Part::Green,
        by: time.clone(),
        function: rise(0.0, 1.0),
    })
    .unwrap();
    let r = doc.record();
    // v10's y: register 10, bank 0, mode 1.
    assert_eq!(
        r.at("postprocess[0].animations[0].target"),
        Some(&int(1 << 5 | 10))
    );
    assert_eq!(r.at("postprocess[0].lods[0].layer_mask"), Some(&int(0b10)));
    // The binding fills x, y and z, so there is no w to move.
    let why = doc
        .apply(&Edit::Animate {
            slot,
            part: Part::Alpha,
            by: time.clone(),
            function: rise(0.0, 1.0),
        })
        .unwrap_err();
    assert!(why.0.contains("never reads"), "{why}");
    let why = doc
        .apply(&Edit::Animate {
            slot,
            part: Part::Green,
            by: time,
            function: rise(0.0, 1.0),
        })
        .unwrap_err();
    assert!(why.0.contains("animated already"), "{why}");
}

/// The shader whose first colour is its glow's, and a change of that glow.
fn glowing() -> ShaderTag {
    let stem = stem_of("passes\\self_illumination");
    let template = Template::read(&stem, &mut spas).expect("a template");
    ShaderTag::open(shad(&[]), Some(template)).expect("a shader")
}

fn glows(s: &mut ShaderTag, change: GlowEdit) {
    for edit in s.glow_edits(&change).expect("edits") {
        s.apply(&edit).expect("an edit");
    }
}

#[test]
fn a_glow_begins_to_swing_changes_and_stays_again() {
    assert_eq!(open(shad(&[])).glow(), None, "it has no colour for one");
    let mut s = glowing();
    let still = s.glow().expect("a glow");
    assert_eq!((still.swing, still.curve), (Swing::Still, None));
    assert_eq!(still.colours, [0xff80_4020]);
    assert!(
        s.glow_edits(&GlowEdit::Seconds(2.0)).is_err(),
        "nothing moves"
    );

    glows(&mut s, GlowEdit::Swing(Swing::Gently));
    let swings = s.glow().expect("a glow");
    assert_eq!((swings.swing, swings.seconds), (Swing::Gently, Some(4.0)));
    assert_eq!(swings.colours, [0xff26_130a, 0xff80_4020]);
    assert!(swings.dark_first());
    // Its wave begins at the end colour and is at the first half-way.
    assert_eq!(swings.shades.len(), 64);
    let [dark, bright] = swings.moments();
    assert!(
        (dark - 0.5).abs() < 0.04 && bright == 0.0,
        "{dark} {bright}"
    );
    assert_eq!(still.moments(), [0.0, 0.0]);

    glows(
        &mut s,
        GlowEdit::Colour {
            n: 0,
            rgb: 0x5a1400,
        },
    );
    glows(
        &mut s,
        GlowEdit::Colour {
            n: 1,
            rgb: 0xffa63c,
        },
    );
    glows(&mut s, GlowEdit::Seconds(8.0));
    glows(&mut s, GlowEdit::Swing(Swing::Jumps));
    let now = s.glow().expect("a glow");
    assert_eq!((now.swing, now.seconds), (Swing::Jumps, Some(8.0)));
    assert_eq!(now.colours, [0xff5a_1400, 0xffff_a63c]);
    assert!(s.glow_edits(&GlowEdit::Colour { n: 2, rgb: 0 }).is_err());
    assert!(s.glow_edits(&GlowEdit::Swing(Swing::Own)).is_err());

    glows(&mut s, GlowEdit::Swing(Swing::Still));
    let still = s.glow().expect("a glow");
    assert_eq!((still.curve, still.colours), (None, vec![0xffff_a63c]));
}

/// Puts `part` of the glow back to what it was in `was`.
fn goes_back(s: &mut ShaderTag, was: &ShaderTag, part: GlowPart) {
    for edit in s.glow_back(was, part).expect("edits") {
        s.apply(&edit).expect("an edit");
    }
    let (now, then) = (s.glow().expect("a glow"), was.glow().expect("a glow"));
    assert!(!now.differs(&then, part), "{part:?}");
}

#[test]
fn each_part_of_a_glow_goes_back_by_itself() {
    let first = GlowPart::Colour(0);
    let still = glowing();
    let mut s = still.clone();
    assert!(s.glow_back(&still, GlowPart::Swing).unwrap().is_empty());
    glows(&mut s, GlowEdit::Swing(Swing::Gently));
    let swung = s.clone();
    let of = |s: &ShaderTag| s.glow().expect("a glow");
    assert!(of(&s).differs(&of(&still), GlowPart::Swing));
    assert!(
        !of(&s).differs(&of(&still), first),
        "a colour more comes with the swing"
    );

    glows(
        &mut s,
        GlowEdit::Colour {
            n: 0,
            rgb: 0x0a_0b0c,
        },
    );
    glows(&mut s, GlowEdit::Seconds(9.0));
    glows(&mut s, GlowEdit::Swing(Swing::Jumps));
    goes_back(&mut s, &swung, GlowPart::Swing);
    let now = of(&s);
    assert_eq!((now.colours[0], now.seconds), (0xff0a_0b0c, Some(9.0)));
    goes_back(&mut s, &swung, first);
    assert_eq!(of(&s).seconds, Some(9.0));
    goes_back(&mut s, &swung, GlowPart::Seconds);
    assert_eq!(of(&s), of(&swung));

    // One that was stopped has the curve it had.
    glows(&mut s, GlowEdit::Swing(Swing::Still));
    goes_back(&mut s, &swung, GlowPart::Swing);
    assert_eq!(of(&s), of(&swung));
    goes_back(&mut s, &still, GlowPart::Swing);
    assert_eq!(of(&s).curve, None);
}

/// One the object moves says so, and is timed once it swings by itself.
#[test]
fn a_glow_the_object_moves_is_not_timed() {
    let mut s = glowing();
    s.apply(&Edit::Animate {
        slot: Slot::new(SlotKind::Colour, 0),
        part: Part::Colour,
        by: Driver::Object {
            function: "shield_vitality".into(),
            range: None,
        },
        function: colours(),
    })
    .expect("an edit");
    let moved = s.clone();
    let glow = s.glow().expect("a glow");
    assert_eq!(
        (glow.seconds, glow.by.as_deref(), glow.swing),
        (None, Some("shield_vitality"), Swing::Own)
    );
    assert!(s.glow_edits(&GlowEdit::Seconds(2.0)).is_err());
    glows(&mut s, GlowEdit::Swing(Swing::Evenly));
    let now = s.glow().expect("a glow");
    assert_eq!(
        (now.seconds, now.by, now.swing),
        (Some(4.0), None, Swing::Evenly)
    );
    assert_eq!(now.colours, glow.colours);
    goes_back(&mut s, &moved, GlowPart::Swing);
    assert_eq!(s.glow(), Some(glow));
}

#[test]
fn stopping_a_slide_stops_the_whole_movement_and_keeps_the_images() {
    let mut doc = open(sliding());
    doc.apply(&Edit::Stop { curve: 1 }).unwrap();
    assert_eq!(doc.curves(), 1);
    assert_eq!(doc.curve(0).unwrap().to_bytes(), rise(0.0, 8.0));
    let view = doc.view(0).unwrap();
    let into: Vec<&str> = view
        .wires_to(&NodeId::Slot(Slot::new(SlotKind::Bitmap, 0)))
        .map(|w| w.into.as_str())
        .collect();
    assert_eq!(into, ["image"]);
    // The register the movement filled goes back to the slot's own value.
    assert_eq!(
        doc.record()
            .at("postprocess[0].implementations[0].vertex_constant_animations"),
        Some(&int(0))
    );
}

#[test]
fn a_curve_and_its_driver_change_in_place() {
    let mut doc = open(sliding());
    let before = doc.record().at("postprocess[0].animations").cloned();
    doc.apply(&Edit::Curve {
        curve: 0,
        function: curve(
            FunctionType::Periodic,
            0,
            [0.0, 4.0],
            &[1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0],
            0,
        ),
    })
    .unwrap();
    doc.apply(&Edit::Drive {
        curve: 0,
        by: Driver::Time { seconds: 0.5 },
    })
    .unwrap();
    assert_eq!(doc.driver(0).unwrap(), Driver::Time { seconds: 0.5 });
    assert_eq!(
        doc.record().at("postprocess[0].animations").cloned(),
        before
    );
    assert!(
        doc.apply(&Edit::Drive {
            curve: 0,
            by: Driver::Time { seconds: 0.0 }
        })
        .is_err()
    );
    assert!(
        doc.apply(&Edit::Curve {
            curve: 0,
            function: vec![1, 2, 3]
        })
        .is_err()
    );
    let undrawn = curve(FunctionType::MultiSpline, 0, [0.0, 1.0], &[0.0; 8], 0);
    assert!(
        doc.apply(&Edit::Curve {
            curve: 0,
            function: undrawn
        })
        .unwrap_err()
        .0
        .contains("draws nothing")
    );
}

#[test]
fn what_a_shader_cannot_take_is_refused_in_words() {
    let mut doc = open(shad(&[]));
    let why = doc.apply(&Edit::Colour { slot: 9, argb: 0 }).unwrap_err();
    assert_eq!(why.0, "this shader has 2 colours, so there is no colour 9");
    let slot = Slot::new(SlotKind::Colour, 0);
    let time = Driver::Time { seconds: 1.0 };
    assert!(
        doc.apply(&Edit::Animate {
            slot,
            part: Part::Colour,
            by: time.clone(),
            function: rise(0.0, 1.0)
        })
        .is_err()
    );
    assert!(
        doc.apply(&Edit::Animate {
            slot,
            part: Part::Red,
            by: time,
            function: colours()
        })
        .is_err()
    );
    assert!(!doc.can_undo());

    let owner = TagKey::new(SHAD, "other");
    let alias = LooseTag {
        key: TagKey::new(SHAD, "same"),
        body: Body::Alias { owner, offset: 0 },
    };
    assert!(
        ShaderTag::open(alias, None)
            .unwrap_err()
            .0
            .contains("part of other")
    );
    assert!(ShaderTag::open(stem(), None).is_err());
}

#[test]
fn another_template_must_find_its_slots() {
    let mut doc = open(shad(&[(
        "vectors",
        Val::Block(vec![row(SHAD, "postprocess.vectors", &[]); 2]),
    )]));
    let mut other = stem();
    other.key.path = "templates\\painted_metal".into();
    let other = Template::read(&other, &mut |_| None).unwrap();
    // Its passes were not handed over: the stages are not named, and it
    // says so once a pass.
    assert_eq!(other.problems.len(), 2);
    assert_eq!(
        other.uses(Slot::new(SlotKind::Bitmap, 0))[0].reads,
        "texture slot 0"
    );
    assert!(doc.set_template(other.clone()).unwrap());
    assert_eq!(
        doc.template_path().as_deref(),
        Some("templates\\painted_metal")
    );
    assert_eq!(doc.template(), Some(&other));
    assert!(doc.undo());
    assert_eq!(doc.template(), Some(&template()));
    assert!(doc.changes().is_empty());

    let small = shad(&[(
        "vectors",
        Val::Block(vec![row(SHAD, "postprocess.vectors", &[])]),
    )]);
    assert!(
        ShaderTag::open(small, Some(other.clone()))
            .unwrap_err()
            .0
            .contains("reads 2 vectors and this shader has 1")
    );
    assert!(
        open(sliding())
            .set_template(other)
            .unwrap_err()
            .0
            .contains("animated")
    );
}

#[test]
fn a_shader_opens_without_its_template() {
    let mut doc = ShaderTag::open(shad(&[]), None).unwrap();
    assert!(
        doc.apply(&Edit::Vector {
            slot: 1,
            value: [1.0, 0.0, 0.0, 0.0]
        })
        .unwrap()
    );
    assert_eq!(doc.view(0).unwrap().problems.len(), 1);
    let animate = Edit::Animate {
        slot: Slot::new(SlotKind::Colour, 0),
        part: Part::Colour,
        by: Driver::Time { seconds: 1.0 },
        function: colours(),
    };
    assert!(
        doc.apply(&animate)
            .unwrap_err()
            .0
            .contains("template is not here")
    );
}

#[test]
fn a_template_says_which_passes_draw() {
    let t = template();
    let passes: Vec<(PassAt, &str)> = t.passes().collect();
    assert_eq!(
        passes,
        [
            (
                PassAt {
                    lod: 0,
                    layer: 1,
                    pass: 0
                },
                "passes\\lit"
            ),
            (
                PassAt {
                    lod: 0,
                    layer: 3,
                    pass: 0
                },
                "passes\\glow"
            ),
        ]
    );
    let c = t.counts();
    assert_eq!((c.bitmaps, c.colours, c.vectors), (2, 2, 2));
}

#[test]
fn an_edit_is_the_same_as_json() {
    let edits = [
        Edit::Bitmap {
            slot: 0,
            path: None,
            images: 1,
        },
        Edit::Animate {
            slot: Slot::new(SlotKind::Colour, 0),
            part: Part::Colour,
            by: Driver::Object {
                function: "shield_vitality".into(),
                range: None,
            },
            function: colours(),
        },
        Edit::Setting {
            path: "shader_flags".into(),
            value: Plain::Flags(1),
        },
    ];
    for e in edits {
        let text = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Edit>(&text).unwrap(), e, "{text}");
    }
}

#[test]
fn a_shaders_nodes_have_places_and_its_wires_run_right() {
    let s = open(shad(&[]));
    let view = s.view(0).expect("a view");
    let places = view.places();
    assert_eq!(places.len(), view.nodes.len());
    for w in &view.wires {
        let line = view.line(w, &places).expect("a curve");
        assert!(line[0][0] < line[3][0], "{w:?}");
    }
    for (i, a) in places.iter().enumerate() {
        assert!(places[i + 1..].iter().all(|b| !a.meets(b)));
    }
    let text = serde_json::to_value(&view).expect("a view goes out as text");
    assert_eq!(text["nodes"].as_array().map(Vec::len), Some(places.len()));
}

#[test]
fn a_shader_becomes_a_graph_and_says_what_is_left_out() {
    let (graph, left) = open(sliding()).as_graph().expect("a graph");
    assert_eq!(graph.name, "blade_metal");
    assert!(graph.problems().is_empty(), "{:?}", graph.problems());
    let of = |id| graph.node(id).expect("a node");
    let surface = graph.surface().expect("a surface").id;

    // The base map goes through the fine picture into the surface.
    let detail = of(graph.source(surface, "colour").expect("a colour").node);
    assert_eq!(detail.kind.picture(), Some("art\\plate_detail"));
    let base = of(graph.source(detail.id, "colour").expect("under it").node);
    assert_eq!(base.kind.picture(), Some("art\\plate_dif"));
    assert_eq!(graph.nodes.len(), 3);

    let left = left.join("\n");
    for words in ["2 colours", "2 sets of numbers", "move", "plain_metal"] {
        assert!(left.contains(words), "{words} is not in {left}");
    }
    let (_, still) = open(shad(&[])).as_graph().expect("a graph");
    assert!(!still.iter().any(|l| l.contains("move")), "{still:?}");
}
