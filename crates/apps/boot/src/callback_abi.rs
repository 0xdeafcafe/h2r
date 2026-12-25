//! Boot adapters use the shared guest ABI and cached discovery for their tests.
pub(crate) use guest_callback::{finish_simd, fnv32, fnv64, imul, imul_wide, leave, pop, push};
#[cfg(test)]
pub(crate) use lifted::memory::{assert_memory, check_snapshot, snapshot};

/// Each nextest process opens the same pinned image. Share raw discovery
/// through the boot cache, leaving each oracle's memory and code private.
#[cfg(test)]
pub(crate) fn image() -> &'static lifted::image::Image {
    lifted::image::Image::get_with(|xbe| recomp::discover_original(xbe).unwrap())
        .expect("set H2_XBE to the private base image for this oracle")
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
