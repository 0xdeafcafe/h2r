//! Block-out on invented data: no disc. The gauges are read from invented
//! tags; the builds are checked against the brushes themselves (a point is
//! solid where a brush is and no later cut is), the collision's own check,
//! and a second build.

use std::collections::BTreeMap;

use collision_build::query;
use forge_shapes::Shape;
use map::FourCC;
use tags::repo::{Body, LooseTag, Node, RawRes, Region, TagKey, TagSource, Tree};

use crate::build::build;
use crate::doc::{Document, Form};
use crate::gauges::{Gauges, Measured, VehicleMeasure, overlay, verdicts};
use crate::materials::{Resolved, Starter};
use surface_materials::Error as Unnamed;
use crate::solid::{Convex, Placement};
use crate::Error;

// ---- the document ----

fn brush(id: &str, shape: &str, size: [u16; 3], at: [f32; 3], extra: &str) -> String {
    format!(
        "  - {{id: {id}, shape: {shape}, size: [{}, {}, {}], at: [{}, {}, {}]{extra}}}\n",
        size[0], size[1], size[2], at[0], at[1], at[2]
    )
}

/// A floor, a block, two ramps (one turned) and a cut through the block.
fn yard() -> Document {
    let mut y = String::from("map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n");
    y += &brush("floor", "floor_plate", [1000, 1000, 16], [-5.0, -5.0, -0.16], "");
    y += &brush("block", "block", [128, 128, 128], [0.0, 0.0, 0.0], "");
    y += &brush("ramp", "ramp", [512, 256, 128], [2.0, -1.0, 0.0], "");
    y += &brush("ramp2", "ramp", [256, 256, 128], [-4.0, 2.0, 0.0], ", yaw: 90");
    y += &brush("hole", "block", [32, 32, 300], [0.5, 0.5, -0.5], ", form: cut");
    Document::parse(&y).expect("the yard parses")
}

#[test]
fn a_document_round_trips_and_names_what_it_refuses() {
    let d = yard();
    assert_eq!(d.brushes.len(), 5);
    assert_eq!(d.brushes[4].form, Form::Cut);
    let again = Document::parse(&d.to_yaml().unwrap()).unwrap();
    assert_eq!(d, again);
    assert_eq!(d.to_yaml().unwrap(), again.to_yaml().unwrap());

    let bad = |text: &str, why: &str| match Document::parse(text) {
        Err(Error::Document(m)) => assert!(m.contains(why), "{m}"),
        other => panic!("{other:?}"),
    };
    bad("grid: 12\nbrushes: []", "grid");
    bad("brushes:\n  - {id: a, shape: block, size: [3, 64, 64], at: [0, 0, 0]}", "size");
    bad(
        "brushes:\n  - {id: a, shape: block, size: [64, 64, 64], at: [0, 0, 0]}\n  - {id: a, shape: block, size: [64, 64, 64], at: [1, 0, 0]}",
        "two brushes",
    );
    bad(
        "brushes:\n  - {id: a, shape: block, size: [64, 64, 64], at: [0, 0, 0], faces: {roof: dev}}",
        "face role",
    );
    bad("terrain: {heights: terrain.png}\nbrushes: []", "terrain");
    bad("brushes:\n  - {id: a, shape: block, size: [64, 64, 64], at: [0, 0, 0], form: carve}", "carve");
}

// ---- the starter materials ----

#[test]
fn the_shipped_starter_set_has_three_sets_and_no_unpicked_name_resolves() {
    let s = Starter::builtin().expect("the shipped picks parse");
    assert_eq!(s.sets.keys().map(String::as_str).collect::<Vec<_>>(), ["covenant", "forerunner", "human"]);
    assert_eq!(s.set_of("human_trim"), Some("human"));
    assert_eq!(s.resolve("dev").unwrap(), Resolved::Dev);
    assert_eq!(
        s.resolve("shad:levels\\test\\floor").unwrap(),
        Resolved::Base("levels\\test\\floor".into())
    );
    for name in s.picks.keys() {
        match s.resolve(&format!("starter/{name}")) {
            Err(Unnamed::Material(m)) => assert!(m.contains("not picked"), "{m}"),
            Ok(Resolved::Base(_)) => {}
            other => panic!("{name}: {other:?}"),
        }
    }
    assert!(matches!(s.resolve("starter/granite"), Err(Unnamed::Material(_))));
    assert!(matches!(s.resolve("granite"), Err(Unnamed::Material(_))));
}

#[test]
fn every_role_has_fitting_picks_and_a_fit_outside_the_picks_is_refused() {
    let s = Starter::builtin().unwrap();
    for role in crate::doc::ROLES {
        let fit = s.fitting(role);
        assert!(!fit.is_empty(), "{role}");
        for name in &fit {
            assert!(s.resolve(name).is_ok(), "{role}: {name}");
        }
    }
    assert!(!s.fitting("floor").iter().any(|n| n.contains("glass")));
    let bad = crate::materials::SOURCE.to_owned() + "  roof: [human_floor]\n";
    assert!(matches!(Starter::parse(&bad), Err(Unnamed::Material(m)) if m.contains("roof")));
    let bad = crate::materials::SOURCE.replace("trim: [human_trim,", "trim: [granite, human_trim,");
    assert!(matches!(Starter::parse(&bad), Err(Unnamed::Material(m)) if m.contains("granite")));
}

#[test]
fn a_picked_name_resolves_to_its_shader_and_two_names_are_one_material() {
    let mut s = Starter::builtin().unwrap();
    s.picks.insert("human_metal".into(), Some("levels\\a\\metal".into()));
    assert_eq!(
        s.resolve("starter/human_metal").unwrap(),
        Resolved::Base("levels\\a\\metal".into())
    );
    let mut d = yard();
    d.materials.insert("floor".into(), "starter/human_metal".into());
    d.brushes[1].faces.insert("floor".into(), "shad:levels\\a\\metal".into());
    let built = build(&d, &s).expect("builds");
    let n = built.report.materials.iter().filter(|m| *m == "levels\\a\\metal").count();
    assert_eq!(n, 1, "{:?}", built.report.materials);
    assert_eq!(built.report.materials[0], "dev");
    assert_eq!(built.brushed.base_keys().len(), 1);
}

#[test]
fn an_unpicked_starter_material_stops_the_build_naming_it() {
    let mut d = yard();
    d.materials.insert("wall".into(), "starter/forerunner_light".into());
    let mut s = Starter::builtin().unwrap();
    s.picks.insert("forerunner_light".into(), None);
    match build(&d, &s) {
        Err(Error::Material(m)) => assert!(m.contains("starter/forerunner_light"), "{m}"),
        other => panic!("{:?}", other.map(|b| b.report)),
    }
}

// ---- convex solids ----

fn cube(lo: [f32; 3], size: [f32; 3]) -> Convex {
    let def = forge_shapes::PieceDef::dev(Shape::Block, size.map(|s| (s * 100.0) as u16), 0);
    let solid = def.generate().unwrap();
    Convex::from_hull(&solid.hulls[0], 0, &Placement::new(lo, size, 0.0))
}

#[test]
fn a_plane_splits_a_solid_into_parts_that_sum_to_it() {
    let c = cube([0.0; 3], [2.0, 2.0, 2.0]);
    assert!((c.volume() - 8.0).abs() < 1e-9);
    let front = c.clip([1.0, 0.0, 0.0], 0.5, true, 1).unwrap();
    let back = c.clip([1.0, 0.0, 0.0], 0.5, false, 1).unwrap();
    assert!((front.volume() - 6.0).abs() < 1e-9, "{}", front.volume());
    assert!((back.volume() - 2.0).abs() < 1e-9, "{}", back.volume());
    // A plane that misses keeps all or none.
    assert!(c.clip([1.0, 0.0, 0.0], 5.0, true, 1).is_none());
    assert!((c.clip([1.0, 0.0, 0.0], 5.0, false, 1).unwrap().volume() - 8.0).abs() < 1e-9);
}

#[test]
fn a_cut_takes_its_volume_and_leaves_the_rest_closed() {
    let c = cube([0.0; 3], [2.0, 2.0, 2.0]);
    let cutter = cube([0.5, 0.5, -1.0], [1.0, 1.0, 4.0]);
    let pieces = c.subtract(&cutter, 1);
    let sum: f64 = pieces.iter().map(Convex::volume).sum();
    // 2 x 2 x 2 less the 1 x 1 x 2 the cutter takes of it.
    assert!((sum - 6.0).abs() < 1e-6, "{sum}");
    for p in &pieces {
        assert!(p.faces.len() >= 4);
        // The middle of the cutter's volume is in no piece.
        assert!(!p.contains([1.0, 1.0, 1.0], -1e-6));
    }
    // Disjoint: unchanged.
    let far = cube([10.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let kept = c.subtract(&far, 1);
    assert_eq!(kept.len(), 1);
    assert!((kept[0].volume() - 8.0).abs() < 1e-9);
}

// ---- the build ----

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }
}

/// Whether the brushes say `p` is solid: in an adding brush and in no cut
/// after it. `None` within a margin of any surface.
fn truth(d: &Document, p: [f32; 3]) -> Option<bool> {
    let p = p.map(f64::from);
    let hulls = |i: usize| -> Vec<Convex> {
        let b = &d.brushes[i];
        let size = b.size.map(|u| f32::from(u) / 100.0);
        let place = Placement::new(b.at, size, b.yaw);
        b.def().generate().unwrap().hulls.iter().map(|h| Convex::from_hull(h, i, &place)).collect()
    };
    let mut solid = false;
    for i in 0..d.brushes.len() {
        let hs = hulls(i);
        let deep = hs.iter().any(|h| h.contains(p, -0.02));
        let near = hs.iter().any(|h| h.contains(p, 0.02));
        if deep != near {
            return None;
        }
        if d.brushes[i].form == Form::Cut {
            if deep {
                solid = false;
            }
        } else if deep {
            solid = true;
        }
    }
    Some(solid)
}

#[test]
fn the_yard_builds_checks_and_agrees_with_its_brushes() {
    let d = yard();
    let built = build(&d, &Starter::builtin().unwrap()).expect("the yard builds");
    assert!(built.report.problems.is_empty(), "{:?}", built.report.problems);
    assert!(built.report.collision_surfaces > 0 && built.report.triangles > 0);
    assert_eq!(
        (built.report.structure_brushes, built.report.cut_brushes, built.report.piece_brushes),
        (4, 1, 0)
    );
    built.brushed.check().expect("the parts agree");

    let bsp = &built.brushed.collision;
    let mut rng = Rng(7);
    let (mut checked, mut solid) = (0, 0);
    for _ in 0..4000 {
        let p = [rng.range(-6.0, 6.0), rng.range(-6.0, 6.0), rng.range(-0.6, 2.0)];
        let Some(want) = truth(&d, p) else { continue };
        let got = query::locate(bsp, p).is_none();
        assert_eq!(got, want, "{p:?}");
        checked += 1;
        solid += usize::from(want);
    }
    assert!(checked > 2000, "{checked} points away from every surface");
    assert!(solid > 100 && solid < checked, "{solid} of {checked} solid");
    // The hole is open where the cut stands, the block solid beside it.
    assert!(query::locate(bsp, [0.65, 0.65, 0.5]).is_some(), "the cut is open");
    assert!(query::locate(bsp, [0.2, 0.2, 0.5]).is_none(), "the block beside it is solid");
}

#[test]
fn two_builds_are_equal_and_the_cut_changes_the_faces() {
    let d = yard();
    let s = Starter::builtin().unwrap();
    let (a, b) = (build(&d, &s).unwrap(), build(&d, &s).unwrap());
    assert_eq!(a, b);
    let mut no_cut = d.clone();
    no_cut.brushes.pop();
    let c = build(&no_cut, &s).unwrap();
    assert_ne!(a.brushed.mesh.faces.len(), c.brushed.mesh.faces.len());
    assert_ne!(a.brushed.collision, c.brushed.collision);
    assert_eq!(crate::build::key(&d).unwrap(), crate::build::key(&d.clone()).unwrap());
}

#[test]
fn faces_inside_another_brush_are_not_drawn_but_still_collide() {
    let s = Starter::builtin().unwrap();
    // Two blocks side by side: the faces where they meet are buried.
    let mut y = String::from("brushes:\n");
    y += &brush("a", "block", [128, 128, 128], [0.0, 0.0, 0.0], "");
    y += &brush("b", "block", [128, 128, 128], [1.28, 0.0, 0.0], "");
    let built = build(&Document::parse(&y).unwrap(), &s).unwrap();
    assert_eq!(built.report.faces, 12);
    assert_eq!(built.report.buried, 2, "the two meeting faces");
    assert_eq!(built.brushed.mesh.faces.len(), 10);
    // The render faces are all outward and unit.
    for f in &built.brushed.mesh.faces {
        let l = f.normal.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((l - 1.0).abs() < 1e-4);
    }
    // The seam is solid: a point on it is inside one block or the other.
    for x in [1.2, 1.35] {
        assert!(query::locate(&built.brushed.collision, [x, 0.64, 0.64]).is_none(), "{x}");
    }
}

#[test]
fn a_document_of_pieces_alone_builds_nothing() {
    let mut y = String::from("brushes:\n");
    y += &brush("a", "block", [64, 64, 64], [0.0, 0.0, 0.0], ", form: piece");
    match build(&Document::parse(&y).unwrap(), &Starter::builtin().unwrap()) {
        Err(Error::Build(m)) => assert!(m.contains("no structure"), "{m}"),
        other => panic!("{:?}", other.map(|b| b.report)),
    }
    assert_eq!(crate::build::pieces(&Document::parse(&y).unwrap()).len(), 1);
}

// ---- the gauges ----

struct Fake(BTreeMap<TagKey, Vec<u8>>);

impl TagSource for Fake {
    fn keys(&self) -> Vec<TagKey> {
        self.0.keys().cloned().collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.get(key).map(|bytes| LooseTag {
            key: key.clone(),
            body: Body::Tree(Tree {
                region: Region::Metadata,
                format: Default::default(),
                nodes: vec![Node {
                    bytes: bytes.clone(),
                    count: 1,
                    size: bytes.len() as u32,
                    align: 4,
                    fields: Vec::new(),
                }],
                raws: Vec::new(),
                losses: Vec::new(),
            }),
        }))
    }
    fn raw(&mut self, _: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

fn put(bytes: &mut [u8], at: usize, v: f32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// A biped and a Warthog with invented sizes.
fn fake() -> Fake {
    let mut biped = vec![0u8; 0x314];
    for (at, v) in [
        (0x1f8, 0.7),
        (0x268, 0.7),
        (0x26c, 0.5),
        (0x270, 0.1),
        // As the tags have it: the angle in radians, and its cosine.
        (0x29c, 45f32.to_radians()),
        (0x2b8, 45f32.to_radians().cos()),
        (0x2dc, 2.0),
    ] {
        put(&mut biped, at, v);
    }
    let mut hog = vec![0u8; 0x300];
    put(&mut hog, 0x4, 1.5);
    put(&mut hog, 0x2c0, 40f32.to_radians().cos());
    put(&mut hog, 0x2c4, 50f32.to_radians().cos());
    hog[0x2f0] = 4;
    Fake(BTreeMap::from([
        (TagKey::new(FourCC(*b"bipd"), "objects\\biped"), biped),
        (TagKey::new(FourCC(*b"vehi"), "objects\\hog"), hog),
    ]))
}

fn gauges() -> Gauges {
    Gauges::read(&mut fake(), "objects\\biped", &[("warthog", "objects\\hog"), ("ghost", "objects\\ghost")]).unwrap()
}

#[test]
fn the_gauges_are_read_from_the_tags_in_units_and_what_is_not_there_says_so() {
    let g = gauges();
    assert_eq!(g.vehicles.len(), 1, "the ghost is not in the base");
    let rows = g.rows();
    let row = |n: &str| rows.iter().find(|r| r.name == n).unwrap_or_else(|| panic!("{n}"));
    assert_eq!(row("stand").value, Some(70.0));
    assert_eq!(row("crouch").value, Some(50.0));
    assert_eq!(row("width").value, Some(20.0));
    assert!((row("stand").metres.unwrap() - 0.7 * 3.048).abs() < 1e-4);
    assert!((row("slope").value.unwrap() - 45.0).abs() < 1e-3);
    assert!((row("warthog climb").value.unwrap() - 50.0).abs() < 1e-3);
    for n in ["step", "jump up", "jump across", "warthog width", "warthog turn"] {
        assert_eq!(row(n).value, None, "{n}");
        assert!(row(n).needs.is_some(), "{n}");
    }
    assert_eq!(row("warthog bound").value, Some(300.0));

    // A recorded jump gives gravity; the jump gauges follow from the tags.
    let g = g.measured(Measured { gravity: Some(4.0), ..Measured::default() });
    let up = g.jump_up().unwrap();
    assert!((up - 0.7 * 0.7 / 8.0).abs() < 1e-6);
    assert!((g.jump_across().unwrap() - 2.0 * 2.0 * 0.7 / 4.0).abs() < 1e-6);
    assert!(g.rows().iter().find(|r| r.name == "jump up").unwrap().value.is_some());
}

#[test]
fn the_ground_brush_judges_by_the_gauges() {
    let g = gauges();
    let [player, hog] = &g.climbers()[..] else { panic!("the player and the Warthog") };
    let near = |slope: Option<f32>, degrees: f32| (slope.unwrap() - degrees).abs() < 1e-3;
    assert_eq!((player.name.as_str(), player.width, player.step), ("player", 0.2, None));
    assert!(near(player.slope, 45.0));
    assert_eq!((hog.name.as_str(), hog.width), ("warthog", 3.0));
    assert!(near(hog.slope, 50.0), "until it is measured, where its grip ends");
    let g = g.measured(Measured {
        step: Some(0.2),
        climb: BTreeMap::from([("warthog".into(), 32.0)]),
        ..Measured::default()
    });
    assert_eq!(g.climbers()[0].step, Some(0.2));
    assert_eq!(g.climbers()[1].slope, Some(32.0));
}

#[test]
fn a_slope_is_in_radians_and_what_hovers_has_none() {
    let mut src = fake();
    let biped = TagKey::new(FourCC(*b"bipd"), "objects\\biped");
    let hog = TagKey::new(FourCC(*b"vehi"), "objects\\hog");
    put(src.0.get_mut(&biped).unwrap(), 0x2b8, 0.0);
    src.0.get_mut(&hog).unwrap()[0x2f0] = 0;
    let g = Gauges::read(&mut src, "objects\\biped", &[("warthog", "objects\\hog")]).unwrap();
    assert!((g.slope_degrees - 45.0).abs() < 1e-3, "the angle, where there is no cosine");
    assert_eq!(g.climbers()[1].slope, None);
    let rows = g.rows();
    let climb = rows.iter().find(|r| r.name == "warthog climb").unwrap();
    assert!(climb.value.is_none() && climb.needs.is_some());
}

#[test]
fn a_missing_biped_is_an_error_naming_it() {
    match Gauges::read(&mut Fake(BTreeMap::new()), "objects\\biped", &[]) {
        Err(Error::Base(m)) => assert!(m.contains("objects\\biped"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn verdicts_judge_a_brush_against_the_gauges() {
    let g = gauges();
    let v = verdicts(&g, Shape::Ramp, [512, 256, 128]);
    let text: Vec<&str> = v.iter().map(|r| r.row.as_str()).collect();
    assert!(text.iter().any(|t| t.contains("taller than the player")), "{text:?}");
    assert!(text.iter().any(|t| t.contains("Chief yes")), "{text:?}");
    assert!(text.iter().any(|t| t.contains("walk yes")), "{text:?}");
    assert!(text.iter().any(|t| t.contains("gravity is not measured")), "{text:?}");
    assert!(text.iter().any(|t| t.contains("warthog not known")), "{text:?}");
    let narrow = verdicts(&g, Shape::Block, [16, 16, 40]);
    assert!(narrow.iter().any(|r| r.row.contains("Chief no") && r.ok == Some(false)));
    assert!(narrow.iter().any(|r| r.row.contains("cover for a crouch")));

    let g = g.measured(Measured {
        gravity: Some(4.0),
        vehicles: BTreeMap::from([(
            "warthog".into(),
            VehicleMeasure { width: Some(1.8), height: Some(1.5), turn: Some(10.0) },
        )]),
        ..Measured::default()
    });
    let v = verdicts(&g, Shape::Block, [256, 256, 4]);
    assert!(v.iter().any(|r| r.row.starts_with("jump yes")), "{v:?}");
    assert!(v.iter().any(|r| r.row.contains("warthog yes")), "{v:?}");
    let o = overlay(&g, [1.0, 2.0, 0.0]);
    assert_eq!(o.figures.len(), 3, "stand, crouch and the measured Warthog");
    assert_eq!(o.figures[0].size, [0.2, 0.2, 0.7]);
    assert_eq!(o.rings.len(), 1);
}

// ---- the picks, and surfaces that run on across brushes ----

#[test]
fn the_shipped_picks_are_eight_a_set_each_with_a_role_and_no_path_twice() {
    let s = Starter::builtin().unwrap();
    let mut paths = std::collections::BTreeSet::new();
    for (set, members) in &s.sets {
        assert_eq!(members.len(), 8, "{set}");
        assert!(s.maps.contains_key(set), "{set} names the map it was picked from");
        for m in members {
            let path = s.picks[m].as_deref().unwrap_or_else(|| panic!("{m} is picked"));
            assert!(paths.insert(path.to_owned()), "{path} twice");
            assert!(path.starts_with("scenarios\\shaders\\"), "{m}: {path}");
            assert!(!s.roles[m].is_empty(), "{m}");
            assert_eq!(s.map_of_path(path), s.maps.get(set).map(String::as_str));
        }
    }
    assert_eq!(s.label("human_floor"), "Human floor");
    assert_eq!(s.label("forerunner_tech"), "Forerunner tech");
}

#[test]
fn texture_coordinates_are_the_world_position_so_touching_brushes_have_no_seam() {
    // Two blocks side by side, the second a step higher: their walls and
    // floors meet along an edge.
    let mut y = String::from("brushes:\n");
    y += &brush("a", "block", [128, 128, 128], [0.0, 0.0, 0.0], "");
    y += &brush("b", "block", [128, 128, 192], [1.28, 0.0, 0.0], "");
    let built = build(&Document::parse(&y).unwrap(), &Starter::builtin().unwrap()).unwrap();
    let tile = 2.56f32;
    let mut on_the_join: Vec<([f32; 3], [f32; 2])> = Vec::new();
    for f in &built.brushed.mesh.faces {
        for (p, uv) in f.points.iter().zip(&f.uvs) {
            let n = f.normal.map(f32::abs);
            let want = if n[2] >= n[0] && n[2] >= n[1] {
                [p[0] / tile, -p[1] / tile]
            } else if n[0] >= n[1] {
                [p[1] / tile, -p[2] / tile]
            } else {
                [p[0] / tile, -p[2] / tile]
            };
            assert!((uv[0] - want[0]).abs() < 1e-5 && (uv[1] - want[1]).abs() < 1e-5, "{p:?} {uv:?} {want:?}");
            if f.normal[2] > 0.9 && (p[0] - 1.28).abs() < 1e-4 && p[1].abs() < 1e-4 {
                on_the_join.push((*p, *uv));
            }
        }
    }
    // The tops look the same way and share the corner at the join (one at
    // z 1.28, the other at z 1.92): the same x and y read the same texel.
    assert!(on_the_join.len() >= 2, "a corner of each top on the join: {on_the_join:?}");
    assert!(on_the_join.windows(2).all(|w| w[0].1 == w[1].1), "{on_the_join:?}");
}

#[test]
fn a_material_with_a_wider_repeat_tiles_wider_and_never_stretches() {
    let s = Starter::builtin().unwrap();
    // Every shipped repeat is in range, and names a pick.
    for (name, units) in &s.repeats {
        assert!(s.picks.contains_key(name), "{name}");
        assert!((crate::materials::REPEAT..=crate::materials::MAX_REPEAT).contains(units), "{name}: {units}");
        assert_eq!(s.repeat(&format!("starter/{name}")), *units);
    }
    // The Forerunner plate is a large panel: it spans more than the tile.
    assert!(s.repeat("starter/forerunner_floor") > crate::materials::REPEAT);
    assert_eq!(s.repeat("dev"), crate::materials::REPEAT);
    assert_eq!(s.repeat("starter/forerunner_light"), crate::materials::REPEAT, "a strip keeps the tile");

    let mut y = String::from("materials: {floor: starter/forerunner_floor}\nbrushes:\n");
    y += &brush("a", "block", [256, 256, 128], [0.0, 0.0, 0.0], "");
    let built = build(&Document::parse(&y).unwrap(), &s).unwrap();
    let tile = s.repeat("starter/forerunner_floor") as f32;
    let mut tops = 0;
    for f in &built.brushed.mesh.faces {
        if f.normal[2] > 0.9 {
            tops += 1;
            for (p, uv) in f.points.iter().zip(&f.uvs) {
                assert!((uv[0] - p[0] / tile).abs() < 1e-5 && (uv[1] + p[1] / tile).abs() < 1e-5, "{p:?} {uv:?}");
            }
        }
        // Stretch: a texel's world size on the face over its size on the
        // projection plane is at most the dominant-axis bound, sqrt 3.
        let n = f.normal.map(f32::abs);
        let dominant = n[0].max(n[1]).max(n[2]);
        assert!(1.0 / dominant <= 3f32.sqrt() + 1e-4, "{:?}", f.normal);
    }
    assert!(tops > 0, "the block's top is drawn");

    let bad = crate::materials::SOURCE.replace("forerunner_floor: 5.12", "forerunner_floor: 0.5");
    assert!(matches!(Starter::parse(&bad), Err(Unnamed::Material(m)) if m.contains("repeats.forerunner_floor")));
    let bad = crate::materials::SOURCE.to_owned() + "  granite: 4.0\n";
    assert!(matches!(Starter::parse(&bad), Err(Unnamed::Material(m)) if m.contains("granite")));
}

#[test]
fn every_drawn_face_names_its_brush_and_role_and_a_cut_cap_is_the_cutters() {
    let d = yard();
    let built = build(&d, &Starter::builtin().unwrap()).expect("the yard builds");
    assert_eq!(built.owners.len(), built.brushed.mesh.faces.len());
    let hole = d.brushes.iter().position(|b| b.id == "hole").unwrap();
    for (f, o) in built.brushed.mesh.faces.iter().zip(&built.owners) {
        assert_eq!(o.role, crate::doc::role_name(f.normal), "{}", d.brushes[o.brush].id);
        assert_ne!(d.brushes[o.brush].form, Form::Piece);
    }
    // The hole's sides inside the block are faces the cut made: the cutter's.
    let caps = built.owners.iter().filter(|o| o.brush == hole).count();
    assert!(caps >= 4, "a cut's caps take the cutter's brush: {caps}");
}

#[test]
fn a_water_brush_is_a_flat_surface_with_no_collision_and_its_own_look() {
    let s = Starter::builtin().unwrap();
    let mut y = String::from("brushes:\n");
    y += &brush("floor", "floor_plate", [1000, 1000, 16], [-5.0, -5.0, -0.16], "");
    y += &brush("pond", "block", [256, 128, 8], [0.0, 0.0, 0.5], ", form: water");
    let d = Document::parse(&y).unwrap();
    assert_eq!(d.brushes[1].form, Form::Water);
    assert_eq!(Document::parse(&d.to_yaml().unwrap()).unwrap(), d);
    let dry = {
        let mut d = d.clone();
        d.brushes.pop();
        build(&d, &s).unwrap()
    };
    let wet = build(&d, &s).unwrap();
    assert_eq!(wet.report.water_brushes, 1);
    // Two faces more (up and down), none in the collision.
    assert_eq!(wet.brushed.mesh.faces.len(), dry.brushed.mesh.faces.len() + 2);
    assert_eq!(wet.brushed.collision, dry.brushed.collision);
    let pond = 1;
    let mine: Vec<_> = wet.owners.iter().enumerate().filter(|(_, o)| o.brush == pond).collect();
    assert_eq!(mine.len(), 2);
    for (i, o) in mine {
        assert_eq!(o.role, crate::doc::WATER_ROLE);
        // The surface is the brush's top.
        let f = &wet.brushed.mesh.faces[i];
        assert!(f.points.iter().all(|p| (p[2] - 0.58).abs() < 1e-5), "{:?}", f.points);
    }
    // Its look is named by the `water` key of the brush or the document.
    let mut look = d.clone();
    look.brushes[1].faces.insert("water".into(), "shad:scenarios\\shaders\\lake".into());
    let lit = build(&look, &s).unwrap();
    assert!(lit.report.materials.iter().any(|m| m.ends_with("lake")), "{:?}", lit.report.materials);
    // A document of water alone has nothing to stand on: refused.
    let only = Document::parse(&brush("pond", "block", [256, 128, 8], [0.0, 0.0, 0.5], ", form: water").replace("  - ", "brushes:\n  - ")).unwrap();
    assert!(build(&only, &s).is_err());
}

// ---- the mood ----

const MOOD: &str = "mood:\n  sun: {azimuth: 120, elevation: 35, color: [1.0, 0.8, 0.6], intensity: 1.2}\n  fill: {color: [0.5, 0.6, 1.0], intensity: 0.4}\n  sky: stage\n";

#[test]
fn a_mood_round_trips_through_blockout_yaml_and_none_leaves_the_text_as_it_was() {
    let plain = yard();
    let text = plain.to_yaml().unwrap();
    assert!(!text.contains("mood"), "no mood writes no mood: {text}");
    let d = Document::parse(&format!("{text}{MOOD}")).expect("a mood parses");
    let m = d.mood.as_ref().expect("the mood");
    assert_eq!(m.sun.unwrap().azimuth, 120.0);
    assert_eq!(m.fill.unwrap().color, [0.5, 0.6, 1.0]);
    assert_eq!(m.sky.as_deref(), Some("stage"));
    let again = Document::parse(&d.to_yaml().unwrap()).unwrap();
    assert_eq!(again, d);
    assert_eq!(again.to_yaml().unwrap(), d.to_yaml().unwrap(), "the same mood is the same text");
    // A base's sky by key reads back as its path.
    let base_sky = Document::parse(&format!("{text}mood: {{sky: \"sky:scenarios\\\\skies\\\\multi\\\\coag\"}}\n")).unwrap();
    assert_eq!(base_sky.mood.as_ref().unwrap().sky_path(), Some("scenarios\\skies\\multi\\coag"));
    // The brushes' build does not read the mood.
    let starter = Starter::builtin().unwrap();
    assert_eq!(build(&d, &starter).unwrap().report, build(&plain, &starter).unwrap().report);
}

#[test]
fn a_mood_lights_over_the_template_and_no_mood_is_the_template_exactly() {
    use content_kit::stage::Lights;
    let template = Lights::default();
    assert_eq!(crate::mood::lights(template, None), template, "no mood: the template's lights");
    assert_eq!(crate::mood::lights(template, Some(&crate::Mood::default())), template, "an empty mood too");
    let d = Document::parse(&format!("{}{MOOD}", yard().to_yaml().unwrap())).unwrap();
    let l = crate::mood::lights(template, d.mood.as_ref());
    assert_eq!((l.sun.azimuth, l.sun.elevation, l.sun.color, l.sun.power), (120.0, 35.0, [1.0, 0.8, 0.6], 1.2));
    for (got, want) in l.fill.iter().zip([0.2, 0.24, 0.4]) {
        assert!((got - want).abs() < 1e-6, "{:?}", l.fill);
    }
    assert_eq!((l.flat, l.dark), (template.flat, template.dark), "flat and dark stay the template's");
    // The template's lights as a mood give the template's lights back.
    let back = crate::Mood {
        sun: Some(crate::mood::Sun::of(&template)),
        fill: Some(crate::mood::Fill::of(&template)),
        sky: None,
    };
    let l = crate::mood::lights(template, Some(&back));
    assert_eq!(l.sun, template.sun);
    for c in 0..3 {
        assert!((l.fill[c] - template.fill[c]).abs() < 1e-6, "{:?}", l.fill);
    }
}

#[test]
fn a_mood_out_of_range_is_refused_by_field() {
    let text = yard().to_yaml().unwrap();
    let refused = |mood: &str, field: &str| match Document::parse(&format!("{text}mood: {mood}\n")) {
        Err(Error::Document(m)) => assert!(m.contains(field), "{mood}: {m}"),
        other => panic!("{mood}: {other:?}"),
    };
    let sun = |az: &str, el: &str, c: &str, i: &str| {
        format!("{{sun: {{azimuth: {az}, elevation: {el}, color: {c}, intensity: {i}}}}}")
    };
    refused(&sun("400", "40", "[1, 1, 1]", "1"), "mood.sun.azimuth");
    refused(&sun("90", "0", "[1, 1, 1]", "1"), "mood.sun.elevation");
    refused(&sun("90", "95", "[1, 1, 1]", "1"), "mood.sun.elevation");
    refused(&sun("90", ".nan", "[1, 1, 1]", "1"), "mood.sun.elevation");
    refused(&sun("90", "40", "[1.5, 1, 1]", "1"), "mood.sun.color");
    refused(&sun("90", "40", "[-0.1, 1, 1]", "1"), "mood.sun.color");
    refused(&sun("90", "40", "[0, 0, 0]", "1"), "mood.sun.color");
    refused(&sun("90", "40", "[1, 1, 1]", "0"), "mood.sun.intensity");
    refused(&sun("90", "40", "[1, 1, 1]", "9"), "mood.sun.intensity");
    refused("{fill: {color: [0.5, 0.5, 1], intensity: -1}}", "mood.fill.intensity");
    refused("{fill: {color: [0.5, 2, 1], intensity: 0.3}}", "mood.fill.color");
    refused("{sky: coagulation}", "mood.sky");
    refused("{sky: \"sky:a/b\"}", "mood.sky");
    // An unknown or missing field is named by the parser.
    refused("{sun: {direction: [0, 0, 1]}}", "direction");
    refused("{fill: {color: [0.5, 0.5, 1]}}", "intensity");
    refused("{fog: {density: 1}}", "fog");
    // In range, it stands.
    assert!(Document::parse(&format!("{text}mood: {}\n", sun("-90", "90", "[1, 1, 1]", "4"))).is_ok());
}
