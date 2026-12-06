//! The event dispatcher `0x1c7450(owner, element, playback, start, end,
//! context)`, `ret 0x18`, `ebx` the callback. It walks the element's three
//! event tables over the frames `[lo, hi)` between `start` and `end`, hands
//! each event to the callback and returns the mask of the first table's
//! kinds. Read from `h2 disasm 0x1c7450`:
//!
//! | Table | Count, array | Entry | Skipped when | Event record `+0 +2 +4 +8 +0xc +0x10` |
//! |---|---|---|---|---|
//! | 1 | `E+0x4c`, `E+0x50` | `{i16 kind, i16 frame}` | playback bit 7; the frame not in `[lo, hi)` | `0, frame, -1, kind, 0, 0x600008a`; the mask gets bit `kind` |
//! | 2 | `E+0x54`, `E+0x58` | `{u16 index, i16 frame, u32 value}` | playback bit 8; the frame; the record `[owner+0x18] + 12 * index` or its `+4` is `-1`; its flags `+8` ([`passes`]) | `1, frame, R+4, -1, flags, value` |
//! | 3 | `E+0x5c`, `E+0x60` | `{u16 index, i16 frame}` | playback bit 9; the frame; the record `[owner+0x20] + 12 * index`; the same flags | `2, frame, R+4, -1, flags, 0x600008a` |
//!
//! `lo` and `hi` are `start` and `end` in order (`end` and `start` when
//! `start` is above `end`). A frame is the entry's `i16` as a float; the
//! callback gets `(context, frame, &record)`. Tables 2 and 3 call only with
//! a callback. The callbacks are the first-person slots' ([`super::super::players_phases::finish::CALLBACKS`]),
//! Rust in [`crate::players_phases::slot::event_callback`].

use std::cmp::Ordering::{Equal, Greater};

use guest_layout::entry::GuestCall;
use sim_core::det::comiss;

use super::*;
use crate::players_phases::{finish::CALLBACKS, slot};

/// The record's constant word `+0x10` in tables 1 and 3.
const TAG: u32 = 0x0600_008a;
const NONE: u32 = u32::MAX;

fn frame_float(frame: i16) -> u32 {
    f32::from(frame).to_bits()
}

/// Whether the frame is in `[lo, hi)`: `jb` and `jbe` are both not taken.
fn within(frame: u32, lo: u32, hi: u32) -> bool {
    matches!(comiss(frame, lo), Some(Greater | Equal)) && comiss(hi, frame) == Some(Greater)
}

/// Tables 2 and 3's flag test: bit 1 needs playback `0x2000`, bit 2
/// `0x1000`; bit 4 refuses a backward step, bit 5 a forward one.
fn passes(flags: u32, playback: u32, start: u32, end: u32) -> bool {
    if flags & 2 != 0 && playback & 0x2000 == 0 {
        return false;
    }
    if flags & 4 != 0 && playback & 0x1000 == 0 {
        return false;
    }
    let mut ok = true;
    if flags & 0x10 != 0 && comiss(start, end) == Some(Greater) {
        ok = false;
    }
    if flags & 0x20 != 0 && comiss(end, start) == Some(Greater) {
        return false;
    }
    ok
}

/// One event: the record `[word 0, word 2, +4, +8, +0xc, +0x10]` written on
/// the dispatcher's frame, then the callback.
async fn deliver(
    cx: &impl Host,
    below: u32,
    callback: u32,
    context: u32,
    event: u32,
    frame: u32,
    words: [u16; 2],
    rest: [u32; 4],
) -> Result<(), EntryError> {
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u16(event, words[0])?;
        m.set_u16(event.wrapping_add(2), words[1])?;
        for (i, v) in rest.into_iter().enumerate() {
            m.set_u32(event.wrapping_add(4 + 4 * i as u32), v)?;
        }
        Ok(())
    })?;
    // The first-person slots' callbacks are Rust; another callback is a
    // guest function (`ebx` it, `(context, frame, event)`, `ret 0xc`), a
    // call its row must declare.
    match CALLBACKS.iter().position(|&c| c == callback) {
        Some(slot_index) => slot::event_callback(cx, below, slot_index as u32, context, event).await,
        None => {
            cx.call(GuestCall::new(callback).reserve(below).ebx(callback).args([context, frame, event]))
                .await?;
            Ok(())
        }
    }
}

/// `0x1c7450`: the event mask. `callback` is `ebx`, 0 for none.
#[allow(clippy::too_many_arguments)]
pub async fn dispatch_events(
    cx: &impl Host,
    below: u32,
    callback: u32,
    owner: u32,
    element: u32,
    playback: u32,
    start: u32,
    end: u32,
    context: u32,
) -> Result<u16, EntryError> {
    // The record on the dispatcher's own frame, under its callees'.
    let below = below.wrapping_add(0x30);
    let event = cx.esp().wrapping_sub(below);
    let (lo, hi) = if comiss(start, end) == Some(Greater) { (end, start) } else { (start, end) };
    let r32 = |at: u32| cx.read(|m| m.u32(at));
    let r16 = |at: u32| cx.read(|m| m.u16(at));
    let mut mask = 0u32;

    // Table 1.
    if playback & 0x80 == 0 {
        let count = r32(element.wrapping_add(0x4c))? as i32;
        for i in 0..count.max(0) as u32 {
            let entry = r32(element.wrapping_add(0x50))?.wrapping_add(i.wrapping_mul(4));
            let (kind, frame) = (r16(entry)? as i16, r16(entry.wrapping_add(2))? as i16);
            let float = frame_float(frame);
            if !within(float, lo, hi) {
                continue;
            }
            mask |= 1u32 << (i32::from(kind) as u32 & 31);
            if callback == 0 {
                continue;
            }
            deliver(cx, below, callback, context, event, float, [0, frame as u16], [NONE, i32::from(kind) as u32, 0, TAG]).await?;
        }
    }

    // Table 2.
    if playback & 0x100 == 0 {
        let count = r32(element.wrapping_add(0x54))? as i32;
        for i in 0..count.max(0) as u32 {
            let entry = r32(element.wrapping_add(0x58))?.wrapping_add(i.wrapping_mul(8));
            let (index, frame) = (r16(entry)?, r16(entry.wrapping_add(2))? as i16);
            let float = frame_float(frame);
            if !within(float, lo, hi) || index == 0xffff {
                continue;
            }
            let record = r32(owner.wrapping_add(0x18))?.wrapping_add((i32::from(index as i16) as u32).wrapping_mul(12));
            if record == 0 {
                continue;
            }
            let value = r32(record.wrapping_add(4))?;
            if value == NONE || callback == 0 {
                continue;
            }
            let flags = u32::from(r16(record.wrapping_add(8))?);
            if !passes(flags, playback, start, end) {
                continue;
            }
            let extra = r32(entry.wrapping_add(4))?;
            deliver(cx, below, callback, context, event, float, [1, frame as u16], [value, NONE, flags, extra]).await?;
        }
    }

    // Table 3.
    if playback & 0x200 == 0 {
        let count = r32(element.wrapping_add(0x5c))? as i32;
        for i in 0..count.max(0) as u32 {
            let entry = r32(element.wrapping_add(0x60))?.wrapping_add(i.wrapping_mul(4));
            let (index, frame) = (r16(entry)?, r16(entry.wrapping_add(2))? as i16);
            let float = frame_float(frame);
            if !within(float, lo, hi) || index == 0xffff {
                continue;
            }
            let record = r32(owner.wrapping_add(0x20))?.wrapping_add((i32::from(index as i16) as u32).wrapping_mul(12));
            if record == 0 {
                continue;
            }
            let value = r32(record.wrapping_add(4))?;
            if value == NONE || callback == 0 {
                continue;
            }
            let flags = u32::from(r16(record.wrapping_add(8))?);
            if !passes(flags, playback, start, end) {
                continue;
            }
            deliver(cx, below, callback, context, event, float, [2, frame as u16], [value, NONE, flags, TAG]).await?;
        }
    }
    Ok(mask as u16)
}
