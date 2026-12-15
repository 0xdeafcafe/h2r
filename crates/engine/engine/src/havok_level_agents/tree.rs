//! The BV-tree agent's process call `0x2ea410` (`vt[+0x10]` of
//! `0x412a98` and `0x412b08`; thiscall on the agent, `(A, B, input,
//! collector)`, `ret 0x10`; docs/engine/sim-havok/havok-level-agents.md,
//! "The BV-tree agent"):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | a timer record `0x412ac8` while the stream `[0x480154]` is below `[0x480158]` | [`marker`] |
//! | 2 | the child-list update `0x2e96a0(A, B, input, 0x2e90f0)` | [`children::update`] |
//! | 3 | the children's array and end read once; a timer record `0x412ab8`; the container `[[B] + 0xc]` | the same reads |
//! | 4 | each child: `container->vt[+0x34](key, buffer)`, then `child->vt[+0x10](A, {shape, key, [B + 8], B}, input, collector)` | guest calls |
//! | 5 | a timer record `0x4129fc` | [`marker`] |
//!
//! The island pair pass runs the same steps in `havok_passes::collide`
//! (`Work::TreeChildren`), with the update a guest call its own entry
//! answers and each child agent dispatched as the pass dispatches any.
use guest_layout::entry::{Cx, EntryFuture, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

use super::children::{self, Frame, CHILD_BYTES};
use crate::havok_timer::{stamp, HEAD as STREAM_HEAD};

pub const PROCESS: u32 = 0x002e_a410;
/// The tree's frame: the 256-byte child-shape buffer, then the
/// collidable.
const BUFFER: u32 = 0x000;
const COLLIDABLE: u32 = 0x100;
const FRAME_BYTES: u32 = 0x110;

type R<T> = Result<T, MemFault>;

/// The records' tags: the agent's entry, after the update, the exit.
pub const TAG_ENTRY: u32 = 0x0041_2ac8;
pub const TAG_CHILDREN: u32 = 0x0041_2ab8;
pub const TAG_EXIT: u32 = 0x0041_29fc;

/// A timer record `{tag, rdtsc}` while the stream is open
/// ([`crate::havok_timer::record`]); its time is stamped by the driver.
/// `true` when written.
pub fn marker(m: &mut dyn GuestMemory, tag: u32) -> R<bool> {
    crate::havok_timer::record(m, tag)
}

/// The typed entry at `0x2ea410`. eax is retail's: the low word of the exit
/// record's `rdtsc` when it is written, else the stream head it read.
pub fn entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let e = cx.entry();
        let agent = e.ecx;
        let (a, b, input, collector) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
        let f = Frame::below(e.esp, e.esp, FRAME_BYTES + 0x10);
        let (buffer, collidable) = (f.at(BUFFER), f.at(COLLIDABLE));
        cx.write(|m| marker(m, TAG_ENTRY))?;
        stamp(&cx)?;
        children::update(&cx, f.base, agent, a, b, input, children::CREATE).await?;
        let (mut at, end, container) = cx.write(|m| -> R<(u32, u32, u32)> {
            let count = m.u32(agent.wrapping_add(0x10))?;
            let data = m.u32(agent.wrapping_add(0xc))?;
            let motion = m.u32(b.wrapping_add(8))?;
            m.set_u32(collidable.wrapping_add(8), motion)?;
            m.set_u32(collidable.wrapping_add(0xc), b)?;
            marker(m, TAG_CHILDREN)?;
            let container = m.u32(m.u32(b)?.wrapping_add(0xc))?;
            Ok((data, data.wrapping_add(count.wrapping_mul(CHILD_BYTES)), container))
        })?;
        stamp(&cx)?;
        while at != end {
            let key = cx.read(|m| m.u32(at))?;
            let shape = children::vcall(&cx, f, container, 0x34, &[key, buffer]).await?;
            let child = cx.write(|m| -> R<u32> {
                m.set_u32(collidable, shape)?;
                let key = m.u32(at)?;
                m.set_u32(collidable.wrapping_add(4), key)?;
                m.u32(at.wrapping_add(8))
            })?;
            children::vcall(&cx, f, child, 0x10, &[a, collidable, input, collector]).await?;
            at = at.wrapping_add(CHILD_BYTES);
        }
        let (head, written) = cx.write(|m| -> R<(u32, bool)> { Ok((m.u32(STREAM_HEAD)?, marker(m, TAG_EXIT)?)) })?;
        let time = stamp(&cx)?;
        Ok(Ret::new(if written { time.unwrap_or(head) } else { head }, 0x10))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, GuestCall, Regs};
    use guest_layout::testing::FakeGuest;
    use crate::havok_timer::END as STREAM_END;

    /// With the cache on and the AABB unchanged, the update returns at
    /// once; the two children then get their shapes and their calls, in
    /// order, with the collidable `{shape, key, motion, B}`.
    #[test]
    fn each_child_gets_its_shape_then_its_call() {
        const ESP: u32 = 0x10_0000;
        let (agent, a, b, input, collector) = (0x2000, 0x2200, 0x2500, 0x2c00, 0x2d00);
        let (tree, container, shape_a) = (0x2600, 0x2900, 0x2300);
        let mut g = FakeGuest::new();
        g.map(ESP - 0x1_0000, 0x1_0010);
        for (i, v) in [0xdead_beef, a, b, input, collector].into_iter().enumerate() {
            g.put_u32(ESP + 4 * i as u32, v);
        }
        g.put_u32(STREAM_HEAD, 0x10).put_u32(STREAM_END, 0x10);
        g.put_u32(agent + 0xc, 0x3000).put_u32(agent + 0x10, 2);
        g.put_u32(0x3000, 7).put_u32(0x3008, 0x5004).put_u32(0x300c, 8).put_u32(0x3014, 0x5008);
        g.put_u32(0x5004, 0x5100).put_u32(0x5008, 0x5100).put_u32(0x5110, 0x9010);
        g.put_u32(a, shape_a).put_u32(a + 8, 0x2400).put_u32(shape_a, 0x2b00).put_u32(0x2b18, 0x9018);
        g.put_u32(b, tree).put_u32(b + 8, 0x2700).put_u32(tree + 0xc, container);
        g.put_u32(container, 0x2a00).put_u32(0x2a34, 0x9034);
        for t in [0x2420, 0x2720] {
            for c in 0..4u32 {
                g.put_f32(t + 20 * c, 1.0);
            }
        }
        g.put_f32(input + 8, 0.5).put_f32(0x0045_dbbc, 0.5).put_u8(0x0046_1f08, 1);
        for k in 0..4 {
            g.put_u32(0x0045_5940 + 4 * k, 0x7fff_ffff);
        }
        g.map(agent + 0x20, 0x20);
        let regs = Regs { ecx: agent, esp: ESP, ..Default::default() };
        let run = entry::testing::run(&entry, g, regs, |c: &GuestCall, m: &mut dyn GuestMemory| {
            let eax = match c.target {
                0x9034 => 0x8000 + c.args[0],
                0x9010 => {
                    let coll = c.args[1];
                    assert_eq!((c.args[0], c.args[2], c.args[3]), (a, input, collector));
                    let words: Vec<u32> = (0..4).map(|i| m.u32(coll + 4 * i).unwrap()).collect();
                    let key = words[1];
                    assert_eq!(words, [0x8000 + key, key, 0x2700, b]);
                    0
                }
                _ => 0,
            };
            Regs { eax, ..Default::default() }
        });
        assert_eq!(run.result, Ok(Ret::new(0x10, 0x10)));
        let calls: Vec<(u32, Option<u32>)> = run.calls.iter().map(|c| (c.target, c.ecx)).collect();
        assert_eq!(calls, [(0x9018, Some(shape_a)), (0x9034, Some(container)), (0x9010, Some(0x5004)), (0x9034, Some(container)), (0x9010, Some(0x5008))]);
    }
}
