//! An opt-in predicate for automatic BSP switches in composite structures.
//! The Xbox `scnr` trigger stays 0x44 bytes. The trigger decoder at
//! `0x11c380` does not use the node index on world-space volumes or the
//! padding at +0x42. The switch record itself stays unchanged.

use std::ops::Range;

/// Xbox trigger volume stride.
pub const SIZE: usize = 0x44;
/// Offset of the first tagged word in the volume.
pub const FIRST: usize = 6;
const OBJECT: usize = 4;
const KILL: usize = 0x40;
const LAST: usize = 0x42;
// Each of the two inclusive indices fits in nine bits (the collision
// flood has 512 cluster marks). Both tags must match before switching.
const INDEX: u16 = 0x01ff;
const FIRST_TAG: u16 = 0xc600;
const LAST_TAG: u16 = 0x5a00;

/// Check the node word before reading the rest of a world-space volume.
pub fn tagged(first: u16) -> bool {
    first & !INDEX == FIRST_TAG
}

/// Mark a dedicated switch volume with the destination's half-open range
/// of global cluster indices. Its box and name remain available to tools.
/// Reject invalid sizes and ranges without modifying the record.
#[must_use]
pub fn mark(volume: &mut [u8], clusters: Range<usize>) -> bool {
    if volume.len() != SIZE || clusters.is_empty() || clusters.end > INDEX as usize + 1 {
        return false;
    }
    volume[OBJECT..OBJECT + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    volume[FIRST..FIRST + 2].copy_from_slice(&(FIRST_TAG | clusters.start as u16).to_le_bytes());
    volume[KILL..KILL + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    volume[LAST..LAST + 2].copy_from_slice(&(LAST_TAG | (clusters.end - 1) as u16).to_le_bytes());
    true
}

/// Only marked, unattached, non-kill trigger records can select clusters.
pub fn range(volume: &[u8]) -> Option<Range<u16>> {
    if volume.len() != SIZE {
        return None;
    }
    let word = |at: usize| u16::from_le_bytes([volume[at], volume[at + 1]]);
    let span = (word(FIRST) & INDEX)..(word(LAST) & INDEX) + 1;
    (word(OBJECT) == u16::MAX
        && word(KILL) == u16::MAX
        && tagged(word(FIRST))
        && word(LAST) & !INDEX == LAST_TAG
        && !span.is_empty())
    .then_some(span)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualifiers_preserve_the_name_marker_string_and_box() {
        let mut row = [0xa5; SIZE];
        assert!(mark(&mut row, 7..21));
        assert_eq!(range(&row), Some(7..21));
        assert_eq!(row[..4], [0xa5; 4]);
        assert_eq!(row[8..0x40], [0xa5; 0x38]);
        for at in [OBJECT, FIRST + 1, KILL, LAST + 1] {
            let mut malformed = row;
            malformed[at] = 0;
            assert_eq!(range(&malformed), None);
        }
    }

    #[test]
    fn invalid_ranges_never_partially_mark_a_trigger() {
        let mut row = [0; SIZE];
        assert!(!mark(&mut row, 1..1));
        assert!(!mark(&mut row, 1..513));
        assert!(!mark(&mut row[..SIZE - 1], 0..2));
        assert_eq!(row, [0; SIZE]);
        assert_eq!(range(&row), None);
        assert!(mark(&mut row, 0..512));
        assert_eq!(range(&row), Some(0..512));
    }
}
