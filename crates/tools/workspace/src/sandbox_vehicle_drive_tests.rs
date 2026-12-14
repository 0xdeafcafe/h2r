//! A mix's converted wheeled vehicle under another game's gameplay takes
//! a donor's Halo 2 drive refitted onto its own ground points
//! (`vehicle.drive`, `sandbox_source::vehicle_drive`). On invented tags
//! and an invented drive reader; no game data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Record, Str, Target, Val, decode, default_record, encode_as};
use tags::facets::{DriveKind, DrivePoint, DriveReader, OwnDrive};
use tags::repo::{Body, LooseTag, RawRes, Region, TagFormat, TagKey, TagSource};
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
/// front pair is powered; all four steer.
fn jeep_points() -> Vec<DrivePoint> {
    let p = |name: &str, position: [f32; 3], powered: bool| DrivePoint {
        name: name.into(),
        position,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        radius: 0.4,
        powered,
        steers: true,
    };
    vec![
        p("back left", [-1.0, 0.8, 0.3], false),
        p("back right", [-1.0, -0.8, 0.3], false),
        p("front left", [1.2, 0.8, 0.3], true),
        p("front right", [1.2, -0.8, 0.3], true),
    ]
}

const OWN_MASS: f32 = 1200.0;
const DONOR_MASS: f32 = 3000.0;

/// The invented game's reader: every vehicle of Halo 1's format is the jeep.
struct Jeep;

fn readers() -> Vec<&'static dyn DriveReader> {
    let jeep: &'static dyn DriveReader = &Jeep;
    vec![jeep]
}

impl DriveReader for Jeep {
    fn claims(&self, format: TagFormat) -> bool {
        format == TagFormat::Halo1
    }
    fn read(
        &self,
        _: &LooseTag,
        _: &mut dyn FnMut(&TagKey) -> tags::repo::Result<Option<LooseTag>>,
    ) -> Result<Option<OwnDrive>, String> {
        Ok(Some(OwnDrive { kind: DriveKind::Wheeled, mass: OWN_MASS, points: jeep_points() }))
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
    assert_eq!((step.rung, step.donor.clone(), step.axis.as_str()), (Rung::Role, Some(f.warthog.clone()), "gameplay"));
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

/// A vehicle of Halo 2's format (no reader claims it) is left alone, as is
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
