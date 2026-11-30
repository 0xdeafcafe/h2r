//! A generated or Rust-handler access to unmapped memory carries on unless
//! `H2_GAPS=panic` (src/ffi/unmapped.rs). One test: the override is
//! process-wide.
mod common;
use common::*;
use runtime::{CpuAbi, Event, ExecCtxOpaque, Runner, TransferAbi, abi, cpu::ABI_VERSION, ffi, load_xbe};

/// Reads 4 bytes at 0x88 into a buffer of 0xab, then writes 4 bytes there:
/// EAX = read status, EBX = the bytes read, ECX = write status.
unsafe extern "C" fn null_body_field(
    cpu: *mut CpuAbi,
    ctx: *mut ExecCtxOpaque,
    pc: u32,
) -> TransferAbi {
    let mut out = [0xab; 4];
    let value = [1u8, 2, 3, 4];
    // SAFETY: out and value are separate live host arrays; ctx is the
    // runner's exclusive handle.
    let (read, write) = unsafe {
        (
            ffi::h2abi_v1_read(ctx, pc, 0x88, 4, 1, out.as_mut_ptr()),
            ffi::h2abi_v1_write(ctx, pc + 1, 0x88, 4, 1, value.as_ptr()),
        )
    };
    // SAFETY: CPU is the invocation's exclusive canonical state.
    unsafe {
        (*cpu).eax = read;
        (*cpu).ebx = u32::from_le_bytes(out);
        (*cpu).ecx = write;
    }
    TransferAbi::stop(0)
}

#[test]
fn unmapped_reads_yield_zero_and_writes_drop_unless_gaps_panic() {
    let image = load_xbe(&synthetic_xbe()).unwrap();
    // SAFETY: the fixture uses only the documented helper ABI.
    image.runtime.edit_dispatch(|d| unsafe {
        d.register_generated(ENTRY, ABI_VERSION, null_body_field).unwrap();
    });

    // A Rust handler (a ported body): the access completes in place and the
    // body goes on to its next statement.
    image.runtime.edit_dispatch(|d| {
        d.register_generated_rust(WRAPPER, |cpu, ctx, _| {
            let mut g = ctx.memory();
            cpu.ebx = g.u32(0x88)?;
            g.set_u32(0x88, 0x0403_0201)?;
            cpu.ecx = 7;
            Ok(TransferAbi::stop(0))
        })
        .unwrap();
    });

    ffi::set_unmapped_carry_on(Some(true));
    let mut ctx = image.context();
    let mut cpu = image.cpu;
    cpu.ebx = 0xabab_abab;
    let t = Runner::default().run(&mut cpu, &mut ctx, WRAPPER);
    assert_eq!(t.kind, abi::STOP);
    assert_eq!((cpu.ebx, cpu.ecx), (0, 7));
    assert!(ctx.events().is_empty());
    // Outside a handler the host still sees the fault.
    assert!(image.runtime.memory().u32(0x88).is_err());

    let mut ctx = image.context();
    let mut cpu = image.cpu;
    let t = Runner::default().run(&mut cpu, &mut ctx, ENTRY);
    assert_eq!(t.kind, abi::STOP);
    assert_eq!((cpu.eax, cpu.ebx, cpu.ecx), (0, 0, 0));
    assert!(ctx.events().is_empty());
    // The dropped write left nothing behind.
    assert!(image.runtime.memory().read_bytes(0x88, &mut [0; 4], 1).is_err());

    // H2_GAPS=panic: the first access stops with its fault, as before.
    ffi::set_unmapped_carry_on(Some(false));
    let mut ctx = image.context();
    let mut cpu = image.cpu;
    let t = Runner::default().run(&mut cpu, &mut ctx, ENTRY);
    assert_eq!(t.kind, abi::FAULT);
    assert_ne!(cpu.eax, 0);
    assert_eq!(cpu.ebx, 0xabab_abab);
    assert!(matches!(
        ctx.event(t.event_id),
        Some(Event::MemoryFault { pc: ENTRY, .. })
    ));
    let mut ctx = image.context();
    let mut cpu = image.cpu;
    let t = Runner::default().run(&mut cpu, &mut ctx, WRAPPER);
    assert_eq!(t.kind, abi::FAULT);
    assert_ne!(cpu.ecx, 7);
    assert!(matches!(
        ctx.event(t.event_id),
        Some(Event::MemoryFault { .. })
    ));
    ffi::set_unmapped_carry_on(None);
}
