//! The C runtime's stack probe `_chkstk` (`0x320560`) as a kernel a seat
//! runs in place of its call (docs/live/sim-bench/sim-phantom-build.md,
//! "Kernels in place of hand-offs"; [`super::kernels::Kernel::StackProbe`]).
//!
//! The probe returns with `esp` below the slot its call pushed, which no
//! call made in place may do (`runtime::ExecCtx::call_inline` takes only a
//! plain return above the slot), so every probe a seat calls goes to the
//! runner, and so does every seat above it in the build. The kernel runs
//! the probe from the call to its return, instruction for instruction:
//!
//! ```text
//! 320560  test eax, eax ; jz ret            (ret: at 320578)
//!         cmp eax, 1000h ; jnb large
//!         neg eax ; add eax, esp ; add eax, 4
//!         test [eax], eax ; xchg esp, eax ; mov eax, [eax] ; push eax ; ret
//! large:  push ecx ; lea ecx, [esp+8]
//! page:   sub ecx, 1000h ; sub eax, 1000h ; test [ecx], eax
//!         cmp eax, 1000h ; jnb page
//!         sub ecx, eax ; mov eax, esp ; test [ecx], eax ; mov esp, ecx
//!         mov ecx, [eax] ; mov eax, [eax+4] ; push eax ; ret
//! ```
//!
//! Every store, register and flag is the original's: the return address
//! the call pushes, `ecx`'s save, the return address again at the new top,
//! `eax` the return address, `ecx` kept, `esp` the frame's bottom and the
//! flags of the last `test`. A probe read that faults is the original's
//! fault; the segment it runs in declines and the original runs.
use crate::sim_native::Memory;
use crate::sim_physics::{arithmetic, logic, push};
use runtime::{CpuAbi, GuestFault};

/// `_chkstk`.
pub const ENTRY: u32 = 0x0032_0560;
const PAGE: u32 = 0x1000;
const SIGN: u32 = 1 << 31;

/// `call _chkstk` from a call returning to `site`, with the frame size in
/// `eax`, run to the probe's return: `esp` is then the frame's bottom.
pub fn call(c: &mut CpuAbi, m: &mut impl Memory, site: u32) -> Result<(), GuestFault> {
    push(c, m, site)?;
    let size = c.eax;
    logic(c, size, SIGN);
    if size == 0 {
        // ret
        c.esp = c.esp.wrapping_add(4);
        return Ok(());
    }
    arithmetic(c, size, PAGE, true);
    if size < PAGE {
        let negated = arithmetic(c, 0, size, true);
        let at = arithmetic(c, negated, c.esp, false);
        let top = arithmetic(c, at, 4, false);
        let probed = m.u32(top)?;
        logic(c, probed & top, SIGN);
        // xchg esp, eax ; mov eax, [eax]
        let frame = c.esp;
        c.esp = top;
        c.eax = m.u32(frame)?;
        push(c, m, c.eax)?;
        c.esp = c.esp.wrapping_add(4);
        return Ok(());
    }
    push(c, m, c.ecx)?;
    let mut cursor = c.esp.wrapping_add(8);
    let mut left = size;
    loop {
        cursor = arithmetic(c, cursor, PAGE, true);
        left = arithmetic(c, left, PAGE, true);
        let probed = m.u32(cursor)?;
        logic(c, probed & left, SIGN);
        arithmetic(c, left, PAGE, true);
        if left < PAGE {
            break;
        }
    }
    let bottom = arithmetic(c, cursor, left, true);
    let frame = c.esp;
    let probed = m.u32(bottom)?;
    logic(c, probed & frame, SIGN);
    c.esp = bottom;
    c.ecx = m.u32(frame)?;
    c.eax = m.u32(frame.wrapping_add(4))?;
    push(c, m, c.eax)?;
    c.esp = c.esp.wrapping_add(4);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::{Guest, guest::Permissions};

    const LOW: u32 = 0x0010_0000;
    const TOP: u32 = 0x0010_4000;

    fn ram() -> Guest {
        let mut g = Guest::new();
        g.map_zeroed(LOW, TOP - LOW, Permissions::RW).unwrap();
        for a in (LOW..TOP).step_by(4) {
            g.set_u32(a, a ^ 0x5a5a_0000).unwrap();
        }
        g
    }

    fn cpu(size: u32) -> CpuAbi {
        CpuAbi { eax: size, ecx: 0x1234_5678, esp: TOP - 0x10, ..Default::default() }
    }

    /// The target search's frame, `0x1808`: two pages probed, the frame's
    /// bottom `0x1808` below the call, the return address there and at the
    /// call's own slot, `ecx` saved below that slot and kept.
    #[test]
    fn a_two_page_frame_lands_at_its_bottom_with_the_originals_stores() {
        let mut g = ram();
        let mut c = cpu(0x1808);
        let s = c.esp;
        let below = g.u32(s - 0x1000).unwrap();
        call(&mut c, &mut g, 0x001a_537a).unwrap();
        assert_eq!(c.esp, s - 0x1808);
        assert_eq!(c.eax, 0x001a_537a);
        assert_eq!(c.ecx, 0x1234_5678);
        assert_eq!(g.u32(s - 4).unwrap(), 0x001a_537a);
        assert_eq!(g.u32(s - 8).unwrap(), 0x1234_5678);
        assert_eq!(g.u32(s - 0x180c).unwrap(), 0x001a_537a);
        assert_eq!(g.u32(s - 0x1000).unwrap(), below, "a probe only reads");
        // The last `test [ecx], eax`: CF and OF clear, AF undefined.
        let probed = g.u32(s - 0x1808).unwrap() & (s - 8);
        assert_eq!(c.eflags & 0x40 != 0, probed == 0);
        assert_eq!(c.eflags & 0x801, 0);
        assert_eq!(c.eflags_defined & 0x10, 0);
    }

    #[test]
    fn a_small_frame_and_none() {
        let mut g = ram();
        let mut c = cpu(0x20);
        let s = c.esp;
        call(&mut c, &mut g, 0x0040_0000).unwrap();
        assert_eq!((c.esp, c.eax, c.ecx), (s - 0x20, 0x0040_0000, 0x1234_5678));
        assert_eq!(g.u32(s - 0x24).unwrap(), 0x0040_0000);

        let mut c = cpu(0);
        call(&mut c, &mut g, 0x0040_0000).unwrap();
        assert_eq!((c.esp, c.eax), (s, 0));
        assert_ne!(c.eflags & 0x40, 0, "test eax, eax with zero");
    }

    #[test]
    fn a_probe_past_the_stack_faults() {
        let mut g = ram();
        let mut c = cpu(0x8000);
        assert!(call(&mut c, &mut g, 0x0040_0000).is_err());
    }
}
