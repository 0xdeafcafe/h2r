//! The evaluator on synthetic memory: every curve kind, every transition
//! and periodic shape, each export flag, the base level's names, and the
//! paths `bab40` takes. No game data: the names, tables and constants are
//! made up, and the curve kernel reading guest memory directly is the
//! reference for the Rust-owned copy.

use super::*;
use std::collections::HashMap;

#[derive(Default)]
struct Ram(HashMap<u32, u8>);

impl Ram {
    fn set8(&mut self, at: u32, v: u8) {
        self.0.insert(at, v);
    }
    fn set16(&mut self, at: u32, v: u16) {
        for i in 0..2 {
            self.set8(at + i, (v >> (8 * i)) as u8);
        }
    }
    fn set32(&mut self, at: u32, v: u32) {
        for i in 0..4 {
            self.set8(at + i, (v >> (8 * i)) as u8);
        }
    }
    fn setf(&mut self, at: u32, v: f32) {
        self.set32(at, v.to_bits());
    }
    fn zero(&mut self, at: u32, len: u32) {
        for i in 0..len {
            self.set8(at + i, 0);
        }
    }
}

impl Memory for Ram {
    fn u32(&self, at: u32) -> Option<u32> {
        let mut v = 0;
        for i in 0..4 {
            v |= u32::from(*self.0.get(&at.wrapping_add(i))?) << (8 * i);
        }
        Some(v)
    }
    fn u16(&self, at: u32) -> Option<u16> {
        Some(u16::from(self.u8(at)?) | u16::from(self.u8(at.wrapping_add(1))?) << 8)
    }
    fn u8(&self, at: u32) -> Option<u8> {
        self.0.get(&at).copied()
    }
}

// The synthetic map.
const OBJECTS_PTR: u32 = 0x100;
const TAGS_PTR: u32 = 0x104;
const WORLD_PTR: u32 = 0x108;
const GAME_PTR: u32 = 0x10c;
const TIME_PTR: u32 = 0x110;
const TYPES: u32 = 0x200;
const POOL: u32 = 0x1000;
const HEADERS: u32 = 0x2000;
const TAG_ENTRIES: u32 = 0x5000;
const WORLD: u32 = 0x9000;
const GAME: u32 = 0x9100;
const CLOCK: u32 = 0x9200;
const SHAPES_AT: u32 = 0x1_0000;
const WAVES_AT: u32 = 0x2_0000;
const BLOBS: u32 = 0x3_0000;
const REF: u32 = 0x4_0000;
const BASE_IMPORT: u32 = 0x000b_cc20;
const UNIT_IMPORT: u32 = 0x000c_6b90;
const WEAPON_IMPORT: u32 = 0x000f_f5f0;
const MACHINE_IMPORT: u32 = 0x0011_bd60;
const UNIT_IMPORT_BIPED: u32 = 0x000d_e3b0;
const VEHICLE_IMPORT: u32 = 0x000f_6d10;
const PROJECTILE_IMPORT: u32 = 0x000f_be70;
const DEVICE_IMPORT: u32 = 0x0010_6d70;
const COMPONENTS_PTR: u32 = 0x114;
const GROUPS_PTR: u32 = 0x118;
const SCENARIO_PTR: u32 = 0x11c;
const SCENARIO: u32 = 0xa400;
const GROUP_POOL: u32 = 0xa200;
const GROUP_DATA: u32 = 0xa300;
const COMPONENT_POOL: u32 = 0xa000;
const COMPONENT_DATA: u32 = 0xa100;

/// The object (slot 1), its parent (slot 2) and the null handle's slot.
const OBJECT: u32 = 0xabcd_0001;
const PARENT: u32 = 0xabce_0002;
const BODY: u32 = 0x3000;
const PARENT_BODY: u32 = 0x3400;
const NULL_BODY: u32 = 0x3800;
/// Tag slots: the object's definition, the parent's, the model.
const DEF_TAG: u32 = 3;
const PARENT_TAG: u32 = 5;
const MODEL_TAG: u32 = 4;
const DEF: u32 = 0x6000;
const PARENT_DEF: u32 = 0x6400;
const MODEL: u32 = 0x6800;
const RECORDS: u32 = 0x7000;
const PARENT_RECORDS: u32 = 0x7800;

const NAMES: BaseNames = BaseNames {
    one: 10,
    zero: 11,
    flag: 12,
    facing: 20,
    variant: 21,
    bcbb0: 22,
    bca70: 23,
    bcad0: 30,
    one_b: 31,
    bcb10_delta: 1,
    body_ec: 40,
    component: 41,
    body_f0: 42,
    random: 50,
    shield_test: 51,
    one_c: 52,
    body_f8: 53,
    c18e0: 60,
    body_f4: 61,
    component_lo: 62,
    component_hi: 64,
    f0_less_one: 70,
    component_b: 71,
    world_70_delta: 1,
    world_78: 80,
    world_7c: 81,
    component_lo_b: 82,
    component_hi_b: 84,
};

/// `ff5f0`'s names, made up in the order its search tree needs (each
/// subtree's names below the key that leads to it), with each barrel,
/// trigger and magazine pair's index name the first of the two.
const WEAPON: levels::WeaponNames = levels::WeaponNames {
    ff7de: 100,
    ff7d6: 101,
    ff7ce: 102,
    ff7c4: 103,
    ff82d: 104,
    ff835: 105,
    ff7b2: 110,
    ff8e2: 111,
    ff8ee: 112,
    ff8f6: 113,
    ff8d8: 114,
    ff90c: 115,
    ff918: 116,
    ff632: 120,
    ffa29: 121,
    ffa31: 122,
    ffa39: 123,
    ffa17: 124,
    ffafe: 130,
    step_ffb0a: 8,
    ff649: 140,
    ffb37: 141,
    step_ffb3f: 8,
    ffb43: 2,
    ff655: 160,
    ff661: 170,
    ff66d: 171,
    ffbff: 170,
    ffba4: 130,
    ff9d2: 120,
    ffa8a: 115,
    ffab3: 124,
};

const fn vehicle_names() -> [u32; 30] {
    let mut names = [0; 30];
    let mut i = 0;
    while i < 30 {
        names[i] = 600 + i as u32;
        i += 1;
    }
    names
}

/// The unit, biped, projectile, device and vehicle levels' names, made up.
const LEVELS: types::LevelNames = types::LevelNames {
    unit: types::UnitNames {
        c6bb0: 300,
        c6bc5: 301,
        c6bcf: 302,
        c6bd7: 303,
        c6bdf: 304,
        c6c2f: 305,
        c6c37: 306,
        c6c3f: 307,
        c6cc6: 308,
        c6d27: 309,
        c6d2f: 310,
        c6d37: 311,
        c6d41: 312,
        c6d4a: 313,
        sub_c6cd2: 320,
        sub_c6cd9: 5,
        weapon_c6d52: 103,
        weapon_c6d9a: 100,
        kind_d1444: 7,
        kind_d145f: 8,
    },
    biped: [400, 401, 402],
    projectile: [450, 451, 452, 453, 454],
    device: [500, 501, 502, 503, 504, 505, 506],
    device_threshold: 0x3f00_0000,
    device_epsilon: 0x3a83_126f,
    device_groups: GROUPS_PTR,
    vehicle: vehicle_names(),
    vehicle_chain: [[640, 3], [650, 3], [660, 3], [670, 3], [680, 3]],
    vehicle_k: types::VehicleConstants {
        half: 0.5f32.to_bits(),
        speed_scale: 2.0f32.to_bits(),
        blend_scale: 0.25f32.to_bits(),
        floor: 0.001f32.to_bits(),
        offset: 0.5f32.to_bits(),
        side_limit: 0.3f32.to_bits(),
        forward_limit: 4.0f32.to_bits(),
    },
};

/// `bc970`'s constants, made up.
const EMBLEM: Emblem = Emblem {
    foreground_scale: 0.01f32.to_bits(),
    background_scale: 0.02f32.to_bits(),
    clear: 0.25f32.to_bits(),
};

const NAME_ONE: u32 = 1000;
const NAME_ZERO: u32 = 1001;
/// Export names.
const E1: u32 = 2000;
const E2: u32 = 2001;
const E3: u32 = 2002;
/// A name no level knows.
const UNKNOWN: u32 = 13;

const WAVE_SCALE: f32 = 1024.0 / 28.0;

const IMAGE: Image = Image {
    one: 1.0f32.to_bits(),
    shape_scale: 1023.0f32.to_bits(),
    shape_bias: 0.1f32.to_bits(),
    wave_scale: WAVE_SCALE.to_bits(),
    byte: (1.0f32 / 255.0).to_bits(),
    wrap_high: 0.75f32.to_bits(),
    wrap_low: 0.25f32.to_bits(),
    shapes: 0,
    waves: 0,
};

const TIME_SCALE: f32 = 1.0 / 65536.0;
const RANDOM_SCALE: f32 = 1.0 / 65535.0;

fn constants() -> Constants {
    Constants {
        globals: Globals {
            objects: OBJECTS_PTR,
            tags: TAGS_PTR,
            types: TYPES,
            world: WORLD_PTR,
            game: GAME_PTR,
            game_time: TIME_PTR,
            base_import: BASE_IMPORT,
            weapon_import: WEAPON_IMPORT,
            machine_import: MACHINE_IMPORT,
            components: COMPONENTS_PTR,
            unit_import: UNIT_IMPORT,
            biped_import: UNIT_IMPORT_BIPED,
            vehicle_import: VEHICLE_IMPORT,
            projectile_import: PROJECTILE_IMPORT,
            device_import: DEVICE_IMPORT,
            scenario: SCENARIO_PTR,
        },
        one: 1.0f32.to_bits(),
        zero: 0,
        name_one: NAME_ONE,
        name_zero: NAME_ZERO,
        time_hash: Hash {
            mul: 0x0019_660d,
            add: 0x3c6e_f35f,
        },
        time_scale: TIME_SCALE.to_bits(),
        random_hash: Hash {
            mul: 0x41c6_4e6d,
            add: 0x3039,
        },
        random_scale: RANDOM_SCALE.to_bits(),
        base: NAMES,
        weapon: WEAPON,
        component: levels::ComponentNames { flag: 200, step: 10 },
        levels: LEVELS,
        emblem: EMBLEM,
        curve: IMAGE,
    }
}

const ENV: Env = Env {
    mxcsr: 0x1fa0,
    x87_control: 0x027f,
    x87_ready: true,
};

/// A shape or wave table byte: distinct per sub-type, with a sawtooth
/// whose wrap the sliding waves (6 and 7) cross.
fn table_byte(sub: u32, i: u32) -> u8 {
    (((i + 37 * sub) & 0x3ff) / 4) as u8
}

/// The map: pointers, the pool, tags, two type descriptors (0: the base
/// level only; 1: base then a unit level), the tables in "image" memory.
fn world() -> (Ram, Library) {
    let mut ram = Ram::default();
    ram.set32(OBJECTS_PTR, POOL);
    ram.set32(POOL + 0x44, HEADERS);
    ram.set32(TAGS_PTR, TAG_ENTRIES);
    ram.set32(WORLD_PTR, WORLD);
    ram.set32(GAME_PTR, GAME);
    ram.set32(TIME_PTR, CLOCK);
    ram.set32(SCENARIO_PTR, SCENARIO);
    ram.zero(SCENARIO, 0x20);
    ram.set16(SCENARIO + 0x10, 1);
    for (slot, body, tag) in [
        (1u32, BODY, DEF_TAG),
        (2, PARENT_BODY, PARENT_TAG),
        (0xffff, NULL_BODY, DEF_TAG),
    ] {
        ram.set32(HEADERS + slot * 12 + 8, body);
        ram.zero(body, 0x200);
        ram.set32(body, 0xe000_0000 | tag);
        ram.set32(body + 0x14, NONE);
        ram.set32(body + 0x13c, NONE);
    }
    for (tag, def) in [(DEF_TAG, DEF), (PARENT_TAG, PARENT_DEF), (MODEL_TAG, MODEL)] {
        ram.set32(TAG_ENTRIES + tag * 16 + 8, def);
        ram.zero(def, 0x100);
    }
    ram.set32(DEF + 0x38, MODEL_TAG);
    ram.set32(DEF + 0x68, RECORDS);
    ram.set32(PARENT_DEF + 0x68, PARENT_RECORDS);
    ram.set32(MODEL + 0x50, 4);
    ram.zero(WORLD, 0x100);
    ram.zero(GAME, 0x10);
    ram.zero(CLOCK, 0x10);
    ram.setf(CLOCK + 4, 1.0 / 30.0);
    ram.set32(CLOCK + 8, 1234);
    // Type 0: [base]; type 1: [base, unit].
    ram.set32(TYPES, 0x8000);
    ram.set32(TYPES + 4, 0x8200);
    ram.set32(0x8084, 0x8100);
    ram.set32(0x8088, 0);
    ram.set32(0x8284, 0x8100);
    ram.set32(0x8288, 0x8300);
    ram.set32(0x828c, 0);
    ram.set32(0x8100 + 0x4c, BASE_IMPORT);
    ram.set32(0x8300 + 0x4c, UNIT_IMPORT);
    // Type 2: [base, weapon]; type 3: [base, crate].
    ram.set32(TYPES + 8, 0x8400);
    ram.set32(TYPES + 12, 0x8600);
    ram.set32(0x8484, 0x8100);
    ram.set32(0x8488, 0x8500);
    ram.set32(0x848c, 0);
    ram.set32(0x8500 + 0x4c, WEAPON_IMPORT);
    ram.set32(0x8684, 0x8100);
    ram.set32(0x8688, 0x8700);
    ram.set32(0x868c, 0);
    ram.set32(0x8700 + 0x4c, MACHINE_IMPORT);
    // Types 4..8: [base, a handler] for the unit, biped, projectile,
    // device and vehicle levels.
    for (i, handler) in [UNIT_IMPORT, UNIT_IMPORT_BIPED, PROJECTILE_IMPORT, DEVICE_IMPORT, VEHICLE_IMPORT]
        .into_iter()
        .enumerate()
    {
        let desc = 0xd000 + 0x100 * i as u32;
        let entry = 0xd800 + 0x10 * i as u32;
        ram.set32(TYPES + 16 + 4 * i as u32, desc);
        ram.set32(desc + 0x84, 0x8100);
        ram.set32(desc + 0x88, entry);
        ram.set32(desc + 0x8c, 0);
        ram.set32(entry + 0x4c, handler);
    }
    ram.set32(GROUPS_PTR, GROUP_POOL);
    ram.set32(GROUP_POOL + 0x44, GROUP_DATA);
    ram.set32(COMPONENTS_PTR, COMPONENT_POOL);
    ram.set32(COMPONENT_POOL + 0x44, COMPONENT_DATA);
    // The image's tables run on into memory past them, as the image's do.
    for sub in 0..(SHAPES as u32 + 2) {
        for i in 0..TABLE as u32 {
            ram.set8(SHAPES_AT + sub * 1024 + i, table_byte(sub + 100, i));
        }
    }
    for sub in 0..WAVES as u32 {
        for i in 0..TABLE as u32 {
            ram.set8(WAVES_AT + sub * 1024 + i, table_byte(sub, i));
        }
    }
    let tables = Tables::read(&ram, SHAPES_AT, WAVES_AT).unwrap();
    (ram, Library::new(constants(), tables))
}

/// A blob of `kind` at blob slot `n`: flags, the two sub-types, the
/// output range, and the params from `+14`.
fn blob(
    ram: &mut Ram,
    n: u32,
    kind: u8,
    flags: u8,
    sub: [u8; 2],
    range: [f32; 2],
    params: &[f32],
) -> u32 {
    let at = BLOBS + n * 0x100;
    ram.zero(at, 0x100);
    ram.set8(at, kind);
    ram.set8(at + 1, flags);
    ram.set8(at + 2, sub[0]);
    ram.set8(at + 3, sub[1]);
    ram.setf(at + 4, range[0]);
    ram.setf(at + 8, range[1]);
    for (i, &p) in params.iter().enumerate() {
        ram.setf(at + 0x14 + 4 * i as u32, p);
    }
    at
}

/// A blob in slot 0 and the reference at [`REF`] to it.
fn curve_at(ram: &mut Ram, kind: u8, flags: u8, sub: [u8; 2], range: [f32; 2], params: &[f32]) {
    let data = blob(ram, 0, kind, flags, sub, range, params);
    reference(ram, data);
}

/// The reference at [`REF`] to `data`.
fn reference(ram: &mut Ram, data: u32) {
    ram.set32(REF, 1);
    ram.set32(REF + 4, data);
}

/// Forty params, in range, different from each other.
fn pattern() -> Vec<f32> {
    (0..40)
        .map(|i| 0.125 * (i % 7) as f32 - 0.25 + 0.03125 * (i / 7) as f32)
        .collect()
}

/// `13bb90` on guest memory: the curve kernel reading the blob and the
/// "image" tables where they are, then the output range in plain `f32`.
fn guest_function(ram: &Ram, x: f32, r: f32) -> Result<u32, Decline> {
    let data = ram.u32(REF + 4).unwrap();
    if data == 0 || ram.u32(REF).unwrap() as i32 <= 0 {
        return Ok(0);
    }
    let image = Image {
        shapes: SHAPES_AT,
        waves: WAVES_AT,
        ..IMAGE
    };
    let v = match curve::evaluate(
        &image,
        ENV.mxcsr,
        ENV.x87_control,
        REF,
        x.to_bits(),
        r.to_bits(),
        |a| ram.u32(a).ok_or(()),
        |a| ram.u8(a).ok_or(()),
    ) {
        Ok(curve::Answer::Value(v)) => v,
        Ok(curve::Answer::Declined(curve::Decline::Float)) => return Err(Decline::Float),
        Ok(curve::Answer::Declined(curve::Decline::Kind)) | Err(()) => return Err(Decline::Curve),
    };
    if ram.u8(data + 1).unwrap() & 0xf0 != 0 {
        return Ok(v);
    }
    let v = f32::from_bits(v);
    let v = v.clamp(0.0, 1.0);
    let (lo, hi) = (
        f32::from_bits(ram.u32(data + 4).unwrap()),
        f32::from_bits(ram.u32(data + 8).unwrap()),
    );
    Ok(((hi - lo) * v + lo).to_bits())
}

/// `13bb90` over the Rust-owned copy of the reference at [`REF`].
fn rust_function(lib: &mut Library, ram: &Ram, x: f32, r: f32) -> Result<u32, Decline> {
    let f = Function::read(ram, REF).unwrap();
    let mut e = Eval {
        lib,
        m: ram,
        env: ENV,
        fp: Fp::new(),
        depth: 0,
        scripts: false,
        import_in_xmm0: false,
        native: false,
    };
    let v = e.function(&f, x.to_bits(), r.to_bits())?;
    if !e.fp.exact() {
        return Err(Decline::Float);
    }
    Ok(v)
}

const XS: [f32; 13] = [
    -0.5, 0.0, 0.001, 0.1, 0.25, 0.3333, 0.5, 0.7, 0.9, 0.999, 1.0, 1.5, 3.75,
];
const RS: [f32; 3] = [0.0, 0.3, 1.0];

/// The Rust-owned evaluation equals the guest-memory one at every input;
/// returns how many inputs gave a value.
fn sweep(lib: &mut Library, ram: &Ram, what: &str) -> usize {
    let mut values = 0;
    for x in XS {
        for r in RS {
            let want = guest_function(ram, x, r);
            assert_eq!(rust_function(lib, ram, x, r), want, "{what} at x {x} r {r}");
            values += usize::from(want.is_ok());
        }
    }
    values
}

#[test]
fn every_curve_kind_matches_the_kernel_on_guest_memory() {
    let (mut ram, mut lib) = world();
    for kind in 0..=11u8 {
        for flags in [0u8, 1] {
            let data = blob(&mut ram, 0, kind, flags, [1, 2], [0.0, 1.0], &pattern());
            reference(&mut ram, data);
            let what = format!("kind {kind} flags {flags}");
            if kind == 9 || kind == 10 {
                assert_eq!(
                    rust_function(&mut lib, &ram, 0.5, 0.5),
                    Err(Decline::Curve),
                    "{what}"
                );
                continue;
            }
            assert!(
                sweep(&mut lib, &ram, &what) > 0,
                "{what}: no input gave a value"
            );
        }
    }
}

#[test]
fn the_simple_kinds_give_their_values() {
    let (mut ram, mut lib) = world();
    let v = |lib: &mut Library, ram: &Ram, x: f32, r: f32| {
        f32::from_bits(rust_function(lib, ram, x, r).unwrap())
    };
    // Identity, through an output range of 2..4.
    curve_at(&mut ram, 0, 0, [0, 0], [2.0, 4.0], &[]);
    assert_eq!(v(&mut lib, &ram, 0.25, 0.0), 2.5);
    assert_eq!(v(&mut lib, &ram, 1.5, 0.0), 4.0);
    // Constant: 0 unblended (the range's low end), the range input blended.
    curve_at(&mut ram, 1, 0, [0, 0], [0.0, 1.0], &[]);
    assert_eq!(v(&mut lib, &ram, 0.25, 0.75), 0.0);
    curve_at(&mut ram, 1, 1, [0, 0], [0.0, 1.0], &[]);
    assert_eq!(v(&mut lib, &ram, 0.25, 0.75), 0.75);
    // Linear: x * m + b, with m and b at params +10 and +14.
    curve_at(
        &mut ram,
        4,
        0,
        [0, 0],
        [0.0, 1.0],
        &[0.0, 0.0, 0.0, 0.0, 0.5, 0.25],
    );
    assert_eq!(v(&mut lib, &ram, 0.5, 0.0), 0.5);
    // Kinds 6, 8 and 11 are 0, mapped to the range's low end.
    for kind in [6u8, 8, 11] {
        curve_at(&mut ram, kind, 0, [0, 0], [0.5, 1.0], &[]);
        assert_eq!(v(&mut lib, &ram, 0.5, 0.0), 0.5, "kind {kind}");
    }
    // An empty reference is 0.
    ram.set32(REF, 0);
    assert_eq!(rust_function(&mut lib, &ram, 0.5, 0.0), Ok(0));
}

#[test]
fn the_output_range_maps_and_flags_f0_take_the_curve_raw() {
    let (mut ram, mut lib) = world();
    curve_at(&mut ram, 0, 0x10, [0, 0], [2.0, 4.0], &[]);
    assert_eq!(
        rust_function(&mut lib, &ram, 0.25, 0.0),
        Ok(0.25f32.to_bits())
    );
    curve_at(
        &mut ram,
        4,
        0,
        [0, 0],
        [-1.0, 1.0],
        &[0.0, 0.0, 0.0, 0.0, 4.0, 0.0],
    );
    // 4 * 0.5 = 2 clamps to 1 before the range: the top, 1.
    assert_eq!(
        rust_function(&mut lib, &ram, 0.5, 0.0),
        Ok(1.0f32.to_bits())
    );
    assert_eq!(sweep(&mut lib, &ram, "linear ranged"), XS.len() * RS.len());
}

#[test]
fn every_transition_shape() {
    let (mut ram, mut lib) = world();
    for sub in 0..SHAPES as u8 {
        for flags in [0u8, 1] {
            let data = blob(
                &mut ram,
                0,
                2,
                flags,
                [sub, (sub + 3) % SHAPES as u8],
                [0.0, 1.0],
                &[0.1, 0.9, 0.8, 0.2],
            );
            reference(&mut ram, data);
            let what = format!("transition {sub} flags {flags}");
            assert_eq!(sweep(&mut lib, &ram, &what), XS.len() * RS.len(), "{what}");
        }
    }
    // Sub-type 0 is the input itself: a + (b - a) * x.
    curve_at(&mut ram, 2, 0, [0, 0], [0.0, 1.0], &[0.25, 0.75]);
    assert_eq!(
        rust_function(&mut lib, &ram, 0.5, 0.0),
        Ok(0.5f32.to_bits())
    );
    // A sub-type past the copied tables declines.
    curve_at(&mut ram, 2, 0, [SHAPES as u8, 0], [0.0, 1.0], &[0.1, 0.9]);
    assert_eq!(rust_function(&mut lib, &ram, 0.5, 0.0), Err(Decline::Curve));
}

#[test]
fn every_periodic_shape_including_the_sliding_waves_wrap() {
    let (mut ram, mut lib) = world();
    for sub in 0..WAVES as u8 {
        for flags in [0u8, 1] {
            let params = [2.0, 0.25, 0.2, 0.7, 3.0, 0.1, 0.9, 0.3];
            let data = blob(
                &mut ram,
                0,
                3,
                flags,
                [sub, (sub + 5) % WAVES as u8],
                [0.0, 1.0],
                &params,
            );
            reference(&mut ram, data);
            let what = format!("periodic {sub} flags {flags}");
            assert_eq!(sweep(&mut lib, &ram, &what), XS.len() * RS.len(), "{what}");
        }
    }
    // Sub-type 0 is 1: c + (d - c), the top of the wave's range.
    curve_at(&mut ram, 3, 0, [0, 0], [0.0, 1.0], &[1.0, 0.0, 0.25, 0.75]);
    assert_eq!(
        rust_function(&mut lib, &ram, 0.3, 0.0),
        Ok(0.75f32.to_bits())
    );
    // The sliding waves wrap where the sawtooth drops: halfway between
    // the index whose byte is 255 and the next, 0 (i + 37 * sub = 1023).
    let edge = |sub: u32| ((1023 - 37 * sub) as f32 + 0.5) / WAVE_SCALE;
    curve_at(&mut ram, 3, 0, [6, 0], [0.0, 1.0], &[1.0, 0.0, 0.0, 1.0]);
    let slid = rust_function(&mut lib, &ram, edge(6), 0.0).unwrap();
    assert_eq!(Ok(slid), guest_function(&ram, edge(6), 0.0));
    // Sub-type 5 does not wrap: the same two bytes interpolate to a half.
    curve_at(&mut ram, 3, 0, [5, 0], [0.0, 1.0], &[1.0, 0.0, 0.0, 1.0]);
    let plain = f32::from_bits(rust_function(&mut lib, &ram, edge(5), 0.0).unwrap());
    let wrapped = f32::from_bits(slid);
    assert!(
        wrapped > 0.9 || wrapped < 0.1,
        "the wrap moves the value to an end: {wrapped}"
    );
    assert!((plain - 0.5).abs() < 0.1, "unwrapped: {plain}");
    // A sub-type past the copied tables declines.
    curve_at(
        &mut ram,
        3,
        0,
        [WAVES as u8, 0],
        [0.0, 1.0],
        &[1.0, 0.0, 0.0, 1.0],
    );
    assert_eq!(rust_function(&mut lib, &ram, 0.5, 0.0), Err(Decline::Curve));
}

#[test]
fn classify_follows_the_compare_tree() {
    use Base::*;
    let cases = [
        (10, One),
        (11, Zero),
        (12, Flag),
        (20, Facing),
        (21, Variant),
        (22, Callout),
        (23, Callout),
        (30, Callout),
        (31, One),
        (32, Callout),
        (33, Callout),
        (40, Field(0xec)),
        (41, Component),
        (42, Field(0xf0)),
        (50, Random),
        (51, Shield),
        (52, One),
        (53, Field(0xf8)),
        (60, Callout),
        (61, Field(0xf4)),
        (63, Component),
        (64, Component),
        (70, F0LessOne),
        (71, Component),
        (72, World(0x70)),
        (73, World(0x74)),
        (80, World(0x78)),
        (81, World(0x7c)),
        (83, Component),
        (84, Component),
    ];
    for (name, want) in cases {
        assert_eq!(classify(name, &NAMES), want, "name {name}");
    }
    for name in [0u32, 5, 13, 24, 34, 43, 54, 62, 65, 74, 82, 85, u32::MAX] {
        assert_eq!(classify(name, &NAMES), Missing, "name {name}");
    }
}

fn value(lib: &mut Library, ram: &Ram, handle: u32, name: u32) -> Result<Answer, Decline> {
    lib.value(ram, ENV, handle, name)
}

/// An answer the base level gave: the value and its activity.
fn base(v: f32) -> Answer {
    let active = u8::from(v > 0.0);
    Answer {
        value: v.to_bits(),
        al: active,
        active,
        xmm0: Some(v.to_bits()),
    }
}

/// An answer a type level gave (weapon, unit, biped, projectile, device,
/// the crate's component): `xmm0` is that handler's own, not the value.
fn level(v: f32) -> Answer {
    Answer { xmm0: None, ..base(v) }
}

#[test]
fn only_the_base_level_leaves_its_value_in_xmm0() {
    // Guest `bab40` returns from `108d90` with the handler's `xmm0`: a
    // type level stores its value from another register, so the shadow
    // check must not compare `xmm0` for it (a unit answered 1.0 with 0.16
    // left in the register).
    let (mut ram, mut lib) = world();
    ram.set8(BODY + 0xaa, 3);
    ram.set32(BODY + 0xb4, NONE);
    ram.zero(COMPONENT_DATA + 3 * 0xa0, 0xa0);
    ram.set32(BODY + 0xb4, 0x0005_0003);
    ram.set32(COMPONENT_DATA + 3 * 0xa0 + 4, 0x2000);
    let from_level = value(&mut lib, &ram, OBJECT, 200).unwrap();
    assert_eq!(from_level.value, 1.0f32.to_bits());
    assert_eq!(from_level.xmm0, None);
    ram.setf(BODY + 0xf0, 0.5);
    assert_eq!(value(&mut lib, &ram, OBJECT, 42).unwrap().xmm0, Some(0.5f32.to_bits()));
}

#[test]
fn the_built_in_names_and_a_null_handle() {
    let (ram, mut lib) = world();
    let one = Answer {
        value: 1.0f32.to_bits(),
        al: 1,
        active: 0,
        xmm0: Some(1.0f32.to_bits()),
    };
    assert_eq!(value(&mut lib, &ram, OBJECT, NAME_ONE), Ok(one));
    assert_eq!(value(&mut lib, &ram, OBJECT, 0), Ok(one));
    let zero = Answer {
        value: 0,
        al: 0,
        active: 0,
        xmm0: None,
    };
    assert_eq!(value(&mut lib, &ram, OBJECT, NAME_ZERO), Ok(zero));
    assert_eq!(value(&mut lib, &ram, NONE, E1), Ok(zero));
    // A name nothing knows, with no exports and no parent: 0.
    let none = Answer {
        value: 0,
        al: 0,
        active: 0,
        xmm0: Some(0),
    };
    assert_eq!(value(&mut lib, &ram, OBJECT, UNKNOWN), Ok(none));
}

#[test]
fn the_base_level_answers_its_names_and_declines_its_callouts() {
    let (mut ram, mut lib) = world();
    ram.setf(BODY + 0xec, 1.5);
    ram.setf(BODY + 0xf0, 0.5);
    ram.setf(BODY + 0xf4, 0.25);
    ram.setf(BODY + 0xf8, -2.0);
    ram.setf(WORLD + 0x70, 0.125);
    ram.setf(WORLD + 0x74, 0.375);
    ram.setf(WORLD + 0x78, 0.75);
    ram.setf(WORLD + 0x7c, 2.0);
    for (name, want) in [
        (10, 1.0),
        (31, 1.0),
        (52, 1.0),
        (11, 0.0),
        (40, 1.0),
        (42, 0.5),
        (61, 0.25),
        (53, 0.0),
        (70, 0.0),
        (72, 0.125),
        (73, 0.375),
        (80, 0.75),
        (81, 1.0),
        (51, 0.0),
    ] {
        assert_eq!(
            value(&mut lib, &ram, OBJECT, name),
            Ok(base(want)),
            "name {name}"
        );
    }
    for name in [22, 23, 30, 32, 33, 60] {
        assert_eq!(
            value(&mut lib, &ram, OBJECT, name),
            Err(Decline::Import),
            "name {name}"
        );
    }
    // The flag: bit 2 of +10a clear is 1.
    assert_eq!(value(&mut lib, &ram, OBJECT, 12), Ok(base(1.0)));
    ram.set8(BODY + 0x10a, 4);
    assert_eq!(value(&mut lib, &ram, OBJECT, 12), Ok(base(0.0)));
    // The shield test: +f0 equal to zero is 1; in mode 2 a unit with a
    // +13c record asks 1588b0.
    ram.setf(BODY + 0xf0, -0.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 51), Ok(base(1.0)));
    ram.set32(GAME + 8, 2);
    assert_eq!(value(&mut lib, &ram, OBJECT, 51), Ok(base(1.0)));
    ram.set32(BODY + 0x13c, 7);
    assert_eq!(value(&mut lib, &ram, OBJECT, 51), Err(Decline::Import));
}

/// The facing node at `NODE` (body `+116` holds its offset), the limit,
/// scale, offset, turn and half turn words, and the reference angle.
fn facing_world(node: [f32; 3], reference: f32) -> (Ram, Library) {
    let (mut ram, lib) = world();
    ram.set16(BODY + 0x116, 0x200);
    for (i, v) in node.into_iter().enumerate() {
        ram.setf(BODY + 0x200 + 4 + 4 * i as u32, v);
    }
    ram.set32(FACING_BASE, 0xb000);
    ram.setf(0xb000 + 0x1c, reference);
    ram.setf(FACING_LIMIT, 0.5);
    ram.setf(FACING_SCALE, 0.25);
    ram.setf(FACING_OFFSET, 0.5);
    ram.setf(TURN, std::f32::consts::TAU);
    ram.setf(HALF_TURN, std::f32::consts::PI);
    (ram, lib)
}

#[test]
fn the_facing_angle_is_fpatan_wrapped_and_scaled() {
    let pi = std::f32::consts::PI;
    let turn = std::f32::consts::TAU;
    let scaled = |a: f32| a * 0.25 + 0.5;
    // atan2(1, 0) is pi / 2 to the last bit in binary32; no wrap.
    let (ram, mut lib) = facing_world([1.0, 0.0, 0.0], 0.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(scaled(pi / 2.0))));
    // A difference over a half turn comes down a turn; under minus a half
    // turn comes up one.
    let (ram, mut lib) = facing_world([1.0, 0.0, 0.0], -3.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(scaled(pi / 2.0 - -3.0 - turn))));
    let (ram, mut lib) = facing_world([1.0, 0.0, 0.0], 3.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(scaled(pi / 2.0 - 3.0))));
    let (ram, mut lib) = facing_world([-1.0, 0.0, 0.0], 3.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(scaled(-pi / 2.0 - 3.0 + turn))));
    // The scaled value clamps to [0, 1].
    let (mut ram, mut lib) = facing_world([1.0, 0.0, 0.0], 0.0);
    ram.setf(FACING_SCALE, 4.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(1.0)));
    ram.setf(FACING_SCALE, -4.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(0.0)));
    // A node steep enough (|z| not under the limit) answers 1.0, and so
    // does a NaN z (`fcomip` unordered).
    for z in [0.5, -2.0, f32::NAN] {
        let (ram, mut lib) = facing_world([1.0, 0.0, z], 0.0);
        assert_eq!(value(&mut lib, &ram, OBJECT, 20), Ok(base(1.0)), "z {z}");
    }
    // An x87 not in the pinned state declines.
    let (ram, mut lib) = facing_world([1.0, 0.0, 0.0], 0.0);
    let unready = Env { x87_ready: false, ..ENV };
    assert_eq!(lib.value(&ram, unready, OBJECT, 20), Err(Decline::Float));
}

#[test]
fn the_variant_fraction_and_the_random_value() {
    let (mut ram, mut lib) = world();
    for (variant, want) in [(1i8, 0.5f32), (-2, 0.0), (10, 1.0), (0, 0.25)] {
        ram.set8(BODY + 0xb1, variant as u8);
        assert_eq!(
            value(&mut lib, &ram, OBJECT, 21),
            Ok(base(want)),
            "variant {variant}"
        );
    }
    ram.set32(MODEL + 0x50, 0);
    assert_eq!(
        value(&mut lib, &ram, OBJECT, 21),
        Ok(base(0.0)),
        "no variants"
    );
    let h = constants().random_hash.of(OBJECT);
    let want = h as f32 * RANDOM_SCALE;
    assert_eq!(value(&mut lib, &ram, OBJECT, 50), Ok(base(want.min(1.0))));
    let unready = Env {
        x87_ready: false,
        ..ENV
    };
    assert_eq!(lib.value(&ram, unready, OBJECT, 50), Err(Decline::Float));
}

#[test]
fn a_type_level_past_the_base_level_answers_or_passes_a_name_on() {
    let (mut ram, mut lib) = world();
    ram.set8(BODY + 0xaa, 1);
    ram.setf(BODY + 0xf0, 0.5);
    // The base level is first: its names still answer.
    assert_eq!(value(&mut lib, &ram, OBJECT, 42), Ok(base(0.5)));
    // A name neither level knows: the unit level passes it on and no
    // level answers.
    assert_eq!(value(&mut lib, &ram, OBJECT, UNKNOWN), Ok(UNANSWERED));
}

/// Export `i` of the record table at `records`.
fn export(
    ram: &mut Ram,
    records: u32,
    i: u32,
    flags: u32,
    input: u32,
    name: u32,
    gate: u32,
    threshold: f32,
    scale: u32,
    data: u32,
) {
    let r = records + i * 0x20;
    ram.set32(r, flags);
    ram.set32(r + 4, input);
    ram.set32(r + 8, name);
    ram.set32(r + 0xc, gate);
    ram.setf(r + 0x10, threshold);
    ram.set32(r + 0x14, 1);
    ram.set32(r + 0x18, data);
    ram.set32(r + 0x1c, scale);
}

fn exports(ram: &mut Ram, def: u32, count: u32) {
    ram.set32(def + 0x64, count);
}

/// An export answer: value and al, which is also the frame byte.
fn found(v: f32, al: u8) -> Answer {
    Answer {
        value: v.to_bits(),
        al,
        active: al,
        xmm0: Some(v.to_bits()),
    }
}

#[test]
fn an_export_maps_its_input_through_its_function() {
    let (mut ram, mut lib) = world();
    let identity = blob(&mut ram, 0, 0, 0, [0, 0], [0.0, 1.0], &[]);
    ram.setf(BODY + 0xec, 0.25);
    ram.setf(BODY + 0xf8, 0.5);
    exports(&mut ram, DEF, 1);
    let case =
        |ram: &mut Ram, lib: &mut Library, flags: u32, gate: u32, threshold: f32, scale: u32| {
            export(
                ram, RECORDS, 0, flags, 40, E1, gate, threshold, scale, identity,
            );
            lib.definitions.clear();
            lib.value(&*ram, ENV, OBJECT, E1)
        };
    // Plain: the input, active above 0.
    assert_eq!(case(&mut ram, &mut lib, 0, 0, 0.0, 0), Ok(found(0.25, 1)));
    // Bit 0 inverts the input.
    assert_eq!(case(&mut ram, &mut lib, 1, 0, 0.0, 0), Ok(found(0.75, 1)));
    // A range keeps its input's activity: an inactive input is 0, unless
    // bit 2 forces it active.
    assert_eq!(case(&mut ram, &mut lib, 2, 0, 0.0, 0), Ok(found(0.25, 1)));
    ram.setf(BODY + 0xec, 0.0);
    assert_eq!(case(&mut ram, &mut lib, 2, 0, 0.0, 0), Ok(found(0.0, 0)));
    assert_eq!(case(&mut ram, &mut lib, 6, 0, 0.0, 0), Ok(found(0.0, 1)));
    ram.setf(BODY + 0xec, 0.25);
    // A positive threshold: active only above it.
    assert_eq!(case(&mut ram, &mut lib, 0, 0, 0.5, 0), Ok(found(0.0, 0)));
    assert_eq!(case(&mut ram, &mut lib, 0, 0, 0.2, 0), Ok(found(0.25, 1)));
    // The gate import: inactive (body +f4 is 0) zeroes it; active passes.
    assert_eq!(case(&mut ram, &mut lib, 0, 61, 0.0, 0), Ok(found(0.0, 0)));
    assert_eq!(case(&mut ram, &mut lib, 0, 53, 0.0, 0), Ok(found(0.25, 1)));
    // The scale: another value of the object multiplies it, and an
    // inactive one leaves it inactive.
    assert_eq!(case(&mut ram, &mut lib, 0, 0, 0.0, 53), Ok(found(0.125, 1)));
    assert_eq!(case(&mut ram, &mut lib, 0, 0, 0.0, 61), Ok(found(0.0, 0)));
    // An output range past 1 clamps at the end.
    let wide = blob(&mut ram, 1, 0, 0, [0, 0], [0.0, 8.0], &[]);
    export(&mut ram, RECORDS, 0, 0, 40, E1, 0, 0.0, 0, wide);
    lib.definitions.clear();
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(1.0, 1)));
}

#[test]
fn a_periodic_export_runs_on_game_time_with_an_optional_per_object_offset() {
    let (mut ram, mut lib) = world();
    let wave = blob(&mut ram, 0, 3, 0, [1, 0], [0.0, 1.0], &[0.5, 0.0, 0.0, 1.0]);
    exports(&mut ram, DEF, 1);
    let t = 1234.0f32 * (1.0f32 / 30.0);
    let h = constants().time_hash.of(OBJECT);
    let clamp = |v: f32| v.clamp(0.0, 1.0);
    let want = |ram: &mut Ram, t: f32| {
        reference(ram, wave);
        let v = f32::from_bits(guest_function(ram, t, 1.0).unwrap());
        found(clamp(v), 1)
    };
    // Input: the "one" import (1.0, active), which the curve scales.
    export(&mut ram, RECORDS, 0, 0, 10, E1, 0, 0.0, 0, wave);
    lib.definitions.clear();
    let plain = want(&mut ram, t);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(plain));
    // Bit 3 adds the handle's hash: single precision rounds each step,
    export(&mut ram, RECORDS, 0, 8, 10, E1, 0, 0.0, 0, wave);
    lib.definitions.clear();
    let single = Env {
        x87_control: 0x007f,
        ..ENV
    };
    let ts = h as f32 * TIME_SCALE + t;
    assert_eq!(lib.value(&ram, single, OBJECT, E1), Ok(want(&mut ram, ts)));
    // double rounds the sum to 53 bits and the store to 24,
    let td = (f64::from(h) * f64::from(TIME_SCALE) + f64::from(t)) as f32;
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(want(&mut ram, td)));
    // and extended is declined, as is an x87 not ready for the sequence.
    let extended = Env {
        x87_control: 0x037f,
        ..ENV
    };
    assert_eq!(lib.value(&ram, extended, OBJECT, E1), Err(Decline::Float));
    let unready = Env {
        x87_ready: false,
        ..ENV
    };
    assert_eq!(lib.value(&ram, unready, OBJECT, E1), Err(Decline::Float));
    // Without bit 3 the x87 is not used.
    export(&mut ram, RECORDS, 0, 0, 10, E1, 0, 0.0, 0, wave);
    lib.definitions.clear();
    assert_eq!(lib.value(&ram, extended, OBJECT, E1), Ok(plain));
}

#[test]
fn the_last_matching_export_wins_and_the_parent_answers_when_none_match() {
    let (mut ram, mut lib) = world();
    let identity = blob(&mut ram, 0, 0, 0, [0, 0], [0.0, 1.0], &[]);
    ram.setf(BODY + 0xec, 0.25);
    ram.setf(BODY + 0xf0, 0.5);
    exports(&mut ram, DEF, 3);
    export(&mut ram, RECORDS, 0, 0, 40, E1, 0, 0.0, 0, identity);
    export(&mut ram, RECORDS, 1, 0, 40, E3, 0, 0.0, 0, identity);
    export(&mut ram, RECORDS, 2, 0, 42, E1, 0, 0.0, 0, identity);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.5, 1)));
    // E2 is only the parent's; bit 26 of the flags asks it.
    ram.setf(PARENT_BODY + 0xec, 0.75);
    exports(&mut ram, PARENT_DEF, 1);
    export(&mut ram, PARENT_RECORDS, 0, 0, 40, E2, 0, 0.0, 0, identity);
    assert_eq!(
        value(&mut lib, &ram, OBJECT, E2),
        Ok(Answer {
            value: 0,
            al: 0,
            active: 0,
            xmm0: Some(0)
        })
    );
    // With the bit and a null parent, still 0.
    ram.set32(BODY + 4, 1 << 26);
    assert_eq!(
        value(&mut lib, &ram, OBJECT, E2),
        Ok(Answer {
            value: 0,
            al: 0,
            active: 0,
            xmm0: Some(0)
        })
    );
    ram.set32(BODY + 0x14, PARENT);
    assert_eq!(
        value(&mut lib, &ram, OBJECT, E2),
        Ok(Answer {
            active: 0,
            ..found(0.75, 1)
        })
    );
}

#[test]
fn an_override_a_loop_and_an_unpinned_environment_decline() {
    let (mut ram, mut lib) = world();
    let identity = blob(&mut ram, 0, 0, 0, [0, 0], [0.0, 1.0], &[]);
    ram.setf(BODY + 0xec, 0.25);
    exports(&mut ram, DEF, 1);
    // An export scaled by itself recurses until the depth runs out.
    export(&mut ram, RECORDS, 0, 0, 40, E1, 0, 0.0, E1, identity);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Err(Decline::Depth));
    export(&mut ram, RECORDS, 0, 0, 40, E1, 0, 0.0, 0, identity);
    lib.definitions.clear();
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.25, 1)));
    for (mxcsr, control) in [(0x1f80u32, 0x027fu16), (0x1fa0, 0x0e7f), (0x3fa0, 0x027f)] {
        let env = Env {
            mxcsr,
            x87_control: control,
            x87_ready: true,
        };
        assert_eq!(
            lib.value(&ram, env, OBJECT, E1),
            Err(Decline::Float),
            "{mxcsr:#x} {control:#x}"
        );
    }
    // A NaN input is off the exact path.
    ram.set32(BODY + 0xec, 0x7fc0_0000);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Err(Decline::Float));
    ram.set16(BODY + 0xc0, 0x200);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Err(Decline::Override));
    // Curve kinds 9 and 10 are the guest's.
    ram.set16(BODY + 0xc0, 0);
    ram.setf(BODY + 0xec, 0.25);
    let nine = blob(&mut ram, 1, 9, 0, [0, 0], [0.0, 1.0], &[]);
    export(&mut ram, RECORDS, 0, 0, 40, E1, 0, 0.0, 0, nine);
    lib.definitions.clear();
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Err(Decline::Curve));
}

#[test]
fn a_definition_is_decoded_once_and_again_when_it_changes() {
    let (mut ram, mut lib) = world();
    let identity = blob(&mut ram, 0, 0, 0, [0, 0], [0.0, 1.0], &[]);
    ram.setf(BODY + 0xec, 0.25);
    ram.setf(BODY + 0xf0, 0.5);
    exports(&mut ram, DEF, 1);
    export(&mut ram, RECORDS, 0, 0, 40, E1, 0, 0.0, 0, identity);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.25, 1)));
    // The copy is what answers: a changed record is not seen while the
    // count and table stay.
    export(&mut ram, RECORDS, 0, 0, 42, E1, 0, 0.0, 0, identity);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.25, 1)));
    assert_eq!(lib.decoded(), 1);
    // A new count is decoded again.
    exports(&mut ram, DEF, 2);
    export(&mut ram, RECORDS, 1, 0, 40, E3, 0, 0.0, 0, identity);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.5, 1)));
    assert_eq!(lib.decoded(), 1);
    // An export whose blob will not read declines only when it is used.
    export(&mut ram, RECORDS, 1, 0, 40, E3, 0, 0.0, 0, 0x00ff_0000);
    exports(&mut ram, DEF, 3);
    export(&mut ram, RECORDS, 2, 0, 40, E2, 0, 0.0, 0, identity);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.5, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, E3), Err(Decline::Fault));
}

#[test]
fn blob_lengths_cover_what_the_curve_reads() {
    // The furthest param of each kind, blended, is inside the copy: the
    // sweep above would decline as a curve fault otherwise. Here, the
    // lengths themselves.
    assert_eq!(blob_len(0, false), 0x0c);
    assert_eq!(blob_len(2, true), 0x24);
    assert_eq!(blob_len(3, true), 0x34);
    assert_eq!(blob_len(4, true), 0x44);
    assert_eq!(blob_len(5, true), 0xb4);
    assert_eq!(blob_len(7, false), 0x44);
    assert_eq!(blob_len(7, true), 0x74);
    assert_eq!(
        Decline::ALL.map(Decline::name),
        ["float", "override", "import", "curve", "fault", "depth"]
    );
}

/// No level answered and no export has the name.
const UNANSWERED: Answer = Answer { value: 0, al: 0, active: 0, xmm0: Some(0) };

/// The object as a weapon (type 2) with its body and definition zeroed
/// as far as `ff5f0` reads.
fn weapon_world() -> (Ram, Library) {
    let (mut ram, lib) = world();
    ram.zero(BODY, 0x300);
    ram.set32(BODY, 0xe000_0000 | DEF_TAG);
    ram.set32(BODY + 0x14, NONE);
    ram.set8(BODY + 0xaa, 2);
    ram.zero(DEF, 0x300);
    ram.set32(DEF + 0x68, RECORDS);
    (ram, lib)
}

#[test]
fn a_weapons_magazine_and_its_rounds_digits() {
    let (mut ram, mut lib) = weapon_world();
    let tenth = f32::from_bits(levels::TENTH);
    // No magazine: zero.
    assert_eq!(value(&mut lib, &ram, OBJECT, 124), Ok(level(0.0)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 160), Ok(level(0.0)));
    ram.set32(DEF + 0x2c0, 2);
    ram.set32(DEF + 0x2c4, 0xb000);
    ram.zero(0xb000, 0xc0);
    ram.set16(0xb000 + 0x0a, 40);
    ram.set16(BODY + 0x22c, 23);
    assert_eq!(value(&mut lib, &ram, OBJECT, 124), Ok(level(23.0 / 40.0)));
    // Magazine 1 holds no rounds at most: zero.
    assert_eq!(value(&mut lib, &ram, OBJECT, 122), Ok(level(0.0)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 160), Ok(level(2.0 * tenth)), "tens");
    assert_eq!(value(&mut lib, &ram, OBJECT, 151), Ok(level(3.0 * tenth)), "ones");
    // More than the most: clamped to 1.
    ram.set16(BODY + 0x22c, 50);
    assert_eq!(value(&mut lib, &ram, OBJECT, 124), Ok(level(1.0)));
}

#[test]
fn a_weapons_barrels_bits_and_body_floats() {
    let (mut ram, mut lib) = weapon_world();
    ram.set32(DEF + 0x2d0, 1);
    ram.setf(BODY + 0x1b8, 0.25);
    ram.setf(BODY + 0x1b4, 1.5);
    assert_eq!(value(&mut lib, &ram, OBJECT, 170), Ok(level(0.25)), "barrel 0 at +1b8");
    assert_eq!(value(&mut lib, &ram, OBJECT, 140), Ok(level(0.0)), "past the barrel count");
    assert_eq!(value(&mut lib, &ram, OBJECT, 130), Ok(level(1.0)), "barrel 0 at +1b4, clamped");
    // The aged barrel: zero unless its tick is at most one old.
    ram.set32(BODY + 0x248, 1233);
    assert_eq!(value(&mut lib, &ram, OBJECT, 120), Ok(level(1.0)));
    ram.set32(BODY + 0x248, 1200);
    assert_eq!(value(&mut lib, &ram, OBJECT, 120), Ok(level(0.0)));
    ram.set8(BODY + 0x16e, 2);
    assert_eq!(value(&mut lib, &ram, OBJECT, 138), Ok(level(1.0)), "+16e bit 1");
    assert_eq!(value(&mut lib, &ram, OBJECT, 149), Ok(level(0.0)), "+16e bit 2");
    ram.setf(BODY + 0x184, 0.375);
    assert_eq!(value(&mut lib, &ram, OBJECT, 102), Ok(level(0.375)));
    ram.set8(BODY + 0x175, 51);
    assert_eq!(value(&mut lib, &ram, OBJECT, 110), Ok(level(51.0 * (1.0 / 255.0))));
    // `10cf50`: +12c bit 0 set and bit 1 clear.
    assert_eq!(value(&mut lib, &ram, OBJECT, 100), Ok(level(0.0)));
    ram.set8(BODY + 0x12c, 1);
    assert_eq!(value(&mut lib, &ram, OBJECT, 100), Ok(level(1.0)));
    ram.set8(BODY + 0x12c, 3);
    assert_eq!(value(&mut lib, &ram, OBJECT, 100), Ok(level(0.0)));
    // A name the weapon does not know: no level answers.
    assert_eq!(value(&mut lib, &ram, OBJECT, 172), Ok(UNANSWERED));
}

#[test]
fn a_weapons_triggers_and_the_most_of_its_values() {
    let (mut ram, mut lib) = weapon_world();
    ram.set32(DEF + 0x2d0, 2);
    ram.setf(BODY + 0x1bc, 0.2);
    ram.setf(BODY + 0x1f0, 0.6);
    ram.set32(DEF + 0x2c8, 1);
    ram.set32(DEF + 0x2cc, 0xb100);
    ram.zero(0xb100, 0x40);
    ram.setf(0xb100 + 0x1c, 2.0);
    ram.setf(0xb100 + 0x28, 0.5);
    ram.set8(BODY + 0x20c, 1);
    ram.set16(BODY + 0x20e, 15);
    ram.setf(BODY + 0x180, 0.25);
    ram.setf(DEF + 0x164, 2.0);
    let trigger: f32 = 1.0 - 15.0 / 2.0 * (1.0f32 / 30.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 115), Ok(level(trigger)), "trigger 0");
    assert_eq!(value(&mut lib, &ram, OBJECT, 121), Ok(level(0.0)), "past the trigger count");
    assert_eq!(value(&mut lib, &ram, OBJECT, 171), Ok(level(0.6)), "the most: barrel 1");
    ram.setf(BODY + 0x180, 0.4);
    assert_eq!(value(&mut lib, &ram, OBJECT, 111), Ok(level(0.8)), "the most: the heat");
    // A trigger in state 2 counts f + (1 - f) x body +188.
    ram.set8(BODY + 0x20c, 2);
    ram.setf(BODY + 0x188, 1.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 111), Ok(level(1.0)));
    // The world's byte +82 makes it zero.
    ram.set8(WORLD + 0x82, 1);
    assert_eq!(value(&mut lib, &ram, OBJECT, 171), Ok(level(0.0)));
}

#[test]
fn a_weapons_multiplayer_value_is_zero_unless_it_needs_the_game_type() {
    let (mut ram, mut lib) = weapon_world();
    assert_eq!(value(&mut lib, &ram, OBJECT, 114), Ok(level(0.0)), "not multiplayer");
    ram.set32(GAME + 8, 2);
    ram.set32(GAME + 0x180, 0);
    ram.set16(DEF + 0x290, 1);
    assert_eq!(value(&mut lib, &ram, OBJECT, 123), Ok(level(0.0)), "game type not 9");
    ram.set32(GAME + 0x180, 9);
    assert_eq!(value(&mut lib, &ram, OBJECT, 116), Err(Decline::Import), "162b70 is the guest's");
    ram.set16(BODY + 0x17e, 0xffff);
    assert_eq!(value(&mut lib, &ram, OBJECT, 116), Ok(level(0.0)));
}

#[test]
fn a_crate_answers_through_its_physics_component() {
    let (mut ram, mut lib) = world();
    ram.set8(BODY + 0xaa, 3);
    ram.set32(BODY + 0xb4, NONE);
    assert_eq!(value(&mut lib, &ram, OBJECT, 200), Ok(UNANSWERED), "no component");
    let record = COMPONENT_DATA + 3 * 0xa0;
    ram.zero(record, 0xa0);
    ram.set32(BODY + 0xb4, 0x0005_0003);
    assert_eq!(value(&mut lib, &ram, OBJECT, 200), Ok(level(0.0)));
    ram.set32(record + 4, 0x2000);
    assert_eq!(value(&mut lib, &ram, OBJECT, 200), Ok(level(1.0)), "+4 bit 13");
    ram.set8(record + 0x1b, 51);
    ram.set8(record + 0x1a, 255);
    assert_eq!(value(&mut lib, &ram, OBJECT, 210), Ok(level(51.0 * (1.0 / 255.0))));
    assert_eq!(value(&mut lib, &ram, OBJECT, 211), Ok(level(255.0 * (1.0 / 255.0))));
    assert_eq!(value(&mut lib, &ram, OBJECT, 212), Ok(UNANSWERED));
    // The base level is still first.
    ram.setf(BODY + 0xf0, 0.5);
    assert_eq!(value(&mut lib, &ram, OBJECT, 42), Ok(base(0.5)));
}

/// The object as type `ty` (4: unit, 5: biped, 6: projectile, 7: device, 8:
/// vehicle: `[base, its level]`) with its body and definition zeroed as
/// far as the level reads them.
fn typed_world(ty: u8) -> (Ram, Library) {
    let (mut ram, lib) = world();
    ram.zero(BODY, 0x400);
    ram.set32(BODY, 0xe000_0000 | DEF_TAG);
    ram.set32(BODY + 0x14, NONE);
    ram.set32(BODY + 0x13c, NONE);
    ram.set8(BODY + 0xaa, ty);
    ram.zero(DEF, 0x400);
    ram.set32(DEF + 0x38, MODEL_TAG);
    ram.set32(DEF + 0x68, RECORDS);
    ram.zero(GROUP_DATA, 0x40);
    (ram, lib)
}

/// The level answered `name` with `want`, active when above zero.
fn answers(lib: &mut Library, ram: &Ram, name: u32, want: f32) {
    // Names below 100 are the base level's, which leaves its value in `xmm0`.
    let want = if name < 100 { base(want) } else { level(want) };
    assert_eq!(value(lib, ram, OBJECT, name), Ok(want), "name {name}");
}

#[test]
fn a_units_names_read_its_body_and_clamp() {
    let (mut ram, mut lib) = typed_world(4);
    for (name, off) in [(300, 0x1b8), (303, 0x2c4), (307, 0x208), (310, 0x264), (320, 0x2b0), (325, 0x25c), (326, 0x260)] {
        ram.setf(BODY + off, 0.5);
        answers(&mut lib, &ram, name, 0.5);
        ram.setf(BODY + off, 2.0);
        answers(&mut lib, &ram, name, 1.0);
        ram.setf(BODY + off, -1.0);
        answers(&mut lib, &ram, name, 0.0);
    }
    // A byte over 255.
    ram.set8(BODY + 0x243, 51);
    answers(&mut lib, &ram, 306, 51.0 * (1.0f32 / 255.0));
    ram.set8(BODY + 0x1f8, 255);
    answers(&mut lib, &ram, 311, (255.0f32 * (1.0 / 255.0)).min(1.0));
    // The flags: zero while body `+10a` bit 2 or `+134` bit 18 is set.
    answers(&mut lib, &ram, 304, 1.0);
    ram.set8(BODY + 0x10a, 4);
    answers(&mut lib, &ram, 304, 0.0);
    ram.set8(BODY + 0x10a, 0);
    ram.set32(BODY + 0x134, 1 << 18);
    answers(&mut lib, &ram, 304, 0.0);
    // One when `+248` is set, or `+134` bit 1.
    ram.set32(BODY + 0x134, 0);
    ram.set32(BODY + 0x248, NONE);
    answers(&mut lib, &ram, 308, 0.0);
    ram.set32(BODY + 0x134, 2);
    answers(&mut lib, &ram, 308, 1.0);
    ram.set32(BODY + 0x134, 0);
    ram.set32(BODY + 0x248, 5);
    answers(&mut lib, &ram, 308, 1.0);
    // One while `+24c` is set.
    answers(&mut lib, &ram, 309, 1.0);
    ram.set32(BODY + 0x24c, NONE);
    answers(&mut lib, &ram, 309, 0.0);
    // The base level is first, and a name no level knows is not answered.
    ram.setf(BODY + 0xf0, 0.5);
    answers(&mut lib, &ram, 42, 0.5);
    assert_eq!(value(&mut lib, &ram, OBJECT, UNKNOWN), Ok(UNANSWERED));
}

#[test]
fn a_units_import_fraction_follows_its_ramp() {
    let (mut ram, mut lib) = typed_world(4);
    answers(&mut lib, &ram, 302, 0.0);
    ram.setf(DEF + 0x1d4, 2.0);
    ram.setf(DEF + 0x1dc, 0.5);
    ram.setf(BODY + 0x334, 0.5);
    answers(&mut lib, &ram, 302, 0.25);
    // A rise not above the level: one.
    ram.setf(DEF + 0x1d4, 0.25);
    answers(&mut lib, &ram, 302, 1.0);
    // Held: the level less the hold over the fall, or nothing at or below
    // the hold.
    ram.setf(BODY + 0x338, 0.25);
    ram.setf(BODY + 0x334, 0.5);
    answers(&mut lib, &ram, 302, 0.5);
    ram.setf(BODY + 0x334, 0.25);
    answers(&mut lib, &ram, 302, 0.0);
}

#[test]
fn a_units_animation_ratio_is_the_guests_once_a_clip_plays() {
    let (mut ram, mut lib) = typed_world(4);
    let record = BODY + 0x100;
    ram.set16(BODY + 0x12a, 0x100);
    // Another kind of record: one, and its complement.
    answers(&mut lib, &ram, 301, 1.0);
    answers(&mut lib, &ram, 305, 0.0);
    // The two kinds the compares name, with no clip: zero, or one.
    ram.set32(record, NONE);
    ram.set32(record + 0x7c, 7);
    answers(&mut lib, &ram, 301, 0.0);
    answers(&mut lib, &ram, 305, 1.0);
    ram.set32(record + 0x7c, 8);
    answers(&mut lib, &ram, 301, 1.0);
    answers(&mut lib, &ram, 305, 0.0);
    // The record's word at `+6` as `ffff` is no clip either.
    ram.set32(record, 0);
    ram.set16(record + 6, 0xffff);
    answers(&mut lib, &ram, 301, 1.0);
    // A clip: `1c6e30`'s ratio, the record's position over the clip's
    // frames. The record names a graph (tag 9) whose element array is at
    // `+30`, the clip (`element << 16 | slot`) its element 2 in it.
    ram.set16(record + 6, 0);
    ram.set32(record + 0x7c, 7);
    const GRAPH_TAG: u32 = 9;
    const GRAPH: u32 = 0x6c00;
    const ELEMENTS: u32 = 0x6d00;
    ram.set32(TAG_ENTRIES + GRAPH_TAG * 16 + 8, GRAPH);
    ram.zero(GRAPH, 0x100);
    ram.set32(GRAPH + 0x30, ELEMENTS);
    ram.set16(ELEMENTS + 2 * 0x6c + 0x14, 20);
    ram.set32(record, 0xe000_0000 | GRAPH_TAG);
    ram.set32(record + 4, 2 << 16 | 0xffff);
    ram.setf(record + 0x1c, 5.0);
    answers(&mut lib, &ram, 301, 0.25);
    answers(&mut lib, &ram, 305, 0.75);
    // Past the end, before the start, and a clip with no frames.
    ram.setf(record + 0x1c, 40.0);
    answers(&mut lib, &ram, 301, 1.0);
    answers(&mut lib, &ram, 305, 0.0);
    ram.setf(record + 0x1c, -3.0);
    answers(&mut lib, &ram, 301, 0.0);
    answers(&mut lib, &ram, 305, 1.0);
    ram.setf(record + 0x1c, 5.0);
    ram.set16(ELEMENTS + 2 * 0x6c + 0x14, 0);
    answers(&mut lib, &ram, 301, 0.0);
    // A clip of a slot: the slot's parent graph holds the element. A slot
    // past the count has none.
    const PARENT_GRAPH_TAG: u32 = 10;
    const PARENT_GRAPH: u32 = 0x6e00;
    const PARENT_ELEMENTS: u32 = 0x6f00;
    ram.set16(ELEMENTS + 2 * 0x6c + 0x14, 20);
    ram.set32(TAG_ENTRIES + PARENT_GRAPH_TAG * 16 + 8, PARENT_GRAPH);
    ram.zero(PARENT_GRAPH, 0x100);
    ram.set32(PARENT_GRAPH + 0x30, PARENT_ELEMENTS);
    ram.set16(PARENT_ELEMENTS + 0x6c + 0x14, 10);
    ram.set32(GRAPH + 0x4c, 2);
    ram.set32(GRAPH + 0x50, 0x7100);
    ram.set32(0x7100 + 0x20 + 4, 0xe000_0000 | PARENT_GRAPH_TAG);
    ram.set32(record + 4, 1 << 16 | 1);
    answers(&mut lib, &ram, 301, 0.5);
    ram.set32(record + 4, 1 << 16 | 2);
    assert_eq!(value(&mut lib, &ram, OBJECT, 301), Err(Decline::Fault));
}

/// `bc970`'s names through the base level (`bcfa2`).
#[test]
fn the_emblem_names_read_the_bodys_flags_and_indices() {
    let (mut ram, mut lib) = world();
    let given = |v: f32, active: u8| Answer {
        value: v.to_bits(),
        al: active,
        active,
        xmm0: Some(v.to_bits()),
    };
    // Names: 71 the toggle, 41 active, 63 and 64 the indices, 83 and 84
    // the flags.
    ram.set8(BODY + 0x26, 0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 71), Ok(given(1.0, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 41), Ok(given(1.0, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 83), Ok(given(0.25, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 84), Ok(given(0.25, 1)));
    ram.set8(BODY + 0x26, 7);
    assert_eq!(value(&mut lib, &ram, OBJECT, 71), Ok(given(0.0, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 83), Ok(given(1.0, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 84), Ok(given(1.0, 1)));
    ram.set8(BODY + 0x26, 0x0a);
    assert_eq!(value(&mut lib, &ram, OBJECT, 71), Ok(given(1.0, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 83), Ok(given(1.0, 1)));
    assert_eq!(value(&mut lib, &ram, OBJECT, 84), Ok(given(0.25, 1)));
    // The indices: the byte times its scale.
    ram.set8(BODY + 0x24, 50);
    ram.set8(BODY + 0x25, 25);
    let fg = (50.0f32 * 0.01).to_bits();
    let bg = (25.0f32 * 0.02).to_bits();
    assert_eq!(
        value(&mut lib, &ram, OBJECT, 63),
        Ok(Answer { value: fg, al: 1, active: 1, xmm0: Some(fg) })
    );
    assert_eq!(
        value(&mut lib, &ram, OBJECT, 64),
        Ok(Answer { value: bg, al: 1, active: 1, xmm0: Some(bg) })
    );
    // A scenario with a zero `+10` word answers nothing while the body's
    // bit 3 is clear, the body's bit 3 overrides it.
    ram.set8(BODY + 0x26, 0x02);
    ram.set16(SCENARIO + 0x10, 0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 41), Ok(given(0.0, 0)));
    ram.set8(BODY + 0x26, 0x0a);
    assert_eq!(value(&mut lib, &ram, OBJECT, 41), Ok(given(1.0, 1)));
    // No scenario at all answers as with one.
    ram.set8(BODY + 0x26, 0x02);
    ram.set32(SCENARIO_PTR, 0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 41), Ok(given(1.0, 1)));
}

#[test]
fn a_units_held_weapon_answers_two_names() {
    let (mut ram, mut lib) = typed_world(4);
    // No weapon in hand (`ff`), then a null handle.
    ram.set8(BODY + 0x212, 0xff);
    assert_eq!(value(&mut lib, &ram, OBJECT, 312), Ok(UNANSWERED));
    ram.set8(BODY + 0x212, 0);
    ram.set32(BODY + 0x218, NONE);
    assert_eq!(value(&mut lib, &ram, OBJECT, 312), Ok(UNANSWERED));
    // The weapon's `ff7de` (`10cf50`) for the first name, `ff7c4` (body
    // `+18c`) for the second.
    ram.set32(BODY + 0x218, PARENT);
    answers(&mut lib, &ram, 312, 0.0);
    ram.set8(PARENT_BODY + 0x12c, 1);
    answers(&mut lib, &ram, 312, 1.0);
    ram.setf(PARENT_BODY + 0x18c, 0.75);
    answers(&mut lib, &ram, 313, 0.75);
    // The second slot.
    ram.set8(BODY + 0x212, 1);
    ram.set32(BODY + 0x21c, PARENT);
    ram.set32(BODY + 0x218, NONE);
    answers(&mut lib, &ram, 313, 0.75);
}

#[test]
fn a_bipeds_names() {
    let (mut ram, mut lib) = typed_world(5);
    answers(&mut lib, &ram, 400, 0.0);
    ram.set8(BODY + 0x3dc, 2);
    answers(&mut lib, &ram, 400, 1.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 401), Ok(UNANSWERED));
    ram.set8(BODY + 0x39d, 1);
    answers(&mut lib, &ram, 401, 1.0);
    // The speed over the definition's scale: none while the scale is not
    // above zero.
    assert_eq!(value(&mut lib, &ram, OBJECT, 402), Ok(UNANSWERED));
    ram.setf(DEF + 0x2dc, 26.0);
    for (at, v) in [(0x88, 3.0), (0x8c, 4.0), (0x90, 12.0)] {
        ram.setf(BODY + at, v);
    }
    answers(&mut lib, &ram, 402, 0.5);
    ram.setf(DEF + 0x2dc, 5.0);
    answers(&mut lib, &ram, 402, 1.0);
    // The x87 rounds each step to its precision control.
    ram.setf(DEF + 0x2dc, 2.0);
    for at in [0x88, 0x8c, 0x90] {
        ram.setf(BODY + at, 1.0);
    }
    answers(&mut lib, &ram, 402, (3.0f64.sqrt() / 2.0) as f32);
    let single = Env { x87_control: 0x007f, ..ENV };
    assert_eq!(lib.value(&ram, single, OBJECT, 402), Ok(level(3.0f32.sqrt() / 2.0)), "single precision");
    let extended = Env { x87_control: 0x037f, ..ENV };
    assert_eq!(lib.value(&ram, extended, OBJECT, 402), Err(Decline::Float));
    let unready = Env { x87_ready: false, ..ENV };
    assert_eq!(lib.value(&ram, unready, OBJECT, 402), Err(Decline::Float));
}

#[test]
fn a_projectiles_names_are_stored_as_they_are() {
    let (mut ram, mut lib) = typed_world(6);
    // `+168` over the definition's `+e0`: none while that is zero.
    answers(&mut lib, &ram, 450, 0.0);
    ram.setf(DEF + 0xe0, 4.0);
    ram.setf(BODY + 0x168, 1.0);
    answers(&mut lib, &ram, 450, 0.25);
    ram.setf(BODY + 0x168, 8.0);
    answers(&mut lib, &ram, 450, 2.0);
    // Flag bits 1 and 3.
    answers(&mut lib, &ram, 451, 0.0);
    answers(&mut lib, &ram, 453, 0.0);
    ram.set32(BODY + 0x12c, 0b1010);
    answers(&mut lib, &ram, 451, 1.0);
    answers(&mut lib, &ram, 453, 1.0);
    ram.setf(BODY + 0x158, 0.375);
    answers(&mut lib, &ram, 452, 0.375);
    // A zero definition limit, or flag bit 8: one.
    ram.set32(BODY + 0x12c, 0);
    answers(&mut lib, &ram, 454, 1.0);
    ram.setf(DEF + 0x17c, 1.0);
    ram.setf(DEF + 0x180, 1.0);
    ram.setf(DEF + 0x18c, 0.25);
    ram.setf(DEF + 0x194, 2.0);
    ram.setf(BODY + 0x168, 0.5);
    answers(&mut lib, &ram, 454, 0.5);
    ram.setf(BODY + 0x168, 2.0);
    answers(&mut lib, &ram, 454, 1.0);
    ram.setf(BODY + 0x168, 0.0);
    answers(&mut lib, &ram, 454, 0.0);
    ram.set32(BODY + 0x12c, 1 << 8);
    answers(&mut lib, &ram, 454, 1.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, UNKNOWN), Ok(UNANSWERED));
}

#[test]
fn a_devices_names() {
    let (mut ram, mut lib) = typed_world(7);
    // 500: one while body `+134` is zero; the type byte is 7, and with no
    // group that is all.
    answers(&mut lib, &ram, 500, 1.0);
    ram.setf(BODY + 0x134, 0.5);
    answers(&mut lib, &ram, 500, 0.0);
    // A group: its `+2` bits 0 and 1, or the flags `+1cc` bits 0, 2, 3.
    ram.set32(BODY + 0x13c, 2);
    answers(&mut lib, &ram, 500, 0.0);
    ram.set16(GROUP_DATA + 2 * 12 + 2, 3);
    answers(&mut lib, &ram, 500, 1.0);
    ram.set16(GROUP_DATA + 2 * 12 + 2, 1);
    ram.set32(BODY + 0x1cc, 4);
    answers(&mut lib, &ram, 500, 1.0);
    // Flag bit 4, or `+140` at one: nothing.
    ram.set32(BODY + 0x1cc, 0x14);
    answers(&mut lib, &ram, 500, 0.0);
    ram.set32(BODY + 0x1cc, 4);
    ram.setf(BODY + 0x140, 1.0);
    answers(&mut lib, &ram, 500, 0.0);
    ram.setf(BODY + 0x140, 0.25);
    // 501: one unless the threshold (0.5) is below `+140`.
    answers(&mut lib, &ram, 501, 1.0);
    ram.setf(BODY + 0x140, 0.75);
    answers(&mut lib, &ram, 501, 0.0);
    // 502 and 504: the fields.
    answers(&mut lib, &ram, 502, 0.5);
    answers(&mut lib, &ram, 504, 0.75);
    // 503: game seconds over the definition's `+10c`, times `+148`.
    answers(&mut lib, &ram, 503, 0.0);
    ram.setf(DEF + 0x10c, 2.0);
    ram.set16(BODY + 0x148, 30);
    answers(&mut lib, &ram, 503, (1.0f32 / 30.0 / 2.0) * 30.0);
    // 505: `|+138| / +c0`, zero when either is zero.
    answers(&mut lib, &ram, 505, 0.0);
    ram.setf(BODY + 0x138, -0.5);
    answers(&mut lib, &ram, 505, 0.0);
    ram.setf(DEF + 0xc0, 2.0);
    answers(&mut lib, &ram, 505, 0.25);
    // 506: `|+144|` over `+c8`, or over `|+164|` with flag bit 3 (and not
    // bit 5), zero below the floor.
    answers(&mut lib, &ram, 506, 0.0);
    ram.setf(BODY + 0x144, -0.5);
    ram.setf(DEF + 0xc8, 2.0);
    answers(&mut lib, &ram, 506, 0.25);
    ram.setf(DEF + 0xc8, 0.0001);
    answers(&mut lib, &ram, 506, 0.0);
    ram.set32(BODY + 0x12c, 8);
    ram.setf(BODY + 0x164, -2.0);
    answers(&mut lib, &ram, 506, 0.25);
    ram.setf(BODY + 0x164, 0.0001);
    answers(&mut lib, &ram, 506, 0.0);
    ram.set32(BODY + 0x12c, 0x28);
    ram.setf(BODY + 0x164, 2.0);
    answers(&mut lib, &ram, 506, 0.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, UNKNOWN), Ok(UNANSWERED));
}

/// Set the three-vector at `at`.
fn set_vec(ram: &mut Ram, at: u32, v: [f32; 3]) {
    for (i, x) in v.into_iter().enumerate() {
        ram.setf(at + 4 * i as u32, x);
    }
}

#[test]
fn a_vehicles_names_it_does_not_know_pass_on() {
    let (ram, mut lib) = typed_world(8);
    for name in [UNKNOWN, 630, 641, 644, 682, 684] {
        assert_eq!(value(&mut lib, &ram, OBJECT, name), Ok(UNANSWERED), "name {name}");
    }
}

#[test]
fn a_vehicles_ratios_divide_a_speed_by_a_limit() {
    let (mut ram, mut lib) = typed_world(8);
    // `body +a / def +b` (`f6ed7`, `f7642`, `f773e`, `f779b`): a limit at
    // the floor is zero.
    for (names, a, b) in [
        (&[608][..], 0x378, 0x264),
        (&[673], 0x368, 0x20c),
        (&[622], 0x36c, 0x20c),
        (&[623, 624, 627, 629], 0x360, 0x20c),
    ] {
        ram.setf(BODY + a, 0.5);
        ram.setf(DEF + b, 0.0);
        for &name in names {
            answers(&mut lib, &ram, name, 0.0);
        }
        ram.setf(DEF + b, 2.0);
        for &name in names {
            answers(&mut lib, &ram, name, 0.25);
        }
        ram.setf(BODY + a, 8.0);
        for &name in names {
            answers(&mut lib, &ram, name, 1.0);
        }
        ram.setf(BODY + a, -1.0);
        for &name in names {
            answers(&mut lib, &ram, name, 0.0);
        }
        ram.setf(BODY + a, 0.0);
    }
    // Body floats, clamped.
    for (name, a) in [(603, 0x370), (606, 0x374), (615, 0x3fc)] {
        ram.setf(BODY + a, 0.5);
        answers(&mut lib, &ram, name, 0.5);
        ram.setf(BODY + a, 3.0);
        answers(&mut lib, &ram, name, 1.0);
        ram.setf(BODY + a, 0.0);
    }
}

#[test]
fn a_vehicles_speeds_over_its_limits() {
    let (mut ram, mut lib) = typed_world(8);
    // `|def +1f4|` 2, `|def +1f8|` 4: limit 0 is 2, limit 2 is 4.
    ram.setf(DEF + 0x1f4, -2.0);
    ram.setf(DEF + 0x1f8, 4.0);
    ram.setf(DEF + 0x22c, 1.0);
    ram.setf(DEF + 0x230, -8.0);
    ram.setf(DEF + 0x204, -4.0);
    ram.setf(DEF + 0x208, 2.0);
    // `|body +354|` over limit 2 (`f732a`, `f7835`).
    ram.setf(BODY + 0x354, -1.0);
    for name in [616, 625, 626, 680, 683] {
        answers(&mut lib, &ram, name, 0.25);
    }
    // `|body +35c|` over `|def +204| * 2` (`f6e3f`), `|def +208| * 2`
    // (`f6ea3`), and the larger of the two (`f72af`).
    ram.setf(BODY + 0x35c, -2.0);
    answers(&mut lib, &ram, 602, 0.25);
    answers(&mut lib, &ram, 640, 0.5);
    answers(&mut lib, &ram, 650, 0.25);
    // `|body +358|` over `|def +22c|` (`f6e75`), `|def +230|` (`f6ef6`),
    // and the larger of the two (`f74a2`).
    ram.setf(BODY + 0x358, 2.0);
    answers(&mut lib, &ram, 643, 1.0);
    answers(&mut lib, &ram, 609, 0.25);
    answers(&mut lib, &ram, 660, 0.25);
    // `f7655`: the larger of the speed over limit 2 and `|body +358|` over
    // the second pair.
    answers(&mut lib, &ram, 670, 0.25);
    ram.setf(BODY + 0x354, 3.0);
    answers(&mut lib, &ram, 670, 0.75);
    // The sum and difference of the two speeds (`f7751`, `f7718`).
    ram.setf(BODY + 0x354, 1.0);
    ram.setf(BODY + 0x35c, 2.0);
    answers(&mut lib, &ram, 617, 0.75);
    answers(&mut lib, &ram, 621, 0.25);
    // `f71e2`: the positive part of `body +354` over limit 0.
    answers(&mut lib, &ram, 610, 0.5);
    ram.setf(BODY + 0x354, -1.0);
    answers(&mut lib, &ram, 610, 0.0);
    // `f7380`: the negative part over `|def +1f8|`, nothing without one.
    answers(&mut lib, &ram, 600, 0.25);
    ram.setf(BODY + 0x354, 1.0);
    answers(&mut lib, &ram, 600, 0.0);
    ram.setf(BODY + 0x354, -1.0);
    ram.setf(DEF + 0x1f8, 0.0);
    answers(&mut lib, &ram, 600, 0.0);
    ram.setf(DEF + 0x1f8, 4.0);
    // `f6f24`: `|body +90 * +84 + +8c * +80 + +7c * +88|` over limit 2.
    set_vec(&mut ram, BODY + 0x7c, [1.0, 1.0, 1.0]);
    set_vec(&mut ram, BODY + 0x88, [0.5, 0.0, 0.0]);
    ram.setf(BODY + 0x90, 0.0);
    answers(&mut lib, &ram, 601, 0.125);
}

#[test]
fn a_vehicles_vector_speeds() {
    let (mut ram, mut lib) = typed_world(8);
    ram.setf(DEF + 0x1f4, 2.0);
    set_vec(&mut ram, BODY + 0x88, [3.0, 4.0, 0.0]);
    // The length of body `+88` over the larger of `|def +1f4|` and `|def
    // +1f8|`: always (`f702b`), with a bit of body `+4` (`f742f`), with
    // body `+34f` (`f74f8`).
    ram.setf(DEF + 0x1f8, 8.0);
    answers(&mut lib, &ram, 611, 0.625);
    answers(&mut lib, &ram, 663, 0.0);
    answers(&mut lib, &ram, 619, 0.0);
    ram.set8(BODY + 4, 4);
    ram.set8(BODY + 0x34f, 1);
    answers(&mut lib, &ram, 663, 0.625);
    answers(&mut lib, &ram, 619, 0.625);
    // `f77ae`: `(length / |def +1f4| * body +374 - [4407b8]) / [f77af]`.
    ram.setf(BODY + 0x374, 0.5);
    answers(&mut lib, &ram, 628, 0.1875);
    // `f7576`: `|body +78 * +90 + +74 * +8c + +88 * +70|` over the larger
    // of `|def +1f4|` and `|def +1f8|`.
    set_vec(&mut ram, BODY + 0x70, [1.0, 2.0, 3.0]);
    set_vec(&mut ram, BODY + 0x88, [1.0, 0.0, 0.0]);
    ram.setf(BODY + 0x90, 2.0);
    // 3 * 2 + 0 + 1 * 1 = 7.
    answers(&mut lib, &ram, 620, 0.875);
    // `f723d`: the cross product of body `+70` and `+7c`, dotted with
    // body `+88`, over limit 2.
    set_vec(&mut ram, BODY + 0x70, [1.0, 0.0, 0.0]);
    set_vec(&mut ram, BODY + 0x7c, [0.0, 1.0, 0.0]);
    set_vec(&mut ram, BODY + 0x88, [0.0, 0.0, 2.0]);
    answers(&mut lib, &ram, 653, 0.25);
    // `f75e5`: the part of body `+88` across body `+70`, its length over
    // `[f75fb]`, squared.
    set_vec(&mut ram, BODY + 0x88, [1.0, 0.15, 0.0]);
    answers(&mut lib, &ram, 618, 0.25);
}

#[test]
fn a_vehicles_flags() {
    let (mut ram, mut lib) = typed_world(8);
    // `f6dca`: one while body `+148` bit 1 or body `+348` bit 5 is set,
    // or the hold of `f5d70`.
    answers(&mut lib, &ram, 604, 0.0);
    ram.set8(BODY + 0x148, 2);
    answers(&mut lib, &ram, 604, 1.0);
    ram.set8(BODY + 0x148, 0);
    ram.set8(BODY + 0x348, 0x20);
    answers(&mut lib, &ram, 604, 1.0);
    ram.set8(BODY + 0x348, 0);
    // `f5d70`: the byte at body `+384` in seconds of the tick is below
    // `[45dbbc]` (a half).
    ram.set8(BODY + 0x384, 3);
    ram.setf(CLOCK + 4, 0.125);
    answers(&mut lib, &ram, 604, 1.0);
    ram.setf(CLOCK + 4, 0.25);
    answers(&mut lib, &ram, 604, 0.0);
    // `f6e15`: bit `0x32` of the block body `+346` offsets to.
    ram.set16(BODY + 0x346, 0x20);
    answers(&mut lib, &ram, 607, 0.0);
    ram.set32(BODY + 0x28, 1 << 18);
    answers(&mut lib, &ram, 607, 1.0);
    // `f6da6`: one with body `+148` bit 12; else the unit's import
    // fraction.
    answers(&mut lib, &ram, 605, 0.0);
    ram.setf(DEF + 0x1d4, 2.0);
    ram.setf(BODY + 0x334, 1.0);
    answers(&mut lib, &ram, 605, 0.5);
    ram.set32(BODY + 0x148, 0x1000);
    answers(&mut lib, &ram, 605, 1.0);
}

#[test]
fn a_vehicles_blend_is_active_at_any_value() {
    let (mut ram, mut lib) = typed_world(8);
    let always = |v: f32| Answer { value: v.to_bits(), al: 1, active: 1, xmm0: None };
    ram.setf(DEF + 0x264, 4.0);
    ram.setf(BODY + 0x378, 1.0);
    // A definition kind of 0 or 1: `body +378 / def +264`.
    ram.set16(DEF + 0x1f0, 1);
    assert_eq!(value(&mut lib, &ram, OBJECT, 613), Ok(always(0.25)));
    // The gated name answers nothing while body `+25c` is not above zero.
    assert_eq!(value(&mut lib, &ram, OBJECT, 612), Ok(level(0.0)));
    ram.setf(BODY + 0x25c, 1.0);
    assert_eq!(value(&mut lib, &ram, OBJECT, 612), Ok(always(0.25)));
    // Another kind: the two ratios, weighted by body `+34c`.
    ram.set16(DEF + 0x1f0, 5);
    ram.setf(DEF + 0x1f4, 2.0);
    ram.setf(DEF + 0x1f8, 4.0);
    set_vec(&mut ram, BODY + 0x70, [2.0, 0.0, 0.0]);
    set_vec(&mut ram, BODY + 0x88, [1.0, 0.0, 0.0]);
    ram.setf(BODY + 0x354, 1.5);
    // Weight (0 * 0.25 + 1) * 0.5: half the first (2 / 4) and half the
    // second (1.5 / 2).
    assert_eq!(value(&mut lib, &ram, OBJECT, 613), Ok(always(0.625)));
    // Held (bit 7 of body `+348`): the other vector and speed.
    ram.set16(BODY + 0x348, 0x80);
    set_vec(&mut ram, BODY + 0x3f0, [4.0, 0.0, 0.0]);
    ram.setf(BODY + 0x3dc, 2.0);
    // First: 2 * 4 / 4 clamps to 1; second: 2 / 2 is 1.
    assert_eq!(value(&mut lib, &ram, OBJECT, 613), Ok(always(1.0)));
    // Nothing at all is still active.
    ram.set16(BODY + 0x348, 0);
    ram.setf(BODY + 0x354, 0.0);
    set_vec(&mut ram, BODY + 0x70, [0.0, 0.0, 0.0]);
    assert_eq!(value(&mut lib, &ram, OBJECT, 613), Ok(always(0.0)));
}

#[test]
fn a_vehicles_mean_and_mark() {
    let (mut ram, mut lib) = typed_world(8);
    ram.setf(DEF + 0x22c, 1.0);
    ram.setf(DEF + 0x230, 2.0);
    ram.setf(DEF + 0x264, 4.0);
    ram.setf(BODY + 0x358, -1.0);
    ram.setf(BODY + 0x378, 1.0);
    // The mean of `|body +358|` over the larger of the two and `body +378`
    // over `def +264`: (0.5 + 0.25) * 0.5.
    answers(&mut lib, &ram, 614, 0.375);
    // A mark of `fe` or `ff`: nothing.
    ram.set8(BODY + 0x38b, 0xfe);
    answers(&mut lib, &ram, 614, 0.0);
    ram.set8(BODY + 0x38b, 0xff);
    answers(&mut lib, &ram, 614, 0.0);
}

const SCRIPTS: u32 = 0x7_0000;

/// One script variable row (`10aac0`'s table).
#[allow(clippy::too_many_arguments)]
fn script_row(ram: &mut Ram, row: u32, handle: u32, name: u32, start: f32, end: f32, tick: u32, length: u32) {
    ram.set32(SCRIPT_VARIABLES, SCRIPTS);
    let at = SCRIPTS + row * 0x14;
    ram.set32(at, name);
    ram.setf(at + 4, start);
    ram.setf(at + 8, end);
    ram.set32(at + 0xc, tick);
    ram.set32(at + 0x10, length);
    ram.set32(SCRIPTS + 0x280 + row * 4, handle);
}

#[test]
fn a_scripted_override_answers_from_the_script_variable_table() {
    let (mut ram, mut lib) = world();
    for row in 0..32 {
        ram.set32(SCRIPTS + 0x280 + row * 4, NONE);
    }
    ram.set16(BODY + 0xc0, 0x200);
    let scripted = |lib: &mut Library, ram: &Ram, name| lib.value_scripted(ram, ENV, OBJECT, name);
    // Halfway through 10 ticks from 1.0 to 3.0 (the clock is at 1234).
    script_row(&mut ram, 0, OBJECT, 77, 1.0, 3.0, 1229, 10);
    assert_eq!(
        scripted(&mut lib, &ram, 77),
        Ok(Answer { value: 2.0f32.to_bits(), al: 1, active: 0, xmm0: None })
    );
    // The retail-facing entry still declines.
    assert_eq!(value(&mut lib, &ram, OBJECT, 77), Err(Decline::Override));
    // Past its length, or a zero length, the end value holds.
    script_row(&mut ram, 0, OBJECT, 77, 1.0, 3.0, 1229, 5);
    assert_eq!(scripted(&mut lib, &ram, 77).map(|a| a.value), Ok(3.0f32.to_bits()));
    script_row(&mut ram, 0, OBJECT, 77, 1.0, 3.0, 1229, 0);
    assert_eq!(scripted(&mut lib, &ram, 77).map(|a| a.value), Ok(3.0f32.to_bits()));
    // Another object's row is not this object's: the call goes on to the
    // built-in names, 0 being 1.0.
    script_row(&mut ram, 0, PARENT, 77, 1.0, 3.0, 1229, 10);
    assert_eq!(scripted(&mut lib, &ram, 77).map(|a| a.al), Ok(0));
    assert_eq!(scripted(&mut lib, &ram, 0).map(|a| a.value), Ok(1.0f32.to_bits()));
}

/// A marked export a registered game claims is the game's: decoded once
/// with its definition, evaluated through a host that reads the object's
/// imports, its other exports and a state kept per object. The other
/// exports stay Halo 2's.
#[test]
fn a_marked_export_is_the_registered_games() {
    use crate::functions::native::{self, Host, NativeFunction, NativeFunctions, Natives, Output};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    /// Export 1's input plus export 0, counting its calls in the state.
    struct Sum;
    impl NativeFunction for Sum {
        fn value(&self, host: &mut dyn Host) -> Result<Output, Decline> {
            let x = host.import(1)? + host.export(0)?.value;
            let mut s = host.state();
            s.outputs[0] += 1.0;
            host.set_state(s);
            Ok(Output { value: x, active: true })
        }
    }
    struct Game(Arc<AtomicUsize>);
    impl NativeFunctions for Game {
        fn name(&self) -> &'static str {
            "test"
        }
        fn decode(&self, data: &[u8]) -> Option<Arc<dyn NativeFunction>> {
            (data.first() == Some(&0xab)).then(|| {
                self.0.fetch_add(1, Relaxed);
                Arc::new(Sum) as Arc<dyn NativeFunction>
            })
        }
    }

    let (mut ram, mut lib) = world();
    let decodes = Arc::new(AtomicUsize::new(0));
    let mut natives = Natives::default();
    natives.register(Arc::new(Game(decodes.clone())));
    lib.natives = natives;
    let identity = blob(&mut ram, 0, 0, 0, [0, 0], [0.0, 1.0], &[]);
    let mark = blob(&mut ram, 1, 0xab, 0, [0, 0], [0.0, 0.0], &[]);
    ram.setf(BODY + 0xec, 0.25);
    exports(&mut ram, DEF, 2);
    export(&mut ram, RECORDS, 0, 0, 40, E2, 0, 0.0, 0, identity);
    export(&mut ram, RECORDS, 1, native::NATIVE, 40, E1, 0, 0.0, 0, mark);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.5, 1)));
    assert!(lib.native_answered());
    assert_eq!(value(&mut lib, &ram, OBJECT, E2), Ok(found(0.25, 1)));
    assert!(!lib.native_answered());
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(0.5, 1)));
    assert_eq!(decodes.load(Relaxed), 1);
    assert_eq!(lib.states[&OBJECT].outputs[0], 2.0);
    // It does not ask for every tick: the tick's close has nothing to do.
    assert_eq!((lib.ticking(), lib.tick(&ram, ENV)), (0, 0));
}

/// A native export that asks to step every tick is evaluated by
/// `Library::tick` from its first answer on, read or not; an object that
/// no longer answers leaves the set.
#[test]
fn an_every_tick_export_runs_at_each_tick_close() {
    use crate::functions::native::{self, Host, NativeFunction, NativeFunctions, Natives, Output};
    use std::sync::Arc;

    /// Counts its calls in the state.
    struct Step;
    impl NativeFunction for Step {
        fn value(&self, host: &mut dyn Host) -> Result<Output, Decline> {
            let mut s = host.state();
            s.outputs[0] += 1.0;
            host.set_state(s);
            Ok(Output { value: s.outputs[0], active: true })
        }
        fn every_tick(&self) -> bool {
            true
        }
    }
    struct Game;
    impl NativeFunctions for Game {
        fn name(&self) -> &'static str {
            "ticking"
        }
        fn decode(&self, data: &[u8]) -> Option<Arc<dyn NativeFunction>> {
            (data.first() == Some(&0xac)).then(|| Arc::new(Step) as Arc<dyn NativeFunction>)
        }
    }

    let (mut ram, mut lib) = world();
    live_headers(&mut ram);
    let mut natives = Natives::default();
    natives.register(Arc::new(Game));
    lib.natives = natives;
    let mark = blob(&mut ram, 1, 0xac, 0, [0, 0], [0.0, 0.0], &[]);
    exports(&mut ram, DEF, 1);
    export(&mut ram, RECORDS, 0, native::NATIVE, 40, E1, 0, 0.0, 0, mark);
    // Not read yet: nothing to step.
    assert_eq!(lib.tick(&ram, ENV), 0);
    assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(1.0, 1)));
    assert_eq!(lib.ticking(), 1);
    for n in 2..5 {
        assert_eq!(lib.tick(&ram, ENV), 1);
        assert_eq!(lib.states[&OBJECT].outputs[0], n as f32);
    }
    // A handle whose slot holds no object is dropped.
    lib.ticking.insert(0x1234_0005, E1);
    assert_eq!(lib.tick(&ram, ENV), 1);
    assert_eq!(lib.ticking(), 1);
}

/// The objects pool's bookkeeping [`Library::live`] reads: the high-water
/// mark past slot 2, and slots 1 and 2 holding [`OBJECT`] and [`PARENT`].
fn live_headers(ram: &mut Ram) {
    ram.set32(POOL + 0x38, 3);
    ram.set16(HEADERS + 12, (OBJECT >> 16) as u16);
    ram.set16(HEADERS + 2 * 12, (PARENT >> 16) as u16);
}

/// Guest memory as a Rust handler on a guest thread reads it: an unmapped
/// address reads as 0 (a gap), and each such read is recorded.
struct Guest<'a>(&'a Ram, std::cell::RefCell<Vec<u32>>);

impl Memory for Guest<'_> {
    fn u32(&self, at: u32) -> Option<u32> {
        Some(self.0.u32(at).unwrap_or_else(|| {
            self.1.borrow_mut().push(at);
            0
        }))
    }
    fn u16(&self, at: u32) -> Option<u16> {
        Some(self.0.u16(at).unwrap_or_else(|| {
            self.1.borrow_mut().push(at);
            0
        }))
    }
    fn u8(&self, at: u32) -> Option<u8> {
        Some(self.0.u8(at).unwrap_or_else(|| {
            self.1.borrow_mut().push(at);
            0
        }))
    }
}

/// An object deleted after its every-tick export answered (its slot freed:
/// salt and body zero, as a10's do) leaves `Library::tick`'s set with its
/// state, unevaluated: no read through its null body (retail's `bab40` has
/// no salt check, as its callers hold live handles). So does one whose slot
/// another object took (a new salt).
#[test]
fn a_deleted_object_leaves_the_tick_unevaluated() {
    use crate::functions::native::{self, Host, NativeFunction, NativeFunctions, Natives, Output};
    use std::sync::Arc;

    struct Step;
    impl NativeFunction for Step {
        fn value(&self, host: &mut dyn Host) -> Result<Output, Decline> {
            let mut s = host.state();
            s.outputs[0] += 1.0;
            host.set_state(s);
            Ok(Output { value: s.outputs[0], active: true })
        }
        fn every_tick(&self) -> bool {
            true
        }
    }
    struct Game;
    impl NativeFunctions for Game {
        fn name(&self) -> &'static str {
            "ticking"
        }
        fn decode(&self, data: &[u8]) -> Option<Arc<dyn NativeFunction>> {
            (data.first() == Some(&0xac)).then(|| Arc::new(Step) as Arc<dyn NativeFunction>)
        }
    }

    for reuse in [false, true] {
        let (mut ram, mut lib) = world();
        live_headers(&mut ram);
        let mut natives = Natives::default();
        natives.register(Arc::new(Game));
        lib.natives = natives;
        let mark = blob(&mut ram, 1, 0xac, 0, [0, 0], [0.0, 0.0], &[]);
        exports(&mut ram, DEF, 1);
        export(&mut ram, RECORDS, 0, native::NATIVE, 40, E1, 0, 0.0, 0, mark);
        assert_eq!(value(&mut lib, &ram, OBJECT, E1), Ok(found(1.0, 1)));
        assert!(lib.live(&ram, OBJECT));
        assert_eq!(lib.tick(&ram, ENV), 1);
        if reuse {
            // Another object in the slot: a new salt, a live body.
            ram.set16(HEADERS + 12, 0xabd0);
        } else {
            ram.set16(HEADERS + 12, 0);
            ram.set32(HEADERS + 12 + 8, 0);
        }
        assert!(!lib.live(&ram, OBJECT));
        let guest = Guest(&ram, Default::default());
        assert_eq!(lib.tick(&guest, ENV), 0);
        assert_eq!(guest.1.borrow().as_slice(), &[] as &[u32], "reuse {reuse}");
        assert_eq!(lib.ticking(), 0);
        assert!(!lib.states.contains_key(&OBJECT));
    }
}

/// [`Library::live`] is the pool's `datum_try_and_get` test: none, an index
/// at or past the high-water mark, a salt that differs or is zero, and a
/// null body are not live.
#[test]
fn live_tests_the_handle_as_datum_try_and_get() {
    let (mut ram, lib) = world();
    live_headers(&mut ram);
    assert!(lib.live(&ram, OBJECT));
    assert!(lib.live(&ram, PARENT));
    assert!(!lib.live(&ram, NONE));
    assert!(!lib.live(&ram, OBJECT ^ 0x0001_0000));
    assert!(!lib.live(&ram, 0xabcd_0003));
    ram.set32(POOL + 0x38, 2);
    assert!(!lib.live(&ram, PARENT));
    ram.set32(POOL + 0x38, 3);
    ram.set32(HEADERS + 12 + 8, 0);
    assert!(!lib.live(&ram, OBJECT));
    ram.set16(HEADERS + 2 * 12, 0);
    assert!(!lib.live(&ram, PARENT & 0xffff));
}
