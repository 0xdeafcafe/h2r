//! Differential cases for the discs `2c0d60` builds (`path::obstacles`), through the path request `270930`: the
//! request's route search asks `build_discs` for the discs round each leg's start, and `bb050` lists the objects
//! near it from the guest's cluster lists.
//!
//! The level of `search.rs` is given a collision structure the lifted `bb050` and `11bed0` walk: one cluster (the
//! portal graph of `sim_collision::synth` with no portal), one BSP leaf that answers cluster 0 for every point, and
//! the two reference lists (the collideable one holds the objects, the other is empty). The objects are the typed
//! `Fixture::objects` (bodies at `+0x30` the centre, `+0x3c` the radius, `+0x12c` and `+0xb4` none), each of
//! definition 5; the definitions (`[0x4e3b44]`, 16 bytes a slot, body at `+8`) chain 5 to 6 to 7, whose block at
//! `+0x24` holds one sphere of radius 0.6 at the object's origin. The request has no actor (handle -1), so the
//! discs come from the sphere walk alone; the answer block and the state are compared whole.
//!
//! Not run by the lane that wrote it (no cargo): the first run settles which of the walk's branches each case takes.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_collision::layout::{ACTIVE_STRUCTURE, COLLIDEABLE_ARRAY, COLLIDEABLE_HEADS, OTHER_ARRAY, OTHER_HEADS, STRUCTURE_BSP};
use sim_collision::synth::{Portals, Reference, References};

use super::search::{BSP, ELEMENT, Record, STATE, args, pad_masks, sector, state};
use crate::seed;

/// The BSP walk's one node, the leaf table and the structure's leaf pointer.
const NODES: u32 = RAW_BASE + 0x9000;
const LEAVES: u32 = RAW_BASE + 0x9100;
/// The two reference lists (heads, array header, records).
const HEADS_A: u32 = RAW_BASE + 0xa000;
const ARRAY_A: u32 = RAW_BASE + 0xa100;
const DATA_A: u32 = RAW_BASE + 0xa200;
const HEADS_B: u32 = RAW_BASE + 0xa800;
const ARRAY_B: u32 = RAW_BASE + 0xa900;
const DATA_B: u32 = RAW_BASE + 0xaa00;
/// The definitions' table (`[0x4e3b44]`) and its three bodies, and the sphere block.
const DEFINITION_TABLE: u32 = RAW_BASE + 0xb000;
const DEFINITIONS: u32 = 0x004e_3b44;
const DEF_5: u32 = RAW_BASE + 0xb800;
const DEF_6: u32 = RAW_BASE + 0xb900;
const DEF_7: u32 = RAW_BASE + 0xba00;
const SPHERES: u32 = RAW_BASE + 0xbb00;
/// The definition every object names (slot 5).
const DEFINITION: u32 = 0xe003_0005;
/// The point the first leg ends at: the state's `+0x9c`.
const FIRST_POINT: u32 = STATE + 0x9c;

fn word(f: &mut Fixture, at: u32, v: u32) {
    f.raw.push((at, v.to_le_bytes().to_vec()));
}

/// The collision structure: one cluster, no portal, one plane; a BSP of one node whose both children are leaf 0, and
/// a leaf table that gives leaf 0 the cluster 0.
fn structure(f: &mut Fixture) {
    let portals = Portals { clusters: vec![Vec::new()], planes: vec![[0.0, 0.0, 1.0, 0.0]], ..Portals::default() };
    let raw = &mut f.raw;
    portals.write(BSP, |at, bytes| raw.push((at, bytes.to_vec())));
    // `Portals::write` cleared the structure tag's first 0x100 bytes: the path level's element words again.
    word(f, BSP + 0xc4, 1);
    word(f, BSP + 0xc8, ELEMENT);
    let collision = BSP + 0x100;
    word(f, ACTIVE_STRUCTURE, BSP);
    word(f, STRUCTURE_BSP, collision);
    word(f, collision + 4, NODES);
    // The node: plane 0, both children the leaf 0 (bit 23 set).
    f.raw.push((NODES, vec![0, 0, 0, 0, 0x80, 0, 0, 0x80]));
    word(f, BSP + 0x30, LEAVES);
    f.raw.push((LEAVES, vec![0; 8]));
    // A point is located: the bsp index is 0.
    f.ai.word_4686c4 = 0;
}

/// The reference lists: the objects in the collideable one (`bb050`'s list bit 1), nothing in the other.
pub(super) fn lists(f: &mut Fixture, objects: &[(sim_world::Handle, [f32; 3])]) {
    let refs = References {
        clusters: vec![
            objects
                .iter()
                .map(|(h, at)| Reference { handle: h.raw(), kind: 0, bounds: [at[0], at[1], at[2], 1.0] })
                .collect(),
        ],
    };
    let raw = &mut f.raw;
    refs.write(HEADS_A, ARRAY_A, DATA_A, |at, bytes| raw.push((at, bytes.to_vec())));
    let none = References { clusters: vec![Vec::new()] };
    none.write(HEADS_B, ARRAY_B, DATA_B, |at, bytes| raw.push((at, bytes.to_vec())));
    word(f, COLLIDEABLE_HEADS, HEADS_A);
    word(f, COLLIDEABLE_ARRAY, ARRAY_A);
    word(f, OTHER_HEADS, HEADS_B);
    word(f, OTHER_ARRAY, ARRAY_B);
}

/// The definitions: slot 5's `+0x38` names slot 6, whose `+0xc` names slot 7, whose block of one sphere of radius
/// 0.6 (node none, flags none) is at `+0x28` with the count at `+0x24`.
fn definitions(f: &mut Fixture) {
    word(f, DEFINITIONS, DEFINITION_TABLE);
    for (slot, at) in [(5u32, DEF_5), (6, DEF_6), (7, DEF_7)] {
        word(f, DEFINITION_TABLE + slot * 16 + 8, at);
    }
    let mut d5 = vec![0u8; 0x100];
    d5[0x38..0x3c].copy_from_slice(&6u32.to_le_bytes());
    f.raw.push((DEF_5, d5));
    let mut d6 = vec![0u8; 0x100];
    d6[0xc..0x10].copy_from_slice(&7u32.to_le_bytes());
    f.raw.push((DEF_6, d6));
    let mut d7 = vec![0u8; 0x100];
    d7[0x24..0x28].copy_from_slice(&1u32.to_le_bytes());
    d7[0x28..0x2c].copy_from_slice(&SPHERES.to_le_bytes());
    f.raw.push((DEF_7, d7));
    let mut sphere = vec![0u8; 20];
    sphere[0..2].copy_from_slice(&0xffffu16.to_le_bytes());
    sphere[0x10..0x14].copy_from_slice(&0.6f32.to_le_bytes());
    f.raw.push((SPHERES, sphere));
}

/// One object of definition 5 at `at`: radius 0.5, no owner, no unit, the matrix's vectors at `+0x64`, `+0x70`
/// and its position at `+0x7c`.
fn object(f: &mut Fixture, at: [f32; 3]) -> (sim_world::Handle, [f32; 3]) {
    let h = seed::object(f, 0, DEFINITION);
    for (i, v) in at.into_iter().enumerate() {
        seed::set_u32(f, h, 0x30 + 4 * i as u32, v.to_bits());
        seed::set_u32(f, h, 0x7c + 4 * i as u32, v.to_bits());
    }
    seed::set_u32(f, h, 0x3c, 0.5f32.to_bits());
    seed::set_u32(f, h, 0x12c, seed::NONE);
    seed::set_u32(f, h, 0xb4, seed::NONE);
    seed::set_u32(f, h, 0x64, 1.0f32.to_bits());
    seed::set_u32(f, h, 0x78, 1.0f32.to_bits());
    (h, at)
}

fn record(next: u16, tag: u32, point: [f32; 3], leg: u16) -> Record {
    // A record of kind -1 whose link is none: its leg's point stays where the record put it.
    Record { next, tag, kind: 0xffff, index: u32::MAX, point, leg }
}

/// The level, its collision structure, and the request: awake, the goal east, the records from the first.
fn request(f: &mut Fixture, first: [f32; 3], records: &[Record], objects: &[[f32; 3]]) {
    sector(f);
    state(f, true, 10.0, 0, 0.0, records);
    pad_masks(f);
    // The point the first leg ends at (`+0x9c`, the sector at `+0xc`).
    let mut p = [0u8; 16];
    for (i, v) in first.into_iter().enumerate() {
        p[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    f.raw.push((FIRST_POINT, p.to_vec()));
    structure(f);
    definitions(f);
    let placed: Vec<_> = objects.iter().map(|&at| object(f, at)).collect();
    lists(f, &placed);
}

fn one_record(f: &mut Fixture) {
    request(f, [10.0, 0.0, 0.0], &[record(0xffff, 0x11, [10.0, 0.0, 0.0], 0)], &[[3.0, 0.0, 0.0]]);
}

fn three_records(f: &mut Fixture) {
    let records = [
        record(1, 0x11, [10.0, 0.0, 0.0], 0),
        record(2, 0x12, [15.0, 0.0, 0.0], 1),
        record(0xffff, 0x13, [20.0, 0.0, 0.0], 2),
    ];
    request(f, [5.0, 0.0, 0.0], &records, &[[3.0, 0.0, 0.0], [8.0, 1.0, 0.0], [13.0, -1.0, 0.0]]);
}

fn nothing_near(f: &mut Fixture) {
    request(f, [10.0, 0.0, 0.0], &[record(0xffff, 0x11, [10.0, 0.0, 0.0], 0)], &[[-15.0, 15.0, 0.0]]);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x270930, "one record, one object in reach of the leg", seed: one_record, args: args(), compare: [Ret, Raw]),
        sim_ai::case!(0x270930, "three records, an object for each leg", seed: three_records, args: args(), compare: [Ret, Raw]),
        sim_ai::case!(0x270930, "one record, the one object out of reach", seed: nothing_near, args: args(), compare: [Ret, Raw]),
    ]
}
