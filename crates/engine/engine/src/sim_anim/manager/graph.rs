//! Graph elements, resource preloads, sampling views and named graph blocks.
use super::*;
use ::sim_anim::graph_resolve::{CLIP_BYTES, Preload};
use ::sim_anim::manager_channels::ClipRef;
use guest_layout::points::TAG_ENTRIES;
use crate::sim_native::{graph::ENABLED, sub_flags};
use crate::sim_physics::{arithmetic, byte, logic};

mod lookup;
mod overlay;
mod path;

pub use lookup::GraphNames;

pub const GUEST_CALLS: &[u32] = &[0x1dd9d0, 0x1dafc0, 0x1dd840, 0x1236f0, 0x1daea0, 0x1dd7c0, 0x1237e0];

pub(super) const BODIES: &[Body] = &[
    body!(0x1db170, 0x1dbc79, overlay::ACTION_SITES, overlay::action),
    body!(0x1dbc80, 0x1dc789, overlay::SITES, overlay::run),
    body!(0x2963f0, 0x296517, path::SITES, path::run),
    body!(0x1dafc0, 0x1dafee, &[], inherited_graph),
    body!(0x1dd840, 0x1dd875, &[], preload_resource),
    body!(0x1daff0, 0x1db06d, &[0x1db01d, 0x1db058], remap_view),
    body!(0x1daea0, 0x1daf26, &[0x1daf1f], element),
    body!(0x1dd4c0, 0x1dd560, &[], model_node_remap),
    body!(0x1dd560, 0x1dd5c3, &[], find_record),
    body!(0x1dd7c0, 0x1dd83e, &[0x1dd830], resource_data),
    body!(0x1dd9d0, 0x1ddab0, &[0x1dda11, 0x1dda4e, 0x1dda8d], preload),
    body!(0x1ddb40, 0x1ddb8e, &[0x1ddb60, 0x1ddb6a], sample_view),
];

/// Clip entries contain the resource and its alias/chain indices.
const CLIPS: u32 = 0x30;
const NO_INDEX: u16 = u16::MAX;

fn signed_word(value: u32) -> u32 {
    value as i16 as i32 as u32
}

fn clip_addr(c: &mut CpuAbi, base: u32, index: u32) -> u32 {
    arithmetic(c, index.wrapping_mul(CLIP_BYTES as u32), base, false)
}

/// Offset from `esp` at `1daea0` entry (from `bdbb7`) to `bd090`'s handle
/// argument: `bdb60`'s return slot is at `+0x18`, `bd090`'s `esp` before the
/// three pushed arguments at `+0x28`, and the handle at `[esp+0xfc]` there.
const BD090_HANDLE: u32 = 0x18 + 0x10 + 0xfc;

fn element(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    if pc == 0x1daea0 {
        // `bdb60` (node matrices) calls with `edx` the graph its manager's
        // channel handle (`[mgr]`) names. A graph that does not read means the
        // manager's channel was never set up (`1cafc0` leaves `-1`; zeros read
        // as handle 0, clip 0), so stop naming the manager and its words.
        if !logging::gap::panics() && g.u32(at(c.edx, 0x4c)).is_err() {
            let mgr = g.u32(at(c.esp, 0x10)).unwrap_or(0);
            let words: Vec<u32> = (0..10).map(|i| g.u32(at(mgr, i * 4)).unwrap_or(0xdead_dead)).collect();
            let graph = g.u32(at(mgr, 0x68)).unwrap_or(0xdead_dead);
            // At `1daea0` entry (called from `bdbb7`, `bdb60` having pushed
            // `ebx ebp esi edi` and the clip) `[esp+0x14]` is `bd090`'s saved
            // `ebx`, its object BODY, not a handle; `[esp+0x10]` is its
            // manager (`ebp` = body + movsx [body+0x12a]). The handle is
            // `bd090`'s argument at `[esp + BD090_HANDLE]`.
            let body_in_bd090 = g.u32(at(c.esp, 0x14)).unwrap_or(0);
            let handle = g.u32(at(c.esp, BD090_HANDLE)).unwrap_or(0);
            let owner = (|| -> Option<String> {
                let objects = g.u32(guest_layout::points::OBJECTS.base).ok()?;
                let slot = at(g.u32(at(objects, 0x44)).ok()?, (handle & 0xffff) * 12);
                let body = g.u32(at(slot, 8)).ok()?;
                let kind = g.u8(at(slot, 3)).ok()?;
                let size = g.u16(at(slot, 6)).ok()?;
                let offset = g.u16(at(body, 0x12a)).ok()?;
                let flags = g.u32(at(body, 4)).ok()?;
                let def = g.u32(body).ok()?;
                Some(format!(
                    "object {handle:#x} kind {kind} slot body {body:#x} vs bd090 body {body_in_bd090:#x} size {size:#x} def {def:#x} flags {flags:#x} +12a {offset:#x} (manager at body {:+#x})",
                    mgr.wrapping_sub(body) as i32
                ))
            })()
            .unwrap_or_else(|| format!("object {handle:#x} unreadable"));
            // The object has no usable animation graph: answer as the
            // no-clip path does (eax 0, ret 4) and skip this node update.
            logging::gap!(
                (),
                "anim 1daea0 from bdb60: graph {:#x} does not read; manager {mgr:#x} words 0..0x28 {words:x?}, +68 {graph:#x}, esi {:#x}; {owner}",
                c.edx,
                c.esi
            );
            c.ecx = u32::from(NO_INDEX);
            c.eax = 0;
            sub_flags(c, c.ecx, u32::from(NO_INDEX), 16);
            return g.ret(c, 4);
        }
        c.ecx = g.u32(at(c.esp, 4))? >> 16;
        c.eax = 0;
        sub_flags(c, c.ecx, u32::from(NO_INDEX), 16);
        if c.ecx as u16 == NO_INDEX {
            return g.ret(c, 4);
        }
        push(c, g, c.ebx)?;
        c.ebx = g.u32(at(c.esp, 8))?;
        push(c, g, c.esi)?;
        let inherited = c.ebx as u16 != NO_INDEX;
        let graph = if inherited {
            c.esi = g.u32(at(c.edx, 0x4c))?;
            c.eax = signed_word(c.ebx);
            push(c, g, c.edi)?;
            c.edi = 0;
            if (c.eax as i32) < (c.esi as i32) {
                let parents = g.u32(at(c.edx, 0x50))?;
                let handle = g.u32(at(at(parents, c.eax << 5), 4))?;
                if handle != u32::MAX {
                    let tags = g.u32(TAG_ENTRIES.base)?;
                    c.edi = g.u32(at(at(tags, (handle & 0xffff) << 4), 8))?;
                }
            }
            c.edi
        } else {
            c.edx
        };
        c.eax = signed_word(c.ecx);
        c.ecx = g.u32(at(graph, CLIPS))?;
        c.eax = clip_addr(c, c.ecx, c.eax);
        c.esi = c.eax;
        if inherited {
            c.edi = pop(c, g)?;
        }
        logic(c, c.esi, 1 << 31);
        if c.esi != 0 {
            push(c, g, c.ebx)?;
            return g.call(c, 0x1dd9d0, 0x1daf1f);
        }
    }
    c.eax = c.esi;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

/// Walk aliases and preload a clip's dependent resources. After a cache
/// call the guest reads the link again, since that call can change it.
fn preload(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    if pc == 0x1dd9d0 {
        for addr in [ENABLED, ENABLED + 1] {
            let gate = g.u8(addr)?;
            c.eax = byte(c.eax, gate);
            logic(c, u32::from(gate), 0x80);
            if gate == 0 {
                return g.ret(c, 4);
            }
        }
        push(c, g, c.esi)?;
        c.esi = g.u32(at(c.esp, 8))? >> 16;
        sub_flags(c, c.esi, u32::from(NO_INDEX), 16);
        if c.esi as u16 == NO_INDEX {
            c.esi = pop(c, g)?;
            return g.ret(c, 4);
        }
        c.eax = g.u32(at(c.esp, 8))?;
        sub_flags(c, c.eax, u32::from(NO_INDEX), 16);
        push(c, g, c.edi)?;
        c.edi = c.edx;
        if c.eax as u16 != NO_INDEX {
            c.ecx = signed_word(c.eax);
            return g.call(c, 0x1dafc0, 0x1dda11);
        }
    }
    if matches!(pc, 0x1dd9d0 | 0x1dda11) {
        if pc == 0x1dda11 {
            // `1dafc0` answered 0: the slot names no parent graph that is
            // loaded (a converted graph carries no inheritance list). Retail
            // reads `[0 + 0x30]` and faults. The clip's resources are not
            // preloaded and the object carries on without that animation.
            if c.eax == 0 {
                logging::gap!(
                    (),
                    "anim 1dd9d0: a clip names a parent graph that is not there (graph {:#x}, key {:#x}); its animation is skipped",
                    c.edx,
                    g.u32(at(c.esp, 12)).unwrap_or(0)
                );
                return preload_return(c, g);
            }
            c.edi = c.eax;
        }
        c.eax = signed_word(c.esi);
        c.ecx = 0;
        if c.eax != u32::MAX {
            c.edx = g.u32(at(c.edi, CLIPS))?;
            c.ecx = clip_addr(c, c.edx, c.eax);
        }
        c.esi = c.ecx;
        let alias = g.u16(at(c.ecx, 48))?;
        c.ecx = (c.ecx & 0xffff_0000) | u32::from(alias);
        sub_flags(c, c.ecx, u32::from(NO_INDEX), 16);
        if alias != NO_INDEX {
            c.edx = g.u32(at(c.edi, CLIPS))?;
            c.ecx = clip_addr(c, c.edx, signed_word(c.ecx));
            c.esi = c.ecx;
        }
        // The first request receives the original index in EAX, even if
        // subsequent links start from the alias in ESI.
        c.edx = c.edi;
        return g.call(c, 0x1dd840, 0x1dda4e);
    }

    let mut reload_link = pc == 0x1dda8d;
    if let Some(boundary) = preload_table(c, g, reload_link) {
        return boundary;
    }
    // Bound the ordered walk when a malformed link creates a cycle.
    for _ in 0..=u16::MAX {
        if reload_link {
            let next = g.u16(at(c.esi, 50))?;
            c.eax = signed_word(u32::from(next));
            c.ecx = 0;
            if next != NO_INDEX {
                c.ecx = g.u32(at(c.edi, CLIPS))?;
                c.eax = clip_addr(c, c.ecx, c.eax);
                c.ecx = c.eax;
            }
            c.esi = c.ecx;
        }
        let next = g.u16(at(c.esi, 50))?;
        sub_flags(c, u32::from(next), u32::from(NO_INDEX), 16);
        if next == NO_INDEX {
            return preload_return(c, g);
        }
        c.ecx = g.u32(at(c.edi, CLIPS))?;
        c.eax = clip_addr(c, c.ecx, signed_word(u32::from(next)));
        c.ecx = c.eax;
        if g.u8(at(c.ecx, 22))? & 16 != 0 {
            let index = g.u32(at(c.ecx, 36))?;
            c.ecx = g.u32(at(c.edi, 176))?;
            c.eax = at(c.ecx, index.wrapping_mul(20));
            let active = g.u8(at(c.eax, 16))?;
            c.ecx = byte(c.ecx, active);
            logic(c, u32::from(active), 0x80);
            if active != 0 {
                c.ecx = byte(c.ecx, 1);
                return g.call(c, 0x1236f0, 0x1dda8d);
            }
        }
        reload_link = true;
    }
    Err(bad(pc))
}

/// Compute one span between guest callbacks from the graph's decoded links.
/// Populate the crossing registers and flags only after the walk succeeds,
/// so an ineligible block can take the ordered path from the same frame.
fn preload_table(
    c: &mut CpuAbi, g: &mut Bus<'_>, reload: bool,
) -> Option<sim_native::Result> {
    let (base, start, table) = lookup::dependencies(g, c.edi, c.esi)?;
    let clip_address = |index: usize| base + (index * CLIP_BYTES) as u32;
    let mut resources = 0;
    let boundary = table.preload(start, reload, |index| {
        resources = g.u32(at(c.edi, 176)).ok()?;
        g.u8(at(at(resources, index.wrapping_mul(20)), 16)).ok()
    })?;
    Some(match boundary {
        Preload::End { clip } => {
            if reload || clip != start {
                c.eax = clip_address(clip);
                c.ecx = c.eax;
            }
            sub_flags(c, u32::from(NO_INDEX), u32::from(NO_INDEX), 16);
            preload_return(c, g)
        }
        Preload::Request { from, resource, active } => {
            c.esi = clip_address(from);
            c.eax = at(resources, resource.wrapping_mul(20));
            c.ecx = byte(resources, 1);
            logic(c, u32::from(active), 0x80);
            g.call(c, 0x1236f0, 0x1dda8d)
        }
    })
}

fn preload_return(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 4)
}

fn inherited_graph(c: &mut CpuAbi, g: &mut Bus<'_>, _: u32) -> sim_native::Result {
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.edx, 0x4c))?;
    c.eax = 0;
    sub_flags(c, c.ecx, c.esi, 32);
    if (c.ecx as i32) < (c.esi as i32) {
        c.esi = g.u32(at(c.edx, 0x50))?;
        let row = at(c.esi, c.ecx << 5);
        let tag = g.u32(at(row, 4))?;
        c.ecx = tag;
        sub_flags(c, tag, u32::MAX, 32);
        if tag != u32::MAX {
            let tags = g.u32(TAG_ENTRIES.base)?;
            let offset = (tag & 0xffff) << 4;
            c.ecx = offset;
            logic(c, offset, 1 << 31);
            c.eflags_defined &= !0x800;
            c.eax = g.u32(at(at(tags, offset), 8))?;
        }
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

fn preload_resource(c: &mut CpuAbi, g: &mut Bus<'_>, _: u32) -> sim_native::Result {
    c.ecx = 0;
    if c.eax != u32::MAX {
        let clips = g.u32(at(c.edx, CLIPS))?;
        c.eax = clip_addr(c, clips, c.eax);
        c.ecx = c.eax;
    }
    let external = g.u8(at(c.ecx, 22))? & 16;
    logic(c, u32::from(external), 0x80);
    if external != 0 {
        let index = g.u32(at(c.ecx, 36))?;
        c.ecx = g.u32(at(c.edx, 176))?;
        c.eax = at(c.ecx, index.wrapping_mul(20));
        let active = g.u8(at(c.eax, 16))?;
        c.ecx = byte(c.ecx, active);
        logic(c, u32::from(active), 0x80);
        if active != 0 {
            c.ecx = byte(c.ecx, 1);
            return Ok(TransferAbi::jump(0x1236f0));
        }
    }
    g.ret(c, 0)
}

/// A graph's inherited node remap is usable only when both tables exist.
fn remap_view(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    let mut restore_table_register = true;
    let mut restore_clip_register = true;
    match pc {
        0x1daff0 => {
            let clip = ClipRef(g.u32(at(c.esp, 4))?);
            push(c, g, c.ebp)?;
            c.eax = u32::from(clip.index());
            c.ebp = 0;
            logic(c, 0, 1 << 31);
            sub_flags(c, c.eax, u32::from(NO_INDEX), 16);
            if clip.is_bound() {
                push(c, g, c.ebx)?;
                c.ebx = g.u32(at(c.esp, 12))?;
                let slot = ClipRef(c.ebx).slot() as i16;
                logic(c, u32::from(slot as u16), 0x8000);
                if slot >= 0 {
                    c.eax = g.u32(at(c.edi, 0x4c))?;
                    push(c, g, c.esi)?;
                    c.esi = slot as u32;
                    sub_flags(c, c.esi, c.eax, 32);
                    if (c.esi as i32) < (c.eax as i32) {
                        push(c, g, c.ebx)?;
                        c.edx = c.edi;
                        return g.call(c, 0x1dd9d0, 0x1db01d);
                    }
                } else {
                    restore_table_register = false;
                }
            } else {
                restore_table_register = false;
                restore_clip_register = false;
            }
        }
        0x1db01d => {
            let table = g.u32(at(c.edi, 0x50))?;
            c.esi = arithmetic(c, c.esi << 5, table, false);
            c.eax = c.esi;
            c.ecx = g.u32(at(c.eax, 4))?;
            sub_flags(c, c.ecx, u32::MAX, 32);
            if c.ecx != u32::MAX {
                let mut complete = true;
                for offset in [0x10, 8, 0x14, 0xc] {
                    c.edx = g.u32(at(c.eax, offset))?;
                    logic(c, c.edx, 1 << 31);
                    let absent = if matches!(offset, 0x10 | 8) {
                        c.edx as i32 <= 0
                    } else {
                        c.edx == 0
                    };
                    if absent {
                        complete = false;
                        break;
                    }
                }
                if complete {
                    c.esi = pop(c, g)?;
                    c.ebx = pop(c, g)?;
                    c.ebp = pop(c, g)?;
                    return g.ret(c, 4);
                }
                sub_flags(c, c.ecx, u32::MAX, 32);
                push(c, g, c.ebx)?;
                c.edx = c.edi;
                return g.call(c, 0x1daea0, 0x1db058);
            }
        }
        0x1db058 => {}
        _ => return Err(bad(pc)),
    }
    c.eax = c.ebp;
    if restore_table_register {
        c.esi = pop(c, g)?;
    }
    if restore_clip_register {
        c.ebx = pop(c, g)?;
    }
    c.ebp = pop(c, g)?;
    g.ret(c, 4)
}

/// The resource's backing bytes can be inline or cache-managed. In the
/// latter case the resource service can mutate the element before returning.
enum ResourceData {
    Inline(u32),
    Cached { record: u32, name: u32, index_times_five: u32 },
}

impl ResourceData {
    fn get(g: &impl Memory, owner: u32, element: u32) -> Result<Self, GuestFault> {
        if g.u8(at(element, 0x16))? & 0x10 == 0 {
            return Ok(Self::Inline(g.u32(at(element, 0x38))?));
        }
        let index_times_five = g.u32(at(element, 0x24))?.wrapping_mul(5);
        let records = g.u32(at(owner, 0xb0))?;
        let name = g.u32(element)?;
        Ok(Self::Cached {
            record: at(records, index_times_five.wrapping_mul(4)),
            name,
            index_times_five,
        })
    }
}

fn resource_data(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x1dd7c0 => {
            let clip = ClipRef(g.u32(at(c.esp, 4))?);
            c.eax = clip.0;
            sub_flags(c, u32::from(clip.slot()), u32::from(NO_INDEX), 16);
            push(c, g, c.esi)?;
            if clip.slot() != NO_INDEX {
                let count = g.u32(at(c.ecx, 0x4c))?;
                c.esi = count;
                let slot = clip.slot() as i16 as i32;
                c.eax = slot as u32;
                c.edx = 0;
                sub_flags(c, c.eax, count, 32);
                if slot < count as i32 {
                    c.esi = g.u32(at(c.ecx, 0x50))?;
                    let row = at(c.esi, c.eax << 5);
                    let parent = g.u32(at(row, 4))?;
                    if parent != u32::MAX {
                        c.ecx = g.u32(TAG_ENTRIES.base)?;
                        c.edx = g.u32(at(at(c.ecx, (parent & 0xffff) << 4), 8))?;
                    }
                }
                c.ecx = c.edx;
            }

            // The argument is a live stack read after the push.
            let clip = ClipRef(g.u32(at(c.esp, 8))?);
            c.eax = clip.index() as i16 as u32;
            c.esi = 0;
            if clip.is_bound() {
                c.edx = g.u32(at(c.ecx, CLIPS))?;
                c.eax = c.eax.wrapping_mul(CLIP_BYTES as u32).wrapping_add(c.edx);
                c.esi = c.eax;
            }
            match ResourceData::get(g, c.ecx, c.esi)? {
                ResourceData::Inline(data) => {
                    logic(c, 0, 0x80);
                    c.eax = data;
                }
                ResourceData::Cached { record, name, index_times_five } => {
                    logic(c, 0x10, 0x80);
                    (c.eax, c.ecx, c.edx) = (record, name, index_times_five);
                    push(c, g, name)?;
                    return g.call(c, 0x1237e0, 0x1dd830);
                }
            }
        }
        0x1dd830 => {
            c.eax = arithmetic(c, c.eax, g.u32(at(c.esi, 0x28))?, false);
        }
        _ => return Err(bad(pc)),
    }
    c.esi = pop(c, g)?;
    g.ret(c, 4)
}

/// Metadata and bytes may come from different resolves. The resource
/// callback finishes before we read these fields from the retained element.
struct SampleView {
    data: u32,
    sizes: u32,
    node_count: u8,
    frame_info: i8,
    frame_count: i16,
}

impl SampleView {
    fn from_element(g: &impl Memory, element: u32, data: u32) -> Result<Self, GuestFault> {
        let node_count = g.u8(at(element, 19))?;
        let frame_count = g.u16(at(element, 20))? as i16;
        let frame_info = g.u8(at(element, 17))? as i8;
        Ok(Self {
            data,
            sizes: at(element, 60),
            node_count,
            frame_info,
            frame_count,
        })
    }
}

fn sample_view(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x1ddb40 => {
            let clip = ClipRef(g.u32(at(c.esp, 8))?);
            c.eax = u32::from(clip.index());
            sub_flags(c, c.eax, u32::from(NO_INDEX), 16);
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 8))?;
            if clip.is_bound() {
                push(c, g, c.ebx)?;
                c.ebx = g.u32(at(c.esp, 16))?;
                push(c, g, c.esi)?;
                push(c, g, c.ebx)?;
                c.edx = c.ebp;
                return g.call(c, 0x1daea0, 0x1ddb60);
            }
        }
        0x1ddb60 => {
            push(c, g, c.ebx)?;
            c.ecx = c.ebp;
            c.esi = c.eax;
            return g.call(c, 0x1dd7c0, 0x1ddb6a);
        }
        0x1ddb6a => {
            let view = SampleView::from_element(g, c.esi, c.eax)?;
            c.ebx = u32::from(view.node_count);
            c.ecx = view.frame_count as u32;
            c.edx = view.frame_info as u32;
            c.esi = arithmetic(c, c.esi, 60, false);
            g.set_u32(at(c.edi, 4), view.sizes)?;
            // The output can alias the saved registers on the guest stack.
            c.esi = pop(c, g)?;
            g.set_u8(at(c.edi, 8), view.node_count)?;
            g.set_u32(c.edi, view.data)?;
            g.set_u8(at(c.edi, 9), view.frame_info as u8)?;
            g.set_u16(at(c.edi, 10), view.frame_count as u16)?;
            c.ebx = pop(c, g)?;
        }
        _ => return Err(bad(pc)),
    }
    c.ebp = pop(c, g)?;
    g.ret(c, 8)
}

/// Build the model-to-graph node map in model order. The graph node list
/// stores string IDs and the first matching node wins.
fn model_node_remap(c: &mut CpuAbi, g: &mut Bus<'_>, _: u32) -> sim_native::Result {
    push(c, g, c.ecx)?;
    c.ecx = g.u32(TAG_ENTRIES.base)?;
    c.eax = (c.eax & 0xffff) << 4;
    push(c, g, c.ebx)?;
    let model = g.u32(at(at(c.ecx, c.eax), 8))?;
    c.ebx = model;
    c.ecx = g.u32(at(c.esp, 16))?;
    c.edx = g.u32(at(model, 0x48))?;
    g.set_u32(c.ecx, c.edx)?;
    c.ecx = g.u32(at(model, 0x48))?;
    logic(c, c.ecx, 1 << 31);
    c.eax = byte(c.eax, 1);
    g.set_u8(at(c.esp, 7), 1)?;
    g.set_u32(at(c.esp, 16), 0)?;

    if c.ecx as i32 > 0 {
        for saved in [c.ebp, c.esi, c.edi] {
            push(c, g, saved)?;
        }
        c.eax = 0;
        loop {
            if c.eax >= 0x10000 * 0x60 {
                return Err(bad(0x1dd500));
            }
            let graph = g.u32(at(c.esp, 24))?;
            let model_node = at(g.u32(at(model, 0x4c))?, c.eax);
            let count = g.u32(at(graph, 12))?;
            let index = if count as i32 > 0 {
                let name = g.u32(model_node)?;
                let binding = crate::animation_manager::GraphBinding { graph, table: 0, offset: 0 };
                binding.find_node(name, |addr| g.u32(addr), || bad(0x1dd520))?.index
            } else {
                None
            };
            let out = g.u32(at(c.esp, 32))?;
            let index_on_stack = at(c.esp, 28);
            c.ecx = g.u32(index_on_stack)?;
            g.set_u32(at(out, c.ecx << 2), index.unwrap_or(u32::MAX))?;
            if index.is_none() {
                g.set_u8(at(c.esp, 19), 0)?;
            }
            c.edx = g.u32(at(model, 0x48))?;
            c.ecx = at(c.ecx, 1);
            c.eax = at(c.eax, 0x60);
            sub_flags(c, c.ecx, c.edx, 32);
            g.set_u32(index_on_stack, c.ecx)?;
            if c.ecx as i32 >= c.edx as i32 {
                break;
            }
        }
        c.eax = byte(c.eax, g.u8(at(c.esp, 19))?);
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
    }
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 12)
}

/// Graph blocks are ordered by signed string ID. On a hit a uniquely
/// named record fixes the last midpoint, live registers and exit flags.
fn find_record(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    find_record_with(c, g, pc, None)
}

pub(super) fn find_record_with(
    c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32, names: Option<&mut GraphNames>,
) -> sim_native::Result {
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 12))?;
    push(c, g, c.esi)?;
    let count = g.u32(c.ebp)?;
    c.ebx = 0;
    c.esi = count.wrapping_sub(1);
    push(c, g, c.edi)?;
    let result_slot = at(c.esp, 20);
    g.set_u32(result_slot, 0)?;
    c.eax = byte(c.eax, 0);
    let decoded = if let Some(names) = names.filter(|_| (1..=i32::MAX as u32).contains(&count)) {
        let records = g.u32(at(c.ebp, 4))?;
        let stride = g.u32(at(c.esp, 28))?;
        names.block(g, records, count, stride)
    } else {
        None
    };

    // This midpoint matters for duplicate IDs and out-of-order blocks.
    // Read from the decoded block when it covers the live guest bytes.
    let mut probes = 0;
    loop {
        logic(c, c.eax & 0xff, 0x80);
        if c.eax as u8 != 0 {
            break;
        }
        arithmetic(c, c.ebx, c.esi, true);
        if (c.ebx as i32) > (c.esi as i32) {
            break;
        }
        probes += 1;
        if probes > 32 {
            return Err(bad(pc));
        }
        let records = g.u32(at(c.ebp, 4))?;
        c.eax = byte(c.eax, u8::from(c.ebx == c.esi));
        c.edx = ((c.esi.wrapping_add(c.ebx) as i32) >> 1) as u32;
        let stride = g.u32(at(c.esp, 28))?;
        let record = at(records, c.edx.wrapping_mul(stride));
        let name = if let Some(names) = decoded {
            names[c.edx as usize]
        } else {
            g.u32(record)? as i32
        };
        let wanted = g.u32(at(c.esp, 24))? as i32;
        match name.cmp(&wanted) {
            std::cmp::Ordering::Equal => g.set_u32(result_slot, record)?,
            std::cmp::Ordering::Greater => c.esi = c.edx.wrapping_sub(1),
            std::cmp::Ordering::Less => c.ebx = c.edx.wrapping_add(1),
        }
        c.ecx = g.u32(result_slot)?;
        logic(c, c.ecx, 1 << 31);
        if c.ecx != 0 {
            break;
        }
    }
    c.eax = g.u32(result_slot)?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 12)
}

#[cfg(test)]
mod preload_tests;

#[cfg(test)]
mod diagnostic_layout_tests {
    use super::BD090_HANDLE;

    /// `1daea0` entry: ret, clip, then bdb60's edi esi ebp ebx and its return
    /// slot (`bd33b`'s `ecx, ebp, eax` pushes sit above it).
    #[test]
    fn the_bd090_handle_sits_above_the_return_and_three_pushed_arguments() {
        let (ret_to_bd090, pushed_args) = (0x18u32, 0x10u32);
        assert_eq!(BD090_HANDLE, ret_to_bd090 + pushed_args + 0xfc);
    }
}
