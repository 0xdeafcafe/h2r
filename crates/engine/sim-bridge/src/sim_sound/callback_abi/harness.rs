//! Each port against the lifted retail body. Every retained callee is stubbed
//! the same way on both sides, so what each call is given, their order, the
//! final CPU and the memory must all agree, also where an access or a
//! compare faults.

use super::{Port, cpu::x87_pending, cpu::x87_unmodelled, fnv1a};
use ir::interp::{Exit, FlatMemory, MemFault, Memory};
use ir::{Fault, StopReason};
use lifted::image::Image;
use lifted::{Original, StepError};
use runtime::cpu::X87Abi;
use runtime::guest::{Access, Permissions};
use runtime::{CpuAbi, Guest, TransferAbi};
use std::collections::BTreeSet;

pub(in crate::sim_sound) const PAGE: u32 = 0x1000;
pub(in crate::sim_sound) const SP: u32 = 0x61_0800;
pub(in crate::sim_sound) const STOP: u32 = 0xff00_aa00;
pub(in crate::sim_sound) const END: u32 = 0x6d_0000;
/// The stack's page; the one below it is the stack's wall.
pub(in crate::sim_sound) const STACK: u32 = 0x61_0000;

/// What a family of ports differs by.
pub(in crate::sim_sound) struct World {
    /// Every mapped page.
    pub(in crate::sim_sound) pages: fn() -> Vec<u32>,
    /// The pages of the globals, which the fault sweep walls one by one.
    pub(in crate::sim_sound) globals: &'static [u32],
    /// The page structures are slid against.
    pub(in crate::sim_sound) wall: u32,
    /// The bytes each callee pops above its return address.
    pub(in crate::sim_sound) cleanup: fn(u32) -> u32,
    /// The callee that returns a float in XMM0.
    pub(in crate::sim_sound) float_callee: u32,
    /// The callees reached through guest pointers.
    pub(in crate::sim_sound) indirect: &'static [u32],
}

/// Xorshift.
pub(in crate::sim_sound) struct Dice(pub(in crate::sim_sound) u32);

impl Dice {
    pub(in crate::sim_sound) fn roll(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    pub(in crate::sim_sound) fn pick<const N: usize>(&mut self, from: [u32; N]) -> u32 {
        from[self.roll() as usize % N]
    }

    /// The bits of a zero, a negative zero, `third`, -2 or a NaN.
    pub(in crate::sim_sound) fn float(&mut self, third: f32) -> u32 {
        self.pick([0.0, -0.0, third, -2.0, f32::NAN].map(f32::to_bits))
    }
}

/// Row `i`'s datum.
pub(in crate::sim_sound) fn handle(i: u32) -> u32 {
    (0x1111 + i) << 16 | i
}

#[derive(Clone, Default)]
pub(in crate::sim_sound) struct Case {
    pub(in crate::sim_sound) df: bool,
    pub(in crate::sim_sound) mxcsr: u32,
    pub(in crate::sim_sound) eax: u32,
    pub(in crate::sim_sound) ecx: u32,
    pub(in crate::sim_sound) edx: u32,
    pub(in crate::sim_sound) ebx: u32,
    pub(in crate::sim_sound) esi: u32,
    pub(in crate::sim_sound) edi: u32,
    pub(in crate::sim_sound) args: Vec<u32>,
    pub(in crate::sim_sound) pokes: Vec<(u32, u32)>,
    /// What each retained call returns, in order.
    pub(in crate::sim_sound) returns: Vec<u32>,
    /// What a callee leaves behind: target, bytes below SP, value.
    pub(in crate::sim_sound) writes: Vec<(u32, u32, u32)>,
}

/// A guest structure to slide across the wall: its extent, the step between
/// the offsets tried and the pokes that make every user point at it.
pub(in crate::sim_sound) struct Subject {
    pub(in crate::sim_sound) base: u32,
    pub(in crate::sim_sound) len: u32,
    pub(in crate::sim_sound) step: usize,
    pub(in crate::sim_sound) pokes: Vec<(u32, u32)>,
}

/// `case` with `subject` moved to start at `to`.
fn slide(case: &Case, subject: &Subject, to: u32) -> Case {
    let range = subject.base..subject.base + subject.len;
    let moved = |at: u32| {
        if range.contains(&at) {
            to + (at - subject.base)
        } else {
            at
        }
    };
    let mut slid = case.clone();
    for register in [
        &mut slid.eax,
        &mut slid.ecx,
        &mut slid.edx,
        &mut slid.ebx,
        &mut slid.esi,
        &mut slid.edi,
    ] {
        *register = moved(*register);
    }
    slid.args = slid.args.iter().map(|&value| moved(value)).collect();
    slid.pokes = slid
        .pokes
        .iter()
        .chain(&subject.pokes)
        .map(|&(at, value)| (moved(at), moved(value)))
        .collect();
    slid.writes = slid
        .writes
        .iter()
        .map(|&(t, below, value)| (t, below, moved(value)))
        .collect();
    slid
}

/// What a callee sees.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    target: u32,
    registers: [u32; 8],
    eflags: u32,
    defined: u32,
    xmm: [[u8; 16]; 8],
    stack: [u32; 9],
}

fn registers(c: &CpuAbi) -> [u32; 8] {
    [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi]
}

/// Stand in for `target` on either side: note what it was given, pop as it
/// does, and hand back `value`.
fn stub(world: &World, cpu: &mut CpuAbi, target: u32, value: u32, read: impl Fn(u32) -> u32) -> Seen {
    let seen = Seen {
        target,
        registers: registers(cpu),
        eflags: cpu.eflags,
        defined: cpu.eflags_defined,
        xmm: cpu.xmm,
        stack: std::array::from_fn(|i| read(cpu.esp + 4 * i as u32)),
    };
    cpu.eip = read(cpu.esp);
    cpu.esp += 4 + (world.cleanup)(target);
    cpu.eax = value;
    // The callee that returns a float.
    if target == world.float_callee {
        cpu.xmm[0] = u128::from(value).to_le_bytes();
    }
    cpu.eflags = (cpu.eflags & !0x8d5) | 0x44;
    cpu.eflags_defined |= 0x8d5;
    seen
}

/// A page that refuses every access, or only writes.
#[derive(Clone, Copy, Debug)]
pub(in crate::sim_sound) struct Wall {
    pub(in crate::sim_sound) page: u32,
    pub(in crate::sim_sound) perms: Permissions,
}

/// The oracle's memory, mapped and walled as the guest's is.
struct Walled<'a> {
    ram: &'a mut FlatMemory,
    /// Which pages are mapped, by page number.
    mapped: &'a [bool],
    wall: Option<Wall>,
}

impl Walled<'_> {
    fn check(&self, addr: u32, len: usize, write: bool) -> Result<(), MemFault> {
        let end = u64::from(addr) + len as u64;
        let mut at = u64::from(addr & !(PAGE - 1));
        while at < end {
            let page = at as u32;
            let walled = self
                .wall
                .is_some_and(|wall| wall.page == page && (write || wall.perms == Permissions::NONE));
            if self.mapped.get((page / PAGE) as usize) != Some(&true) || walled {
                return Err(MemFault { addr, write });
            }
            at += u64::from(PAGE);
        }
        Ok(())
    }
}

impl Memory for Walled<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.check(addr, buf.len(), false)?;
        self.ram.read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        self.check(addr, data.len(), true)?;
        self.ram.write(addr, data)
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sim_sound) enum End {
    Returned,
    /// A fault at this address, writing or not.
    Memory(u32, bool),
    /// An unmasked SIMD exception.
    Simd,
    /// A waiting x87 instruction with an exception pending.
    X87Pending,
    /// An unmasked x87 exception the lift does not model.
    Unmodelled,
}

pub(in crate::sim_sound) struct Harness {
    pub(in crate::sim_sound) image: &'static Image,
    code: Original,
    ram: FlatMemory,
    mem: Guest,
    mapped: Vec<bool>,
    /// Every mapped page and the bytes each run starts it from.
    template: Vec<(u32, Box<[u8]>)>,
    world: World,
    /// The x87 state every run starts from.
    pub(in crate::sim_sound) x87: X87Abi,
}

impl Harness {
    pub(in crate::sim_sound) fn new(world: World) -> Self {
        let image = crate::lifted_diff::original_image();
        let pages: BTreeSet<u32> = (world.pages)().into_iter().collect();
        assert_eq!(image.ram.base, 0);
        let mut ram = FlatMemory {
            base: 0,
            bytes: image.ram.bytes[..END as usize].to_vec(),
        };
        // The constants keep the image's bytes; all else starts zero.
        for &page in pages.iter().filter(|&&page| page >= 0x4e_0000) {
            assert!(ram.load(page, &[0; PAGE as usize]));
        }
        let template = pages
            .iter()
            .map(|&page| (page, ram.bytes[page as usize..(page + PAGE) as usize].into()))
            .collect();
        let mut mem = Guest::new();
        for &page in &pages {
            mem.map_zeroed(page, PAGE, Permissions::RW).unwrap();
        }
        let mut mapped = vec![false; (END / PAGE) as usize];
        for &page in &pages {
            mapped[(page / PAGE) as usize] = true;
        }
        Self {
            image,
            code: image.original(),
            ram,
            mem,
            mapped,
            template,
            world,
            x87: X87Abi::default(),
        }
    }

    /// Run both sides of `case` and compare them. Gives how they ended, the
    /// retail instruction that faulted and the resume sites reached.
    pub(in crate::sim_sound) fn compare(
        &mut self,
        port: &Port,
        case: &Case,
        status: u32,
        sp: u32,
        wall: Option<Wall>,
        tag: &str,
    ) -> (End, Option<u32>, Vec<u32>) {
        let entry = port.entry;
        let Self {
            image,
            code,
            ram,
            mem,
            mapped,
            template,
            world,
            x87,
        } = self;
        for (page, bytes) in template.iter() {
            assert!(ram.load(*page, bytes));
            mem.write_bytes(*page, bytes, 1).unwrap();
        }
        let args = case.args.iter().enumerate().map(|(i, &v)| (sp + 4 + 4 * i as u32, v));
        for (at, value) in case.pokes.iter().copied().chain([(sp, STOP)]).chain(args) {
            mem.set_u32(at, value).unwrap();
            assert!(ram.load(at, &value.to_le_bytes()));
        }
        if let Some(wall) = wall {
            mem.protect(wall.page, wall.perms).unwrap();
        }
        let mut cpu = CpuAbi {
            eip: entry,
            esp: sp,
            eax: case.eax,
            ecx: case.ecx,
            edx: case.edx,
            ebx: case.ebx,
            ebp: 0x2000,
            esi: case.esi,
            edi: case.edi,
            xmm: [[0x55; 16]; 8],
            mxcsr: case.mxcsr,
            x87: *x87,
            eflags: status | if case.df { 0x400 } else { 0 },
            ..CpuAbi::default()
        };
        let value = |call: usize| case.returns.get(call).copied().unwrap_or(0);
        let writes = |target: u32| case.writes.iter().filter(move |w| w.0 == target);

        let mut walled = Walled { ram, mapped, wall };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut expected_calls = Vec::new();
        let (expected, expected_end, faulting) = loop {
            let ran = lifted::code::run_until(code, &mut oracle, &mut walled, 100_000, |c| {
                c.eip == STOP || port.calls.contains(&c.eip) || world.indirect.contains(&c.eip)
            });
            let mut state = lifted::cpu::from_interp(&oracle);
            match ran {
                Ok(_) => {}
                Err(StepError::Exit(Exit::Memory { pc, fault })) => {
                    break (state, End::Memory(fault.addr, fault.write), Some(pc));
                }
                Err(StepError::Exit(Exit::Fault {
                    pc,
                    fault: Fault::SimdException,
                    ..
                })) => break (state, End::Simd, Some(pc)),
                Err(StepError::Exit(Exit::Fault {
                    pc,
                    fault: Fault::FpError,
                    ..
                })) => break (state, End::X87Pending, Some(pc)),
                Err(StepError::Exit(Exit::Stop {
                    pc,
                    reason: StopReason::Unmodelled,
                })) => break (state, End::Unmodelled, Some(pc)),
                Err(other) => panic!("{tag}: oracle {other:?}"),
            }
            if state.eip == STOP {
                break (state, End::Returned, None);
            }
            let target = state.eip;
            let seen = stub(world, &mut state, target, value(expected_calls.len()), |at| {
                let i = at as usize;
                u32::from_le_bytes(walled.ram.bytes[i..i + 4].try_into().unwrap())
            });
            for &(_, below, left) in writes(target) {
                assert!(walled.ram.load(sp - below, &left.to_le_bytes()));
            }
            expected_calls.push(seen);
            assert!(expected_calls.len() < 64, "{tag}: runaway");
            oracle = lifted::cpu::to_interp(&state);
        };

        let mut calls = Vec::new();
        let mut reached = Vec::new();
        let mut ran = (port.body)(&mut cpu, mem, entry);
        let end = loop {
            let transfer = match ran {
                Ok(transfer) => transfer,
                Err(fault) => break End::Memory(fault.addr, fault.access == Access::Write),
            };
            if transfer == TransferAbi::fault(0) {
                break End::Simd;
            }
            if transfer == x87_pending() {
                break End::X87Pending;
            }
            if transfer == x87_unmodelled() {
                break End::Unmodelled;
            }
            if transfer == TransferAbi::ret(STOP) {
                break End::Returned;
            }
            let callees = || port.calls.iter().chain(world.indirect).copied();
            let (target, resume) = callees()
                .flat_map(|t| port.resumes.iter().map(move |&r| (t, r)))
                .find(|&(t, r)| transfer == TransferAbi::call(t, r))
                .unwrap_or_else(|| panic!("{tag}: unexpected transfer {transfer:?}"));
            // The continuation is the one after retail's own call to it.
            if !world.indirect.contains(&target) {
                let call = image.xbe.bytes_at(resume - 5, 5).unwrap();
                assert_eq!(call[0], 0xe8, "{tag}: {resume:#x}");
                let callee = resume.wrapping_add(u32::from_le_bytes(call[1..].try_into().unwrap()));
                assert_eq!(callee, target, "{tag}: {resume:#x}");
            }
            let seen = stub(world, &mut cpu, target, value(calls.len()), |at| mem.u32(at).unwrap());
            assert_eq!(cpu.eip, resume, "{tag}");
            for &(_, below, left) in writes(target) {
                mem.set_u32(sp - below, left).unwrap();
            }
            calls.push(seen);
            assert_eq!(calls.last(), expected_calls.get(calls.len() - 1), "{tag}");
            reached.push(resume);
            ran = (port.body)(&mut cpu, mem, resume);
        };

        let at = faulting.map_or_else(String::new, |pc| format!(" at retail {pc:#x}"));
        let tag = format!("{tag}{at}");
        assert_eq!(end, expected_end, "{tag}: end");
        if matches!(end, End::Simd | End::X87Pending | End::Unmodelled) {
            assert_eq!(Some(cpu.eip), faulting, "{tag}: pc");
        }
        assert_eq!(calls, expected_calls, "{tag}");
        assert_eq!(registers(&cpu), registers(&expected), "{tag}");
        assert_eq!(cpu.xmm, expected.xmm, "{tag}");
        assert_eq!(cpu.x87, expected.x87, "{tag}");
        assert_eq!(cpu.mxcsr, expected.mxcsr, "{tag}");
        assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
        assert_eq!(cpu.eflags, expected.eflags, "{tag}");
        if let Some(wall) = wall {
            mem.protect(wall.page, Permissions::RW).unwrap();
        }
        let mut bytes = [0; PAGE as usize];
        for &(page, _) in template.iter() {
            mem.read_bytes(page, &mut bytes, 1).unwrap();
            let retail = &walled.ram.bytes[page as usize..(page + PAGE) as usize];
            assert!(bytes[..] == *retail, "{tag}: memory differs in page {page:#x}");
        }
        (end, faulting, reached)
    }

    /// Every port's bytes, and its CPU, memory and calls over `cases` seeded
    /// worlds, which between them reach each of its resume sites.
    pub(in crate::sim_sound) fn matches(&mut self, port: &Port, cases: u32, case: impl Fn(u32, &mut Dice) -> Case) {
        let entry = port.entry;
        let bytes = self.image.xbe.bytes_at(entry, port.len).unwrap();
        assert_eq!(fnv1a(bytes), port.hash, "{entry:#x}");
        assert!(port.resumes.is_sorted_by(|a, b| a < b), "{entry:#x}: resume order");
        let mut dice = Dice(entry);
        let mut reached = BTreeSet::new();
        for index in 0..cases {
            let case = case(entry, &mut dice);
            // From clear and from set status flags.
            for status in [0x2, 0x8d7] {
                let tag = format!("{entry:#x} case {index} flags {status:#x}");
                let (end, _, sites) = self.compare(port, &case, status, SP, None, &tag);
                assert_eq!(end, End::Returned, "{tag}");
                reached.extend(sites);
            }
        }
        let every: BTreeSet<u32> = port.resumes.iter().copied().collect();
        println!("{entry:#x}: {} of {} resume sites reached", reached.len(), every.len());
        assert_eq!(reached, every, "{entry:#x}: resume sites no case reached");
    }

    /// Compare `case` with each global's page, each structure from every offset
    /// tried and the stack from every depth walled, against reads and writes
    /// and then writes only. `seen` gets how each run ended and where.
    pub(in crate::sim_sound) fn sweep(
        &mut self,
        port: &Port,
        case: &Case,
        status: u32,
        label: &str,
        subjects: &[Subject],
        mut seen: impl FnMut(End, Option<u32>),
    ) {
        let (globals, wall_page) = (self.world.globals, self.world.wall);
        let mut check = |case: &Case, sp: u32, wall: Wall, what: &str| {
            let tag = format!("{label} {what} {wall:?}");
            let (end, pc, _) = self.compare(port, case, status, sp, Some(wall), &tag);
            seen(end, pc);
        };
        for perms in [Permissions::NONE, Permissions::READ] {
            for &page in globals {
                check(case, SP, Wall { page, perms }, "global");
            }
            for subject in subjects {
                for k in (0..=subject.len).step_by(subject.step) {
                    let what = format!("{:#x} slid {k:#x}", subject.base);
                    let wall = Wall { page: wall_page, perms };
                    check(&slide(case, subject, wall_page - k), SP, wall, &what);
                }
            }
            for depth in (0..=0x140).step_by(4) {
                let what = format!("stack {depth:#x}");
                let wall = Wall {
                    page: STACK - PAGE,
                    perms,
                };
                check(case, STACK + depth, wall, &what);
            }
        }
    }
}
