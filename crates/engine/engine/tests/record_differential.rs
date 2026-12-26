//! The envelope's leaf callees that are Rust, against the lifted originals on
//! the IR interpreter over the image's RAM (docs/engine/sim-world/sim-world-design.md,
//! P3b and P3d; `engine::record_callees`). The same seeded bytes go into the
//! image's RAM for the lifted function and into a fake guest for the port,
//! and the bytes either touched are compared afterwards.
//!
//! - `need_to_generate_updates_matches_lifted`: `0x835c0`.
//! - `gather_change_matches_lifted`: `0x68350` with `0x84270` and `0x84c90`.
//! - `pre_save_net_matches_lifted`: `0x68090`.
//! - `pre_save_leaves_matches_lifted`: `0x16eff0` with `0x11bed0` and `0x14a280`.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use lifted::Code;
use engine::envelope::{NETWORK, RUN_ENABLED, SESSION, TIME};
use engine::record_callees as port;
use engine::record_close as close;
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, FlatMemory, Flow, Memory};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

struct Seed(u64);

impl Seed {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.next() % n == 0
    }

    fn fill(&mut self, out: &mut [u8]) {
        out.iter_mut().for_each(|b| *b = self.next() as u8);
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        let mut v = vec![0; n];
        self.fill(&mut v);
        v
    }
}

/// The same bytes in the image's RAM and in the fake guest.
struct Both {
    mem: FlatMemory,
    guest: FakeGuest,
}

impl Both {
    fn new(mem: FlatMemory) -> Self {
        Both { mem, guest: FakeGuest::new() }
    }

    fn put(&mut self, at: u32, bytes: &[u8]) {
        assert!(self.mem.load(at, bytes), "{at:#x}");
        self.guest.put(at, bytes);
    }

    fn word(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }

    /// The bytes at `at..at + len` of the image's RAM and of the guest.
    fn both(&mut self, at: u32, len: usize) -> (Vec<u8>, Vec<u8>) {
        let mut lifted = vec![0; len];
        self.mem.read(at, &mut lifted).expect("lifted bytes");
        (lifted, self.guest.bytes(at, len).expect("port bytes"))
    }

    fn same(&mut self, at: u32, len: usize, what: &str) {
        let (lifted, ours) = self.both(at, len);
        if let Some(i) = (0..len).find(|&i| lifted[i] != ours[i]) {
            panic!("{what}: byte {:#x} (at {:#x}): lifted {:#04x}, ported {:#04x}", i, at + i as u32, lifted[i], ours[i]);
        }
    }
}

/// The lifted function at `entry` (and `also`, its callees) run to its
/// return with `eax` and the stack arguments; the `eax` it returns.
fn lifted_run(mem: &mut FlatMemory, entry: u32, also: &[u32], eax: u32, args: &[u32]) -> u32 {
    lifted_run_with_edx(mem, entry, also, eax, 0, args)
}

fn lifted_run_with_edx(
    mem: &mut FlatMemory,
    entry: u32,
    also: &[u32],
    eax: u32,
    edx: u32,
    args: &[u32],
) -> u32 {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    also.iter().for_each(|&f| code.prime(f));
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    for (i, a) in args.iter().enumerate() {
        assert!(mem.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
    }
    let mut cpu = Cpu { eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.gpr[4] = STACK;
    cpu.gpr[0] = eax;
    cpu.gpr[2] = edx;
    cpu.x87.control = 0x027f;
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return cpu.gpr[0];
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return cpu.gpr[0],
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

#[test]
fn need_to_generate_updates_matches_lifted() {
    const MEMBER: u32 = 0x0076_0000;
    let Some(ram) = image_ram() else { return };
    // Include a waiting change even when the world gate should suppress it.
    for (world, mode, session, state, session_mode, current) in [
        (0, 2, MEMBER, 3, 4, 8),
        (NET_BLOCK, 3, MEMBER, 3, 4, 8),
        (NET_BLOCK, 2, 0, 3, 4, 8),
        (NET_BLOCK, 2, MEMBER, u32::MAX, 4, 8),
        (NET_BLOCK, 2, MEMBER, 2, 4, 8),
        (NET_BLOCK, 2, MEMBER, 3, 4, 8),
        (NET_BLOCK, 5, MEMBER, 8, 4, 8),
        (NET_BLOCK, 2, MEMBER, 9, 4, 8),
        (NET_BLOCK, 2, MEMBER, 5, 3, 8),
        (NET_BLOCK, 2, MEMBER, 5, 4, 7),
        (NET_BLOCK, 2, MEMBER, 5, 4, 0x107),
    ] {
        for waiting in [0, 0x80] {
            let mut b = Both::new(ram.clone());
            b.word(SESSION_BLOCK + 4, world);
            b.word(NET_BLOCK + 8, mode);
            b.put(SESSION_BLOCK + 0x84, &[waiting]);
            b.word(SESSION_BLOCK + 0xc, session);
            b.word(SESSION_BLOCK + 0x18, 7);
            b.word(MEMBER + 0x741c, state);
            b.word(MEMBER + 0x4980, session_mode);
            b.word(MEMBER + 0x7618, current);
            let original = lifted_run_with_edx(
                &mut b.mem, 0x0008_35c0, &[], 0x1234_56ff, SESSION_BLOCK, &[],
            );
            let due = port::need_to_generate_updates(&b.guest, SESSION_BLOCK).unwrap();
            assert_eq!(
                u32::from(due), original & 0xff,
                "world {world:#x} mode {mode} session {session:#x} state {state} \
                 session mode {session_mode} current {current} waiting {waiting}"
            );
        }
    }
}

#[test]
fn pending_change_still_reads_the_member_value() {
    let mut guest = FakeGuest::new();
    // Put the state and the final comparison on different FakeGuest pages.
    let member = 0x0076_0b00;
    guest.put_u32(SESSION_BLOCK + 4, NET_BLOCK)
        .put_u32(NET_BLOCK + 8, 2)
        .put_u8(SESSION_BLOCK + 0x84, 1)
        .put_u32(SESSION_BLOCK + 0xc, member)
        .put_u32(member + 0x741c, 5)
        .put_u32(member + 0x4980, 4)
        .put_u32(SESSION_BLOCK + 0x18, 7);
    assert!(port::need_to_generate_updates(&guest, SESSION_BLOCK).is_err());
    guest.put_u32(member + 0x7618, 7);
    assert!(port::need_to_generate_updates(&guest, SESSION_BLOCK).unwrap());
}

// ---- 0x68350: the gather's player-set change ----

const SESSION_BLOCK: u32 = 0x0078_0000;
const SESSION_LEN: usize = 0xd00;
const NET_BLOCK: u32 = 0x0079_0000;
const NET_LEN: usize = 0x1000;
const CLOCK: u32 = 0x007a_0000;
const FLAG: u32 = 0x007b_0000;
const FLAG_LEN: usize = 0x80;

#[test]
fn gather_change_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let mut seed = Seed(0x0068_3500_0012_3457);
    let (mut waited, mut matched_any, mut reset_any, mut slot_any) = (0, 0, 0, 0);
    for case in 0..500 {
        let mut b = Both::new(ram.clone());
        let mut session = seed.bytes(SESSION_LEN);
        // The block's own words, over the random bytes.
        let waiting = !seed.one_in(5);
        session[0x84] = u8::from(waiting) * (1 + (seed.next() % 3) as u8);
        session[4..8].copy_from_slice(&NET_BLOCK.to_le_bytes());
        let mask = seed.next() & 0xffff;
        session[0x1c..0x20].copy_from_slice(&mask.to_le_bytes());
        let peers_in_use = seed.next() & 0xffff;
        session[0x88..0x8c].copy_from_slice(&peers_in_use.to_le_bytes());
        for i in 0..16usize {
            let entry = 0x8c + 0xb4 * i;
            // Mostly not held.
            session[entry + 0xc] = u8::from(seed.one_in(4));
            // Half of the peers carry an address the roster holds.
            if seed.one_in(2) {
                let k = (seed.next() % 16) as usize;
                let roster: Vec<u8> = session[0x24 + 6 * k..0x24 + 6 * k + 6].to_vec();
                session[entry + 0x14..entry + 0x1a].copy_from_slice(&roster);
            }
        }
        let mut net = seed.bytes(NET_LEN);
        let mode = [1u32, 2, 3, 4, 5][(seed.next() % 5) as usize];
        net[8..12].copy_from_slice(&mode.to_le_bytes());
        for i in 0..16usize {
            let slot = 0x7c + 0x88 * i;
            if seed.one_in(3) {
                net[slot..slot + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            }
            net[slot + 0x25] = u8::from(seed.one_in(2));
        }
        b.put(SESSION_BLOCK, &session);
        b.put(NET_BLOCK, &net);
        b.word(SESSION, SESSION_BLOCK);
        b.word(TIME, CLOCK);
        b.put(CLOCK, &seed.bytes(0x20));
        let record = seed.bytes(FLAG_LEN);
        b.put(FLAG, &record);

        // The lifted function: `eax` the destination, the flag on the stack.
        lifted_run(&mut b.mem, 0x0006_8350, &[0x0008_4270, 0x0008_4c90], FLAG + 4, &[FLAG]);
        port::gather_change(&mut b.guest, FLAG).expect("mapped");

        b.same(FLAG, FLAG_LEN, &format!("case {case}: the record's change"));
        b.same(SESSION_BLOCK, SESSION_LEN, &format!("case {case}: the session block"));
        b.same(NET_BLOCK, NET_LEN, &format!("case {case}: the network block"));
        waited += usize::from(waiting);
        let (after, _) = b.both(SESSION_BLOCK, SESSION_LEN);
        matched_any += usize::from(after[0x84] == 0 && waiting);
        for i in 0..16usize {
            let entry = 0x8c + 0xb4 * i;
            reset_any += usize::from(waiting && after[entry + 0xc] == 1 && session[entry + 0xc] == 0 && peers_in_use & (1 << i) != 0);
        }
        let (net_after, _) = b.both(NET_BLOCK, NET_LEN);
        slot_any += (0..16usize).filter(|i| net_after[0x7c + 0x88 * i + 0x24] == 1 && net[0x7c + 0x88 * i + 0x24] != 1).count();
    }
    assert!(waited > 300 && matched_any > 300, "the cases wait for a change ({waited}, {matched_any})");
    assert!(reset_any > 200, "peers are reset in the cases ({reset_any})");
    assert!(slot_any > 50, "the network slots are marked in the cases ({slot_any})");
}

// ---- 0x68090: the first pre-save entry ----

#[test]
fn pre_save_net_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let mut seed = Seed(0x0068_0900_dead_beef);
    let mut asked = 0;
    for case in 0..400 {
        let mut b = Both::new(ram.clone());
        let mut net = seed.bytes(0x40);
        let mode = [1u32, 2, 3, 4, 5][(seed.next() % 5) as usize];
        net[8..12].copy_from_slice(&mode.to_le_bytes());
        net[0x2e] = (seed.next() % 2) as u8;
        b.put(NET_BLOCK, &net);
        b.word(NETWORK, NET_BLOCK);
        b.put(RUN_ENABLED, &[u8::from(!seed.one_in(4)) * (1 + (seed.next() % 2) as u8)]);
        // The argument is a dword on the stack; the code reads its low byte.
        let flags = seed.next();
        lifted_run(&mut b.mem, 0x0006_8090, &[], 0, &[flags]);
        port::pre_save_net(&mut b.guest, flags).expect("mapped");
        b.same(NET_BLOCK, 0x40, &format!("case {case}: the network block"));
        let (after, _) = b.both(NET_BLOCK, 0x40);
        asked += usize::from(after[0x2e] == 1 && net[0x2e] == 0);
    }
    assert!(asked > 20, "the request is set in the cases ({asked})");
}

// ---- 0x16eff0: the third pre-save entry ----

const GLOBALS_AT: u32 = 0x004e_8c20;
const USERS_BLOCK: u32 = 0x0078_1000;
const OUTPUT_AT: u32 = 0x0051_0c70;
const OUTPUT: u32 = 0x007c_0000;
const LEAF_WORD: u32 = 0x0046_86c4;
const RECORDS: u32 = 0x004e_9c8c;
const BSP_AT: u32 = 0x004e_033c;
const LEAVES_AT: u32 = 0x004e_0348;
const BSP: u32 = 0x007d_0000;
const NODES: u32 = 0x007d_1000;
const PLANES: u32 = 0x007d_4000;
const LEAF_BLOCK: u32 = 0x007e_0000;
const LEAF_TABLE: u32 = 0x007e_1000;
const NODE_COUNT: u32 = 96;
const PLANE_COUNT: u32 = 40;
const LEAF_COUNT: u32 = 64;

/// A float that is sometimes a plane's exact boundary, a zero, or a NaN.
fn float(seed: &mut Seed) -> f32 {
    match seed.next() % 12 {
        0 => 0.0,
        1 => f32::NAN,
        2 => 1.0,
        3 => -1.0,
        _ => (seed.next() % 20001) as f32 / 100.0 - 100.0,
    }
}

/// A random BSP whose children point forward (so a walk ends): each node an
/// `u16` plane index and two 24-bit children, an index, a leaf (bit 23 set
/// with an index) or `-1`.
fn tree(seed: &mut Seed) -> (Vec<u8>, Vec<u8>) {
    let mut nodes = Vec::new();
    for i in 0..NODE_COUNT {
        let plane = (seed.next() % PLANE_COUNT) as u16;
        let child = |seed: &mut Seed| -> u32 {
            match seed.next() % 5 {
                0 => 0x00ff_ffff,
                1 | 2 if i + 1 < NODE_COUNT => i + 1 + seed.next() % (NODE_COUNT - i - 1),
                _ => 0x0080_0000 | (seed.next() % LEAF_COUNT),
            }
        };
        let (a, c) = (child(seed), child(seed));
        let mut node = [0u8; 8];
        node[0..2].copy_from_slice(&plane.to_le_bytes());
        node[2..5].copy_from_slice(&a.to_le_bytes()[..3]);
        node[5..8].copy_from_slice(&c.to_le_bytes()[..3]);
        nodes.extend_from_slice(&node);
    }
    let mut planes = Vec::new();
    for _ in 0..PLANE_COUNT * 4 {
        planes.extend_from_slice(&float(seed).to_le_bytes());
    }
    (nodes, planes)
}

#[test]
fn pre_save_leaves_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let mut seed = Seed(0x016e_ff00_5eed_1234);
    let (mut wrote, mut with_leaf, mut without) = (0, 0, 0);
    for case in 0..400 {
        let mut b = Both::new(ram.clone());
        let (nodes, planes) = tree(&mut seed);
        b.put(NODES, &nodes);
        b.put(PLANES, &planes);
        b.put(BSP, &[0; 0x10]);
        b.word(BSP + 4, NODES);
        b.word(BSP + 0xc, PLANES);
        b.word(BSP_AT, BSP);
        b.put(LEAF_BLOCK, &[0; 0x40]);
        b.word(LEAF_BLOCK + 0x30, LEAF_TABLE);
        b.word(LEAVES_AT, LEAF_BLOCK);
        b.put(LEAF_TABLE, &seed.bytes(LEAF_COUNT as usize * 8));
        let word: u16 = if seed.one_in(5) { 0xffff } else { (seed.next() % 7) as u16 };
        b.put(LEAF_WORD, &word.to_le_bytes());
        // The four records' points.
        for i in 0..4u32 {
            let mut point = Vec::new();
            for _ in 0..3 {
                point.extend_from_slice(&float(&mut seed).to_le_bytes());
            }
            b.put(RECORDS + 0x358 * i, &point);
        }
        // The users' player handles.
        b.word(GLOBALS_AT, USERS_BLOCK);
        let mut users = vec![0u8; 0x20];
        for i in 0..4usize {
            let handle = if seed.one_in(3) { u32::MAX } else { seed.next() };
            users[0xc + 4 * i..0x10 + 4 * i].copy_from_slice(&handle.to_le_bytes());
        }
        b.put(USERS_BLOCK, &users);
        b.word(OUTPUT_AT, OUTPUT);
        b.put(OUTPUT, &seed.bytes(0x20));
        let flags = (if seed.one_in(4) { 0x10 } else { 0 }) | (seed.next() & 0xf);
        lifted_run(&mut b.mem, 0x0016_eff0, &[0x0011_bed0, 0x0014_a280], 0, &[flags]);
        port::pre_save_leaves(&mut b.guest, flags).expect("mapped");
        b.same(OUTPUT, 0x20, &format!("case {case}: the output array"));
        let (after, _) = b.both(OUTPUT, 0x20);
        if flags & 0x10 == 0 {
            wrote += 1;
            for i in 0..4usize {
                let value = i32::from_le_bytes(after[4 + 4 * i..8 + 4 * i].try_into().unwrap());
                if value == -1 { without += 1 } else { with_leaf += 1 }
            }
        }
    }
    assert!(wrote > 200 && with_leaf > 50 && without > 50, "the cases reach leaves and none ({wrote}, {with_leaf}, {without})");
}

// ---- 0x69a00 and 0x69b50: the close's forwarding to the clients ----
//
// One world for both and for the unit-moving test `0x1a1d55`: a forest of
// forty objects (parents, children, siblings, `+0x24c` chains, slot weapons),
// four weapon tags with records and magazines, sixteen players, a network
// block with its slots, peer views and their areas, and the tick record's
// entries and controls.

const OBJECTS_AT: u32 = 0x004e_0300;
const PLAYERS_AT: u32 = 0x004e_8c24;
const TAGS_AT: u32 = 0x004e_3b44;
const MOVING_A: u32 = 0x004e_034c;
const MOVING_B: u32 = 0x0051_0c94;

const WORLD: u32 = 0x0070_0000;
const WORLD_LEN: usize = 0x000e_0000;
const OBJ_HDR: u32 = 0x0070_0000;
const OBJ_DATA: u32 = 0x0070_1000;
const BODIES: u32 = 0x0071_0000;
const BODY_BYTES: u32 = 0x400;
const OBJECT_COUNT: u32 = 40;
const TAG_TABLE: u32 = 0x0072_0000;
const TAG_DEFS: u32 = 0x0072_1000;
const TAG_RECORDS: u32 = 0x0072_2000;
const TAG_MAGAZINES: u32 = 0x0072_3000;
const PLAYERS_HDR: u32 = 0x0073_0000;
const PLAYERS_DATA: u32 = 0x0073_1000;
const NET: u32 = 0x0074_0000;
const PEER_SESSION: u32 = 0x0075_0000;
const SESSION_TABLE: u32 = 0x0075_1000;
const VIEWS: u32 = 0x0076_0000;
const AREAS: u32 = 0x0077_0000;
const AREA_STRIDE: u32 = 0x6000;
const AREA_OFFSET: u32 = 0x100;
const RECORD: u32 = 0x007c_0000;
const MOVING: u32 = 0x007d_0000;

const ADDRESSES: [[u8; 6]; 3] = [[1, 2, 3, 4, 5, 6], [9, 8, 7, 6, 5, 4], [0xaa, 0, 0xbb, 0, 0xcc, 0]];
/// The callees of both forwarders (the packers added by each test).
const FORWARD_CALLEES: [u32; 15] = [
    0x69470, 0x82d20, 0x82b70, 0x82c10, 0x82ac0, 0x1a1d55, 0xba1d0, 0x24590, 0xbadc0, 0xa5930, 0xa5980, 0xcbd50, 0xc7100, 0x1d09d0,
    0x1d0ad0,
];

fn handle(i: u32) -> u32 {
    ((0x4000 + i) << 16) | i
}

fn pick_handle(seed: &mut Seed) -> u32 {
    if seed.one_in(4) { u32::MAX } else { handle(seed.next() % OBJECT_COUNT) }
}

/// A float for a velocity or a threshold: mostly small, sometimes a zero or
/// a NaN.
fn small(seed: &mut Seed) -> f32 {
    match seed.next() % 10 {
        0 => 0.0,
        1 => f32::NAN,
        _ => (seed.next() % 2001) as f32 / 100.0 - 10.0,
    }
}

fn put_u32(v: &mut [u8], at: usize, x: u32) {
    v[at..at + 4].copy_from_slice(&x.to_le_bytes());
}

fn put_f32(v: &mut [u8], at: usize, x: f32) {
    put_u32(v, at, x.to_bits());
}

/// A byte that is often one of the flag values the code tests.
fn flaggy(seed: &mut Seed) -> u8 {
    match seed.next() % 6 {
        0 => 0x80,
        1 => 0xa0,
        2 => 1,
        3 => 2,
        4 => 0,
        _ => seed.next() as u8,
    }
}

/// The objects' bodies: structure from a random forest, the rest flag-like bytes.
fn bodies(seed: &mut Seed) -> Vec<Vec<u8>> {
    let parent: Vec<u32> = (0..OBJECT_COUNT).map(|i| if i > 0 && !seed.one_in(3) { handle(seed.next() % i) } else { u32::MAX }).collect();
    let mut child = vec![u32::MAX; OBJECT_COUNT as usize];
    let mut sibling = vec![u32::MAX; OBJECT_COUNT as usize];
    let mut last = vec![u32::MAX; OBJECT_COUNT as usize];
    for i in 0..OBJECT_COUNT as usize {
        if parent[i] == u32::MAX {
            continue;
        }
        let p = (parent[i] & 0xffff) as usize;
        if child[p] == u32::MAX {
            child[p] = handle(i as u32);
        } else {
            sibling[(last[p] & 0xffff) as usize] = handle(i as u32);
        }
        last[p] = handle(i as u32);
    }
    (0..OBJECT_COUNT)
        .map(|i| {
            let mut v: Vec<u8> = (0..BODY_BYTES).map(|_| flaggy(seed)).collect();
            put_u32(&mut v, 0, seed.next() % 4);
            put_u32(&mut v, 0xc, sibling[i as usize]);
            put_u32(&mut v, 0x10, child[i as usize]);
            put_u32(&mut v, 0x14, parent[i as usize]);
            v[0xaa] = (seed.next() % 4) as u8;
            put_u32(&mut v, 0xb4, u32::MAX);
            for k in 0..3 {
                put_f32(&mut v, 0x88 + 4 * k, small(seed));
            }
            v[0xc1] = (seed.next() % 2) as u8;
            let tied = seed.next();
            put_u32(&mut v, 0xd4, if seed.one_in(3) { u32::MAX } else { tied });
            put_u32(&mut v, 0x13c, if seed.one_in(2) { u32::MAX } else { 1 });
            v[0x212] = [0xff, 0, 1, 2, 3][(seed.next() % 5) as usize];
            v[0x213] = [0xff, 0, 1, 2, 3][(seed.next() % 5) as usize];
            for k in 0..4 {
                let h = pick_handle(seed);
                put_u32(&mut v, 0x218 + 4 * k, h);
            }
            let link = if i == 0 || seed.one_in(3) { u32::MAX } else { handle(seed.next() % i.min(8)) };
            put_u32(&mut v, 0x24c, link);
            v
        })
        .collect()
}

struct World {
    mode: u32,
    entries: u32,
    controls: u32,
}

/// The world, the same bytes in the image's RAM and the fake guest.
fn world(seed: &mut Seed, b: &mut Both) -> World {
    // The objects.
    let mut header = vec![0u8; 0x100];
    put_u32(&mut header, 0x24, 12);
    put_u32(&mut header, 0x38, OBJECT_COUNT);
    put_u32(&mut header, 0x44, OBJ_DATA);
    b.put(OBJ_HDR, &header);
    b.word(OBJECTS_AT, OBJ_HDR);
    let mut data = Vec::new();
    for i in 0..OBJECT_COUNT {
        let mut d = [0u8; 12];
        d[0..2].copy_from_slice(&(0x4000 + i as u16).to_le_bytes());
        d[3] = (seed.next() % 4) as u8;
        d[8..12].copy_from_slice(&(BODIES + BODY_BYTES * i).to_le_bytes());
        data.extend_from_slice(&d);
    }
    b.put(OBJ_DATA, &data);
    for (i, body) in bodies(seed).iter().enumerate() {
        b.put(BODIES + BODY_BYTES * i as u32, body);
    }
    // Four weapon tags: records (0x40 bytes: a magazine index at +8, a kind
    // at +0xc) and magazines (0xec bytes: a word at +0x34).
    b.put(TAG_TABLE, &[0u8; 0x40]);
    b.word(TAGS_AT, TAG_TABLE);
    for t in 0..4u32 {
        let mut def = vec![0u8; 0x400];
        let records = seed.next() % 4;
        let magazines = seed.next() % 5;
        put_u32(&mut def, 0x2c8, records);
        put_u32(&mut def, 0x2cc, TAG_RECORDS + 0x100 * t);
        put_u32(&mut def, 0x2d0, magazines);
        put_u32(&mut def, 0x2d4, TAG_MAGAZINES + 0x400 * t);
        b.put(TAG_DEFS + 0x400 * t, &def);
        b.word(TAG_TABLE + 16 * t + 8, TAG_DEFS + 0x400 * t);
        let mut recs = vec![0u8; 0x100];
        for r in 0..4usize {
            let index = (seed.next() % 6) as i16 - 1;
            recs[0x40 * r + 8..0x40 * r + 10].copy_from_slice(&index.to_le_bytes());
            let kind = (seed.next() % 4) as i16;
            recs[0x40 * r + 0xc..0x40 * r + 0xe].copy_from_slice(&kind.to_le_bytes());
        }
        b.put(TAG_RECORDS + 0x100 * t, &recs);
        let mut mags = vec![0u8; 0x400];
        for k in 0..4usize {
            let word = (seed.next() % 3) as u16;
            mags[0xec * k + 0x34..0xec * k + 0x36].copy_from_slice(&word.to_le_bytes());
        }
        b.put(TAG_MAGAZINES + 0x400 * t, &mags);
    }
    // The players.
    let mut players_header = vec![0u8; 0x100];
    put_u32(&mut players_header, 0x44, PLAYERS_DATA);
    b.put(PLAYERS_HDR, &players_header);
    b.word(PLAYERS_AT, PLAYERS_HDR);
    let mut players = seed.bytes(16 * 0x21c);
    for p in 0..16usize {
        let unit = pick_handle(seed);
        put_u32(&mut players, 0x21c * p + 0x2c, unit);
    }
    b.put(PLAYERS_DATA, &players);
    // The network block: mode, session, peers, entry slots and control slots.
    let mode = [2u32, 3, 4, 4, 5][(seed.next() % 5) as usize];
    let mut net = seed.bytes(0x1300);
    put_u32(&mut net, 4, PEER_SESSION);
    put_u32(&mut net, 8, mode);
    for k in 0..15usize {
        let view = if seed.one_in(4) { 0 } else { VIEWS + 0x100 * (seed.next() % 4) };
        put_u32(&mut net, 0x40 + 4 * k, view);
    }
    for i in 0..16usize {
        let at = 0x7c + 0x88 * i;
        let index = if seed.one_in(4) { u32::MAX } else { seed.next() % 16 };
        put_u32(&mut net, at, index);
        let player = (seed.next() & 0xffff_0000) | (seed.next() % 16);
        put_u32(&mut net, at + 4, player);
        net[at + 0x18..at + 0x1e].copy_from_slice(&ADDRESSES[(seed.next() % 3) as usize]);
        let at = 0x8fc + 0x90 * i;
        let index = if seed.one_in(4) { u32::MAX } else { seed.next() % 16 };
        put_u32(&mut net, at, index);
        let unit = pick_handle(seed);
        put_u32(&mut net, at + 4, unit);
    }
    b.put(NET, &net);
    b.word(NETWORK, NET);
    let mut session = vec![0u8; 0x2100];
    put_u32(&mut session, 0x20a4, SESSION_TABLE);
    b.put(PEER_SESSION, &session);
    b.put(SESSION_TABLE, &seed.bytes(0x2100));
    // The views and their (zeroed) areas.
    for k in 0..4u32 {
        let mut view = seed.bytes(0x100);
        view[2] = [2u8, 4, 4, 1, 3][(seed.next() % 5) as usize];
        let area = AREAS + AREA_STRIDE * k + AREA_OFFSET;
        put_u32(&mut view, 8, area.wrapping_sub(0x5098));
        view[0x14..0x1a].copy_from_slice(&ADDRESSES[(seed.next() % 3) as usize]);
        b.put(VIEWS + 0x100 * k, &view);
        b.put(AREAS + AREA_STRIDE * k, &vec![0u8; AREA_STRIDE as usize]);
    }
    // The tick record's entries (`+0xc`, 0x5c bytes each) and controls
    // (`+0x610`, 0x7c bytes each), with their handles and floats.
    let mut record = seed.bytes(0x1000);
    for i in 0..16usize {
        let at = 0xc + 0x5c * i;
        let tail = pick_handle(seed);
        put_u32(&mut record, at + 0x34, tail);
        for k in [0x50, 0x54] {
            put_f32(&mut record, at + k, small(seed));
        }
        let at = 0x610 + 0x7c * i;
        for k in [0x34, 0x38, 0x3c, 0x74, 0x78] {
            put_f32(&mut record, at + k, float(seed));
        }
        let tail = pick_handle(seed);
        put_u32(&mut record, at + 0x58, tail);
    }
    b.put(RECORD, &record);
    // The moving test's two threshold records.
    b.put(MOVING, &[0u8; 0x400]);
    b.word(MOVING_A, MOVING);
    b.word(MOVING + 0x134, MOVING + 0x100);
    let threshold = small(seed).to_bits();
    b.word(MOVING + 0x100 + 0x3c, threshold);
    b.word(MOVING_B, MOVING + 0x200);
    let threshold = small(seed).to_bits();
    b.word(MOVING + 0x200 + 0x294, threshold);
    World { mode, entries: RECORD + 0xc, controls: RECORD + 0x610 }
}

/// The objects' bodies and the areas' bytes: what the forwarders write.
fn written(b: &mut Both) -> (Vec<u8>, Vec<u8>) {
    let (bodies, _) = b.both(BODIES, (BODY_BYTES * OBJECT_COUNT) as usize);
    let (areas, _) = b.both(AREAS, (AREA_STRIDE * 4) as usize);
    (bodies, areas)
}

/// How many stored 0x34-byte records the areas hold with a tail's handle
/// set, and how many with a weapon flag byte.
fn tails(areas: &[u8]) -> (usize, usize) {
    let (mut handles, mut flags) = (0, 0);
    for k in 0..4usize {
        let area = &areas[AREA_STRIDE as usize * k + AREA_OFFSET as usize..];
        let mask = u32::from_le_bytes(area[0x10..0x14].try_into().unwrap());
        for slot in (0..32usize).filter(|s| mask >> s & 1 != 0) {
            let record = &area[0x18 + 0x34 * slot..0x18 + 0x34 * (slot + 1)];
            handles += usize::from(record[0x28..0x2c] != [0xff; 4] && record[0x28..0x2c] != [0; 4]);
            flags += usize::from(record[0x18..0x1c].iter().any(|&b| b != 0));
        }
    }
    (handles, flags)
}

#[test]
fn close_entries_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let mut seed = Seed(0x0069_a000_0c10_5e01);
    let (mut stored, mut cleared, mut handles, mut flags) = (0, 0, 0, 0);
    for case in 0..300 {
        let mut b = Both::new(ram.clone());
        let w = world(&mut seed, &mut b);
        let mask = seed.next() | seed.next();
        let before = written(&mut b);
        let mut also = FORWARD_CALLEES.to_vec();
        also.push(0x823d0);
        lifted_run(&mut b.mem, 0x0006_9a00, &also, w.entries, &[NET, mask]);
        close::close_entries(&mut b.guest, NET, w.entries, mask).expect("mapped");
        b.same(WORLD, WORLD_LEN, &format!("case {case}: the world (mode {})", w.mode));
        let after = written(&mut b);
        stored += usize::from(before.1 != after.1);
        cleared += usize::from(before.0 != after.0);
        let (h, f) = tails(&after.1);
        (handles, flags) = (handles + h, flags + f);
    }
    assert!(stored > 150 && cleared > 20 && handles > 20 && flags > 20, "the cases reach the forwarding ({stored}, {cleared}, {handles}, {flags})");
}

#[test]
fn close_controls_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let mut seed = Seed(0x0069_b500_0c10_5e02);
    let (mut stored, mut cleared, mut handles, mut flags) = (0, 0, 0, 0);
    for case in 0..300 {
        let mut b = Both::new(ram.clone());
        let w = world(&mut seed, &mut b);
        let set = seed.next() | seed.next();
        let before = written(&mut b);
        let mut also = FORWARD_CALLEES.to_vec();
        also.push(0x824d0);
        lifted_run(&mut b.mem, 0x0006_9b50, &also, w.controls, &[NET, set]);
        close::close_controls(&mut b.guest, NET, w.controls, set).expect("mapped");
        b.same(WORLD, WORLD_LEN, &format!("case {case}: the world (mode {})", w.mode));
        let after = written(&mut b);
        stored += usize::from(before.1 != after.1);
        cleared += usize::from(before.0 != after.0);
        let (h, f) = tails(&after.1);
        (handles, flags) = (handles + h, flags + f);
    }
    assert!(stored > 150 && cleared > 20 && handles > 20 && flags > 20, "the cases reach the forwarding ({stored}, {cleared}, {handles}, {flags})");
}

#[test]
fn unit_moving_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let mut seed = Seed(0x01a1_d550_0c10_5e03);
    let (mut yes, mut no) = (0, 0);
    for case in 0..400 {
        let mut b = Both::new(ram.clone());
        world(&mut seed, &mut b);
        let unit = handle(seed.next() % OBJECT_COUNT);
        let lifted = lifted_run(&mut b.mem, 0x001a_1d55, &[0xba1d0, 0x24590, 0x1d09d0, 0x1d0ad0], 0, &[unit]) & 0xff;
        let ours = close::unit_moving(&b.guest, unit).expect("mapped");
        assert_eq!(lifted, u32::from(ours), "case {case}: unit {unit:#x}");
        if ours {
            yes += 1;
        } else {
            no += 1;
        }
    }
    assert!(yes > 50 && no > 50, "the unit moves and does not ({yes}, {no})");
}
