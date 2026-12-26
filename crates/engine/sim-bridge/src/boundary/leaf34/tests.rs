use super::super::SITES;
use callback_tests::{Fixture, compare, compare_leaf_faults};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

type World = fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32));

const CONTROL_RESET: u32 = 0x25_8cc0;
const SEARCH_RESET: u32 = 0x25_c4e0;
const BORDER: u32 = 0x27_8a70;

const TRACKS: u32 = 0x50_2414;
const REFERENCES: u32 = 0x50_2418;
const PROPS: u32 = 0x50_241c;
const COMPONENTS: u32 = 0x51_e9b8;

const W: u32 = 0x60_0000;
const SP: u32 = W + 0xf000;
const NONE: u32 = u32::MAX;
const UNMAPPED: u32 = 0x90_0000;

fn site(entry: u32) -> &'static Site {
    SITES
        .iter()
        .find(|site| site.entry == entry)
        .expect("registered entry")
}

fn check(entry: u32, regions: &'static [(u32, usize)], cases: u32, world: World) {
    compare(
        std::slice::from_ref(site(entry)),
        &[],
        &[],
        Fixture {
            virtuals: &[],
            regions,
            sp: SP,
            cases,
            world,
            answer: |_, _, _| unreachable!("a leaf has no callee"),
        },
    );
}

/// Run `entry` from `esp` over the one region `base..end` to its fault. A later
/// word replaces an earlier one at its address.
fn fault(entry: u32, (base, end): (u32, u32), esp: u32, words: &[(u32, u32)]) {
    let mut bytes = vec![0; (end - base) as usize];
    for &(at, value) in words {
        assert!(at >= base && at + 4 <= end, "fixture word at {at:#x}");
        let at = (at - base) as usize;
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let cpu = CpuAbi {
        eip: entry,
        esp,
        // A handle to record 0.
        eax: 0x7777_0000,
        ebx: 0x2233_4455,
        ecx: 0x3344_5566,
        edx: 0x4455_6677,
        esi: 0x5566_7788,
        edi: 0x6677_8899,
        ebp: 0x7788_99aa,
        eflags: 0x8d7,
        xmm: [[0x55; 16]; 8],
        mxcsr: 0x1f80,
        ..CpuAbi::default()
    };
    compare_leaf_faults(site(entry), base, &bytes, &[cpu]);
}

fn with(words: &[(u32, u32)], more: &[(u32, u32)]) -> Vec<(u32, u32)> {
    [words, more].concat()
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn individual_control_reset_matches() {
    check(CONTROL_RESET, &[(W, 0x1_0000)], 8, |_, k, _, put| {
        put(SP, HARNESS_EXIT);
        // Aligned and not, then over the arguments and under the stack.
        let control = [W, W + 1, W + 2, W + 3, W + 0x100, SP + 4, SP + 8, SP - 0x24];
        put(SP + 0xc, control[k as usize]);
    });
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn individual_control_reset_faults() {
    const END: u32 = W + 0x1000;
    let run = |esp, words: &[(u32, u32)]| fault(CONTROL_RESET, (W, END), esp, words);
    run(END - 0xc, &[]);
    for word in 0..9 {
        run(W + 0x800, &[(W + 0x80c, END - 4 * word)]);
    }
    // The return: the argument is the region's first word.
    run(W - 0xc, &[(W, W + 0x100)]);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn prop_search_reset_matches() {
    const REGIONS: &[(u32, usize)] = &[(0x50_2000, 0x1000), (W, 0x1_0000)];
    check(SEARCH_RESET, REGIONS, 48, |_, k, cpu, put| {
        let [references, tracks, props] = [W, W + 0x100, W + 0x200];
        let (reference, track, prop) = (k % 3, k / 3 % 4, k / 12 % 2);
        cpu.eax = 0x9999_0000 | reference;
        put(SP, HARNESS_EXIT);
        put(REFERENCES, references);
        put(TRACKS, tracks);
        put(PROPS, props);
        put(references + 0x44, W + 0x1000);
        put(props + 0x44, W + 0x3000);
        let at = W + 0x1000 + reference * 0x3c;
        put(at + 8, 0x8888_0000 | prop);
        let handle = if track == 3 {
            NONE
        } else {
            0xe000_0000 | track
        };
        put(at + 0x14, handle);
        // A store whose record, then whose block, lands on address 0.
        let records = match k / 24 * (k % 3) {
            0 => W + 0x2000,
            1 => (track * 0x124).wrapping_neg(),
            _ => (track * 0x124 + 0x70).wrapping_neg(),
        };
        put(tracks + 0x44, records);
    });
}

/// The three stores and one untracked reference to prop 0, from `at`.
fn untracked(at: u32) -> Vec<(u32, u32)> {
    vec![
        (REFERENCES, at),
        (at + 0x44, at + 0x200),
        (at + 0x200 + 8, 0x8888_0000),
        (at + 0x200 + 0x14, NONE),
    ]
}

/// As [`untracked`], with the reference's track 0.
fn tracked(at: u32) -> Vec<(u32, u32)> {
    with(&untracked(at), &[(at + 0x200 + 0x14, 0x6666_0000)])
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn prop_search_reset_faults() {
    const LOW: u32 = 0x50_0000;
    const HIGH: u32 = 0x51_0000;
    const ALL: (u32, u32) = (LOW, HIGH);
    const D: u32 = LOW + 0x400;
    const ABOVE: u32 = LOW + 0x8000;
    const STACK: u32 = LOW + 0x1800;
    let run = |region, esp, words: &[(u32, u32)]| fault(SEARCH_RESET, region, esp, words);

    // The reference and its track.
    run((PROPS, HIGH), ABOVE, &[]);
    run(ALL, STACK, &[(REFERENCES, UNMAPPED)]);
    run(ALL, STACK, &[(REFERENCES, D), (D + 0x44, UNMAPPED)]);
    run(ALL, LOW, &untracked(D));

    // The track's store, record and block.
    let tracks = [(TRACKS, D + 0x100)];
    let from = |records| with(&with(&tracked(D), &tracks), &[(D + 0x144, records)]);
    run((REFERENCES, HIGH), ABOVE + 0x1800, &tracked(ABOVE));
    run(ALL, STACK, &with(&tracked(D), &[(TRACKS, UNMAPPED)]));
    for field in [0x68, 0x69, 0x70, 0x88, 0x90] {
        run(ALL, STACK, &from(HIGH - 0x70 - field));
    }
    // Only the byte before the region's start.
    run(ALL, STACK, &from(LOW - 0x70 - 0x4d));

    // The prop. The reference's track is the region's first word.
    let words = [(REFERENCES, D), (D + 0x44, LOW - 0x14), (LOW, NONE)];
    run(ALL, STACK, &words);
    run((LOW, PROPS), STACK, &untracked(D));
    run(ALL, STACK, &with(&untracked(D), &[(PROPS, UNMAPPED)]));
    let props = |records| with(&untracked(D), &[(PROPS, D + 0x80), (D + 0xc4, records)]);
    for field in [0x32, 0x33, 0x34] {
        run(ALL, STACK, &props(HIGH - field));
    }
    run(ALL, HIGH, &props(D + 0x800));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broad_phase_border_matches() {
    const REGIONS: &[(u32, usize)] = &[(0x51_e000, 0x1000), (W, 0x1_0000)];
    check(BORDER, REGIONS, 68, |_, k, _, put| {
        let [event, collidable, entity, pairs, store] =
            [W, W + 0x100, W + 0x200, W + 0x300, W + 0x400];
        put(SP, HARNESS_EXIT);
        put(SP + 4, event);
        put(event + 4, collidable);
        put(
            collidable + 0x18,
            [1, 1, 0, 2, NONE][k.saturating_sub(63) as usize],
        );
        put(collidable + 0x20, if k == 64 { 0 } else { entity });
        put(entity + 0x30, pairs);
        put(entity + 0x34, [0, 1, 3, 0x8000_0001][k as usize % 4]);
        for pair in 0..4 {
            // The last choice is past the end of a list of three.
            let owner = pair == [0, 2, 3, 1][k as usize / 4 % 4];
            put(pairs + 8 * pair, if owner { 0x2001 } else { 0x2002 });
            let component = [0x4444_0002, NONE, 0, 0xffff_0001][k as usize / 16 % 4];
            put(pairs + 8 * pair + 4, component);
        }
        put(COMPONENTS, store);
        put(store + 0x44, W + 0x1000);
        for component in 0..3 {
            let flags = [NONE, 0x1000, 0xffff_efff][(k + component) as usize % 3];
            put(W + 0x1000 + component * 0xa0 + 4, flags);
        }
    });
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broad_phase_border_faults() {
    const LOW: u32 = 0x51_0000;
    const HIGH: u32 = 0x52_0000;
    const ALL: (u32, u32) = (LOW, HIGH);
    const EVENT: u32 = LOW + 0x100;
    const COLLIDABLE: u32 = LOW + 0x200;
    const ENTITY: u32 = LOW + 0x300;
    const PAIRS: u32 = LOW + 0x400;
    const STORE: u32 = LOW + 0x500;
    const STACK: u32 = LOW + 0x1000;
    let run = |region, esp, words: &[(u32, u32)]| fault(BORDER, region, esp, words);
    let entity = [
        (STACK + 4, EVENT),
        (EVENT + 4, COLLIDABLE),
        (COLLIDABLE + 0x18, 1),
        (COLLIDABLE + 0x20, ENTITY),
    ];
    let listed = |count| with(&entity, &[(ENTITY + 0x34, count), (ENTITY + 0x30, PAIRS)]);

    // The event, the collidable and the entity.
    run(ALL, HIGH - 4, &[]);
    run(ALL, STACK, &[(STACK + 4, UNMAPPED)]);
    run(ALL, STACK, &with(&entity, &[(EVENT + 4, UNMAPPED)]));
    let last = [(EVENT + 4, HIGH - 0x20), (HIGH - 8, 1)];
    run(ALL, STACK, &with(&entity, &last));
    run(ALL, STACK, &with(&entity, &[(COLLIDABLE + 0x20, UNMAPPED)]));
    run(ALL, LOW, &with(&listed(0), &[(LOW + 4, EVENT)]));

    // The property list: its base, a first and a second key, and a value.
    let first = [(COLLIDABLE + 0x20, LOW - 0x34), (LOW, 1)];
    run(ALL, STACK, &with(&entity, &first));
    let pairs = |at| with(&listed(2), &[(ENTITY + 0x30, at)]);
    run(ALL, STACK, &pairs(UNMAPPED));
    run(ALL, STACK, &with(&pairs(HIGH - 8), &[(HIGH - 8, 0x2002)]));
    run(ALL, STACK, &with(&pairs(HIGH - 4), &[(HIGH - 4, 0x2001)]));

    // The component, found by its property and taken as the first.
    let owned = with(&listed(1), &[(PAIRS, 0x2001), (PAIRS + 4, 0x4444_0003)]);
    for words in [owned, listed(0)] {
        run((LOW, COMPONENTS), STACK, &words);
        run(ALL, STACK, &with(&words, &[(COMPONENTS, UNMAPPED)]));
        let store = [(COMPONENTS, STORE), (STORE + 0x44, UNMAPPED)];
        run(ALL, STACK, &with(&words, &store));
    }

    // The return, for another kind and for no entity: the argument is the
    // region's first word.
    let early = [(LOW, EVENT), (EVENT + 4, COLLIDABLE)];
    run(ALL, LOW - 4, &with(&early, &[(COLLIDABLE + 0x18, 2)]));
    run(ALL, LOW - 4, &with(&early, &[(COLLIDABLE + 0x18, 1)]));
}
