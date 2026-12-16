//! The structure polygon builder `0x001edd00`, whole: its lifted body is
//! pruned (`replaces_guest`) and every call is answered here
//! (docs/engine/sim-havok/havok-structure.md, "The builder's entry"). The
//! model is `sim_havok::structure::build_in`.
//!
//! [`capture`] runs the model on a journal and holds the shape's bytes,
//! the registers the builder leaves and the MXCSR flags its transform
//! raised. [`answer`] applies it, or, when two of its stores share physical
//! bytes (an aliased mapping, where only retail's order fixes the last
//! value), builds again straight on the guest in retail's order. A call
//! retail has no defined answer for ([`Refusal`]: an unmapped read, a ring
//! that never closes, a raised unmasked SSE exception, an unwritable store,
//! a store into the builder's own frame) gets the empty shape, and
//! [`entry`] logs the reason once as a gap. Nothing goes back to lifted
//! code.
//!
//! Registers: eax is the shape (ecx), ecx and edi are as on entry, edx is
//! the tail argument, ebx, ebp and esi are restored, and esp is past the
//! return and the five arguments. The arithmetic flags are scratch: every
//! caller (`0x001ee4f3`, `0x001ee519`, `0x001ef9a0`) pops or returns. The
//! first two argument slots, which the builder uses for the surface record
//! and the first edge, and its own frame are dead at the return. The XMM
//! registers it uses are not modelled.
use super::alloc::View;
use super::answer::{Answer, Reg};
use runtime::guest::Access;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_havok::mem::Journal;
use sim_havok::structure::{self as model, Args, Mem, Refusal};

/// The stack bytes the builder's `ret 0x14` pops, besides the return address.
pub const ARGS: u32 = 0x14;
/// The builder's frame below its entry esp: `sub esp, 0xc` and three pushes
/// (ebx, ebp, esi).
pub const FRAME_BELOW: u32 = 0x18;

pub struct Prediction {
    answer: Answer,
    /// The ring's vertex count.
    pub vertices: u32,
    /// The MXCSR at the return: the entry's, with the flags the transform
    /// raised.
    pub mxcsr: u32,
}

impl Prediction {
    pub fn matches(&self, cpu: &CpuAbi, g: &Guest) -> bool {
        cpu.mxcsr == self.mxcsr && self.answer.matches(cpu, g)
    }

    pub fn apply(&self, cpu: &mut CpuAbi, g: &mut Guest) -> bool {
        if !self.answer.apply(cpu, g) {
            return false;
        }
        cpu.mxcsr = self.mxcsr;
        true
    }
}

/// What [`capture`] found the call to be.
pub enum Plan {
    /// The answer, held: [`Prediction::apply`] makes it.
    Answer(Prediction),
    /// Two stores share physical bytes: build on the guest in order, with
    /// these arguments.
    Direct(Args),
}

/// The builder's arguments at its entry. An unreadable stack word is a
/// fault: retail's own load of it would be.
pub fn args(cpu: &CpuAbi, g: &Guest) -> Result<Args, Refusal> {
    let arg = |n: u32| g.u32(cpu.esp.wrapping_add(4 + 4 * n)).map_err(|_| Refusal::Fault);
    Ok(Args {
        shape: cpu.ecx,
        transform: cpu.edi,
        bsp: arg(0)?,
        flag: arg(1)? as u8,
        owner: arg(2)?,
        surface: arg(3)?,
        tail: arg(4)?,
    })
}

fn regs(cpu: &CpuAbi, a: &Args) -> Vec<(Reg, u32)> {
    vec![
        (Reg::Eax, a.shape),
        (Reg::Ecx, a.shape),
        (Reg::Edx, a.tail),
        (Reg::Ebx, cpu.ebx),
        (Reg::Ebp, cpu.ebp),
        (Reg::Esi, cpu.esi),
        (Reg::Edi, cpu.edi),
    ]
}

/// Whether the word store at `at` touches the builder's frame, from
/// `FRAME_BELOW` bytes under the entry esp to the end of its arguments.
fn in_frame(esp: u32, at: u32) -> bool {
    let low = esp.wrapping_sub(FRAME_BELOW);
    at.wrapping_sub(low.wrapping_sub(3)) < FRAME_BELOW + 4 + ARGS + 3
}

/// The model's answer for the call at its entry, or why retail has none.
/// Writes nothing.
pub fn capture(cpu: &CpuAbi, g: &Guest) -> Result<Plan, Refusal> {
    let a = args(cpu, g)?;
    let end_sp = cpu.esp.wrapping_add(4 + ARGS);
    let view = View(g);
    let mut j = Journal::new(&view);
    let mut mxcsr = cpu.mxcsr;
    let vertices = model::build_in(&mut j, &a, &mut mxcsr)?;
    let writes = j.finish();
    if writes.keys().any(|&at| in_frame(cpu.esp, at)) {
        return Err(Refusal::Frame);
    }
    if writes.keys().any(|&at| g.check(at, 4, Access::Write, 1).is_err()) {
        return Err(Refusal::Unwritable);
    }
    Ok(match Answer::new(writes, regs(cpu, &a), end_sp, g) {
        Some(answer) => Plan::Answer(Prediction { answer, vertices, mxcsr }),
        None => Plan::Direct(a),
    })
}

/// The guest as the builder's memory: each access made as retail makes it.
struct Direct<'a>(&'a mut Guest);

impl Mem for Direct<'_> {
    fn read(&self, at: u32, bytes: u32) -> Option<u32> {
        let mut b = [0u8; 4];
        self.0.read_bytes(at, &mut b[..bytes as usize], 1).ok()?;
        Some(u32::from_le_bytes(b))
    }

    fn write(&mut self, at: u32, bytes: u32, v: u32) -> Option<()> {
        self.0.write_bytes(at, &v.to_le_bytes()[..bytes as usize], 1).ok()
    }
}

/// The call's registers at its return: as [`regs`], esp past the frame,
/// the arithmetic flags scratch.
fn leave(cpu: &mut CpuAbi, a: &Args) {
    (cpu.eax, cpu.ecx, cpu.edx) = (a.shape, a.shape, a.tail);
    cpu.esp = cpu.esp.wrapping_add(4 + ARGS);
    cpu.eflags_defined &= !super::ARITH;
}

/// The empty shape at `shape`, as the level's getters write it for a
/// rejected key: one reference, `+0x08` 0, then the vtable. A store that
/// cannot be made ends it.
fn empty(g: &mut Guest, shape: u32) {
    let (references, vtable) = (1u16.to_le_bytes(), model::EMPTY_VTABLE.to_le_bytes());
    let stores: [(u32, &[u8]); 3] = [(6, &references), (8, &[0; 4]), (0, &vtable)];
    for (offset, bytes) in stores {
        if g.write_bytes(shape.wrapping_add(offset), bytes, 1).is_err() {
            return;
        }
    }
}

/// Answer the call at the builder's entry: the shape built and the frame
/// popped, or, for a call retail has no defined answer for, the empty shape
/// at ecx with eax the shape. Returns the return address and the vertex
/// count or the refusal. `Err` only when the return address is unreadable:
/// retail's `ret` would fault there.
pub fn answer(cpu: &mut CpuAbi, g: &mut Guest) -> Result<(u32, Result<u32, Refusal>), GuestFault> {
    let target = g.u32(cpu.esp)?;
    let built = match capture(cpu, g) {
        Ok(Plan::Answer(p)) => {
            if p.apply(cpu, g) {
                return Ok((target, Ok(p.vertices)));
            }
            Err(Refusal::Unwritable)
        }
        Ok(Plan::Direct(a)) => {
            let mut mxcsr = cpu.mxcsr;
            let built = model::build_in(&mut Direct(&mut *g), &a, &mut mxcsr);
            if built.is_ok() {
                cpu.mxcsr = mxcsr;
                leave(cpu, &a);
                return Ok((target, built));
            }
            built
        }
        Err(why) => Err(why),
    };
    let a = args(cpu, g).unwrap_or(Args { shape: cpu.ecx, transform: cpu.edi, bsp: 0, flag: 0, owner: 0, surface: 0, tail: cpu.edx });
    empty(g, a.shape);
    leave(cpu, &a);
    Ok((target, built))
}

/// The installed entry: [`answer`], a refusal logged once by reason as a
/// gap.
pub fn entry(cpu: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi, GuestFault> {
    let (target, built) = answer(cpu, g)?;
    if let Err(why) = built {
        logging::gap!(
            (),
            "havok structure polygon 0x001edd00: retail has no defined answer ({}); the empty shape is answered",
            why.name()
        );
    }
    Ok(TransferAbi::ret(target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;
    use sim_havok::structure::{BSP_EDGES, BSP_SURFACES, BSP_VERTICES, EMPTY_VTABLE, POLYGON_VTABLE};

    const STACK: u32 = 0x0001_8000;
    const BSP: u32 = 0x0001_1000;
    const SHAPE: u32 = 0x0001_4000;
    const RETURN: u32 = 0x0012_3456;

    /// A triangle (surface 0: edges 0, 1, 2, each from its start) and a
    /// call to build it into `shape`.
    fn call(shape: u32) -> (CpuAbi, Guest) {
        let mut g = Guest::new();
        g.map_zeroed(0x0001_0000, 0x1_0000, Permissions::RW).unwrap();
        // The radius and 1.0 the builder reads before any store.
        g.map_zeroed(0x0045_d000, 0x3_0000, Permissions::RW).unwrap();
        let (surfaces, edges, vertices) = (BSP + 0x100, BSP + 0x200, BSP + 0x400);
        for (at, v) in [(BSP + BSP_SURFACES, surfaces), (BSP + BSP_EDGES, edges), (BSP + BSP_VERTICES, vertices)] {
            g.set_u32(at, v).unwrap();
        }
        for i in 0..3u32 {
            // Start i, end i + 1, forward (i + 1) % 3; the surface on the left.
            g.set_u32(edges + 12 * i, i | (((i + 1) % 3) << 16)).unwrap();
            g.set_u32(edges + 12 * i + 4, (i + 1) % 3).unwrap();
            g.set_u32(edges + 12 * i + 8, 0 | 9 << 16).unwrap();
            g.set_u32(vertices + 16 * i + 4 * i, 1f32.to_bits()).unwrap();
        }
        for (i, v) in [RETURN, BSP, 1, u32::MAX, 0, 0x77].into_iter().enumerate() {
            g.set_u32(STACK + 4 * i as u32, v).unwrap();
        }
        (CpuAbi { ecx: shape, esp: STACK, mxcsr: 0x1f80, ..CpuAbi::default() }, g)
    }

    #[test]
    fn a_surface_is_built_and_the_frame_popped() {
        let (mut cpu, mut g) = call(SHAPE);
        assert_eq!(answer(&mut cpu, &mut g).unwrap(), (RETURN, Ok(3)));
        assert_eq!((cpu.eax, cpu.ecx, cpu.edx, cpu.esp), (SHAPE, SHAPE, 0x77, STACK + 0x18));
        assert_eq!((g.u32(SHAPE).unwrap(), g.u32(SHAPE + 0x14).unwrap(), g.u32(SHAPE + 8).unwrap()), (POLYGON_VTABLE, 3, 0x77));
    }

    /// An unaligned shape is built where retail's unaligned stores put it.
    #[test]
    fn an_unaligned_shape_is_built() {
        let (mut cpu, mut g) = call(SHAPE + 1);
        assert_eq!(answer(&mut cpu, &mut g).unwrap(), (RETURN, Ok(3)));
        assert_eq!((g.u32(SHAPE + 1).unwrap(), g.u32(SHAPE + 1 + 0x14).unwrap()), (POLYGON_VTABLE, 3));
    }

    /// A shape over the builder's own frame, or one whose stores leave
    /// mapped memory: the empty shape, the frame popped.
    #[test]
    fn calls_with_no_retail_answer_get_the_empty_shape() {
        for (shape, why) in [(STACK - 0x10, Refusal::Frame), (0x0001_fff0, Refusal::Unwritable)] {
            let (mut cpu, mut g) = call(shape);
            assert_eq!(answer(&mut cpu, &mut g).unwrap(), (RETURN, Err(why)));
            assert_eq!((cpu.eax, cpu.esp), (shape, STACK + 0x18), "{why:?}");
            assert_eq!(g.u32(shape).unwrap(), EMPTY_VTABLE, "{why:?}");
            assert_eq!((g.u16(shape + 6).unwrap(), g.u32(shape + 8).unwrap()), (1, 0), "{why:?}");
        }
        let (mut cpu, mut g) = call(SHAPE);
        g.set_u32(BSP + BSP_VERTICES, 0x0f00_0000).unwrap();
        assert_eq!(answer(&mut cpu, &mut g).unwrap(), (RETURN, Err(Refusal::Fault)));
        assert_eq!(g.u32(SHAPE).unwrap(), EMPTY_VTABLE);
    }

    #[test]
    fn the_frame_runs_from_below_the_saves_to_the_last_argument() {
        assert!(!in_frame(STACK, STACK - 0x1c));
        assert!(in_frame(STACK, STACK - 0x18));
        assert!(in_frame(STACK, STACK + 0x14));
        assert!(!in_frame(STACK, STACK + 0x18));
    }
}
