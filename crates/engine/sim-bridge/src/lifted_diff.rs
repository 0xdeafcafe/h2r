//! A typed entry against the lifted function it replaces
//! (docs/engine/sim-world/sim-world-design.md, slice K7; the differential per body).
//!
//! One [`Case`] starts both sides from the same memory: the lifted original
//! of `point` on the IR interpreter over the image's RAM, and the typed
//! entry under `guest_layout::entry::testing` over a [`FakeGuest`] holding
//! only what the case writes. Every guest callee is a [`Stub`]: both sides
//! see it as a call, and both are answered by the same `eax`. The two must
//! agree on the callout log (target, every register the typed call sets,
//! every stack argument it passes, the x87 operands of a callee that pops
//! them), on `eax` and the bytes the entry pops, and on the watched memory
//! afterwards; [`check_balanced`] also holds the lifted side to the x87
//! stack it started with, and [`check_x87`] both sides to one x87 status
//! word at each callout and at the return.
//!
//! The typed side faults on an address the case did not write, so a case
//! that passes names everything the body reads; [`check_image`] gives it the
//! image's RAM below [`IMAGE_SPAN`] as well, for an update that reads tag
//! data and constants the case does not name. Callees write nothing: a
//! case that needs the callee's effect writes it up front. Needs the base
//! XBE (`H2_XBE`); [`check`] returns false and the test passes without it.

use guest_layout::entry::{EntryFn, GuestCall, Regs, testing};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;
use ir::interp::{Cpu, Memory};
use lifted::code::{Code, step};
use lifted::image::Image;
use runtime::exec::HARNESS_EXIT;

/// Each differential runs in a separate process. Only raw analysis is
/// cached. The original code and scratch RAM belong to the test.
pub(crate) fn original_image() -> &'static Image {
    Image::get_with(|xbe| recomp::discover_original(xbe).unwrap())
        .expect("set H2_XBE to the private base image for this oracle")
}

/// Where the entry's stack starts (the return address), on both sides.
pub const STACK: u32 = 0x0070_0800;
/// Held by every test that installs a wide level
/// (`sim_collision::wide_level::install`): the level is process-wide.
pub static WIDE_LEVEL: std::sync::Mutex<()> = std::sync::Mutex::new(());
const STEPS: u32 = 400_000;

/// A guest callee both sides see as a call: its address, how many stack
/// arguments it takes and how many bytes it pops, and the `eax` it answers.
#[derive(Clone, Copy)]
pub struct Stub {
    pub target: u32,
    pub args: usize,
    pub pop: u32,
    pub eax: u32,
    /// Optional ECX clobber on both sides, for callers that carry it to
    /// another call. Different answers distinguish paths between calls.
    pub ecx_out: Option<u32>,
    /// Check that the port supplied every register the callee reads.
    /// Comparing only the supplied registers misses a dropped argument.
    pub check_live_in: bool,
    /// A word the callee writes (address, value), on both sides.
    pub effect: Option<(u32, u32)>,
    /// The callee reads only `dl`: the typed call's `edx` is compared on
    /// its low byte.
    pub edx_low: bool,
    /// The callee reads only `al`: the typed call's `eax` is compared on
    /// its low byte.
    pub eax_low: bool,
    /// The callee reads only `cl`: the typed call's `ecx` is compared on
    /// its low byte.
    pub ecx_low: bool,
    /// A second word the callee writes (address, value), on both sides.
    pub second: Option<(u32, u32)>,
    /// With alternative destinations, write only the effect selected by
    /// this pointer argument. Reject an unmodelled destination.
    pub output_arg: Option<usize>,
    /// The low lane of the `xmm0` the callee answers.
    pub xmm0: u32,
    /// An integer-only callee may leave a caller's live XMM0 intact.
    pub preserve_xmm0: bool,
    /// What the callee answers on its 1st, 2nd, ... call, on both sides
    /// (the last repeats): a stepping callee, such as a child iterator.
    /// Empty: every call answers `eax` and `effect`.
    pub script: &'static [Answer],
    /// The value the callee leaves in `st(0)`, as the 80-bit register
    /// holds it: pushed on the x87 stack on the lifted side, answered as
    /// `Regs::st0` on the typed one.
    pub st0: Option<[u8; 10]>,
    /// A call with this `esi` is one the typed side does not make: a Rust
    /// store took what the callee does (the objects array's `delete_all`,
    /// `Table::delete_all`). The lifted side still runs it, as a stub, and
    /// its call is left out of the log compared.
    pub ported_esi: Option<u32>,
    /// The x87 registers the callee takes as operands and pops (`_CIfmod`
    /// takes two): popped on the lifted side before `st0` is pushed, and
    /// compared with the typed call's [`GuestCall::x87`].
    pub st_pops: u32,
    /// Blocks the callee reads through a pointer it is passed: both sides'
    /// bytes there at each call are compared (a block the body built in
    /// its frame, such as a position handed to a spawn).
    pub reads: &'static [(Pointee, u32)],
}

/// Where a [`Stub::reads`] pointer is: a stack argument, `edx` or `ebx`.
/// A register the typed call does not set fails the case: the callee
/// would go through whatever the register held.
#[derive(Clone, Copy, Debug)]
pub enum Pointee {
    Arg(usize),
    Edx,
    Ebx,
}

#[test]
fn stub_writes_only_the_selected_output() {
    let first = (STACK - 8, 1);
    let second = (STACK + 4, 2);
    let stub = Stub { effect: Some(first), second: Some(second), ..Stub::new(0, 3, 12, 0) };
    assert_eq!(stub.writes(stub.effect, Some(first.0)).collect::<Vec<_>>(), [first]);
    assert_eq!(stub.writes(stub.effect, Some(second.0)).collect::<Vec<_>>(), [second]);
    assert_eq!(stub.writes(stub.effect, None).collect::<Vec<_>>(), [first, second]);
}

/// One scripted call of a [`Stub`]: its `eax` and the word it writes.
#[derive(Clone, Copy)]
pub struct Answer {
    pub eax: u32,
    pub effect: Option<(u32, u32)>,
}

impl Stub {
    fn writes(&self, effect: Option<(u32, u32)>, dest: Option<u32>) -> impl Iterator<Item = (u32, u32)> {
        let writes = [effect, self.second];
        if let Some(at) = dest {
            assert!(writes.iter().flatten().any(|&(p, _)| p == at), "unexpected output pointer {at:#x}");
        }
        writes.into_iter().flatten().filter(move |&(p, _)| dest.is_none_or(|at| p == at))
    }

    /// What the `n`th call (from 0) of this callee answers.
    fn answer(&self, n: usize) -> (u32, Option<(u32, u32)>) {
        match self.script.len() {
            0 => (self.eax, self.effect),
            len => {
                let a = self.script[n.min(len - 1)];
                (a.eax, a.effect)
            }
        }
    }
}

impl Stub {
    pub const fn new(target: u32, args: usize, pop: u32, eax: u32) -> Self {
        Stub { target, args, pop, eax, ecx_out: None, check_live_in: false, effect: None, edx_low: false, eax_low: false, ecx_low: false, second: None, output_arg: None, xmm0: 0, preserve_xmm0: false, script: &[], st0: None, ported_esi: None, st_pops: 0, reads: &[] }
    }
}

/// [`Stub::args`] for a callee whose argument count the case does not
/// state: the lifted side records eight stack words, and the typed call's
/// arguments are compared with as many of them as it passes.
pub const ANY_ARGS: usize = usize::MAX;

/// One input.
pub struct Case<'a> {
    pub point: u32,
    /// Memory both sides start from, on top of the image's RAM (lifted)
    /// and nothing (typed).
    pub writes: &'a [(u32, Vec<u8>)],
    /// The entry's registers other than `esp`.
    pub regs: Regs,
    /// The entry's stack arguments, `stack[0]` at `[esp+4]`.
    pub stack: &'a [u32],
    pub stubs: &'a [Stub],
    /// Memory compared at the end: `(address, length)`.
    pub watch: &'a [(u32, u32)],
}

#[derive(Debug, PartialEq, Eq)]
struct Call {
    target: u32,
    regs: [u32; 8],
    args: Vec<u32>,
    /// The x87 operands a [`Stub::st_pops`] callee took, in load order.
    x87: Vec<[u8; 10]>,
    /// The x87 status word at the call.
    status: u16,
    /// The bytes behind each [`Stub::reads`] pointer at the call.
    reads: Vec<Vec<u8>>,
}

fn word(ram: &mut ir::interp::FlatMemory, at: u32) -> u32 {
    let mut b = [0; 4];
    ram.read(at, &mut b).unwrap_or_else(|e| panic!("lifted: read {at:#x}: {e:?}"));
    u32::from_le_bytes(b)
}

/// Runs `case` through the lifted original and `entry`, and asserts they
/// agree. False when there is no image to run the original on.
pub fn check(name: &str, case: &Case<'_>, entry: &EntryFn) -> bool {
    check_masked(name, case, entry, u32::MAX)
}

/// [`check`] with `eax` compared under `mask`: a callee whose callers read
/// only `al`, or nothing, leaves leftovers in the rest (a stack address, a
/// table offset) that a typed kernel has no reason to reproduce.
pub fn check_masked(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32) -> bool {
    run(name, case, entry, mask, false, false, None, false).is_some()
}

/// [`check_masked`], and the typed side's memory after it: a sequence
/// of cases starts each from the last one's end. `None` without the
/// image.
pub fn check_state(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32) -> Option<FakeGuest> {
    run(name, case, entry, mask, false, false, None, false)
}

/// [`check_masked`] for an entry that returns nothing on the x87 stack:
/// the lifted original must also leave the x87 stack, its control word and
/// the MXCSR's controls (not its sticky flags) as it found them, every
/// stub popping its operands ([`Stub::st_pops`]), as the typed entry does
/// by construction.
pub fn check_balanced(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32) -> bool {
    run(name, case, entry, mask, true, false, None, false).is_some()
}

/// [`check_balanced`] for an entry whose own x87 or SSE instructions run
/// between its calls: the x87 status word's flags and condition codes
/// (not its stack top) at each callout, with the typed call's
/// [`GuestCall::x87_status`] applied, and at the return, with
/// `Ret::x87_status` applied, must be the lifted CPU's.
pub fn check_x87(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32) -> bool {
    run(name, case, entry, mask, true, true, None, false).is_some()
}

/// What a [`Case`] holds on the typed side alone, and compares besides
/// [`Case::watch`]: memory the lifted RAM cannot hold (a cached alias above
/// `0x80000000`) or that only the typed entry reaches (the stack below its
/// deepest call).
pub struct Typed<'a> {
    /// Maps and writes the typed side's memory after the case's writes.
    pub prepare: &'a dyn Fn(&mut FakeGuest),
    /// Compares the lifted RAM and the typed memory after both ran.
    pub compare: &'a dyn Fn(&ir::interp::FlatMemory, &FakeGuest),
}

/// [`check_balanced`] with [`Typed`]'s memory and comparison.
pub fn check_balanced_typed(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32, typed: &Typed<'_>) -> bool {
    run(name, case, entry, mask, true, false, Some(typed), false).is_some()
}

/// Asserts the stack words in `[from, to)` agree after both sides ran,
/// but for a return address: a word the typed side left as a guest call's
/// ([`testing::RETURN`]) where the lifted side has retail's (the byte five
/// before it a `call rel32`) is a return address on both, which differ by
/// construction. A [`Typed::compare`] for a body whose frame, or a
/// kernel it runs inline, is to match retail's below the entry `ESP`.
pub fn stack_matches(name: &str, ram: &ir::interp::FlatMemory, guest: &FakeGuest, from: u32, to: u32) {
    for at in (from..to).step_by(4) {
        let lifted = ram.read_u32(at).unwrap_or_else(|| panic!("{name}: lifted stack {at:#x}"));
        let b = guest.bytes(at, 4).unwrap_or_else(|e| panic!("{name}: typed stack {at:#x}: {e:?}"));
        let typed = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let call = ram.read_u32(lifted.wrapping_sub(5)).is_some_and(|w| w & 0xff == 0xe8);
        if typed == testing::RETURN && call {
            continue;
        }
        assert_eq!(typed, lifted, "{name}: stack word {at:#x} (E-{:#x})", STACK - at);
    }
}

/// What [`check_image`] gives the typed side of the image's RAM: every
/// byte below this address (the sections, and the low memory the lifted
/// side reads as zeroes). A case's own window lies at or above it.
pub const IMAGE_SPAN: u32 = 0x0060_0000;

/// [`check_masked`] with the typed side over the image's RAM below
/// [`IMAGE_SPAN`] as well, under the case's writes: for a kernel that reads tag data,
/// constants and globals the case does not name one by one (the vehicle,
/// item, weapon and projectile updates).
pub fn check_image(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32) -> bool {
    run(name, case, entry, mask, false, false, None, true).is_some()
}

/// [`check_masked`] with [`Typed`]'s memory and comparison.
pub fn check_typed(name: &str, case: &Case<'_>, entry: &EntryFn, mask: u32, typed: &Typed<'_>) -> bool {
    run(name, case, entry, mask, false, false, Some(typed), false).is_some()
}

fn run(
    name: &str,
    case: &Case<'_>,
    entry: &EntryFn,
    mask: u32,
    balanced: bool,
    x87_flags: bool,
    typed: Option<&Typed<'_>>,
    over_image: bool,
) -> Option<FakeGuest> {
    let image = Image::get()?;

    // The lifted side.
    let mut code = image.original();
    code.prime(case.point);
    let mut ram = image.ram.clone();
    for (at, bytes) in case.writes {
        assert!(ram.load(*at, bytes), "{name}: {at:#x} is outside the image's RAM");
    }
    assert!(ram.load(STACK, &HARNESS_EXIT.to_le_bytes()));
    for (i, a) in case.stack.iter().enumerate() {
        assert!(ram.load(STACK + 4 + 4 * i as u32, &a.to_le_bytes()));
    }
    let r = case.regs;
    let mut cpu = Cpu { eip: case.point, ..Cpu::default() };
    // The game thread's x87 control word (53-bit precision), the one the
    // typed bodies' x87 sequences run under; `Cpu::default` is `fninit`'s
    // 64-bit one.
    cpu.x87.control = 0x027f;
    cpu.gpr = [r.eax, r.ecx, r.edx, r.ebx, STACK, r.ebp, r.esi, r.edi];
    // `xmm3..xmm7` as the typed side gets them (`10b010` takes its scale
    // in `xmm6`).
    cpu.xmm[3..].copy_from_slice(&r.xmm_hi);
    let x87_start = (cpu.x87.control, cpu.x87.status & 0x3800, cpu.x87.tag, cpu.mxcsr & !0x3f);
    let status_start = cpu.x87.status;
    let mut lifted_calls = Vec::new();
    let mut steps = 0;
    while cpu.eip != HARNESS_EXIT {
        steps += 1;
        assert!(steps < STEPS, "{name}: the lifted body ran past {STEPS} steps at {:#x}", cpu.eip);
        if let Some(stub) = case.stubs.iter().find(|s| s.target == cpu.eip) {
            let esp = cpu.gpr[4];
            let count = if stub.args == ANY_ARGS { 8 } else { stub.args as u32 };
            let args = (0..count).map(|i| word(&mut ram, esp + 4 + 4 * i)).collect();
            let n = lifted_calls.iter().filter(|c: &&Call| c.target == stub.target).count();
            let (eax, effect) = stub.answer(n);
            let status = cpu.x87.status;
            // The operands the callee pops, in load order.
            let mut x87 = Vec::new();
            for _ in 0..stub.st_pops {
                let top = (cpu.x87.status >> 11) & 7;
                x87.insert(0, cpu.x87.st[top as usize]);
                cpu.x87.tag |= 3 << (2 * top);
                cpu.x87.status = (cpu.x87.status & !0x3800) | ((top + 1) & 7) << 11;
            }
            let reads = stub
                .reads
                .iter()
                .map(|&(p, len)| {
                    let at = match p {
                        Pointee::Arg(i) => word(&mut ram, esp + 4 + 4 * i as u32),
                        Pointee::Edx => cpu.gpr[2],
                        Pointee::Ebx => cpu.gpr[3],
                    };
                    let mut b = vec![0; len as usize];
                    ram.read(at, &mut b).unwrap_or_else(|e| panic!("{name}: {:#x} reads {at:#x}: {e:?}", stub.target));
                    b
                })
                .collect();
            if stub.ported_esi != Some(cpu.gpr[6]) {
                lifted_calls.push(Call { target: stub.target, regs: cpu.gpr, args, x87, status, reads });
            }
            cpu.eip = word(&mut ram, esp);
            cpu.gpr[4] = esp + 4 + stub.pop;
            cpu.gpr[0] = eax;
            if let Some(ecx) = stub.ecx_out {
                cpu.gpr[1] = ecx;
            }
            if !stub.preserve_xmm0 {
                cpu.xmm[0] = u128::from(stub.xmm0);
            }
            if let Some(v) = stub.st0 {
                // Push: TOP down one, the register valid.
                let top = ((cpu.x87.status >> 11) & 7).wrapping_add(7) & 7;
                cpu.x87.st[top as usize] = v;
                cpu.x87.tag &= !(3 << (2 * top));
                cpu.x87.status = (cpu.x87.status & !0x3800) | top << 11;
            }
            let dest = stub.output_arg.map(|i| word(&mut ram, esp + 4 + 4 * i as u32));
            for (at, v) in stub.writes(effect, dest) {
                assert!(ram.load(at, &v.to_le_bytes()), "{name}: {at:#x} is outside the image's RAM");
            }
            continue;
        }
        step(&mut code, &mut cpu, &mut ram).unwrap_or_else(|e| panic!("{name}: the lifted body: {e}"));
    }
    let lifted_ret = (cpu.gpr[0], cpu.gpr[4] - STACK - 4);
    if balanced {
        let end = (cpu.x87.control, cpu.x87.status & 0x3800, cpu.x87.tag, cpu.mxcsr & !0x3f);
        assert_eq!(end, x87_start, "{name}: the lifted x87 control, stack top, tags and MXCSR at the end");
    }

    // The typed side.
    let mut g = FakeGuest::new();
    if over_image {
        // The image's RAM below [`IMAGE_SPAN`], as the lifted side holds
        // it, under the case's writes.
        let base = image.ram.base;
        let end = (IMAGE_SPAN - base) as usize;
        g.put(base, &image.ram.bytes[..end.min(image.ram.bytes.len())]);
    }
    // The stack: a typed callout reserves its scratch block (the vehicle's
    // frame is 0x1984 bytes) below the entry's `ESP`, and its arguments lie
    // beneath that.
    g.map(STACK - 0x3000, 0x3800);
    // A watched range no write touches is still memory both sides own.
    for &(at, len) in case.watch {
        g.map(at, len);
    }
    for (at, bytes) in case.writes {
        g.put(*at, bytes);
    }
    // The entry's caller pushed this word on both sides. A full frame
    // comparison can span it, as it does for the saved registers of bdb60.
    g.put_u32(STACK, HARNESS_EXIT);
    for (i, a) in case.stack.iter().enumerate() {
        g.put_u32(STACK + 4 + 4 * i as u32, *a);
    }
    if let Some(t) = typed {
        (t.prepare)(&mut g);
    }
    let regs = Regs { esp: STACK, ..case.regs };
    let mut seen: Vec<u32> = Vec::new();
    let mut typed_reads: Vec<Vec<Vec<u8>>> = Vec::new();
    let run = testing::run(entry, g, regs, |c: &GuestCall, mem| {
        let stub = case
            .stubs
            .iter()
            .find(|s| s.target == c.target)
            .unwrap_or_else(|| panic!("{name}: the typed entry called {:#x}, which is no stub", c.target));
        let n = seen.iter().filter(|&&t| t == c.target).count();
        seen.push(c.target);
        typed_reads.push(
            stub.reads
                .iter()
                .map(|&(p, len)| {
                    let at = match p {
                        Pointee::Arg(i) => c.args[i],
                        Pointee::Edx => c.edx.unwrap_or_else(|| panic!("{name}: {:#x} reads through an edx the call does not set", c.target)),
                        Pointee::Ebx => c.ebx.unwrap_or_else(|| panic!("{name}: {:#x} reads through an ebx the call does not set", c.target)),
                    };
                    mem.bytes(at, len as usize).unwrap_or_else(|e| panic!("{name}: {:#x} reads {at:#x}: {e:?}", c.target))
                })
                .collect(),
        );
        let (eax, effect) = stub.answer(n);
        for (at, v) in stub.writes(effect, stub.output_arg.map(|i| c.args[i])) {
            mem.write(at, &v.to_le_bytes()).unwrap_or_else(|e| panic!("{name}: effect at {at:#x}: {e:?}"));
        }
        // A stub leaves `xmm3..xmm7` as the caller passed them.
        let xmm_hi = std::array::from_fn(|i| c.xmm_hi[i].unwrap_or(0));
        // By default the lifted stub only writes EAX among the general registers.
        // Pass through explicit ECX, EDX and ESI for callers that read them
        // back, e.g. e0ef0's state gate followed by the two animation
        // queries, and the item's transform `142570` (its out in `edx`).
        if stub.check_live_in {
            use guest_layout::entry::live_in;
            let missing = live_in::missing(c.target, live_in::set_by(c)).own;
            assert_eq!(missing, 0, "{name}: {:#x} missing {}", c.target, live_in::names(missing));
        }
        let xmm0 = if stub.preserve_xmm0 { c.xmm0.unwrap_or_default() } else { u128::from(stub.xmm0) };
        Regs { eax, ecx: stub.ecx_out.or(c.ecx).unwrap_or_default(), edx: c.edx.unwrap_or_default(),
            esi: c.esi.unwrap_or_default(), xmm0, st0: stub.st0, xmm_hi, ..Default::default() }
    });
    let ret = run.result.clone().unwrap_or_else(|e| panic!("{name}: the typed entry: {e}"));
    assert_eq!(
        (ret.eax & mask, u32::from(ret.pop)),
        (lifted_ret.0 & mask, lifted_ret.1),
        "{name}: eax and the bytes popped"
    );

    if let Some(x) = ret.xmm0 {
        assert_eq!(x, cpu.xmm[0] as u32, "{name}: xmm0 (the low lane)");
    }

    assert_eq!(run.calls.len(), lifted_calls.len(), "{name}: the callouts' count: {:?}", run.calls);
    // The typed side's x87 status word: the lifted start, each call's and
    // the return's effect applied in turn (a stub changes no flags).
    let mut status = status_start;
    for (i, (t, l)) in run.calls.iter().zip(&lifted_calls).enumerate() {
        let at = format!("{name}: callout {i} ({:#x})", t.target);
        assert_eq!(t.target, l.target, "{at}: target");
        // gpr is eax, ecx, edx, ebx, esp, ebp, esi, edi.
        for (what, set, lifted) in [
            ("eax", t.eax, l.regs[0]),
            ("ecx", t.ecx, l.regs[1]),
            ("edx", t.edx, l.regs[2]),
            ("ebx", t.ebx, l.regs[3]),
            ("esi", t.esi, l.regs[6]),
            ("edi", t.edi, l.regs[7]),
        ] {
            if let Some(v) = set {
                let low = (what == "edx" && case.stubs.iter().any(|s| s.target == t.target && s.edx_low))
                    || (what == "eax" && case.stubs.iter().any(|s| s.target == t.target && s.eax_low))
                    || (what == "ecx" && case.stubs.iter().any(|s| s.target == t.target && s.ecx_low));
                let (v, lifted) = if low { (v & 0xff, lifted & 0xff) } else { (v, lifted) };
                assert_eq!(v, lifted, "{at}: {what}");
            }
        }
        let any = case.stubs.iter().any(|s| s.target == t.target && s.args == ANY_ARGS);
        let lifted_args = if any { &l.args[..t.args.len().min(l.args.len())] } else { &l.args[..] };
        assert_eq!(t.args, lifted_args, "{at}: stack arguments");
        if case.stubs.iter().any(|s| s.target == t.target && s.st_pops > 0) {
            assert_eq!(t.x87, l.x87, "{at}: x87 operands");
        }
        assert_eq!(typed_reads[i], l.reads, "{at}: the blocks the callee reads");
        if let Some((and, or)) = t.x87_status {
            status = (status & and) | or;
        }
        if x87_flags {
            assert_eq!(status & !0x3800, l.status & !0x3800, "{at}: x87 status word {status:#06x} (lifted {:#06x})", l.status);
        }
    }
    if let Some((and, or)) = ret.x87_status {
        status = (status & and) | or;
    }
    if x87_flags {
        assert_eq!(status & !0x3800, cpu.x87.status & !0x3800, "{name}: x87 status word at the return {status:#06x} (lifted {:#06x})", cpu.x87.status);
    }
    for &(at, len) in case.watch {
        let mut a = vec![0; len as usize];
        ram.read(at, &mut a).unwrap();
        let b = run.guest.bytes(at, len as usize).unwrap_or_else(|e| panic!("{name}: typed read {at:#x}: {e:?}"));
        assert_eq!(a, b, "{name}: memory {at:#x}+{len:#x}");
    }
    if let Some(t) = typed {
        (t.compare)(&ram, &run.guest);
    }
    Some(run.guest)
}

/// Memory writes a [`Case`] starts from.
pub type Writes = Vec<(u32, Vec<u8>)>;

/// A word write.
pub fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// A float write.
pub fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

/// A xorshift generator, so a failing case names its seed.
pub struct Rng(pub u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.wrapping_mul(2_654_435_761) | 1)
    }

    pub fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// A float that reaches the branches: often zero, either sign, from
    /// small to a few units.
    pub fn float(&mut self) -> f32 {
        let r = self.next();
        match r % 8 {
            0 => 0.0,
            1 => -0.0,
            2 => (r >> 8) as f32 / 4_194_304.0 - 2.0,
            _ => ((r >> 8) % 4097) as f32 / 1024.0 - 2.0,
        }
    }

    /// A word from `choices`.
    pub fn pick(&mut self, choices: &[u32]) -> u32 {
        choices[self.next() as usize % choices.len()]
    }
}

/// `bytes` of random floats from `at`.
pub fn fill(w: &mut Writes, at: u32, bytes: u32, rng: &mut Rng) {
    for i in 0..bytes / 4 {
        putf(w, at + 4 * i, rng.float());
    }
}
