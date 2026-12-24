//! Stack accesses and image checks shared by native guest callbacks.
//! A fault leaves ESP at the last completed instruction.

pub(crate) use engine::sim_native::{pop, push};
use runtime::events::GuestException;
use runtime::{CpuAbi, ExecCtx, TransferAbi};

/// Signed multiply defines CF and OF. The generated CPU clears the other
/// status bits and marks them undefined in both forms of IMUL.
pub(crate) fn imul_wide(c: &mut CpuAbi, a: u32, b: u32) -> i64 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    c.eflags = (c.eflags & !0x8d5) | if cut { 0x801 } else { 0 };
    c.eflags_defined = (c.eflags_defined & !0x8d5) | 0x801;
    product
}

pub(crate) fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    imul_wide(c, a, b) as u32
}

/// LEAVE reads the saved frame pointer before changing either register.
pub(crate) fn leave(cpu: &mut CpuAbi, mem: &runtime::Guest) -> Result<(), runtime::GuestFault> {
    let saved = mem.u32(cpu.ebp)?;
    cpu.esp = cpu.ebp.wrapping_add(4);
    cpu.ebp = saved;
    Ok(())
}

/// An unmasked SSE exception leaves EIP at the failing instruction.
/// Publish the event after the callback releases the guest memory guard.
pub(crate) fn finish_simd(cpu: &CpuAbi, ctx: &mut ExecCtx, transfer: TransferAbi) -> TransferAbi {
    if transfer != TransferAbi::fault(0) {
        return transfer;
    }
    let pc = cpu.eip;
    TransferAbi::fault(ctx.emit(runtime::Event::GuestException {
        pc,
        saved_eip: pc,
        exception: GuestException::SimdException,
        backtrace: ctx.backtrace(pc),
    }))
}

// Each family pins the length and fingerprint of the original instructions.
pub(crate) fn fnv32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

pub(crate) fn fnv64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Each nextest process opens the same pinned image. Share raw discovery
/// through the boot cache, leaving each oracle's memory and code private.
#[cfg(test)]
pub(crate) fn image() -> &'static lifted::image::Image {
    lifted::image::Image::get_with(|xbe| recomp::discover_original(xbe).unwrap())
        .expect("set H2_XBE to the private base image for this oracle")
}

/// Check the exact same guest bytes as the oracle, one page at a time.
/// The common case compares slices. Locate the first differing byte only
/// on failure so a large fixture need not issue millions of word reads.
#[cfg(test)]
pub(crate) fn assert_memory(mem: &runtime::Guest, base: u32, expected: &[u8], case: &str) {
    let mut page = [0; 4096];
    for (i, chunk) in expected.chunks(page.len()).enumerate() {
        let start = base + (i * page.len()) as u32;
        let actual = &mut page[..chunk.len()];
        mem.read_bytes(start, actual, 1).unwrap();
        if actual != chunk {
            let at = actual.iter().zip(chunk).position(|(a, b)| a != b).unwrap();
            let addr = start + at as u32;
            assert_eq!(actual[at], chunk[at], "{case} at {addr:#x}");
        }
    }
}

/// Capture disjoint image and scratch regions at a call boundary.
#[cfg(test)]
pub(crate) fn snapshot(regions: &[(u32, usize)], ram: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(regions.iter().map(|&(_, len)| len).sum());
    for &(base, len) in regions {
        bytes.extend_from_slice(&ram[base as usize..][..len]);
    }
    bytes
}

#[cfg(test)]
pub(crate) fn check_snapshot(regions: &[(u32, usize)], m: &runtime::Guest, mut bytes: &[u8], label: &str) {
    for &(base, len) in regions {
        let (region, rest) = bytes.split_at(len);
        assert_memory(m, base, region, label);
        bytes = rest;
    }
    assert!(bytes.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;
    use runtime::{CpuAbi, Guest};

    #[test]
    fn imul_overwrites_undefined_flags_and_preserves_direction() {
        for (lhs, rhs, value, flags) in [
            (3, 5, 15, 0),
            (u32::MAX, 1, u32::MAX, 0),
            (0x8000_0000, u32::MAX, 0x8000_0000, 0x801),
        ] {
            let mut cpu = CpuAbi {
                eflags: 0xcd7,
                eflags_defined: 0x4d4,
                ..CpuAbi::default()
            };
            assert_eq!(imul(&mut cpu, lhs, rhs), value);
            assert_eq!(cpu.eflags, 0x402 | flags);
            assert_eq!(cpu.eflags_defined, 0xc01);
        }
    }

    #[test]
    #[should_panic(expected = "partial page at 0x2001")]
    fn comparison_checks_the_last_byte_of_a_partial_page() {
        let mut mem = Guest::new();
        mem.map_zeroed(0x1000, 0x2000, Permissions::RW).unwrap();
        mem.set_u8(0x2001, 1).unwrap();
        assert_memory(&mem, 0x1000, &[0; 4098], "partial page");
    }

    #[test]
    fn stack_faults_preserve_the_last_completed_esp() {
        let mut mem = Guest::new();
        mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
        let mut cpu = CpuAbi::default();
        cpu.esp = 0x611000;
        assert!(pop(&mut cpu, &mem).is_err());
        assert_eq!(cpu.esp, 0x611000);
        push(&mut cpu, &mut mem, 0xfeed_beef).unwrap();
        assert_eq!(cpu.esp, 0x610ffc);
        assert_eq!(pop(&mut cpu, &mem).unwrap(), 0xfeed_beef);
        assert_eq!(cpu.esp, 0x611000);
        assert_eq!(mem.u32(0x610ffc).unwrap(), 0xfeed_beef);
        cpu.esp = 0x610000;
        assert!(push(&mut cpu, &mut mem, 1).is_err());
        assert_eq!(cpu.esp, 0x610000);
        cpu.ebp = 0x611000;
        assert!(leave(&mut cpu, &mem).is_err());
        assert_eq!((cpu.esp, cpu.ebp), (0x610000, 0x611000));
        cpu.ebp = 0x610ffc;
        leave(&mut cpu, &mem).unwrap();
        assert_eq!((cpu.esp, cpu.ebp), (0x611000, 0xfeed_beef));
    }
}
