//! The typed early-mover record against the lifted `109660` on one memory
//! and one set of stub callees (`crate::lifted_diff`).

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
const MODEL: u32 = 0x0060_2900;
const SHAPES: u32 = 0x0060_2a00;
const SHAPE_ARRAY: u32 = 0x0060_3000;
const COMPONENTS: u32 = 0x0060_4000;
const COMPONENT_DATA: u32 = 0x0060_4100;
const RIGID: u32 = 0x0060_5000;
const SHAPE_LISTS: u32 = 0x0060_5400;
const BODIES: u32 = 0x0060_5800;
const STATES: u32 = 0x0060_6000;
const BLOCK: u32 = 0x0060_7000;
const ZERO_VECTOR: u32 = 0x0060_7800;
const OBJECT: u32 = 0xe200_0001;
const NONE: u32 = u32::MAX;
const INDEX: u32 = 2;
const RECORD_AT: u32 = BLOCK + INDEX * 0xe8;
/// The component the body names (index 3).
const COMPONENT: u32 = COMPONENT_DATA + 3 * 0xa0;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect()
}

/// One rigid body: its shape bytes, and whether it is static.
#[derive(Clone)]
struct Rigid {
    shapes: Vec<i8>,
    count: i32,
    fixed: u8,
}

/// What a case varies.
#[derive(Clone)]
struct Scene {
    /// The body's `+b4`.
    component: u32,
    /// The physics model's shape tag.
    shape_tag: u32,
    default_body: u8,
    count: i32,
    rigid: Vec<Rigid>,
    /// Shape flag bytes, indexed by shape.
    flags: Vec<u8>,
    written: u8,
    previous_valid: u8,
}

fn rigid(shapes: &[i8], fixed: u8) -> Rigid {
    Rigid { shapes: shapes.to_vec(), count: shapes.len() as i32, fixed }
}

impl Scene {
    fn new() -> Self {
        Scene {
            component: 3,
            shape_tag: 0xe142_0042,
            default_body: 0xff,
            count: 2,
            rigid: vec![rigid(&[0, 1], 0), rigid(&[1, 2], 0)],
            flags: vec![0, 0, 0x10, 0x20],
            written: 0,
            previous_valid: 0,
        }
    }
}

fn record(s: &Scene) -> Vec<u8> {
    let mut r = MoverRecord::default();
    r.set_previous_centre([0.1, 0.2, 0.3]);
    r.set_centre([1.1, 1.2, 1.3]);
    r.set_previous_linear([2.1, 2.2, 2.3]);
    r.set_linear([3.1, 3.2, 3.3]);
    r.set_previous_angular([4.1, 4.2, 4.3]);
    r.set_angular([5.1, 5.2, 5.3]);
    r.set_previous_transform(std::array::from_fn(|i| 6.0 + i as f32 * 0.25));
    r.set_transform(std::array::from_fn(|i| 7.0 + i as f32 * 0.125));
    r.set_delta_scale(1.5);
    r.set_forward([0.6, 0.8, 0.0]);
    r.set_left([0.0, 0.0, 1.0]);
    r.set_up([0.3, 0.5, 0.9]);
    r.set_delta_position([9.0, 8.0, 7.0]);
    r.set_previous_valid(s.previous_valid);
    r.set_written(s.written);
    r.to_retail()
}

fn writes(s: &Scene) -> Vec<(u32, Vec<u8>)> {
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (BODY, le(0x1234_0007)),
        (BODY + 0xb4, le(s.component)),
        (TAGS + 7 * 16 + 8, le(DEFINITION)),
        // Definition (tag 7) -> physics model (tag 0x40) -> shapes (0x42).
        (DEFINITION + 0x38, le(0xe140_0040)),
        (TAGS + 0x40 * 16 + 8, le(MODEL)),
        (MODEL + 0x24, le(s.shape_tag)),
        (TAGS + 0x42 * 16 + 8, le(SHAPES)),
        (SHAPES + 0x3c, le(SHAPE_ARRAY)),
        (points::PHYSICS_COMPONENTS.base, le(COMPONENTS)),
        (COMPONENTS + DATA, le(COMPONENT_DATA)),
        (COMPONENT + 0x18, vec![s.default_body]),
        (COMPONENT + 0x70, le(RIGID)),
        (COMPONENT + 0x74, le(s.count as u32)),
        (RECORDS, le(BLOCK)),
        (RECORD_AT, record(s)),
        (ZERO, le(ZERO_VECTOR)),
        (ZERO_VECTOR, floats(&[0.5, -0.5, 0.25])),
    ];
    for (k, f) in s.flags.iter().enumerate() {
        w.push((SHAPE_ARRAY + 0x90 * k as u32 + 0x18, vec![*f]));
    }
    for (i, r) in s.rigid.iter().enumerate() {
        let i = i as u32;
        let entry = RIGID + 0x60 * i;
        w.push((entry + 0x40, le(BODIES + 0x80 * i)));
        w.push((entry + 0x48, le(SHAPE_LISTS + 0x10 * i)));
        w.push((entry + 0x4c, le(r.count as u32)));
        if !r.shapes.is_empty() {
            w.push((SHAPE_LISTS + 0x10 * i, r.shapes.iter().map(|b| *b as u8).collect()));
        }
        w.push((BODIES + 0x80 * i + 0x3c, le(STATES + 0x100 * i)));
        w.push((BODIES + 0x80 * i + 0x40, vec![r.fixed]));
        let state = STATES + 0x100 * i;
        let k = i as f32;
        w.push((state + 0x40, floats(&[1.0 + k, 2.0 + k, 3.0 + k])));
        w.push((state + 0x50, floats(&[4.0 + k, 5.0 + k, 6.0 + k])));
        w.push((state + 0x70, floats(&[7.0 + k, 8.0 + k, 9.0 + k])));
    }
    w
}

const STUBS: [Stub; 4] = [
    Stub::new(BODY_TRANSFORM, 0, 0, 0x1111_1111),
    Stub::new(INVERSE, 0, 0, 0x2222_2222),
    Stub::new(points::OBJECT_TRANSFORM_COMPOSE.base, 1, 4, 0x3333_3333),
    Stub::new(NORMALISE, 0, 0, 0x4444_4444),
];

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(update_entry(cx))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    let flagged = |s: Scene| Scene { flags: vec![0, 0, 0x10, 0x20], ..s };
    let unflagged = || Scene { flags: vec![0; 4], ..base() };
    vec![
        ("no component", Scene { component: NONE, written: 1, previous_valid: 1, ..base() }),
        ("no shape definition", Scene { shape_tag: NONE, written: 1, previous_valid: 1, ..base() }),
        ("a flagged shape, nothing written", flagged(base())),
        ("a flagged shape, written", Scene { written: 1, ..base() }),
        ("a flagged shape, previous only", Scene { previous_valid: 1, ..base() }),
        ("a flagged shape, written and previous", Scene { written: 1, previous_valid: 1, ..base() }),
        ("the default body in range, no flag", Scene { default_body: 1, ..unflagged() }),
        ("the default body in range, no flag, previous", Scene { default_body: 1, previous_valid: 1, ..unflagged() }),
        ("the default body zero", Scene { default_body: 0, previous_valid: 1, ..unflagged() }),
        ("the default body out of range", Scene { default_body: 2, ..unflagged() }),
        ("the default body negative", Scene { default_body: 0x80, ..unflagged() }),
        ("no default body, no flag", unflagged()),
        ("the flag beats the default", Scene { default_body: 0, previous_valid: 1, ..base() }),
        ("the first rigid body is flagged", Scene { flags: vec![0x10, 0, 0, 0], previous_valid: 1, ..base() }),
        ("only the second shape of the first is flagged", Scene { rigid: vec![rigid(&[0, 2], 0), rigid(&[1], 0)], previous_valid: 1, ..base() }),
        ("a flag among other bits", Scene { flags: vec![0x2f, 0xe0, 0x1f, 0], rigid: vec![rigid(&[1], 0), rigid(&[0, 2], 0)], previous_valid: 1, ..base() }),
        ("a rigid body with no shapes, then one", Scene { rigid: vec![rigid(&[], 0), rigid(&[2], 0)], previous_valid: 1, ..base() }),
        ("a rigid body with a negative shape count", Scene {
            rigid: vec![Rigid { shapes: vec![2], count: -1, fixed: 0 }, rigid(&[2], 0)],
            previous_valid: 1,
            ..base()
        }),
        ("no rigid bodies", Scene { count: 0, rigid: vec![], default_body: 0, ..base() }),
        ("a negative rigid body count", Scene { count: -2, rigid: vec![], default_body: 0, ..base() }),
        ("a static picked body, previous", Scene { rigid: vec![rigid(&[2], 1), rigid(&[0], 0)], previous_valid: 1, ..base() }),
        ("a static picked body, none previous", Scene { rigid: vec![rigid(&[2], 1), rigid(&[0], 0)], ..base() }),
        ("a moving picked body, none previous", Scene { rigid: vec![rigid(&[2], 0), rigid(&[0], 0)], ..base() }),
        ("a static body of value two", Scene { rigid: vec![rigid(&[2], 2), rigid(&[0], 0)], written: 1, ..base() }),
        ("the second body picked, static, written", Scene { rigid: vec![rigid(&[0], 0), rigid(&[2], 1)], written: 1, ..base() }),
    ]
}

#[test]
fn the_typed_update_matches_the_lifted_one() {
    for (name, s) in scenes() {
        let w = writes(&s);
        let case = Case {
            point: points::OBJECT_EARLY_MOVER_RECORD.base,
            writes: &w,
            regs: Regs { eax: OBJECT, ecx: INDEX, edx: 0x2222, ebx: 0x3333, ebp: 0x4444, esi: 0x5555, edi: 0x6666, ..Default::default() },
            stack: &[],
            stubs: &STUBS,
            watch: &[(RECORD_AT, 0xe8)],
        };
        if !check(name, &case, &entry) {
            return;
        }
    }
}

#[test]
fn the_frame_is_retails_under_the_entry() {
    // The inverse's output lies at frame + 24, 0x58 under the entry's ESP.
    assert_eq!(STACK - FRAME + TEMPORARY, STACK - 0x34);
}
