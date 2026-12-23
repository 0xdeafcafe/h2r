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
            // Make a second lookup observable. The saved body must receive
            // the shield deductions and counts even if the slot changes.
            Stub { effect: Some((DATA_PTR + 12 + 8, BODY + 0x400)), ..Stub::new(CLEAR_WEAPONS, 1, 4, 0x11) },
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

/// The release `e7900` against the lifted body on Halo 2's paths (no launch
/// step registered): no grenade, a blocked throw, a remote player's, and
/// the flight of a player's, an unplaced unit's (with a drop), and an
/// actor's grenade.
mod release_diff {
    use super::*;
    use crate::lifted_diff::STACK;
    use guest_layout::entry::f80_from_f32;
    use crate::sim_grenade::release::*;

    const TAGS: u32 = 0x0060_4000;
    const DEF: u32 = 0x0060_5000;
    const GBODY: u32 = 0x0060_6000;
    const GLOB: u32 = 0x0060_7000;
    const PINFO: u32 = 0x0060_7400;
    const UPV: u32 = 0x0060_7800;
    const GRENADE: u32 = 0xe201_0002;
    const STATE_AT: u32 = 0x360;
    const DEF_DATUM: u32 = 0xe300_0003;
    const FRAME_AT: u32 = STACK - 0xdc;

    #[derive(Clone, Copy)]
    struct Unit {
        grenade: u32,
        blocked: u8,
        player: bool,
        actor: bool,
        frames: [u8; 2],
    }

    fn f(v: f32) -> Vec<u8> {
        v.to_bits().to_le_bytes().to_vec()
    }

    fn world(u: Unit) -> Vec<(u32, Vec<u8>)> {
        let mut body = vec![0u8; 0x400];
        let put = |b: &mut Vec<u8>, at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(&mut body, 0, &DEF_DATUM.to_le_bytes());
        put(&mut body, 0x14, &u32::MAX.to_le_bytes());
        put(&mut body, 0x64, &[f(1.0), f(2.0), f(3.0)].concat());
        put(&mut body, 0x12c, &if u.actor { 0xe400_0004u32 } else { u32::MAX }.to_le_bytes());
        put(&mut body, 0x13c, &if u.player { 0xe500_0000u32 } else { u32::MAX }.to_le_bytes());
        put(&mut body, 0x168, &[f(0.6), f(0.0), f(0.8)].concat());
        put(&mut body, 0x1fc, &0xffffu16.to_le_bytes());
        put(&mut body, 0x346, &(STATE_AT as u16).to_le_bytes());
        let s = STATE_AT as usize;
        put(&mut body, s + 0xc, &[2, u.blocked, u.frames[0], u.frames[1]]);
        put(&mut body, s + 0x10, &u.grenade.to_le_bytes());
        put(&mut body, s + 0x14, &1u16.to_le_bytes());
        let mut gbody = vec![0u8; 0x140];
        put(&mut gbody, 4, &0x0002_0001u32.to_le_bytes());
        gbody[0xc0] = 0x3;
        put(&mut gbody, 0x88, &[f(0.5), f(-0.25), f(0.0)].concat());
        let mut def = vec![0u8; 0x200];
        put(&mut def, 0x1b0, &f(12.0));
        vec![
            (points::OBJECTS.base, le(ARRAY)),
            (ARRAY + DATA, le(DATA_PTR)),
            (DATA_PTR + 12 + 8, le(BODY)),
            (DATA_PTR + 2 * 12 + 8, le(GBODY)),
            (BODY, body),
            (GBODY, gbody),
            (points::TAG_ENTRIES.base, le(TAGS)),
            (TAGS + 3 * 16 + 8, le(DEF)),
            (DEF, def),
            (GLOBALS, le(GLOB)),
            (GLOB + 0x134, le(PINFO)),
            (PINFO + 0x60, [f(0.2), f(-0.1), f(0.05)].concat()),
            (0x0046_87b0, le(UPV)),
            (UPV, [f(0.0), f(0.0), f(1.0)].concat()),
            (FLOAT_ONE, f(1.0)),
            (0x0045_dbd8, f(0.0)),
            (0x004e_7408, le(0x0060_7c00)),
        ]
    }

    fn entry_fn(cx: Cx) -> EntryFuture {
        Box::pin(release_entry(cx))
    }

    fn stubs(remote: u32, clear: u32, length: f32) -> Vec<Stub> {
        vec![
            Stub::new(DETACH, 0, 0, 0),
            Stub::new(REMOTE, 1, 4, remote),
            Stub::new(NET_THROW, 2, 8, 0),
            Stub::new(EYE, 0, 0, 0),
            Stub::new(OBJECT_DELETE, 1, 4, 0),
            Stub::new(HOLDER_NOTICE, 2, 8, 0x77),
            Stub::new(WORLD_POSITION, 0, 0, 0),
            Stub::new(AI_VELOCITY, 2, 8, 0),
            Stub { xmm0: length.to_bits(), ..Stub::new(NORMALISE, 0, 0, 0) },
            Stub::new(SET_POSITION, 3, 12, 0),
            Stub { st0: Some(f80_from_f32(1.25)), ..Stub::new(RANDOM_RANGE, 2, 8, 0) },
            Stub::new(SUPPORT_VELOCITY, 3, 12, 0),
            Stub::new(IMPULSE, 0, 0, 0),
            Stub::new(CLEAR_PATH, 1, 4, clear),
            Stub::new(ENROLL, 1, 4, 0),
        ]
    }

    fn run(name: &str, u: Unit, dropped: u32, remote: u32, clear: u32, length: f32, watch_frame: bool) -> bool {
        let w = world(u);
        let s = stubs(remote, clear, length);
        let mut watch = vec![(BODY + STATE_AT + 0xc, 0xc), (GBODY + 4, 4), (GBODY + 0xc0, 1), (STACK + 8, 4)];
        if watch_frame {
            watch.push((FRAME_AT + 0x14, 12));
        }
        if watch_frame && u.player {
            watch.push((FRAME_AT + 0x38, 12));
        }
        let case = Case {
            point: points::UNIT_GRENADE_RELEASE.base,
            writes: &w,
            regs: Regs { eax: 1, ecx: 2, edx: 3, ebx: 4, esi: 5, edi: 6, ..Default::default() },
            stack: &[UNIT_HANDLE, dropped, 0, 0],
            stubs: &s,
            watch: &watch,
        };
        crate::lifted_diff::check_masked(name, &case, &entry_fn, 0)
    }

    const UNIT_HANDLE: u32 = 0xe200_0001;

    #[test]
    fn the_typed_release_matches_the_lifted_one() {
        let base = Unit { grenade: GRENADE, blocked: 0, player: false, actor: false, frames: [0, 0] };
        let cases: [(&str, Unit, u32, u32, u32, f32, bool); 9] = [
            ("no grenade", Unit { grenade: u32::MAX, ..base }, 0, 0, 1, 1.0, false),
            ("blocked", Unit { blocked: 1, ..base }, 0, 0, 1, 1.0, false),
            ("remote", base, 0, 1, 1, 1.0, false),
            ("unplaced", base, 0, 0, 1, 1.0, true),
            ("unplaced, the eye blocked", base, 0, 0, 0, 1.0, true),
            ("unplaced, dropped at a quarter", Unit { frames: [1, 4], ..base }, 1, 0, 1, 1.0, true),
            ("player", Unit { player: true, ..base }, 0, 0, 1, 1.0, true),
            ("player, dropped (cleared), no side", Unit { player: true, frames: [1, 4], ..base }, 1, 0, 1, 0.0, true),
            ("actor, dropped at a half", Unit { actor: true, frames: [2, 4], ..base }, 1, 0, 1, 1.0, true),
        ];
        for (name, u, dropped, remote, clear, length, frame) in cases {
            if !run(&format!("e7900 {name}"), u, dropped, remote, clear, length, frame) {
                return;
            }
        }
    }
}
