//! A changed level, written out and loaded as the game loads it, with the
//! simulation asked where its ground, its walls and its rooms are. The base is
//! invented; no disc.
//!
//! What would break these: a build that leaves the solid shape as it was while
//! the picture moves, a structure written where its row does not say, a save
//! that drops an edit, or a tree the simulation's own walk cannot follow.

use std::io::Cursor;

use content_kit::stage::map::Base;
use geometry_edit::{GeometrySession, Target, TargetKind};
use ground_edit::{Brush, Op, Recipe, Step, Stroke};
use map::{Map, RawPointer, ResourceFile, TagId};
use mesh_edit::{MeshOp, SelectHow, SelectMode};
use scenario_edit::{BspPatch, GeometryChanges, GeometryGrown, RawAppend, RawPatch, Session};
use tags::geometry::RawSource;
use tags::repo::{Body, LooseTag, Node, Region, TagKey, Tree};

use crate::ground::{Land, tests as grounds};
use crate::loaded::Loaded;
use crate::{Kind, Request, Template, build};

/// A weapon and a vehicle for the invented base: every multiplayer level has a
/// spawner of each ([`crate::Census::items`]). Collections, with nothing in them.
const ITEMS: [(&[u8; 4], &str); 2] = [(b"itmc", "test\\arms"), (b"vehc", "test\\cars")];

/// The invented base with the one shader template ground is drawn by, and
/// [`ITEMS`].
fn base() -> (content_kit::stage::fixture::Fake, Base) {
    let (mut src, mut base) = content_kit::stage::fixture::make();
    let stem = TagKey::new(content_kit::stage::kit::STEM, h1_convert::shad::TEX_BUMP_DETAIL_BLEND_DETAIL.stem);
    let mut put = |key: TagKey, size: u32| {
        let node = Node { bytes: vec![0; size as usize], count: 1, size, align: 4, fields: Vec::new() };
        let tree = Tree { region: Region::Metadata, format: Default::default(), nodes: vec![node], raws: Vec::new(), losses: Vec::new() };
        src.tags.push(LooseTag { key: key.clone(), body: Body::Tree(tree) });
        base.keys.push(key);
    };
    put(stem, 4);
    for (group, path) in ITEMS {
        put(TagKey::new(map::FourCC(*group), path), 0xc);
    }
    (src, base)
}

/// The courtyard with nothing the invented base has not: its weapon and its
/// vehicle are [`ITEMS`], and its walls stand on `recipe`, or on their own floor.
fn template(recipe: Option<&Recipe>) -> Template {
    let mut t = Template::named("courtyard").expect("the template");
    t.pieces.clear();
    assert_eq!(t.multiplayer.items.len(), ITEMS.len(), "a weapon and a vehicle");
    for (item, (group, path)) in t.multiplayer.items.iter_mut().zip(ITEMS) {
        item.tag = format!("{}:{path}", String::from_utf8_lossy(group));
    }
    t.multiplayer.starts_with.clear();
    t.multiplayer.keep.clear();
    t.multiplayer.roles.clear();
    t.multiplayer.biped = content_kit::stage::kit::biped().into();
    if let Some(recipe) = recipe {
        t.structure = None;
        t.land = Some(Land::of(recipe.clone()));
        t.laid = Some(grounds::plainly(recipe));
    }
    t
}

fn built(t: &Template) -> build::Built {
    let (mut src, base) = base();
    let req = Request::new("Front Yard", Kind::Multiplayer).expect("a name");
    build::build_over(t, &req, &mut src, &base).expect("the level builds")
}

/// The file a save of `s` writes.
fn file(s: &Session) -> Vec<u8> {
    let mut map = s.source().expect("open").open().expect("reads");
    let mut out = Cursor::new(Vec::new());
    scenario_edit::save::write_patched(&mut map, s.scenario().expect("a level"), &mut out).expect("written");
    out.into_inner()
}

fn hill(steps: &[(&str, Brush, [f32; 2], f32)]) -> Recipe {
    let mut recipe = grounds::hill();
    for (name, brush, at, wide) in steps {
        recipe.steps.push(Step::new(*name, vec![Op::Stroke(Stroke::new(brush.clone(), vec![*at], *wide))]));
    }
    recipe
}

/// How far the ground that is built may be from the one that was shaped: a
/// sample is left out while the triangle over it is within 0.03 of it
/// (`ground_edit::Budget::tolerance`), and between samples it is a little more.
const NEAR: f32 = 0.05;

#[test]
fn someone_stands_on_the_ground_that_was_shaped() {
    let was = hill(&[]);
    let now = hill(&[("Dig", Brush::Raise { by: -2.0 }, [24.0, 16.0], 5.0), ("Hole", Brush::Hole { fill: false }, [6.0, 6.0], 2.0)]);
    let [before, after] = [&was, &now].map(|r| Loaded::of(&file(&built(&template(Some(r))).session), 0).expect("the game loads it"));
    let shaped = now.make().expect("ground");
    let mut moved = 0;
    for i in 0..400 {
        let at = [1.03 + (i % 20) as f32 * 1.51, 1.07 + (i / 20) as f32 * 1.51];
        let want = shaped.at_place(at).map(|p| p.z);
        let stands = after.floor(at);
        match want {
            Some(z) => {
                let got = stands.unwrap_or_else(|| panic!("nothing holds anyone up at {at:?}"));
                assert!((got - z).abs() < NEAR, "at {at:?} the ground is {z} high and is stood on at {got}");
                assert!(after.open([at[0], at[1], z + 0.7]), "{at:?}: no room for a head");
                assert!(!after.open([at[0], at[1], z - 0.1]), "{at:?}: the ground is hollow");
            }
            // Nothing is under this hole. What a level has there is up to
            // whoever cut it; until then nobody falls out of the world.
            None => {
                let shut = shaped.sheet_at(at).expect("on the sheet").z;
                assert!(stands.is_some_and(|z| (z - shut).abs() < NEAR), "{at:?} is a hole at {shut}, stood on at {stands:?}");
            }
        }
        moved += usize::from(match (before.floor(at), stands) {
            (Some(a), Some(b)) => (a - b).abs() > 0.1,
            (a, b) => a.is_some() != b.is_some(),
        });
    }
    assert!((10..200).contains(&moved), "{moved} of 400 places changed: the dig and the hole, and nothing else");
}

struct Raw(Vec<u8>);

impl RawSource for Raw {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let at = p.offset as usize;
        match p.file {
            ResourceFile::Local => self.0.get(at..at + size as usize).map(<[u8]>::to_vec).ok_or(tags::Error::Invalid("past the file")),
            other => Err(tags::Error::MissingResource(other)),
        }
    }
}

/// The walls of the level in `file`, open to be edited, and which they are.
fn shape(file: &[u8]) -> (GeometrySession, Target, TagId) {
    let mut map = Map::from_reader(Cursor::new(file.to_vec())).expect("reads");
    let structure = map.tags().iter().find(|t| t.group.0 == *b"sbsp").expect("a structure").id;
    let whole = Target::new(TargetKind::Cluster, structure, 0);
    let mut s = GeometrySession::new();
    s.open(&mut map, &mut Raw(file.to_vec()), whole).expect("it opens");
    s.keep_collision(structure, true);
    (s, whole, structure)
}

/// What Studio hands the save for an edited shape (`modeling::geometry_edits`).
fn changes(s: &GeometrySession) -> GeometryChanges {
    let p = s.changes().expect("it can be written");
    let mut c = GeometryChanges { from_disc: p.from_disc, ..GeometryChanges::default() };
    let mut tags = p.tags;
    for a in p.appended {
        tags.extend(a.writes);
        c.raw_appends.push(RawAppend { bytes: a.bytes, align: a.align, pointer_space: a.pointer_space, pointer_address: a.pointer_address });
    }
    for w in tags {
        match w.space {
            None => c.patches.push((w.address, w.bytes)),
            Some(space) => c.bsp_patches.push(BspPatch { space, address: w.address, bytes: w.bytes }),
        }
    }
    let grown = |g: geometry_edit::level_collision::GrownBlock| GeometryGrown { pair_space: g.pair_space, pair: g.pair, count: g.count, bytes: g.bytes, align: g.align };
    c.grown = p.grown.into_iter().map(grown).collect();
    c.raw_patches = p.raw.into_iter().map(|w| RawPatch { block: w.block, block_size: w.block_size, offset: w.offset, bytes: w.bytes }).collect();
    c
}

/// The eastern pillar of the courtyard, and the way it is looked at from.
const PILLAR: [[f32; 3]; 2] = [[6.0, -7.5, 0.0], [7.28, -6.22, 2.56]];

#[test]
fn a_wall_that_was_moved_stops_a_shot_where_it_went() {
    let mut level = built(&template(None)).session;
    let source = file(&level);
    let before = Loaded::of(&source, 0).expect("the game loads it");
    let (a, b) = ([4.0, -6.8, 1.0], [9.0, -6.8, 1.0]);
    let at = |l: &Loaded| l.hit(a, b).map(|(t, _)| a[0] + t * (b[0] - a[0]));
    assert!((at(&before).expect("the pillar") - PILLAR[0][0]).abs() < 0.01, "{:?}", at(&before));

    let (mut s, whole, _) = shape(&source);
    let mesh = s.mesh(whole).expect("its faces").clone();
    let west = |f: &mesh_edit::FaceId| {
        let ring: Vec<[f32; 3]> = mesh.face_verts(*f).into_iter().map(|v| mesh.position(v)).collect();
        ring.iter().all(|p| (p[0] - PILLAR[0][0]).abs() < 0.01 && p[1] < -6.0)
    };
    let ids: Vec<u32> = mesh.face_ids().filter(west).map(|f| f.0).collect();
    assert!(!ids.is_empty(), "the pillar's western side");
    let ops = [
        MeshOp::Mode { mode: SelectMode::Face },
        MeshOp::Select { ids, how: SelectHow::Set },
        MeshOp::ExtrudeFaces { offset: [-0.75, 0.0, 0.0] },
    ];
    s.apply(whole, &ops, None).expect("pulled out");
    level.set_geometry_changes(changes(&s)).expect("handed to the save");
    let after = Loaded::of(&file(&level), 0).expect("the game loads it");
    let hit = at(&after).expect("the pillar");
    assert!((hit - (PILLAR[0][0] - 0.75)).abs() < 0.01, "the shot stops at {hit}");
    assert_eq!(after.floor([0.0, 0.0]), before.floor([0.0, 0.0]), "the floor stayed");
    assert_eq!(after.rooms(), before.rooms());

    // Taken back, the file is the one there was.
    assert!(s.undo());
    level.set_geometry_changes(changes(&s)).expect("nothing to write");
    assert!(file(&level) == source, "undo leaves every byte as it was");
}

/// A field with a hollow in it, and a lake as high as its ground.
fn hollow() -> Recipe {
    let dig = Op::Stroke(Stroke::new(Brush::Raise { by: -3.0 }, vec![[16.0, 16.0]], 9.0));
    let mut recipe = grounds::hill();
    recipe.steps = vec![Step::new("Hollow", vec![dig])];
    recipe
}

#[test]
fn a_lake_lies_in_the_hollow_that_was_dug_for_it() {
    use level_packs::water_authored::{Doc, resolve_under};
    use level_packs::water_sheets::{Sheet, SheetLook};
    use water_edit::{Body, Halo, LEVEL, Op as Pour, Shape, Under, Waters};
    let recipe = hollow();
    let data = tempfile::tempdir().expect("a folder");
    let written = crate::write(&built(&template(Some(&recipe))), data.path(), false).expect("written");

    let mut waters = Waters::default();
    let look = waters.level.look.clone();
    let lake = Body { id: "lake-1".into(), look, of: Halo::default(), shape: Shape::Lake { at: [16.0, 16.0], z: 0.0 }, floats: true, flow: [0.0; 2], deep: 4.0, under: Under::default() };
    waters.apply(&Pour::Put { body: lake, at: None }).expect("poured");
    let ground = recipe.make().expect("ground");
    let pools = waters.lay(&ground).expect("laid");
    assert!(pools.get(LEVEL).is_none());
    let laid = pools.get("lake-1").expect("the lake");
    let wears = waters.look(&laid.look).expect("its look");
    let mesh = laid.mesh(&ground, &wears, 512).expect("its surface");
    let corners = mesh.vertices.iter().map(|v| [v.at[0], v.at[1], v.at[2], v.depth, v.waves, v.foam, v.uv[0], v.uv[1]]).collect();
    let numbers = SheetLook {
        material: None,
        style: None,
        colour: wears.colour,
        clarity: wears.clarity,
        waves: [wears.waves.height, wears.waves.length, wears.waves.speed],
        ripples: wears.ripples,
        crests: wears.foam.crests,
        shine: wears.shine,
    };
    let doc = Doc { sheets: vec![Sheet { id: "lake-1".into(), look: numbers, drift: [0.0; 2], shore: None, floats: true, under: None, corners, triangles: mesh.triangles }], ..Doc::default() };
    let file = "water/front.water.yaml";
    // The package its work is saved to, beside the map's own.
    let pond = data.path().join("packages").join("pond");
    std::fs::create_dir_all(pond.join("water")).expect("a folder");
    std::fs::write(pond.join(file), doc.to_yaml().expect("text")).expect("written");
    let list = format!("[package]\nformat = 1\nid = \"pond\"\nname = \"Pond\"\n\n[[item]]\nkind = \"water\"\nsource = \"{file}\"\nmaps = [\"{}\"]\n", written.name);
    std::fs::write(pond.join(content::package::MANIFEST_FILE), list).expect("written");

    // As the game reads both: the map out of its package's layers, and the
    // water of the packages that take it.
    let level = Loaded::of(&crate::package_map(data.path(), &written.name).expect("the package makes its map"), 0).expect("the game loads it");
    let read = resolve_under(data.path(), &written.name);
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!(read.doc, doc, "the lake as it was poured");
    assert!(resolve_under(data.path(), "elsewhere").doc.sheets.is_empty(), "no other level gets it");
    let mut deep = 0;
    for &[x, y, z, depth, ..] in &read.doc.sheets[0].corners {
        if depth < 0.5 {
            continue;
        }
        let bed = level.floor([x + 1e-3, y + 2e-3]).expect("a bed");
        assert!((z - bed - depth).abs() < 0.1, "at {x}, {y}: {depth} deep, and the bed is {bed} under {z}");
        deep += 1;
    }
    assert!(deep > 20, "{deep} corners over the bed");
}

#[test]
fn a_cave_is_walked_into_and_has_a_roof() {
    let recipe = grounds::with_a_cave();
    let level = Loaded::of(&file(&built(&template(Some(&recipe))).session), 0).expect("the game loads it");
    let ground = recipe.make().expect("ground");
    let caves = ground.caves();
    let rings = caves[0].lining.rings();
    let mut roofed = 0;
    // The roof goes from one ring that has it to the next that has it too.
    for [r, on] in rings.array_windows::<2>().filter(|two| two.iter().all(|r| r.roofed)) {
        let half = |k: usize| (r.at[k] + on.at[k]) * 0.5;
        let eye = [half(0) + 1e-3, half(1) + 2e-3, half(2) + r.high * 0.5];
        let to = |z: f32| level.hit(eye, [eye[0], eye[1], eye[2] + z]).map(|(t, _)| t * z.abs());
        assert!(level.open(eye), "{eye:?} is inside the rock");
        let (down, up) = (to(-4.0).expect("a floor"), to(6.0).expect("a roof"));
        assert!((down - r.high * 0.5).abs() < 0.4, "{eye:?} is {down} over the floor");
        assert!(up > 0.4 && up < r.high + 0.5, "the roof is {up} over {eye:?}");
        let top = level.floor([eye[0], eye[1]]).expect("the ground over it");
        assert!(top > eye[2] + up, "{eye:?} has ground over its roof");
        roofed += 1;
    }
    assert!(roofed > 5, "{roofed} rings under a roof");
}

/// The light an object takes standing at `p`: its floor's texel, by the
/// lightmap that is in the file.
fn light(level: &Session, p: [f32; 3]) -> f32 {
    use scenario_edit::{geometry, scene};
    let source = scenario_edit::MapSource { bytes: Some(file(level).into()), ..level.source().expect("open").clone() };
    let mut map = source.open().expect("reads");
    let mut raw = geometry::RawFiles::open(&source).expect("its data");
    let lit = geometry::world_parts_lit(&mut map, &mut raw).expect("its world");
    let mut b = scene::SceneBuilder::new(&mut map, &mut raw, scene::resource_files(&source));
    b.world(&lit.parts, &lit.lightmaps);
    let scene = b.finish();
    let at = scene.light_at(p);
    let batches: Vec<_> = scene.world.batches.iter().map(|b| (b.blend, b.lightmap, b.indices.len())).collect();
    let how = || format!("a lit floor at {p:?}: {} parts, {} failed, lit {:?}, {} pages, {:?}, {batches:?}", lit.parts.len(), lit.failed, lit.bsps.iter().map(|l| &l.lighting).collect::<Vec<_>>(), lit.lightmaps.len(), scene.stats);
    at.unwrap_or_else(|| panic!("{}", how())).iter().sum()
}

#[test]
fn the_shade_of_a_wall_goes_over_when_the_sun_does() {
    let with = |azimuth: f32| {
        let mut t = template(None);
        t.ground["lights"]["sun"]["azimuth"] = azimuth.into();
        built(&t).session
    };
    let (west, east) = (with(180.0), with(0.0));
    let [by_west, by_east] = [[-9.4, 0.3, 0.2], [9.4, 0.3, 0.2]];
    let [a, b, c, d] = [light(&west, by_west), light(&west, by_east), light(&east, by_west), light(&east, by_east)];
    assert!(a < b * 0.7 && d < c * 0.7, "sun in the west: {a} by its wall and {b} across; in the east: {c} and {d}");
}

#[test]
fn a_wall_nobody_sees_stops_a_shot_and_is_gone_when_taken_back() {
    let mut level = built(&template(None)).session;
    let source = file(&level);
    let mut map = Map::from_reader(Cursor::new(source.clone())).expect("reads");
    let structure = map.tags().iter().find(|t| t.group.0 == *b"sbsp").expect("a structure").id;
    let solid = geometry_edit::level_collision::read(&mut map, structure).expect("its solid shape");
    let edit = solid.add_box([-1.0, -1.0, 0.5], [1.0, 1.0, 2.0], 0).expect("added");
    let w = edit.writes();
    let mut c = GeometryChanges { from_disc: true, ..GeometryChanges::default() };
    for p in w.patches {
        match p.space {
            None => c.patches.push((p.address, p.bytes)),
            Some(space) => c.bsp_patches.push(BspPatch { space, address: p.address, bytes: p.bytes }),
        }
    }
    let grown = |g: geometry_edit::level_collision::GrownBlock| GeometryGrown { pair_space: g.pair_space, pair: g.pair, count: g.count, bytes: g.bytes, align: g.align };
    c.grown = w.grown.into_iter().map(grown).collect();
    level.set_geometry_changes(c).expect("handed to the save");
    let after = Loaded::of(&file(&level), 0).expect("the game loads it");
    let shot = |l: &Loaded| l.hit([-4.0, 0.1, 1.0], [4.0, 0.1, 1.0]).map(|(t, _)| -4.0 + 8.0 * t);
    assert_eq!(shot(&Loaded::of(&source, 0).expect("loads")), None, "nothing stood there");
    assert!((shot(&after).expect("the box") + 1.0).abs() < 0.01, "{:?}", shot(&after));
    assert!((after.floor([0.1, 0.2]).expect("its top") - 2.0).abs() < 0.01);
    assert!((after.floor([3.1, 3.2]).expect("the floor")).abs() < 0.01, "beside it all is as it was");
    level.set_geometry_changes(GeometryChanges::default()).expect("taken back");
    assert!(file(&level) == source);
}

#[test]
fn what_was_placed_is_in_the_memory_the_game_reads() {
    use scenario_edit::{BlockKind, Command};
    let mut level = built(&template(None)).session;
    let source = file(&level);
    let sc = level.scenario().expect("a level");
    let starts = sc.block(BlockKind::StartingLocations);
    let n = starts.len();
    let mut one = starts.entry(0).expect("a start").to_vec();
    for (k, v) in [3.25f32, -4.5, 0.05].into_iter().enumerate() {
        one[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    level.apply(Command::add(BlockKind::StartingLocations, one)).expect("placed");
    let after = Loaded::of(&file(&level), 0).expect("the game loads it");
    use sim_collision::GuestRead;
    // The scenario's own list, at the place the engine reads it.
    let (count, at) = (after.u32(after.scenario + 0x100).expect("a count"), after.u32(after.scenario + 0x104).expect("a list"));
    assert_eq!(count as usize, n + 1);
    let last = after.vec3(at + n as u32 * 0x34).expect("the last").map(f32::from_bits);
    assert_eq!(last, [3.25, -4.5, 0.05]);
    assert!(level.undo());
    assert!(file(&level) == source, "undo leaves every byte as it was");
}
