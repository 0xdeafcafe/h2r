//! The resource caches' flushes and an owner's unload, with no push-buffer
//! kick (docs/graphics/d3d-nv2a.md, "NV2A register window").
//!
//! Retail opens each of these with `CDevice_KickOff` (`0x3fac30`) and a
//! peek at the GPU's FIFO through device `+0x934`, so the GPU is done with
//! what the cache is about to free. There is no GPU queue in the guest:
//! every resource is idle, and the kick and the peek are gone. The rest
//! runs as retail does, its guest calls made from their retail return
//! sites.
//!
//! | Entry | What it does |
//! |---|---|
//! | `0x12d0a0` ([`points::CACHE_FLUSH`]) | runs the pending completions at `[0x4e645c]` (`[+0x18](+8, +0x10)`, stdcall), empties the allocator `[0x4e6464]` (`0x13d2b0`), and deletes every entry of `[0x4e6458]` (`0x16ba40`), clearing bit 2 of its resource's `+0xf` |
//! | `0x12e0c0` ([`points::CACHE_FLUSH_SECOND`]) | empties the allocator `[0x4e649c]` and deletes every entry of `[0x4e6490]`, clearing bit 2 of its resource's `+0x1f` |
//! | `0x12e150` ([`points::CACHE_UNLOAD_OWNER`]) | for the owner in EBX: unloads each `[0x4e648c]` entry's resource with `+0x18 == owner` (`0x12ddd0`), then deletes each `[0x4e6490]` entry whose resource has `+0x18 == owner` |
//! | `0x15b70`, `0x15c90` | the scene's palette slots and stage binds, with no `SetPalette` |
//! | `0x12d1a0`, `0x12d200` | a first-cache entry's held check, and its wait, slot clear and delete, with no `IsBusy` or `BlockOnResource` |
//! | `0x223d80`, `0x223e00` | a resource list's busy check and block: nothing is in flight |
//! | `0x17d2a0`, `0x1db90` | the held target's `Release` and a target slot's free |
//! | `0x1d5e0` ([`points::RESOURCE_LOCK`]) | a resource locked with no `BlockOnResource` first |
//! | `0x445d0` ([`points::LAYER_END`]) | a layer's end with no `SetPalette` for the stage-0 clear |

use guest_layout::points;
use crate::sim_objects::frame::{pop, push};
use crate::sim_objects::{Body, Cx, Next, Result, Table};
use runtime::{CpuAbi, Guest};
use std::sync::LazyLock;

/// The pending completions' list head.
const PENDING: u32 = 0x004e_645c;
/// The first cache's allocator and entry array.
const ALLOCATOR: u32 = 0x004e_6464;
const ENTRIES: u32 = 0x004e_6458;
/// The second cache's allocator and entry array, and the owners' array.
const SECOND_ALLOCATOR: u32 = 0x004e_649c;
const SECOND_ENTRIES: u32 = 0x004e_6490;
const OWNED: u32 = 0x004e_648c;
/// The page pool's release of every block, a Rust entry
/// (`sim_bridge::sim_page_pool`, docs/engine/sim-effects/page-pool.md) the
/// transfer reaches.
const ALLOCATOR_RESET: u32 = 0x0013_d2b0;
/// The data array's next used index (`ecx` array, `edx` first index, `eax`
/// the index or -1).
const DATUM_NEXT: u32 = 0x0016_bc00;
/// The data array's delete (`edx` array, `eax` handle).
const DATUM_DELETE: u32 = 0x0016_ba40;
/// A resource's unload (stdcall, `ret 4`).
const RESOURCE_UNLOAD: u32 = 0x0012_ddd0;

pub const BODIES: &[Body] = &[
    Body { point: &points::CACHE_FLUSH, sites: &[0x12d0bb, 0x12d0f3, 0x12d158], run: flush },
    Body { point: &points::CACHE_FLUSH_SECOND, sites: &[0x12e0f7, 0x12e11a, 0x12e146], run: flush_second },
    Body { point: &points::CACHE_UNLOAD_OWNER, sites: &[0x12e19d, 0x12e1bf, 0x12e1da, 0x12e205], run: unload_owner },
    Body { point: &points::SCENE_PALETTES_RESET, sites: &[], run: scene_palettes_reset },
    Body { point: &points::PALETTE_BIND, sites: &[], run: palette_bind },
    Body { point: &points::CACHE_ENTRY_BLOCKED, sites: &[], run: entry_blocked },
    Body { point: &points::CACHE_ENTRY_RELEASE, sites: &[0x12d27c, 0x12d298, 0x12d2e8], run: entry_release },
    Body { point: &points::RESOURCE_LIST_BUSY, sites: &[], run: resource_list_busy },
    Body { point: &points::RESOURCE_LIST_BLOCK, sites: &[], run: resource_list_block },
    Body { point: &points::TARGET_HOLD_RELEASE, sites: &[0x17d2d1], run: target_hold_release },
    Body { point: &points::TARGET_SLOT_FREE, sites: &[0x1dc19], run: target_slot_free },
    Body { point: &points::RESOURCE_LOCK, sites: &[0x1d5ec, 0x1d631], run: resource_lock },
    Body { point: &points::LAYER_END, sites: &[0x445f7, 0x445fd, 0x44647, 0x4464e], run: layer_end },
];

/// The bodies. None touches float state.
pub static TABLE: LazyLock<Table> = LazyLock::new(|| {
    Table::new(BODIES.iter())
        .expect("cache flush entries and sites are unique")
        .float_free(&[
            points::CACHE_FLUSH.base,
            points::CACHE_FLUSH_SECOND.base,
            points::CACHE_UNLOAD_OWNER.base,
            points::SCENE_PALETTES_RESET.base,
            points::PALETTE_BIND.base,
            points::CACHE_ENTRY_BLOCKED.base,
            points::CACHE_ENTRY_RELEASE.base,
            points::RESOURCE_LIST_BUSY.base,
            points::RESOURCE_LIST_BLOCK.base,
            points::TARGET_HOLD_RELEASE.base,
            points::TARGET_SLOT_FREE.base,
            points::RESOURCE_LOCK.base,
        ])
});

fn call(target: u32, site: u32) -> Result<Next> {
    Ok(Next::Call { target, site })
}

/// `[array + 0x44] + [array + 0x24] * index`: the datum's address.
fn datum(g: &Guest, array: u32, index: u32) -> Result<u32> {
    let size = g.u32(array.wrapping_add(0x24))?;
    let data = g.u32(array.wrapping_add(0x44))?;
    Ok(size.wrapping_mul(index).wrapping_add(data))
}

/// The handle of the datum at `at`, index `index`: its salt (`movsx word`)
/// in the high half.
fn handle(g: &Guest, at: u32, index: u32) -> Result<u32> {
    let salt = g.u16(at)? as i16 as i32 as u32;
    Ok(salt << 16 | index)
}

/// `and byte [at], 0xfb`.
fn clear_cached(g: &mut Guest, at: u32) -> Result<()> {
    let b = g.u8(at)?;
    g.set_u8(at, b & 0xfb)
}

fn flush(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let c = &mut *cx.cpu;
    let g = &mut *cx.g;
    match pc {
        0x12d0a0 | 0x12d0bb => {
            c.eax = g.u32(PENDING)?;
            if c.eax != 0 {
                c.ecx = g.u32(c.eax.wrapping_add(0x10))?;
                c.edx = g.u32(c.eax.wrapping_add(8))?;
                push(c, g, c.ecx)?;
                push(c, g, c.edx)?;
                let target = g.u32(c.eax.wrapping_add(0x18))?;
                return call(target, 0x12d0bb);
            }
            c.eax = g.u32(ALLOCATOR)?;
            call(ALLOCATOR_RESET, 0x12d0f3)
        }
        0x12d0f3 => {
            c.edx = g.u32(ENTRIES)?;
            let used = g.u8(c.edx.wrapping_add(0x29))?;
            c.eax = (c.eax & !0xff) | u32::from(used);
            if used == 0 {
                return Ok(Next::Ret { pop: 0 });
            }
            push(c, g, c.esi)?;
            push(c, g, c.ebx)?;
            c.esi = u32::MAX;
            push(c, g, c.ebp)?;
            flush_next(c, g)
        }
        0x12d158 => flush_next(c, g),
        _ => unreachable!("cache flush: no segment at {pc:#x}"),
    }
}

/// `0x12d106`: the next used entry of `[0x4e6458]` after ESI, by its bit
/// in `[edx + 0x48]`, deleted; none left, the frame popped.
fn flush_next(c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
    c.esi = c.esi.wrapping_add(1);
    if (c.esi as i32) >= 0 {
        loop {
            c.ecx = g.u32(c.edx.wrapping_add(0x38))?;
            if (c.esi as i32) >= (c.ecx as i32) {
                break;
            }
            c.eax = g.u32(c.edx.wrapping_add(0x48))?;
            c.ebx = 1 << (c.esi & 0x1f);
            let word = g.u32(c.eax.wrapping_add(((c.esi as i32 >> 5) as u32).wrapping_mul(4)))?;
            if word & c.ebx != 0 {
                c.ebp = g.u32(c.edx.wrapping_add(0x44))?;
                let at = datum(g, c.edx, c.esi)?;
                c.eax = handle(g, at, c.esi)?;
                c.ecx = g.u32(at.wrapping_add(4))?;
                clear_cached(g, c.ecx.wrapping_add(0xf))?;
                return call(DATUM_DELETE, 0x12d158);
            }
            c.esi = c.esi.wrapping_add(1);
        }
    }
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esi = pop(c, g)?;
    Ok(Next::Ret { pop: 0 })
}

fn flush_second(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let c = &mut *cx.cpu;
    let g = &mut *cx.g;
    match pc {
        0x12e0c0 => {
            push(c, g, c.esi)?;
            c.esi = g.u32(SECOND_ALLOCATOR)?;
            if c.esi == 0 {
                c.esi = pop(c, g)?;
                return Ok(Next::Ret { pop: 0 });
            }
            c.eax = c.esi;
            call(ALLOCATOR_RESET, 0x12e0f7)
        }
        0x12e0f7 => {
            c.esi = g.u32(SECOND_ENTRIES)?;
            let used = g.u8(c.esi.wrapping_add(0x29))?;
            c.eax = (c.eax & !0xff) | u32::from(used);
            if used == 0 {
                c.esi = pop(c, g)?;
                return Ok(Next::Ret { pop: 0 });
            }
            push(c, g, c.edi)?;
            c.edi = u32::MAX;
            second_next(c)
        }
        0x12e11a => {
            c.edx = c.eax;
            if c.edx == u32::MAX {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                return Ok(Next::Ret { pop: 0 });
            }
            let at = datum(g, c.esi, c.edx)?;
            c.eax = handle(g, at, c.edx)?;
            c.ecx = g.u32(at.wrapping_add(4))?.wrapping_add(0x1f);
            c.edi = c.edx;
            clear_cached(g, c.ecx)?;
            c.edx = c.esi;
            call(DATUM_DELETE, 0x12e146)
        }
        0x12e146 => second_next(c),
        _ => unreachable!("second cache flush: no segment at {pc:#x}"),
    }
}

/// `0x12e110`: the next used entry of the array in ESI after EDI.
fn second_next(c: &mut CpuAbi) -> Result<Next> {
    c.edx = c.edi.wrapping_add(1);
    c.ecx = c.esi;
    call(DATUM_NEXT, 0x12e11a)
}

fn unload_owner(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let c = &mut *cx.cpu;
    let g = &mut *cx.g;
    match pc {
        0x12e150 => {
            push(c, g, c.esi)?;
            c.esi = g.u32(OWNED)?;
            if c.esi == 0 {
                c.esi = pop(c, g)?;
                return Ok(Next::Ret { pop: 0 });
            }
            let used = g.u8(c.esi.wrapping_add(0x29))?;
            c.eax = (c.eax & !0xff) | u32::from(used);
            if used == 0 {
                c.esi = pop(c, g)?;
                return Ok(Next::Ret { pop: 0 });
            }
            push(c, g, c.edi)?;
            c.edi = u32::MAX;
            owned_next(c)
        }
        // A used entry of `[0x4e648c]`: its resource (`+8`) unloaded when
        // the owner's.
        0x12e19d => {
            if c.eax == u32::MAX {
                return entries_first(c, g);
            }
            let at = datum(g, c.esi, c.eax)?;
            c.edx = g.u32(c.esi.wrapping_add(0x44))?;
            c.ecx = at;
            c.edi = c.eax;
            if at == 0 {
                return entries_first(c, g);
            }
            c.ecx = g.u32(at.wrapping_add(8))?;
            if g.u32(c.ecx.wrapping_add(0x18))? != c.ebx {
                return owned_next(c);
            }
            push(c, g, c.ecx)?;
            call(RESOURCE_UNLOAD, 0x12e1bf)
        }
        0x12e1bf => owned_next(c),
        // A used entry of `[0x4e6490]`: deleted when its resource (`+4`)
        // is the owner's.
        0x12e1da => {
            c.edx = c.eax;
            if c.edx == u32::MAX {
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                return Ok(Next::Ret { pop: 0 });
            }
            let at = datum(g, c.esi, c.edx)?;
            c.eax = handle(g, at, c.edx)?;
            c.ecx = g.u32(at.wrapping_add(4))?;
            c.edi = c.edx;
            if g.u32(c.ecx.wrapping_add(0x18))? != c.ebx {
                return entries_next(c);
            }
            c.edx = c.esi;
            call(DATUM_DELETE, 0x12e205)
        }
        0x12e205 => entries_next(c),
        _ => unreachable!("owner unload: no segment at {pc:#x}"),
    }
}

/// `0x12e193`: the next used entry of `[0x4e648c]` after EDI.
fn owned_next(c: &mut CpuAbi) -> Result<Next> {
    c.edx = c.edi.wrapping_add(1);
    c.ecx = c.esi;
    call(DATUM_NEXT, 0x12e19d)
}

/// `0x12e1c1`: the walk of `[0x4e6490]` from its start.
fn entries_first(c: &mut CpuAbi, g: &Guest) -> Result<Next> {
    c.esi = g.u32(SECOND_ENTRIES)?;
    c.edi = u32::MAX;
    entries_next(c)
}

/// `0x12e1d0`: the next used entry of the array in ESI after EDI.
fn entries_next(c: &mut CpuAbi) -> Result<Next> {
    c.edx = c.edi.wrapping_add(1);
    c.ecx = c.esi;
    call(DATUM_NEXT, 0x12e1da)
}

/// The four palette stages' bound slot (`-1`: none), and the slot last bound.
const PALETTE_STAGES: u32 = 0x0048_4dc0;
const PALETTE_LAST: u32 = 0x0046_7000;
/// The scene's palette slot table: 32 entries of 12 bytes from here (`-8`
/// flags, `-4` source address, `+0` the device palette: none).
const PALETTE_SLOTS: u32 = 0x0048_4dd8;
const PALETTE_SLOTS_END: u32 = 0x0048_4f58;
/// How many slots the scene filled.
const PALETTE_COUNT: u32 = 0x0050_93ac;
/// The current structure-bsp index (a signed word), the scene globals and
/// the tag instance table.
const BSP_INDEX: u32 = 0x0046_86c4;
const SCENE_GLOBALS: u32 = 0x004e_0350;
const TAG_INSTANCES: u32 = 0x004e_3b44;
/// The first cache's data array, and the byte at `0x4e6479` that makes a
/// flag-2 entry count as free.
const CACHE_ARRAY: u32 = 0x004e_6454;
const CACHE_FLAG: u32 = 0x004e_6479;
/// The allocator lock's handle, the list of waiting threads and its count.
const CACHE_LOCK: u32 = 0x004e_035c;
const WAITERS: u32 = 0x004e_28ec;
const WAITER_COUNT: u32 = 0x004e_28f0;
/// The lock's acquire (stdcall(handle, timeout)) and release (stdcall(handle)).
const LOCK_ACQUIRE: u32 = 0x002d_63fa;
const LOCK_RELEASE: u32 = 0x002d_62c4;
/// The target cache slots (`0x98` bytes each) and a slot's own wait.
const TARGET_SLOTS: u32 = 0x004b_4b58;
const TARGET_SLOT_WAIT: u32 = 0x0012_d520;
/// The held render-target resource, its owner and the flag cleared first.
const HELD_TARGET: u32 = 0x0050_9444;
const HELD_TARGET_OWNER: u32 = 0x0050_9448;
const HELD_TARGET_FLAG: u32 = 0x004e_a950;

/// `0x15b70`. Retail unbound the four palette stages through
/// `D3DDevice_SetPalette`, which does nothing with no device: the stages'
/// slots are cleared and the scene's palette slot table is refilled from
/// the current structure-bsp's palette groups.
fn scene_palettes_reset(cx: &mut Cx<'_>, _pc: u32) -> Result<Next> {
    let g = &mut *cx.g;
    for stage in 0..4 {
        g.set_u32(PALETTE_STAGES + 4 * stage, u32::MAX)?;
    }
    let bsp = g.u16(BSP_INDEX)? as i16 as i32 as u32;
    let globals = g.u32(SCENE_GLOBALS)?;
    let table = g.u32(globals.wrapping_add(0x214))?;
    let instance = g.u32(bsp.wrapping_mul(0x44).wrapping_add(table).wrapping_add(0x1c))?;
    g.set_u32(PALETTE_LAST, u32::MAX)?;
    g.set_u32(PALETTE_COUNT, 0)?;
    if instance == u32::MAX {
        return Ok(Next::Ret { pop: 0 });
    }
    let tags = g.u32(TAG_INSTANCES)?;
    let group = g.u32(((instance & 0xffff) << 4).wrapping_add(tags).wrapping_add(8))?;
    let groups = g.u32(group.wrapping_add(0x80))? as i32;
    if groups <= 0 {
        return Ok(Next::Ret { pop: 0 });
    }
    let (mut filled, mut offset) = (0u32, 0u32);
    for _ in 0..groups {
        let list = g.u32(group.wrapping_add(0x84))?.wrapping_add(offset);
        let count = g.u32(list.wrapping_add(8))? as i32;
        if count > 0 {
            let source = g.u32(list.wrapping_add(0xc))?;
            for n in 0..count as u32 {
                let slot = PALETTE_SLOTS + 12 * filled;
                if (PALETTE_SLOTS..PALETTE_SLOTS_END).contains(&slot) {
                    g.set_u32(slot - 4, source.wrapping_add(n.wrapping_mul(0x400)) & 0x7fff_ffff)?;
                    g.set_u32(slot - 8, 0x0003_0001)?;
                    g.set_u32(slot, 0)?;
                    filled += 1;
                }
            }
        }
        offset = offset.wrapping_add(0x68);
    }
    g.set_u32(PALETTE_COUNT, filled)?;
    Ok(Next::Ret { pop: 0 })
}

/// `0x15c90`: slot ESI bound to stage EDI, once per change. Retail's
/// `D3DDevice_SetPalette` between the check and the store did nothing.
fn palette_bind(cx: &mut Cx<'_>, _pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    let slot = c.esi;
    let stage = PALETTE_STAGES.wrapping_add(c.edi.wrapping_mul(4));
    let (last, count, bound) = (g.u32(PALETTE_LAST)?, g.u32(PALETTE_COUNT)? as i32, g.u32(stage)?);
    if slot == last || (slot as i32) < 0 || (slot as i32) >= count || slot == bound {
        return Ok(Next::Ret { pop: 0 });
    }
    g.set_u32(stage, slot)?;
    g.set_u32(PALETTE_LAST, slot)?;
    Ok(Next::Ret { pop: 0 })
}

/// A first-cache entry's address: 40 bytes each from `[[0x4e6454] + 0x44]`.
fn cache_entry(g: &Guest, handle: u32) -> Result<u32> {
    let data = g.u32(g.u32(CACHE_ARRAY)?.wrapping_add(0x44))?;
    Ok(data.wrapping_add((handle & 0xffff).wrapping_mul(40)))
}

/// Whether the entry is held: flag 1; flag 2 with `[0x4e6479]` clear; or a
/// kept resource (`+0xc` not -1) with `+3` clear. Retail also asked
/// `D3DResource_IsBusy` of a kept resource: never busy.
fn entry_held(g: &Guest, entry: u32) -> Result<bool> {
    let flags = g.u8(entry.wrapping_add(2))?;
    if flags & 1 != 0 || (flags & 2 != 0 && g.u8(CACHE_FLAG)? == 0) {
        return Ok(true);
    }
    Ok(g.u32(entry.wrapping_add(0xc))? != u32::MAX && g.u8(entry.wrapping_add(3))? == 0)
}

/// `0x12d1a0`: AL = the entry for the handle is held.
fn entry_blocked(cx: &mut Cx<'_>, _pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    let handle = g.u32(c.esp.wrapping_add(4))?;
    let entry = cache_entry(g, handle)?;
    let held = entry_held(g, entry)?;
    c.eax = (entry & !0xff) | u32::from(held);
    Ok(Next::Ret { pop: 4 })
}

/// `0x12d200`: wait while the entry is held (the allocator lock taken and
/// released around the wait, `0x2d63fa`, `0x2d62c4`), clear its resource's
/// slot, delete the datum (`0x16ba40`). Retail's `D3D_BlockOnResource` in
/// the wait is gone: nothing is in flight.
fn entry_release(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    match pc {
        0x12d200 => {
            let handle = g.u32(c.esp.wrapping_add(4))?;
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            push(c, g, c.esi)?;
            c.ebp = (handle & 0xffff).wrapping_mul(40);
            let data = g.u32(g.u32(CACHE_ARRAY)?.wrapping_add(0x44))?;
            c.eax = g.u32(data.wrapping_add(c.ebp).wrapping_add(0x10))?;
            c.esi = data.wrapping_add(c.ebp);
            c.ebx = 0;
            if c.eax == 0 {
                return release_delete(c, g);
            }
            push(c, g, c.edi)?;
            entry_loop(c, g)
        }
        // The lock taken: count the waiters, release it.
        0x12d27c => {
            c.edi = 0;
            c.eax = g.u32(WAITERS)?;
            while c.eax != 0 {
                c.eax = g.u32(c.eax.wrapping_add(0x3c))?;
                c.edi = c.edi.wrapping_add(1);
            }
            c.eax = g.u32(CACHE_LOCK)?;
            push(c, g, c.eax)?;
            Ok(Next::Call { target: LOCK_RELEASE, site: 0x12d298 })
        }
        0x12d298 => {
            g.set_u32(WAITER_COUNT, c.edi)?;
            entry_loop(c, g)
        }
        0x12d2e8 => {
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.ebx = pop(c, g)?;
            Ok(Next::Ret { pop: 4 })
        }
        _ => unreachable!("cache entry release: no segment at {pc:#x}"),
    }
}

/// `0x12d230`: held, wait for the lock; free, clear the entry's slot and
/// delete.
fn entry_loop(c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
    let data = g.u32(g.u32(CACHE_ARRAY)?.wrapping_add(0x44))?;
    let entry = data.wrapping_add(c.ebp);
    c.eax = entry;
    if entry_held(g, entry)? {
        c.edx = g.u32(CACHE_LOCK)?;
        push(c, g, u32::MAX)?;
        push(c, g, c.edx)?;
        return Ok(Next::Call { target: LOCK_ACQUIRE, site: 0x12d27c });
    }
    c.edi = u32::MAX;
    let slot = g.u32(c.esi.wrapping_add(4))?;
    let list = g.u32(c.esi.wrapping_add(0x10))?;
    g.set_u32(list.wrapping_add(slot.wrapping_mul(4)).wrapping_add(0x28), c.edi)?;
    g.set_u32(list.wrapping_add(slot.wrapping_mul(4)).wrapping_add(0x40), 0)?;
    c.edi = pop(c, g)?;
    if slot == 0 {
        for off in [0x54, 0x50, 0x70] {
            g.set_u32(list.wrapping_add(off), 0)?;
        }
    }
    release_delete(c, g)
}

/// `0x12d2d9`: the handle's datum deleted (`0x16ba40`, EAX the handle, EDX
/// the array).
fn release_delete(c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
    c.eax = g.u32(c.esp.wrapping_add(0x10))?;
    c.edx = g.u32(CACHE_ARRAY)?;
    Ok(Next::Call { target: DATUM_DELETE, site: 0x12d2e8 })
}

/// `0x223d80`: AL = a resource of the list in ESI is in use. Retail asked
/// `D3DResource_IsBusy` of each: never.
fn resource_list_busy(cx: &mut Cx<'_>, _pc: u32) -> Result<Next> {
    cx.cpu.eax &= !0xff;
    Ok(Next::Ret { pop: 4 })
}

/// `0x223e00`: retail called `D3D_BlockOnResource` on each resource of the
/// list in ESI; nothing is in flight, and the walk wrote nothing else.
fn resource_list_block(_cx: &mut Cx<'_>, _pc: u32) -> Result<Next> {
    Ok(Next::Ret { pop: 0 })
}

/// `0x17d2a0`: the held target's reference dropped (the low 16 bits of its
/// `Common`, saturating), then its owner's close called through the vtable
/// (`[[owner + 0x6c]] + 4`, stdcall(owner)).
fn target_hold_release(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    match pc {
        0x17d2a0 => {
            let held = g.u32(HELD_TARGET)?;
            g.set_u32(HELD_TARGET_FLAG, 0)?;
            if held != 0 {
                let common = g.u32(held)?;
                let count = ((common & 0xffff) as u16).saturating_sub(1);
                g.set_u32(held, (common & !0xffff) | u32::from(count))?;
                g.set_u32(HELD_TARGET, 0)?;
            }
            let owner = g.u32(HELD_TARGET_OWNER)?;
            let object = g.u32(owner.wrapping_add(0x6c))?;
            let table = g.u32(object)?;
            let target = g.u32(table.wrapping_add(4))?;
            c.eax = owner;
            c.ecx = object;
            c.edx = table;
            push(c, g, owner)?;
            Ok(Next::Call { target, site: 0x17d2d1 })
        }
        0x17d2d1 => Ok(Next::Ret { pop: 0 }),
        _ => unreachable!("held target release: no segment at {pc:#x}"),
    }
}

/// `0x1db90`: slot `[esp+8]` of the target cache (`0x98` bytes each): its
/// resource lists waited out (retail polled `D3DResource_IsBusy` up to
/// 100000 times; none is busy), the slot's own wait `0x12d520`, then its
/// fields cleared.
fn target_slot_free(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    match pc {
        0x1db90 => {
            let slot = g.u32(c.esp.wrapping_add(8))?;
            push(c, g, c.edi)?;
            c.edi = slot.wrapping_mul(0x98).wrapping_add(TARGET_SLOTS);
            c.eax = g.u32(c.edi.wrapping_add(0x88))?;
            if c.eax == 0 {
                c.edi = pop(c, g)?;
                return Ok(Next::Ret { pop: 8 });
            }
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            push(c, g, c.esi)?;
            let n = g.u32(c.edi.wrapping_add(0x78))? as i32;
            c.ecx = if n > 0 {
                c.edi.wrapping_add(0x18).wrapping_add(0x18u32.wrapping_mul(n as u32 - 1))
            } else {
                c.edi.wrapping_add(4)
            };
            c.ebx &= !0xff;
            c.esi = g.u32(c.edi.wrapping_add(0x88))?;
            Ok(Next::Call { target: TARGET_SLOT_WAIT, site: 0x1dc19 })
        }
        0x1dc19 => {
            c.eax = 0;
            c.esi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            for off in [0x80, 0x84, 0x88] {
                g.set_u32(c.edi.wrapping_add(off), 0)?;
            }
            g.set_u8(c.edi.wrapping_add(0x95), 0)?;
            g.set_u32(c.edi, 0)?;
            c.ebx = pop(c, g)?;
            c.edi = pop(c, g)?;
            Ok(Next::Ret { pop: 8 })
        }
        _ => unreachable!("target slot free: no segment at {pc:#x}"),
    }
}

/// `0x1cfb0`: the resource the lock is for (EAX, 0 for none).
const RESOURCE_FIND: u32 = 0x0001_cfb0;
/// The surface level lock (stdcall, 8 arguments, `ret 0x20`).
const SURFACE_LOCK: u32 = 0x003f_dbc0;

/// `0x1d5e0`: the resource `0x1cfb0` names, locked. Retail asked
/// `D3D_BlockOnResource` first when the flags word was 0 (bit 5 of EBX);
/// nothing is in flight, so the lock is the first call. Frame, from the
/// entry's `S` = `esp`: `S-0x10..S-4` the lock's four outputs, `S+4` the
/// flags in and the locked bits out, `S+8` where the fifth output goes.
fn resource_lock(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    match pc {
        0x1d5e0 => {
            c.esp = c.esp.wrapping_sub(0x10);
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = 0;
            call(RESOURCE_FIND, 0x1d5ec)
        }
        0x1d5ec => {
            c.esi = c.eax;
            if c.esi == 0 {
                c.eax = c.edi;
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.esp = c.esp.wrapping_add(0x10);
                return Ok(Next::Ret { pop: 8 });
            }
            let flags = g.u32(c.esp.wrapping_add(0x1c))?;
            push(c, g, c.ebx)?;
            c.ebx = if flags == 0 { 0x20 } else { 0 };
            let s = c.esp.wrapping_add(0x1c);
            // `eax`, `ecx` and `edx` as the last three `lea`s leave them.
            c.eax = s.wrapping_sub(0x10);
            c.ecx = s.wrapping_add(4);
            c.edx = s.wrapping_sub(4);
            for arg in [s.wrapping_sub(0xc), s.wrapping_sub(8), s.wrapping_sub(4), s.wrapping_sub(0x10), s.wrapping_add(4), 0, 0, c.esi] {
                push(c, g, arg)?;
            }
            call(SURFACE_LOCK, 0x1d631)
        }
        0x1d631 => {
            let s = c.esp.wrapping_add(0x1c);
            let bit_6 = c.ebx & 0x40 != 0;
            c.ebx = pop(c, g)?;
            let bits = s.wrapping_add(4);
            if bit_6 {
                g.set_u32(bits, g.u32(bits)? | 0xf000_0000)?;
            }
            let out = g.u32(s.wrapping_add(8))?;
            c.eax = out;
            c.edx = g.u32(s.wrapping_sub(0x10))?;
            g.set_u32(out, c.edx)?;
            c.edi = pop(c, g)?;
            c.eax = g.u32(bits)?;
            c.esi = pop(c, g)?;
            c.esp = c.esp.wrapping_add(0x10);
            Ok(Next::Ret { pop: 8 })
        }
        _ => unreachable!("resource lock: no segment at {pc:#x}"),
    }
}

/// The stipple's current value, and the two constants `0x445d0` compares it
/// with (1.0, and the tolerance).
const LAYER_STIPPLE: u32 = 0x004b_8494;
const FLOAT_ONE: u32 = 0x0045_dbc0;
const FLOAT_TOLERANCE: u32 = 0x0045_dbdc;
/// The layer being drawn, and the word cleared at its end.
const LAYER_CURRENT: u32 = 0x0046_7130;
const LAYER_BOUND: u32 = 0x0048_58b4;
/// The stage-0 palette's bound slot (`PALETTE_STAGES`), and the default palette's.
const DEFAULT_PALETTE: u32 = 0x0048_4dbc;
/// `0x1c290` (`xmm0` in, EAX out) and `D3DDevice_SetStipple`.
const STIPPLE_ROW: u32 = 0x0001_c290;
const STIPPLE_SET: u32 = 0x003f_8cc0;
/// Guest callouts from the layer-end port, rooted when its entry is replaced.
pub const LAYER_END_CALLS: &[u32] = &[STIPPLE_ROW, STIPPLE_SET, 0x0004_96a0, 0x0004_9740];
/// The state resets `[0x467130] - 3` picks (`0x44678`): 0 clears palette stage 0,
/// 1 is `0x496a0`, 2 is `0x49740`, 3 and 4 nothing.
const LAYER_RESETS: [u8; 15] = [0, 4, 4, 4, 4, 4, 4, 1, 2, 4, 4, 4, 4, 3, 3];

fn scalar(v: f32) -> [u8; 16] {
    let mut x = [0u8; 16];
    x[..4].copy_from_slice(&v.to_le_bytes());
    x
}

/// `0x445d0`: a layer's end. When the stipple is not 1.0 (within the
/// tolerance) it is set to 1.0 (`D3DDevice_SetStipple`, a gap while no
/// native stage answers it: the draws that change it do not run); then the
/// state reset of the layer that was drawn; `[0x467130]` and `[0x4858b4]`
/// cleared. The x87 compare leaves the stack as it found it. Retail's
/// `SetPalette` for stage 0 did nothing with no device: the stage's slot is
/// cleared and the draws read the game's own palette cache.
fn layer_end(cx: &mut Cx<'_>, pc: u32) -> Result<Next> {
    let (c, g) = (&mut *cx.cpu, &mut *cx.g);
    match pc {
        0x445d0 => {
            let stipple = f64::from(f32::from_bits(g.u32(LAYER_STIPPLE)?));
            let one = f32::from_bits(g.u32(FLOAT_ONE)?);
            let tolerance = f64::from(f32::from_bits(g.u32(FLOAT_TOLERANCE)?));
            if tolerance > (stipple - f64::from(one)).abs() {
                return layer_reset(c, g);
            }
            c.xmm[0] = scalar(one);
            call(STIPPLE_ROW, 0x445f7)
        }
        0x445f7 => {
            push(c, g, c.eax)?;
            call(STIPPLE_SET, 0x445fd)
        }
        0x445fd => {
            let one = g.u32(FLOAT_ONE)?;
            c.xmm[0] = scalar(f32::from_bits(one));
            g.set_u32(LAYER_STIPPLE, one)?;
            layer_reset(c, g)
        }
        0x44647 | 0x4464e => layer_tail(g),
        _ => unreachable!("layer end: no segment at {pc:#x}"),
    }
}

/// `0x4460d`: the reset the layer number picks.
fn layer_reset(c: &mut CpuAbi, g: &mut Guest) -> Result<Next> {
    let index = g.u32(LAYER_CURRENT)?.wrapping_sub(3);
    c.eax = index;
    if index > 0xe {
        return layer_tail(g);
    }
    let reset = LAYER_RESETS[index as usize];
    c.eax = u32::from(reset);
    match reset {
        0 => {
            c.ecx = g.u32(DEFAULT_PALETTE)?;
            c.eax = 0;
            g.set_u32(PALETTE_STAGES, u32::MAX)?;
            layer_tail(g)
        }
        1 => call(0x0004_96a0, 0x44647),
        2 => call(0x0004_9740, 0x4464e),
        _ => layer_tail(g),
    }
}

/// `0x4464e`.
fn layer_tail(g: &mut Guest) -> Result<Next> {
    g.set_u32(LAYER_CURRENT, 0)?;
    g.set_u32(LAYER_BOUND, u32::MAX)?;
    Ok(Next::Ret { pop: 0 })
}

#[cfg(test)]
mod tests;
