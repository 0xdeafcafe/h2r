//! Agent `vt[+0x10]` inside an island pair pass. Child collidables are live
//! across calls, including their parent links. A list takes its count and
//! agent array once, but reads each child shape when it reaches that child.

use super::{Callee, GuestMemory, R, Want};
use sim_havok::convex::{self, Full};
use sim_havok::sphere;

const LIST: u32 = 0x002e_da30;
const WRAPPER: u32 = 0x002e_6690;
const EMPTY: u32 = 0x002e_d7f0;
/// The BV-tree agent's process call (docs/engine/sim-havok/havok-level-agents.md,
/// "The BV-tree agent").
const TREE: u32 = crate::havok_level_agents::tree::PROCESS;

/// Reversed process methods call their direct counterpart with B first,
/// then XOR the four sign bits of each newly appended normal. The wrapper
/// at 0x2e6950 inlines the direct method's child dispatch.
fn reversed(target: u32) -> Option<u32> {
    Some(match target {
        0x002e_6950 => WRAPPER,
        0x002e_79d0 => 0x002e_6e90,
        0x002e_8da0 => 0x002e_7dc0,
        0x002e_b990 => 0x002e_a410,
        0x002e_c940 => 0x002e_bc80,
        0x002e_d460 => 0x002e_cc80,
        0x002e_df90 => LIST,
        0x002f_0da0 => 0x002f_0100,
        0x002f_1a50 => 0x002f_1080,
        0x002f_27a0 => 0x002f_1b80,
        0x002f_7a10 => 0x002f_4440,
        0x002f_88a0 => 0x002f_7c40,
        0x002f_94a0 => 0x002f_90a0,
        0x002f_aa60 => 0x002f_a2f0,
        0x002f_b910 => 0x002f_b150,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
enum Work {
    Call { agent: u32, a: u32, b: u32, top: u32 },
    List { shapes: u32, agents: u32, index: u32, count: u32, a: u32, b: u32 },
    Reverse { first: u32 },
    /// After the BV-tree agent's child-list update: its children, then the
    /// closing marker.
    TreeChildren { agent: u32, a: u32, b: u32, top: u32 },
    /// One child of a BV-tree agent: its shape from the container.
    TreeChild(TreeChild),
    TreeEnd,
}

/// A BV-tree child: its entry in the agent's array, the array's end, the
/// pair and the container whose `vt[+0x34]` gives the child's shape.
#[derive(Clone, Copy, Debug)]
struct TreeChild {
    at: u32,
    end: u32,
    a: u32,
    b: u32,
    top: u32,
    container: u32,
}

/// A BV-tree agent's frame below `top`: the collidable `{shape, key,
/// motion, parent}` its children get, and the 256-byte buffer the
/// container builds a child shape in, the frame's lowest byte.
fn tree_frame(top: u32) -> (u32, u32) {
    let top = top & !15;
    (top.wrapping_sub(0x10), top.wrapping_sub(0x110))
}

#[derive(Clone, Debug)]
pub(super) struct Dispatch {
    block: u32,
    work: Vec<Work>,
    adding: Option<(u32, u32)>,
    /// A BV-tree child whose shape call is out: its eax is the shape.
    shape: Option<TreeChild>,
}

impl Dispatch {
    pub(super) fn new(block: u32) -> Self {
        Self { block, work: Vec::new(), adding: None, shape: None }
    }

    pub(super) fn begin(&mut self, agent: u32, a: u32, b: u32) {
        debug_assert!(self.work.is_empty());
        self.work.push(Work::Call { agent, a, b, top: self.block });
    }

    pub(super) fn has_work(&self) -> bool {
        !self.work.is_empty()
    }

    /// The eax of the call [`Dispatch::advance`] last returned: a sphere's new
    /// point's handle, or a BV-tree child's shape, which the child's agent
    /// then takes in the collidable (the next child queued first, so the
    /// agent runs before it).
    pub(super) fn complete(&mut self, m: &mut dyn GuestMemory, handle: u32, eax: u32) -> R<()> {
        if let Some((agent, point)) = self.adding.take() {
            crate::havok_agent::sphere_added(m, agent, handle, point, eax as u16)?;
        }
        if let Some(c) = self.shape.take() {
            let (collidable, buffer) = tree_frame(c.top);
            m.set_u32(collidable, eax)?;
            let key = m.u32(c.at)?;
            m.set_u32(collidable.wrapping_add(4), key)?;
            let agent = m.u32(c.at.wrapping_add(8))?;
            let next = c.at.wrapping_add(crate::havok_level_agents::children::CHILD_BYTES);
            if next != c.end {
                self.work.push(Work::TreeChild(TreeChild { at: next, ..c }));
            }
            self.work.push(Work::Call { agent, a: c.a, b: collidable, top: buffer });
        }
        Ok(())
    }

    /// Run to the next leaf. A return from a child resumes the list or
    /// reversed method that invoked it before the pair pass sees its points.
    pub(super) fn advance(&mut self, m: &mut dyn GuestMemory, input: u32, handle: u32) -> R<Option<Want>> {
        while let Some(work) = self.work.pop() {
            match work {
                Work::Call { agent, mut a, mut b, top } => {
                    let table = m.u32(agent)?;
                    let mut target = m.u32(table.wrapping_add(0x10))?;
                    if let Some(direct) = reversed(target) {
                        let first = m.u32(m.u32(handle)?.wrapping_add(4))?;
                        self.work.push(Work::Reverse { first });
                        std::mem::swap(&mut a, &mut b);
                        target = direct;
                    }
                    match target {
                        // 0x2ed7f0 is exactly ret 0x10. Both the phantom and
                        // shared empty agent use it, even with no manager.
                        EMPTY => continue,
                        // The whole convex call. A decline leaves memory as
                        // it was and takes the guest call below.
                        convex::PROCESS
                            if crate::havok_agent::convex_pair(
                                m,
                                Full { agent, a, b, input, collector: handle, esp: top.wrapping_sub(0x14) },
                            )? =>
                        {
                            continue;
                        }
                        sphere::COLLIDE => {
                            let args = Full { agent, a, b, input, collector: handle, esp: top.wrapping_sub(0x14) };
                            if let Some(point) = crate::havok_agent::sphere_pair(m, args)? {
                                let manager = m.u32(agent.wrapping_add(8))?;
                                let target = m.u32(m.u32(manager)?.wrapping_add(4))?;
                                let mut call = Want::new(Callee::ContactAdd).ecx(manager).args(&[a, b, input, point]).at(target);
                                call.below_block = self.block.wrapping_sub(top);
                                self.adding = Some((agent, point));
                                return Ok(Some(call));
                            }
                        }
                        LIST | WRAPPER => {
                            let child = (top & !3).wrapping_sub(16);
                            let shape = m.u32(a)?;
                            let motion = m.u32(a.wrapping_add(8))?;
                            let agents = m.u32(agent.wrapping_add(0xc))?;
                            m.set_u32(child.wrapping_add(8), motion)?;
                            m.set_u32(child.wrapping_add(0xc), a)?;
                            if target == WRAPPER {
                                let shape = m.u32(shape.wrapping_add(0xc))?;
                                let key = m.u32(a.wrapping_add(4))?;
                                m.set_u32(child, shape)?;
                                m.set_u32(child.wrapping_add(4), key)?;
                                self.work.push(Work::Call { agent: agents, a: child, b, top: child });
                            } else {
                                let count = m.u32(agent.wrapping_add(0x10))?;
                                if (count as i32) > 0 {
                                    self.work.push(Work::List {
                                        shapes: shape.wrapping_add(0xc),
                                        agents,
                                        index: 0,
                                        count,
                                        a: child,
                                        b,
                                    });
                                }
                            }
                        }
                        // The BV-tree agent `0x2ea410`: its child-list update
                        // `0x2e96a0` (an entry of its own), then each child's
                        // shape and agent in turn ([`Work::TreeChildren`]).
                        TREE => {
                            crate::havok_level_agents::tree::marker(m, crate::havok_level_agents::tree::TAG_ENTRY)?;
                            self.work.push(Work::TreeChildren { agent, a, b, top });
                            let update = crate::havok_level_agents::children::UPDATE;
                            let create = crate::havok_level_agents::children::CREATE;
                            let mut call = Want::new(Callee::AgentCollide).ecx(agent).args(&[a, b, input, create]).at(update);
                            call.below_block = self.block.wrapping_sub(top);
                            return Ok(Some(call));
                        }
                        _ => {
                            let mut call = Want::new(Callee::AgentCollide).ecx(agent).args(&[a, b, input, handle]).at(target);
                            call.below_block = self.block.wrapping_sub(top);
                            return Ok(Some(call));
                        }
                    }
                }
                Work::List { shapes, agents, index, count, a, b } => {
                    let shape = m.u32(m.u32(shapes)?.wrapping_add(index.wrapping_mul(8)))?;
                    m.set_u32(a, shape)?;
                    m.set_u32(a.wrapping_add(4), index)?;
                    let agent = m.u32(agents.wrapping_add(index.wrapping_mul(4)))?;
                    if index + 1 < count {
                        self.work.push(Work::List { shapes, agents, index: index + 1, count, a, b });
                    }
                    self.work.push(Work::Call { agent, a, b, top: a });
                }
                Work::TreeChildren { agent, a, b, top } => {
                    let count = m.u32(agent.wrapping_add(0x10))?;
                    let data = m.u32(agent.wrapping_add(0xc))?;
                    let end = data.wrapping_add(count.wrapping_mul(crate::havok_level_agents::children::CHILD_BYTES));
                    let motion = m.u32(b.wrapping_add(8))?;
                    let (collidable, _) = tree_frame(top);
                    m.set_u32(collidable.wrapping_add(8), motion)?;
                    m.set_u32(collidable.wrapping_add(0xc), b)?;
                    crate::havok_level_agents::tree::marker(m, crate::havok_level_agents::tree::TAG_CHILDREN)?;
                    let container = m.u32(m.u32(b)?.wrapping_add(0xc))?;
                    self.work.push(Work::TreeEnd);
                    if data != end {
                        self.work.push(Work::TreeChild(TreeChild { at: data, end, a, b, top, container }));
                    }
                }
                Work::TreeChild(c) => {
                    let key = m.u32(c.at)?;
                    let (_, buffer) = tree_frame(c.top);
                    let target = m.u32(m.u32(c.container)?.wrapping_add(0x34))?;
                    self.shape = Some(c);
                    let mut call = Want::new(Callee::Aabb).ecx(c.container).args(&[key, buffer]).at(target);
                    call.below_block = self.block.wrapping_sub(buffer);
                    return Ok(Some(call));
                }
                Work::TreeEnd => {
                    crate::havok_level_agents::tree::marker(m, crate::havok_level_agents::tree::TAG_EXIT)?;
                }
                Work::Reverse { first } => {
                    let array = m.u32(handle)?;
                    let end = m.i32(array.wrapping_add(4))?;
                    let points = m.u32(array)?;
                    for i in first as i32..end {
                        let normal = points.wrapping_add((i as u32).wrapping_mul(0x30)).wrapping_add(0x10);
                        let mut bits = [0u8; 16];
                        m.read(normal, &mut bits)?;
                        // xorps [0x4124a0] flips w as well, preserving NaN payloads.
                        for byte in bits.iter_mut().skip(3).step_by(4) {
                            *byte ^= 0x80;
                        }
                        m.write(normal, &bits)?;
                    }
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn list_preserves_the_parent_chain_and_reverses_only_appended_points() {
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x8000);
        let (list, a, b, input, handle, array) = (0x1000, 0x1100, 0x1200, 0x1300, 0x1400, 0x1500);
        let (wrapper, empty, leaf) = (0x1600, 0x1700, 0x1800);
        for (agent, method) in [(list, 0x002e_df90), (wrapper, WRAPPER), (empty, EMPTY), (leaf, 0x002f_a2f0)] {
            m.put_u32(agent, agent + 0x40).put_u32(agent + 0x50, method);
        }
        m.put_u32(list + 12, 0x2000).put_u32(list + 16, 3);
        m.put_u32(0x2000, wrapper).put_u32(0x2004, empty).put_u32(0x2008, leaf);
        m.put_u32(b, 0x2200).put_u32(b + 8, 0x2300).put_u32(0x220c, 0x2400);
        m.put_u32(0x2400, 0x2500).put_u32(0x250c, 0x2600).put_u32(wrapper + 12, leaf);
        m.put_u32(handle, array).put_u32(array, 0x3000).put_u32(array + 4, 1);

        let mut dispatch = Dispatch::new(0x8000);
        dispatch.begin(list, a, b);
        let w = dispatch.advance(&mut m, input, handle).unwrap().unwrap();
        assert_eq!((w.target, w.ecx, w.args.clone()), (0x002f_a2f0, Some(leaf), vec![0x7fe0, a, input, handle]));
        assert_eq!(w.guest_call_reserving(0x100).esp(0x8100) + 0x14, 0x7fe0);
        for (addr, value) in [(0x7fe0, 0x2600), (0x7fe4, 0), (0x7fe8, 0x2300), (0x7fec, 0x7ff0), (0x7ffc, b)] {
            assert_eq!(m.u32(addr).unwrap(), value);
        }
        // The next child is read on return, not when the list is entered.
        m.put_u32(0x220c, 0x2700).put_u32(0x2710, 0x2800);
        m.put_u32(array + 4, 2);
        let w = dispatch.advance(&mut m, input, handle).unwrap().unwrap();
        assert_eq!(w.args, [0x7ff0, a, input, handle]);
        assert_eq!((m.u32(0x7ff0).unwrap(), m.u32(0x7ff4).unwrap()), (0x2800, 2));
        // Child grew the array and relocated the normals, including a NaN.
        m.put_u32(array, 0x4000).put_u32(array + 4, 3).put_u32(0x404c, 0x7fc0_1234);
        assert!(dispatch.advance(&mut m, input, handle).unwrap().is_none());
        assert_eq!(m.u32(0x4010).unwrap(), 0);
        assert_eq!(m.u32(0x404c).unwrap(), 0xffc0_1234);
        for i in 0..4 {
            assert_eq!(m.u32(0x4070 + 4 * i).unwrap(), 0x8000_0000);
        }
    }

    /// A separated convex pair is answered in the pass. With manifold
    /// points to retire through a manager whose removal is not Halo's,
    /// the model declines: nothing is written and the agent's own call
    /// goes to the guest.
    #[test]
    fn a_convex_pair_runs_in_the_pass_until_its_manager_is_not_halos() {
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x10000).map(0x450000, 0x20000);
        let (agent, a, b, input, handle) = (0x1000, 0x1100, 0x1200, 0x1300, 0x1400);
        let (motion_a, motion_b, manager) = (0x2000, 0x2100, 0x3000);
        m.put_u32(agent, agent + 0x40).put_u32(agent + 0x50, convex::PROCESS).put_u32(agent + 8, manager);
        m.put_u32(a + 8, motion_a).put_u32(b + 8, motion_b).put_u32(manager, manager + 0x40).put_u32(manager + 0x48, 0x0060_0f40);
        // The axis +x; A moves +1 along it, B stays; allowances 0.25 and 0.5.
        for (at, lanes) in [
            (agent + 0x20, [1.0, 0.0, 0.0, 2.0]),
            (motion_a, [0.0, 0.0, 0.0, 0.25]),
            (motion_a + 0x10, [1.0, 0.0, 0.0, 0.0]),
            (motion_b, [5.0, 0.0, 0.0, 0.5]),
            (motion_b + 0x10, [5.0, 0.0, 0.0, 0.0]),
        ] {
            for (i, v) in lanes.into_iter().enumerate() {
                m.put_f32(at + 4 * i as u32, v);
            }
        }
        // The block sits above the agent: the call drops the 64 KiB of dead stack below its esp.
        let mut dispatch = Dispatch::new(0x4_0000);
        dispatch.begin(agent, a, b);
        assert!(dispatch.advance(&mut m, input, handle).unwrap().is_none());
        // Reach (0.5 + 0.25) + (0 - 1) = -0.25: the bound grows to 2.25.
        assert_eq!(m.u32(agent + 0x2c).unwrap(), 2.25f32.to_bits());

        m.put_f32(agent + 0x2c, 2.0).put_u32(agent + 0x18, 1);
        dispatch.begin(agent, a, b);
        let w = dispatch.advance(&mut m, input, handle).unwrap().unwrap();
        assert_eq!((w.callee, w.target, w.ecx), (Callee::AgentCollide, convex::PROCESS, Some(agent)));
        assert_eq!(w.args, [a, b, input, handle]);
        assert_eq!((m.u32(agent + 0x2c).unwrap(), m.u32(agent + 0x18).unwrap()), (2.0f32.to_bits(), 1));
        assert!(!dispatch.has_work());
    }

    #[test]
    fn adaptive_pair_with_empty_agent_updates_its_manager_inline() {
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x8000).map(0x480000, 0x1000);
        let (island, world, pair, input, agent, manager) = (0x1000, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000);
        m.put_u32(island + super::super::I_WORLD, world)
            .put_u32(island + super::super::I_PAIRS, pair)
            .put_u32(island + super::super::I_PAIR_COUNT, 1)
            .put_u32(world + super::super::W_COLLIDE_INPUT, input);
        m.put_u32(pair, 0x2210).put_u32(pair + 4, 0x2310).put_u32(pair + 8, agent).put_u32(pair + 12, u32::MAX);
        m.put_u32(agent, agent + 0x40).put_u32(agent + 0x50, EMPTY).put_u32(agent + 8, manager);
        m.put_u32(manager, manager + 0x40).put_u32(manager + 0x4c, sim_havok::halo::process::PROCESS).put_u32(manager + 12, 5);
        m.put_u32(super::super::LIFO, 0x6500).put_u32(0x6508, 0x7000).put_u32(0x650c, 0x1000).put_u32(0x6514, 0x6800);
        for (adaptive, timer) in [(false, 5), (true, 4)] {
            let mut pairs = super::super::Pairs::new(0x8000, island, input, adaptive);
            assert_eq!(pairs.advance(&mut m, 0).unwrap(), super::super::PairStep::Done);
            assert_eq!(m.u32(manager + 12).unwrap(), timer);
            assert_eq!(m.u32(0x6508).unwrap(), 0x7000);
        }
    }

    #[test]
    fn external_contact_listeners_share_the_event_and_walk_in_reverse() {
        use sim_havok::halo::process::{Action, PROCESS};
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x8000);
        let (manager, a, b, world, handle, frame) = (0x1000, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000);
        m.put_u32(manager, manager + 0x40)
            .put_u32(manager + 0x4c, PROCESS)
            .put_u32(manager + 8, world)
            .put_u32(manager + 12, 1)
            .put_u32(a + 0x20, a + 0x100)
            .put_u32(b + 0x20, b + 0x100)
            .put_u32(handle, handle + 0x100);
        m.put_u32(world + 0xb4, 0x7000).put_u32(world + 0xb8, 3);
        m.put_u32(0x7008, 0x7100).put_u32(0x7000, 0x7200);
        m.put_u32(0x7100, 0x7300).put_u32(0x7200, 0x7300).put_u32(0x7308, 0x101010);
        let mut progress = None;
        let mut advance =
            |m: &mut FakeGuest| crate::havok_agent::process_points(m, &mut progress, manager, a, b, handle, frame).unwrap();
        for (listener, entity) in [(0x7100, 0), (0x7200, 0x1234)] {
            let Action::Listener { target, listener: actual, event } = advance(&mut m) else { panic!("missing listener") };
            assert_eq!((target, actual, event), (0x101010, listener, frame));
            for (i, value) in [manager, a, b, handle, entity].into_iter().enumerate() {
                assert_eq!(m.u32(frame + 4 * i as u32).unwrap(), value);
            }
            m.put_u32(frame + 16, 0x1234);
        }
        assert!(matches!(advance(&mut m), Action::Done));
        assert_eq!((m.u32(world + 0xb8).unwrap(), m.u32(0x7004).unwrap()), (2, 0x7100));
    }

    #[test]
    fn a_sphere_after_an_external_child_takes_its_own_add_call() {
        use super::super::{PairStep, Pairs};
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x9000).map(0x450000, 0x20000).map(0x480000, 0x1000);
        let (island, pair, a, b, input, list, leaf, sphere, manager) =
            (0x1000, 0x1200, 0x1400, 0x1600, 0x1800, 0x2000, 0x2100, 0x2200, 0x2400);
        m.put_u32(island + super::super::I_PAIRS, pair).put_u32(island + super::super::I_PAIR_COUNT, 1);
        m.put_u32(pair, a + 16).put_u32(pair + 4, b + 16).put_u32(pair + 8, list);
        for (agent, method) in [(list, LIST), (leaf, 0x002f_a2f0), (sphere, sphere::COLLIDE)] {
            m.put_u32(agent, agent + 0x40).put_u32(agent + 0x50, method).put_u32(agent + 8, manager);
        }
        m.put_u32(list + 12, 0x3000).put_u32(list + 16, 2).put_u32(0x3000, leaf).put_u32(0x3004, sphere);
        m.put_u32(a, 0x3100).put_u32(0x310c, 0x3200).put_u32(0x3208, 0x3300).put_u32(a + 8, 0x3500);
        m.put_u32(b, 0x3400).put_u32(b + 8, 0x3600).put_f32(0x330c, 0.5).put_f32(0x340c, 0.5);
        m.put_f32(0x0045_dbbc, 0.5).put_f32(0x0046_1ea0, 1.0);
        m.put_u32(manager, 0x4000).put_u32(0x4004, 0x318c10).put_u32(0x400c, sim_havok::halo::process::PROCESS);
        m.put_u32(manager + 12, 2).put_u32(manager + 0x30, 0x4100).put_u32(manager + 0x44, 0x4200);
        m.put_u32(super::super::LIFO, 0x6500).put_u32(0x6508, 0x7000).put_u32(0x650c, 0x1000).put_u32(0x6514, 0x6800);
        for (id, timer) in [(u32::MAX, 2), (0xace0_0007, 1)] {
            m.put_u32(sphere + 12, 0xbeef_ffff);
            let mut pairs = Pairs::new(0x9000, island, input, false);
            let PairStep::Call(call) = pairs.advance(&mut m, 0).unwrap() else { panic!("missing leaf") };
            assert_eq!((call.callee, call.ecx), (Callee::AgentCollide, Some(leaf)));
            assert!(pairs.next_sibling(&mut m).unwrap().is_none());
            let PairStep::Call(call) = pairs.advance(&mut m, 0xdead).unwrap() else { panic!("missing add") };
            assert_eq!((call.callee, call.ecx, call.target), (Callee::ContactAdd, Some(manager), 0x318c10));
            assert_eq!(call.args, [0x8ff0, b, input, 0x7000]);
            assert_eq!(m.u32(0x8ff0).unwrap(), 0x3300);
            assert_eq!(pairs.advance(&mut m, id).unwrap(), PairStep::Done);
            assert_eq!(m.u32(sphere + 12).unwrap(), 0xbeef_0000 | (id & 0xffff));
            assert_eq!(m.u32(manager + 12).unwrap(), timer);
        }
        assert_eq!(m.u16(0x7020).unwrap(), 7);
        assert_eq!(m.u32(0x420c).unwrap(), (-1.0f32).to_bits());
    }
    /// A BV-tree agent: its update is one call, then each child's shape
    /// call and, with the shape in the collidable, the child's own agent;
    /// the reversed tree swaps the bodies and flips what the children add.
    #[test]
    fn a_tree_updates_then_takes_each_child_shape_then_its_agent() {
        use crate::havok_level_agents::children::{CREATE, UPDATE};
        let mut m = FakeGuest::new();
        m.map(0x1000, 0x8000).map(0x0048_0000, 0x1000);
        let (tree, a, b, input, handle, array) = (0x1000, 0x1100, 0x1200, 0x1300, 0x1400, 0x1500);
        let (leaf, container) = (0x1800, 0x1900);
        m.put_u32(tree, tree + 0x40).put_u32(tree + 0x50, TREE);
        m.put_u32(leaf, leaf + 0x40).put_u32(leaf + 0x50, 0x002f_a2f0);
        m.put_u32(b, 0x2200).put_u32(b + 8, 0x2300).put_u32(0x220c, container);
        m.put_u32(container, 0x2a00).put_u32(0x2a34, 0x9034);
        m.put_u32(handle, array).put_u32(array, 0x3000);

        let mut dispatch = Dispatch::new(0x8000);
        dispatch.begin(tree, a, b);
        let w = dispatch.advance(&mut m, input, handle).unwrap().unwrap();
        assert_eq!((w.callee, w.target, w.ecx, w.args.clone()), (Callee::AgentCollide, UPDATE, Some(tree), vec![a, b, input, CREATE]));
        // The update kept two children.
        m.put_u32(tree + 0xc, 0x4000).put_u32(tree + 0x10, 2);
        m.put_u32(0x4000, 7).put_u32(0x4008, leaf).put_u32(0x400c, 8).put_u32(0x4014, leaf);
        let (collidable, buffer) = (0x7ff0, 0x7ef0);
        for key in [7, 8] {
            let w = dispatch.advance(&mut m, input, handle).unwrap().unwrap();
            assert_eq!((w.callee, w.target, w.ecx, w.args.clone()), (Callee::Aabb, 0x9034, Some(container), vec![key, buffer]));
            dispatch.complete(&mut m, handle, 0x8000 + key).unwrap();
            let w = dispatch.advance(&mut m, input, handle).unwrap().unwrap();
            assert_eq!((w.callee, w.target, w.ecx, w.args.clone()), (Callee::AgentCollide, 0x002f_a2f0, Some(leaf), vec![a, collidable, input, handle]));
            let words: Vec<u32> = (0..4).map(|i| m.u32(collidable + 4 * i).unwrap()).collect();
            assert_eq!(words, [0x8000 + key, key, 0x2300, b]);
        }
        assert!(dispatch.advance(&mut m, input, handle).unwrap().is_none());
        assert!(!dispatch.has_work());
    }
}
