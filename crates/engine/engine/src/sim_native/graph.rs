use super::*;
use crate::graph_clips::{element_at, inherited_graph};
use sim_tags::generated::layout::{Jmad, JmadAnimations as Clip, JmadDataResources};

pub const ENABLED: u32 = 0x0051_0c20;
const AFTER_GRAPH: u32 = 0x001d_da11;
const AFTER_FIRST: u32 = 0x001d_da4e;
const AFTER_LINK: u32 = 0x001d_da8d;
const PREFETCH: u32 = 0x0012_36f0;

/// Resolve an inherited graph, follow clip aliases and preload chained
/// resources. A cache request can call back into the scheduler; return to
/// its real guest continuation with the same caller frame.
pub fn resolve(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    for addr in [ENABLED, ENABLED + 1] {
        let on = g.u8(addr)?;
        c.eax = low(c.eax, on);
        test_byte(c, on);
        if on == 0 {
            return ret(g, c, 4);
        }
    }
    let saved = c.esi;
    push(c, g, saved)?;
    let handle = g.u32(at(c.esp, 8))?;
    c.esi = handle >> 16;
    sub_flags(c, c.esi, 0xffff, 16);
    if c.esi == 0xffff {
        c.esi = pop(c, g)?;
        return ret(g, c, 4);
    }
    c.eax = handle;
    let saved = c.edi;
    push(c, g, saved)?;
    c.edi = c.edx;
    let parent = handle as i16 as i32;
    if parent != -1 {
        push(c, g, AFTER_GRAPH)?;
        let saved = c.esi;
        push(c, g, saved)?;
        let graph = Jmad::at(c.edx);
        let count = g.u32(graph.addr_of(Jmad::INHERITANCE_COUNT))? as i32;
        c.eax = 0;
        c.eax = inherited_graph(|a| g.u32(a), graph, parent, count)?;
        c.esi = pop(c, g)?;
        pop(c, g)?;
        c.edi = c.eax;
    }
    c.eax = c.esi as i16 as u32;
    let first = element_at(|a| g.u32(a), c.edi, c.eax as u16)?;
    let alias = g.u16(Clip::LINKED_ANIMATION_A.at(first))? as i16;
    c.esi = if alias == -1 {
        first
    } else {
        element_at(|a| g.u32(a), c.edi, alias as u16)?
    };
    c.edx = c.edi;
    // 1dd840 receives the original index, even when the chain starts
    // from its alias. A live first request tail-jumps to the cache.
    push(c, g, AFTER_FIRST)?;
    c.eax = first;
    c.ecx = first;
    if request(c, g)? {
        return Ok(TransferAbi::jump(PREFETCH));
    }
    pop(c, g)?;
    for depth in 0.. {
        // Retail walks a link cycle forever. A resume into `1dd9d0`'s
        // text would stop the run unnamed (the lift leaves it out), so the
        // gap panics by name.
        assert!(depth < 256, "anim graph resolve: clip link chain deeper than 256");
        let next = g.u16(Clip::LINKED_ANIMATION_B.at(c.esi))?;
        sub_flags(c, u32::from(next), 0xffff, 16);
        if next == 0xffff {
            break;
        }
        c.eax = element_at(|a| g.u32(a), c.edi, next)?;
        c.ecx = c.eax;
        let link = c.ecx;
        if request(c, g)? {
            return call(c, g, PREFETCH, AFTER_LINK);
        }
        c.ecx = link;
        c.esi = link;
        // The original reloads the record and leaves its address in EAX.
        c.eax = link;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    ret(g, c, 4)
}

fn request(c: &mut CpuAbi, g: &impl Memory) -> std::result::Result<bool, GuestFault> {
    let resident = u32::from(g.u8(Clip::FLAGS.at(c.ecx))?) & 16;
    logic_flags(c, resident);
    if resident == 0 {
        return Ok(false);
    }
    let index = g.u32(Clip::RESOURCE_INDEX.at(c.ecx))?;
    c.ecx = g.u32(Jmad::DATA_RESOURCES.at(c.edi))?;
    c.eax = at(c.ecx, index.wrapping_mul(JmadDataResources::SIZE));
    let active = g.u8(JmadDataResources::LOAD_FLAG.at(c.eax))?;
    c.ecx = low(c.ecx, active);
    test_byte(c, active);
    if active != 0 {
        c.ecx = low(c.ecx, 1);
    }
    Ok(active != 0)
}
