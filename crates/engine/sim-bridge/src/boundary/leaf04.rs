//! Guest frames for two renderer leaves: each reads its arguments, runs the
//! typed owner and writes the results, leaving registers, flags and stack
//! bytes as retail does.

use engine::shadow_constants::{ceiling_parts, exponent};
use guest_callback::site::{add_flags, logic_flags, pop_at, push_at, read, ret, stack, write};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_effects::screen_quad::{self, QuadVertices};

#[cfg(test)]
mod tests;

type Outcome = Result<TransferAbi, GuestFault>;

pub(super) fn long_ceiling(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (ebx, esi, edi) = (cpu.ebx, cpu.esi, cpu.edi);
    push_at(cpu, mem, 0x04_8e70, ebx)?;
    push_at(cpu, mem, 0x04_8e71, esi)?;
    let x = stack(cpu, mem, 0x04_8e72, 0xc)?;
    cpu.esi = x;
    cpu.eax = exponent(x);
    let biased = cpu.eax;
    logic_flags(cpu, biased);
    push_at(cpu, mem, 0x04_8e80, edi)?;
    let parts = ceiling_parts(x);
    cpu.ecx = parts.up.into();
    cpu.edx = parts.tested;
    add_flags(cpu, parts.truncated as u32, parts.up.into());
    cpu.eax = parts.value as u32;
    let [edi, esi, ebx, out] = if parts.up {
        [0x04_8ec9, 0x04_8ecf, 0x04_8ed2, 0x04_8ed3]
    } else {
        [0x04_8ed6, 0x04_8ed9, 0x04_8edc, 0x04_8edd]
    };
    cpu.edi = pop_at(cpu, mem, edi)?;
    cpu.esi = pop_at(cpu, mem, esi)?;
    cpu.ebx = pop_at(cpu, mem, ebx)?;
    ret(cpu, mem, out, 4)
}

/// `rep movsd` between the caller's vertices and its buffer.
struct Quad<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    from: u32,
    to: u32,
}

/// The address `words` words from `base`.
fn word_at(base: u32, words: i32) -> u32 {
    base.wrapping_add_signed(4 * words)
}

impl QuadVertices for Quad<'_> {
    type Error = GuestFault;

    fn copy_word(&mut self, at: i32, next: i32) -> Result<(), GuestFault> {
        let value = read(self.cpu, self.mem, 0x05_202f, word_at(self.from, at))?;
        write(self.cpu, self.mem, 0x05_202f, word_at(self.to, at), value)?;
        self.cpu.esi = word_at(self.from, next);
        self.cpu.edi = word_at(self.to, next);
        self.cpu.ecx -= 1;
        Ok(())
    }
}

pub(super) fn screen_quad_vertices(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (esi, edi) = (cpu.esi, cpu.edi);
    push_at(cpu, mem, 0x05_2020, esi)?;
    cpu.esi = stack(cpu, mem, 0x05_2021, 0x10)?;
    push_at(cpu, mem, 0x05_2025, edi)?;
    cpu.edi = stack(cpu, mem, 0x05_2026, 0xc)?;
    cpu.ecx = screen_quad::QUAD_WORDS;
    let descending = cpu.eflags & 0x400 != 0;
    let (from, to) = (cpu.esi, cpu.edi);
    let mut quad = Quad { cpu, mem, from, to };
    let built = screen_quad::build_vertices(&mut quad, descending)?;
    let Quad { cpu, mem, .. } = quad;
    cpu.edi = pop_at(cpu, mem, 0x05_2031)?;
    cpu.eax = cpu.eax & !0xff | u32::from(built);
    cpu.esi = pop_at(cpu, mem, 0x05_2034)?;
    ret(cpu, mem, 0x05_2035, 0xc)
}
