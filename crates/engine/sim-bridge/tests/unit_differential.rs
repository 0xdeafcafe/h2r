//! The typed unit entries against their lifted bodies (docs/engine/
//! sim-world-design.md, slices K2 and K3): the lifted function runs on the
//! IR interpreter over the image's RAM with only the callees it calls
//! stubbed, and the typed entry runs as an async entry on a guest holding
//! the same RAM with each awaited guest call answered by the same stub.
//! The two must make the same calls (target, the registers and stack
//! arguments the callee reads, and the memory behind the pointers it is
//! given), answer the same, and leave every byte of RAM but the dead stack
//! the same.
//!
//! Stubs answer from a seed: a truth value, a name from the image's own
//! string ids, or a pointer into a seeded block, and write what the real
//! callee writes through its out pointers.
//!
//! Needs the user's XBE (`lifted::image`); skipped without it.

use guest_layout::entry::{self, EntryFuture, GuestCall, Regs};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, FlatMemory, Flow};
use lifted::Code;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
const NONE: u32 = u32::MAX;

// The world's layout, all in RAM the image leaves free.
const OBJ_ARRAY: u32 = 0x0060_0000;
const OBJ_BITMAP: u32 = 0x0060_00c0;
const OBJ_DATA: u32 = 0x0060_0100;
const UNIT_BODY: u32 = 0x0060_1000;
const PARENT_BODY: u32 = 0x0060_1800;
const BODY_SIZE: u32 = 0x800;
const TAGS: u32 = 0x0060_6000;
const DEFS: u32 = 0x0060_7000;
const SEATS: u32 = 0x0060_b000;
const REQUEST: u32 = 0x0060_c000;
const VECTOR: u32 = 0x0060_c100;
const RECORD_BLOCK: u32 = 0x0060_d000;
const POSITION_BLOCK: u32 = 0x0060_e000;
const UNIT: u32 = 0xe200_0000;
const PARENT: u32 = 0xe201_0001;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }
    fn float(&mut self) -> u32 {
        (self.below(2000) as f32 / 100.0 - 10.0).to_bits()
    }
}

/// Memory both sides' stubs read and write.
trait Ram {
    fn get(&self, at: u32) -> u32;
    fn put(&mut self, at: u32, v: u32);
}
struct Flat<'a>(&'a mut FlatMemory);
impl Ram for Flat<'_> {
    fn get(&self, at: u32) -> u32 {
        self.0.read_u32(at).expect("a mapped word")
    }
    fn put(&mut self, at: u32, v: u32) {
        assert!(self.0.load(at, &v.to_le_bytes()), "{at:#x}");
    }
}
struct Guest<'a>(&'a mut dyn GuestMemory);
impl Ram for Guest<'_> {
    fn get(&self, at: u32) -> u32 {
        self.0.u32(at).expect("a mapped word")
    }
    fn put(&mut self, at: u32, v: u32) {
        self.0.write(at, &v.to_le_bytes()).expect("a mapped word");
    }
}

const EAX: usize = 0;
const ECX: usize = 1;
const EDX: usize = 2;
const EBX: usize = 3;
const ESI: usize = 4;
const EDI: usize = 5;
/// `dl` alone.
const DL: usize = 6;
/// `xmm0`'s low lane.
const XMM0: usize = 7;
/// `bl` alone.
const BL: usize = 8;

#[derive(Clone, Copy)]
enum Src {
    Reg(usize),
    Arg(usize),
}

/// How one callee is called and what it reads.
struct Callee {
    target: u32,
    /// Stack arguments (the callee pops them).
    args: usize,
    /// The registers it reads, by the indices above.
    regs: &'static [usize],
    /// Stack arguments compared under a mask: a byte argument (`0xff`) or a
    /// pointer into the caller's own frame (`0`).
    masks: &'static [(usize, u32)],
    /// Words behind a pointer it reads: the pointer and how many.
    reads: &'static [(Src, usize)],
}

/// A call as the callee gets it: every register and stack argument.
struct Raw {
    target: u32,
    regs: [u32; 9],
    args: Vec<u32>,
}

impl Raw {
    fn new(target: u32, r: [u32; 6], xmm0: u32, args: Vec<u32>) -> Self {
        Raw { target, regs: [r[0], r[1], r[2], r[3], r[4], r[5], r[2] & 0xff, xmm0, r[3] & 0xff], args }
    }
}

/// One call as both sides log it: what the callee reads.
#[derive(Debug, PartialEq, Eq, Clone)]
struct Seen {
    target: u32,
    regs: Vec<u32>,
    args: Vec<u32>,
    memory: Vec<u32>,
}

fn seen(c: &Callee, raw: &Raw, ram: &dyn Ram) -> Seen {
    let mut memory = Vec::new();
    for &(src, n) in c.reads {
        let p = match src {
            Src::Reg(i) => raw.regs[i],
            Src::Arg(i) => raw.args[i],
        };
        // A null pointer is a callee told to write nothing.
        for i in 0..if p == 0 { 0 } else { n } {
            memory.push(ram.get(p + 4 * i as u32));
        }
    }
    let mut args = raw.args.clone();
    for &(i, mask) in c.masks {
        args[i] &= mask;
    }
    Seen { target: c.target, regs: c.regs.iter().map(|&i| raw.regs[i]).collect(), args, memory }
}

/// What the callee answers and writes, from the call's place.
type Answer<'a> = &'a dyn Fn(usize, &Raw, &mut dyn Ram) -> u32;

fn image_ram() -> Option<FlatMemory> {
    let image = lifted::image::Image::get()?;
    let mut mem = image.ram.clone();
    mem.bytes.truncate(RAM);
    Some(mem)
}

fn put(mem: &mut FlatMemory, at: u32, v: u32) {
    assert!(mem.load(at, &v.to_le_bytes()), "{at:#x}");
}

fn put8(mem: &mut FlatMemory, at: u32, v: &[u8]) {
    assert!(mem.load(at, v), "{at:#x}");
}

/// The registers a leaf reads at entry.
#[derive(Clone, Copy, Default)]
struct Init {
    eax: u32,
    ecx: u32,
    esi: u32,
    edi: u32,
}

/// What of the answer is compared: the whole of `eax`, its low byte, or
/// only whether the low byte is zero.
#[derive(Clone, Copy)]
enum Cmp {
    /// Nothing: the entry returns no value.
    Skip,
    Full,
    Byte,
    Truth,
}

/// The lifted function `entry` run on `mem` with `stack` words above its
/// return address, its calls into `callees` answered by `answer`.
fn lifted(entry: u32, stack: &[u32], init: Init, callees: &[Callee], answer: Answer, mem: &mut FlatMemory) -> (Vec<Seen>, u32) {
    let image = lifted::image::Image::get().expect("image");
    let mut code = image.original();
    code.prime(entry);
    assert!(mem.load(STACK, &EXIT.to_le_bytes()));
    for (i, w) in stack.iter().enumerate() {
        assert!(mem.load(STACK + 4 + 4 * i as u32, &w.to_le_bytes()));
    }
    let mut cpu = Cpu { gpr: [init.eax, init.ecx, 0, 0, STACK, 0, init.esi, init.edi], eip: entry, eflags: 0x2, mxcsr: 0x1f80, ..Default::default() };
    cpu.x87.control = 0x027f;
    let mut log = Vec::new();
    for _ in 0..5_000_000 {
        if let Some(c) = callees.iter().find(|c| c.target == cpu.eip) {
            // A tail jump into a callee: its return address is the caller's.
            stub(c, &mut cpu, mem, &mut log, answer);
        }
        if cpu.eip == EXIT {
            return (log, cpu.gpr[0]);
        }
        match lifted::code::step(&mut code, &mut cpu, mem).unwrap_or_else(|e| panic!("{e}")) {
            Flow::Call { target, .. } if callees.iter().any(|c| c.target == target) => {
                let c = callees.iter().find(|c| c.target == target).unwrap();
                stub(c, &mut cpu, mem, &mut log, answer);
            }
            Flow::Return { target } if target == EXIT => return (log, cpu.gpr[0]),
            _ => {}
        }
    }
    panic!("{entry:#x} did not return");
}

/// Answers the call `cpu` is at (the return address on top of the stack)
/// and returns to the caller.
fn stub(c: &Callee, cpu: &mut Cpu, mem: &mut FlatMemory, log: &mut Vec<Seen>, answer: Answer) {
    let sp = cpu.gpr[4];
    let regs = [cpu.gpr[0], cpu.gpr[1], cpu.gpr[2], cpu.gpr[3], cpu.gpr[6], cpu.gpr[7]];
    let args: Vec<u32> = (0..c.args).map(|i| mem.read_u32(sp + 4 + 4 * i as u32).unwrap()).collect();
    let raw = Raw::new(c.target, regs, cpu.xmm[0] as u32, args);
    let s = seen(c, &raw, &Flat(mem));
    let eax = answer(log.len(), &raw, &mut Flat(mem));
    log.push(s);
    cpu.eip = mem.read_u32(sp).unwrap();
    cpu.gpr[4] = sp + 4 + 4 * c.args as u32;
    cpu.gpr[0] = eax;
    cpu.gpr[1] = 0;
    cpu.gpr[2] = 0;
    if c.target == 0x30bf0 {
        cpu.xmm[0] = u128::from(eax);
    }
}

/// The typed entry `f` on a guest holding `mem`.
fn ours(f: &entry::EntryFn, stack: &[u32], init: Init, callees: &[Callee], answer: Answer, mem: &FlatMemory) -> (Vec<Seen>, u32, FakeGuest) {
    let mut g = FakeGuest::new();
    g.put(0, &mem.bytes);
    g.put_u32(STACK, EXIT);
    for (i, w) in stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *w);
    }
    ours_at(f, STACK, init, callees, answer, g)
}

/// The typed entry `f` entered at `esp` on the guest `g`.
fn ours_at(f: &entry::EntryFn, esp: u32, init: Init, callees: &[Callee], answer: Answer, g: FakeGuest) -> (Vec<Seen>, u32, FakeGuest) {
    let mut log = Vec::new();
    let run = entry::testing::run(f, g, Regs { esp, eax: init.eax, ecx: init.ecx, esi: init.esi, edi: init.edi, ..Default::default() }, |c: &GuestCall, m: &mut dyn GuestMemory| {
        let callee = callees.iter().find(|k| k.target == c.target).unwrap_or_else(|| panic!("an unlisted callee {:#x}", c.target));
        let r = [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi].map(|v| v.unwrap_or(0));
        let raw = Raw::new(c.target, r, c.xmm0.unwrap_or(0) as u32, c.args.clone());
        let s = seen(callee, &raw, &Guest(m));
        let eax = answer(log.len(), &raw, &mut Guest(m));
        log.push(s);
        // The normalizer's stub also writes XMM0. Preserve the caller's high lanes.
        Regs {
            eax,
            xmm0: if c.target == 0x30bf0 { u128::from(eax) } else { c.xmm0.unwrap_or(0) },
            xmm_hi: c.xmm_hi.map(Option::unwrap_or_default),
            ..Default::default()
        }
    });
    let ret = run.result.expect("the typed entry finished");
    (log, ret.eax, run.guest)
}

/// Every byte of `lifted` and `ours` outside the stack page under `STACK`.
fn same_ram(lifted: &FlatMemory, ours: &FakeGuest, why: &str) {
    let mut got = vec![0u8; lifted.bytes.len()];
    ours.read(0, &mut got).unwrap();
    let dead = (STACK as usize - 0x1000)..(STACK as usize + 0x40);
    // Compare the live slices in bulk. Only scan for a diagnostic byte
    // on a mismatch (eight MiB per seed in an unoptimised test build).
    for live in [0..dead.start, dead.end..got.len()] {
        let (expected, actual) = (&lifted.bytes[live.clone()], &got[live.clone()]);
        if expected != actual {
            let i = expected.iter().zip(actual).position(|(a, b)| a != b).unwrap();
            panic!("{why}: byte at {:#x}, lifted {:#04x}, native {:#04x}", live.start + i, expected[i], actual[i]);
        }
    }
}

/// One case: the typed entry and the lifted one from the same RAM.
#[allow(clippy::too_many_arguments)]
fn case(entry_at: u32, f: &entry::EntryFn, stack: &[u32], init: Init, cmp: Cmp, callees: &[Callee], answer: Answer, mem: &FlatMemory, why: &str) {
    let (calls, eax, guest) = ours(f, stack, init, callees, answer, mem);
    let mut lifted_mem = mem.clone();
    let (lifted_calls, lifted_eax) = lifted(entry_at, stack, init, callees, answer, &mut lifted_mem);
    assert_eq!(calls, lifted_calls, "{why}: the guest calls");
    match cmp {
        Cmp::Skip => {}
        Cmp::Full => assert_eq!(eax, lifted_eax, "{why}: the answer"),
        Cmp::Byte => assert_eq!(eax as u8, lifted_eax as u8, "{why}: the answer"),
        Cmp::Truth => assert_eq!(eax as u8 != 0, lifted_eax as u8 != 0, "{why}: the answer"),
    }
    same_ram(&lifted_mem, &guest, why);
}

/// A seeded mix of the call's place and target.
fn mix(seed: u64, n: usize, target: u32) -> u32 {
    let mut r = Rng(seed ^ (n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(target).wrapping_mul(0xff51_afd7_ed55_8ccd) | 1);
    r.next();
    r.next()
}

/// The world: the objects array with the unit (slot 0) and a parent (slot
/// 1), their definitions and the tag entries. The unit body is dressed by
/// the caller.
fn world(mem: &mut FlatMemory, r: &mut Rng) {
    put(mem, guest_layout::global::OBJECTS.base, OBJ_ARRAY);
    for (at, v) in [(0x20, 8), (0x24, 12), (0x34, 2), (0x38, 2), (0x3c, 2), (0x44, OBJ_DATA), (0x48, OBJ_BITMAP)] {
        put(mem, OBJ_ARRAY + at, v);
    }
    put(mem, OBJ_ARRAY + 0x40, 0xe202);
    put(mem, OBJ_BITMAP, 0b11);
    for (slot, body) in [(0u32, UNIT_BODY), (1, PARENT_BODY)] {
        let h = OBJ_DATA + slot * 12;
        // Salt and flags (active), then the kind, cluster and size, then
        // the body.
        put(mem, h, (0xe200 + slot) | (1 << 16));
        put(mem, h + 4, BODY_SIZE << 16);
        put(mem, h + 8, body);
        // The definition word: a tag in 0..4.
        put(mem, body, 0xe300_0000 | r.below(4));
        // No sibling, child or parent: an unset link is -1, not slot 0.
        for link in [0x0c, 0x10, 0x14] {
            put(mem, body + link, NONE);
        }
    }
    put(mem, guest_layout::points::TAG_ENTRIES.base, TAGS);
    for d in 0..4u32 {
        put(mem, TAGS + 16 * d + 8, DEFS + d * 0x400);
        let def = DEFS + d * 0x400;
        // The seat index the state asks for (`+0x254`, a sign-extended
        // word), the flags at `+0xbc`, and the seats at `+0x1cc`.
        put(mem, def + 0x254, r.pick(&[0xffff, 0, 1, 2]));
        put(mem, def + 0xbc, r.next());
        put(mem, def + 0x1cc, SEATS);
    }
    for seat in 0..6u32 {
        put(mem, SEATS + seat * 0xb0, r.next());
        put(mem, SEATS + seat * 0xb0 + 0x3c, r.pick(&[0xffff_0000, 0, 0x1234_0000]));
    }
    for w in 0..4u32 {
        put(mem, VECTOR + 4 * w, r.float());
        put(mem, POSITION_BLOCK + 0x28 + 4 * w, r.float());
    }
    put(mem, RECORD_BLOCK + 0x14, r.pick(&[0, 1, 2, 3]));
    put(mem, 0x0046_87a4, VECTOR);
    put(mem, 0x0055_e70c, r.next());
}

/// The look gate's record `10f820` reads, `REC` bytes into the body: two
/// entries of a link, an index, flags and a state, each free or not at
/// random (a gate that holds the look is the usual answer), and the word at
/// `+33e` that points at it.
fn dress_look_gate(mem: &mut FlatMemory, r: &mut Rng, body: u32, rec: u32) {
    put8(mem, body + 0x33e, &(rec as u16).to_le_bytes());
    for entry in [0x9cu32, 0xbc] {
        put(mem, body + rec + entry, r.pick(&[NONE, 5, 5, 5]));
        put8(mem, body + rec + entry + 6, &(r.pick(&[0xffff, 3, 3, 3]) as u16).to_le_bytes());
        put8(mem, body + rec + entry + 0x12, &[r.pick(&[0, 1, 1, 3]) as u8]);
        put8(mem, body + rec + entry + 0x11, &[r.pick(&[0, 0, 1, 8, 9]) as u8]);
    }
}

/// The image's own string ids, read from the instructions that hold them
/// (the operand addresses the typed bodies read).
const IMMS: [u32; 37] = [
    0x1116a1, 0x11171d, 0x11173f, 0x111765, 0x11176f, 0x11179f, 0x1117f8, 0x1118be, 0x1118d6, 0x1118e2, 0x1118f7,
    0x111905, 0x111911, 0x11191d, 0x111929, 0x111935, 0x111aa5, 0x111b30, 0x111b38, 0x111b40, 0x111b86, 0x111bd3,
    0x111be2, 0x111c59, 0x111c61, 0x111c8f, 0x111ca2, 0x111cfb, 0x111d00, 0x111d16, 0x111d1f, 0x111d29, 0x111e10,
    0x111e98, 0x111f39, 0x111fa4, 0x11200f,
];

fn names(mem: &FlatMemory) -> Vec<u32> {
    let mut v: Vec<u32> = IMMS.iter().map(|&a| mem.read_u32(a).expect("image")).collect();
    v.extend([NONE, 0, 0x1234, 0x5678]);
    v
}

#[path = "unit_differential/standing_fit.rs"]
mod standing_fit;

/// The unit animation state `111650`.
mod anim {
    use super::*;

    pub const ENTRY: u32 = 0x0011_1650;
    /// The seat vector's descriptor and bit words the `1c7380` stub names,
    /// and the random stream's record (`[4e7408]`, its seed at `+4`).
    const SEAT_DESCRIPTOR: u32 = 0x0060_c200;
    const SEAT_BITS: u32 = 0x0060_c340;
    const RANDOM_AT: u32 = 0x0060_c400;
    pub const AB: u32 = 0x350;
    pub const LIM: u32 = 0x3e0;
    const REC: u32 = 0x5c0;

    pub fn callees() -> Vec<Callee> {
        let c = |target, args, regs, masks, reads| Callee { target, args, regs, masks, reads };
        vec![
            // `113910`, `10eef0`, `10eea0`, `10ee70`, `111010`, `10ee20`,
            // `110fc0`, `10dc70`, `10eaf0` and `1103a0` are Rust on the typed
            // side (`sim_units::anim_leaves`) and the lifted bodies on the other:
            // their own callees are the stubs (`1d9320`, `c7070`, `1ce180`).
            c(0x1d9320, 0, &[ECX], &[], &[]),
            // `1daea0` (the clip's element) is the lifted body on one side and
            // Rust on the other, over the graph `dress` writes; what both
            // call is the preload under it.
            c(0x1dd9d0, 1, &[EDX], &[], &[]),
            // The manager's own steps (`1cb5f0`, `1cb680`, the event
            // dispatcher `1c7450`, the channel mask `1c69b0` and the clip
            // remap `1cb3b0`) are Rust on the typed side
            // (`engine::animation_manager`) and run as the lifted bodies on
            // the other; neither side calls them, so they are no callees. The
            // elements `dress` writes carry no events, so the dispatcher
            // makes no callback.
            c(0xe6a20, 2, &[EAX, ESI], &[], &[]),
            c(0xe6b00, 3, &[EBX], &[(1, 0), (2, 0)], &[(Src::Arg(1), 1), (Src::Arg(2), 1)]),
            c(0xbfc90, 0, &[ECX], &[], &[]),
            c(0x1c7380, 0, &[EAX], &[], &[]),
            c(0x13e420, 1, &[], &[], &[]),
            c(0xba160, 1, &[EAX], &[(0, 0)], &[]),
            c(0x1c73a0, 2, &[EAX], &[], &[]),
            c(0x142570, 1, &[], &[(0, 0)], &[]),
            c(0xb8bd0, 1, &[EAX], &[], &[]),
            c(0xe4300, 0, &[EAX], &[], &[]),
            c(0xe5840, 1, &[ESI], &[(0, 0xff)], &[(Src::Reg(ECX), 3)]),
            c(0x11b710, 1, &[EAX, ECX], &[], &[]),
            c(0x10f5f0, 0, &[EAX], &[], &[]),
            c(0xa7670, 0, &[EAX], &[], &[]),
            c(0xd6bc0, 1, &[], &[], &[]),
            c(0xc7070, 0, &[ECX], &[], &[]),
            // `10f430` is Rust on the typed side (`anim_notice`) and the lifted
            // body on the other; what both call are its callees (`ba350`
            // below).
            c(0x1cd070, 5, &[EAX, ECX], &[], &[]),
            c(0x113740, 0, &[EAX], &[], &[]),
            c(0x1cc0a0, 0, &[ESI], &[], &[]),
            c(0x113410, 1, &[], &[], &[]),
            c(0x1ccba0, 0, &[EAX], &[], &[]),
            c(0x1060a0, 0, &[EAX, ECX], &[], &[]),
            c(0x1ce180, 3, &[ECX, EDX, EDI], &[], &[]),
            c(0x114330, 0, &[EAX], &[], &[]),
            c(0xba350, 1, &[ESI], &[], &[]),
        ]
    }

    /// What the callees answer and what they write through the pointers
    /// they are given.
    pub fn answer(seed: u64, pool: Vec<u32>) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
        move |n, s, ram| {
            let m = mix(seed, n, s.target);
            let mut r = Rng(u64::from(m) | 1);
            match s.target {
                0x10f5f0 => pool[(m as usize) % pool.len()],
                0xb8bd0 => POSITION_BLOCK,
                // The seat vector `{base, descriptor, count}` (`10eea0` and
                // `10ee70` read it) and the local vector the seat chain fills.
                0x1c7380 => {
                    let p = s.regs[EDI];
                    ram.put(p, SEAT_BITS);
                    ram.put(p + 4, SEAT_DESCRIPTOR);
                    ram.put(p + 8, r.below(64));
                    0
                }
                0x1c73a0 => {
                    let p = s.regs[ESI];
                    for i in 0..3 {
                        ram.put(p + 4 * i, r.float());
                    }
                    0
                }
                0xe6b00 => {
                    for p in [s.args[1], s.args[2]] {
                        if p != 0 {
                            ram.put(p, pool[(r.next() as usize) % pool.len()]);
                        }
                    }
                    0
                }
                0x13e420 => 1 + m % 3,
                _ => m & 1,
            }
        }
    }

    /// One case: the unit and its two blocks dressed from the seed.
    pub fn dress(mem: &mut FlatMemory, r: &mut Rng) -> Vec<u32> {
        use sim_tags::generated::layout::{Jmad, JmadAnimations as Clip};

        let pool = names(mem);
        let b = UNIT_BODY;

        // Every channel below selects clip 1, clip 7 or no clip. Give the
        // graph terminal links, including clip 0. Zero-filled links would
        // make clip 0 its own successor in the variant walk at 1dd630.
        // The channel handles name slots 0..2. The manager remaps a
        // looping clip through its own handle at +0x68, in slot 5.
        const MANAGER_GRAPH: u32 = 5;
        const CLIP_COUNT: u32 = 8;
        for d in [0, 1, 2, 3, MANAGER_GRAPH] {
            let address = DEFS + d * 0x400;
            put(mem, guest_layout::tags::entry_layout::data_field(TAGS, d), address);
            let graph = Jmad::at(address);
            put(mem, graph.addr_of(Jmad::ANIMATIONS_COUNT), CLIP_COUNT);
            put(mem, graph.addr_of(Jmad::ANIMATIONS), RECORD_BLOCK);
        }
        for index in 0..CLIP_COUNT {
            let clip = Clip::at(RECORD_BLOCK + index * Clip::SIZE);
            put8(mem, clip.addr_of(Clip::LINKED_ANIMATION_A), &(-1i16).to_le_bytes());
            put8(mem, clip.addr_of(Clip::LINKED_ANIMATION_B), &(-1i16).to_le_bytes());
        }
        let any = |r: &mut Rng, pool: &[u32]| if r.below(4) == 0 { r.next() } else { r.pick(pool) };
        // The core: the parent, the body kind, the damage flags, and the
        // offsets of the blocks and the record word.
        put(mem, b + 0x14, if r.below(3) == 0 { PARENT } else { NONE });
        put8(mem, b + 0xaa, &[r.below(3) as u8]);
        put8(mem, b + 0xc1, &[r.below(2) as u8]);
        put8(mem, b + 0x10a, &[r.below(8) as u8]);
        // A blend copies 32 bytes per node. Keep both poses after the
        // record at +0x5c0, clear of the channels and the parent body.
        const POSE_START: u32 = 0x600;
        const POSE_SIZE: u32 = (BODY_SIZE - POSE_START) / 2;
        let capacity = POSE_SIZE / 32;
        let nodes = r.below(capacity + 1);
        let slots = capacity + 1 - nodes.max(1);
        let saved = POSE_START + r.below(slots) * 32;
        let live = POSE_START + POSE_SIZE + r.below(slots) * 32;
        for (at, value) in [(0x10e, saved), (0x110, nodes * 32), (0x112, live)] {
            put8(mem, b + at, &(value as u16).to_le_bytes());
        }
        for i in 0..nodes {
            put(mem, b + live + i * 32, (1.0 + i as f32).to_bits());
        }
        put8(mem, b + 0x12a, &(AB as u16).to_le_bytes());
        put8(mem, b + 0x33e, &(LIM as u16).to_le_bytes());
        put8(mem, b + 0x346, &(REC as u16).to_le_bytes());
        put8(mem, b + 0x1f4, &[r.below(2) as u8]);
        put8(mem, b + 0x1fc, &(r.pick(&[0xffff, 0, 1, 2]) as u16).to_le_bytes());
        for w in 0..4u32 {
            put(mem, b + 0x218 + 4 * w, if r.below(2) == 0 { NONE } else { 0xe500_0000 + w });
        }
        put(mem, b + REC + 0x34, r.pick(&[0, 0x10000, 0x10_0000]));
        // The channels: names, flags, clip words, definitions, notices.
        let channel = |mem: &mut FlatMemory, r: &mut Rng, at: u32| {
            put(mem, at, if r.below(4) == 0 { NONE } else { r.pick(&[0, 1, 2]) });
            put8(mem, at + 4, &u16::MAX.to_le_bytes());
            put8(mem, at + 6, &r.pick(&[0xffffu16, 1, 7]).to_le_bytes());
            put(mem, at + 0x18, r.pick(&[0.0f32, 1.0, 2.0]).to_bits());
            put(mem, at + 0x1c, r.pick(&[0.0f32, 1.0, 7.5, 8.0]).to_bits());
            put(mem, at + 8, r.next());
            put8(mem, at + 0x11, &[r.next() as u8]);
            put8(mem, at + 0x12, &(r.next() as u16).to_le_bytes());
            put8(mem, at + 0x14, &(r.pick(&[0, 0, 1, 2]) as u16).to_le_bytes());
            put8(mem, at + 0x16, &(r.below(5) as u16).to_le_bytes());
        };
        for c in [0, 0x20, 0x40] {
            channel(mem, r, b + AB + c);
        }
        for c in [0x9c, 0xbc, 0xdc] {
            channel(mem, r, b + LIM + c);
        }
        let clock = 0x0060_f000;
        put(mem, guest_layout::points::GAME_TIME.base, clock);
        put(mem, clock + 4, (1.0f32 / 30.0).to_bits());
        put8(mem, 0x46fbf4, &[r.pick(&[0u8, 1])]);
        put8(mem, RECORD_BLOCK + 0x14, &8u16.to_le_bytes());
        put8(mem, RECORD_BLOCK + 0x2e, &0u16.to_le_bytes());
        put8(mem, RECORD_BLOCK + 0x18, &[r.pick(&[0u8, 2])]);
        let ab = b + AB;
        put(mem, ab + 0x68, r.pick(&[NONE, MANAGER_GRAPH]));
        put8(mem, ab + 0x6c, &[r.pick(&[0, 0, 1]) as u8]);
        put8(mem, ab + 0x6e, &[r.below(2) as u8]);
        for at in [0x70, 0x74, 0x78, 0x7c] {
            put(mem, ab + at, any(r, &pool));
        }
        put8(mem, b + LIM, &[r.next() as u8]);
        put8(mem, b + LIM + 1, &[r.next() as u8]);
        put(mem, b + LIM + 0x2c, r.pick(&[NONE, NONE, 0x4321]));
        // The request record: two names (or none) and two bytes.
        put(mem, REQUEST, { let extra = any(r, &pool); r.pick(&[NONE, 0, extra]) });
        put(mem, REQUEST + 4, { let extra = any(r, &pool); r.pick(&[NONE, 0, extra]) });
        put8(mem, REQUEST + 8, &[r.next() as u8, r.next() as u8]);
        // What the callees the typed side runs as Rust read: the body's state
        // `+14c` (`10eef0`), the limits block's blink and countdown bytes,
        // fade, scales and weights (`10dc70`, `10eaf0`), the definitions'
        // rate `+1e8`, the random stream, and the seat vector's descriptor
        // and bit words.
        put(mem, b + 0x14c, r.pick(&[0x0600_0086, 0x0600_0085, 0x0600_0084, 0x0500_00cb, 0x0700_0039, 0x55]));
        let c = b + LIM;
        // `1103a0`: the word `+13c`, the seat bytes `+212` and `+213` (their
        // words are the `+218` ones above), the seated objects' word `+17c`,
        // and the channel name `+a4` and flag `+b0`.
        put(mem, b + 0x13c, r.pick(&[NONE, 0, 7]));
        put8(mem, b + 0x212, &[r.pick(&[0xff, 0, 1, 3]) as u8, r.pick(&[0xff, 0, 2]) as u8]);
        for body in [UNIT_BODY, PARENT_BODY] {
            put8(mem, body + 0x17c, &(r.pick(&[0, 1, 0xffff]) as u16).to_le_bytes());
        }
        put(mem, c + 0xa4, r.pick(&[0x0a00_022d, 0x0c00_06b3, 0x0500_000a, 0x0900_0008, NONE]));
        put8(mem, c + 0xb0, &[r.pick(&[0, 0x10]) as u8]);
        put8(mem, c + 2, &[r.pick(&[0, 1, 9]) as u8]);
        put8(mem, c + 3, &[r.pick(&[0, 1, 4]) as u8]);
        put8(mem, c + 0x36, &(r.pick(&[0xffff, 0]) as u16).to_le_bytes());
        put(mem, c + 0x38, r.pick(&[NONE, 3]));
        put(mem, c + 0x40, r.pick(&[0.0f32, 5.0e-5, 0.5, 1.0]).to_bits());
        for k in 0..12 {
            put8(mem, c + 0x50 + k, &[r.next() as u8]);
        }
        put(mem, c + 0x60, r.pick(&[0.0f32, 0.25, 0.5]).to_bits());
        put(mem, c + 0x64, r.pick(&[0.0f32, 1.0, 3.0]).to_bits());
        put(mem, c + 0x68, r.pick(&[0.0f32, 1.0]).to_bits());
        put8(mem, c + 0x6c, &(r.below(14) as u16).to_le_bytes());
        for k in 0..13 {
            put8(mem, c + 0x6e + k, &[r.next() as u8]);
        }
        for d in 0..4u32 {
            put(mem, DEFS + d * 0x400 + 0x1e8, r.pick(&[0.0f32, 2.0]).to_bits());
        }
        put(mem, 0x004e_7408, RANDOM_AT);
        put(mem, RANDOM_AT + 4, r.next());
        put8(mem, SEAT_DESCRIPTOR, &[r.pick(&[0, 4]) as u8]);
        put8(mem, SEAT_DESCRIPTOR + 6, &(r.pick(&[0, 8]) as u16).to_le_bytes());
        put(mem, SEAT_DESCRIPTOR + 0xc, r.pick(&[0, 0x10]));
        for k in 0..32u32 {
            put(mem, SEAT_BITS - 0x40 + 4 * k, r.next());
        }
        pool
    }
}

#[test]
fn the_unit_animation_state_matches_lifted() {
    let Some(ram) = image_ram() else { return };
    let f = |cx: entry::Cx| -> EntryFuture { Box::pin(sim_bridge::sim_units::anim::entry(cx)) };
    let callees = anim::callees();
    for seed in 1..=600u64 {
        let mut r = Rng(seed * 0x9e37_79b9 + 1);
        let mut mem = ram.clone();
        world(&mut mem, &mut r);
        let pool = anim::dress(&mut mem, &mut r);
        let answer = anim::answer(seed, pool);
        case(anim::ENTRY, &f, &[UNIT, REQUEST], Init::default(), Cmp::Truth, &callees, &answer, &mem, &format!("seed {seed}"));
    }
}

/// The manager update `1cb710` and the channel tick `1c68c0` the unit
/// animation state calls, as the typed `Manager::update` and
/// `Channel::tick` with the `below` the state passes, against the lifted
/// bodies. The typed call is entered `below` bytes above the arguments of
/// the lifted call, so both put their callees' frames at the same place:
/// the calls (with every stack pointer they hand a callee), the answer and
/// all RAM but the dead stack must agree, and so must the manager's graph
/// handle `[mgr+0x68]`. The `below` bytes the caller keeps, and the
/// argument slots under them, are filled with a pattern the typed call must
/// leave alone: a guest frame of the typed call there would overwrite the
/// live frame of its caller.
mod manager {
    use super::*;
    use engine::animation_manager::{Channel, Manager, Update};
    use guest_layout::entry::Ret;

    const UPDATE: u32 = 0x001c_b710;
    const TICK: u32 = 0x001c_68c0;
    const CALLBACK: u32 = 0x000b_f600;
    const BELOWS: [u32; 2] = [0, sim_bridge::sim_units::anim::FRAME];

    fn mark(i: u32) -> u32 {
        0x5eed_0000 | i
    }

    /// The shared RAM for a call with `args` stack arguments entered with
    /// `below`: the lifted call's return address at `STACK`, the typed
    /// entry's at the top of the caller's frame, the frame marked.
    fn frame(mem: &mut FlatMemory, args: u32, below: u32) -> u32 {
        let top = STACK + 4 + 4 * args + below;
        for (i, at) in (STACK + 4..top).step_by(4).enumerate() {
            put(mem, at, mark(i as u32));
        }
        put(mem, top, EXIT);
        top
    }

    /// The typed call kept off the caller's frame: the argument slots it
    /// is given in registers and Rust and the `below` bytes above them.
    fn frame_kept(g: &FakeGuest, top: u32, why: &str) {
        for (i, at) in (STACK + 4..top).step_by(4).enumerate() {
            let mut word = [0u8; 4];
            g.read(at, &mut word).unwrap();
            assert_eq!(u32::from_le_bytes(word), mark(i as u32), "{why}: the caller's stack at {at:#x}");
        }
    }

    fn graph_handle(lifted: &FlatMemory, ours: &FakeGuest, mgr: u32, why: &str) {
        let mut word = [0u8; 4];
        ours.read(mgr + 0x68, &mut word).unwrap();
        assert_eq!(u32::from_le_bytes(word), lifted.read_u32(mgr + 0x68).unwrap(), "{why}: [mgr+0x68]");
    }

    #[allow(clippy::too_many_arguments)]
    fn compare(
        entry_at: u32, f: &entry::EntryFn, top: u32, stack: &[u32], init: Init, cmp: Cmp,
        callees: &[Callee], answer: Answer, mem: &FlatMemory, mgr: u32, why: &str,
    ) {
        let mut g = FakeGuest::new();
        g.put(0, &mem.bytes);
        let (calls, eax, guest) = ours_at(f, top, init, callees, answer, g);
        let mut lifted_mem = mem.clone();
        let (lifted_calls, lifted_eax) = lifted(entry_at, stack, init, callees, answer, &mut lifted_mem);
        assert_eq!(calls, lifted_calls, "{why}: the guest calls");
        if matches!(cmp, Cmp::Byte) {
            assert_eq!(eax as u8, lifted_eax as u8, "{why}: the answer");
        }
        frame_kept(&guest, top, why);
        graph_handle(&lifted_mem, &guest, mgr, why);
        same_ram(&lifted_mem, &guest, why);
    }

    #[test]
    fn the_manager_update_matches_lifted_with_its_below() {
        let Some(ram) = image_ram() else { return };
        let callees = anim::callees();
        let mgr = UNIT_BODY + anim::AB;
        for below in BELOWS {
            for seed in 1..=300u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 7);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                let pool = anim::dress(&mut mem, &mut r);
                let answer = anim::answer(seed, pool);
                let args = [CALLBACK, UNIT, r.below(8), VECTOR, POSITION_BLOCK];
                let top = frame(&mut mem, 5, below);
                let f = move |cx: entry::Cx| -> EntryFuture {
                    Box::pin(async move {
                        let updated = Manager(cx.entry().esi).update(&cx, below, Update::from(args)).await?;
                        Ok(Ret::new(u32::from(updated), 0x14))
                    })
                };
                let init = Init { esi: mgr, ..Init::default() };
                let why = format!("below {below:#x}, seed {seed}");
                compare(UPDATE, &f, top, &args, init, Cmp::Byte, &callees, &answer, &mem, mgr, &why);
            }
        }
    }

    #[test]
    fn the_channel_tick_matches_lifted_with_its_below() {
        let Some(ram) = image_ram() else { return };
        let callees = anim::callees();
        let mgr = UNIT_BODY + anim::AB;
        let channels = [mgr, mgr + 0x20, mgr + 0x40, UNIT_BODY + anim::LIM + 0x9c, UNIT_BODY + anim::LIM + 0xbc];
        for below in BELOWS {
            for seed in 1..=300u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 11);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                let pool = anim::dress(&mut mem, &mut r);
                let answer = anim::answer(seed, pool);
                let channel = r.pick(&channels);
                let args = [mgr, CALLBACK, UNIT];
                let top = frame(&mut mem, 3, below);
                let f = move |cx: entry::Cx| -> EntryFuture {
                    Box::pin(async move {
                        Channel(cx.entry().eax).tick(&cx, below, args[0], args[1], args[2]).await?;
                        Ok(Ret::new(0, 0xc))
                    })
                };
                let init = Init { eax: channel, ..Init::default() };
                let why = format!("channel {channel:#x}, below {below:#x}, seed {seed}");
                compare(TICK, &f, top, &args, init, Cmp::Skip, &callees, &answer, &mem, mgr, &why);
            }
        }
    }
}

/// The biped update's four leaves (slice K3): no callees, so the whole of
/// each is compared.
mod leaves {
    use super::*;
    use sim_bridge::sim_biped_leaves as typed;

    const TIME: u32 = 0x0060_f000;

    fn none(_: usize, _: &Raw, _: &mut dyn Ram) -> u32 {
        0
    }

    fn game_time(mem: &mut FlatMemory, r: &mut Rng) {
        put(mem, guest_layout::points::GAME_TIME.base, TIME);
        put8(mem, TIME + 2, &(r.pick(&[30, 60, 15, 0, 0xffff]) as u16).to_le_bytes());
    }

    #[test]
    fn seconds_to_ticks_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::seconds_to_ticks(cx)) };
        let seconds = [0.0f32, 0.25, 0.5, 1.25, 2.6, 0.05, 7.0, -0.5, 1.0e10, f32::NAN, f32::INFINITY, 0.016_666_668];
        for seed in 1..=120u64 {
            let mut r = Rng(seed * 0x9e37_79b9 + 1);
            let mut mem = ram.clone();
            game_time(&mut mem, &mut r);
            let s = seconds[(seed as usize) % seconds.len()].to_bits();
            case(0x1469f0, &f, &[s], Init::default(), Cmp::Full, &[], &none, &mem, &format!("seed {seed}"));
        }
    }

    #[test]
    fn animation_kind_matches_lifted() {
        let Some(ram) = image_ram() else { return };
        let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::animation_kind(cx)) };
        let k: Vec<u32> = [0xdd302u32, 0xdd30e, 0xdd318, 0xdd320, 0xdd329, 0xdd331, 0xdd33d, 0xdd34a]
            .iter()
            .map(|&a| ram.read_u32(a).unwrap())
            .collect();
        let step = ram.bytes[0xdd345] as i8 as i32 as u32;
        let g = k[6];
        let mut names: Vec<u32> = Vec::new();
        for v in k.iter().copied().chain([g.wrapping_add(step), g.wrapping_add(step).wrapping_add(k[7])]) {
            names.extend([v.wrapping_sub(1), v, v.wrapping_add(1)]);
        }
        names.extend([0, NONE, 0x8000_0000, 0x7fff_ffff]);
        for (i, &n) in names.iter().enumerate() {
            case(0xdd300, &f, &[], Init { ecx: n, ..Default::default() }, Cmp::Byte, &[], &none, &ram, &format!("name {i}"));
        }
    }

    #[test]
    fn carrier_and_landing_test_match_lifted() {
        let Some(ram) = image_ram() else { return };
        let carrier = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::carrier(cx)) };
        let airborne = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::airborne(cx)) };
        for seed in 1..=300u64 {
            let mut r = Rng(seed * 0x9e37_79b9 + 1);
            let mut mem = ram.clone();
            world(&mut mem, &mut r);
            game_time(&mut mem, &mut r);
            put(&mut mem, 0x0045_df20, r.pick(&[0.0f32.to_bits(), 0.1f32.to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits()]));
            // Two bodies: the unit rides the parent or nothing; each is
            // carried (bit 26) or not.
            for (body, parent) in [(UNIT_BODY, PARENT), (PARENT_BODY, NONE)] {
                put(&mut mem, body + 4, r.pick(&[0, 1 << 26, 1 << 26, 0x0400_0000 | 0xff]));
                put(&mut mem, body + 0x14, if body == UNIT_BODY { r.pick(&[parent, NONE]) } else { parent });
                put8(&mut mem, body + 0xc1, &[r.below(2) as u8]);
                put8(&mut mem, body + 0x348, &[r.below(2) as u8]);
                put8(&mut mem, body + 0x399, &[r.pick(&[0, 1, 2, 3, 0xfe, 0xff, 0x7f, 0x80]) as u8]);
                put8(&mut mem, body + 0x3dc, &[r.pick(&[0, 1, 2, 3, 4]) as u8]);
            }
            for object in [UNIT, PARENT, NONE] {
                let init = Init { eax: object, ..Default::default() };
                let why = format!("seed {seed} object {object:#x}");
                case(0xbaf40, &carrier, &[], init, Cmp::Full, &[], &none, &mem, &why);
                if object != NONE {
                    case(0xe4050, &airborne, &[], init, Cmp::Truth, &[], &none, &mem, &why);
                }
            }
        }
    }
}

#[path = "unit_differential/biped_update.rs"]
mod biped_update;

/// The biped update's systems with guest callees (slice K3).
mod biped {
    use super::*;
    use sim_bridge::sim_biped as typed;

    /// What the animation notice `10f430` reads when the timer asks it: the
    /// block's names (`+70` the earlier one, `+7c` the playing one, one of
    /// them the request's), its flag byte (`+6c`), the unit's channels block
    /// (`[body+33e]`, its first byte), the link at `+13c` and the split-screen
    /// byte.
    pub(super) fn dress_notice(mem: &mut FlatMemory, r: &mut Rng) {
        let b = UNIT_BODY;
        // The timer's request: `a1` at `e2e12`, `a4` at `e2e03`.
        let a1 = mem.read_u32(0xe2e12).expect("image");
        let a4 = mem.read_u32(0xe2e03).expect("image");
        let mapped: Vec<u32> = (0..4u32).map(|k| mem.read_u32(0x0046_8688 + 8 * k).expect("image")).collect();
        put8(mem, b + 0x12a, &0x200u16.to_le_bytes());
        put8(mem, b + 0x33e, &0x700u16.to_le_bytes());
        put(mem, b + 0x200 + 0x7c, r.pick(&[NONE, a4, a4, mapped[0], mapped[1], mapped[2], mapped[3], 7]));
        put(mem, b + 0x200 + 0x70, r.pick(&[a1, a1, 7, NONE]));
        put8(mem, b + 0x200 + 0x6c, &[r.pick(&[0, 0x10, 1, 0x11, 0xff]) as u8]);
        put8(mem, b + 0x700, &[r.below(256) as u8]);
        put(mem, b + 0x13c, r.pick(&[NONE, 7]));
        put8(mem, 0x0051_07f8, &[r.pick(&[0, 1]) as u8]);
        // The state 3 move (`e3c90`): the state 3 flag and the block's
        // channel flags.
        put8(mem, b + 0x34b, &[r.pick(&[0, 0, 1, 2]) as u8]);
        put8(mem, b + 0x200 + 0x11, &[r.pick(&[0, 2, 8, 0xa, 1, 0x10]) as u8]);
        // The airborne move (`e40d0`): the unit's second channel's name.
        put(mem, b + 0x700 + 0x9c + 8, r.pick(&[0x0e00_0038, 0x0a00_0040, 7]));
    }

    /// The callees of the notice: the animation start and the block test
    /// answer by turns, the rest answer nothing.
    pub(super) fn notice_callees() -> [Callee; 5] {
        let c = |target: u32, args: usize, regs: &'static [usize]| Callee { target, args, regs, masks: &[], reads: &[] };
        [c(0x1cd070, 5, &[EAX, ECX]), c(0x113740, 0, &[EAX]), c(0x1cc0a0, 0, &[ESI]), c(0xba350, 1, &[ESI]), c(0x113410, 1, &[])]
    }

    pub(super) fn notice_answers(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
        move |n, s, ram| {
            if pose_answer(seed, n, s, ram) {
                return 0;
            }
            match s.target {
                0x1cd070 | 0x1cc0a0 => mix(seed, n, s.target) & 3,
                _ => 0,
            }
        }
    }

    /// The pose unwake `bfa40` is typed (`sim_objects::biped::local_pose`)
    /// and runs as the lifted body on the other side, with its leaves
    /// `b8bd0`, `141f60` and `142360`; what both call are its frame
    /// callees: the root frame `bdc40` (out: the fifth argument), the
    /// inverse `141590` (in `ecx`, out `eax`) and the composition `142a60`
    /// (in `ecx` and `edx`, out the argument). Their frames are each side's
    /// own: the pointers are not compared, the matrices behind them are.
    pub(super) fn pose_callees() -> [Callee; 3] {
        [
            Callee { target: 0xbdc40, args: 5, regs: &[EAX, ECX, BL], masks: &[(4, 0)], reads: &[] },
            Callee { target: 0x141590, args: 0, regs: &[], masks: &[], reads: &[(Src::Reg(ECX), 13)] },
            Callee { target: 0x142a60, args: 1, regs: &[], masks: &[(0, 0)], reads: &[(Src::Reg(ECX), 13), (Src::Reg(EDX), 13)] },
        ]
    }

    /// A frame callee's out matrix, the same on both sides; false for any
    /// other callee.
    pub(super) fn pose_answer(seed: u64, n: usize, s: &Raw, ram: &mut dyn Ram) -> bool {
        let out = match s.target {
            0xbdc40 => s.args[4],
            0x141590 => s.regs[EAX],
            0x142a60 => s.args[0],
            _ => return false,
        };
        let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
        for i in 0..13 {
            ram.put(out + 4 * i, r.float());
        }
        true
    }

    /// The state systems: the action request `e68c0`, the timer update
    /// `e2d80`, the fall update `e45e0` and the animation state `e4c50`.
    mod state {
        use super::*;

        const TIME: u32 = 0x0060_f000;
        const BLOCK: u32 = 0x350;

        fn time(mem: &mut FlatMemory, r: &mut Rng) {
            put(mem, guest_layout::points::GAME_TIME.base, TIME);
            let ticks = [0.033_333_335f32, 0.0, 1.0, 10.0, f32::NAN, 0.5];
            put(mem, TIME + 4, ticks[r.below(ticks.len() as u32) as usize].to_bits());
            // `1faf30` reads the clock's tick rate (a signed word) and the
            // scale the image holds; the vector `[4687a4]` names is `world`'s.
            put8(mem, TIME + 2, &(r.pick(&[30u32, 60, 0, 0xffff, 0x8000, 0x7fff]) as u16).to_le_bytes());
        }

        fn quiet(_: usize, _: &Raw, _: &mut dyn Ram) -> u32 {
            0
        }

        fn callee(target: u32, args: usize, regs: &'static [usize]) -> Callee {
            Callee { target, args, regs, masks: &[], reads: &[] }
        }

        /// The handler every action descriptor names, and where the actors,
        /// their request logs and the descriptors are.
        const HANDLER: u32 = 0x001c_9500;
        const ACTORS: u32 = 0x0061_0000;
        const LOGS: u32 = 0x0061_4000;
        const DESCRIPTORS: u32 = 0x0061_8000;

        /// The handler answers a byte, with garbage above it, and may change
        /// the request's kind.
        fn handler(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            move |n, s, ram| {
                if s.target != HANDLER {
                    return 0;
                }
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                if r.below(2) == 0 {
                    ram.put(s.args[1], r.pick(&[0, 1, 5, 0x1e, 0x7fff_0003]));
                }
                r.next()
            }
        }

        #[test]
        fn the_action_request_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::action(cx)) };
            let callees = [
                callee(0xb7360, 0, &[EAX]),
                Callee { target: HANDLER, args: 2, regs: &[], masks: &[(1, 0)], reads: &[(Src::Arg(1), 8)] },
            ];
            let kinds = [0x1e, 0, 1, 5];
            for seed in 1..=60u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                // The descriptors, the actors (three: a log, none, a log
                // with a negative index) and their logs.
                for k in kinds {
                    put(&mut mem, 0x0046_77c8 + 4 * k, DESCRIPTORS + 16 * k);
                    put(&mut mem, DESCRIPTORS + 16 * k, HANDLER);
                }
                put(&mut mem, 0x004e_8c24, ACTORS);
                // The datum array's `+44`: the pointer to its first record.
                put(&mut mem, ACTORS + 0x44, ACTORS + 0x100);
                put(&mut mem, 0x0051_e9c0, LOGS);
                put(&mut mem, guest_layout::points::GAME_TIME.base, TIME);
                put(&mut mem, TIME + 8, r.next());
                for (actor, index) in [(0u32, 0u16), (1, 0xffff), (2, 0xfffe)] {
                    put8(&mut mem, ACTORS + 0x100 + actor * 0x21c + 0x28, &index.to_le_bytes());
                }
                for w in 0..(4 * 0x1b0 / 4u32) {
                    let any = r.next();
                    put(&mut mem, LOGS - 2 * 0x1b0 + 4 * w, r.pick(&[0, 3, 5, 0xffff_fff0, any]));
                }
                put(&mut mem, UNIT_BODY + 0x13c, r.pick(&[0, 1, 2, NONE]));
                let action = r.pick(&kinds);
                let init = Init { ecx: action, ..Default::default() };
                case(0xe68c0, &f, &[UNIT], init, Cmp::Skip, &callees, &handler(seed), &mem, &format!("seed {seed}"));
            }
        }

        #[test]
        fn the_timer_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::timer_update(cx)) };
            let [start, reset, busy, rate, update] = notice_callees();
            let [root, inverse, compose] = pose_callees();
            let callees = [callee(0x1e54d0, 1, &[EDI]), root, inverse, compose, start, reset, busy, rate, update];
            for seed in 1..=400u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                time(&mut mem, &mut r);
                for d in 0..4u32 {
                    put(&mut mem, DEFS + d * 0x400 + 0x1f0, r.next());
                    put(&mut mem, DEFS + d * 0x400 + 0x264, r.next());
                }
                let b = UNIT_BODY;
                // `e5930`'s landing test (`e4050`) and the bytes it clears.
                put8(&mut mem, b + 0xc1, &[r.below(2) as u8]);
                put8(&mut mem, b + 0x348, &[r.below(2) as u8]);
                put8(&mut mem, b + 0x399, &[r.pick(&[0, 1, 5, 0x7f, 0x80, 0xff]) as u8]);
                put8(&mut mem, b + 0x3f8, &[r.below(3) as u8, r.below(3) as u8]);
                put8(&mut mem, b + 0x34c, &[r.below(256) as u8, r.below(256) as u8, 7, 9]);
                put8(&mut mem, b + 0x39d, &[r.pick(&[0, 1, 1, 1, 2, 0xff]) as u8]);
                put8(&mut mem, b + 0x3dc, &[r.pick(&[3, 3, 3, 2, 1]) as u8]);
                put8(&mut mem, b + 0x10a, &[r.below(8) as u8]);
                put8(&mut mem, b + 0x112, &(r.pick(&[0xffff, 7, 7]) as u16).to_le_bytes());
                put(&mut mem, b + 4, r.next());
                put(&mut mem, b + 0x3ec, r.next());
                dress_notice(&mut mem, &mut r);
                case(0xe2d80, &f, &[UNIT], Init::default(), Cmp::Truth, &callees, &notice_answers(seed), &mem, &format!("seed {seed}"));
            }
        }

        fn velocity(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            move |n, s, ram| {
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                if s.target == 0xba1d0 {
                    let p = s.regs[ECX];
                    for i in 0..3 {
                        let v = { let extra = r.float(); r.pick(&[0.0f32.to_bits(), 0.01f32.to_bits(), 0.5f32.to_bits(), extra]) };
                        ram.put(p + 4 * i, v);
                    }
                }
                0
            }
        }

        #[test]
        fn the_fall_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::fall_update(cx)) };
            // The fall impact `e4d90` is typed (`sim_objects::biped::impact`)
            // and runs as the lifted body on the other side; the body's state
            // byte (`+3dc`) is not 1 here, so it calls nothing.
            let callees = [callee(0xba1d0, 1, &[EAX])];
            for seed in 1..=400u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                time(&mut mem, &mut r);
                put8(&mut mem, UNIT_BODY + 0x39a, &[r.pick(&[0, 1, 2, 5, 0x7f, 0x80, 0xff]) as u8]);
                let init = Init { esi: UNIT, ..Default::default() };
                case(0xe45e0, &f, &[], init, Cmp::Skip, &callees, &velocity(seed), &mem, &format!("seed {seed}"));
            }
        }

        #[test]
        fn the_animation_state_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::animation_state(cx)) };
            // The fall impact `e4d90` runs typed and lifted, as in the fall
            // update: no callee is left.
            let callees: [Callee; 0] = [];
            let names = [ram.read_u32(0xe4c9a).unwrap(), ram.read_u32(0xe4ca2).unwrap()];
            for seed in 1..=600u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                time(&mut mem, &mut r);
                let b = UNIT_BODY;
                put8(&mut mem, b + 0x34a, &[r.pick(&[0, 0, 1, 2, 0xff]) as u8]);
                put8(&mut mem, b + 0x39b, &[r.pick(&[0, 1, 2, 0x7f, 0x80, 0xff]) as u8]);
                put8(&mut mem, b + 0x39f, &[r.pick(&[0, 1, 5, 0x7f, 0x80, 0xff]) as u8]);
                put8(&mut mem, b + 0x12a, &(BLOCK as u16).to_le_bytes());
                put(&mut mem, b + BLOCK + 0x7c, r.pick(&[names[0], names[1], names[1], 0x1234]));
                put(&mut mem, b + BLOCK, r.pick(&[NONE, 5, 5]));
                put8(&mut mem, b + BLOCK + 6, &(r.pick(&[0xffff, 3]) as u16).to_le_bytes());
                put(&mut mem, b + BLOCK + 0x1c, r.pick(&[0.0f32.to_bits(), (-0.0f32).to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits()]));
                let init = Init { edi: UNIT, ..Default::default() };
                case(0xe4c50, &f, &[], init, Cmp::Skip, &callees, &quiet, &mem, &format!("seed {seed}"));
            }
        }
    }

    /// The look update `de190`: the gate (`10f820`) and the basis (`de080`) run
    /// lifted on one side and typed on the other; the markers and the clamp
    /// are stubs that write what the real callees write.
    mod look {
        use super::*;

        const MATRICES: u32 = 0x400;

        fn callees() -> Vec<Callee> {
            let marker = guest_layout::points::SIM_MARKER_TRANSFORMS.base;
            let clamp = guest_layout::points::UNIT_CLAMP_DIRECTION.base;
            vec![
                // The buffer pointer and `cl` are not compared: the frame
                // sits at a different place on each side.
                // `b8d30` takes the object, name and capacity on the stack
                // and `cl`; it overwrites `eax` and `esi` before reading
                // them. At the second call the lifted `eax` is the first
                // call's answer, so no register is compared.
                Callee { target: marker, args: 3, regs: &[], masks: &[], reads: &[] },
                Callee { target: clamp, args: 2, regs: &[EAX], masks: &[(0, 0)], reads: &[(Src::Arg(0), 3)] },
            ]
        }

        fn answer(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            let marker = guest_layout::points::SIM_MARKER_TRANSFORMS.base;
            let clamp = guest_layout::points::UNIT_CLAMP_DIRECTION.base;
            move |n, s, ram| {
                let m = mix(seed, n, s.target);
                let mut r = Rng(u64::from(m) | 1);
                match s.target {
                    t if t == marker => {
                        for i in 0..3 {
                            ram.put(s.regs[EBX] + 0x60 + 4 * i, r.float());
                        }
                        r.pick(&[0, 1, 0x1_0000, 0xffff_0001])
                    }
                    t if t == clamp => {
                        for i in 0..3 {
                            ram.put(s.args[0] + 4 * i, r.float());
                        }
                        0
                    }
                    _ => r.pick(&[0, 0, 0, 1]),
                }
            }
        }

        #[test]
        fn the_look_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::look_update(cx)) };
            let callees = callees();
            for seed in 1..=500u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                let b = UNIT_BODY;
                put(&mut mem, b + 0x13c, r.pick(&[NONE, 7, 7, 7]));
                put8(&mut mem, b + 0x116, &(MATRICES as u16).to_le_bytes());
                dress_look_gate(&mut mem, &mut r, b, 0x700);
                for i in 0..3 {
                    put(&mut mem, b + MATRICES + 0x28 + 4 * i, r.float());
                    put(&mut mem, b + 0x168 + 4 * i, r.float());
                    // The basis `de080` is typed on both sides: its node
                    // vector (`+7c`) is dressed, short ones included.
                    put(&mut mem, b + 0x7c + 4 * i, { let extra = r.float(); r.pick(&[extra, extra, 0.0f32.to_bits(), 1.0e-6f32.to_bits(), f32::NAN.to_bits()]) });
                    put(&mut mem, b + 0x3cc + 4 * i, { let extra = r.float(); r.pick(&[extra, 0.0f32.to_bits(), f32::NAN.to_bits()]) });
                }
                put8(&mut mem, b + 0x3c8, &[r.pick(&[0, 1, 1, 1]) as u8]);
                let init = Init { eax: UNIT, ..Default::default() };
                case(0xde190, &f, &[], init, Cmp::Skip, &callees, &answer(seed), &mem, &format!("seed {seed}"));
            }
        }
    }

    /// The unit action callbacks `e6830`: the descriptors are rebuilt in free
    /// RAM with callbacks at made-up targets (the stubs answer them), a
    /// third of them none.
    mod actions {
        use super::*;

        const DESCRIPTORS: u32 = 0x0046_77c8;
        const DESC: u32 = 0x0060_9000;
        const TARGET: u32 = 0x0070_0000;
        const RECORD: u32 = UNIT_BODY + 0x500;
        const COUNT: u32 = 64;

        fn callees() -> Vec<Callee> {
            (0..COUNT)
                .map(|i| Callee { target: TARGET + 0x10 * i, args: 2, regs: &[EAX, ECX], masks: &[], reads: &[] })
                .collect()
        }

        #[test]
        fn the_unit_action_callbacks_match_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::actions_update(cx)) };
            let callees = callees();
            for seed in 1..=300u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                for i in 0..COUNT {
                    put(&mut mem, DESCRIPTORS + 4 * i, DESC + 8 * i);
                    put(&mut mem, DESC + 8 * i + 4, if r.below(3) == 0 { 0 } else { TARGET + 0x10 * i });
                }
                put8(&mut mem, UNIT_BODY + 0x346, &(0x500u16).to_le_bytes());
                for w in 0..3 {
                    put(&mut mem, RECORD + 4 + 4 * w, r.next() & r.next());
                }
                // A callback's answer is its place and target; a false one
                // clears nothing itself, the update does.
                let answer = |n: usize, s: &Raw, _: &mut dyn Ram| mix(seed, n, s.target) & 1;
                case(0xe6830, &f, &[UNIT], Init::default(), Cmp::Truth, &callees, &answer, &mem, &format!("seed {seed}"));
            }
        }
    }

    /// The biped update `dd360`: its carrier, timer update, action request,
    /// animation kind, landing test, fall update, animation state update,
    /// look update and action callbacks run lifted on one side and typed on
    /// the other (their own guest callees are stubs, and no action is set,
    /// so no action callback runs); the seat updates, the movement and
    /// animation steps, fall impact, the post state, the entity event, the unit
    /// animation state, the wake and the normalise are stubs on both.
    mod update {
        use super::*;
        use guest_layout::points;

        const TIME: u32 = 0x0063_0000;
        const GLOBALS: u32 = 0x0063_0100;
        const RANDOM_WORD: u32 = 0x0063_0600;
        const BLOCK: u32 = 0x200;
        const MATRICES: u32 = 0x600;
        const ACTION_RECORD: u32 = 0x500;
        /// The operand addresses of the names the animation kind and the
        /// state update compare with.
        const NAMES: [u32; 9] = [0xdd302, 0xdd30e, 0xdd318, 0xdd320, 0xdd329, 0xdd331, 0xdd33d, 0xe4c9a, 0xe4ca2];

        fn c(target: u32, args: usize, regs: &'static [usize], masks: &'static [(usize, u32)], reads: &'static [(Src, usize)]) -> Callee {
            Callee { target, args, regs, masks, reads }
        }

        fn callees() -> Vec<Callee> {
            let marker = points::SIM_MARKER_TRANSFORMS.base;
            let clamp = points::UNIT_CLAMP_DIRECTION.base;
            vec![
                // The timer update.
                c(0x1e54d0, 1, &[EDI], &[], &[]),
                c(0x1cd070, 5, &[EAX, ECX], &[], &[]),
                c(0x113740, 0, &[EAX], &[], &[]),
                c(0x1cc0a0, 0, &[ESI], &[], &[]),
                c(0xba350, 1, &[ESI], &[], &[]),
                c(0x113410, 1, &[], &[], &[]),
                // The action request, the fall update and the animation state.
                // e6910 wakes the unit before the request handler at e6917.
                c(points::OBJECT_WAKE.base, 0, &[EAX], &[], &[]),
                // Every action descriptor names this handler (`dress`).
                c(0x001c_9500, 2, &[], &[(1, 0)], &[(Src::Arg(1), 8)]),
                c(0xba1d0, 1, &[EAX], &[], &[]),
                // sim_biped::impact_tests covers the position, leaf and
                // sweep queries and effect spawning inside the impact.
                c(0xe4d90, 3, &[EDX], &[], &[]),
                // The look update.
                // `b8d30` overwrites `eax` and `esi` before reading them,
                // and at its second call the lifted `eax` is the first
                // call's answer: no register is compared (as in the look
                // update's own differential).
                c(marker, 3, &[], &[], &[]),
                c(clamp, 2, &[EAX], &[(0, 0)], &[(Src::Arg(0), 3)]),
                // What the update itself still calls. The records and out
                // blocks are frames: their pointers are not compared.
                c(0xe3380, 1, &[], &[], &[]),
                c(0xe3700, 0, &[EAX], &[], &[]),
                c(0x30bf0, 0, &[], &[], &[(Src::Reg(EAX), 3)]),
                c(0xe01d0, 2, &[], &[(1, 0)], &[(Src::Arg(1), 3)]),
                c(0xdc5c0, 2, &[], &[(1, 0)], &[]),
                c(0x1e5af0, 1, &[ECX, EDX], &[], &[]),
                c(0xe24f0, 3, &[], &[(1, 0), (2, 0)], &[(Src::Arg(1), 3)]),
                c(0xe0ef0, 1, &[], &[], &[]),
                c(0xe3910, 0, &[EAX], &[], &[]),
                c(0x10f340, 2, &[EAX], &[], &[]),
                c(0x113e40, 0, &[EAX], &[], &[]),
                c(0xb58c0, 2, &[], &[], &[]),
                c(0x111650, 2, &[], &[(1, 0)], &[(Src::Arg(1), 3)]),
                c(0xbba20, 0, &[EAX], &[], &[]),
            ]
            .into_iter()
            .chain(pose_callees())
            .collect()
        }

        fn answer(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            let marker = points::SIM_MARKER_TRANSFORMS.base;
            let clamp = points::UNIT_CLAMP_DIRECTION.base;
            move |n, s, ram| {
                if pose_answer(seed, n, s, ram) {
                    return 0;
                }
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                match s.target {
                    0xba1d0 => {
                        for i in 0..3 {
                            let v = { let extra = r.float(); r.pick(&[0.0f32.to_bits(), 0.01f32.to_bits(), 0.5f32.to_bits(), extra]) };
                            ram.put(s.regs[ECX] + 4 * i, v);
                        }
                        0
                    }
                    // The length `xmm0` answers: the update resets the
                    // vector when it equals the image's constant.
                    0x30bf0 => {
                        let extra = r.float();
                        r.pick(&[0.0f32.to_bits(), 0.0f32.to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits(), extra])
                    }
                    t if t == marker => {
                        for i in 0..3 {
                            ram.put(s.regs[EBX] + 0x60 + 4 * i, r.float());
                        }
                        r.pick(&[0, 1, 0x1_0000, 0xffff_0001])
                    }
                    t if t == clamp => {
                        for i in 0..3 {
                            ram.put(s.args[0] + 4 * i, r.float());
                        }
                        0
                    }
                    _ => r.pick(&[0, 0, 1, 1, 0x100]),
                }
            }
        }

        /// The globals, the parent, the biped's fields and the definitions
        /// the update and its typed systems read.
        fn dress(mem: &mut FlatMemory, r: &mut Rng) {
            put(mem, points::GAME_TIME.base, TIME);
            put8(mem, TIME + 2, &(r.pick(&[30, 60, 2, 0, 0xffff]) as u16).to_le_bytes());
            put(mem, TIME + 4, r.pick(&[(1.0f32 / 30.0).to_bits(), 0.5f32.to_bits(), 0, f32::NAN.to_bits()]));
            put(mem, TIME + 8, r.pick(&[0, 1, 5, 1000, 0xffff_fff0]));
            put(mem, points::GAME_GLOBALS.base, GLOBALS);
            put8(mem, GLOBALS + 0xc, &[r.pick(&[4, 1, 2]) as u8]);
            put(mem, 0x0046_87a8, VECTOR);
            // e414d advances the generator in place. e419e takes the
            // cross product with the reference vector on the low-speed path.
            put(mem, 0x004e_7408, RANDOM_WORD);
            put(mem, RANDOM_WORD, r.0 as u32);
            put(mem, 0x0046_87b0, VECTOR);
            // The parent: a vehicle, a biped or another type, its own
            // carrier or (flagged bit 26) none.
            put8(mem, OBJ_DATA + 12 + 3, &[r.pick(&[0, 1, 1, 1, 2]) as u8]);
            put(mem, PARENT_BODY + 4, r.pick(&[0, 0, 0, 1 << 26, 1 << 29]));
            put(mem, PARENT_BODY + 0x14, NONE);
            put8(mem, PARENT_BODY + 0x34b, &[r.pick(&[0, 1, 3, 0x7f, 0xff]) as u8]);
            put8(mem, PARENT_BODY + 0x10a, &[r.next() as u8]);
            for seat in 0..6u32 {
                let seconds = [0.0f32, 0.05, 0.5, 2.0, -1.0, f32::NAN, 100.0][r.below(7) as usize];
                put(mem, SEATS + seat * 0xb0 + 0x20, seconds.to_bits());
            }
            for d in 0..4u32 {
                put(mem, DEFS + d * 0x400 + 0x264, r.next());
                put(mem, DEFS + d * 0x400 + 0x1f0, r.next());
            }

            let b = UNIT_BODY;
            dress_notice(mem, r);
            put(mem, b + 0xb4, r.pick(&[NONE, 3, 3, 3, 5]));
            put(mem, b + 0x14, r.pick(&[NONE, PARENT, PARENT, PARENT]));
            put8(mem, b + 0x1fc, &(r.pick(&[0xffff, 0, 1, 2, 5]) as u16).to_le_bytes());
            put(mem, b + 4, r.next());
            put8(mem, b + 0x10a, &[r.below(8) as u8]);
            put8(mem, b + 0xc1, &[r.below(2) as u8]);
            put8(mem, b + 0x3dc, &[r.pick(&[0, 1, 1, 1, 2, 3, 3, 4, 6]) as u8]);
            put8(mem, b + 0x348, &[r.pick(&[0, 1, 2, 3, 0x41, 0x83]) as u8]);
            put8(mem, b + 0x34a, &[r.pick(&[0, 1, 2, 0xff]) as u8]);
            for off in [0x399, 0x39a, 0x39b, 0x39f] {
                put8(mem, b + off, &[r.pick(&[0, 1, 5, 8, 0x7e, 0x7f, 0x80, 0xff]) as u8]);
            }
            put8(mem, b + 0x39d, &[r.pick(&[0, 1, 1, 2]) as u8]);
            put8(mem, b + 0x34c, &(r.pick(&[0xffff, 1]) as u16).to_le_bytes());
            put8(mem, b + 0x112, &(r.pick(&[0xffff, 7]) as u16).to_le_bytes());
            put(mem, b + 0xd4, r.pick(&[NONE, 0x00e9_0001, 5]));
            for i in 0..3 {
                let v = { let extra = r.float(); r.pick(&[0.0f32.to_bits(), 3.0f32.to_bits(), extra]) };
                put(mem, b + 0x150 + 4 * i, v);
                let v = { let extra = r.float(); r.pick(&[0.0f32.to_bits(), 0.001f32.to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits(), extra]) };
                put(mem, b + 0x1b0 + 4 * i, v);
            }
            // The animation block, its name one the kind and the state
            // update compare with, or next to it.
            put8(mem, b + 0x12a, &(BLOCK as u16).to_le_bytes());
            let name = mem.read_u32(r.pick(&NAMES)).expect("image").wrapping_add(r.pick(&[0, 0, 1, NONE]));
            put(mem, b + BLOCK + 0x7c, name);
            put(mem, b + BLOCK, r.pick(&[NONE, 5, 5]));
            put8(mem, b + BLOCK + 6, &(r.pick(&[0xffff, 3]) as u16).to_le_bytes());
            put(mem, b + BLOCK + 0x1c, r.pick(&[0.0f32.to_bits(), (-0.0f32).to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits()]));
            // The walking move (`e4450`): the split-screen record that may
            // hide the impact, and the landing's counters.
            put(mem, 0x0051_0c50, r.pick(&[0, 0x0063_0900, 0x0063_0900]));
            put8(mem, 0x0063_0905, &[r.pick(&[0, 1]) as u8]);
            put8(mem, b + 0x34c, &(r.pick(&[0u32, 1, 2, 0xffff, 0xffff]) as u16).to_le_bytes());
            put8(mem, b + 0x34e, &[r.pick(&[0, 1, 2, 5, 0x7f, 0xff]) as u8, r.pick(&[0, 1, 2, 4, 9, 0x80]) as u8]);
            // The action requests (`e6900`): every descriptor names one
            // handler, and the actor 7 has a log (or none) for the answers.
            for k in 0..0x3cu32 {
                put(mem, 0x0046_77c8 + 4 * k, 0x0063_2000 + 16 * k);
                put(mem, 0x0063_2000 + 16 * k, 0x001c_9500);
            }
            put(mem, 0x004e_8c24, 0x0063_0800);
            // The datum array's `+44`: the pointer to its first record.
            put(mem, 0x0063_0800 + 0x44, 0x0063_0a00 - 7 * 0x21c);
            put(mem, 0x0051_e9c0, 0x0063_3000);
            put8(mem, 0x0063_0a00 + 0x28, &(r.pick(&[0, 1, 0xffff, 0xfffe]) as u16).to_le_bytes());
            for w in 0..0x200u32 {
                let any = r.next();
                put(mem, 0x0063_3000 - 0x400 + 4 * w, r.pick(&[0, 3, 0xffff_fff0, any]));
            }
            // The look: the gate word, the matrices and the aim history.
            put(mem, b + 0x13c, r.pick(&[NONE, 7, 7, 7]));
            put8(mem, b + 0x116, &(MATRICES as u16).to_le_bytes());
            dress_look_gate(mem, r, b, 0x700);
            for i in 0..3 {
                put(mem, b + MATRICES + 0x28 + 4 * i, r.float());
                put(mem, b + 0x168 + 4 * i, r.float());
                put(mem, b + 0x7c + 4 * i, { let extra = r.float(); r.pick(&[extra, extra, 0.0f32.to_bits(), 1.0e-6f32.to_bits(), f32::NAN.to_bits()]) });
                put(mem, b + 0x3cc + 4 * i, { let extra = r.float(); r.pick(&[extra, 0.0f32.to_bits(), f32::NAN.to_bits()]) });
            }
            put8(mem, b + 0x3c8, &[r.pick(&[0, 1, 1, 1]) as u8]);
            // No action is set: the record's bitmap is empty.
            put8(mem, b + 0x346, &(ACTION_RECORD as u16).to_le_bytes());
            for w in 0..3 {
                put(mem, b + ACTION_RECORD + 4 + 4 * w, 0);
            }
        }

        #[test]
        fn the_biped_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = crate::biped_update::entry;
            let callees = callees();
            for seed in 1..=800u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                dress(&mut mem, &mut r);
                case(0xdd360, &f, &[UNIT], Init::default(), Cmp::Truth, &callees, &answer(seed), &mem, &format!("seed {seed}"));
            }
        }
    }

    /// The post update `dd990` with every guest callee stubbed: the root,
    /// the AI hook, the damage packet, the velocity calls, the wakes, the
    /// component, the world position, the physics step and its input, the
    /// contact shape, the landing gate, the contact basis, the actor speed,
    /// the collision query, the stuck report, the rigid body and the
    /// callees of the step kernels. The crouch step, the crouch height, the
    /// ground probe, the jump, the physics input, the landing and the contact
    /// updates run lifted on one side and typed on the other.
    mod post {
        use super::*;
        use guest_layout::points;

        const TIME: u32 = 0x0062_0000;
        const GLOBALS: u32 = 0x0062_0100;
        const MATG: u32 = 0x0062_0200;
        const MATG_RECORD: u32 = 0x0062_0300;
        const GRAVITY: u32 = 0x0062_0400;
        const DOWN: u32 = 0x0062_0440;
        const COMP_ARRAY: u32 = 0x0062_1000;
        const COMP_DATA: u32 = 0x0062_1100;
        const COMPONENT: u32 = COMP_DATA + 3 * 0xa0;
        const CONTACTS: u32 = 0x0062_2000;
        const ACTOR_ARRAY: u32 = 0x0062_3000;
        const ACTOR_DATA: u32 = 0x0062_3100;
        const CONTACT_DEF: u32 = 0x0062_6000;
        const MODEL: u32 = 0x0062_6100;
        const PARTS: u32 = 0x0062_6200;
        const SHAPE: u32 = 0x0062_6400;
        const SURFACE_OWNER: u32 = 0x0062_6500;
        const STRUCT: u32 = 0x0062_6600;
        const BSP_RECORDS: u32 = 0x0062_6800;
        const CLUSTERS: u32 = 0x0062_6a00;
        const CLUSTER_B4: u32 = 0x0062_6c00;
        const CLUSTER_C: u32 = 0x0062_6c40;
        const CONTACT_OBJECTS: u32 = 0x0062_6e00;
        const PART_SURFACES: u32 = 0x0062_7000;
        const SURFACE_FLAGS: u32 = 0x0062_8000;
        const STRUCT_FLAGS: u32 = 0x0062_8400;
        const COLLISION_MODEL: u32 = 0x0062_9000;
        const REGIONS: u32 = 0x0062_9100;
        const PERMUTATIONS: u32 = 0x0062_a000;
        const CHARACTER: u32 = 0x0062_b800;
        const MOVEMENT: u32 = 0x0062_b900;
        const ACTOR_SPEEDS: u32 = 0x0062_ba00;
        const BLOCK: u32 = 0x350;
        const DATA: u32 = guest_layout::datum::layout::DATA;

        fn c(target: u32, args: usize, regs: &'static [usize], masks: &'static [(usize, u32)], reads: &'static [(Src, usize)]) -> Callee {
            Callee { target, args, regs, masks, reads }
        }

        fn callees() -> Vec<Callee> {
            vec![
                c(0xbaf80, 0, &[ECX], &[], &[]),
                c(0x1ec500, 0, &[EDI], &[], &[]),
                c(0xd6660, 1, &[], &[], &[]),
                c(0xd66d0, 2, &[], &[(1, 0)], &[(Src::Arg(1), 32)]),
                c(0xd7b80, 6, &[], &[(0, 0)], &[(Src::Arg(0), 34)]),
                c(0xba1d0, 1, &[EAX], &[], &[]),
                c(0xb7740, 1, &[EAX, EDI], &[], &[(Src::Reg(ECX), 3)]),
                c(0x1c4b00, 2, &[EAX], &[], &[(Src::Reg(EBX), 3)]),
                c(0xb9b90, 1, &[DL], &[], &[]),
                c(0xb7360, 0, &[EAX], &[], &[]),
                c(0xbba20, 0, &[EAX], &[], &[]),
                c(0x1d1c10, 0, &[ESI], &[], &[]),
                // The out pointer is the body's or a frame: only the answer
                // and the bytes written there are compared.
                c(0xb9dd0, 0, &[EAX], &[], &[]),
                c(0x1e5a60, 0, &[EBX], &[], &[(Src::Reg(EAX), 22)]),
                c(0x1efb40, 1, &[EDI], &[], &[]),
                c(0x1cfdf0, 0, &[EDX, ESI], &[], &[]),
                // `1201a0` normalises the vector in `eax` (`fld [eax+8]` at its
                // second instruction).
                c(0x1201a0, 0, &[EAX, ECX], &[], &[(Src::Reg(EAX), 3)]),
                c(0x1697c0, 6, &[], &[(1, 0), (2, 0), (5, 0)], &[(Src::Arg(1), 3), (Src::Arg(2), 3)]),
                c(0x114b60, 3, &[EAX, EDX], &[], &[]),
                c(0xba160, 1, &[EAX], &[(0, 0)], &[]),
                // `1d0870` reads the component record in `ecx` first.
                c(0x1d0870, 0, &[EAX, ECX], &[], &[]),
                c(0x25aad0, 1, &[EAX, EDX], &[(0, 0)], &[(Src::Arg(0), 1)]),
                c(0xe4770, 1, &[EDI, ESI], &[], &[]),
                c(0xbadc0, 1, &[EAX], &[], &[]),
                c(0x1c9c00, 0, &[EAX], &[], &[]),
                c(0x1fb6f0, 1, &[], &[], &[]),
            ]
        }

        fn answer(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            move |n, s, ram| {
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                match s.target {
                    // The root is the unit or the parent it rides in: a root
                    // outside the unit's tree is not one the biped host holds
                    // (it reads the tree, not the whole arena), so the parent
                    // is only the root when the unit's link names it.
                    0xbaf80 => {
                        let parent = ram.get(UNIT_BODY + 0x14);
                        r.pick(&[UNIT, if parent == PARENT { PARENT } else { UNIT }, UNIT])
                    }
                    0xd6660 => {
                        for i in 0..34 {
                            ram.put(s.regs[EDX] + 4 * i, r.next());
                        }
                        0
                    }
                    0xba1d0 => {
                        for i in 0..3 {
                            let v = { let extra = r.float(); r.pick(&[0.0f32.to_bits(), 0.01f32.to_bits(), extra]) };
                            ram.put(s.regs[ECX] + 4 * i, v);
                        }
                        0
                    }
                    0x1c4b00 => {
                        if r.below(2) == 0 {
                            for i in 0..3 {
                                ram.put(s.regs[EBX] + 4 * i, r.float());
                            }
                        }
                        0
                    }
                    0x1697c0 => {
                        for i in 0..3 {
                            ram.put(s.args[5] + 8 + 4 * i, r.float());
                        }
                        r.pick(&[0, 1, 1])
                    }
                    0xba160 => {
                        for i in 0..13 {
                            ram.put(s.args[0] + 4 * i, r.float());
                        }
                        0
                    }
                    0x1e5a60 => {
                        let out = s.regs[ECX];
                        let flags = r.pick(&[0, 1, 2, 3]) | (r.next() & 0xff00);
                        ram.put(out + 4, flags);
                        let index = r.pick(&[NONE, 0, 1, 2, 3, 4, 0xffff_fffe, 7, 0x8000_0000]);
                        ram.put(out + 8, index);
                        let object = r.pick(&[NONE, UNIT, PARENT]);
                        ram.put(out + 12, object);
                        0
                    }
                    0x1d0870 => {
                        for i in 0..3 {
                            ram.put(s.regs[EDI] + 4 * i, r.float());
                        }
                        0
                    }
                    0x25aad0 => {
                        ram.put(s.args[0], { let extra = r.float(); r.pick(&[0.5f32.to_bits(), 3.0f32.to_bits(), extra]) });
                        0
                    }
                    0xb9dd0 => {
                        for i in 0..3 {
                            ram.put(s.regs[ESI] + 4 * i, r.float());
                        }
                        0
                    }
                    0x1201a0 => {
                        for i in 0..3 {
                            ram.put(s.regs[EAX] + 4 * i, r.float());
                        }
                        0
                    }
                    0x1efb40 => {
                        let [_, bsp, permutation, region] = s.regs[EDI].to_le_bytes();
                        ram.put(s.regs[ESI] + 8, COLLISION_MODEL);
                        ram.put(COLLISION_MODEL + 0x20, REGIONS);
                        ram.put(REGIONS + 12 * u32::from(region) + 8, PERMUTATIONS);
                        ram.put(PERMUTATIONS + 20 * u32::from(permutation) + 8, SHAPE - 4 - 0x44 * u32::from(bsp));
                        r.pick(&[0, 0, 1, 1, 0x100])
                    }
                    0xbadc0 => r.pick(&[0, 1, NONE]),
                    _ => r.pick(&[0, 0, 1, 1, 0x100]),
                }
            }
        }

        fn f32s(mem: &mut FlatMemory, at: u32, v: f32) {
            put(mem, at, v.to_bits());
        }

        /// The globals, the tables and the records the post update reads.
        fn dress(mem: &mut FlatMemory, r: &mut Rng) {
            put(mem, points::GAME_TIME.base, TIME);
            put8(mem, TIME + 2, &(r.pick(&[30, 60, 2]) as u16).to_le_bytes());
            put(mem, TIME + 4, r.pick(&[(1.0f32 / 30.0).to_bits(), 0.5f32.to_bits(), 0, f32::NAN.to_bits()]));
            put(mem, TIME + 8, r.pick(&[0, 1, 5, 1000, 0xffff_fff0]));
            put(mem, points::GAME_GLOBALS.base, GLOBALS);
            put8(mem, GLOBALS + 0xc, &[r.pick(&[4, 1, 2]) as u8]);
            put(mem, points::GLOBALS_TAG.base, MATG);
            put(mem, MATG + 0x144, MATG_RECORD);
            put(mem, MATG_RECORD + 0x28, r.next());
            f32s(mem, MATG_RECORD + 0x64, [3.0, 0.5, 0.0][r.below(3) as usize]);
            put(mem, 0x0051_e9c4, GRAVITY);
            f32s(mem, GRAVITY, 4.5);
            put(mem, 0x0046_87bc, DOWN);
            for (i, v) in [0.0f32, 0.0, if r.below(2) == 0 { -1.0 } else { 1.0 }].into_iter().enumerate() {
                f32s(mem, DOWN + 4 * i as u32, v);
            }
            put(mem, 0x0046_87b0, r.next());

            put(mem, points::PHYSICS_COMPONENTS.base, COMP_ARRAY);
            put(mem, COMP_ARRAY + DATA, COMP_DATA);
            put(mem, COMPONENT + 0x88, CONTACTS);
            put(mem, COMPONENT + 0x8c, 3);
            put(mem, COMPONENT + 0x70, r.next());
            f32s(mem, COMPONENT + 0x14, 0.75);
            put8(mem, COMPONENT + 0x18, &[r.pick(&[0, 2, 0x80, 7]) as u8]);
            put(mem, COMPONENT + 0x74, 3);

            put(mem, points::ACTORS.base, ACTOR_ARRAY);
            put(mem, ACTOR_ARRAY + DATA, ACTOR_DATA);
            for i in 0..2u32 {
                put(mem, ACTOR_DATA + 0x888 * i + 0x858, r.pick(&[NONE, 0]));
                put(mem, ACTOR_DATA + 0x888 * i + 0x54, 6);
            }
            put(mem, TAGS + 16 * 6 + 8, CHARACTER);
            put(mem, CHARACTER + 0x5c, 1);
            put(mem, CHARACTER + 0x60, MOVEMENT);
            put8(mem, MOVEMENT + 0x1a, &(r.below(9) as i16 - 1).to_le_bytes());
            put(mem, MATG + 0xc8, 1);
            put(mem, MATG + 0xcc, ACTOR_SPEEDS);
            for slot in 0..6 {
                f32s(mem, ACTOR_SPEEDS + 0x98 + 4 * slot, (1 + slot) as f32 / 16.0);
            }

            // The contact object: PARENT, a definition with a model of parts
            // of surfaces; the structure and the shape's surface flags.
            put(mem, PARENT_BODY, 0xe300_0004);
            put(mem, PARENT_BODY + 4, r.pick(&[1 << 22, 0, 1 << 22]));
            put8(mem, PARENT_BODY + 0xc1, &[r.below(2) as u8]);
            put(mem, guest_layout::points::TAG_ENTRIES.base, TAGS);
            put(mem, TAGS + 16 * 4 + 8, CONTACT_DEF);
            put(mem, CONTACT_DEF + 0x38, 5);
            put(mem, TAGS + 16 * 5 + 8, MODEL);
            put(mem, MODEL + 0x74, PARTS);
            for p in 0..32u32 {
                put8(mem, PARTS + 16 * p + 4, &[r.next() as u8]);
                put(mem, PARTS + 16 * p + 0xc, PART_SURFACES);
            }
            for s in 0..0x100u32 {
                put8(mem, PART_SURFACES + 8 * s + 5, &[r.next() as u8]);
            }
            put(mem, SURFACE_OWNER + 0x2c, SURFACE_FLAGS);
            put(mem, 0x004e_0340, SURFACE_OWNER);
            put(mem, SHAPE + 0x2c, SURFACE_FLAGS);
            for s in 0..64u32 {
                put8(mem, SURFACE_FLAGS + 8 * s + 4, &[r.below(2) as u8]);
            }
            put(mem, 0x004e_0348, STRUCT);
            put(mem, STRUCT + 0x144, BSP_RECORDS);
            put(mem, STRUCT + 0x13c, CLUSTERS);
            for i in 0..4u32 {
                put8(mem, BSP_RECORDS + 0x58 * i + 0x34, &(r.below(2) as u16).to_le_bytes());
            }
            for j in 0..2u32 {
                put(mem, CLUSTERS + 0xc8 * j + 0xb4, CLUSTER_B4);
            }
            put(mem, CLUSTER_B4 + 0xc, CLUSTER_C);
            put(mem, CLUSTER_C + 0x2c, STRUCT_FLAGS);
            for s in 0..0x80u32 {
                put8(mem, STRUCT_FLAGS + 8 * s + 4, &[r.below(2) as u8]);
            }
            put(mem, 0x0051_e9cc, CONTACT_OBJECTS);
            for i in 0..4u32 {
                put(mem, CONTACT_OBJECTS + 4 * i, r.pick(&[NONE, PARENT, PARENT]));
            }
            for i in 0..4u32 {
                let record = CONTACTS + 0x48 * i;
                let options = [
                    NONE,
                    1 << 29 | r.below(8),
                    4 << 29 | r.below(0x2000) << 16 | r.below(4),
                    5 << 29 | r.below(0x20) << 16 | r.below(4),
                    2 << 29,
                    4 << 29,
                ];
                let kind = r.pick(&options);
                put(mem, record + 4, kind);
                put(mem, record + 0xc, r.below(8));
                put(mem, record + 0x18, r.pick(&[NONE, PARENT, UNIT]));
                for w in 0..6 {
                    put(mem, record + 0x1c + 4 * w, r.float());
                }
            }

            for d in 0..4u32 {
                let def = DEFS + d * 0x400;
                f32s(mem, def + 0x250, [2.0, 0.0, 1.5][r.below(3) as usize]);
                put(mem, def + 0x264, r.pick(&[0, 2, 8, 0xa]));
                f32s(mem, def + 0x268, 1.5);
                f32s(mem, def + 0x26c, 0.5);
                put(mem, def + 0x1f0, r.pick(&[0, 4, 0, 5]));
                for (off, v) in [(0x1fc, 0.5f32), (0x200, 1.0), (0x204, 1.0), (0x208, 4.0), (0x20c, 8.0)] {
                    f32s(mem, def + off, if r.below(4) == 0 { f32::from_bits(r.float()) } else { v });
                }
            }
        }

        /// The biped's body.
        fn body(mem: &mut FlatMemory, r: &mut Rng, name: u32) {
            let b = UNIT_BODY;
            put(mem, b + 0x14, r.pick(&[NONE, NONE, NONE, PARENT]));
            put(mem, b + 0xb4, r.pick(&[3, 3, 3, 0x1_0003, NONE]));
            put(mem, b + 0xb8, PARENT);
            put8(mem, b + 0xc0, &[r.pick(&[0x40, 0, 0x42, 0x44, 0x40, 0x02, 0x06]) as u8]);
            put8(mem, b + 0xc1, &[u8::from(r.below(4) == 0)]);
            put8(mem, b + 0x12a, &(BLOCK as u16).to_le_bytes());
            put(mem, b + 0x12c, r.pick(&[NONE, 1, 1]));
            put(mem, b + BLOCK + 0x7c, r.pick(&[name, 0x1234, 0x1234]));
            put(mem, b + 0x134, r.pick(&[0, 1 << 23, 1 << 9, 1 << 23]));
            put(mem, b + 0x13c, r.pick(&[NONE, 7]));
            put(mem, b + 0x148, r.pick(&[2, 0, 2]));
            for i in 0..3 {
                put(mem, b + 0x168 + 4 * i, r.float());
            }
            put(mem, b + 0x2c4, r.pick(&[0.0f32.to_bits(), 0.5f32.to_bits(), 1.0f32.to_bits(), 0.25f32.to_bits(), f32::NAN.to_bits()]));
            put8(mem, b + 0x33e, &(0x1e8u16).to_le_bytes());
            put8(mem, b + 0x1e8, &(r.pick(&[0, 4, 0x14, 0x10]) as u16).to_le_bytes());
            put8(mem, b + 0x348, &(r.pick(&[0, 0x2000, 0x40, 0x80, 0x2041, 1, 0x2001, 0x2080]) as u16).to_le_bytes());
            put8(mem, b + 0x349, &[r.next() as u8]);
            put8(mem, b + 0x34b, &[r.below(2) as u8]);
            put8(mem, b + 0x34c, &(r.pick(&[0, 1, 5]) as u16).to_le_bytes());
            for off in [0x354, 0x358, 0x35c, 0x360, 0x364] {
                put(mem, b + off, NONE);
            }
            put(mem, b + 0x354, r.pick(&[NONE, 1, 2, 5]));
            if r.below(5) == 0 {
                put(mem, b + 0x35c, PARENT);
            }
            put(mem, b + 0x38c, r.pick(&[0, 1, 0x1000]));
            put(mem, b + 0x394, r.pick(&[NONE, PARENT, UNIT]));
            put8(mem, b + 0x398, &[r.pick(&[0, 5, 0x80, 0xfe]) as u8]);
            put8(mem, b + 0x399, &[r.pick(&[0, 1, 5, 40, 0x7f, 0x80, 0xff]) as u8]);
            put8(mem, b + 0x39c, &[r.pick(&[0, 0x7f, 20, 1]) as u8]);
            put8(mem, b + 0x39e, &[r.pick(&[0, 0x7f, 3]) as u8]);
            put8(mem, b + 0x3ab, &[r.pick(&[0, 0xfe, 3, 59, 60]) as u8]);
            put8(mem, b + 0x3dc, &[r.pick(&[1, 3, 1, 6, 2, 4, 5, 1, 3]) as u8]);
            put8(mem, b + 0x3f8, &[r.below(2) as u8]);
            put(mem, b + 0x404, r.pick(&[NONE, 1]));
            put(mem, b + 0x408, r.next());
            put(mem, b + 0x45c, r.pick(&[2.5f32.to_bits(), 0.0f32.to_bits(), 6.0f32.to_bits()]));
        }

        mod low_ceiling {
            include!("unit_differential/low_ceiling.rs");
        }

        #[test]
        fn biped_physics_input_passes_the_matrix_translation_with_either_direction_source() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture {
                Box::pin(async move {
                    let (object, record, flag) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
                    sim_objects::biped::post::input::physics_input(&mut typed::BipedCalls::new(cx, object), object, record, flag).await;
                    Ok(entry::Ret::new(0, 12))
                })
            };
            for flags in [0, 1 << 11] {
                let mut mem = ram.clone();
                world(&mut mem, &mut Rng(5));
                put(&mut mem, UNIT_BODY, 0xe300_0000);
                put(&mut mem, DEFS + 0xbc, flags);
                put8(&mut mem, UNIT_BODY + 0x3dc, &[1]);
                put(&mut mem, points::GAME_TIME.base, TIME);
                f32s(&mut mem, TIME + 4, 1.0 / 30.0);
                case(0xdd0d0, &f, &[UNIT, RECORD_BLOCK, 0], Init::default(), Cmp::Skip, &callees(), &answer(17), &mem, "ground input");
            }
        }

        #[test]
        fn the_post_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::post_update(cx)) };
            let callees = callees();
            let name = ram.read_u32(0xe314e).unwrap();
            for seed in 1..=400u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                dress(&mut mem, &mut r);
                body(&mut mem, &mut r, name);
                case(0xdd990, &f, &[UNIT], Init::default(), Cmp::Skip, &callees, &answer(seed), &mem, &format!("seed {seed}"));
            }
        }
    }
}

/// The creature update `118700` and post-physics update `118b80` (slice
/// K3): the AI callees fill the retail frame through pointers, which sits
/// at the same place under the entry's `esp` on both sides, so pointers are
/// compared as they are. The stubs write what the real callees write: the
/// positions, the frame vector, the AI physics block and the flags byte.
mod creature {
    use super::*;
    use sim_bridge::sim_creature as typed;
    use sim_objects::transforms::addr::{REPLICATION_DIRTY, RIGID_LINEAR};

    const TIME: u32 = 0x0060_f000;
    const STEP: u32 = 0x0060_f100;
    const COMPONENTS: u32 = 0x0060_f200;
    const COMPONENT_DATA: u32 = 0x0061_0000;
    const GROUND_GLOBALS: u32 = 0x0061_0800;
    const GROUND_SPEEDS: u32 = 0x0061_0980;

    /// The game time, the AI step, the physics components, the definitions'
    /// flag words and the two bodies' fields the updates branch on.
    fn dress(mem: &mut FlatMemory, r: &mut Rng) {
        put(mem, guest_layout::points::GAME_TIME.base, TIME);
        put8(mem, TIME + 2, &(r.pick(&[30, 0, 0xffff, 0x7fff, 1]) as u16).to_le_bytes());
        let dt = [0.033_333_335f32, 0.0, 1.0, 10.0, f32::NAN, 0.5];
        put(mem, TIME + 4, dt[r.below(dt.len() as u32) as usize].to_bits());
        put(mem, TIME + 8, r.next());
        put(mem, 0x0051_e9c4, STEP);
        put(mem, STEP, r.float());
        put(mem, guest_layout::points::PHYSICS_COMPONENTS.base, COMPONENTS);
        put(mem, COMPONENTS + 0x44, COMPONENT_DATA);
        for d in 0..4u32 {
            put(mem, DEFS + d * 0x400 + 0xd4, r.next());
        }
        for body in [UNIT_BODY, PARENT_BODY] {
            for w in (0x70..0x1b0).step_by(4) {
                put(mem, body + w, r.float());
            }
            put(mem, body + 0xb4, r.pick(&[NONE, 3, 3, 3, 0x1_0003, 2]));
            put8(mem, body + 0x12a, &0x350u16.to_le_bytes());
            // `b9dd0` is Rust: the node (a signed byte), the matrix offset
            // and the matrix it reads, whose scale is 1.0 or not.
            put8(mem, body + 0x18, &[r.pick(&[0u8, 0, 1])]);
            put8(mem, body + 0x116, &0x200u16.to_le_bytes());
            for w in (0..0x68).step_by(4) {
                put(mem, body + 0x200 + w, r.float());
            }
            put(mem, body + 0x200, r.pick(&[1.0f32.to_bits(), 1.0f32.to_bits(), 2.0f32.to_bits(), f32::NAN.to_bits(), 0.5f32.to_bits()]));
            put8(mem, body + 0x12c, &[r.next() as u8, r.next() as u8]);
            put8(mem, body + 0xc0, &[r.next() as u8, r.next() as u8]);
            put8(mem, body + 0x10a, &[r.next() as u8]);
            put(mem, body + 0x144, r.next());
            put(mem, body + 0xb8, r.next());
            put(mem, body + 0xbc, r.next());
            put(mem, body + 0x14, if body == UNIT_BODY { r.pick(&[NONE, PARENT, PARENT]) } else { NONE });
            let counters = [0, 1, 0xfd, 0xfe, 0xff, 5];
            put8(mem, body + 0x130, &[r.pick(&counters) as u8, r.pick(&counters) as u8]);
            put8(mem, body + 0x204, &[r.pick(&[0, 1, 2, 0x80, 0xff]) as u8]);
            put8(mem, body + 0x206, &(r.pick(&[0, 1, 2, 5, 0x8000, 0xffff]) as u16).to_le_bytes());
        }
    }

    fn c(target: u32, args: usize, regs: &'static [usize], masks: &'static [(usize, u32)], reads: &'static [(Src, usize)]) -> Callee {
        Callee { target, args, regs, masks, reads }
    }

    fn floats(ram: &mut dyn Ram, at: u32, n: u32, r: &mut Rng) {
        for i in 0..n {
            let v = { let extra = r.float(); r.pick(&[0.0f32.to_bits(), 0.001f32.to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits(), extra]) };
            ram.put(at + 4 * i, v);
        }
    }

    mod update {
        use super::*;

        fn callees() -> Vec<Callee> {
            vec![
                c(0x118f90, 0, &[EDX], &[], &[]),
                c(0x119380, 2, &[], &[], &[]),
                c(0x1197b0, 1, &[], &[], &[]),
                // Both sides run root velocity (ba1d0), including the parent walk.
                c(RIGID_LINEAR, 0, &[EAX, ECX, EDX], &[], &[]),
                // The two bool arguments pushed with garbage above their
                // low byte are compared by that byte.
                c(
                    0x1e5bb0,
                    21,
                    &[EAX, ECX, EDX, EDI, XMM0],
                    &[(3, 0xff), (8, 0xff)],
                    &[(Src::Reg(EDI), 24), (Src::Arg(14), 3), (Src::Arg(15), 3), (Src::Arg(16), 3), (Src::Arg(19), 3)],
                ),
                c(0x1e6360, 2, &[EAX, EDI, XMM0], &[], &[]),
                c(0x1e5af0, 1, &[EAX, ECX, EDX], &[], &[(Src::Arg(0), 3)]),
                c(0x1e55d0, 2, &[EAX], &[], &[]),
                c(0x119bc0, 0, &[EAX], &[], &[]),
                c(0x1c4b00, 2, &[EAX, EBX], &[], &[(Src::Reg(EBX), 3)]),
                c(0x119500, 1, &[EAX, EDX], &[], &[(Src::Reg(EDX), 3)]),
                c(0x1195c0, 0, &[EDX, EBX], &[], &[(Src::Reg(EBX), 3)]),
                // `119c10` is Rust: its callees are the stubs.
                c(0xbb050, 7, &[], &[], &[]),
                c(0x1df560, 0, &[ECX, ESI], &[], &[]),
                c(0x1696d0, 5, &[EAX, EBX, ESI, EDI], &[], &[]),
                c(0xd66d0, 2, &[], &[], &[]),
                c(0xd7b80, 6, &[EAX, ECX, ESI], &[], &[(Src::Arg(0), 36)]),
                c(0x11d180, 1, &[EAX, ESI, EBX, EDI], &[], &[(Src::Reg(EAX), 3), (Src::Arg(0), 3)]),
                c(0xb75a0, 3, &[EAX, ECX, EDX], &[], &[(Src::Reg(ECX), 3), (Src::Reg(EDX), 3)]),
                c(0xb93b0, 3, &[], &[], &[]),
                // Both sides run the setter (b7740). Compare its replication
                // call here and its writes to the body through same_ram.
                c(REPLICATION_DIRTY, 2, &[], &[], &[]),
                c(0xb9b90, 1, &[DL], &[], &[]),
                c(0xb7360, 0, &[EAX], &[], &[]),
                c(0x11a140, 0, &[EBX], &[], &[]),
                c(0xbba20, 0, &[EAX], &[], &[]),
                c(0xd6bc0, 1, &[], &[], &[]),
            ]
        }

        fn answer(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            move |n, s, ram| {
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                match s.target {
                    0x119380 => {
                        for i in 0..3 {
                            ram.put(s.args[1] + 4 * i, r.next());
                        }
                        r.pick(&[0, 0, 1, 2])
                    }
                    RIGID_LINEAR => {
                        floats(ram, s.regs[ECX], 3, &mut r);
                        0
                    }
                    // The ground finisher reads the update datum's profile and flags.
                    0x1e5bb0 => {
                        ram.put(s.regs[EDI] + 8, s.args[1]);
                        ram.put(s.regs[EDI] + 0x14, r.below(16));
                        floats(ram, s.regs[EDI] + 0xdc, 3, &mut r);
                        floats(ram, s.regs[EDI] + 0x138, 3, &mut r);
                        0
                    }
                    // `+4` a word the query reads, `+c..+18` the velocity,
                    // `+18..+30` the new forward and up.
                    0x1e55d0 => {
                        let p = s.regs[EAX];
                        ram.put(p + 4, r.next());
                        floats(ram, p + 0xc, 3, &mut r);
                        floats(ram, p + 0x18, 6, &mut r);
                        0
                    }
                    // The handles it found, and how many (a signed word).
                    0xbb050 => {
                        for i in 0..16 {
                            ram.put(s.args[5] + 4 * i, r.pick(&[UNIT, PARENT, UNIT]));
                        }
                        r.pick(&[0, 1, 2, 3, 0xffff, 0x1_0002])
                    }
                    0x1df560 => r.pick(&[0, 1, 1, 1]),
                    // The out block: the kind, the distance, the fields
                    // `119c10` copies and the object it hit.
                    0x1696d0 => {
                        let out = s.regs[EDI];
                        for i in 0..0x17 {
                            ram.put(out + 4 * i, r.next());
                        }
                        ram.put(out, r.pick(&[4, 4, 3]));
                        floats(ram, out + 4, 1, &mut r);
                        ram.put(out + 0x40, r.pick(&[UNIT, PARENT]));
                        r.pick(&[0, 1, 1, 1])
                    }
                    REPLICATION_DIRTY | 0xb93b0 | 0xb75a0 | 0xb7360 => 0,
                    0x11d180 => {
                        floats(ram, s.regs[EDI], 6, &mut r);
                        0
                    }
                    0x119bc0 => r.pick(&[0, 1, 2, 0x80]),
                    _ => 0,
                }
            }
        }

        #[test]
        fn the_creature_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            // The lifted update still calls the leaves (`119380` and the rest):
            // both sides keep them stubs.
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::creature_update_with(cx, typed::Leaves::Guest)) };
            let callees = callees();
            for seed in 1..=500u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                dress(&mut mem, &mut r);
                put(&mut mem, 0x004e_034c, GROUND_GLOBALS);
                put(&mut mem, GROUND_GLOBALS + 0x134, GROUND_SPEEDS);
                for slot in 0..19 {
                    put(&mut mem, GROUND_SPEEDS + 4 * slot, ((slot + 1) as f32 / 16.0).to_bits());
                }
                // The two component slots in dress. Exercise the body velocity,
                // rigid velocity and early mover paths with the same body seeds.
                for slot in [2, 3] {
                    let record = COMPONENT_DATA + slot * 0xa0;
                    put8(&mut mem, record + 0x18, &[r.pick(&[0, 1, 2, 0xff])]);
                    put(&mut mem, record + 0x74, 2);
                }
                case(0x118700, &f, &[UNIT], Init::default(), Cmp::Byte, &callees, &answer(seed), &mem, &format!("seed {seed}"));
            }
        }
    }

    mod post {
        use super::*;

        fn callees() -> Vec<Callee> {
            vec![
                c(0xbaf80, 0, &[ECX], &[], &[]),
                c(0x1ec500, 0, &[EDI], &[], &[]),
                c(0xb77d0, 1, &[ESI, EAX], &[], &[(Src::Arg(0), 3)]),
                c(0x1d1c10, 0, &[ESI], &[], &[]),
                c(0x1e5a60, 0, &[EAX, ECX, EBX], &[], &[]),
            ]
        }

        fn answer(seed: u64) -> impl Fn(usize, &Raw, &mut dyn Ram) -> u32 {
            move |n, s, ram| {
                let mut r = Rng(u64::from(mix(seed, n, s.target)) | 1);
                match s.target {
                    0xbaf80 => r.pick(&[UNIT, PARENT]),
                    0x1d1c10 => r.pick(&[0, 0, 1, 0x100]),
                    0x1ec500 => r.pick(&[0, 1]),
                    // The flags byte `+4` into the block it is given.
                    0x1e5a60 => {
                        ram.put(s.regs[ECX] + 4, r.next());
                        0
                    }
                    _ => 0,
                }
            }
        }

        #[test]
        fn the_creature_post_update_matches_lifted() {
            let Some(ram) = image_ram() else { return };
            let f = |cx: entry::Cx| -> EntryFuture { Box::pin(typed::creature_post_update(cx)) };
            let callees = callees();
            for seed in 1..=500u64 {
                let mut r = Rng(seed * 0x9e37_79b9 + 1);
                let mut mem = ram.clone();
                world(&mut mem, &mut r);
                dress(&mut mem, &mut r);
                // `118b10` is Rust: the state word, the flag, the held bit
                // and the pending record it reads (`290190`).
                put(&mut mem, UNIT_BODY + 0x134, r.pick(&[0, 0, NONE, 5]));
                put8(&mut mem, UNIT_BODY + 0x144, &[r.pick(&[0x10, 0x10, 0, 0x1f]) as u8]);
                put8(&mut mem, UNIT_BODY + 0x13a, &0x1e0u16.to_le_bytes());
                put8(&mut mem, UNIT_BODY + 0x1e0 + 0x57, &[r.pick(&[0, 1, 1]) as u8]);
                for w in [0x58, 0x5c, 0x60] {
                    put(&mut mem, UNIT_BODY + 0x1e0 + w, r.next());
                }
                case(0x118b80, &f, &[UNIT], Init::default(), Cmp::Skip, &callees, &answer(seed), &mem, &format!("seed {seed}"));
            }
        }
    }
}

#[path = "unit_differential/jump.rs"]
mod jump;

#[path = "unit_differential/movement_block.rs"]
mod movement_block;
