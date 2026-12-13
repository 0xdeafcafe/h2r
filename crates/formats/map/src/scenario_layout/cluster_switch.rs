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
// A box-qualified transfer also tests the authored oriented volume.
// Its cluster span is the retained member in the *source* structure.
const TRANSFER_TAG: u16 = 0xc800;
const LAST_TAG: u16 = 0x5a00;

/// Check the node word before reading the rest of a world-space volume.
pub fn tagged(first: u16) -> bool {
    matches!(first & !INDEX, FIRST_TAG | TRANSFER_TAG)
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

/// Add a vehicle transfer condition to an existing free-standing box.
/// The node index has no meaning without a parent. Reject an attachment,
/// a kill volume or a second qualification instead of overwriting it.
#[must_use]
pub fn mark_transfer(volume: &mut [u8], clusters: Range<usize>) -> bool {
    if volume.len() != SIZE {
        return false;
    }
    let word = |at: usize| u16::from_le_bytes([volume[at], volume[at + 1]]);
    if word(OBJECT) != u16::MAX
        || word(KILL) != u16::MAX
        || !matches!(word(FIRST), 0 | u16::MAX)
        || word(LAST) != 0
    {
        return false;
    }
    let first = clusters.start;
    if !mark(volume, clusters) {
        return false;
    }
    volume[FIRST..FIRST + 2].copy_from_slice(&(TRANSFER_TAG | first as u16).to_le_bytes());
    true
}

/// A transfer tests a player's root vehicle against the original box in
/// addition to checking that its shared collision member stays loaded.
pub fn is_transfer(volume: &[u8]) -> bool {
    volume.len() == SIZE
        && u16::from_le_bytes([volume[FIRST], volume[FIRST + 1]]) & !INDEX == TRANSFER_TAG
        && range(volume).is_some()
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
    fn transfer_preserves_the_box_and_rejects_conflicting_qualifiers() {
        let mut row = [0; SIZE];
        row[OBJECT..OBJECT + 2].fill(0xff);
        row[KILL..KILL + 2].fill(0xff);
        row[12..KILL].fill(0x5a);
        for at in [OBJECT, KILL, FIRST, LAST] {
            let mut invalid = row;
            invalid[at] = 1;
            let original = invalid;
            assert!(!mark_transfer(&mut invalid, 3..7));
            assert_eq!(invalid, original);
        }
        assert!(mark_transfer(&mut row, 3..7));
        assert!(is_transfer(&row));
        assert_eq!(range(&row), Some(3..7));
        assert_eq!(row[12..KILL], [0x5a; KILL - 12]);
        assert!(!mark_transfer(&mut row, 4..8));
        row[LAST + 1] = 0;
        assert!(!is_transfer(&row));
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
