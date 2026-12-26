use guest_callback::site::{DIVIDE_ERROR, Family, GENERAL_PROTECTION, Site, X87_UNMODELLED, site};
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

// A synchronous export already borrows memory. Only call explicitly
// permitted synchronous sites on that borrow. Never re-enter ExecCtx.
impl WordHost for Bridge<'_> {
    fn dispatch_words<const N: usize>(
        &mut self,
        target: u32,
        args: &[u32],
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
        if N != 7
            || tail.len() > 2
            || mask & !(1 << 5) != 0
            || pop > 65535
            || !self.targets.contains(&(target, pop))
        {
            return Err(UNSUPPORTED);
        }
        let callee = screen_bridge::FAMILIES
            .iter()
            .chain(physics_bridge::FAMILIES.iter())
            .chain(std::iter::once(&sim_bridge::boundary::FAMILY))
            .flat_map(|f| f.sites.iter())
            .find(|s| s.entry == target && s.resumes.is_empty())
            .ok_or(UNSUPPORTED)?;
        let mut c = CpuAbi {
            eax,
            ecx,
            edx,
            ebx,
            esp,
            ebp,
            esi,
            edi,
            eip: target,
            ..*self.cpu
        };
        let result = (callee.run)(target, &mut c, self.ram);
        let before = *self.cpu;
        *self.cpu = c;
        let transfer = result.map_err(Failure::Memory)?;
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
        self.cpu.esp = before.esp;
        self.cpu.eip = before.eip;
        let result = [c.eax, c.ecx, c.edx, c.ebx, c.ebp, c.esi, c.edi];
        Ok(std::array::from_fn(|i| result[i]))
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
                world: |_, _, _, _| {},
                answer: |_, _, _| unreachable!(),
            },
        );
        compared += 1;
    }
    assert!(compared > 0, "no generated integer returns exercised");
}
