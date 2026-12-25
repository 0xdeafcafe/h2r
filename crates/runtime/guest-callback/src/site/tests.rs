use super::*;
use runtime::{
    Dispatch, Event, ExecCtx, Runtime,
    events::{GuestException, StopReason},
    tsc::{GUEST_CLOCK_HZ, TSC_HZ, TSC_MIN_STEP},
};
use std::sync::{Arc, mpsc};
use std::time::Duration;

fn trap(pc: u32, cpu: &mut CpuAbi, _: &mut Guest) -> crate::Result {
    cpu.eip = pc + 1;
    Ok(match pc {
        10 => DIVIDE_ERROR,
        20 => GENERAL_PROTECTION,
        30 => SIMD_EXCEPTION,
        40 => X87_EXCEPTION,
        50 => X87_UNMODELLED,
        _ => unreachable!(),
    })
}

#[test]
fn traps_publish_the_instruction_and_status_after_releasing_memory() {
    let handler = site(10, 50, 0, trap, &[20, 30, 40, 50]);
    let mut cpu = CpuAbi::default();
    cpu.x87.status = 0x8081;
    let mut ctx = ExecCtx::new(Runtime::new(Guest::new(), Dispatch::default()), 1);
    for (entry, expected) in [
        (10, GuestException::DivideError),
        (20, GuestException::GeneralProtection),
        (30, GuestException::SimdException),
        (40, GuestException::FpError { status: 0x8081 }),
    ] {
        let transfer = handler.invoke(entry, &mut cpu, &mut ctx).unwrap();
        assert_eq!(transfer, TransferAbi::fault(transfer.event_id));
        let Some(Event::GuestException {
            pc,
            saved_eip,
            exception,
            ..
        }) = ctx.event(transfer.event_id)
        else {
            panic!("missing guest exception at {entry}");
        };
        assert_eq!(
            (*pc, *saved_eip, *exception),
            (entry + 1, entry + 1, expected)
        );
    }
    let transfer = handler.invoke(50, &mut cpu, &mut ctx).unwrap();
    assert_eq!(transfer, TransferAbi::stop(transfer.event_id));
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GeneratedStop {
            pc: 51,
            saved_eip: 51,
            reason: StopReason::Unmodelled,
            ..
        })
    ));
}

#[test]
fn a_bad_second_selection_does_not_leave_the_first_installed() {
    let sites = Box::leak(Box::new([
        site(10, 1, crate::fnv64(&[1]), trap, &[20]),
        site(30, 1, crate::fnv64(&[2]), trap, &[40]),
        site(50, 1, crate::fnv64(&[1]), trap, &[20]),
    ]));
    for second in [10, 30, 50, 60] {
        let mut dispatch = Dispatch::default();
        let err = install(
            &mut dispatch,
            "test",
            sites,
            |_, _| Some(&[1]),
            [10, second].into_iter(),
        );
        assert!(err.is_err());
        assert!(dispatch.override_name(10).is_none());
        assert!(!dispatch.resume_claimed(20));
    }
}

/// `rdtsc` at 16 and at 24, keeping the first value in ECX:EBX.
fn two_reads(pc: u32, cpu: &mut CpuAbi, _: &mut Guest) -> crate::Result {
    Ok(match pc {
        10 => {
            cpu.eip = 16;
            READ_TSC
        }
        18 => {
            (cpu.ebx, cpu.ecx) = (cpu.eax, cpu.edx);
            cpu.eip = 24;
            READ_TSC
        }
        26 => TransferAbi::jump(0x40),
        _ => unreachable!("continued at {pc}"),
    })
}

#[test]
fn each_rdtsc_reads_the_clock_with_guest_memory_released() {
    let runtime = Runtime::new(Guest::new(), Dispatch::default());
    let weak = Arc::downgrade(&runtime);
    runtime.set_guest_clock(Some(Arc::new(move || {
        let runtime = weak.upgrade()?;
        let (locked, taken) = mpsc::channel();
        std::thread::spawn(move || {
            drop(runtime.memory());
            let _ = locked.send(());
        });
        // A handler still holding memory leaves the clock unreadable.
        taken.recv_timeout(Duration::from_secs(10)).ok()?;
        Some(8 * GUEST_CLOCK_HZ)
    })));
    let mut ctx = ExecCtx::new(runtime.clone(), 1);
    let mut cpu = CpuAbi::default();
    let handler = site(10, 20, 0, two_reads, &[]);
    let transfer = handler.invoke(10, &mut cpu, &mut ctx).unwrap();
    assert_eq!(transfer, TransferAbi::jump(0x40));
    let wide = |low: u32, high: u32| u64::from(high) << 32 | u64::from(low);
    let first = 8 * TSC_HZ;
    assert_eq!(wide(cpu.ebx, cpu.ecx), first);
    assert_eq!(wide(cpu.eax, cpu.edx), first + TSC_MIN_STEP);
    assert_eq!(runtime.tsc_last(), first + TSC_MIN_STEP);
}
