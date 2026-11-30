//! `d6c80`, the area damage's victim pass, as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, slice K). Read at its address with
//! `h2 disasm`: `ebp` frame; the stack holds the damage record (`+0`, `0x88`
//! bytes: the definition's tag `+0`, flags `+4`, the points `+1c` and `+24`)
//! and an object to skip (`+1`); `ret 8`; `eax` the answer.
//!
//! The definition (tag `+0`, `[0x4e3b44]`-table, `+8`) gives the radius
//! `r`: the larger of its `+58` and `+68`, then of that and its `+04`
//! (each a strict `>` that falls to the second on equal or a NaN, as
//! `comiss` and `jbe` do). `bb050(0, mode, +1c, +24, r, list, 40h)` fills the
//! list with the objects in the sphere (`mode` is 3 when the definition's
//! flag word `+0c` has bit 1, else 0); the record's `+4` gets bit 0. When
//! the definition's `+64` exceeds `r`, the proximity table (`[0x4e8c24]`,
//! count `+38`, a bit per slot `+48`) is walked from its first slot: for
//! each live slot with an object (`+2c`), the object's topmost parent's
//! sphere (position `+30`, radius `+3c`) is tested against the point `+24`:
//! outside `(radius + r)` and inside `(radius + (+64))` appends the slot's
//! object to the list while it has room.
//!
//! Then each listed object other than the skipped one (and, when the flag
//! is set, only those whose `badc0(h, 3)` lookup is live with `+13c` set)
//! is looked up (`badc0(h, 3)`), the record copied and applied
//! (`d74e0(copy, h, 0)`), and remembered as the second answer; a live
//! lookup makes it the first answer when there is none yet, or when a fresh
//! lookup is live with `+13c` set. Unless the game mode is 4, `184250(record)`
//! ends it. The answer is the first handle, else the second.

use std::future::Future;

use guest_layout::Datum;

/// The retail list capacity, `bb050`'s last argument and the frame's
/// buffer. A limit is a parameter ([`AreaLimits`]).
pub const RETAIL_LIST: usize = 0x40;
/// The object kinds the area damage touches, as `badc0`'s mask: bits of
/// `1 << kind`.
pub const KIND_MASK: u32 = 3;
/// The query mode when the definition's flag asks for live victims only.
pub const MODE_LIVE: u32 = 3;
/// The definition flag word `+0c` bit that asks for [`MODE_LIVE`].
pub const FLAG_LIVE: u32 = 2;
/// The game mode in which `184250` is not run.
pub const MODE_SILENT: u8 = 4;

/// The limits the kernel runs under; [`AreaLimits::RETAIL`] holds retail's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaLimits {
    /// How many objects the victim list holds.
    pub list: usize,
}

impl AreaLimits {
    pub const RETAIL: AreaLimits = AreaLimits { list: RETAIL_LIST };
}

/// The definition's fields the pass reads, by offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AreaDef {
    pub r04: f32,
    pub r58: f32,
    pub r68: f32,
    pub r64: f32,
    pub flags: u32,
}

/// The reads, writes and calls the pass makes.
pub trait AreaHost {
    fn def(&self) -> AreaDef;
    /// The record's point `+24`.
    fn point(&self) -> [f32; 3];
    /// The record's `+4` bit 0.
    fn mark_used(&mut self);
    /// `bb050(0, mode, +1c, +24, radius, list, limit)`: how many it listed
    /// (a signed 16-bit count).
    fn query(&mut self, mode: u32, radius: f32, limit: usize) -> impl Future<Output = i32> + Send;
    fn list_get(&self, i: usize) -> Datum;
    fn list_set(&mut self, i: usize, h: Datum);
    /// The walk's cursor local (the frame's `+34`): retail keeps it in
    /// memory, so a host that owns the frame writes it. Called with all
    /// ones when the walk starts and with each live slot it reaches.
    fn set_cursor(&mut self, slot: i32);
    /// The proximity table's slot count.
    fn slot_count(&self) -> i32;
    /// The table's live bit for `slot`.
    fn slot_live(&self, slot: i32) -> bool;
    /// The slot's object (`+2c`); `None` for no element.
    fn slot_object(&self, slot: i32) -> Option<Datum>;
    /// The object's parent (`+14`).
    fn parent(&self, h: Datum) -> Datum;
    /// The object's position (`+30`) and radius (`+3c`).
    fn sphere(&self, h: Datum) -> ([f32; 3], f32);
    /// `badc0(eax: h; mask)`: the lookup, 0 for none.
    fn lookup(&mut self, h: Datum, mask: u32) -> impl Future<Output = u32> + Send;
    /// The lookup's word `+13c` is not none.
    fn has_slot(&self, found: u32) -> bool;
    /// Copies the record to the frame.
    fn snapshot(&mut self);
    /// `d74e0(copy, h, 0)`.
    fn apply(&mut self, h: Datum) -> impl Future<Output = ()> + Send;
    fn mode_is_silent(&self) -> bool;
    /// `184250(record)`.
    fn after(&mut self) -> impl Future<Output = ()> + Send;
}

fn root<H: AreaHost>(host: &H, mut at: Datum) -> Datum {
    loop {
        let parent = host.parent(at);
        if parent.is_none() {
            return at;
        }
        at = parent;
    }
}

/// `d6c80 (record: stack 0, skip: stack 1) -> eax`; `ret 8`.
pub async fn area<H: AreaHost>(host: &mut H, limits: &AreaLimits, skip: Datum) -> Datum {
    let d = host.def();
    let larger = if d.r58 > d.r68 { d.r58 } else { d.r68 };
    let r = if d.r04 > larger { d.r04 } else { larger };
    let mode = if d.flags & FLAG_LIVE != 0 { MODE_LIVE } else { 0 };
    let mut n = host.query(mode, r, limits.list).await;
    host.mark_used();
    let (mut first, mut second) = (Datum::NONE, Datum::NONE);
    if d.r64 > r {
        let p = host.point();
        let mut cursor = -1i32;
        host.set_cursor(cursor);
        'walk: loop {
            let mut slot = cursor.wrapping_add(1);
            let count = host.slot_count();
            if slot < 0 || slot >= count {
                break;
            }
            while !host.slot_live(slot) {
                slot += 1;
                if slot >= count {
                    break 'walk;
                }
            }
            cursor = slot;
            host.set_cursor(cursor);
            let Some(object) = host.slot_object(slot) else { break };
            if object.is_none() {
                continue;
            }
            let top = root(host, object);
            if n >= limits.list as i32 {
                continue;
            }
            let (pos, radius) = host.sphere(top);
            let (z, y, x) = (pos[2] - p[2], pos[1] - p[1], pos[0] - p[0]);
            let d2 = z * z + y * y + x * x;
            let near = radius + r;
            if near * near >= d2 {
                continue;
            }
            let far = d.r64 + radius;
            if !(far * far >= d2) {
                continue;
            }
            host.list_set(n as usize, object);
            n += 1;
        }
    }
    let mut i = 0usize;
    while (i as i32) < n {
        let h = host.list_get(i);
        i += 1;
        if d.flags & FLAG_LIVE != 0 {
            let found = host.lookup(h, KIND_MASK).await;
            if found == 0 || !host.has_slot(found) {
                continue;
            }
        }
        if h == skip {
            continue;
        }
        let found = host.lookup(h, KIND_MASK).await;
        host.snapshot();
        host.apply(h).await;
        second = h;
        if found == 0 {
            continue;
        }
        if first.is_none() {
            first = h;
        } else {
            let again = host.lookup(h, KIND_MASK).await;
            if again != 0 && host.has_slot(again) {
                first = h;
            }
        }
    }
    if !host.mode_is_silent() {
        host.after().await;
    }
    if first.is_none() { second } else { first }
}

#[cfg(test)]
mod tests;
