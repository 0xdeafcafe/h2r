//! A map's sky invented for the tests: one template, two shaders, a picture
//! and a model, held as the tags of a map are.

use std::collections::BTreeMap;

use h1_assets::bitmaps::picture::dxt5;
use h1_assets::models::mode::{ModelOptions, convert_model};
use map::build::{Block, FixupKind, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, TagGroup, TagId};
use sky_edit::{Backdrop, Cut, Kind, Layer, Op, Piece, Sky};
use tags::defs::{Defs, Record, StructDef, Target, Val, default_record, encode};
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, Region, TagKey, TagSource, Tree, Value, sha256};

use crate::build::{CLOUDS, Drawn, Shader, dome, model, needs, prepare, runs, sections};
use crate::edit::{at_home, own, seen_at, split};
use crate::record::key;
use crate::{Cutter, Error, Look, Mesh, Model, Paint, Picture, Point, Prepared, Result, Shape, Sources, library, open};

tag_defs_data::install_for_tests!();

const SKY: &str = r"scenarios\skies\harbour\harbour";
const STEM: &str = r"shaders\shader_templates\transparent\sky_one_alpha_env";
const PICTURE: &str = r"scenarios\skies\harbour\bitmaps\moon";
const FOLDER: &str = r"maps\new\sky";

fn shader(name: &str) -> TagKey {
    key(b"shad", &format!(r"scenarios\skies\harbour\shaders\{name}"))
}

/// Tags held by themselves.
#[derive(Default)]
struct World {
    tags: BTreeMap<TagKey, LooseTag>,
    raws: BTreeMap<[u8; 32], Vec<u8>>,
}

impl World {
    /// The built tags of a set.
    fn of(set: &TagSet) -> World {
        let mut out = World::default();
        for slot in &set.slots {
            let (Some(tag), Some(name)) = (&slot.tag, &slot.name) else { continue };
            let TagPayload::Built(root) = &tag.payload else { continue };
            let mut tree = Tree::default();
            out.node(set, root, 1, root.bytes.len(), &mut tree);
            let key = TagKey::new(tag.group, name);
            out.tags.insert(key.clone(), LooseTag { key, body: Body::Tree(tree) });
        }
        out
    }

    fn node(&mut self, set: &TagSet, block: &Block, count: u32, size: usize, tree: &mut Tree) -> u32 {
        let at = tree.nodes.len();
        tree.nodes.push(Node::default());
        let (mut bytes, mut fields) = (block.bytes.clone(), Vec::new());
        let mut word = |at: u32, v: u32| bytes[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
        let named = |id: &TagId| {
            let name = set.slots[id.index()].name.clone().unwrap();
            TagKey::new(set.tag(*id).unwrap().group, name)
        };
        for f in &block.fixups {
            let o = f.offset;
            match &f.kind {
                FixupKind::Block { count, child } => {
                    word(o, *count);
                    word(o + 4, 0);
                    if *count > 0 {
                        let size = child.bytes.len() / *count as usize;
                        fields.push((o, Value::Block(self.node(set, child, *count, size, tree))));
                    }
                }
                FixupKind::Data(child) => {
                    word(o, 0);
                    word(o + 4, 0);
                    if !child.bytes.is_empty() {
                        fields.push((o, Value::Data(self.node(set, child, child.bytes.len() as u32, 1, tree))));
                    }
                }
                FixupKind::TagRef(TagId::NULL) => {
                    word(o, u32::MAX);
                    word(o + 4, u32::MAX);
                }
                FixupKind::TagRef(id) => {
                    let to = named(id);
                    word(o, to.group.as_u32());
                    word(o + 4, 0);
                    fields.push((o + 4, Value::Ref(to)));
                }
                FixupKind::TagId(TagId::NULL) => word(o, u32::MAX),
                FixupKind::TagId(id) => {
                    word(o, 0);
                    fields.push((o, Value::Ref(named(id))));
                }
                FixupKind::StringId(s) => {
                    word(o, 0);
                    if !s.is_empty() {
                        fields.push((o, Value::String(s.clone())));
                    }
                }
                FixupKind::Raw(RawRef::Local(id)) => {
                    let data = set.raw[id.0].bytes.clone();
                    let raw = RawRes { origin: Origin::Local, len: data.len() as u32, hash: sha256(&data) };
                    self.raws.insert(raw.hash, data);
                    word(o, 0);
                    fields.push((o, Value::Raw(tree.raws.len() as u32)));
                    tree.raws.push(raw);
                }
                FixupKind::Raw(_) => word(o, u32::MAX),
                other => panic!("no sky tag has {other:?}"),
            }
        }
        fields.sort_by_key(|f| f.0);
        tree.nodes[at] = Node { bytes, count, size: size as u32, align: block.align, fields };
        at as u32
    }

    fn put(&mut self, key: TagKey, rec: &Record) {
        let tag = encode(def(&key.group), key.clone(), rec, Region::Metadata).unwrap();
        self.tags.insert(key, tag);
    }
}

impl TagSource for World {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.keys().cloned().collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.tags.get(key).cloned())
    }
    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Ok(self.raws[&raw.hash].clone())
    }
    fn groups(&self) -> Vec<TagGroup> {
        Vec::new()
    }
}

/// The one map there is, and nothing or one mesh of the author's.
struct Disc {
    harbour: World,
    mesh: Option<Mesh>,
}

impl Sources for Disc {
    fn map(&mut self, map: &str) -> Result<&mut dyn TagSource> {
        if map == "harbour" { Ok(&mut self.harbour) } else { Err(Error(format!("the disc has no {map}"))) }
    }
    fn mesh(&mut self, name: &str) -> Result<Mesh> {
        self.mesh.clone().ok_or_else(|| Error(format!("the map has no mesh {name}")))
    }
    fn picture(&mut self, name: &str) -> Result<Picture> {
        Err(Error(format!("the map has no picture {name}")))
    }
}

fn def(group: &FourCC) -> &'static StructDef {
    Defs::builtin().group(*group).unwrap()
}

fn set(rec: &mut Record, values: Vec<(&str, Val)>) {
    for (name, value) in values {
        rec.set(name, value).unwrap();
    }
}

fn part_of(group: &[u8; 4], path: &str, values: Vec<(&str, Val)>) -> Record {
    let mut rec = default_record(def(&FourCC(*group)).child(path).unwrap());
    set(&mut rec, values);
    rec
}

fn names(key: &TagKey) -> Val {
    Val::Ref { group: key.group.as_u32(), target: Target::Key(key.clone()) }
}

/// A template whose sky pass lays the first picture, in slot 3, on stage 1.
fn template() -> Record {
    let range = |first: i64, count: i64| Val::Int(count << 9 | first);
    // All four parts of the constants 18 + 2 and 19 + 2, for slot 3.
    let row = |n: i64| Val::Int(3 << 10 | 13 << 5 | 0x10 | (2 + n));
    let stem = |path: &str, values| part_of(b"stem", path, values);
    let mut layers = vec![stem("postprocess.layers", vec![]); 16];
    set(&mut layers[15], vec![("passes", range(0, 1))]);
    let bindings = vec![
        stem("postprocess.bindings", vec![("target", Val::Int(3)), ("source", Val::Int(0))]),
        stem("postprocess.bindings", vec![("target", row(0)), ("source", Val::Int(0))]),
        stem("postprocess.bindings", vec![("target", row(1)), ("source", Val::Int(1))]),
    ];
    let by = vec![("bitmaps", range(0, 1)), ("vertex_constants", range(1, 2))];
    let post = stem(
        "postprocess",
        vec![
            ("lods", Val::Block(vec![stem("postprocess.lods", vec![("layers", range(0, 16))])])),
            ("layers", Val::Block(layers)),
            ("passes", Val::Block(vec![stem("postprocess.passes", vec![("implementations", range(0, 1))])])),
            ("implementations", Val::Block(vec![stem("postprocess.implementations", by)])),
            ("bindings", Val::Block(bindings)),
        ],
    );
    let mut rec = default_record(def(&FourCC(*b"stem")));
    set(&mut rec, vec![("postprocess", Val::Block(vec![post]))]);
    rec
}

fn on_the_template() -> Record {
    let (stem, picture) = (key(b"stem", STEM), key(b"bitm", PICTURE));
    let shad = |path: &str, values| part_of(b"shad", path, values);
    let row = |v: [f32; 4]| shad("postprocess.vectors", vec![("vector", Val::floats(&v))]);
    let bitmap = vec![("bitmap", Val::Datum(Target::Key(picture))), ("lod_offset", Val::Float(9.0))];
    let post = shad(
        "postprocess",
        vec![
            ("template", Val::Datum(Target::Key(stem.clone()))),
            ("bitmaps", Val::Block(vec![shad("postprocess.bitmaps", bitmap)])),
            ("vectors", Val::Block(vec![row([2.0, 0.0, 0.0, 0.25]), row([0.0, 1.0, 0.0, 0.0])])),
        ],
    );
    let mut rec = default_record(def(&FourCC(*b"shad")));
    set(&mut rec, vec![("template", names(&stem)), ("postprocess", Val::Block(vec![post]))]);
    rec
}

/// A flat sheet across the way to the north, `wide` units a side in `n` by
/// `n` squares.
fn sheet(middle: [f32; 3], wide: f32, n: u32) -> Shape {
    let mut out = Shape::default();
    for i in 0..=n {
        for j in 0..=n {
            let uv = [j, i].map(|v| v as f32 / n as f32);
            let at = [middle[0], middle[1] + (uv[0] - 0.5) * wide, middle[2] + (0.5 - uv[1]) * wide];
            out.points.push(Point { at, normal: [-1.0, 0.0, 0.0], uv });
        }
    }
    for i in 0..n {
        for j in 0..n {
            let a = i * (n + 1) + j;
            out.triangles.extend([[a, a + 1, a + n + 1], [a + 1, a + n + 2, a + n + 1]]);
        }
    }
    out
}

fn blank() -> TagSet {
    let mut set = TagSet::new(CacheType::Multiplayer, "new", r"maps\new\new");
    for group in [b"bitm", b"shad", b"stem", b"mode"] {
        set.add_group(FourCC(*group), None, None);
    }
    set
}

/// A moon far off and hills before it, both on the one template; the sky has
/// them twice as large.
fn harbour() -> Disc {
    harbour_with(sheet([500.0, 0.0, 0.0], 400.0, 3))
}

fn harbour_with(hills: Shape) -> Disc {
    let mut made = blank();
    let mut ids = Vec::new();
    let mut drawn = Vec::new();
    for (name, shape) in [("moon", sheet([900.0, 0.0, 300.0], 200.0, 1)), ("hills", hills)] {
        ids.push(made.add_tag(FourCC(*b"shad"), &shader(name).path, TagPayload::Empty).unwrap());
        drawn.push(Drawn { shape, shader: Shader::Taken(shader(name)) });
    }
    let shaders: Vec<Shader> = drawn.iter().map(|d| d.shader.clone()).collect();
    let options = ModelOptions { shaders: ids, strips: true };
    convert_model(&model(&drawn, &shaders).unwrap(), "sky", &options).unwrap().install(&mut made, SKY).unwrap();
    let grey: Vec<u8> = [200u8, 200, 200, 255].repeat(16 * 16);
    dxt5(16, 16, &grey, true).unwrap().install(&mut made, PICTURE).unwrap();
    let mut world = World::of(&made);
    world.put(key(b"stem", STEM), &template());
    for name in ["moon", "hills"] {
        world.put(shader(name), &on_the_template());
    }
    let mut sky = default_record(def(&FourCC(*b"sky ")));
    set(
        &mut sky,
        vec![
            ("model", names(&key(b"mode", SKY))),
            ("model_scale", Val::Float(2.0)),
            ("camera_translation_scale", Val::Float(1.0)),
        ],
    );
    world.put(key(b"sky ", SKY), &sky);
    Disc { harbour: world, mesh: None }
}

fn opened(disc: &mut Disc, cutter: &mut Cutter) -> Sky {
    let opened = open::open(cutter, disc, "harbour", SKY).unwrap();
    assert_eq!(opened.notes, Vec::<String>::new());
    opened.sky
}

fn ready(sky: &Sky, disc: &mut Disc, cutter: &mut Cutter) -> Prepared {
    prepare(sky, 12.0, None, FOLDER, cutter, disc).unwrap()
}

/// The tags the shader of a part made here names, in `set`.
fn made_on(set: &TagSet, called: &str) -> Vec<TagKey> {
    World::of(set).tags[&key(b"shad", &format!(r"{FOLDER}\shaders\{called}"))].references()
}

/// A map with these templates of the game and the bitmaps they take.
fn with_templates(stems: &[&str]) -> TagSet {
    let mut set = blank();
    let fixed = needs().into_iter().filter(|key| key.group == FourCC(*b"bitm"));
    for key in stems.iter().map(|path| key(b"stem", path)).chain(fixed) {
        set.add_tag(key.group, &key.path, TagPayload::Empty).unwrap();
    }
    set
}

fn drawn_in(set: &TagSet) -> (World, Model) {
    let mut world = World::of(set);
    let model = Model::read(&mut world, &format!(r"{FOLDER}\sky")).unwrap();
    (world, model)
}

fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= by)
}

/// The same triangles in the same order, each corner at its place and with
/// its place on the picture.
fn same(a: &Shape, b: &Shape) {
    assert_eq!(a.triangles.len(), b.triangles.len());
    for (n, (&s, &t)) in a.triangles.iter().zip(&b.triangles).enumerate() {
        for p in a.corners(s) {
            let there = b
                .corners(t)
                .into_iter()
                .any(|q| near(p.at, q.at, 0.2) && (0..2).all(|i| (p.uv[i] - q.uv[i]).abs() < 0.001));
            assert!(there, "triangle {n} has a corner at {:?}", p.at);
        }
    }
}

#[test]
fn a_sky_of_the_game_opens_as_its_pieces() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let sky = opened(&mut disc, &mut cutter);
    let ids: Vec<&str> = sky.layers.iter().map(|l| &*l.id).collect();
    assert_eq!(ids, ["moon", "hills"], "in the order they are drawn");
    let Kind::Piece(moon) = &sky.layers[0].kind else { panic!("a piece") };
    let at = [0, 1, 2].map(|i| sky_edit::day::at(&moon.at[i], 12.0));
    assert!(near(at, [1800.0, 0.0, 600.0], 0.2), "twice as far off as its model has it, {at:?}");
    assert_eq!((sky.follows, sky.turn), (1.0, 0.0));
}

#[test]
fn an_untouched_sky_goes_into_a_map_as_it_was() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let sky = opened(&mut disc, &mut cutter);
    let prepared = ready(&sky, &mut disc, &mut cutter);
    assert_eq!(prepared.notes, Vec::<String>::new());
    assert!((prepared.nearest.unwrap() - 1000.0).abs() < 0.5);
    let mut set = blank();
    let installed = prepared.install(&mut set, 4_000.0).unwrap();
    assert!(installed.scale >= 3.9, "its hills are pushed behind the level: {}", installed.scale);
    let (mut world, built) = drawn_in(&set);
    let shaders: Vec<&TagKey> = built.parts.iter().map(|p| &p.shader).collect();
    assert_eq!(shaders, [&shader("moon"), &shader("hills")]);
    assert_eq!(built.parts.iter().map(|p| p.shape.triangles.len()).sum::<usize>(), prepared.triangles());
    same(&built.parts[0].shape, &double(sheet([900.0, 0.0, 300.0], 200.0, 1)));
    same(&built.parts[1].shape, &double(sheet([500.0, 0.0, 0.0], 400.0, 3)));
    let look = Look::read(&mut world, &shader("moon")).unwrap().expect("a pass of the sky's layer");
    assert_eq!(look.pictures[0].picture.path, PICTURE);
}

fn double(mut shape: Shape) -> Shape {
    shape.points.iter_mut().for_each(|p| p.at = p.at.map(|v| v * 2.0));
    shape
}

#[test]
fn a_tint_goes_into_a_copy_of_the_pieces_own_shader() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    let plain = ready(&sky, &mut disc, &mut cutter);
    sky.layers[0].tint = [1.0, 0.0, 0.0].into();
    let red = ready(&sky, &mut disc, &mut cutter);
    assert!(red != plain, "another sky to build");
    let mut set = blank();
    red.install(&mut set, 4_000.0).unwrap();
    let (mut world, built) = drawn_in(&set);
    let own = &built.parts[0].shader;
    assert_eq!(own.path, format!(r"{FOLDER}\shaders\moon\moon"));
    assert_eq!(built.parts[1].shader, shader("hills"), "the other keeps its own");
    let was = Look::read(&mut disc.harbour, &shader("moon")).unwrap().unwrap();
    let is = Look::read(&mut world, own).unwrap().unwrap();
    assert_eq!(
        (is.adds, is.pictures[0].across, is.pictures[0].down),
        (was.adds, was.pictures[0].across, was.pictures[0].down)
    );
    let [r, g, b, _] = Picture::read(&mut world, &is.pictures[0].picture).unwrap().sample([0.5, 0.5]);
    assert!(r > 0.7 && g < 0.05 && b < 0.05, "{r} {g} {b}");
}

#[test]
fn a_piece_this_disc_has_not_is_left_out_and_said() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    let Kind::Piece(Piece { from: Cut::Game(cut), .. }) = &mut sky.layers[1].kind else { panic!("a cut") };
    cut.shader = r"scenarios\skies\harbour\shaders\cliffs".into();
    let prepared = ready(&sky, &mut disc, &mut cutter);
    assert_eq!(prepared.triangles(), 2);
    assert!(prepared.notes.len() == 1 && prepared.notes[0].starts_with("hills is left out"), "{:?}", prepared.notes);
}

#[test]
fn a_mesh_of_the_maps_own_is_drawn_by_a_template_the_map_must_have() {
    let mut disc = harbour();
    disc.mesh = Some(Mesh { shape: sheet([0.0; 3], 50.0, 2), picture: None });
    let mut cutter = Cutter::default();
    let mut sky = Sky { backdrop: Backdrop::Plain([0.0, 0.2, 1.0].into()), horizon: false, ..Sky::default() };
    sky.layers =
        vec![Layer::new("spire", Kind::Piece(Piece::new(Cut::Own { mesh: "spire".into() }, [700.0, 10.0, 0.0])))];
    let prepared = ready(&sky, &mut disc, &mut cutter);
    let blue = prepared.clear.unwrap();
    assert!(blue[0] == 0.0 && (blue[1] - 0.481).abs() < 0.01 && blue[2] == 1.0, "as the game has a colour: {blue:?}");
    let mut set = blank();
    let why = prepared.install(&mut set, 0.0).unwrap_err().to_string();
    assert!(why.contains("one_alpha_env"), "{why}");
    let mut set = blank();
    for key in needs() {
        set.add_tag(key.group, &key.path, TagPayload::Empty).unwrap();
    }
    prepared.install(&mut set, 0.0).unwrap();
    let (_, built) = drawn_in(&set);
    let mut there = sheet([700.0, 10.0, 0.0], 50.0, 2);
    there.sort_far_first();
    same(&built.parts[0].shape, &there);
}

#[test]
fn paint_is_a_ball_behind_every_piece() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let sky = opened(&mut disc, &mut cutter);
    let paint = Picture::plain([10, 20, 30, 255]);
    let prepared = prepare(&sky, 12.0, Some(paint.into()), FOLDER, &mut cutter, &mut disc).unwrap();
    assert_eq!(prepared.clear, None, "nothing shows behind it");
    let mut set = blank();
    for key in needs() {
        set.add_tag(key.group, &key.path, TagPayload::Empty).unwrap();
    }
    prepared.install(&mut set, 4_000.0).unwrap();
    let (_, built) = drawn_in(&set);
    assert_eq!(built.parts.len(), 3, "it is a part the sky draws");
    let furthest = built.parts[1].shape.points.iter().map(|p| crate::shape::long(p.at)).fold(0.0, f32::max);
    assert!(built.parts[0].shape.nearest().unwrap() > furthest);
}

/// On the surfaces' template a sky is darkened by the whole of a level's fog,
/// over black: with a fog of 0.8 it is a fifth as bright as it was painted.
#[test]
fn what_is_painted_is_on_the_skies_template_which_takes_no_fog() {
    const SURFACES: &str = r"shaders\shader_templates\transparent\one_alpha_env";
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let sky = Sky { layers: Vec::new(), ..Sky::default() };
    let paint = Some(Picture::plain([100, 150, 200, 255]).into());
    let mut prepared = prepare(&sky, 12.0, paint, FOLDER, &mut cutter, &mut disc).unwrap();
    let on = |set: &TagSet, stem: &str| made_on(set, r"painted\dome").contains(&key(b"stem", stem));

    // Every map has the surfaces', and most have both.
    let mut both = with_templates(&[SURFACES, STEM]);
    assert!(!prepared.lacks_template(&both));
    prepared.install(&mut both, 0.0).unwrap();
    assert!(on(&both, STEM) && !on(&both, SURFACES));

    // One without the skies' draws it dimmed rather than not at all, and has
    // it whole once the template is brought.
    let mut without = with_templates(&[SURFACES]);
    assert!(prepared.lacks_template(&without));
    prepared.install(&mut without, 0.0).unwrap();
    assert!(on(&without, SURFACES));
    let mut brought = with_templates(&[SURFACES]);
    prepared.bring_template(&mut disc.harbour).unwrap();
    assert!(!prepared.lacks_template(&brought));
    prepared.install(&mut brought, 0.0).unwrap();
    assert!(on(&brought, STEM) && !on(&brought, SURFACES));
}

#[test]
fn the_painted_ball_has_the_panorama_the_way_it_was_painted() {
    let paint = sky_edit::Panorama::new(128, 64, vec![[0.0; 3]; 128 * 64]).unwrap();
    let ball = dome(1.0);
    for (column, row) in [(3, 31), (20, 10), (64, 40), (100, 50), (127, 20)] {
        let way = paint.way(column, row);
        let (_, uv) = ball.triangles.iter().find_map(|&t| crate::shape::hit(ball.corners(t), way)).unwrap();
        let want = [(column as f32 + 0.5) / 128.0, (row as f32 + 0.5) / 64.0];
        assert!((0..2).all(|i| (uv[i] - want[i]).abs() < 0.004), "{uv:?} and not {want:?}");
        // The clouds are laid over the top half of it.
        let half = crate::build::overhead(1.0);
        let over = half.triangles.iter().find_map(|&t| crate::shape::hit(half.corners(t), way)).map(|(_, uv)| uv);
        assert_eq!(over.is_some(), row < 32, "the horizon is its edge");
        assert!(over.is_none_or(|uv| (uv[0] - want[0]).abs() < 0.004 && (uv[1] - 2.0 * want[1]).abs() < 0.008), "{over:?}");
    }
}

/// The clouds of a sky are a part of their own over its paint and behind every
/// piece, which a game that gives them depth can leave out.
#[test]
fn painted_clouds_are_a_part_of_their_own() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let sky = opened(&mut disc, &mut cutter);
    let over = Picture { width: 128, height: 32, rgba: [240, 240, 240, 90].repeat(128 * 32) };
    let paint = Paint { sky: Picture::plain([10, 20, 30, 255]), clouds: Some(over) };
    let prepared = prepare(&sky, 12.0, Some(paint), FOLDER, &mut cutter, &mut disc).unwrap();
    let shader = format!(r"{FOLDER}\shaders\{CLOUDS}");
    assert_eq!(prepared.clouds, [shader.clone()]);
    let mut set = blank();
    for key in needs() {
        set.add_tag(key.group, &key.path, TagPayload::Empty).unwrap();
    }
    prepared.install(&mut set, 4_000.0).unwrap();
    let (mut world, built) = drawn_in(&set);
    let order: Vec<&str> = built.parts.iter().filter_map(|p| p.shader.path.rsplit('\\').next()).collect();
    assert_eq!(order, ["dome", "clouds", "moon", "hills"]);
    assert_eq!(built.parts[1].shader.path, shader);
    let points = &built.parts[1].shape.points;
    assert!(points.iter().all(|p| p.at[2] > -1.0) && points.iter().any(|p| p.at[2] > 1_000.0), "over the horizon");
    let bitmap = key(b"bitm", &format!(r"{FOLDER}\bitmaps\{CLOUDS}"));
    let [.., hides] = Picture::read(&mut world, &bitmap).unwrap().sample([0.5, 0.5]);
    assert!((hides - 90.0 / 255.0).abs() < 0.02, "{hides}");
    assert!(ready(&sky, &mut disc, &mut cutter).clouds.is_empty(), "and one with none has no such part");
}

#[test]
fn a_piece_too_large_for_a_section_goes_in_several_in_order() {
    let shape = sheet([3_000.0, 0.0, 0.0], 5_000.0, 110);
    let own = Shader::Taken(shader("moon"));
    let parts = [Drawn { shape: shape.clone(), shader: own.clone() }];
    let cut = sections(&parts, std::slice::from_ref(&own)).unwrap();
    assert_eq!(cut.len(), 3);
    let places: Vec<[f32; 3]> =
        cut.iter().flatten().flat_map(|c| c.shape.triangles.iter().map(|t| c.shape.points[t[0] as usize].at)).collect();
    let were: Vec<[f32; 3]> = shape.triangles.iter().map(|t| shape.points[t[0] as usize].at).collect();
    assert_eq!(places, were);
    let many: Vec<Drawn> = (0..8).map(|_| parts[0].clone()).collect();
    assert!(sections(&many, &[own]).is_err(), "more than a model takes is refused, not cut short");
}

#[test]
fn a_picture_runs_square_to_the_face_it_is_on() {
    let shape = sheet([10.0, 0.0, 0.0], 4.0, 1);
    for ([along, across], p) in runs(&shape).into_iter().zip(&shape.points) {
        assert!(near(along, [0.0, 1.0, 0.0], 1e-5), "the way u grows");
        assert!(crate::shape::dot(across, along).abs() < 1e-5 && crate::shape::dot(across, p.normal).abs() < 1e-5);
    }
}

#[test]
fn the_library_lists_each_part_the_game_draws() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let all = library::of_map(&mut cutter, &mut disc, "harbour").unwrap();
    assert_eq!(all.iter().map(|e| &*e.name).collect::<Vec<_>>(), ["moon", "hills"]);
    assert_eq!((all[0].triangles, all[0].bits, all[0].picture.as_deref()), (2, 1, Some(PICTURE)));
    // What is listed is what is added.
    let mut sky = Sky::default();
    let mut piece = Piece::new(Cut::Game(all[1].cut.clone()), all[1].at);
    piece.size = 2.0.into();
    let layer = Layer::new(sky.free_id("hills"), Kind::Piece(piece));
    sky.apply(&Op::PutLayer { at: None, layer }).unwrap();
    assert!(ready(&sky, &mut disc, &mut cutter).notes.is_empty());
}

#[test]
fn a_piece_of_the_library_goes_in_as_its_own_sky_has_it_or_where_it_is_put() {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let sky = opened(&mut disc, &mut cutter);
    let Kind::Piece(moon) = &sky.layers[0].kind else { panic!("a piece") };
    let Cut::Game(cut) = &moon.from else { panic!("a cut") };
    let home = at_home(&mut cutter, &mut disc, cut).unwrap();
    assert_eq!(&home, moon);

    let west = seen_at(home, [90.0, 10.0], None);
    let at = west.at.each_ref().map(|n| n.at(0.0));
    let far = 1800.0f32.hypot(600.0);
    assert!(near(at, sky_edit::way(90.0, 10.0).map(|v| v * far), 0.5), "{at:?}");
    assert!((west.turn[0].at(0.0) - 90.0).abs() < 1e-3, "it still faces the eye");
    let mesh = seen_at(own("spire"), [0.0, 0.0], Some(50.0));
    assert!(near(mesh.at.each_ref().map(|n| n.at(0.0)), [50.0, 0.0, 0.0], 1e-3));
}

#[test]
fn a_piece_falls_into_its_bits_and_each_stays_where_it_was() {
    let (near_one, far_one) = (sheet([500.0, 300.0, 0.0], 200.0, 2), sheet([700.0, -300.0, 0.0], 400.0, 1));
    let mut both = near_one.clone();
    let first = both.points.len() as u32;
    both.points.extend(far_one.points.iter().copied());
    both.triangles.extend(far_one.triangles.iter().map(|t| t.map(|i| i + first)));
    let (mut disc, mut cutter) = (harbour_with(both), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    sky.turn = 30.0;
    let Kind::Piece(hills) = &mut sky.layers[1].kind else { panic!("a piece") };
    hills.turn[0] = 45.0.into();
    let whole = crate::Scene::at(&sky, 12.0, &mut cutter, &mut disc);
    let ops = split(&mut cutter, &mut disc, &sky, "hills").unwrap();
    for op in &ops {
        sky.apply(op).unwrap();
    }
    let ids: Vec<&str> = sky.layers.iter().map(|l| &*l.id).collect();
    assert_eq!(ids, ["moon", "hills-1", "hills-2"]);
    let bits = crate::Scene::at(&sky, 12.0, &mut cutter, &mut disc);
    assert_eq!(bits.missing, Vec::new());
    // Every corner there was is there, and no other.
    let corners = |scene: &crate::Scene, from: usize| -> Vec<[f32; 3]> {
        scene.pieces[from..]
            .iter()
            .flat_map(|p| p.shape.triangles.iter().flat_map(move |&t| p.shape.corners(t).map(|c| c.at)))
            .collect()
    };
    let (was, is) = (corners(&whole, 1), corners(&bits, 1));
    assert_eq!(was.len(), is.len());
    assert!(is.iter().all(|a| was.iter().any(|b| near(*a, *b, 0.5))));
    assert!(bits.pieces[1].shape.middle()[0].hypot(bits.pieces[1].shape.middle()[1]) > 1_400.0, "the furthest first");

    let why = |id: &str, disc: &mut Disc, cutter: &mut Cutter| split(cutter, disc, &sky, id).unwrap_err().to_string();
    assert!(why("moon", &mut disc, &mut cutter).contains("all in one bit"));
    assert!(why("hills-1", &mut disc, &mut cutter).contains("one bit already"));
    assert!(why("nobody", &mut disc, &mut cutter).contains("no nobody"));
}

/// The hills of the harbour standing up with some of the evening before them.
fn hazed(whole: f32, foot: f32) -> (Disc, Cutter, Sky) {
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    sky.backdrop = sky_edit::Backdrop::Plain([0.5, 0.1, 0.0].into());
    let Kind::Piece(hills) = &mut sky.layers[1].kind else { panic!("a piece") };
    (hills.haze, hills.foot) = (whole.into(), foot.into());
    (disc, cutter, sky)
}

#[test]
fn a_piece_is_lost_in_the_colour_behind_it_the_same_in_the_picture_and_the_build() {
    const AIR: [f32; 3] = [0.7354, 0.3492, 0.0];
    for (whole, foot) in [(0.4, 0.0), (0.0, 0.8), (0.3, 1.0)] {
        let (mut disc, mut cutter, sky) = hazed(whole, foot);
        let scene = crate::Scene::at(&sky, 12.0, &mut cutter, &mut disc);
        assert_eq!((&scene.missing, &scene.notes), (&Vec::new(), &Vec::new()));
        let hills = &scene.pieces[1];
        let paint = hills.paint(&mut cutter, &mut disc).unwrap();
        // Up the sheet, whose top is where its places begin.
        for down in [0.05, 0.3, 0.6, 0.95] {
            let [r, g, b, a] = paint.at([0.3, down]);
            let lost = 1.0 - (1.0 - whole) * (1.0 - foot * down * down);
            let grey = 200.0 / 255.0;
            let want = AIR.map(|air| grey + (air - grey) * lost);
            assert!(near([r, g, b], want, 0.03) && a > 0.98, "{whole} {foot} at {down}: {r} {g} {b}, not {want:?}");
        }
        // The build has it in its picture, and the moon keeps its shader.
        let prepared = ready(&sky, &mut disc, &mut cutter);
        assert_eq!(prepared.notes, Vec::<String>::new());
        assert_eq!(prepared.bitmaps.len(), 1);
        let picture = &prepared.bitmaps[0].picture;
        assert_eq!(picture.width, if foot > 0.0 { 64 } else { 16 });
        let laid = match &hills.what {
            crate::scene::What::Game { cutout, .. } => cutout.look.pictures[0].clone(),
            crate::scene::What::Own { .. } => panic!("the game's"),
        };
        for down in [0.05, 0.5, 0.95] {
            let ([r, g, b, _], drawn) = (paint.at([0.3, down]), picture.sample(laid.place([0.3, down])));
            assert!(near([r, g, b], [drawn[0], drawn[1], drawn[2]], 0.03), "{down}: {r} {g} {b} and {drawn:?}");
        }
    }
}

#[test]
fn a_piece_whose_picture_repeats_up_it_has_no_haze_of_its_own_at_its_foot() {
    let mut tiled = sheet([500.0, 0.0, 0.0], 400.0, 3);
    tiled.points.iter_mut().for_each(|p| p.uv[1] *= 4.0);
    let flat = Shape {
        points: sheet([500.0, 0.0, 0.0], 400.0, 3)
            .points
            .into_iter()
            .map(|p| Point { at: [500.0 + p.at[2], p.at[1], 0.0], ..p })
            .collect(),
        triangles: sheet([0.0; 3], 1.0, 3).triangles,
    };
    for (hills, why) in [(tiled, "more than once"), (flat, "lies flat")] {
        let (mut disc, mut cutter) = (harbour_with(hills), Cutter::default());
        let mut sky = opened(&mut disc, &mut cutter);
        let Kind::Piece(piece) = &mut sky.layers[1].kind else { panic!("a piece") };
        (piece.haze, piece.foot) = (0.5.into(), 1.0.into());
        let scene = crate::Scene::at(&sky, 12.0, &mut cutter, &mut disc);
        assert!(scene.notes.len() == 1 && scene.notes[0].1.contains(why), "{:?}", scene.notes);
        let paint = scene.pieces[1].paint(&mut cutter, &mut disc).unwrap();
        assert_eq!(paint.at([0.3, 0.1])[0], paint.at([0.3, 0.9])[0], "the same haze all over");
        assert!(ready(&sky, &mut disc, &mut cutter).notes[0].starts_with("hills: there is no more haze at its foot"));
    }
}

#[test]
fn a_built_sky_says_what_it_does_not_do_of_a_layer() {
    use sky_edit::{Clouds, Held, Orb, Place};
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    let said = |sky: &Sky, id: &str| crate::game::not_done(sky, id, true);
    assert_eq!(said(&sky, "hills"), Vec::<String>::new());
    let Kind::Piece(piece) = &mut sky.layers[1].kind else { panic!("a piece") };
    piece.held = Held::Level;
    piece.faces = true;
    let lines = said(&sky, "hills");
    assert!(lines.len() == 1 && lines[0].contains("not held to the level"), "{lines:?}");
    sky.follows = 0.0;
    let lines = said(&sky, "hills");
    assert!(lines.len() == 1 && lines[0].contains("does not turn"), "{lines:?}");
    // Painted, and so behind the pieces that come before it.
    sky.layers.push(Layer::new("clouds", Kind::Clouds(Clouds::default())));
    let lines = said(&sky, "clouds");
    assert!(lines.len() == 2 && lines[0].contains("behind every piece") && lines[1].contains("drift"), "{lines:?}");
    let place = Place::At { azimuth: 0.0.into(), up: 30.0.into() };
    sky.layers.insert(0, Layer::new("full", Kind::Moon(Orb::new(place, 4.0))));
    assert!(said(&sky, "full")[0].contains("shadows"));
    sky.layers[0].hidden = true;
    assert!(said(&sky, "full")[0].contains("hidden"));
    assert!(said(&sky, "nobody").is_empty());
}

#[test]
fn bits_of_a_piece_that_faces_the_eye_stay_as_they_stood() {
    let (near_one, far_one) = (sheet([500.0, 300.0, 0.0], 200.0, 2), sheet([700.0, -300.0, 0.0], 400.0, 1));
    let mut both = near_one;
    let first = both.points.len() as u32;
    both.points.extend(far_one.points.iter().copied());
    both.triangles.extend(far_one.triangles.iter().map(|t| t.map(|i| i + first)));
    let (mut disc, mut cutter) = (harbour_with(both), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    let Kind::Piece(hills) = &mut sky.layers[1].kind else { panic!("a piece") };
    *hills = hills.facing(true, 0.0);
    let whole = crate::Scene::at(&sky, 12.0, &mut cutter, &mut disc);
    for op in &split(&mut cutter, &mut disc, &sky, "hills").unwrap() {
        sky.apply(op).unwrap();
    }
    let bits = crate::Scene::at(&sky, 12.0, &mut cutter, &mut disc);
    let was: Vec<[f32; 3]> = whole.pieces[1].shape.points.iter().map(|p| p.at).collect();
    let is = bits.pieces[1..].iter().flat_map(|p| p.shape.points.iter().map(|p| p.at));
    assert!(is.into_iter().all(|a| was.iter().any(|b| near(a, *b, 0.5))));
    assert!(sky.pieces().skip(1).all(|(_, piece)| piece.faces));
}

/// The harbour with a low sun and brown fog in its sky tag.
fn foggy_harbour() -> Disc {
    let mut disc = harbour();
    let sky = |path: &str, values| part_of(b"sky ", path, values);
    let lamp = vec![("color", Val::floats(&[1.0, 0.5, 0.25])), ("power", Val::Float(2.0))];
    let light = vec![
        ("yaw", Val::Float(30f32.to_radians())),
        ("pitch", Val::Float(10f32.to_radians())),
        ("parameters", Val::Block(vec![sky("lights.parameters", lamp)])),
    ];
    let fog = vec![
        ("color", Val::floats(&[0.5, 0.25, 0.0])),
        ("max_density", Val::Float(0.75)),
        ("opaque_distance", Val::Float(200.0)),
    ];
    let mut rec = default_record(def(&FourCC(*b"sky ")));
    set(
        &mut rec,
        vec![
            ("model", names(&key(b"mode", SKY))),
            ("model_scale", Val::Float(2.0)),
            ("camera_translation_scale", Val::Float(1.0)),
            ("lights", Val::Block(vec![sky("lights", light)])),
            ("fog_a", Val::Block(vec![sky("fog_a", fog)])),
        ],
    );
    disc.harbour.put(key(b"sky ", SKY), &rec);
    disc
}

#[test]
fn a_sky_is_taken_whole_or_in_part_in_place_of_a_levels_own() {
    use crate::take::{Bring, in_place};
    let (mut disc, mut cutter) = (foggy_harbour(), Cutter::default());
    let opened = open::open(&mut cutter, &mut disc, "harbour", SKY).unwrap();
    let fog = opened.fog.clone().expect("it has some");
    assert_eq!((fog.starts.at(0.0), fog.full.at(0.0), fog.thickest.at(0.0)), (0.0, 200.0, 0.75));
    assert!(opened.sky.fog.is_empty(), "a level keeps its own until it is asked for");

    let all = in_place(&opened, &Bring::ALL, None).unwrap();
    assert_eq!((all.layers.len(), all.fog.len(), all.light.keeps_level), (2, 1, false));
    assert_eq!((&all.day, &all.sun), (&opened.sky.day, &opened.sky.sun));
    let some = Bring { keep: Some(vec![1]), light: false, fog: false };
    let hills = in_place(&opened, &some, None).unwrap();
    assert_eq!(hills.layers, opened.sky.layers[1..]);
    assert!(hills.light.keeps_level && hills.fog.is_empty());

    let now = sky_edit::presets::named("golden evening").unwrap();
    let over = in_place(&opened, &some, Some(&now)).unwrap();
    assert_eq!((&over.day, &over.sun, &over.light, &over.fog), (&now.day, &now.sun, &now.light, &now.fog));
    assert!(over.layers == opened.sky.layers[1..] && over.backdrop == opened.sky.backdrop);
    assert!(in_place(&opened, &Bring { keep: Some(vec![2]), ..Bring::default() }, None).is_err());
}

#[test]
fn a_sky_is_taken_over_the_one_there_is_and_each_piece_is_seen_where_it_was() {
    use crate::take::{Bring, on_top};
    let (mut disc, mut cutter) = (foggy_harbour(), Cutter::default());
    let opened = open::open(&mut cutter, &mut disc, "harbour", SKY).unwrap();
    let mut now = sky_edit::presets::named("golden evening").unwrap();
    now.turn = 50.0;
    now.day = sky_edit::Day { clock: sky_edit::Clock::Still { hour: 21.0 }, ..now.day };
    let (ops, notes) = on_top(&opened, &Bring::ALL, &now).unwrap();
    assert_eq!(notes, Vec::<String>::new());
    let mut next = now.clone();
    ops.iter().for_each(|op| drop(next.apply(op).unwrap()));
    let ids: Vec<&str> = next.layers.iter().map(|l| &*l.id).collect();
    assert_eq!(ids[..now.layers.len()], now.layers.iter().map(|l| &*l.id).collect::<Vec<_>>());
    assert_eq!(ids[now.layers.len()..], ["moon-1", "hills-1"], "the sky has a moon and hills");
    let was = opened.sky.seen_at("hills", 0.0).unwrap();
    let is = next.seen_at("hills-1", 0.0).unwrap();
    assert!(near(was, is, 0.05), "{was:?} and {is:?}");
    // The light's way and colour, at this sky's own hour, with its own sun's size.
    assert_eq!((next.day.clock, next.day.path), (now.day.clock, opened.sky.day.path));
    assert_eq!((&next.sun.colour, &next.sun.size), (&opened.sky.sun.colour, &now.sun.size));
    assert_eq!(next.fog.len(), now.fog.len() + 1);
    let bare = Bring { keep: Some(vec![]), light: false, fog: false };
    assert_eq!(on_top(&opened, &bare, &now).unwrap().0, Vec::new());
}

#[test]
fn a_flat_piece_is_turned_to_look_at_the_eye_and_says_how_large_it_is() {
    use crate::edit::{faced, seen_size};
    let (mut disc, mut cutter) = (harbour(), Cutter::default());
    let mut sky = opened(&mut disc, &mut cutter);
    let Kind::Piece(moon) = &mut sky.layers[0].kind else { panic!("a piece") };
    // Twice 200 units a side, twisted out of the way it looked.
    moon.turn = [50.0, 0.0, 0.0].map(Into::into);
    sky.turn = 25.0;
    let size = |sky: &Sky, disc: &mut Disc, cutter: &mut Cutter| seen_size(cutter, disc, sky, "moon", 0.0).unwrap();
    let was = size(&sky, &mut disc, &mut cutter);
    assert!(was[0] < 300.0, "seen from its side: {was:?}");
    sky.apply(&faced(&mut cutter, &mut disc, &sky, "moon", true, 0.0).unwrap()).unwrap();
    let is = size(&sky, &mut disc, &mut cutter);
    assert!((is[0] - 400.0).abs() < 2.0 && (is[1] - 400.0).abs() < 2.0, "{is:?}");
    // Elsewhere it is as large, and when it no longer turns it stands there.
    sky.apply(&sky.put_at("moon", [200.0, 50.0, 700.0], 0.0).unwrap()).unwrap();
    let there = size(&sky, &mut disc, &mut cutter);
    assert!((0..2).all(|i| (there[i] - is[i]).abs() < 0.5), "{there:?}");
    sky.apply(&faced(&mut cutter, &mut disc, &sky, "moon", false, 0.0).unwrap()).unwrap();
    let stays = size(&sky, &mut disc, &mut cutter);
    assert!((0..2).all(|i| (there[i] - stays[i]).abs() < 0.5), "{stays:?}");
    assert!(faced(&mut cutter, &mut disc, &sky, "nobody", true, 0.0).is_err());
}

#[test]
fn what_a_map_does_not_have_is_asked_of_it_once_and_a_map_that_is_not_there_again() {
    let mut disc = harbour();
    let mut cutter = Cutter::default();
    let lacks = cutter.model(&mut disc, "harbour", "nobody").unwrap_err();
    assert!(cutter.model(&mut disc, "elsewhere", "nobody").is_err());
    // With a disc that has no map at all, what was found out is still known,
    // and so it is to a clone.
    struct Gone;
    impl Sources for Gone {
        fn map(&mut self, map: &str) -> Result<&mut dyn TagSource> {
            Err(Error(format!("{map} is asked for")))
        }
        fn mesh(&mut self, name: &str) -> Result<Mesh> {
            Err(Error(name.to_owned()))
        }
        fn picture(&mut self, name: &str) -> Result<Picture> {
            Err(Error(name.to_owned()))
        }
    }
    let mut other = cutter.clone();
    assert_eq!(other.model(&mut Gone, "harbour", "nobody").unwrap_err(), lacks);
    assert_eq!(other.model(&mut Gone, "elsewhere", "nobody").unwrap_err(), Error("elsewhere is asked for".into()));
}
