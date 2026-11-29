//! The envelope's leaf callees that are Rust, against the lifted originals on
//! the IR interpreter over the image's RAM (docs/engine/sim-world-design.md,
//! P3b and P3d; `engine::record_callees`). The same seeded bytes go into the
//! image's RAM for the lifted function and into a fake guest for the port,
//! and the bytes either touched are compared afterwards.
//!
//! - `gather_change_matches_lifted`: `0x68350` with `0x84270` and `0x84c90`.
//! - `pre_save_net_matches_lifted`: `0x68090`.
//! - `pre_save_leaves_matches_lifted`: `0x16eff0` with `0x11bed0` and `0x14a280`.
//!
//! Needs the user's XBE (`H2_XBE`, or `disc/default.xbe`); skipped without it.
#![cfg(feature = "differential")]

use engine::envelope::{NETWORK, RUN_ENABLED, SESSION, TIME};
use engine::record_callees as port;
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
/// return with `eax` and the stack arguments.
fn lifted_run(mem: &mut FlatMemory, entry: u32, also: &[u32], eax: u32, args: &[u32]) {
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
    cpu.x87.control = 0x027f;
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{entry:#x}: {e}")) {
            Flow::Return { target } if target == EXIT => return,
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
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
        let mut child = |seed: &mut Seed| -> u32 {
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
