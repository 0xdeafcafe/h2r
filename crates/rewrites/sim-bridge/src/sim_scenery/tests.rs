//! The typed scenery update against the lifted `10a2f0` on one memory and
//! one set of stub callees (`crate::lifted_diff`), and alone over fake
//! callees.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
/// The definition's clip block: element `i` is at `ANSWER + 0x6c * i`.
const ANSWER: u32 = 0x0060_3000;
const OBJECT: u32 = 0xe200_0001;
const NONE: u32 = u32::MAX;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// The element a key's clip index names in the definition's clip block.
fn element(key: u32) -> u32 {
    ANSWER.wrapping_add((i32::from((key >> 16) as u16 as i16) as u32).wrapping_mul(0x6c))
}

/// What a case varies: the manager, the block's four fields, the lookup's
/// frame count.
#[derive(Clone, Copy)]
struct Scene {
    manager: i16,
    tag: u32,
    key: u32,
    state: u32,
    frames: i16,
}

const GOOD: Scene = Scene { manager: 0x130, tag: 0x1234_0007, key: 0x0003_ffff, state: 0, frames: 4 };

fn writes(s: Scene) -> Vec<(u32, Vec<u8>)> {
    let block = BODY.wrapping_add(s.manager as i32 as u32);
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY + 0x12a, (s.manager as u16).to_le_bytes().to_vec()),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + 7 * 16 + 8, le(DEFINITION)),
        // The definition's own clips (no parents), and the answered element's
        // frame count.
        (DEFINITION + 0x30, le(ANSWER)),
        (DEFINITION + 0x4c, le(0)),
        (element(s.key) + 0x14, (s.frames as u16).to_le_bytes().to_vec()),
    ];
    if s.manager != -1 {
        w.push((block, le(s.tag)));
        w.push((block + 4, le(s.key)));
        w.push((block + 0x68, le(s.state)));
    }
    w
}

const STUBS: [Stub; 3] = [
    Stub::new(ADVANCE, 5, 20, 0xa1b2_c3d4),
    Stub::new(PRELOAD, 1, 4, 0x1357_9bdf),
    Stub::new(WAKE, 0, 0, 0x5566_7788),
];

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(update_entry(cx))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    vec![
        ("many frames", GOOD),
        ("one frame", Scene { frames: 1, ..GOOD }),
        ("no frames", Scene { frames: 0, ..GOOD }),
        ("negative frames", Scene { frames: -5, ..GOOD }),
        ("no block", Scene { manager: -1, ..GOOD }),
        ("a none state", Scene { state: NONE, ..GOOD }),
        ("a none tag", Scene { tag: NONE, ..GOOD }),
        ("a none index", Scene { key: 0xffff_ffff, ..GOOD }),
        ("a none clip", Scene { key: 0xffff_0003, ..GOOD }),
        ("a negative offset", Scene { manager: -0x40, ..GOOD }),
        ("a negative clip", Scene { key: 0xfffe_ffff, ..GOOD }),
    ]
}

#[test]
fn the_typed_update_matches_the_lifted_one() {
    for (name, s) in scenes() {
        let w = writes(s);
        let case = Case {
            point: points::SCENERY_UPDATE.base,
            writes: &w,
            regs: Regs { ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[OBJECT],
            stubs: &STUBS,
            watch: &[(BODY, 0x200), (ANSWER, 0x20)],
        };
        let ran = check(name, &case, &entry);
        if !ran {
            return;
        }
    }
}

/// Alone, over fake callees: the advance's `esi` is the block, the preload
/// the lookup makes gets the definition in `edx` and the key on the stack, and the wake
/// the object in `eax`.
#[test]
fn the_entry_advances_looks_up_and_wakes() {
    use guest_layout::entry::testing;
    use guest_layout::memory::GuestMemory;
    let mut g = guest_layout::testing::FakeGuest::new();
    g.map(STACK - 0x800, 0x1000);
    for (at, b) in writes(GOOD) {
        g.put(at, &b);
    }
    g.put_u32(STACK + 4, OBJECT);
    let run = testing::run(&entry, g, Regs { esp: STACK, ..Default::default() }, |c, _| match c.target {
        ADVANCE => Regs { eax: 1, ..Default::default() },
        PRELOAD => Regs::default(),
        WAKE => Regs { eax: 0xabcd_ef00, ..Default::default() },
        t => panic!("an unexpected callout {t:#x}"),
    });
    assert_eq!(run.result, Ok(Ret::new(0xabcd_ef01, 4)));
    let c = &run.calls;
    assert_eq!(c.len(), 3);
    assert_eq!((c[0].esi, c[0].args.clone()), (Some(BODY + 0x130), vec![ADVANCE_CALLBACK, OBJECT, 0, 0, 0]));
    assert_eq!((c[1].edx, c[1].args.clone()), (Some(DEFINITION), vec![0x0003_ffff]));
    assert_eq!(c[2].eax, Some(OBJECT));
    let _ = run.guest.u32(BODY).unwrap();
}
