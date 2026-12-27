//! Whether what is typed names a row: every word of it stands somewhere in
//! what the row says.

pub(super) fn words_match(query: &str, label: &str, detail: &str) -> bool {
    let haystack = format!("{label} {detail}").to_ascii_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_ascii_lowercase()))
}

/// Matches the outliner row's block, placement label or explicit index.
pub(crate) fn placement_matches(query: &str, block: &str, label: &str, index: usize) -> bool {
    words_match(query, label, &format!("{block} #{index}"))
}
