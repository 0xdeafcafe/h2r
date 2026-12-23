//! Index spans in the section's original u16 stream, as emitted by
//! the geometry handler (0x4d0b0) through the standard emitter (0x4daa0).

use std::ops::Range;

use super::objects::RECORD_SUBPARTS;
use crate::GuestRead;

const SUBPART_SIZE: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Memory,
    Indices,
}

fn add(base: u32, offset: u32) -> Result<u32, Refusal> {
    base.checked_add(offset).ok_or(Refusal::Memory)
}

fn word(m: &dyn GuestRead, base: u32, offset: u32) -> Result<u32, Refusal> {
    m.read_u32(add(base, offset)?).ok_or(Refusal::Memory)
}

fn half(m: &dyn GuestRead, base: u32, offset: u32) -> Result<u16, Refusal> {
    let value = word(m, base, offset & !3)?;
    Ok((value >> (8 * (offset & 3))) as u16)
}

/// Raw index spans the standard emitter submits for this section part.
pub(crate) fn emissions(m: &dyn GuestRead, geometry: u32, part: u32, flags: u32, bitmap: u32,
    strip: bool) -> Result<Vec<Range<u32>>, Refusal> {
    let subparts = word(m, geometry, 8)?;
    if flags & RECORD_SUBPARTS == 0 || bitmap == 0 || subparts == 0 {
        let first = u32::from(half(m, part, 6)?);
        let count = u32::from(half(m, part, 8)?);
        return Ok(std::iter::once(first..first + count).collect());
    }
    let first = half(m, part, 10)? as i16;
    let count = half(m, part, 12)? as i16;
    let mut spans: Vec<Range<u32>> = Vec::new();
    if count <= 0 {
        return Ok(spans);
    }
    let first = u32::try_from(first).map_err(|_| Refusal::Indices)?;
    let end = first + count as u32;
    if end > subparts {
        return Err(Refusal::Indices);
    }
    let entries = word(m, geometry, 12)?;
    if entries == 0 {
        return Err(Refusal::Indices);
    }
    let mut bits = 0;
    for i in first..end {
        if i == first || i % 32 == 0 {
            bits = word(m, bitmap, (i / 32) * 4)?;
        }
        if bits & (1 << (i % 32)) == 0 {
            continue;
        }
        let indices = word(m, entries, i * SUBPART_SIZE)?;
        let start = indices & 0xffff;
        let end = start + (indices >> 16);
        if !strip && let Some(previous) = spans.last_mut() && previous.end == start {
            previous.end = end;
        } else {
            spans.push(start..end);
        }
    }
    Ok(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;

    const GEOMETRY: u32 = 0x4000;
    const PART: u32 = 0x5000;
    const SUBPARTS: u32 = 0x6000;
    const BITMAP: u32 = 0x7000;

    #[test]
    fn visibility_crosses_words_and_only_adjacent_list_ranges_merge() {
        let mut m = Mem::default();
        m.w(GEOMETRY + 8, 35);
        m.w(GEOMETRY + 12, SUBPARTS);
        m.w(PART + 8, 31 << 16);
        m.w(PART + 12, 4);
        m.w(BITMAP, 1 << 31);
        m.w(BITMAP + 4, 0b101);
        for (i, start) in [(31, 4), (32, 7), (34, 13)] {
            m.w(SUBPARTS + i * SUBPART_SIZE, 3 << 16 | start);
        }
        let spans = |m: &Mem, strip| emissions(m, GEOMETRY, PART, RECORD_SUBPARTS, BITMAP, strip);
        assert_eq!(spans(&m, false).unwrap(), [4..10, 13..16]);
        assert_eq!(spans(&m, true).unwrap(), [4..7, 7..10, 13..16]);
        m.w(BITMAP, 0);
        m.w(BITMAP + 4, 0);
        assert!(spans(&m, true).unwrap().is_empty());
    }

    #[test]
    fn whole_part_needs_no_bitmap_and_invalid_slices_fail_before_reading_one() {
        let mut m = Mem::default();
        m.w(GEOMETRY + 8, 2);
        m.w(PART + 4, 9 << 16);
        m.w(PART + 8, 1 << 16 | 6);
        m.w(PART + 12, 2);
        let spans = |m: &Mem, flags, bitmap| emissions(m, GEOMETRY, PART, flags, bitmap, false);
        assert_eq!(spans(&m, RECORD_SUBPARTS, 0).unwrap(), [9..15]);
        assert_eq!(spans(&m, 0, BITMAP).unwrap(), [9..15]);
        assert_eq!(spans(&m, RECORD_SUBPARTS, BITMAP), Err(Refusal::Indices));
        m.w(PART + 8, 0xffff_0006);
        assert_eq!(spans(&m, RECORD_SUBPARTS, BITMAP), Err(Refusal::Indices));
        m.w(PART + 8, 6);
        assert_eq!(spans(&m, RECORD_SUBPARTS, BITMAP), Err(Refusal::Memory));
    }
}
