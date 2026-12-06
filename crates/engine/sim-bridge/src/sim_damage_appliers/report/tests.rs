//! The typed `d9640` against the lifted body (`crate::lifted_diff`; needs
//! `H2_XBE`, else the test passes without running). The callees are stubs
//! (`30bf0` leaves the vector as it finds it on both sides), so the body, the
//! peer and the one impulse vector the case's route reads are compared
//! through memory, and the callouts through their registers and stack
//! arguments. The cases are a fixed pseudo-random sweep of the inputs.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const SOURCE_BODY: u32 = 0x0060_1800;
const TAGS: u32 = 0x0060_2000;
const BODY_DEF: u32 = 0x0060_2800;
const EFFECT_DEF: u32 = 0x0060_2900;
const REPORT: u32 = 0x0060_3000;
const MODE_RECORD: u32 = 0x0060_5000;
const PEER: u32 = 0x0060_5400;
const TABLE_AT: u32 = 0x0060_5800;
const OBJECT: u32 = 0xe200_0001;
const SOURCE: u32 = 0xe200_0002;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn float(v: f32) -> Vec<u8> {
    le(v.to_bits())
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.next() as usize % of.len()]
    }
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

#[test]
fn the_typed_report_matches_the_lifted_one() {
    sweep(600, 0x9e37_79b9_7f4a_7c15, false);
}

/// The impulse is reached in every case, so the one vector the route reads
/// is compared in the frame.
#[test]
fn the_typed_impulse_vectors_match_the_lifted_ones() {
    sweep(300, 0x2545_f491_4f6c_dd1d, true);
}

fn sweep(count: u32, seed: u64, forced: bool) {
    let mut rng = Rng(seed);
    let amounts = [0.0f32, 1e-5, 0.0002, 0.5, 1.0, 2.0, -1.0, f32::NAN];
    let kinds = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 0x1f, 0x80, 0xff];
    for n in 0..count {
        let mut kind = rng.pick(&kinds);
        let mut flags = [0u32, 1, 2, 4, 0x100, 0x200, 0x400, 0x800].iter().fold(0, |a, f| a | if rng.next() % 3 == 0 { *f } else { 0 });
        if forced {
            kind = rng.pick(&[0u8, 1, 2, 3, 4, 5, 7, 11, 12]);
            flags = 0x100 | (flags & 0x405);
        }
        let byte0 = rng.pick(&[0u8, 3, 0x14, 0x43, 0x54, 0xff]);
        let source = if rng.next() % 4 == 0 { u32::MAX } else { SOURCE };
        let mut w = vec![
            (points::OBJECTS.base, le(ARRAY)),
            (ARRAY + DATA, le(DATA_PTR)),
            (DATA_PTR + 12 + 8, le(BODY)),
            (DATA_PTR + 24 + 8, le(SOURCE_BODY)),
            (points::TAG_ENTRIES.base, le(TAGS)),
            (TAGS + (5 << 4) + 8, le(BODY_DEF)),
            (TAGS + (6 << 4) + 8, le(EFFECT_DEF)),
            (BODY, le(5)),
            (BODY + 0xaa, vec![kind]),
            (BODY + 0x10a, (if rng.next() % 3 == 0 { 0x800u16 } else { 0 }).to_le_bytes().to_vec()),
            (BODY + 0x134, le(if rng.next() % 3 == 0 { 1 << 19 } else { 0 })),
            (BODY + 0xf8, float(rng.pick(&amounts))),
            (BODY + 0xf4, float(rng.pick(&amounts))),
            (BODY + 0xfc, float(rng.pick(&amounts))),
            (BODY + 0x100, float(rng.pick(&amounts))),
            (BODY + 0x108, vec![7, 7]),
            (BODY_DEF + 0x14, float(rng.pick(&[0.0f32, 0.0005, 0.2, 1.0, f32::NAN]))),
            (EFFECT_DEF + 0x40, float(rng.pick(&[0.0f32, 0.5, 1.0, 3.0]))),
            (EFFECT_DEF + 0x14, vec![rng.pick(&[0u8, 0x20])]),
            (SOURCE_BODY + 0x212, vec![rng.pick(&[0u8, 3, 0xff])]),
            (REPORT, vec![byte0]),
            (REPORT + 4, le(flags)),
            (REPORT + 8, le(6)),
            (REPORT + 0xc, le(rng.pick(&[u32::MAX, 0x0e55, 3]))),
            (REPORT + 0x10, le(source)),
            (REPORT + 0x14, (rng.next() as u16).to_le_bytes().to_vec()),
            (REPORT + 0x18, float(rng.pick(&[0.0f32, 1.0, -0.5]))),
            (REPORT + 0x1c, float(rng.pick(&[0.0f32, 0.25]))),
            (REPORT + 0x20, float(rng.pick(&[0.0f32, 1.0, -1.0]))),
            (REPORT + 0x34, float(rng.pick(&[0.0f32, 1.0]))),
            (REPORT + 0x40, (rng.next() as u16).to_le_bytes().to_vec()),
            (REPORT + 0x44, float(rng.pick(&amounts))),
            (REPORT + 0x48, float(rng.pick(&amounts))),
            (MODE, le(MODE_RECORD)),
            (MODE_RECORD + 8, le(rng.pick(&[0u32, 1, 2]))),
            (MODE_RECORD + 0xc, vec![rng.pick(&[0u8, 4])]),
            (SETTING_E4, vec![rng.pick(&[0u8, 1])]),
            (SETTING_E6, vec![rng.pick(&[0u8, 1])]),
            (PEER + 0x13c, le(rng.pick(&[u32::MAX, 5]))),
            (PEER + 0xf0, float(rng.pick(&[0.0f32, 0.5, 1.5, 1.9]))),
            (TABLE, le(TABLE_AT)),
        ];
        if forced {
            w.push((BODY + 0x10a, vec![0, 0]));
            w.push((BODY + 0x134, le(0)));
            w.push((BODY_DEF + 0x14, float(1.0)));
            w.push((MODE_RECORD + 0xc, vec![4]));
        }
        let peer = rng.pick(&[0u32, PEER, PEER]);
        let owner = rng.pick(&[u32::MAX, 0xe200_0009, 0xe200_0009]);
        let list = rng.pick(&[0u32, 0x1234]);
        let has = rng.pick(&[0u32, 1]);
        let stubs = [
            // `badc0` and `cbd50` leave `xmm0` alone, so retail's 1.0 (loaded
            // before the first heal) is still there for the second.
            Stub { xmm0: 1.0f32.to_bits(), ..Stub::new(LOOKUP, 1, 4, peer) },
            Stub { xmm0: 1.0f32.to_bits(), ..Stub::new(OWNER, 0, 0, owner) },
            Stub::new(NOTIFY_OWNER, 1, 4, 0),
            Stub::new(NORMALIZE, 0, 0, 0),
            Stub::new(IMPULSE_0, 2, 8, 0),
            Stub::new(IMPULSE_1, 5, 20, 0),
            Stub::new(IMPULSE_2, 2, 8, 0),
            Stub::new(IMPULSE_3, 0, 0, 0),
            Stub::new(IMPULSE_4, 1, 4, 0),
            Stub::new(EVENT_LIST, 0, 0, list),
            Stub::new(EVENT, 5, 20, 0),
            Stub::new(TABLE_HAS, 0, 0, has),
            Stub { edx_low: true, ..Stub::new(TABLE_APPLY, 0, 0, 0) },
            Stub::new(CONTACT, 2, 8, 0),
            Stub::new(DESTROYED, 1, 4, 0),
            Stub::new(FINISH, 1, 4, 0x0a80_f0f0),
        ];
        // The vector the case's route reads, in the frame.
        let slot = match report::KIND_ROUTES.get(kind as usize) {
            Some(1) if flags & 4 != 0 => 0x30,
            Some(1) => 0x3c,
            _ => 0x24,
        };
        // Later writes win: the forced overrides come last.
        let watch_slot = [(BODY + 0xc0, 0x80), (PEER + 0xf0, 4), (STACK - 0x48 + slot, 12)];
        let case = Case {
            point: points::DAMAGE_REPORT.base,
            writes: &w,
            regs: Regs { eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: REPORT, ..Default::default() },
            stack: &[OBJECT],
            stubs: &stubs,
            watch: if forced { &watch_slot } else { &watch_slot[..2] },
        };
        let name = format!("d9640 #{n} kind {kind} flags {flags:#x} byte0 {byte0:#x}");
        if !check(&name, &case, &entry_fn) {
            return;
        }
    }
}
