//! A mix's converted wheeled vehicle under another game's gameplay takes
//! a donor's Halo 2 drive refitted onto its own ground points, and a Halo
//! 2-form one under a converted game's gameplay gets that game's record
//! made from its own friction points (`vehicle.drive`,
//! `sandbox_source::vehicle_drive`). On invented tags and an invented
//! drive reader and maker; no game data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Record, Str, Target, Val, decode, default_record, encode_as};
use tags::facets::{DriveKind, DriveMaker, DrivePoint, DriveReader, Drives, OwnDrive, ReadTag};
use tags::repo::{Body, LooseTag, Node, RawRes, Region, TagFormat, TagKey, TagSource, Tree};
use vfs::level_map::Mix;

use crate::edit::def_of;
use crate::facets::{Rung, explain};
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_source::SandboxSource;

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

#[derive(Default)]
struct Mem(Vec<LooseTag>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, _: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

/// The jeep's own points, as Halo 1 lists a jeep's: back pair first. The
/// front pair is powered; all four steer. Last, a body point, neither
/// powered nor steering: the hull's, which gets no friction point.
fn jeep_points() -> Vec<DrivePoint> {
    let p = |name: &str, position: [f32; 3], powered: bool| DrivePoint {
        name: name.into(),
        position,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        radius: 0.4,
        powered,
        steers: true,
        lifts: false,
    };
    vec![
        p("back left", [-1.0, 0.8, 0.3], false),
        p("back right", [-1.0, -0.8, 0.3], false),
        p("front left", [1.2, 0.8, 0.3], true),
        p("front right", [1.2, -0.8, 0.3], true),
        DrivePoint { steers: false, ..p("hull", [0.0, 0.0, 0.6], false) },
    ]
}

const OWN_MASS: f32 = 1200.0;
const DONOR_MASS: f32 = 3000.0;

/// The invented game's reader (model `halo1`): a vehicle of Halo 1's
/// format is the jeep (one with `ghost` in its path a hover vehicle); any
/// other carries no own drive, as a vehicle with no entry.
struct Jeep;

/// The invented game's maker (model `halo1`): a `drvr` tag at the
/// vehicle's path holding the own points' places and mass, and the vehicle
/// marked with [`MADE_MARK`] at `+0xa4`; a donor not of Halo 1's format is
/// an error.
struct Maker;

const MADE_MARK: u32 = 0x5245_5644;

fn readers() -> Drives {
    let jeep: &'static dyn DriveReader = &Jeep;
    Drives { readers: vec![jeep], makers: Vec::new() }
}

fn both() -> Drives {
    let maker: &'static dyn DriveMaker = &Maker;
    Drives { makers: vec![maker], ..readers() }
}

impl DriveReader for Jeep {
    fn model(&self) -> &'static str {
        "halo1"
    }
    fn read(&self, vehicle: &LooseTag, _: &mut ReadTag<'_>) -> Result<Option<OwnDrive>, String> {
        if vehicle.tree().map(|t| t.format) != Some(TagFormat::Halo1) {
            return Ok(None);
        }
        let kind = if vehicle.key.path.contains("ghost") { DriveKind::Hover } else { DriveKind::Wheeled };
        Ok(Some(OwnDrive { kind, mass: OWN_MASS, points: jeep_points(), root_node: String::new(), suspension: Vec::new(), wheel_circumference: 0.0, bodies: false }))
    }
}

impl DriveMaker for Maker {
    fn model(&self) -> &'static str {
        "halo1"
    }
    fn make(
        &self,
        vehicle: &mut LooseTag,
        own: &OwnDrive,
        donor: &LooseTag,
        _: &mut ReadTag<'_>,
    ) -> Result<Vec<LooseTag>, String> {
        if donor.tree().map(|t| t.format) != Some(TagFormat::Halo1) {
            return Err(format!("donor {} is not Halo 1's", donor.key));
        }
        let mut bytes = own.mass.to_le_bytes().to_vec();
        for p in &own.points {
            for x in p.position.into_iter().chain([p.radius, if p.powered { 1.0 } else { 0.0 }]) {
                bytes.extend(x.to_le_bytes());
            }
        }
        let Body::Tree(t) = &mut vehicle.body else { return Err("an alias".into()) };
        t.nodes[0].bytes[0xa4..0xa8].copy_from_slice(&MADE_MARK.to_le_bytes());
        let count = bytes.len() as u32;
        let node = Node { bytes, count, size: 1, align: 4, fields: Vec::new() };
        let tree = Tree { nodes: vec![node], ..Default::default() };
        Ok(vec![LooseTag { key: k(b"drvr", &vehicle.key.path), body: Body::Tree(tree) }])
    }
}

fn reference(key: &TagKey) -> Val {
    Val::Ref { group: key.group.as_u32(), target: Target::Key(key.clone()) }
}

fn tag(group: &[u8; 4], key: &TagKey, format: TagFormat, edit: impl FnOnce(&mut Record)) -> LooseTag {
    let def = def_of(FourCC(*group)).unwrap();
    let mut rec = default_record(def);
    edit(&mut rec);
    encode_as(def, key.clone(), &rec, Region::Metadata, format).unwrap()
}

/// A model (`hlmt`) naming `mode` and `phmo`, and those two: a physics
/// model of one body of `mass`.
fn model(path: &str, mass: f32) -> Vec<LooseTag> {
    let (hlmt, mode, phmo) = (k(b"hlmt", path), k(b"mode", path), k(b"phmo", path));
    let body_def = def_of(FourCC(*b"phmo")).unwrap().child("rigid_bodies").unwrap();
    vec![
        tag(b"hlmt", &hlmt, TagFormat::Halo2, |r| {
            r.set("render_model", reference(&mode)).unwrap();
            r.set("physics_model", reference(&phmo)).unwrap();
        }),
        tag(b"mode", &mode, TagFormat::Halo2, |_| {}),
        tag(b"phmo", &phmo, TagFormat::Halo2, |r| {
            r.set("mass", Val::Float(mass)).unwrap();
            let mut body = default_record(body_def);
            body.set("mass", Val::Float(mass)).unwrap();
            body.set("inertia_tensor_x", Val::floats(&[2.0, 0.0, 0.0])).unwrap();
            r.set("rigid_bodies", Val::Block(vec![body])).unwrap();
        }),
    ]
}

/// The donor point flags: retail's front pair `0x26`, back pair `0x32`.
const DONOR_FLAGS: [u32; 4] = [0x26, 0x26, 0x32, 0x32];

/// Halo 2's warthog: a drive, two gears and four friction points, each
/// with its own braking slide friction (10 to 13) to tell them apart.
fn donor(key: &TagKey, hlmt: &TagKey) -> LooseTag {
    let def = def_of(FourCC(*b"vehi")).unwrap();
    let gear_def = def.child("gears").unwrap();
    let point_def = def.child("friction_points").unwrap();
    tag(b"vehi", key, TagFormat::Halo2, |r| {
        r.set("unit.obje.model", reference(hlmt)).unwrap();
        r.set("vehicle_type", Val::Enum(1)).unwrap();
        r.set("control", Val::Enum(0)).unwrap();
        r.set("engine_moment", Val::Float(1000.0)).unwrap();
        r.set("ground_friction", Val::Float(0.25)).unwrap();
        let gears = (0..2)
            .map(|i| {
                let mut g = default_record(gear_def);
                g.set("drive_at_peak", Val::Float(50.0)).unwrap();
                g.set("speed_ratio", Val::Float(0.5 + i as f32)).unwrap();
                g
            })
            .collect();
        r.set("gears", Val::Block(gears)).unwrap();
        let points = DONOR_FLAGS
            .iter()
            .enumerate()
            .map(|(i, flags)| {
                let mut p = default_record(point_def);
                p.set("marker_name", Val::String(Str::Text(format!("tire {i}")))).unwrap();
                p.set("flags", Val::Flags(*flags)).unwrap();
                p.set("fraction_of_total_mass", Val::Float(0.25)).unwrap();
                p.set("radius", Val::Float(0.5)).unwrap();
                p.set("damaged_contact_radius", Val::Float(0.25)).unwrap();
                p.set("braking_slide_friction", Val::Float(10.0 + i as f32)).unwrap();
                p
            })
            .collect();
        r.set("friction_points", Val::Block(points)).unwrap();
    })
}

struct Fixture {
    tags: Vec<LooseTag>,
    jeep: TagKey,
    warthog: TagKey,
    scnr: TagKey,
    matg: TagKey,
}

/// The tags: the jeep in Halo 1's format (`b\jeep`, its model's physics
/// mass 1), Halo 2's warthog (`v\warthog`, mass [`DONOR_MASS`]) and their
/// models, and each sandbox's player unit.
fn fixture() -> Fixture {
    let jeep = k(b"vehi", r"b\jeep");
    let warthog = k(b"vehi", r"v\warthog");
    let (jeep_model, warthog_model) = (k(b"hlmt", r"b\jeep"), k(b"hlmt", r"v\warthog"));
    let mut tags = vec![
        tag(b"vehi", &jeep, TagFormat::Halo1, |r| r.set("unit.obje.model", reference(&jeep_model)).unwrap()),
        donor(&warthog, &warthog_model),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"b\unit"), body: Body::Tree(Default::default()) },
    ];
    tags.extend(model(r"b\jeep", 1.0));
    tags.extend(model(r"v\warthog", DONOR_MASS));
    Fixture { tags, jeep, warthog, scnr: k(b"scnr", r"levels\test\test"), matg: k(b"matg", r"globals\globals") }
}

/// A sandbox of `movement` gameplay and the rows `rows`: `aa` is Halo 2's
/// shape (no prefix, Halo 2's gameplay, the warthog), `bb` a converted
/// game's (prefix `b\`, Halo 1's gameplay, the jeep).
fn sandbox(id: &str, prefix: &str, movement: &str, rows: &str) -> Sandbox {
    let text = format!(
        "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: halo2\nmovement: {movement}\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n{rows}"
    );
    Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
}

/// `aa`'s gameplay with `bb`'s vehicles.
fn mix() -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: "aa".into(),
        weapons: "aa".into(),
        vehicles: "bb".into(),
        bipeds: "aa".into(),
        characters: "aa".into(),
        gameplay: "aa".into(),
        physics: "aa".into(),
        campaign: "aa".into(),
    }
}

const AA: &str = "roles:\n  vehicle.warthog: { group: vehi, path: 'v\\warthog' }\n";
const BB: &str = "roles:\n  vehicle.warthog: { group: vehi, path: 'b\\jeep' }\n";

fn source(f: &Fixture, aa: &str, bb: &str) -> tags::repo::Result<SandboxSource<Mem>> {
    let held: BTreeSet<TagKey> = f.tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![sandbox("aa", "", "halo2", aa), sandbox("bb", r"b\", "halo1", bb)];
    let mut r = resolve(set, &held).unwrap();
    let m = mix();
    r.add_mix(&m).unwrap();
    SandboxSource::new_with_drives(Mem(f.tags.clone()), r, &m.id(), f.scnr.clone(), f.matg.clone(), readers())
}

fn rec(tag: &LooseTag) -> Record {
    decode(def_of(tag.key.group).unwrap(), tag).unwrap()
}

fn f32_at(r: &Record, path: &str) -> f32 {
    match r.at(path) {
        Some(Val::Float(f)) => *f,
        other => panic!("{path}: {other:?}"),
    }
}

fn block(r: &Record, path: &str) -> Vec<Record> {
    match r.at(path) {
        Some(Val::Block(b)) => b.clone(),
        other => panic!("{path}: {other:?}"),
    }
}

/// The jeep gets four friction points at its own places, left and right
/// alternating front to back, each with its own radius, powered and
/// steering flags and the donor's matching point's tuning; the donor's
/// drive scaled by own mass over the donor's; markers on node 0 of its own
/// render model; its physics model the jeep's own mass.
#[test]
fn a_halo_1_jeep_takes_the_donors_drive_on_its_own_points() {
    let f = fixture();
    let mut src = source(&f, AA, BB).unwrap();
    let out = rec(&src.read(&f.jeep).unwrap().unwrap());
    let by = OWN_MASS / DONOR_MASS;
    assert_eq!(f32_at(&out, "engine_moment"), 1000.0 * by);
    assert_eq!(f32_at(&out, "ground_friction"), 0.25);
    let gears = block(&out, "gears");
    assert_eq!(gears.len(), 2);
    assert_eq!(f32_at(&gears[0], "drive_at_peak"), 50.0 * by);
    assert_eq!(f32_at(&gears[1], "speed_ratio"), 1.5, "a ratio is not a strength");

    let points = block(&out, "friction_points");
    assert_eq!(points.len(), 4);
    let names: Vec<Option<Val>> = points.iter().map(|p| p.at("marker_name").cloned()).collect();
    let want: Vec<Option<Val>> = (0..4).map(|i| Some(Val::String(Str::Text(format!("drive_point_{i}"))))).collect();
    assert_eq!(names, want);
    // Front left, front right, back left, back right: the donor's front
    // pair's tuning (10, 11) on the front, its back pair's (12, 13) behind.
    let braking: Vec<f32> = points.iter().map(|p| f32_at(p, "braking_slide_friction")).collect();
    assert_eq!(braking, [10.0, 11.0, 12.0, 13.0]);
    let flags: Vec<Option<Val>> = points.iter().map(|p| p.at("flags").cloned()).collect();
    // Front: powered (2) and front turning (4). Back: rear turning (8) and
    // the donor's hand brake bit (0x10); the region bits (1, 0x20) cleared.
    let want_flags = [0x6, 0x6, 0x18, 0x18].map(|f| Some(Val::Flags(f)));
    assert_eq!(flags, want_flags);
    for p in &points {
        assert_eq!(f32_at(p, "radius"), 0.4);
        assert_eq!(f32_at(p, "damaged_contact_radius"), 0.2);
        assert_eq!(f32_at(p, "fraction_of_total_mass"), 0.25);
    }

    // The markers: on node 0, at the own points in the written order.
    let mode = rec(&src.read(&k(b"mode", r"b\jeep")).unwrap().unwrap());
    let groups = block(&mode, "marker_groups");
    let place = |i: usize| -> Vec<Option<Val>> {
        let g = groups
            .iter()
            .find(|g| g.at("name") == Some(&Val::String(Str::Text(format!("drive_point_{i}")))))
            .unwrap_or_else(|| panic!("no marker drive_point_{i}: {groups:?}"));
        let markers = block(g, "markers");
        let m = &markers[0];
        vec![m.at("node").cloned(), m.at("translation").cloned(), m.at("rotation").cloned()]
    };
    let at = |p: [f32; 3]| vec![Some(Val::Int(0)), Some(Val::floats(&p)), Some(Val::floats(&[0.0, 0.0, 0.0, 1.0]))];
    assert_eq!(place(0), at([1.2, 0.8, 0.3]));
    assert_eq!(place(1), at([1.2, -0.8, 0.3]));
    assert_eq!(place(2), at([-1.0, 0.8, 0.3]));
    assert_eq!(place(3), at([-1.0, -0.8, 0.3]));

    // The wheel phantom: a sphere per friction point in the written order,
    // the box around them, bit 0 set; no powered seat (the donor's none).
    let phantom = block(&out, "phantom_shapes");
    assert_eq!(phantom.len(), 1);
    let ph = &phantom[0];
    assert_eq!(ph.at("multisphere_count"), Some(&Val::Int(1)));
    assert_eq!(ph.at("number_of_spheres"), Some(&Val::Int(4)));
    for (i, p) in [[1.2, 0.8, 0.3], [1.2, -0.8, 0.3], [-1.0, 0.8, 0.3], [-1.0, -0.8, 0.3]].iter().enumerate() {
        assert_eq!(ph.at(&format!("sphere_{i}")), Some(&Val::floats(p)), "sphere {i}");
        assert_eq!(f32_at(ph, &format!("w_sphere_{i}")), 0.4);
    }
    assert_eq!((f32_at(ph, "x0"), f32_at(ph, "x1")), (-1.4, 1.6));
    assert_eq!((f32_at(ph, "y0"), f32_at(ph, "y1")), (-1.2, 1.2));
    assert_eq!(ph.at("flags"), Some(&Val::Flags(1)));
    assert!(block(&out, "unit.powered_seats").is_empty());

    // The physics model: the converter's body, the jeep's mass.
    let phmo = rec(&src.read(&k(b"phmo", r"b\jeep")).unwrap().unwrap());
    assert_eq!(f32_at(&phmo, "mass"), OWN_MASS);
    let bodies = block(&phmo, "rigid_bodies");
    let body = &bodies[0];
    assert_eq!(f32_at(body, "mass"), OWN_MASS);
    assert_eq!(body.at("inertia_tensor_x"), Some(&Val::floats(&[2.0 * OWN_MASS, 0.0, 0.0])));

    // The fill is listed once, by role, from the warthog.
    let fills: Vec<_> = src.applied().fills.iter().filter(|s| s.facet == "vehicle.drive").collect();
    assert_eq!(fills.len(), 1);
    assert_eq!((fills[0].object.clone(), fills[0].rung, fills[0].donor.clone()), (f.jeep.clone(), Rung::Role, Some(f.warthog.clone())));
}

/// `h2 sandbox explain` lists the step: role, object and donor, on the
/// gameplay axis.
#[test]
fn explain_lists_the_drive_fill() {
    let f = fixture();
    let held: BTreeSet<TagKey> = f.tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![sandbox("aa", "", "halo2", AA), sandbox("bb", r"b\", "halo1", BB)];
    let mut r = resolve(set, &held).unwrap();
    let m = mix();
    r.add_mix(&m).unwrap();
    let rep = explain(&r, &m.id(), true).unwrap();
    let step = rep.steps.iter().find(|s| s.facet == "vehicle.drive").expect("a vehicle.drive step");
    assert_eq!((step.rung, step.donor.clone(), step.axis.as_str()), (Rung::Role, Some(f.warthog.clone()), "physics"));
    let text = rep.to_string();
    assert!(text.contains("vehicle.drive"), "{text}");
    assert!(text.contains(r"b\jeep.vehi <- v\warthog.vehi"), "{text}");
}

/// A wheeled vehicle the gameplay sandbox has no role, alias or type donor
/// for fails the build, naming it; `donors.vehicle.type1` gives it one.
#[test]
fn a_jeep_with_no_donor_is_an_error_and_the_type_donor_gives_one() {
    let f = fixture();
    let no_role = "roles:\n  vehicle.gauss: { group: vehi, path: 'v\\warthog' }\n";
    let err = source(&f, no_role, BB).err().expect("no donor");
    let text = err.to_string();
    for want in [r"b\jeep", "vehicle.drive", "no donor", "donors.vehicle.type1"] {
        assert!(text.contains(want), "{want}: {text}");
    }
    let typed = format!("donors:\n  vehicle.type1: vehicle.gauss\n{no_role}");
    let mut src = source(&f, &typed, BB).unwrap();
    src.read(&f.jeep).unwrap();
    let fill = src.applied().fills.iter().find(|s| s.facet == "vehicle.drive").expect("a fill");
    assert_eq!((fill.rung, fill.donor.clone()), (Rung::Donor, Some(f.warthog.clone())));
}

/// A vehicle its own model's reader finds no own drive for (one of Halo
/// 2's format, as a converted vehicle with no entry) is left alone, as is
/// its model; so is the jeep under its own gameplay.
#[test]
fn a_halo_2_format_vehicle_and_a_vehicle_at_home_are_left_alone() {
    let mut f = fixture();
    let jeep = f.jeep.clone();
    let stored = f.tags.iter().find(|t| t.key == jeep).unwrap().clone();
    if let Some(t) = f.tags.iter_mut().find(|t| t.key == jeep)
        && let Body::Tree(tree) = &mut t.body
    {
        tree.format = TagFormat::Halo2;
    }
    let mut src = source(&f, AA, BB).unwrap();
    let out = src.read(&jeep).unwrap().unwrap();
    assert!(!matches!(rec(&out).at("friction_points"), Some(Val::Block(b)) if !b.is_empty()));
    assert!(src.applied().fills.iter().all(|s| s.facet != "vehicle.drive"));
    let phmo = rec(&src.read(&k(b"phmo", r"b\jeep")).unwrap().unwrap());
    assert_eq!(f32_at(&phmo, "mass"), 1.0);

    // Halo 1's format under bb alone: the drive is at home.
    let f = fixture();
    let held: BTreeSet<TagKey> = f.tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![sandbox("aa", "", "halo2", AA), sandbox("bb", r"b\", "halo1", BB)];
    let r = resolve(set, &held).unwrap();
    let mut src = SandboxSource::new_with_drives(Mem(f.tags.clone()), r, "bb", f.scnr.clone(), f.matg.clone(), readers())
        .unwrap();
    assert_eq!(src.read(&jeep).unwrap().unwrap(), stored);
    assert!(src.applied().fills.is_empty());
}

/// Halo 2's buggy (`v\buggy`, type 1): four friction points, the front pair
/// powered, each at a marker on node 0 of its render model (node 0 half a
/// unit up), and its physics model's mass 900.
fn buggy() -> (TagKey, Vec<LooseTag>) {
    let key = k(b"vehi", r"v\buggy");
    let hlmt = k(b"hlmt", r"v\buggy");
    let marks = [("fl", [0.75, 0.5, -0.25], true), ("fr", [0.75, -0.5, -0.25], true), ("bl", [-1.0, 0.5, -0.25], false), ("br", [-1.0, -0.5, -0.25], false)];
    let def = def_of(FourCC(*b"vehi")).unwrap();
    let point_def = def.child("friction_points").unwrap();
    let vehi = tag(b"vehi", &key, TagFormat::Halo2, |r| {
        r.set("unit.obje.model", reference(&hlmt)).unwrap();
        r.set("vehicle_type", Val::Enum(1)).unwrap();
        let points = marks
            .iter()
            .map(|(name, _, powered)| {
                let mut p = default_record(point_def);
                p.set("marker_name", Val::String(Str::Text((*name).into()))).unwrap();
                p.set("flags", Val::Flags(if *powered { 0x6 } else { 0x8 })).unwrap();
                p.set("radius", Val::Float(0.375)).unwrap();
                p
            })
            .collect();
        r.set("friction_points", Val::Block(points)).unwrap();
    });
    let mut tags = model(r"v\buggy", 900.0);
    let mode_def = def_of(FourCC(*b"mode")).unwrap();
    let (node_def, group_def) = (mode_def.child("nodes").unwrap(), mode_def.child("marker_groups").unwrap());
    let marker_def = group_def.child("markers").unwrap();
    let mode = tag(b"mode", &k(b"mode", r"v\buggy"), TagFormat::Halo2, |r| {
        let mut node = default_record(node_def);
        node.set("name", Val::String(Str::Text("frame".into()))).unwrap();
        node.set("parent_index", Val::Int(-1)).unwrap();
        node.set("translation", Val::floats(&[0.0, 0.0, 0.5])).unwrap();
        r.set("nodes", Val::Block(vec![node])).unwrap();
        let groups = marks
            .iter()
            .map(|(name, at, _)| {
                let mut m = default_record(marker_def);
                m.set("node", Val::Int(0)).unwrap();
                m.set("translation", Val::floats(at)).unwrap();
                let mut g = default_record(group_def);
                g.set("name", Val::String(Str::Text((*name).into()))).unwrap();
                g.set("markers", Val::Block(vec![m])).unwrap();
                g
            })
            .collect();
        r.set("marker_groups", Val::Block(groups)).unwrap();
    });
    tags.retain(|t| t.key.group != FourCC(*b"mode"));
    tags.push(mode);
    tags.push(vehi);
    (key, tags)
}

/// `bb`'s gameplay with `aa`'s vehicles: the buggy under Halo 1's.
fn gameplay_bb() -> Mix {
    Mix { vehicles: "aa".into(), gameplay: "bb".into(), physics: "bb".into(), ..mix() }
}

const AA_BUGGY: &str = "roles:\n  vehicle.mongoose: { group: vehi, path: 'v\\buggy' }\n";

/// The fixture with the buggy and a Halo 1 ghost (`b\ghost`, hover).
fn buggy_source(bb: &str, drives: Drives) -> (Fixture, TagKey, tags::repo::Result<SandboxSource<Mem>>) {
    let mut f = fixture();
    let (buggy, tags) = buggy();
    f.tags.extend(tags);
    f.tags.push(tag(b"vehi", &k(b"vehi", r"b\ghost"), TagFormat::Halo1, |_| {}));
    let held: BTreeSet<TagKey> = f.tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![sandbox("aa", "", "halo2", AA_BUGGY), sandbox("bb", r"b\", "halo1", bb)];
    let mut r = resolve(set, &held).unwrap();
    let m = gameplay_bb();
    r.add_mix(&m).unwrap();
    let src = SandboxSource::new_with_drives(Mem(f.tags.clone()), r, &m.id(), f.scnr.clone(), f.matg.clone(), drives);
    (f, buggy, src)
}

fn floats_of(tag: &LooseTag) -> Vec<f32> {
    tag.tree().unwrap().nodes[0].bytes.chunks_exact(4).map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect()
}

/// Under Halo 1's gameplay the buggy gets the maker's record: its own
/// mass, and its friction points at their markers through node 0, their
/// radius and powered bit; it is marked as naming it, and the fill is
/// listed by role from the jeep.
#[test]
fn a_halo_2_buggy_under_halo_1s_gameplay_gets_a_record_of_its_own_points() {
    let bb = "roles:\n  vehicle.mongoose: { group: vehi, path: 'b\\jeep' }\n";
    let (f, buggy, src) = buggy_source(bb, both());
    let mut src = src.unwrap();
    let record = k(b"drvr", r"v\buggy");
    assert!(src.keys().contains(&record));
    let made = src.read(&record).unwrap().expect("the made record");
    let want = [
        900.0, 0.75, 0.5, 0.25, 0.375, 1.0, 0.75, -0.5, 0.25, 0.375, 1.0, -1.0, 0.5, 0.25, 0.375, 0.0, -1.0, -0.5, 0.25,
        0.375, 0.0,
    ];
    assert_eq!(floats_of(&made), want);
    let out = src.read(&buggy).unwrap().unwrap();
    let mark = &out.tree().unwrap().nodes[0].bytes[0xa4..0xa8];
    assert_eq!(u32::from_le_bytes(mark.try_into().unwrap()), MADE_MARK);
    let fills: Vec<_> = src.applied().fills.iter().filter(|s| s.facet == "vehicle.drive").collect();
    assert_eq!(fills.len(), 1);
    assert_eq!((fills[0].rung, fills[0].donor.clone()), (Rung::Role, Some(f.jeep.clone())));
    // The Halo 1 jeep under its own gameplay is left alone (at home).
    assert!(src.applied().fills.iter().all(|s| s.object != f.jeep));
}

/// An alias of another type (the Mongoose's to a hover Ghost) is skipped
/// for the type donor (`donors.vehicle.type1`); with none, the build fails
/// naming the buggy.
#[test]
fn an_alias_of_another_type_is_skipped_for_the_type_donor() {
    let ghost = "aliases:\n  vehicle.mongoose: vehicle.ghost\nroles:\n  vehicle.ghost: { group: vehi, path: 'b\\ghost' }\n  vehicle.warthog: { group: vehi, path: 'b\\jeep' }\n";
    let (_, _, src) = buggy_source(ghost, both());
    let text = src.err().expect("no wheeled donor").to_string();
    for want in [r"v\buggy", "vehicle.drive", "no donor", "donors.vehicle.type1"] {
        assert!(text.contains(want), "{want}: {text}");
    }
    let typed = format!("donors:\n  vehicle.type1: vehicle.warthog\n{ghost}");
    let (f, buggy, src) = buggy_source(&typed, both());
    let mut src = src.unwrap();
    src.read(&buggy).unwrap();
    let fill = src.applied().fills.iter().find(|s| s.facet == "vehicle.drive").expect("a fill");
    assert_eq!((fill.rung, fill.donor.clone()), (Rung::Donor, Some(f.jeep.clone())));
}

/// A vehicle whose own model has no reader and whose gameplay has no maker
/// fails the build, naming what is missing, both ways.
#[test]
fn a_vehicle_with_no_reader_or_maker_registered_is_an_error() {
    let f = fixture();
    let held: BTreeSet<TagKey> = f.tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![sandbox("aa", "", "halo2", AA), sandbox("bb", r"b\", "halo1", BB)];
    let mut r = resolve(set, &held).unwrap();
    let m = mix();
    r.add_mix(&m).unwrap();
    let err = SandboxSource::new_with_drives(Mem(f.tags.clone()), r, &m.id(), f.scnr.clone(), f.matg.clone(), Drives::default())
        .err()
        .expect("no reader");
    let text = err.to_string();
    for want in [r"b\jeep", "no drive reader", "\"halo1\""] {
        assert!(text.contains(want), "{want}: {text}");
    }
    let bb = "roles:\n  vehicle.mongoose: { group: vehi, path: 'b\\jeep' }\n";
    let (_, _, src) = buggy_source(bb, readers());
    let text = src.err().expect("no maker").to_string();
    for want in [r"v\buggy", "\"halo2\"", "drive maker", "\"halo1\""] {
        assert!(text.contains(want), "{want}: {text}");
    }
}

/// The table's reader (model `halo1`): a Halo 1-format vehicle's type by
/// the end of its path, the jeep's points (lifting for a hover or flying
/// one).
struct Table;

const TABLE_KINDS: [(&str, DriveKind); 5] = [
    ("tank", DriveKind::Tread),
    ("jeep", DriveKind::Wheeled),
    ("scout", DriveKind::Hover),
    ("fighter", DriveKind::Flying),
    ("turret", DriveKind::Turret),
];

impl DriveReader for Table {
    fn model(&self) -> &'static str {
        "halo1"
    }
    fn read(&self, vehicle: &LooseTag, _: &mut ReadTag<'_>) -> Result<Option<OwnDrive>, String> {
        if vehicle.tree().map(|t| t.format) != Some(TagFormat::Halo1) {
            return Ok(None);
        }
        let kind = TABLE_KINDS
            .iter()
            .find(|(word, _)| vehicle.key.path.ends_with(word))
            .map(|(_, kind)| *kind)
            .ok_or_else(|| format!("{}: not a table vehicle", vehicle.key))?;
        let lifts = matches!(kind, DriveKind::Hover | DriveKind::Flying);
        let points = jeep_points().into_iter().map(|p| DrivePoint { lifts, ..p }).collect();
        Ok(Some(OwnDrive { kind, mass: OWN_MASS, points, root_node: String::new(), suspension: Vec::new(), wheel_circumference: 0.0, bodies: false }))
    }
}

fn table_drives() -> Drives {
    let reader: &'static dyn DriveReader = &Table;
    let maker: &'static dyn DriveMaker = &Maker;
    Drives { readers: vec![reader], makers: vec![maker] }
}

/// A Halo 2-form vehicle of type `kind` in `format`: four friction points
/// (the front pair powered) when `friction`, three anti-gravity points when
/// `lift`, one powered seat, each at a marker on node 0 of its render model, and its model
/// (physics mass 900, one body).
fn h2_vehicle(path: &str, format: TagFormat, kind: u32, friction: bool, lift: bool) -> Vec<LooseTag> {
    let key = k(b"vehi", path);
    let hlmt = k(b"hlmt", path);
    let def = def_of(FourCC(*b"vehi")).unwrap();
    let (friction_def, lift_def) = (def.child("friction_points").unwrap(), def.child("anti_gravity_points").unwrap());
    let wheels: Vec<(String, [f32; 3])> = if friction {
        [[1.0, 0.5, 0.0], [1.0, -0.5, 0.0], [-1.0, 0.5, 0.0], [-1.0, -0.5, 0.0]].iter().enumerate().map(|(i, p)| (format!("f{i}"), *p)).collect()
    } else {
        Vec::new()
    };
    let pads: Vec<(String, [f32; 3])> = if lift {
        [[1.0, 0.0, 0.0], [-1.0, 0.5, 0.0], [-1.0, -0.5, 0.0]].iter().enumerate().map(|(i, p)| (format!("l{i}"), *p)).collect()
    } else {
        Vec::new()
    };
    let vehi = tag(b"vehi", &key, format, |r| {
        r.set("unit.obje.model", reference(&hlmt)).unwrap();
        r.set("vehicle_type", Val::Enum(kind)).unwrap();
        let points = wheels
            .iter()
            .map(|(name, p)| {
                let mut f = default_record(friction_def);
                f.set("marker_name", Val::String(Str::Text(name.clone()))).unwrap();
                f.set("flags", Val::Flags(if p[0] > 0.0 { 0x6 } else { 0x8 })).unwrap();
                f.set("radius", Val::Float(0.4)).unwrap();
                f
            })
            .collect();
        r.set("friction_points", Val::Block(points)).unwrap();
        let lifts = pads
            .iter()
            .map(|(name, _)| {
                let mut a = default_record(lift_def);
                a.set("marker_name", Val::String(Str::Text(name.clone()))).unwrap();
                a.set("antigrav_strength", Val::Float(1.5)).unwrap();
                a.set("radius", Val::Float(0.5)).unwrap();
                a
            })
            .collect();
        r.set("anti_gravity_points", Val::Block(lifts)).unwrap();
        // One powered seat, as every retail vehicle has: a hover vehicle's
        // and a flier's thrust scale by it.
        let seat = default_record(def.child("unit.powered_seats").unwrap());
        r.set("unit.powered_seats", Val::Block(vec![seat])).unwrap();
    });
    let mode_def = def_of(FourCC(*b"mode")).unwrap();
    let (node_def, group_def) = (mode_def.child("nodes").unwrap(), mode_def.child("marker_groups").unwrap());
    let marker_def = group_def.child("markers").unwrap();
    let mode = tag(b"mode", &k(b"mode", path), format, |r| {
        let mut node = default_record(node_def);
        node.set("name", Val::String(Str::Text("frame".into()))).unwrap();
        node.set("parent_index", Val::Int(-1)).unwrap();
        r.set("nodes", Val::Block(vec![node])).unwrap();
        let groups = wheels
            .iter()
            .chain(&pads)
            .map(|(name, at)| {
                let mut m = default_record(marker_def);
                m.set("node", Val::Int(0)).unwrap();
                m.set("translation", Val::floats(at)).unwrap();
                let mut g = default_record(group_def);
                g.set("name", Val::String(Str::Text(name.clone()))).unwrap();
                g.set("markers", Val::Block(vec![m])).unwrap();
                g
            })
            .collect();
        r.set("marker_groups", Val::Block(groups)).unwrap();
    });
    let mut tags = model(path, 900.0);
    tags.retain(|t| t.key.group != FourCC(*b"mode"));
    tags.push(mode);
    tags.push(vehi);
    tags
}

/// One game of the table: its sandbox id, prefix, movement word, vehicles
/// (role, path, type word, friction points, anti-gravity points), its
/// aliases and its homes.
struct TableGame {
    id: &'static str,
    prefix: &'static str,
    movement: &'static str,
    vehicles: Vec<(&'static str, String, u32, bool, bool)>,
    aliases: &'static str,
    homes: &'static str,
}

const TABLE_DONORS: &str = "donors:\n  vehicle.type0: vehicle.scorpion\n  vehicle.type1: vehicle.warthog\n  vehicle.type4: vehicle.ghost\n  vehicle.type5: vehicle.banshee\n  vehicle.type3: none\n";

/// Halo 1 (converted, `b\`), Halo 2 (no prefix) and Halo 3 (`h\`), each
/// with its multiplayer vehicle types: Halo 2's boat and Halo 3's Hornet
/// (a plane) have no counterpart anywhere.
fn games() -> Vec<TableGame> {
    let h1 = |word: &str| format!(r"b\{word}");
    let both = "homes:\n  vehicle.drive: [halo2, halo3]\n";
    let shared = |p: &dyn Fn(&str) -> String| {
        vec![
            ("vehicle.scorpion", p("scorpion"), 0, true, false),
            ("vehicle.warthog", p("warthog"), 1, true, false),
            ("vehicle.ghost", p("ghost"), 4, false, true),
            ("vehicle.banshee", p("banshee"), 5, false, false),
            ("vehicle.turret.shade", p("turret"), 6, false, false),
        ]
    };
    let mut h2 = shared(&|w| format!(r"v\{w}"));
    h2.push(("vehicle.boat", r"v\boat".into(), 2, true, false));
    let mut h3 = shared(&|w| format!(r"h\{w}"));
    h3.push(("vehicle.hornet", r"h\hornet".into(), 3, false, true));
    vec![
        TableGame {
            id: "h1",
            prefix: r"b\",
            movement: "halo1",
            vehicles: vec![
                ("vehicle.scorpion", h1("tank"), 0, false, false),
                ("vehicle.warthog", h1("jeep"), 1, false, false),
                ("vehicle.ghost", h1("scout"), 4, false, false),
                ("vehicle.banshee", h1("fighter"), 5, false, false),
                ("vehicle.turret.shade", h1("turret"), 6, false, false),
            ],
            aliases: "aliases:\n  vehicle.hornet: vehicle.banshee\n",
            homes: "",
        },
        TableGame { id: "h2", prefix: "", movement: "halo2", vehicles: h2, aliases: "", homes: both },
        TableGame { id: "h3", prefix: r"h\", movement: "halo3", vehicles: h3, aliases: "", homes: both },
    ]
}

impl TableGame {
    /// Its sandbox: whole as the gameplay's, or with only the vehicle role
    /// `only` (no donors or aliases, which name its other roles).
    fn sandbox(&self, only: Option<&str>) -> Sandbox {
        let mut rows = match only {
            None => format!("{TABLE_DONORS}{}{}roles:\n", self.aliases, self.homes),
            Some(_) => format!("{}roles:\n", self.homes),
        };
        for (role, path, ..) in self.vehicles.iter().filter(|v| only.is_none_or(|r| r == v.0)) {
            rows.push_str(&format!("  {role}: {{ group: vehi, path: '{path}' }}\n"));
        }
        sandbox(self.id, self.prefix, self.movement, &rows)
    }

    fn tags(&self) -> Vec<LooseTag> {
        let mut out = vec![LooseTag { key: k(b"bipd", &format!("{}unit", self.prefix)), body: Body::Tree(Default::default()) }];
        for (_, path, kind, friction, lift) in &self.vehicles {
            if self.movement == "halo1" {
                out.push(tag(b"vehi", &k(b"vehi", path), TagFormat::Halo1, |r| {
                    r.set("unit.obje.model", reference(&k(b"hlmt", path))).unwrap()
                }));
                out.extend(model(path, 1.0));
            } else {
                let format = if self.movement == "halo3" { TagFormat::Halo3 } else { TagFormat::Halo2 };
                out.extend(h2_vehicle(path, format, *kind, *friction, *lift));
            }
        }
        out
    }
}

/// Every multiplayer vehicle type of Halo 1, 2 and 3 under each other
/// game's gameplay ends refit, made, at home, left by a named claim (a
/// turret; a plane, whose type Halo 1's sandbox names no donor for) or as
/// a build error naming it and the missing donor row: none is skipped
/// silently.
#[test]
fn every_vehicle_type_of_every_game_ends_filled_claimed_or_named() {
    let games = games();
    let tags: Vec<LooseTag> = games.iter().flat_map(TableGame::tags).collect();
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let (scnr, matg) = (k(b"scnr", r"levels\test\test"), k(b"matg", r"globals\globals"));
    let mut seen = 0;
    for own in &games {
        for gameplay in games.iter().filter(|g| g.id != own.id) {
            for (role, path, kind, ..) in &own.vehicles {
                let vehicle = k(b"vehi", path);
                let want = match (own.movement, gameplay.movement, *kind) {
                    (o, g, _) if o != "halo1" && g != "halo1" => "home",
                    (_, _, 6) => "a turret",
                    ("halo1", _, _) => "refit",
                    (_, "halo1", 2) => "donors.vehicle.type2",
                    (_, "halo1", 3) => "no donor of its type",
                    (_, "halo1", _) => "made",
                    _ => unreachable!(),
                };
                let set = vec![gameplay.sandbox(None), own.sandbox(Some(*role))];
                let mut r = resolve(set, &held).unwrap();
                let m = Mix {
                    hud: own.id.into(),
                    weapons: own.id.into(),
                    vehicles: own.id.into(),
                    bipeds: own.id.into(),
                    characters: own.id.into(),
                    gameplay: gameplay.id.into(),
                    physics: gameplay.id.into(),
                    campaign: own.id.into(),
                    ..mix()
                };
                r.add_mix(&m).unwrap();
                let case = format!("{path} ({role}, type {kind}) under {}", gameplay.id);
                let got = match SandboxSource::new_with_drives(Mem(tags.clone()), r, &m.id(), scnr.clone(), matg.clone(), table_drives()) {
                    Err(e) => {
                        let text = e.to_string();
                        assert!(text.contains(path.as_str()), "{case}: the error names another vehicle: {text}");
                        text
                    }
                    Ok(src) => {
                        let step = src
                            .steps()
                            .iter()
                            .find(|s| s.facet == "vehicle.drive" && s.object == vehicle)
                            .unwrap_or_else(|| panic!("{case}: no vehicle.drive step"))
                            .clone();
                        match src.drive_outcome(&vehicle) {
                            Some(outcome) => outcome,
                            None if step.rung == Rung::Own => "home".into(),
                            None => panic!("{case}: skipped silently ({:?})", step.rung),
                        }
                    }
                };
                assert!(got.contains(want), "{case}: want {want}, got {got}");
                seen += 1;
            }
        }
    }
    // Halo 1's five vehicles under two gameplays, Halo 2's and Halo 3's six.
    assert_eq!(seen, 5 * 2 + 6 * 2 + 6 * 2);
}

/// A converted vehicle at `halo1\<name>` and its models, and Halo 2's
/// vehicles `v\warthog` and `v\cart`, as a tag tree has them.
fn taken(name: &str) -> (TagKey, Vec<LooseTag>, Vec<LooseTag>) {
    let path = format!("halo1\\{name}");
    let key = k(b"vehi", &path);
    let hlmt = k(b"hlmt", &path);
    let mut own = vec![tag(b"vehi", &key, TagFormat::Halo1, |r| r.set("unit.obje.model", reference(&hlmt)).unwrap())];
    own.extend(model(&path, 1.0));
    let mut halo2 = Vec::new();
    for path in [r"v\warthog", r"v\cart"] {
        halo2.push(donor(&k(b"vehi", path), &k(b"hlmt", path)));
        halo2.extend(model(path, DONOR_MASS));
    }
    (key, own, halo2)
}

/// The two games' sandboxes a take is fitted by: the jeep has the cart's
/// role, nothing else has one, and the warthog is Halo 2's for the type.
fn take_sandboxes() -> [Sandbox; 2] {
    let halo2 = "roles:\n  vehicle.warthog: { group: vehi, path: 'v\\warthog' }\n  vehicle.cart: { group: vehi, path: 'v\\cart' }\n\
                 donors:\n  vehicle.type1: vehicle.warthog\n";
    let halo1 = "roles:\n  vehicle.cart: { group: vehi, path: 'halo1\\jeep' }\n";
    [sandbox("halo2", "", "halo2", halo2), sandbox("halo1", r"halo1\", "halo1", halo1)]
}

/// A taken vehicle comes on the drive of the Halo 2 vehicle of its role,
/// else of its type, at its own mass and points, and the donor is not
/// brought: nothing in the take's file says so or can say otherwise.
#[test]
fn a_taken_vehicle_is_fitted_to_the_matchs_physics_by_its_role_then_its_type() {
    use crate::sandbox_source::refit::Refit;
    for (name, donor) in [("jeep", r"v\cart"), ("buggy", r"v\warthog")] {
        let (vehicle, own, halo2) = taken(name);
        let keys: BTreeSet<TagKey> = own.iter().map(|t| t.key.clone()).collect();
        let mut refit = Refit::new(Mem(own), Mem(halo2), &take_sandboxes(), readers()).unwrap();
        assert_eq!(refit.keys().into_iter().collect::<BTreeSet<_>>(), keys);
        assert!(refit.read(&k(b"vehi", donor)).unwrap().is_none(), "the donor stays Halo 2's");
        assert_eq!(refit.outcome(&vehicle).unwrap(), format!("refit from {}", k(b"vehi", donor)));
        let out = rec(&refit.read(&vehicle).unwrap().unwrap());
        assert_eq!(f32_at(&out, "engine_moment"), 1000.0 * OWN_MASS / DONOR_MASS);
        assert_eq!(block(&out, "friction_points").len(), 4);
        let phmo = rec(&refit.read(&k(b"phmo", &format!("halo1\\{name}"))).unwrap().unwrap());
        assert_eq!(f32_at(&phmo, "mass"), OWN_MASS);
    }
}

/// A taken vehicle Halo 2 has none of the type of is refused by name, never
/// brought on its own game's physics; a Halo 2 vehicle is left as it is.
#[test]
fn a_taken_vehicle_that_cannot_run_the_matchs_physics_is_refused() {
    use crate::sandbox_source::refit::Refit;
    let (ghost, own, halo2) = taken("ghost");
    let why = Refit::new(Mem(own), Mem(halo2.clone()), &take_sandboxes(), readers()).err().expect("it is refused").to_string();
    assert!(why.contains(&ghost.to_string()) && why.contains("no vehicle of its type"), "{why}");
    let mut own = Refit::new(Mem(halo2.clone()), Mem(halo2.clone()), &take_sandboxes(), readers()).unwrap();
    let warthog = k(b"vehi", r"v\warthog");
    assert_eq!(own.outcome(&warthog), None);
    let before = halo2.iter().find(|t| t.key == warthog).unwrap();
    assert_eq!(own.read(&warthog).unwrap().as_ref(), Some(before));
}

/// Check the declared inventory, not just the units a particular level
/// spawns. Read the actual import on each run. Include alternate tags and
/// campaign player shapes that are not multiplayer roles.
#[test]
#[ignore = "requires H2_DATA with all three games imported"]
fn every_shipped_unit_has_halo1_movement_after_a_rules_override() {
    use crate::sandbox::{checkout_dirs, read_dirs, resolve_in};
    use h1_sim::drive_facets::{Halo1Drive, Halo1Maker};
    use sim_objects::movement::{route, Data, Kind, MovementModel::Halo1, Route};
    use tags::repo::TagRepo;

    crate::register_games();
    let data = std::env::var_os("H2_DATA").expect("set H2_DATA to the imported disc store's parent");
    let store = content::store::tags_root(std::path::Path::new(&data));
    let recipes = read_dirs(&checkout_dirs(&std::env::current_dir().unwrap()).unwrap()).unwrap();
    let resolved = resolve_in(recipes.clone(), &store).unwrap();
    let mut steps = sim_objects::steps::MovementSteps::default();
    h1_sim::seam::register_in(&mut steps);
    let mut failures = Vec::new();
    let mut keys = BTreeSet::new();
    for game in ["halo1", "halo2", "halo3"] {
        let recipe = recipes.iter().find(|r| r.id == game).unwrap();
        for (row, key) in recipe.named() {
            if key.group == FourCC(*b"vehi") || (row.starts_with("player.") && key.group == FourCC(*b"bipd")) {
                keys.insert(key);
            }
        }
        for subject in crate::facets::subjects(recipe, true) {
            if subject.kind == "vehicle" { keys.insert(subject.object); }
        }
    }
    let repo = TagRepo::open(&store).unwrap();
    for key in repo.scan().unwrap() {
        let name = key.path.to_ascii_lowercase();
        if key.group == FourCC(*b"vehi") || (key.group == FourCC(*b"bipd")
            && ["masterchief", "arbiter", "elite", "brute"].iter().any(|word| name.contains(word))) {
            keys.insert(key);
        }
    }
    for (game, stem) in [("halo1", "halo1/bloodgulch"), ("halo2", "coagulation"), ("halo3", "halo3/guardian")] {
        let level = crate::level_sandbox::level_ref(&store, stem).unwrap();
        let drives = Drives { readers: vec![&Halo1Drive], makers: vec![&Halo1Maker] };
        let mut source = SandboxSource::new_with_drives(TagRepo::open(&store).unwrap(), resolved.clone(),
            game, level.scenario, level.globals, drives).unwrap();
        for key in &keys {
            let mut check = || -> Result<String, String> {
                let tag = source.read(key).map_err(|e| e.to_string())?.ok_or("missing from import")?;
                let format = tag.tree().ok_or("unresolved alias")?.format;
                let biped = key.group == FourCC(*b"bipd");
                if !biped {
                    let rec = decode(def_of(key.group).unwrap(), &tag).map_err(|e| e.to_string())?;
                    if matches!(rec.at("vehicle_type"), Some(Val::Enum(6) | Val::Int(6))) {
                        return Ok("turret (no drive)".into());
                    }
                }
                if !Halo1Maker.ready(&tag, &mut |k| source.read(k))? {
                    return Err("missing or unusable movement record".into());
                }
                let (_, record) = Halo1Maker.binding(&tag).ok_or("no marker")?;
                let record = source.read(&record).map_err(|e| e.to_string())?.ok_or("missing record")?;
                let mut host = routing::Host::new(&tag, &record);
                let (kind, data) = if biped {
                    let claim = steps.claim(Halo1, Kind::Biped, format);
                    let globals = h1_sim::lookup::player_record(&host, routing::UNIT);
                    (Kind::Biped, Data { claim, globals, native: false })
                } else {
                    let (driver, data) = steps.vehicle_claim(Halo1, routing::UNIT, &mut host);
                    if driver != Halo1 { return Err(format!("claimed by {driver}")); }
                    (Kind::Vehicle, data)
                };
                if route(Halo1, kind, data) != Route::Registered(Halo1) {
                    return Err("would fall back".into());
                }
                Ok(source.drive_outcome(key).unwrap_or_else(|| format!("{kind:?} movement record")))
            };
            match check() {
                Ok(driver) => eprintln!("{game} -> halo1  {key}  {driver}"),
                Err(why) => failures.push(format!("{game} -> halo1  {key}  {why}")),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[path = "sandbox_drive_route.rs"]
mod routing;
#[path = "sandbox_compiled_drive_tests.rs"]
mod compiled;
#[path = "sandbox_one_physics_tests.rs"]
mod one_physics;
