//! The typed `d6a70` against the lifted body on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else the test passes without
//! running). The callees are stubs both sides see as calls; the damage
//! information is the Rust leaf on the typed side and the lifted `d5b60`
//! on the other, over one set of tags.

use super::*;
use crate::lifted_diff::{Case, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const LINK_DEF: u32 = 0x0060_2900;
const INFO: u32 = 0x0060_3000;
/// The object: slot 1.
const OBJECT: u32 = 0xe200_0001;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn world(flags: u16, vitality: f32, with_info: bool, effect: u32, owner: u32) -> Vec<(u32, Vec<u8>)> {
    let mut body = vec![0u8; 0x140];
    body[..4].copy_from_slice(&le(5));
    body[0xe8..0xec].copy_from_slice(&vitality.to_bits().to_le_bytes());
    body[0xf4..0xf8].copy_from_slice(&le(0x3f80_0000));
    body[0x10a..0x10c].copy_from_slice(&flags.to_le_bytes());
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY, body),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + (5 << 4) + 8, le(DEF)),
        (TAGS + (6 << 4) + 8, le(LINK_DEF)),
        (DEF + 0x38, le(6)),
        (LINK_DEF + 0x60, le(u32::from(with_info))),
        (LINK_DEF + 0x64, le(INFO)),
        (INFO + INFO_EFFECT, le(effect)),
        (OWNER, le(owner)),
    ]
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(shield_depleted(cx))
}

#[test]
fn the_typed_step_matches_the_lifted_one() {
    let stubs = [Stub::new(RECHARGE_EFFECT, 4, 16, 0x1111), Stub::new(SHIELD_EFFECT, 4, 16, 0x2222_3333)];
    for flags in [0u16, 0x8, 0x48, 0x100, 0xffff, 0x00f0] {
        for vitality in [0.0f32, 0.5, -1.0, f32::NAN, f32::INFINITY] {
            for with_info in [false, true] {
                let w = world(flags, vitality, with_info, 0x0e55, 0xfeed);
                let case = Case {
                    point: points::DAMAGE_SHIELD_DEPLETED.base,
                    writes: &w,
                    regs: Regs { edi: OBJECT, eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ..Default::default() },
                    stack: &[],
                    stubs: &stubs,
                    watch: &[(BODY + 0xe4, 0x5c)],
                };
                let name = format!("d6a70 flags {flags:#x} vitality {vitality} info {with_info}");
                if !check(&name, &case, &entry) {
                    return;
                }
            }
        }
    }
}
