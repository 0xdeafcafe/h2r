//! The path state's records, open list and sector hash: what the sector-graph search (`2713f0`, `2715a0`,
//! `271630`) writes and its readers (`272700`, `270750`, `270640`, `270d90`, `270930`) read
//! (docs/engine/sim-ai/path-state.md).
//!
//! ```text
//! state + 0x00 .. 0xb0     the header: the request, the goal, the best record (+0x90), the record count (+0xae)
//!       + 0xb0             0x400 records of 0x44 bytes
//!       + 0x110b0          the open list: a count word, then (record word, cost word) from +0x110b2, entry 1 the root
//!       + 0x120b6          the sector hash: 4096 record words, probed from the sector's low nine bits times 8
//!       + 0x140b8 .. 1418a the movement words and the tail of the header
//! ```
//!
//! [`crate::Limits`] sets the record count (`path_records`, which also bounds the open list) and the cost at which a
//! record is dropped (`path_cost`). At retail's (`0x400`, `0x7fff`) everything is the guest block above, read and
//! written where it is, bit for bit as retail. Past either, the records, the open list and the hash are Rust-owned
//! ([`Wide`], one per state address, kept across entries): a record's index, heap position and cost are `u32`/`i32`,
//! the hash has at least four slots a record (a power of two, its bucket the sector's low bits times 8). The guest
//! block keeps the header (the best record, the record count, saturated to a word) and lends its record slots to a
//! guest call that takes a record's address ([`stage`], [`unstage`]): the lifted `272020` and `272810`, `26c4e0`
//! and `26d100` through `26f3f0`.
//!
//! Every function of this module takes the record's index as a `u32`, [`NONE`] for none (retail's `0xffff`). Retail
//! sometimes touches "record -1" (`state + 0x6c`, the header): the index [`NONE`] is that address in either storage.

use std::collections::BTreeMap;
use std::sync::Mutex;

use super::gm::{r8, r16, r32, w8, w16, w32};
use crate::cx::AiCx;

/// No record: retail's `0xffff`.
pub const NONE: u32 = u32::MAX;
/// Retail's records and open-list slots (`271630`, `271fd0`).
pub const RETAIL_RECORDS: usize = 0x400;
/// Retail's cost bound (`2713f0`, `271630`): a record's cost is a signed word.
pub const RETAIL_COST: i32 = 0x7fff;
/// The most records a state holds at any limit: the header's best word (`+0x90`) names one, `0xffff` none.
pub const MOST_RECORDS: usize = 0xffff;
/// Retail's hash slots (`2715a0` clears `0x1000` words).
const RETAIL_HASH: usize = 0x1000;

/// The record count word.
pub(crate) const COUNT: u32 = 0xae;
/// The first record.
pub(crate) const RECORDS: u32 = 0xb0;
/// The size of a record.
pub(crate) const RECORD: u32 = 0x44;
/// The open list's count word, and its first entry (entry 0 is never used).
pub(crate) const OPEN_COUNT: u32 = 0x110b0;
pub(crate) const OPEN: u32 = 0x110b2;
/// The sector hash.
pub(crate) const HASH: u32 = 0x120b6;

/// A record's offsets that hold an index, a position or a cost (the Rust-owned storage keeps them wide).
const BACK: u32 = 0;
const PARENT: u32 = 2;
const COST: u32 = 0x3c;
const OPEN_AT: u32 = 0x40;

/// A record's address in the guest block: retail's index word, sign extended (so [`NONE`] is `state + 0x6c`).
pub(crate) fn guest_record(b: u32, index: u32) -> u32 {
    let i = i32::from(index as u16 as i16);
    b.wrapping_add(RECORDS).wrapping_add((i * RECORD as i32) as u32)
}

/// A word of the guest block as an index: `0xffff` is [`NONE`].
pub(crate) fn index_of_word(w: u16) -> u32 {
    if w == 0xffff { NONE } else { u32::from(w) }
}

/// An index as the guest block's word.
pub(crate) fn word_of_index(i: u32) -> u16 {
    if i == NONE { 0xffff } else { i as u16 }
}

/// The state's shape at the store's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    /// Records, and open-list slots.
    pub records: u32,
    /// A record's integer cost must be under it.
    pub cost: i32,
    /// The hash's slots: a power of two, at least `0x1000`.
    pub hash: u32,
    /// Whether the records, open list and hash are Rust-owned.
    pub wide: bool,
}

impl Shape {
    pub(crate) fn of(l: &crate::Limits) -> Self {
        let records = if l.path_records > MOST_RECORDS {
            crate::gap!((), "path records past the header's word, held at 0xffff", 0x2715a0u32);
            MOST_RECORDS
        } else {
            l.path_records.max(1)
        };
        let cost = l.path_cost.max(1);
        let wide = records > RETAIL_RECORDS || cost > RETAIL_COST;
        let hash = if wide { RETAIL_HASH.max((records * 4).next_power_of_two()) } else { RETAIL_HASH };
        Self { records: records as u32, cost, hash: hash as u32, wide }
    }

    /// The first slot a sector probes: its low bits times 8 (retail: `(sector & 0x1ff) << 3`).
    pub(crate) fn bucket(&self, sector: u32) -> u32 {
        (sector & (self.hash / 8 - 1)) << 3
    }
}

pub(crate) fn shape(cx: &AiCx<'_>) -> Shape {
    Shape::of(&cx.ai.limits)
}

/// The Rust-owned state of one path state address, past retail's limits.
#[derive(Default)]
struct Wide {
    /// Each record's 0x44 bytes, as retail lays them out; the words [`BACK`], [`PARENT`], [`COST`] and [`OPEN_AT`]
    /// are the vectors below.
    bytes: Vec<[u8; RECORD as usize]>,
    back: Vec<u32>,
    parent: Vec<u32>,
    cost: Vec<i32>,
    open_at: Vec<u32>,
    count: u32,
    /// The open list: entry 0 unused, `open_count` one past the last.
    heap: Vec<(u32, i32)>,
    open_count: i32,
    hash: Vec<u32>,
}

impl Wide {
    /// Record `i`'s slot, the storage grown to hold it.
    fn rec(&mut self, i: u32) -> usize {
        let i = i as usize;
        if self.bytes.len() <= i {
            let n = i + 1;
            self.bytes.resize(n, [0; RECORD as usize]);
            self.back.resize(n, NONE);
            self.parent.resize(n, NONE);
            self.cost.resize(n, 0);
            self.open_at.resize(n, NONE);
        }
        i
    }

    fn slot(&mut self, at: u32) -> &mut (u32, i32) {
        let at = at as usize;
        if self.heap.len() <= at {
            self.heap.resize(at + 1, (NONE, 0));
        }
        &mut self.heap[at]
    }

    fn hold(&mut self, node: u32, at: u32) {
        // Retail's record -1 is the header; the wide list has no such record, and no search makes one.
        if node != NONE {
            let r = self.rec(node);
            self.open_at[r] = at;
        }
    }

    /// `271e50` over the wide list.
    fn sift_up(&mut self, start: u32) {
        let (node, key) = *self.slot(start);
        let mut at = start;
        while at > 1 {
            let parent = at >> 1;
            let (parent_node, parent_key) = *self.slot(parent);
            if key >= parent_key {
                break;
            }
            *self.slot(at) = (parent_node, parent_key);
            self.hold(parent_node, at);
            at = parent;
        }
        *self.slot(at) = (node, key);
        self.hold(node, at);
    }

    /// `271ef0` over the wide list: the lower child, the first of two equal.
    fn sift_down(&mut self, start: u32) {
        let (node, key) = *self.slot(start);
        let mut at = start;
        loop {
            let (mut best, mut best_node, mut best_key) = (at, node, key);
            for child in [at * 2, at * 2 + 1] {
                if i64::from(child) >= i64::from(self.open_count) {
                    break;
                }
                let (child_node, child_key) = *self.slot(child);
                if child_key < best_key {
                    (best, best_node, best_key) = (child, child_node, child_key);
                }
            }
            if best == at {
                break;
            }
            *self.slot(at) = (best_node, best_key);
            self.hold(best_node, at);
            at = best;
        }
        *self.slot(at) = (node, key);
        self.hold(node, at);
    }
}

/// The Rust-owned states, by the guest address of their block.
static WIDE: Mutex<BTreeMap<u32, Wide>> = Mutex::new(BTreeMap::new());

fn wide<R>(b: u32, f: impl FnOnce(&mut Wide) -> R) -> R {
    let mut states = WIDE.lock().unwrap_or_else(|e| e.into_inner());
    f(states.entry(b).or_default())
}

/// Where record `i` lives.
enum At {
    Guest(u32),
    Wide(usize),
}

fn at(cx: &AiCx<'_>, b: u32, i: u32) -> At {
    if i == NONE || !shape(cx).wide { At::Guest(guest_record(b, i)) } else { At::Wide(i as usize) }
}

fn wide_bytes<const N: usize>(b: u32, i: usize, off: u32) -> [u8; N] {
    wide(b, |w| {
        let r = w.rec(i as u32);
        let o = off as usize;
        std::array::from_fn(|k| w.bytes[r][o + k])
    })
}

fn set_wide_bytes(b: u32, i: usize, off: u32, v: &[u8]) {
    wide(b, |w| {
        let r = w.rec(i as u32);
        let o = off as usize;
        w.bytes[r][o..o + v.len()].copy_from_slice(v);
    });
}

/// Record `i`'s byte at `off`.
pub(crate) fn r8_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32) -> u8 {
    match at(cx, b, i) {
        At::Guest(a) => r8(cx, a + off),
        At::Wide(i) => wide_bytes::<1>(b, i, off)[0],
    }
}

pub(crate) fn r16_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32) -> u16 {
    match at(cx, b, i) {
        At::Guest(a) => r16(cx, a + off),
        At::Wide(i) => u16::from_le_bytes(wide_bytes(b, i, off)),
    }
}

pub(crate) fn r32_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32) -> u32 {
    match at(cx, b, i) {
        At::Guest(a) => r32(cx, a + off),
        At::Wide(i) => u32::from_le_bytes(wide_bytes(b, i, off)),
    }
}

pub(crate) fn rf_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32) -> f32 {
    f32::from_bits(r32_of(cx, b, i, off))
}

pub(crate) fn rv3_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32) -> [f32; 3] {
    [rf_of(cx, b, i, off), rf_of(cx, b, i, off + 4), rf_of(cx, b, i, off + 8)]
}

/// Record `i`'s point at `+0x18`: three floats and the sector word in the low half of the last.
pub(crate) fn point_of(cx: &mut AiCx<'_>, b: u32, i: u32) -> [u32; 4] {
    std::array::from_fn(|k| r32_of(cx, b, i, 0x18 + 4 * k as u32))
}

pub(crate) fn w8_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32, v: u8) {
    match at(cx, b, i) {
        At::Guest(a) => w8(cx, a + off, v),
        At::Wide(i) => set_wide_bytes(b, i, off, &[v]),
    }
}

pub(crate) fn w16_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32, v: u16) {
    match at(cx, b, i) {
        At::Guest(a) => w16(cx, a + off, v),
        At::Wide(i) => set_wide_bytes(b, i, off, &v.to_le_bytes()),
    }
}

pub(crate) fn w32_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32, v: u32) {
    match at(cx, b, i) {
        At::Guest(a) => w32(cx, a + off, v),
        At::Wide(i) => set_wide_bytes(b, i, off, &v.to_le_bytes()),
    }
}

pub(crate) fn wf_of(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32, v: f32) {
    w32_of(cx, b, i, off, v.to_bits());
}

/// A word of record `i` that holds an index or a position: the guest's word, or the wide vector.
fn link(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32) -> u32 {
    match at(cx, b, i) {
        At::Guest(a) => index_of_word(r16(cx, a + off)),
        At::Wide(i) => wide(b, |w| {
            let r = w.rec(i as u32);
            match off {
                BACK => w.back[r],
                PARENT => w.parent[r],
                _ => w.open_at[r],
            }
        }),
    }
}

fn set_link(cx: &mut AiCx<'_>, b: u32, i: u32, off: u32, v: u32) {
    match at(cx, b, i) {
        At::Guest(a) => w16(cx, a + off, word_of_index(v)),
        At::Wide(i) => wide(b, |w| {
            let r = w.rec(i as u32);
            match off {
                BACK => w.back[r] = v,
                PARENT => w.parent[r] = v,
                _ => w.open_at[r] = v,
            }
        }),
    }
}

/// `+0`: the record after this one, once `270750` has turned a chain about.
pub(crate) fn back(cx: &mut AiCx<'_>, b: u32, i: u32) -> u32 {
    link(cx, b, i, BACK)
}

pub(crate) fn set_back(cx: &mut AiCx<'_>, b: u32, i: u32, v: u32) {
    set_link(cx, b, i, BACK, v);
}

/// `+2`: the record this one was reached from.
pub(crate) fn parent(cx: &mut AiCx<'_>, b: u32, i: u32) -> u32 {
    link(cx, b, i, PARENT)
}

pub(crate) fn set_parent(cx: &mut AiCx<'_>, b: u32, i: u32, v: u32) {
    set_link(cx, b, i, PARENT, v);
}

/// `+0x40`: the record's open-list position, [`NONE`] once it is closed.
pub(crate) fn open_at(cx: &mut AiCx<'_>, b: u32, i: u32) -> u32 {
    link(cx, b, i, OPEN_AT)
}

pub(crate) fn set_open_at(cx: &mut AiCx<'_>, b: u32, i: u32, v: u32) {
    set_link(cx, b, i, OPEN_AT, v);
}

/// `+0x3c`: the record's integer cost (retail's signed word).
pub(crate) fn cost(cx: &mut AiCx<'_>, b: u32, i: u32) -> i32 {
    match at(cx, b, i) {
        At::Guest(a) => i32::from(r16(cx, a + COST) as i16),
        At::Wide(i) => wide(b, |w| {
            let r = w.rec(i as u32);
            w.cost[r]
        }),
    }
}

pub(crate) fn set_cost(cx: &mut AiCx<'_>, b: u32, i: u32, v: i32) {
    match at(cx, b, i) {
        At::Guest(a) => w16(cx, a + COST, v as u16),
        At::Wide(i) => wide(b, |w| {
            let r = w.rec(i as u32);
            w.cost[r] = v;
        }),
    }
}

/// The record count (`+0xae`).
pub(crate) fn count(cx: &mut AiCx<'_>, b: u32) -> u32 {
    if shape(cx).wide { wide(b, |w| w.count) } else { u32::from(r16(cx, b + COUNT)) }
}

/// Sets the record count; a wide state also leaves it in the header's word, held to `0xffff`.
pub(crate) fn set_count(cx: &mut AiCx<'_>, b: u32, n: u32) {
    if shape(cx).wide {
        wide(b, |w| w.count = n);
    }
    w16(cx, b + COUNT, n.min(0xffff) as u16);
}

/// The open list's count word: one past the last entry (1 is empty).
pub(crate) fn open_count(cx: &mut AiCx<'_>, b: u32) -> i32 {
    if shape(cx).wide { wide(b, |w| w.open_count) } else { i32::from(r16(cx, b + OPEN_COUNT) as i16) }
}

pub(crate) fn set_open_count(cx: &mut AiCx<'_>, b: u32, n: i32) {
    if shape(cx).wide {
        wide(b, |w| w.open_count = n);
    } else {
        w16(cx, b + OPEN_COUNT, n as u16);
    }
}

fn open_entry_at(b: u32, pos: i32) -> u32 {
    b.wrapping_add((pos.wrapping_mul(4)) as u32).wrapping_add(OPEN)
}

/// The open list's entry `pos`: its record and its cost.
pub(crate) fn open_entry(cx: &mut AiCx<'_>, b: u32, pos: i32) -> (u32, i32) {
    if shape(cx).wide {
        wide(b, |w| *w.slot(pos as u32))
    } else {
        let at = open_entry_at(b, pos);
        (index_of_word(r16(cx, at)), i32::from(r16(cx, at + 2) as i16))
    }
}

pub(crate) fn set_open_entry(cx: &mut AiCx<'_>, b: u32, pos: i32, node: u32, key: i32) {
    if shape(cx).wide {
        wide(b, |w| *w.slot(pos as u32) = (node, key));
    } else {
        let at = open_entry_at(b, pos);
        w16(cx, at, word_of_index(node));
        w16(cx, at + 2, key as u16);
    }
}

/// The cost of the open list's entry `pos`, its record left as it is.
pub(crate) fn set_open_key(cx: &mut AiCx<'_>, b: u32, pos: i32, key: i32) {
    if shape(cx).wide {
        wide(b, |w| w.slot(pos as u32).1 = key);
    } else {
        w16(cx, open_entry_at(b, pos) + 2, key as u16);
    }
}

/// `271e50`: the entry at `pos` moves up the open list.
pub(crate) fn sift_up(cx: &mut AiCx<'_>, b: u32, pos: i32) {
    if shape(cx).wide {
        wide(b, |w| w.sift_up(pos as u32));
    } else {
        super::refs::path_heap_bubble_up(cx, b, pos as i16);
    }
}

/// `271ef0`: the entry at `pos` moves down the open list.
pub(crate) fn sift_down(cx: &mut AiCx<'_>, b: u32, pos: i32) {
    if shape(cx).wide {
        wide(b, |w| w.sift_down(pos as u32));
    } else {
        super::refs::path_heap_bubble_down(cx, b, pos as i16);
    }
}

/// `271fd0`: the record and its cost join the open list's end and move up; nothing happens when the list holds
/// the limit's slots (counted in [`crate::stats::path_state`]).
pub(crate) fn push(cx: &mut AiCx<'_>, b: u32, node: u32, key: i32) {
    let s = shape(cx);
    let count = open_count(cx, b);
    if count >= s.records as i32 {
        crate::stats::note_full_open();
        return;
    }
    if s.wide {
        wide(b, |w| {
            w.open_count = count + 1;
            *w.slot(count as u32) = (node, key);
            w.sift_up(count as u32);
        });
    } else {
        super::refs::path_heap_insert(cx, b, word_of_index(node), key as i16);
    }
}

/// The hash's slot `slot`.
pub(crate) fn hash_get(cx: &mut AiCx<'_>, b: u32, slot: u32) -> u32 {
    if shape(cx).wide {
        wide(b, |w| w.hash.get(slot as usize).copied().unwrap_or(NONE))
    } else {
        index_of_word(r16(cx, b + HASH + 2 * slot))
    }
}

pub(crate) fn hash_set(cx: &mut AiCx<'_>, b: u32, slot: u32, i: u32) {
    let s = shape(cx);
    if s.wide {
        wide(b, |w| {
            if w.hash.len() != s.hash as usize {
                w.hash = vec![NONE; s.hash as usize];
            }
            w.hash[slot as usize] = i;
        });
    } else {
        w16(cx, b + HASH + 2 * slot, word_of_index(i));
    }
}

/// `2715a0`'s clear: every slot of the hash none.
pub(crate) fn hash_clear(cx: &mut AiCx<'_>, b: u32) {
    let s = shape(cx);
    if s.wide {
        wide(b, |w| w.hash = vec![NONE; s.hash as usize]);
    } else {
        for i in 0..RETAIL_HASH as u32 {
            w16(cx, b + HASH + 2 * i, 0xffff);
        }
    }
}

/// Lends record `i` to a guest call that takes its address: the guest's own record, or, for a wide state, its bytes
/// copied into the guest block's record slot `slot` (the block's records are unused then). [`unstage`] takes back what
/// the callee wrote.
pub(crate) fn stage(cx: &mut AiCx<'_>, b: u32, i: u32, slot: u32) -> u32 {
    match at(cx, b, i) {
        At::Guest(a) => a,
        At::Wide(i) => {
            let bytes = wide(b, |w| {
                let r = w.rec(i as u32);
                w.bytes[r]
            });
            let a = guest_record(b, slot);
            cx.mem_write(a, &bytes);
            a
        }
    }
}

/// Takes back a record [`stage`] lent to a guest call.
pub(crate) fn unstage(cx: &mut AiCx<'_>, b: u32, i: u32, slot: u32) {
    if let At::Wide(i) = at(cx, b, i) {
        let mut bytes = [0u8; RECORD as usize];
        cx.mem_read(guest_record(b, slot), &mut bytes);
        wide(b, |w| {
            let r = w.rec(i as u32);
            w.bytes[r] = bytes;
        });
    }
}

/// `272700` (`edx` the path state, `esi` a sector; the record in `ax`, `0xffff` for none): the state's record at the
/// sector, from its hash. The probe starts at the sector's low nine bits times 8 and steps one slot at a time,
/// wrapping at 4096, until a slot holds none or a record whose sector (`+8`, a dword) is the key. Retail would spin
/// on a full table with no match; at most one probe a slot is made here, and none is the answer then.
pub fn path_node_from_hash_table(cx: &mut AiCx<'_>, b: u32, key: u32) -> u16 {
    word_of_index(find(cx, b, key))
}

/// [`path_node_from_hash_table`] at any limit: the index, [`NONE`] for none.
pub(crate) fn find(cx: &mut AiCx<'_>, b: u32, key: u32) -> u32 {
    let s = shape(cx);
    let mut slot = s.bucket(key);
    for _ in 0..s.hash {
        let found = hash_get(cx, b, slot);
        slot = (slot + 1) & (s.hash - 1);
        if found == NONE || r32_of(cx, b, found, 8) == key {
            return found;
        }
    }
    crate::gap!((), "path state's hash full with no record for the sector", 0x272700u32);
    NONE
}

/// Forgets the Rust-owned storage of a state (a test's, or a block that is freed).
#[cfg(test)]
pub(crate) fn forget(b: u32) {
    WIDE.lock().unwrap_or_else(|e| e.into_inner()).remove(&b);
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
