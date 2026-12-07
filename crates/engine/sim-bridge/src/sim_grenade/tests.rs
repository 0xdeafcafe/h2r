//! The typed starting profile `cce00` against the lifted body
//! (`crate::lifted_diff`; needs `H2_XBE`, else the test passes without
//! running), on Halo 2's own path (no grenade step registered). The callees
//! are stubs both sides see as calls. The step's branches are the unit
//! tests of `h3_sim::grenade` and `sim_objects::grenade_steps`; they need a
//! step and a store, which this harness has none of.

use super::*;
use crate::lifted_diff::{Case, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const GLOBALS_AT: u32 = 0x0060_2000;
const PROFILES: u32 = 0x0060_3000;
/// The unit: slot 1.
const UNIT: u32 = 0xe200_0001;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// One profile (index `n`): two shield values, two weapon rows (the
/// definition at `+4` of each) and two counts.
fn world(n: usize, defs: [u32; 2], shields: [f32; 2], counts: [u8; 2], body_counts: [u8; 2]) -> Vec<(u32, Vec<u8>)> {
    let row = PROFILES + (n as u32) * PROFILE_ROW;
    let mut body = vec![0u8; 0x260];
    body[0xec..0xf0].copy_from_slice(&0.25f32.to_bits().to_le_bytes());
    body[0xf0..0xf4].copy_from_slice(&0.5f32.to_bits().to_le_bytes());
    body[0x23e] = body_counts[0];
    body[0x23f] = body_counts[1];
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY, body),
        (PROFILE_GLOBALS, le(GLOBALS_AT)),
        (GLOBALS_AT + PROFILE_BLOCK, le(PROFILES)),
        (FLOAT_ONE, le(1.0f32.to_bits())),
        (row + PROFILE_SHIELD_A, le(shields[0].to_bits())),
        (row + PROFILE_SHIELD_B, le(shields[1].to_bits())),
        (row + PROFILE_WEAPONS + PROFILE_WEAPON_DEF, le(defs[0])),
        (row + PROFILE_WEAPONS + PROFILE_WEAPON_ROW + PROFILE_WEAPON_DEF, le(defs[1])),
        (row + PROFILE_COUNTS, vec![counts[0], counts[1]]),
    ]
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(profile_entry(cx))
}

#[test]
fn the_typed_profile_matches_the_lifted_one() {
    for (taken, weapon) in [(1u32, 0xe200_0009u32), (0, 0xe200_0009), (1, u32::MAX)] {
        let stubs = [
            Stub::new(CLEAR_WEAPONS, 1, 4, 0x11),
            Stub::new(PROFILE_WEAPON, 2, 8, weapon),
            Stub::new(ADD_WEAPON, 3, 12, taken),
            Stub::new(OBJECT_DELETE, 1, 4, 0x22),
        ];
        for fresh in [0u32, 1, 0x100] {
            for defs in [[u32::MAX, u32::MAX], [5, u32::MAX], [u32::MAX, 6], [5, 6]] {
                for counts in [[0u8, 0u8], [2, 1], [0xff, 3]] {
                    let w = world(2, defs, [0.0, 0.25], counts, [1, 0xfe]);
                    let case = Case {
                        point: points::UNIT_PROFILE_APPLY.base,
                        writes: &w,
                        regs: Regs { eax: 0xabcd_0002, ecx: 1, edx: 2, ebx: 3, esi: 4, edi: 5, ..Default::default() },
                        stack: &[UNIT, fresh, 2],
                        stubs: &stubs,
                        watch: &[(BODY + 0xec, 8), (BODY + COUNTS, 2)],
                    };
                    let name = format!("cce00 taken {taken} weapon {weapon:#x} fresh {fresh:#x} defs {defs:?} counts {counts:?}");
                    if !check(&name, &case, &entry_fn) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn no_unit_and_no_profile_change_nothing() {
    for (profile, unit) in [(0xffffu32, UNIT), (2, u32::MAX)] {
        let w = world(2, [5, 6], [0.5, 0.5], [2, 1], [3, 4]);
        let stubs = [Stub::new(CLEAR_WEAPONS, 1, 4, 0)];
        let case = Case {
            point: points::UNIT_PROFILE_APPLY.base,
            writes: &w,
            regs: Regs { eax: 0xabcd_0000 | profile, ..Default::default() },
            stack: &[unit, 1, 2],
            stubs: &stubs,
            watch: &[(BODY + 0xec, 8), (BODY + COUNTS, 2)],
        };
        if !check(&format!("cce00 profile {profile:#x} unit {unit:#x}"), &case, &entry_fn) {
            return;
        }
    }
}
