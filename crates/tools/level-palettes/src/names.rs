//! Plain names. The makers' tag names carry a level's initials and short
//! forms ("ss_barrier", "rock_sm"). [`plain_path`] writes them out, and the
//! caller's own labeller (`forge::palette::labels`) makes the name.

/// Initials of the level a thing was made for. They say nothing of it.
const INITIALS: &[&str] = &["bm", "nm", "ss", "shq", "foun", "cyclo", "dcr", "streetobj"];
/// Short forms, written out.
const SHORT: &[(&str, &str)] = &[
    ("sm", "small"),
    ("med", "medium"),
    ("lg", "large"),
    ("lrg", "large"),
    ("cov", "covenant"),
    ("ap", "anti-personnel"),
    ("gen", "generator"),
    ("ped", "pedestal"),
    ("trashcan", "rubbish bin"),
    ("dumpter", "dumpster"),
    ("cofee", "coffee"),
    ("curcuit", "circuit"),
];

/// `path` with its last part's abbreviations written out. For a label only:
/// no tag has the path this gives.
pub fn plain_path(path: &str) -> String {
    let at = path.rfind(['\\', '/']).map_or(0, |i| i + 1);
    let (folder, name) = path.split_at(at);
    let mut words: Vec<&str> = name.split('_').filter(|w| !w.is_empty()).collect();
    while words.len() > 1 && INITIALS.contains(&words[0]) {
        words.remove(0);
    }
    for w in &mut words {
        if let Some((_, long)) = SHORT.iter().find(|(short, _)| short == w) {
            *w = long;
        }
    }
    format!("{folder}{}", words.join("_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_has_no_initials_and_no_short_forms() {
        for (path, want) in [
            (r"a\bm_rock_sm", r"a\rock_small"),
            (r"a\ss_door_int_med", r"a\door_int_medium"),
            (r"a\cov_crate", r"a\covenant_crate"),
            // Nothing would be left of these.
            (r"a\ss", r"a\ss"),
            ("boulder_granite_giant", "boulder_granite_giant"),
        ] {
            assert_eq!(plain_path(path), want);
        }
    }
}
