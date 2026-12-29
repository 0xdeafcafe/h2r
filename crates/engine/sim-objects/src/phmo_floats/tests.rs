//! The physics-model floater: shape volumes and bounds, the tag reader over
//! a synthetic `phmo`, the source's walk from a definition and the step it
//! feeds. The retail numbers are the disc test's
//! (`crates/engine/sim-bridge/tests/phmo_floats_disc.rs`).

use super::*;
use crate::buoyancy::step_in;
use crate::object_floats::{BIPED_DENSITY, FloaterSources, Resolved, Source, resolve};
use crate::vehicle_behaviour::Motion;
use sim_core::water::{Bodies, Sample, WaveSurfaces};
use sim_tags::TagLoc;
use std::f32::consts::PI;
use std::sync::Arc;

const BASE: u32 = 0x1_0000;

/// Memory from `BASE`, a bump allocator and the tag index.
struct Img {
    mem: Vec<u8>,
    tags: Vec<TagLoc>,
}

impl Img {
    fn new() -> Img {
        Img { mem: Vec::new(), tags: Vec::new() }
    }

    fn alloc(&mut self, size: usize) -> u32 {
        while self.mem.len() % 16 != 0 {
            self.mem.push(0);
        }
        let at = BASE + self.mem.len() as u32;
        self.mem.resize(self.mem.len() + size.max(1), 0);
        at
    }

    fn put(&mut self, at: u32, bytes: &[u8]) {
        let o = (at - BASE) as usize;
        self.mem[o..o + bytes.len()].copy_from_slice(bytes);
    }

    fn u32(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }

    fn u16(&mut self, at: u32, v: u16) {
        self.put(at, &v.to_le_bytes());
    }

    fn f32(&mut self, at: u32, v: f32) {
        self.put(at, &v.to_le_bytes());
    }

    fn v3(&mut self, at: u32, v: [f32; 3]) {
        for (k, x) in v.iter().enumerate() {
            self.f32(at + 4 * k as u32, *x);
        }
    }

    /// A block of `count` elements of `stride` bytes whose header is at
    /// `at`; the address of its first element.
    fn block(&mut self, at: u32, count: u32, stride: u32) -> u32 {
        let data = self.alloc((count * stride) as usize);
        self.u32(at, count);
        self.u32(at + 4, data);
        data
    }
}

impl TagBytes for Img {
    fn tag_count(&self) -> u32 {
        self.tags.len() as u32
    }
    fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(self.tags.get(usize::from(index)).copied())
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let end = at.checked_sub(BASE).map(|o| o as usize + buf.len());
        match end {
            Some(end) if end <= self.mem.len() => {
                buf.copy_from_slice(&self.mem[(at - BASE) as usize..end]);
                Ok(())
            }
            _ => Err(Fault::Read { at, len: buf.len() as u32 }),
        }
    }
}

/// A `phmo` root with `mass` and one rigid body per entry of `bodies`:
/// shape reference type and index, mass, centre of mass.
fn root(img: &mut Img, mass: f32, bodies: &[(u16, u16, f32, [f32; 3])]) -> u32 {
    let at = img.alloc(0x110);
    img.f32(at + 4, mass);
    let table = img.block(at + 0x38, bodies.len() as u32, 0x90);
    for (i, (kind, index, m, com)) in bodies.iter().enumerate() {
        let b = table + 0x90 * i as u32;
        img.put(b, &(-1i16).to_le_bytes());
        img.u16(b + 0x38, *kind);
        img.u16(b + 0x3a, *index);
        img.f32(b + 0x3c, *m);
        img.v3(b + 0x40, *com);
    }
    at
}

/// The root's first box: half extents and translation, no turn.
fn one_box(img: &mut Img, root: u32, half: [f32; 3], translation: [f32; 3]) {
    let b = img.block(root + 0x60, 1, 0x90);
    img.v3(b + 0x30, half);
    img.v3(b + 0x50, [1.0, 0.0, 0.0]);
    img.v3(b + 0x60, [0.0, 1.0, 0.0]);
    img.v3(b + 0x70, [0.0, 0.0, 1.0]);
    img.v3(b + 0x80, translation);
}

fn cube_vertices(h: f32) -> [[f32; 3]; 8] {
    std::array::from_fn(|k| [if k & 1 == 0 { -h } else { h }, if k & 2 == 0 { -h } else { h }, if k & 4 == 0 { -h } else { h }])
}

fn cube_planes(h: f32) -> [[f32; 4]; 6] {
    [
        [1.0, 0.0, 0.0, -h],
        [-1.0, 0.0, 0.0, -h],
        [0.0, 1.0, 0.0, -h],
        [0.0, -1.0, 0.0, -h],
        [0.0, 0.0, 1.0, -h],
        [0.0, 0.0, -1.0, -h],
    ]
}

fn near(a: f32, b: f32, tol: f32) {
    assert!((a - b).abs() <= tol, "{a} vs {b}");
}

#[test]
fn the_conversion_makes_water_28317_per_cubic_world_unit() {
    near(WATER_PER_WU3, 28_316.85, 0.5);
}

#[test]
fn shape_volumes_and_bounds() {
    let sphere = Shape::Sphere { centre: [1.0, 2.0, 3.0], radius: 0.5 };
    near(sphere.volume(), 4.0 / 3.0 * PI * 0.125, 1e-5);
    assert_eq!(sphere.bounds(), ([0.5, 1.5, 2.5], [1.5, 2.5, 3.5]));

    let pill = Shape::Pill { bottom: [0.0, 0.0, 0.0], top: [0.0, 0.0, 1.0], radius: 0.25 };
    near(pill.volume(), PI * 0.0625 + 4.0 / 3.0 * PI * 0.015625, 1e-5);
    assert_eq!(pill.bounds(), ([-0.25, -0.25, -0.25], [0.25, 0.25, 1.25]));

    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let b = Shape::Box { half: [0.225; 3], rotation: identity, translation: [0.0, 0.0, 0.225] };
    near(b.volume(), 0.091_125, 1e-6);
    assert_eq!(b.bounds(), ([-0.225, -0.225, 0.0], [0.225, 0.225, 0.45]));

    // Turned 45 degrees about z: the footprint widens to a root two.
    let c = std::f32::consts::FRAC_1_SQRT_2;
    let turned = Shape::Box { half: [1.0; 3], rotation: [[c, -c, 0.0], [c, c, 0.0], [0.0, 0.0, 1.0]], translation: [0.0; 3] };
    let (lo, hi) = turned.bounds();
    near(hi[0], 2.0f32.sqrt(), 1e-5);
    near(lo[1], -(2.0f32.sqrt()), 1e-5);
    near(hi[2], 1.0, 1e-6);
    near(turned.volume(), 8.0, 1e-5);
}

#[test]
fn a_hull_volume_is_the_sum_of_its_faces_wherever_the_origin_is() {
    near(hull_volume(&cube_vertices(0.5), &cube_planes(0.5)), 1.0, 1e-4);
    near(hull_volume(&cube_vertices(1.0), &cube_planes(1.0)), 8.0, 1e-3);
    // The same cube 5 units along x: its planes move with it.
    let vertices: Vec<[f32; 3]> = cube_vertices(0.5).iter().map(|v| [v[0] + 5.0, v[1], v[2]]).collect();
    let mut planes = cube_planes(0.5).to_vec();
    for p in &mut planes {
        p[3] -= p[0] * 5.0;
    }
    near(hull_volume(&vertices, &planes), 1.0, 1e-3);
    // A face given twice counts once.
    let mut twice = cube_planes(0.5).to_vec();
    twice.push(twice[0]);
    near(hull_volume(&cube_vertices(0.5), &twice), 1.0, 1e-4);
    // No planes: the vertices' box.
    near(hull_volume(&cube_vertices(0.5), &[]), 1.0, 1e-5);
}

/// A crate of retail's numbers (`crate_packing`: mass 592.3125, a box of
/// half extents 0.225 standing on the floor) floats at 0.2295 of water's
/// density in its own box.
#[test]
fn a_crate_of_one_box_has_the_density_of_its_mass_over_its_volume() {
    let mut img = Img::new();
    let at = root(&mut img, 592.3125, &[(2, 0, 592.3125, [0.0, 0.0, 0.225])]);
    one_box(&mut img, at, [0.225; 3], [0.0, 0.0, 0.225]);
    let model = read(&img, at).unwrap();
    assert_eq!(model.bodies.len(), 1);
    let f = floater(&model, [0.5, 0.1, 1.0]).unwrap();
    near(f.mass, 592.3125, 1e-3);
    near(f.density, 592.3125 / (0.091_125 * WATER_PER_WU3), 1e-5);
    near(f.density, 0.2295, 2e-4);
    assert_eq!((f.min, f.max), ([-0.225, -0.225, 0.0], [0.225, 0.225, 0.45]));
    assert_eq!(f.center_of_mass, [0.0, 0.0, 0.225]);
    assert!(f.is_valid());
}

#[test]
fn a_mopp_over_a_list_sums_its_children_and_a_polyhedron_reads_its_four_vectors() {
    let mut img = Img::new();
    let at = img.alloc(0x110);
    // Shapes: a unit box and a sphere of 0.5 at x 2, in a list under a
    // mopp; two cubes (hull 0 inline, hull 1 from the shared blocks).
    one_box(&mut img, at, [0.5; 3], [0.0; 3]);
    let spheres = img.block(at + 0x48, 1, 0x80);
    img.v3(spheres + 0x70, [2.0, 0.0, 0.0]);
    img.f32(spheres + 0x2c, 0.5);
    let hulls = img.block(at + 0x70, 2, 0x100);
    let four = img.block(at + 0x78, 2, 0x30);
    let planes = img.block(at + 0x80, 12, 0x10);
    for (n, h) in [(0usize, 0.5f32), (1, 1.0)] {
        let c = hulls + 0x100 * n as u32;
        img.u32(c + 0x54, 2);
        img.u32(c + 0x58, if n == 0 { 2 } else { 5 });
        img.u32(c + 0xf0, 8);
        img.u32(c + 0xf8, 6);
        let vs = cube_vertices(h);
        for g in 0..2usize {
            let group = if n == 0 { c + 0x60 + 0x30 * g as u32 } else { four + 0x30 * g as u32 };
            for lane in 0..4usize {
                let v = vs[g * 4 + lane];
                for a in 0..3usize {
                    img.f32(group + 16 * a as u32 + 4 * lane as u32, v[a]);
                }
            }
        }
        for (k, p) in cube_planes(h).iter().enumerate() {
            let q = planes + 0x10 * (6 * n as u32 + k as u32);
            img.v3(q, [p[0], p[1], p[2]]);
            img.f32(q + 12, p[3]);
        }
    }
    let lists = img.block(at + 0x90, 1, 0x38);
    img.u32(lists + 0x10, 2);
    img.u32(lists + 0x14, 2);
    // Child 0: box 0; child 1: sphere 0.
    img.u16(lists + 0x18, 2);
    img.u16(lists + 0x1a, 0);
    img.u16(lists + 0x20, 0);
    img.u16(lists + 0x22, 0);
    let mopps = img.block(at + 0xa0, 1, 0x14);
    img.u16(mopps + 0xc, 0xe);
    img.u16(mopps + 0xe, 0);
    // Rigid bodies: the mopp (mass 10), hull 0 (mass 1), hull 1 (mass 8).
    let table = img.block(at + 0x38, 3, 0x90);
    for (i, (kind, m)) in [(0xfu16, 10.0f32), (4, 1.0), (4, 8.0)].iter().enumerate() {
        let b = table + 0x90 * i as u32;
        img.put(b, &(-1i16).to_le_bytes());
        img.u16(b + 0x38, *kind);
        img.u16(b + 0x3a, if i == 2 { 1 } else { 0 });
        img.f32(b + 0x3c, *m);
    }
    img.f32(at + 4, 19.0);
    let model = read(&img, at).unwrap();
    assert_eq!(model.mass, 19.0);
    assert_eq!(model.bodies.len(), 3);
    let first: f32 = model.bodies[0].shapes.iter().map(Shape::volume).sum();
    near(first, 1.0 + 4.0 / 3.0 * PI * 0.125, 1e-4);
    near(model.bodies[1].shapes[0].volume(), 1.0, 1e-4);
    near(model.bodies[2].shapes[0].volume(), 8.0, 1e-3);
    let f = floater(&model, [0.0; 3]).unwrap();
    near(f.mass, 19.0, 1e-4);
    // 19 over 10.5 cubic units of water at 28,317 is far under the floor.
    assert_eq!(f.density, MIN_DENSITY);
    // The heaviest body (the mopp's) and every body on its node (all
    // three): the union of the box, the sphere and both cubes.
    assert_eq!((f.min, f.max), ([-1.0, -1.0, -1.0], [2.5, 1.0, 1.0]));
}

#[test]
fn a_shape_that_is_not_there_drops_its_body_and_a_light_body_takes_the_floor() {
    let mut img = Img::new();
    let at = root(&mut img, 5.0, &[(2, 3, 5.0, [0.0; 3])]);
    one_box(&mut img, at, [0.5; 3], [0.0; 3]);
    assert!(read(&img, at).unwrap().bodies.is_empty());
    assert_eq!(floater(&read(&img, at).unwrap(), [0.0; 3]), None);

    let mut img = Img::new();
    let at = root(&mut img, 0.001, &[(2, 0, 0.001, [0.0; 3])]);
    one_box(&mut img, at, [0.5; 3], [0.0; 3]);
    let f = floater(&read(&img, at).unwrap(), [0.0; 3]).unwrap();
    assert_eq!(f.density, MIN_DENSITY);
    // A read outside the image is a fault, not a panic.
    assert!(read(&img, 0x10).is_err());
}

/// An `obje` whose model (`+0x38`) is an `hlmt` whose physics model
/// (`+0x24`) is the `phmo` that `build` writes; the `obje`'s address.
fn definition_image(build: impl FnOnce(&mut Img) -> u32) -> (Img, u32) {
    let mut img = Img::new();
    let phmo = build(&mut img);
    let hlmt = img.alloc(0x104);
    let obje = img.alloc(0xbc);
    img.tags = vec![
        TagLoc { datum: 0xe000_0000, group: *b"vehi", address: obje },
        TagLoc { datum: 0xe001_0001, group: *b"hlmt", address: hlmt },
        TagLoc { datum: 0xe002_0002, group: *b"phmo", address: phmo },
    ];
    img.u32(obje + 0x38, 0xe001_0001);
    img.u32(hlmt + 0x24, 0xe002_0002);
    (img, obje)
}

fn with_definition<T>(img: &Img, obje: u32, f: impl FnOnce(&Definition<'_>) -> T) -> T {
    let word = |at: u32| {
        let mut b = [0u8; 4];
        img.read(obje + at, &mut b).map(|()| u32::from_le_bytes(b)).unwrap_or(0)
    };
    f(&Definition { datum: 0xe000_0000, address: obje, format: sim_tags::formats::TagFormat::Halo2, word: &word, tags: img })
}

fn crate_image() -> (Img, u32) {
    definition_image(|img| {
        let at = root(img, 592.3125, &[(2, 0, 592.3125, [0.0, 0.0, 0.225])]);
        one_box(img, at, [0.225; 3], [0.0, 0.0, 0.225]);
        at
    })
}

#[test]
fn the_source_walks_from_the_definition_to_the_physics_model() {
    let (img, obje) = crate_image();
    let source = Halo2Floats;
    with_definition(&img, obje, |def| {
        assert_eq!(source.model(), crate::movement::MovementModel::Halo2);
        let f = source.floater(ObjectKind::Crate, def).unwrap();
        near(f.density, 0.2295, 2e-4);
        assert_eq!(f.drag, crate::object_floats::CRATE_DRAG);
        // A dropped weapon is weighed the same way, and its bobbing dies out.
        assert!(source.kinds().contains(&ObjectKind::Item));
        let weapon = source.floater(ObjectKind::Item, def).unwrap();
        near(weapon.density, 0.2295, 2e-4);
        assert_eq!(weapon.drag, crate::object_floats::CRATE_DRAG);
        // A biped keeps the biped default whatever its model is.
        let b = source.floater(ObjectKind::Biped, def).unwrap();
        assert_eq!(b.density, BIPED_DENSITY);
        // The base sources resolve it as the definition's own.
        let r = resolve(&FloaterSources::base(), ObjectKind::Crate, def);
        assert_eq!(r.source, Source::Definition);
        near(r.floater.density, 0.2295, 2e-4);
    });
}

#[test]
fn a_definition_with_no_physics_model_takes_the_neutral_default() {
    let (mut img, obje) = definition_image(|img| root(img, 0.0, &[]));
    // No bodies: no mass and no volume.
    with_definition(&img, obje, |def| {
        let f = Halo2Floats.floater(ObjectKind::Vehicle, def).unwrap();
        assert_eq!(f.density, crate::object_floats::VEHICLE_DENSITY);
    });
    // No model reference at all.
    img.u32(obje + 0x38, u32::MAX);
    with_definition(&img, obje, |def| {
        assert_eq!(physics_model_of(def), None);
        let f = Halo2Floats.floater(ObjectKind::Crate, def).unwrap();
        assert_eq!(f.density, crate::object_floats::CRATE_DENSITY);
    });
    // A model reference to a tag of another group.
    img.u32(obje + 0x38, 0xe002_0002);
    with_definition(&img, obje, |def| assert_eq!(physics_model_of(def), None));
}

/// Flat water at z 10.
struct Flat;

impl WaveSurfaces for Flat {
    fn sample(&self, _: [f32; 3], _: u32) -> Option<Sample> {
        Some(Sample { height: 10.0, normal: [0.0, 0.0, 1.0], ..Default::default() })
    }
}

/// In water, a crate wholly under is lifted by `g / density` a second:
/// 4.1712 / 0.2295 for its physics model's, 4.1712 / 0.7 for the neutral
/// crate's.
#[test]
fn a_halo_2_crate_of_its_model_density_is_lifted_by_g_over_density() {
    let (img, obje) = crate_image();
    let bodies = Bodies::default();
    bodies.register(Arc::new(Flat));
    let motion = Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    const G: f32 = 4.1712;
    const DT: f32 = 1.0 / 30.0;
    with_definition(&img, obje, |def| {
        let from_model = resolve(&FloaterSources::base(), ObjectKind::Crate, def);
        let neutral = resolve(&FloaterSources::default(), ObjectKind::Crate, def);
        assert_eq!(neutral.source, Source::Neutral);
        let lift = |r: &Resolved| step_in(&bodies, 1, &r.floater, [0.0, 0.0, 8.0], motion, DT, G).linear[2];
        near(lift(&from_model), G / from_model.floater.density * DT, 1e-4);
        near(lift(&from_model), 0.6058, 2e-3);
        near(lift(&neutral), G / 0.7 * DT, 1e-4);
        assert!(lift(&from_model) > lift(&neutral) * 3.0 - 1e-3, "{} {}", lift(&from_model), lift(&neutral));
    });
}
