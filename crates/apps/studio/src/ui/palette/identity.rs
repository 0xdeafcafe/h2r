//! A tag row's identity as the command bar shows it: its name, its folder
//! and, when it lives in another map, that map. A path is cut from the
//! front so the end that tells tags apart stays.

/// `path` split into its folder and its last part.
pub(super) fn split(path: &str) -> (&str, &str) {
    match path.rfind(['\\', '/']) {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => ("", path),
    }
}

/// Where a tag is: its folder, after the map when that is not the open one.
pub(super) fn place(map: &str, path: &str, open: Option<&str>) -> String {
    let folder = split(path).0;
    if map.is_empty() || open.is_some_and(|o| o.eq_ignore_ascii_case(map)) {
        return folder.to_owned();
    }
    if folder.is_empty() {
        map.to_owned()
    } else {
        format!("{map} · {folder}")
    }
}

/// `text` no wider than `max`, cut from the front with a `…`: at a folder
/// boundary where one fits, else mid-name. Empty when not even `…` fits.
pub(super) fn elide_front(text: &str, max: f32, width: impl Fn(&str) -> f32) -> String {
    if width(text) <= max {
        return text.to_owned();
    }
    let boundaries = text.match_indices(['\\', '/']).map(|(i, _)| i);
    let anywhere = text.char_indices().skip(1).map(|(i, _)| i);
    for at in boundaries.chain(anywhere) {
        let cut = format!("…{}", &text[at..]);
        if width(&cut) <= max {
            return cut;
        }
    }
    if width("…") <= max {
        "…".to_owned()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn a_path_splits_into_folder_and_name() {
        assert_eq!(
            split("objects\\weapons\\rifle"),
            ("objects\\weapons", "rifle")
        );
        assert_eq!(split("rifle"), ("", "rifle"));
    }

    #[test]
    fn another_map_is_named_before_the_folder() {
        let path = "objects\\weapons\\rifle";
        assert_eq!(
            place("zanzibar", path, Some("Zanzibar")),
            "objects\\weapons"
        );
        assert_eq!(
            place("lockout", path, Some("zanzibar")),
            "lockout · objects\\weapons"
        );
        assert_eq!(place("lockout", "rifle", None), "lockout");
        assert_eq!(place("", path, None), "objects\\weapons");
    }

    #[test]
    fn a_long_folder_keeps_its_end() {
        let folder = "objects\\characters\\elite";
        assert_eq!(elide_front(folder, 100.0, chars), folder);
        assert_eq!(elide_front(folder, 18.0, chars), "…\\characters\\elite");
        assert_eq!(elide_front(folder, 7.0, chars), "…\\elite");
        assert_eq!(elide_front(folder, 4.0, chars), "…ite");
        assert_eq!(elide_front(folder, 0.0, chars), "");
    }
}
