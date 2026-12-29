//! A level's map against the most the engine takes.

/// How many of the largest kinds a fault names.
const NAMED: usize = 4;

/// The fault of a map of `total` bytes past `limit`: both sizes and the
/// kinds of tag that take the most of it (`kinds`, the largest first).
/// `None` for one that fits.
pub fn fault(total: u64, limit: Option<u64>, kinds: &[(String, u64)]) -> Option<String> {
    let limit = limit.filter(|limit| total > *limit)?;
    let most: Vec<String> = kinds.iter().take(NAMED).map(|(kind, bytes)| format!("{kind} {}", mib(*bytes))).collect();
    Some(format!("the map is {} MiB, and the most is {}: {}", mib(total), mib(limit), most.join(", ")))
}

/// Whole MiB, a part of one counted as one, so a map just past the limit
/// does not read as one at it.
fn mib(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_past_the_limit_is_a_fault_that_says_what_takes_the_room() {
        let kinds = [("wgeo", 613 << 20), ("snd!", 196 << 20), ("jmad", 37 << 20), ("bitm", 22 << 20), ("mode", 13 << 20)];
        let kinds = kinds.map(|(kind, bytes)| (kind.to_owned(), bytes));
        assert_eq!(
            fault((998 << 20) - 5, Some(700 << 20), &kinds).unwrap(),
            "the map is 998 MiB, and the most is 700: wgeo 613, snd! 196, jmad 37, bitm 22"
        );
        assert_eq!(fault((700 << 20) + 1, Some(700 << 20), &[]).unwrap(), "the map is 701 MiB, and the most is 700: ");
    }

    #[test]
    fn a_map_of_the_limit_or_with_none_is_no_fault() {
        assert_eq!(fault(700 << 20, Some(700 << 20), &[]), None);
        assert_eq!(fault(u64::MAX, None, &[]), None);
    }
}
