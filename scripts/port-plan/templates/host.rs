use std::collections::HashMap;
use std::sync::OnceLock;

use guest_callback::site::{DIVIDE_ERROR, Family, GENERAL_PROTECTION, Run, Site, X87_UNMODELLED, site};
use oxidised::{Memory, WordHost};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

enum Failure {
    Memory(GuestFault),
    Exit(TransferAbi),
}
impl From<oxidised::FrameError> for Failure {
    fn from(_: oxidised::FrameError) -> Self {
        Self::Exit(GENERAL_PROTECTION)
    }
}
impl From<oxidised::TargetError> for Failure {
    fn from(_: oxidised::TargetError) -> Self {
        Self::Exit(GENERAL_PROTECTION)
    }
}
impl From<oxidised::DivideError> for Failure {
    fn from(_: oxidised::DivideError) -> Self {
        Self::Exit(DIVIDE_ERROR)
    }
}

struct Bridge<'a> {
    ram: &'a mut Guest,
    cpu: &'a mut CpuAbi,
    targets: &'static [(u32, u32)],
}

const UNSUPPORTED: Failure = Failure::Exit(X87_UNMODELLED);

impl Memory for Bridge<'_> {
    type Error = Failure;
    fn read(&mut self, at: u32, width: u8) -> Result<u32, Failure> {
        if !matches!(width, 1 | 2 | 4) {
            return Err(UNSUPPORTED);
        }
        let mut bytes = [0; 4];
        self.ram
            .read_bytes(at, &mut bytes[..width as usize], 1)
            .map_err(Failure::Memory)?;
        Ok(u32::from_le_bytes(bytes))
    }
    fn write(&mut self, at: u32, width: u8, value: u32) -> Result<(), Failure> {
        if !matches!(width, 1 | 2 | 4) {
            return Err(UNSUPPORTED);
        }
        self.ram
            .write_bytes(at, &value.to_le_bytes()[..width as usize], 1)
            .map_err(Failure::Memory)
    }
}

impl oxidised::WideMemory for Bridge<'_> {
    fn read_words<const N: usize>(&mut self, at: u32, alignment: u8) -> Result<[u32; N], Failure> {
        if !matches!(N, 2 | 4) || !matches!(alignment, 1 | 16) {
            return Err(UNSUPPORTED);
        }
        let mut buf = [0; 16];
        self.ram
            .read_bytes(at, &mut buf[..4 * N], alignment.into())
            .map_err(Failure::Memory)?;
        Ok(std::array::from_fn(|i| {
            u32::from_le_bytes(buf[4 * i..4 * i + 4].try_into().unwrap())
        }))
    }
    fn write_words<const N: usize>(
        &mut self,
        at: u32,
        alignment: u8,
        words: [u32; N],
    ) -> Result<(), Failure> {
        if !matches!(N, 2 | 4) || !matches!(alignment, 1 | 16) {
            return Err(UNSUPPORTED);
        }
        let mut buf = [0; 16];
        for (dst, word) in buf.chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        self.ram
            .write_bytes(at, &buf[..4 * N], alignment.into())
            .map_err(Failure::Memory)
    }
}

impl oxidised::Host for Bridge<'_> {
    fn dispatch(
        &mut self,
        _: oxidised::Transfer,
        target: u32,
        args: &[u32],
    ) -> Result<u32, Failure> {
        Ok(self.dispatch_words::<7>(target, args)?[0])
    }
}

type Routes = HashMap<u32, Option<Run>>;

fn index_sites(sites: impl Iterator<Item = &'static Site>) -> Routes {
    let mut routes = Routes::new();
    for s in sites {
        // An ambiguous entry must never silently select a different owner.
        routes
            .entry(s.entry)
            .and_modify(|route| *route = None)
            .or_insert(s.resumes.is_empty().then_some(s.run));
    }
    routes
}

fn routes() -> &'static Routes {
    static ROUTES: OnceLock<Routes> = OnceLock::new();
    ROUTES.get_or_init(|| {
        index_sites(
            screen_bridge::FAMILIES
                .iter()
                .chain(physics_bridge::FAMILIES)
                .chain([&sim_bridge::boundary::FAMILY, &FAMILY])
                .flat_map(|family| family.sites),
        )
    })
}

// Keep the existing memory borrow. Each generated callee enters run with
// its own target list, leaving the caller's permissions intact.
impl WordHost for Bridge<'_> {
    fn dispatch_words<const N: usize>(
        &mut self,
        target: u32,
        args: &[u32],
    ) -> Result<[u32; N], Failure> {
        self.dispatch_frame(target, args, routes())
    }
}

impl Bridge<'_> {
    fn dispatch_frame<const N: usize>(
        &mut self,
        target: u32,
        args: &[u32],
        routes: &Routes,
    ) -> Result<[u32; N], Failure> {
        let &[
            eax,
            ecx,
            edx,
            ebx,
            esp,
            ebp,
            esi,
            edi,
            ret,
            pop,
            ref tail @ ..,
        ] = args
        else {
            return Err(UNSUPPORTED);
        };
        let mask = tail.first().copied().unwrap_or(0);
        // A wide frame names the return slot and supplies the low word
        // first in each XMM register. Without a verified callee read set,
        // every lane must be present. Reject x87 and tail transfers here.
        let lanes = match (N, tail) {
            (7, [] | [_] | [_, _]) => None,
            (39, [_, _, 0x10000, slot, u32::MAX, words @ ..])
                if *slot == esp && words.len() == 32 => Some(words),
            _ => return Err(UNSUPPORTED),
        };
        if mask & !(1 << 5) != 0
            || pop > u16::MAX as u32
            // Only the generator's hook-free edges authorize a direct call.
            || !self.targets.contains(&(target, pop))
        {
            return Err(UNSUPPORTED);
        }
        let callee = routes.get(&target).copied().flatten().ok_or(UNSUPPORTED)?;
        let before = *self.cpu;
        let c = &mut *self.cpu;
        *c = CpuAbi {
            eax,
            ecx,
            edx,
            ebx,
            esp,
            ebp,
            esi,
            edi,
            eip: target,
            ..before
        };
        // The export stages the return word before dispatch. Reject a
        // mismatch before guest writes, but keep the frame on a read fault.
        if self.ram.u32(esp).map_err(Failure::Memory)? != ret {
            *c = before;
            return Err(UNSUPPORTED);
        }
        if let Some(words) = lanes {
            for (bytes, word) in c.xmm.as_flattened_mut().chunks_exact_mut(4).zip(words) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
        }
        // Keep the innermost CPU on failure. Site::invoke publishes the
        // original exception once the outer memory guard has dropped.
        let transfer = callee(target, c, self.ram).map_err(Failure::Memory)?;
        if matches!(transfer.kind, runtime::abi::FAULT | runtime::abi::STOP) {
            return Err(Failure::Exit(transfer));
        }
        if transfer != TransferAbi::ret(ret)
            || c.esp != esp.wrapping_add(4 + pop)
            || c.eflags & 0x400 != 0
            || c.x87.control != before.x87.control
            || c.x87.tag != before.x87.tag
            || (c.x87.status ^ before.x87.status) & 0x3800 != 0
            || (c.mxcsr ^ before.mxcsr) & !0x3f != 0
            || (mask != 0 && c.ebp != ebp)
        {
            return Err(UNSUPPORTED);
        }
        c.esp = before.esp;
        c.eip = before.eip;
        let result = [c.eax, c.ecx, c.edx, c.ebx, c.ebp, c.esi, c.edi];
        let mut answer = [0; N];
        answer[..7].copy_from_slice(&result);
        for (word, bytes) in answer[7..].iter_mut().zip(c.xmm.as_flattened().chunks_exact(4)) {
            *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        Ok(answer)
    }
}

// Preserve the raw bits, including signed zeros and NaN payloads.
#[allow(dead_code)]
fn input_lane(cpu: &CpuAbi, lane: usize) -> u32 {
    let start = (lane % 4) * 4;
    let bytes = &cpu.xmm[lane / 4][start..start + 4];
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[allow(dead_code)]
fn output_lane(cpu: &mut CpuAbi, lane: usize, bits: u32) {
    let start = (lane % 4) * 4;
    cpu.xmm[lane / 4][start..start + 4].copy_from_slice(&bits.to_le_bytes());
}

#[allow(dead_code)]
fn restore_input_lanes(cpu: &mut CpuAbi, input: &CpuAbi, mut mask: u32) {
    while mask != 0 {
        let lane = mask.trailing_zeros() as usize;
        output_lane(cpu, lane, input_lane(input, lane));
        mask &= mask - 1;
    }
}

fn run(pc: u32, cpu: &mut CpuAbi, ram: &mut Guest) -> Result<TransferAbi, GuestFault> {
    if cpu.eflags & 0x400 != 0 {
        return Ok(X87_UNMODELLED);
    }
    let mut host = Bridge {
        ram,
        cpu,
        targets: &[],
    };
    match converted(pc, &mut host) {
        Ok(pop) => host.ram.ret(host.cpu, pop),
        Err(Failure::Memory(fault)) => Err(fault),
        Err(Failure::Exit(exit)) => Ok(exit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxidised::WideMemory;
    use runtime::guest::Permissions;

    const FRAME: [u32; 12] = [1, 2, 3, 4, 0x10000, 5, 6, 7, 0x1234, 8, 1 << 5, 0x122f];

    #[test]
    fn entry_lane_words_preserve_bits_and_neighbours() {
        let mut cpu = CpuAbi::xbox_thread();
        for lane in 0..32 {
            output_lane(&mut cpu, lane, 0xffc0_0000 | lane as u32);
        }
        assert_eq!(&cpu.xmm[7][12..], &[31, 0, 192, 255]);
        for lane in 0..32 {
            assert_eq!(input_lane(&cpu, lane), 0xffc0_0000 | lane as u32);
        }
    }

    #[test]
    fn generated_sites_have_unique_routes() {
        let index = routes();
        for s in FAMILY.sites {
            assert!(matches!(index.get(&s.entry), Some(Some(_))), "{:#x}", s.entry);
        }
    }

    fn fixture(cpu: &mut CpuAbi, ram: &mut Guest) -> Routes {
        static SITES: &[Site] = &[
            site(1, 1, 0, |_, c, m| {
                c.eax = c.ecx;
                m.ret(c, 8)
            }, &[]),
            site(2, 1, 0, |_, c, _| {
                c.eip += 1;
                c.esp -= 4;
                Ok(DIVIDE_ERROR)
            }, &[]),
            site(3, 1, 0, |_, c, m| {
                c.eip += 2;
                c.esp -= 4;
                m.ret(c, 8)
            }, &[]),
            site(4, 1, 0, run, &[5]),
            site(6, 1, 0, run, &[]),
            site(6, 1, 0, run, &[]),
            site(8, 1, 0, |_, c, m| {
                c.xmm[3][8..12].copy_from_slice(&0xffc0_1234_u32.to_le_bytes());
                m.ret(c, 8)
            }, &[]),
        ];
        ram.map_zeroed(FRAME[4], 4096, Permissions::RW).unwrap();
        ram.set_u32(FRAME[4], FRAME[8]).unwrap();
        cpu.eip = 0x1200;
        cpu.esp = 0x10040;
        index_sites(SITES.iter())
    }

    #[test]
    fn indexed_calls_restore_the_caller_only_on_return() {
        let mut cpu = CpuAbi::default();
        let mut ram = Guest::new();
        let routes = fixture(&mut cpu, &mut ram);
        let mut h = Bridge {
            ram: &mut ram,
            cpu: &mut cpu,
            targets: &[(1, 8), (2, 8), (3, 8)],
        };
        assert!(matches!(
            h.dispatch_frame::<7>(1, &FRAME, &routes),
            Ok([2, 2, 3, 4, 5, 6, 7])
        ));
        assert_eq!((h.cpu.eip, h.cpu.esp), (0x1200, 0x10040));
        assert!(matches!(
            h.dispatch_frame::<7>(2, &FRAME, &routes),
            Err(Failure::Exit(DIVIDE_ERROR))
        ));
        assert_eq!((h.cpu.eip, h.cpu.esp), (3, 0xfffc));
        assert!(matches!(
            h.dispatch_frame::<7>(3, &FRAME, &routes),
            Err(Failure::Memory(fault)) if fault.addr == 0xfffc
        ));
        assert_eq!((h.cpu.eip, h.cpu.esp), (5, 0xfffc));
    }

    #[test]
    fn wide_results_preserve_supplied_bits_except_the_lane_written_by_the_target() {
        let mut cpu = CpuAbi::default();
        let mut ram = Guest::new();
        let routes = fixture(&mut cpu, &mut ram);
        let before = cpu;
        let mut h = Bridge { ram: &mut ram, cpu: &mut cpu, targets: &[(8, 8)] };
        let mut args = [0; 47];
        args[..12].copy_from_slice(&FRAME);
        args[12..15].copy_from_slice(&[0x10000, FRAME[4], u32::MAX]);
        for (index, word) in args[15..].iter_mut().enumerate() {
            *word = 0x8000_0000 | index as u32;
        }
        for (i, value) in [(12, 0), (12, 0x10001), (12, 0x10100), (12, 0x30000),
                           (13, FRAME[4] + 4), (14, 0x7fff_ffff)] {
            let mut bad = args;
            bad[i] = value;
            assert!(h.dispatch_frame::<39>(8, &bad, &routes).is_err());
        }
        assert!(h.dispatch_frame::<39>(8, &args[..46], &routes).is_err());
        assert!(h.dispatch_frame::<42>(8, &args, &routes).is_err());
        assert_eq!(*h.cpu, before);
        let Ok(answer) = h.dispatch_frame::<39>(8, &args, &routes) else {
            panic!("complete XMM frame rejected");
        };
        assert_eq!(&answer[..7], &[1, 2, 3, 4, 5, 6, 7]);
        args[15 + 14] = 0xffc0_1234;
        assert_eq!(&answer[7..], &args[15..]);
        // Lane 14 belongs to the host, 31 is explicitly returned.
        restore_input_lanes(h.cpu, &before, !((1 << 14) | (1 << 31)));
        output_lane(h.cpu, 31, 0x8000_0000);
        for lane in 0..32 {
            let expected = match lane {
                14 => 0xffc0_1234,
                31 => 0x8000_0000,
                _ => input_lane(&before, lane),
            };
            assert_eq!(input_lane(h.cpu, lane), expected);
        }
    }

    #[test]
    fn invalid_frames_and_unapproved_routes_never_enter_a_site() {
        let mut cpu = CpuAbi::default();
        let mut ram = Guest::new();
        let routes = fixture(&mut cpu, &mut ram);
        let before = cpu;
        let mut h = Bridge {
            ram: &mut ram,
            cpu: &mut cpu,
            targets: &[(1, 8), (4, 8), (6, 8), (7, 8)],
        };
        for target in [2, 4, 6, 7] {
            assert!(matches!(
                h.dispatch_frame::<7>(target, &FRAME, &routes),
                Err(Failure::Exit(X87_UNMODELLED))
            ));
        }
        assert!(h.dispatch_frame::<8>(1, &FRAME, &routes).is_err());
        assert!(h.dispatch_frame::<7>(1, &FRAME[..9], &routes).is_err());
        let mut long = [0; 13];
        long[..12].copy_from_slice(&FRAME);
        assert!(h.dispatch_frame::<7>(1, &long, &routes).is_err());
        for (index, word) in [(8, 0), (9, 4), (9, 65536), (10, 1)] {
            let mut bad = FRAME;
            bad[index] = word;
            assert!(h.dispatch_frame::<7>(1, &bad, &routes).is_err());
        }
        assert_eq!(*h.cpu, before);
    }

    #[test]
    fn oxidised_memory_preserves_fault_boundaries() {
        let mut ram = Guest::new();
        ram.map_zeroed(0x10000, 4096, Permissions::RW).unwrap();
        let mut cpu = CpuAbi::default();
        let mut h = Bridge {
            ram: &mut ram,
            cpu: &mut cpu,
            targets: &[],
        };
        assert!(h.write(0x10ffc, 4, 0x44332211).is_ok());
        assert!(matches!(h.read(0x10ffd, 2), Ok(0x3322)));
        assert!(matches!(
            h.write_words(0x10ffc, 1, [0, 0]),
            Err(Failure::Memory(_))
        ));
        assert!(matches!(h.read(0x10ffc, 4), Ok(0x44332211)));
        assert!(matches!(
            h.dispatch_words::<7>(0, &[0; 10]),
            Err(Failure::Exit(_))
        ));
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires H2_XBE"]
fn generated_integer_returns_match_the_image() {
    // Exercise the generated dispatch and full-state oracle without guessing
    // valid object pointers. MOV EAX, imm32 and register MOV preserve flags.
    let image = callback_tests::image();
    let mut compared = 0;
    for site in FAMILY.sites {
        let bytes = image.xbe.bytes_at(site.entry, site.len).unwrap();
        if !matches!(bytes, [0xb8, _, _, _, _, 0xc3] | [0x8b, 0xc1 | 0xc2, 0xc3]) {
            continue;
        }
        callback_tests::compare(
            std::slice::from_ref(site),
            &[],
            &[],
            callback_tests::Fixture {
                virtuals: &[],
                regions: &[(0x0100_0000, 4096)],
                sp: 0x0100_0800,
                cases: 4,
                world: |_, _, cpu, put| put(cpu.esp, runtime::runner::HARNESS_EXIT),
                answer: |_, _, _| unreachable!(),
            },
        );
        compared += 1;
    }
    assert!(compared > 0, "no generated integer returns exercised");
}
