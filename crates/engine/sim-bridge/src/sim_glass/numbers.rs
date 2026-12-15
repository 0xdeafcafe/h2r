//! The panes' sync numbering `0x185630` (`PANE_NUMBERS`), typed
//! (docs/engine/wide-geometry.md, "Pane numbers").
//!
//! At game start and on a structure switch, retail walks the structure's
//! surfaces with the breakable flag, then each cluster's instances' ones,
//! and gives each pane not yet in a live group a number: the structure's
//! pane `b` keeps it at `[0x4ea960 + b]`, instance `i`'s at
//! `[0x4eaa60 + 8 * i + b]` (bytes), and the number's pair (instance,
//! pane) at `[0x4eca80 + 8 * n]`. Numbers go in groups of 32; a group's
//! first pane makes the group (`0xa8e90` for the structure; inline for an
//! instance, a sync record from `0x8a110` and three virtual calls on a
//! host) and counts it at `[0x4ea95c]`. At the end `[0x4ea958]` is the
//! count of numbers, and with game mode 4 the groups are cleared.
//!
//! The surfaces are read through [`PaneGeometry`]: a retail header at its
//! words (`+0x28` the count, `+0x2c` the block), a wide map's empty header
//! as the wide BSP it names. A 257th number would write past the pairs'
//! table into the glass mask's pointer: retail's maps stop short of it; a
//! wide map that reaches it is a gap, and its later panes take no number.

#[cfg(test)]
mod tests;

use super::*;

/// Pane to number: the structure's (`u8`), and each instance's eight.
pub const STRUCTURE_NUMBERS: u32 = 0x004e_a960;
pub const INSTANCE_NUMBERS: u32 = 0x004e_aa60;
/// Per number: the instance (none: the structure) and the pane.
pub const PAIRS: u32 = 0x004e_ca80;
/// The eight groups' sync handles (none: not live).
pub const GROUPS: u32 = 0x004e_ca60;
/// The groups made, and the numbers given.
pub const GROUPS_MADE: u32 = 0x004e_a95c;
pub const NUMBERS: u32 = 0x004e_a958;
/// The game's globals (`+0xc` the mode byte) and the network's.
pub const GAME: u32 = 0x004e_6948;
pub const NETWORK: u32 = 0x004c_f77c;
/// The callees.
pub const GROUP_NEW: u32 = 0x000a_8e90;
pub const SYNC_NEW: u32 = 0x0008_a110;
pub const CALLS: &[u32] = &[GROUP_NEW, SYNC_NEW];

/// The body's frame: `0x2c` bytes of locals, four registers.
const FRAME: u32 = 0x3c;
/// The pairs' table holds 256 numbers.
const MAX_NUMBERS: u32 = 256;

/// `0x185630 (ret 0)`.
pub async fn pane_numbers_entry(cx: Cx) -> EntryResult {
    pane_numbers(&cx).await;
    Ok(Ret::new(0, 0))
}

/// The game's mode byte, `movsx`.
fn mode(g: &G) -> i32 {
    i32::from(g.u8(g.u32(GAME).wrapping_add(0xc)) as i8)
}

/// Whether the pane whose number byte is `number` takes a new one: its
/// group is not live. Retail compares the byte, `movzx`, with -1, which it
/// never is: a pane with no number (`0xff`) reads group 7.
fn renumbered(g: &G, number: u8) -> bool {
    g.u32(GROUPS + u32::from(number >> 5) * 4) == NONE
}

/// The breakable bytes of the BSP's flagged surfaces, in order. A guest
/// word that does not read stops the game as retail's would; a wide BSP's
/// is a gap and none of its panes is numbered.
fn panes_of(cx: &Cx, header: u32) -> Vec<u32> {
    let read = cx.read(|m| -> Result<Vec<u32>, Unread> {
        let geo = Geometry::of(m, header)?;
        let mut out = Vec::new();
        let mut i = 0;
        while (i as i32) < geo.surface_count()? as i32 {
            let s = geo.surface(i)?;
            if s.flags & BREAKABLE_FLAG != 0 {
                out.push(u32::from(s.breakable));
            }
            i += 1;
        }
        Ok(out)
    });
    match read {
        Ok(v) => v,
        Err(Unread::Guest(f)) => panic!("pane numbers: guest word {:#010x} does not read", f.addr),
        Err(e) => logging::gap!(Vec::new(), "pane numbers: BSP header {header:#x}: {e}; none of its panes is numbered"),
    }
}

struct Numbering<'a> {
    cx: &'a Cx,
    frame: Frame,
    next: u32,
    /// The groups this call made (retail's eight bytes at `E-8`).
    made: [bool; 8],
}

impl Numbering<'_> {
    /// Numbers pane `pane` of `instance` (none: the structure), whose
    /// number byte is at `slot`. False once the pairs' table is full.
    async fn number(&mut self, instance: u32, pane: u32, slot: u32) -> bool {
        let g = G(self.cx);
        if !renumbered(&g, g.u8(slot)) {
            return true;
        }
        let n = self.next;
        if n == MAX_NUMBERS {
            return logging::gap!(
                false,
                "pane numbers: a 257th pane (instance {instance:#x}, pane {pane}) would overrun the pairs' table; it and later panes take no number"
            );
        }
        let group = n >> 5;
        g.put_u8(slot, n as u8);
        g.put(PAIRS + 8 * n, &[instance, pane]);
        if !self.made[group as usize] {
            if instance == NONE {
                let call = GuestCall::new(GROUP_NEW).edi(group);
                callouts::call(self.cx, "pane numbers a8e90", self.frame.below(call)).await;
            } else {
                self.sync_record(group).await;
            }
            g.put(GROUPS_MADE, &[g.u32(GROUPS_MADE).wrapping_add(1)]);
            self.made[group as usize] = true;
            if mode(&g) == 4 {
                g.put(GROUPS + 4 * group, &[group]);
            }
        }
        self.next = n + 1;
        true
    }

    /// `0x185857..0x185936`: on a host in mode 5 whose network state is 4,
    /// an instance's new group gets a sync record.
    async fn sync_record(&self, group: u32) {
        let g = G(self.cx);
        let mode = mode(&g);
        if !(4..=5).contains(&mode) || mode == 4 {
            return;
        }
        let state = g.u32(g.u32(NETWORK).wrapping_add(8));
        if state != 4 {
            return;
        }
        let list = g.u32(g.u32(NETWORK).wrapping_add(4)).wrapping_add(0x2098);
        let call = GuestCall::new(SYNC_NEW).args([list, 8]);
        let handle = callouts::call(self.cx, "pane numbers 8a110", self.frame.below(call)).await.eax;
        if handle == NONE {
            return;
        }
        let at = (handle & 0x3ff) << 5;
        g.put(at.wrapping_add(list).wrapping_add(0x1c), &[group]);
        let list = g.u32(g.u32(NETWORK).wrapping_add(4)).wrapping_add(0x2098);
        let record = at.wrapping_add(list).wrapping_add(0x14);
        let kind = g.u16(record + 4) as i16 as i32 as u32;
        let object = g.u32(g.u32(list + 0x10).wrapping_add(kind.wrapping_mul(4)).wrapping_add(4));
        let w = |o: u32| g.u32(record.wrapping_add(o));
        let method = |o: u32| g.u32(g.u32(object).wrapping_add(o));
        let call = GuestCall::new(method(0x48)).ecx(object).args([record, w(0x10), w(0x14)]);
        callouts::call(self.cx, "pane numbers sync record (virtual 48)", self.frame.below(call)).await;
        let call = GuestCall::new(method(0x4c)).ecx(object).args([w(0x10), w(0x14), w(0x18), w(0x1c)]);
        callouts::call(self.cx, "pane numbers sync record (virtual 4c)", self.frame.below(call)).await;
        g.put_u8(record + 6, 1);
        let call = GuestCall::new(method(0x10)).ecx(object);
        let bits = callouts::call(self.cx, "pane numbers sync record (virtual 10)", self.frame.below(call)).await.eax;
        g.put(record + 0xc, &[(1u32 << (bits & 31)).wrapping_sub(1)]);
        if group < 8 {
            g.put(GROUPS + 4 * group, &[handle]);
        }
    }
}

async fn pane_numbers(cx: &Cx) {
    let g = G(cx);
    let entry = cx.entry().esp;
    let mut run = Numbering { cx, frame: Frame { entry, base: entry.wrapping_sub(FRAME) }, next: 0, made: [false; 8] };
    let s = g.u32(STRUCTURE);
    'all: {
        for pane in panes_of(cx, g.u32(STRUCTURE_BSP)) {
            if !run.number(NONE, pane, STRUCTURE_NUMBERS + pane).await {
                break 'all;
            }
        }
        let mut c = 0u32;
        while (c as i32) < g.u32(s + 0x9c) as i32 {
            let cluster = g.u32(s + 0xa0).wrapping_add(c.wrapping_mul(0xb0));
            let mut k = 0u32;
            while (k as i32) < g.u32(cluster + 0x98) as i32 {
                let instance = g.u16(g.u32(cluster + 0x9c).wrapping_add(2 * k)) as i16 as i32 as u32;
                let placement = g.u32(s + 0x144).wrapping_add(instance.wrapping_mul(0x58));
                let definition = g.u16(placement.wrapping_add(0x34)) as i16 as i32 as u32;
                let header = g.u32(s + 0x13c).wrapping_add(definition.wrapping_mul(0xc8)).wrapping_add(0x70);
                for pane in panes_of(cx, header) {
                    let slot = INSTANCE_NUMBERS.wrapping_add(instance.wrapping_mul(8)).wrapping_add(pane);
                    if !run.number(instance, pane, slot).await {
                        break 'all;
                    }
                }
                k += 1;
            }
            c += 1;
        }
    }
    if mode(&g) == 4 {
        g.put(GROUPS_MADE, &[0]);
        g.put(GROUPS, &[NONE; 8]);
    }
    g.put(NUMBERS, &[run.next]);
}
