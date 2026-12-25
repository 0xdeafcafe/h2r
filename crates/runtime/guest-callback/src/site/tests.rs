use super::*;
use runtime::{
    Dispatch, Event, ExecCtx, Runtime,
    events::{GuestException, StopReason},
};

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
