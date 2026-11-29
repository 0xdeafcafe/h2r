//! `114c60 (unit)`: the unit's dialogue block, the timers of the line it
//! speaks and the sound that carries it.

use guest_layout::Datum;

use super::{UnitHost, fistp, rec, rec_mut};
use crate::ObjectRecord;
use crate::unit_part::UnitPart;

/// The block's fields, from its start.
mod at {
    /// The flags word the line starts with.
    pub const FLAGS: usize = 0x08;
    /// The line's word: positive while a line plays; cleared at its end.
    pub const LINE: usize = 0x0c;
    /// The line's own word, passed to the sound calls.
    pub const WORD: usize = 0x0e;
    /// The speaker's datum.
    pub const SPEAKER: usize = 0x10;
    /// The record `20b140` fills.
    pub const RECORD: usize = 0x18;
    /// The sound handle, none until `20b140` makes one.
    pub const SOUND: usize = 0x1c;
    /// The record `20d220` and `20d570` read.
    pub const SOUND_RECORD: usize = 0x20;
    /// Timers, words: the refill and the count it is refilled from.
    pub const REFILL: usize = 0x3c;
    pub const REFILL_SOURCE: usize = 0x3e;
    pub const TIMER_40: usize = 0x40;
    pub const TIMER_42: usize = 0x42;
    /// Bytes: the line has started; the sound has stepped; the lead timer
    /// has run out once.
    pub const STARTED: usize = 0x48;
    pub const SOUND_STEPPED: usize = 0x49;
    pub const LEAD_SET: usize = 0x4a;
    pub const TIMER_4C: usize = 0x4c;
    pub const TIMER_4E: usize = 0x4e;
    pub const TIMER_50: usize = 0x50;
    /// The playing line's handle, none after its timer.
    pub const HANDLE: usize = 0x54;
}

fn word(r: &ObjectRecord, base: usize, off: usize) -> u16 {
    let at = base + off;
    u16::from_le_bytes(r.body[at..at + 2].try_into().expect("two bytes"))
}

fn dword(r: &ObjectRecord, base: usize, off: usize) -> u32 {
    let at = base + off;
    u32::from_le_bytes(r.body[at..at + 4].try_into().expect("four bytes"))
}

fn set_word(r: &mut ObjectRecord, base: usize, off: usize, v: u16) {
    let at = base + off;
    r.body[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn set_dword(r: &mut ObjectRecord, base: usize, off: usize, v: u32) {
    let at = base + off;
    r.body[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// The block's offset in the unit's body, checked to hold the block's
/// fields.
fn block(r: &ObjectRecord, unit: Datum) -> usize {
    let at = i64::from(r.unit_field(UnitPart::DIALOGUE_OFFSET));
    let base = usize::try_from(at).ok().filter(|b| b + at::HANDLE + 4 <= r.body.len());
    base.unwrap_or_else(|| {
        panic!(
            "unit_update::dialogue: the block at body{at:+#x} is outside the {:#x}-byte body of {unit:?}",
            r.body.len()
        )
    })
}

/// `dec` a positive word timer.
fn count_down(r: &mut ObjectRecord, base: usize, off: usize) {
    let v = word(r, base, off);
    if (v as i16) > 0 {
        set_word(r, base, off, v - 1);
    }
}

/// The block's timers count down: the refill (`+3c`, refilled from `+3e`'s
/// count through the host's scale of the tick rate), `+42` and `+40`. While
/// a line plays (`+c` positive): it starts once (`+48`; `20b140` when it
/// has no sound, `1891d0` for its handle, `20d220` begins the sound); then
/// `+4e` counts down, and `+4c` (clearing the handle at 0) or, when `+4c`
/// is not running, the lead flag (`+4a`) is set and `+50` counts down;
/// `20d570` steps the sound once (`+49`) when `+4e` is out, and `20fd50`
/// ends it, and `+c` clears, when `+4c` and `+50` are out too. Last, the
/// body's `+208` moves toward zero by a step clamped to the host's range.
pub async fn dialogue<H: UnitHost>(h: &mut H, unit: Datum) {
    let rate = f32::from(h.tick_rate());
    let scale = h.dialogue_scale();
    let (low, high) = h.dialogue_step();
    let base = block(rec(h.table(), "dialogue", unit.raw()), unit);
    {
        let r = rec_mut(h.table_mut(), "dialogue", unit.raw());
        let v = word(r, base, at::REFILL);
        if (v as i16) > 0 {
            let v = v - 1;
            set_word(r, base, at::REFILL, v);
            if v == 0 {
                let w = word(r, base, at::REFILL_SOURCE);
                if (w as i16) > 0 {
                    set_word(r, base, at::REFILL_SOURCE, w - 1);
                    set_word(r, base, at::REFILL, fistp(rate * scale) as u16);
                }
            }
        }
        count_down(r, base, at::TIMER_42);
        count_down(r, base, at::TIMER_40);
    }
    let playing = |h: &H| (word(rec(h.table(), "dialogue", unit.raw()), base, at::LINE) as i16) > 0;
    let quiet = |h: &H, off: usize| word(rec(h.table(), "dialogue", unit.raw()), base, off) == 0;
    let stepped = |h: &H| rec(h.table(), "dialogue", unit.raw()).body[base + at::SOUND_STEPPED] != 0;
    if playing(h) {
        let (started, speaker, sound, flags) = {
            let r = rec(h.table(), "dialogue", unit.raw());
            (r.body[base + at::STARTED] != 0, dword(r, base, at::SPEAKER), dword(r, base, at::SOUND), dword(r, base, at::FLAGS))
        };
        if !started {
            if speaker != u32::MAX {
                if sound == u32::MAX {
                    h.dialogue_voice(unit, Datum(speaker), base + at::RECORD).await;
                }
                // The speaker is read again: the voice call may have set it.
                let speaker = dword(rec(h.table(), "dialogue", unit.raw()), base, at::SPEAKER);
                let handle = h.dialogue_start(unit, flags, Datum(speaker), base + at::RECORD).await;
                set_dword(rec_mut(h.table_mut(), "dialogue", unit.raw()), base, at::HANDLE, handle);
            }
            let (sound, line) = {
                let r = rec(h.table(), "dialogue", unit.raw());
                (dword(r, base, at::SOUND), word(r, base, at::WORD))
            };
            h.dialogue_sound_begin(unit, sound, line, base + at::SOUND_RECORD).await;
            rec_mut(h.table_mut(), "dialogue", unit.raw()).body[base + at::STARTED] = 1;
        }
        {
            let r = rec_mut(h.table_mut(), "dialogue", unit.raw());
            count_down(r, base, at::TIMER_4E);
            let v = word(r, base, at::TIMER_4C);
            if (v as i16) > 0 {
                let v = v - 1;
                set_word(r, base, at::TIMER_4C, v);
                if v == 0 {
                    set_dword(r, base, at::HANDLE, u32::MAX);
                }
            } else {
                if r.body[base + at::LEAD_SET] == 0 {
                    r.body[base + at::LEAD_SET] = 1;
                }
                count_down(r, base, at::TIMER_50);
            }
        }
        if playing(h) {
            if quiet(h, at::TIMER_4E) && !stepped(h) {
                sound_step(h, unit, base).await;
            }
            if playing(h) && quiet(h, at::TIMER_4C) && quiet(h, at::TIMER_50) {
                if !stepped(h) {
                    sound_step(h, unit, base).await;
                }
                let sound = dword(rec(h.table(), "dialogue", unit.raw()), base, at::SOUND);
                if sound != u32::MAX {
                    h.dialogue_sound_end(unit, sound).await;
                }
                set_word(rec_mut(h.table_mut(), "dialogue", unit.raw()), base, at::LINE, 0);
            }
        }
    }
    let r = rec_mut(h.table_mut(), "dialogue", unit.raw());
    let drift = r.unit_field(UnitPart::DIALOGUE_DECAY);
    // `0 - drift`, clamped: `comiss low, step; ja` takes the low bound,
    // else `comiss step, high; ja` takes the high one; an unordered
    // compare takes neither.
    let mut step = 0.0 - drift;
    if low > step {
        step = low;
    } else if step > high {
        step = high;
    }
    r.set_unit_field(UnitPart::DIALOGUE_DECAY, drift + step);
}

async fn sound_step<H: UnitHost>(h: &mut H, unit: Datum, base: usize) {
    let (sound, line) = {
        let r = rec(h.table(), "dialogue", unit.raw());
        (dword(r, base, at::SOUND), word(r, base, at::WORD))
    };
    h.dialogue_sound_step(unit, sound, line, base + at::SOUND_RECORD).await;
    rec_mut(h.table_mut(), "dialogue", unit.raw()).body[base + at::SOUND_STEPPED] = 1;
}
