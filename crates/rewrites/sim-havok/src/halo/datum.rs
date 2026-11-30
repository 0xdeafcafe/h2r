//! `datum_new` `0x0016b840` and `datum_delete` `0x0016ba40` on a journal
//! (docs/hooking/guest-layout/datum_new.md). See [`super`].
//!
//! Both take the array's header in `edx` and keep every other register but
//! `eax` and `ecx`: `edx` survives, which callers such as `0x00205680`
//! rely on (they read `[edx+0x44]` after the call). The memory is read and
//! written in the guest's order; an element address may be odd, so the
//! fills and the salt are byte-exact stores at any alignment.
use super::*;

/// The handle `datum_new` returns when the array is full.
pub const NONE: u32 = 0xffff_ffff;

/// Header fields (docs/hooking/guest-layout/datum_new.md, "Header layout").
mod at {
    pub const MAXIMUM: u32 = 0x20;
    pub const SIZE: u32 = 0x24;
    pub const FLAGS: u32 = 0x2a;
    pub const SCAN: u32 = 0x34;
    pub const HIGH: u32 = 0x38;
    pub const ACTIVE: u32 = 0x3c;
    pub const SALT: u32 = 0x40;
    pub const DATA: u32 = 0x44;
    pub const BITMAP: u32 = 0x48;
}

/// The most bytes a fill is modelled for: the guest would fault in
/// unmapped memory long before, and the journal is not a bulk store.
const FILL_LIMIT: u32 = 1 << 20;

fn field(j: &Journal, header: u32, off: u32) -> Result<u32, Fallback> {
    word(j, header.wrapping_add(off))
}

fn put_field(j: &mut Journal, header: u32, off: u32, v: u32) -> Result<(), Fallback> {
    put_word(j, header.wrapping_add(off), v)
}

/// A 16-bit load at any alignment.
fn half_any(j: &Journal, at: u32) -> Result<u16, Fallback> {
    if at & 1 == 0 {
        return half(j, at);
    }
    Ok(u16::from(byte(j, at)?) | u16::from(byte(j, at.wrapping_add(1))?) << 8)
}

/// A 16-bit store at any alignment.
fn put_half_any(j: &mut Journal, at: u32, v: u16) -> Result<(), Fallback> {
    if at & 1 == 0 {
        return put_half(j, at, v);
    }
    put_byte(j, at, v as u8)?;
    put_byte(j, at.wrapping_add(1), (v >> 8) as u8)
}

/// `rep stosd` of `dwords` copies of `value` then `rep stosb` of `bytes`
/// copies of its low byte, from `at`, at any alignment.
fn fill(j: &mut Journal, at: u32, dwords: u32, bytes: u32, value: u32) -> Result<(), Fallback> {
    if dwords > FILL_LIMIT / 4 {
        return Err(Fallback::Memory);
    }
    let mut p = at;
    for _ in 0..dwords {
        if p & 3 == 0 {
            put_word(j, p, value)?;
        } else {
            for k in 0..4 {
                put_byte(j, p.wrapping_add(k), (value >> (8 * k)) as u8)?;
            }
        }
        p = p.wrapping_add(4);
    }
    for _ in 0..bytes {
        put_byte(j, p, value as u8)?;
        p = p.wrapping_add(1);
    }
    Ok(())
}

/// The bitmap word holding slot's bit and the bit: `(slot >> 5)` is an
/// arithmetic shift.
fn bit_of(bitmap: u32, slot: u32) -> (u32, u32) {
    (bitmap.wrapping_add(((slot as i32 >> 5) as u32).wrapping_mul(4)), 1u32 << (slot & 31))
}

/// `datum_new` `0x0016b840`: `edx` the array header; `eax` the new handle
/// `(salt << 16) | slot` or [`NONE`] when the array is full, with nothing
/// written. `ecx` is clobbered (the fill leaves it zero), `edx` and every
/// other register but `eax` are kept.
///
/// The scan starts at the header's `+0x34` and takes the first clear
/// bitmap bit below the high-water mark `+0x38`, else the mark itself.
/// The bitmap and counters are written before the element is cleared, and
/// the salt is read after, as the guest does.
pub fn new(j: &mut Journal, header: u32) -> Result<u32, Fallback> {
    let mut scan = field(j, header, at::SCAN)?;
    let high = field(j, header, at::HIGH)?;
    let slot;
    if (scan as i32) < (high as i32) {
        let bitmap = field(j, header, at::BITMAP)?;
        let mut found = None;
        loop {
            let (word_at, bit) = bit_of(bitmap, scan);
            if word(j, word_at)? & bit == 0 {
                if scan != NONE {
                    found = Some(scan);
                }
                break;
            }
            let high_now = field(j, header, at::HIGH)?;
            scan = scan.wrapping_add(1);
            if (scan as i32) >= (high_now as i32) {
                break;
            }
        }
        match found {
            Some(s) => slot = s,
            None => match top(j, header, high)? {
                Some(s) => slot = s,
                None => return Ok(NONE),
            },
        }
    } else {
        match top(j, header, high)? {
            Some(s) => slot = s,
            None => return Ok(NONE),
        }
    }
    let size = field(j, header, at::SIZE)?;
    let data = field(j, header, at::DATA)?;
    let element = size.wrapping_mul(slot).wrapping_add(data);
    let bitmap = field(j, header, at::BITMAP)?;
    let (word_at, bit) = bit_of(bitmap, slot);
    let old = word(j, word_at)?;
    put_word(j, word_at, old | bit)?;
    let active = field(j, header, at::ACTIVE)?;
    let high_now = field(j, header, at::HIGH)?;
    let next = slot.wrapping_add(1);
    put_field(j, header, at::ACTIVE, active.wrapping_add(1))?;
    put_field(j, header, at::SCAN, next)?;
    if (high_now as i32) <= (slot as i32) {
        put_field(j, header, at::HIGH, next)?;
    }
    let size = field(j, header, at::SIZE)?;
    fill(j, element, size >> 2, size & 3, 0)?;
    let salt = half(j, header.wrapping_add(at::SALT))?;
    put_half_any(j, element, salt)?;
    let salt_at = header.wrapping_add(at::SALT);
    let bumped = half(j, salt_at)?.wrapping_add(1);
    put_half(j, salt_at, bumped)?;
    if half(j, salt_at)? == 0xffff {
        put_half(j, salt_at, 0x8000)?;
    }
    let stored = half_any(j, element)?;
    Ok((stored as i16 as i32 as u32) << 16 | slot)
}

/// `0x0016b87b`: no free slot below the mark, so the mark itself unless
/// it is at the capacity (signed) or `-1`.
fn top(j: &Journal, header: u32, high: u32) -> Result<Option<u32>, Fallback> {
    if (high as i32) >= (field(j, header, at::MAXIMUM)? as i32) || high == NONE {
        return Ok(None);
    }
    Ok(Some(high))
}

/// `datum_delete` `0x0016ba40`, `eax` the handle and `edx` the header:
/// only `handle & 0xffff` is used, with no range, salt or liveness check.
/// `eax` is the live count after (the return value of [`delete_count`]);
/// `ecx` is clobbered, `edx` and the rest are kept.
///
/// With the header's debug-fill flag (`+0x2a` bit 3) the element is first
/// filled with `0xba`; then the bitmap bit and the salt are cleared, the
/// scan start lowered, and when it was the top slot the high-water mark
/// walks down past free salts.
pub fn delete_count(j: &mut Journal, header: u32, handle: u32) -> Result<u32, Fallback> {
    let slot = handle & 0xffff;
    let data = field(j, header, at::DATA)?;
    let size = field(j, header, at::SIZE)?;
    let mut element = size.wrapping_mul(slot).wrapping_add(data);
    if (byte(j, header.wrapping_add(at::FLAGS))? >> 3) & 1 != 0 {
        fill(j, element, size >> 2, size & 3, 0xbaba_baba)?;
    }
    let bitmap = field(j, header, at::BITMAP)?;
    let (word_at, bit) = bit_of(bitmap, slot);
    let held = word(j, word_at)?;
    put_word(j, word_at, held & !bit)?;
    put_half_any(j, element, 0)?;
    if (slot as i32) < (field(j, header, at::SCAN)? as i32) {
        put_field(j, header, at::SCAN, slot)?;
    }
    let high = field(j, header, at::HIGH)?;
    if slot.wrapping_add(1) == high {
        let step = field(j, header, at::SIZE)?;
        loop {
            let mark = field(j, header, at::HIGH)?;
            element = element.wrapping_sub(step);
            let lowered = mark.wrapping_sub(1);
            put_field(j, header, at::HIGH, lowered)?;
            if (lowered as i32) <= 0 || half_any(j, element)? != 0 {
                break;
            }
        }
    }
    let count = field(j, header, at::ACTIVE)?.wrapping_sub(1);
    put_field(j, header, at::ACTIVE, count)?;
    Ok(count)
}

/// [`delete_count`] for the callers that ignore `eax`.
pub fn delete(j: &mut Journal, header: u32, handle: u32) -> Result<(), Fallback> {
    delete_count(j, header, handle).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Words;
    use std::collections::HashMap;

    struct Ram(HashMap<u32, u32>);

    impl Words for Ram {
        fn get(&self, addr: u32) -> Option<u32> {
            Some(*self.0.get(&addr).unwrap_or(&0))
        }
    }

    const H: u32 = 0x1000;
    const DATA: u32 = 0x2000;
    const BITMAP: u32 = 0x3000;

    fn array(capacity: u32, size: u32, flags: u8) -> Ram {
        let mut m = HashMap::new();
        m.insert(H + 0x20, capacity);
        m.insert(H + 0x24, size);
        m.insert(H + 0x28, u32::from(flags) << 16);
        m.insert(H + 0x34, 0);
        m.insert(H + 0x38, 0);
        m.insert(H + 0x3c, 0);
        m.insert(H + 0x40, 0x8123);
        m.insert(H + 0x44, DATA);
        m.insert(H + 0x48, BITMAP);
        Ram(m)
    }

    fn apply(ram: &mut Ram, writes: std::collections::BTreeMap<u32, u32>) {
        for (a, v) in writes {
            ram.0.insert(a, v);
        }
    }

    fn new_one(ram: &mut Ram) -> u32 {
        let mut j = Journal::new(ram);
        let h = new(&mut j, H).unwrap();
        let w = j.finish();
        apply(ram, w);
        h
    }

    fn del_one(ram: &mut Ram, handle: u32) -> u32 {
        let mut j = Journal::new(ram);
        let n = delete_count(&mut j, H, handle).unwrap();
        let w = j.finish();
        apply(ram, w);
        n
    }

    #[test]
    fn new_hands_out_slots_and_salts_in_order() {
        let mut ram = array(4, 8, 0);
        assert_eq!(new_one(&mut ram), 0x8123_0000);
        assert_eq!(new_one(&mut ram), 0x8124_0001);
        assert_eq!(ram.get(H + 0x38), Some(2));
        assert_eq!(ram.get(H + 0x3c), Some(2));
        assert_eq!(ram.get(H + 0x34), Some(2));
        assert_eq!(ram.get(BITMAP), Some(3));
    }

    #[test]
    fn a_full_array_answers_none_and_writes_nothing() {
        let mut ram = array(1, 4, 0);
        new_one(&mut ram);
        let mut j = Journal::new(&ram);
        assert_eq!(new(&mut j, H).unwrap(), NONE);
        assert_eq!(j.writes().count(), 0);
    }

    #[test]
    fn delete_frees_the_slot_and_new_reuses_it() {
        let mut ram = array(4, 8, 0);
        let a = new_one(&mut ram);
        let b = new_one(&mut ram);
        new_one(&mut ram);
        assert_eq!(del_one(&mut ram, a), 2);
        assert_eq!(ram.get(H + 0x34), Some(0));
        assert_eq!(ram.get(H + 0x38), Some(3));
        let again = new_one(&mut ram);
        assert_eq!(again & 0xffff, 0);
        assert_ne!(again, a);
        assert_eq!(del_one(&mut ram, b), 2);
    }

    #[test]
    fn deleting_the_top_slot_walks_the_mark_down_past_free_salts() {
        let mut ram = array(8, 8, 0);
        let a = new_one(&mut ram);
        let b = new_one(&mut ram);
        let c = new_one(&mut ram);
        del_one(&mut ram, b);
        del_one(&mut ram, c);
        assert_eq!(ram.get(H + 0x38), Some(1));
        del_one(&mut ram, a);
        assert_eq!(ram.get(H + 0x38), Some(0));
    }

    #[test]
    fn the_debug_fill_flag_fills_a_freed_element_with_0xba() {
        let mut ram = array(4, 7, 8);
        let a = new_one(&mut ram);
        new_one(&mut ram);
        del_one(&mut ram, a);
        // Seven bytes: a dword of 0xba, three bytes of 0xba, then the salt
        // cleared over the first two.
        assert_eq!(ram.get(DATA), Some(0xbaba_0000));
        assert_eq!(ram.get(DATA + 4).map(|v| v & 0x00ff_ffff), Some(0x00ba_baba));
    }

    #[test]
    fn the_salt_wraps_past_0xfffe_to_0x8000() {
        let mut ram = array(4, 4, 0);
        ram.0.insert(H + 0x40, 0xfffe);
        assert_eq!(new_one(&mut ram), 0xfffe_0000);
        assert_eq!(ram.get(H + 0x40), Some(0x8000));
    }

    #[test]
    fn an_odd_element_size_stores_the_salt_at_any_alignment() {
        let mut ram = array(4, 5, 0);
        new_one(&mut ram);
        let h = new_one(&mut ram);
        assert_eq!(h, 0x8124_0001);
        assert_eq!(del_one(&mut ram, h), 1);
        assert_eq!(ram.get(H + 0x38), Some(1));
    }
}
