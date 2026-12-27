//! The names files and packages are given on disk.

/// A package id from a display name: lowercase letters, digits and `-`.
pub fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "my-edits".to_owned()
    } else {
        slug.chars().take(40).collect::<String>().trim_end_matches('-').to_owned()
    }
}
