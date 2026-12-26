
#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use runtime::guest::{Access, FaultReason, Permissions};
    use std::sync::LazyLock;

    const PAGE: u32 = 0x0100_0000;
    const SP: u32 = PAGE + 0x800;
    const RET: u32 = 0x0030_1234;
    // EAX ECX EDX EBX ESP EBP ESI EDI, continuation, cleanup, preserve EBP, call site.
    const ARGS: [u32; 12] = [
        0xaaaa_0001, 0xbbbb_0002, 0xcccc_0003, 0xdddd_0004, SP, 0xeeee_0005,
        0xffff_0006, 0x7777_0007, RET, 0, 1 << 5, RET - 5,
    ];

    // Match complete MOV EAX, source / RET bodies by the registration fingerprint.
    // The expected result comes from the instruction, independent of the export.
    fn expected_eax(site: &Site) -> Option<u32> {
        let matches = |bytes: &[u8]| {
            site.len == bytes.len() && site.hash == guest_callback::fnv64(bytes)
        };
        if matches(&[0x8b, 0xc1, 0xc3]) {
            return Some(ARGS[1]);
        }
        if matches(&[0x8b, 0xc2, 0xc3]) {
            return Some(ARGS[2]);
        }
        [1u32, 2, 32, 60_000, 0x8000_4001].into_iter().find(|imm| {
            let [a, b, c, d] = imm.to_le_bytes();
            matches(&[0xb8, a, b, c, d, 0xc3])
        })
    }

    static TARGETS: LazyLock<Vec<(u32, u32)>> = LazyLock::new(|| {
        FAMILY.sites.iter()
            .filter(|s| s.resumes.is_empty() && expected_eax(s).is_some())
            .map(|s| (s.entry, 0))
            .collect()
    });

    fn fixture() -> (Guest, CpuAbi, [u8; 4096]) {
        let mut ram = Guest::new();
        ram.map_zeroed(PAGE, 4096, Permissions::RW).unwrap();
        let mut page = [0xa5; 4096];
        let offset = (SP - PAGE) as usize;
        page[offset..offset + 4].copy_from_slice(&RET.to_le_bytes());
        ram.write(PAGE, page).unwrap();
        let cpu = CpuAbi {
            esp: SP + 0x100,
            eip: 0x0012_3456,
            eflags: 0x8d7,
            fs_base: 0x0020_0000,
            xmm: [[0x5a; 16]; 8],
            ..CpuAbi::xbox_thread()
        };
        (ram, cpu, page)
    }

    #[test]
    fn dispatch_words_runs_generated_mov_ret() {
        assert!(!TARGETS.is_empty(), "no generated MOV EAX / RET export");
        let (mut ram, caller, page) = fixture();
        for &(target, _) in TARGETS.iter() {
            let site = FAMILY.sites.iter().find(|s| s.entry == target).unwrap();
            let eax = expected_eax(site).unwrap();
            let [_, ecx, edx, ebx, esp, ebp, esi, edi, ..] = ARGS;
            let expected = CpuAbi { eax, ecx, edx, ebx, ebp, esi, edi, ..caller };

            // RET consumes exactly the guest return word. The bridge restores
            // the suspended caller's ESP and EIP after checking that transfer.
            let mut callee = CpuAbi { eax: ARGS[0], esp, eip: target, ..expected };
            let transfer = (site.run)(target, &mut callee, &mut ram).unwrap();
            assert_eq!(transfer, TransferAbi::ret(RET));
            assert_eq!(callee, CpuAbi { esp: SP + 4, eip: target, ..expected });
            assert_eq!(ram.read::<4096>(PAGE).unwrap(), page);

            for len in [10, 11, 12] {
                let mut cpu = caller;
                let mut host = Bridge { ram: &mut ram, cpu: &mut cpu, targets: &TARGETS };
                let words = match host.dispatch_words::<7>(target, &ARGS[..len]) {
                    Ok(words) => words,
                    Err(Failure::Memory(fault)) => panic!("{target:#x}: {fault}"),
                    Err(Failure::Exit(exit)) => panic!("{target:#x}: {exit:?}"),
                };
                assert_eq!(words, [eax, ecx, edx, ebx, ebp, esi, edi]);
                assert_eq!(cpu, expected);
                assert_eq!(ram.read::<4096>(PAGE).unwrap(), page);
            }
        }
    }

    #[test]
    fn dispatch_words_rejects_bad_frames_and_reports_ret_faults() {
        let target = TARGETS.first().expect("no generated MOV EAX / RET export").0;
        let (mut ram, mut cpu, page) = fixture();
        let before = cpu;
        let mut host = Bridge { ram: &mut ram, cpu: &mut cpu, targets: &[] };
        let rejected = |result| assert!(matches!(result, Err(Failure::Exit(X87_UNMODELLED))));
        rejected(host.dispatch_words::<7>(target, &ARGS));
        host.targets = &TARGETS;
        rejected(host.dispatch_words::<7>(target, &ARGS[..9]));
        assert!(matches!(
            host.dispatch_words::<6>(target, &ARGS),
            Err(Failure::Exit(X87_UNMODELLED))
        ));
        for (index, word) in [(9, 4), (10, 1), (8, RET ^ 1)] {
            let mut args = ARGS;
            args[index] = word;
            rejected(host.dispatch_words::<7>(target, &args));
        }
        assert_eq!(*host.cpu, before);

        // A fault reading the return word preserves the incoming callee frame.
        let mut args = ARGS;
        args[4] = PAGE + 4096;
        assert!(matches!(
            host.dispatch_words::<7>(target, &args),
            Err(Failure::Memory(GuestFault {
                addr, len: 4, access: Access::Read, reason: FaultReason::Unmapped,
            })) if addr == args[4]
        ));
        let [eax, ecx, edx, ebx, esp, ebp, esi, edi, ..] = args;
        assert_eq!(
            *host.cpu,
            CpuAbi { eax, ecx, edx, ebx, esp, ebp, esi, edi, eip: target, ..before }
        );
        assert_eq!(host.ram.read::<4096>(PAGE).unwrap(), page);
    }
}
