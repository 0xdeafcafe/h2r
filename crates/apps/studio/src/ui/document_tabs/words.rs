//! What the document strip says about a tab: the mark it carries, its
//! hover note and its row in the `+n` menu
//! (docs/apps/studio/studio-redesign.md, "The document strip").
use crate::app::frame::Scope;

/// The mark a tag's tab carries after its name. A tag edited for this
/// scenario carries none: the tag head under the strip already says
/// **<map> only** on its write chip. A shared tag keeps its warning, since an
/// edit to it reaches every map that uses it.
pub(super) fn chip(scope: Option<&Scope>) -> Option<&'static str> {
    match scope {
        Some(shared @ Scope::Everywhere) => Some(shared.label()),
        _ => None,
    }
}

/// Where a tag's edits land, as one sentence.
pub(super) fn scope_line(scope: Option<&Scope>) -> Option<String> {
    match scope? {
        Scope::Level(map) => Some(format!("Edits apply to {map} only")),
        Scope::Everywhere => Some("Shared: edits apply to every map that uses this tag".to_owned()),
    }
}

/// The note under a tab's hover card or tooltip, one fact a line.
pub(super) fn tab_note(scope: Option<&Scope>, dirty: bool, preview: bool) -> String {
    let mut lines = Vec::new();
    lines.extend(scope_line(scope));
    if dirty {
        lines.push("Unsaved edits".to_owned());
    }
    if preview {
        lines.push("Preview: the next tag you open takes this tab. Double-click to keep it".to_owned());
    }
    lines.push("Middle-click to close \u{b7} right-click for more".to_owned());
    lines.join("\n")
}

/// A document's line in the `+n` menu.
pub(super) fn menu_explain(scope: Option<&Scope>, title: &str, dirty: bool) -> String {
    let what = scope_line(scope).unwrap_or_else(|| title.to_owned());
    if dirty { format!("Unsaved \u{b7} {what}") } else { what }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell::told_apart;

    #[test]
    fn a_tag_for_this_scenario_carries_no_chip_and_a_shared_one_warns() {
        assert_eq!(chip(Some(&Scope::Level("ascension".into()))), None);
        assert_eq!(chip(None), None);
        assert_eq!(chip(Some(&Scope::Everywhere)), Some(Scope::Everywhere.label()));
    }

    #[test]
    fn the_hover_note_names_the_map_and_how_to_close() {
        let note = tab_note(Some(&Scope::Level("03a_oldmombasa".into())), true, false);
        assert_eq!(
            note.lines().collect::<Vec<_>>(),
            ["Edits apply to 03a_oldmombasa only", "Unsaved edits", "Middle-click to close \u{b7} right-click for more"]
        );
        assert!(tab_note(Some(&Scope::Everywhere), false, true).starts_with("Shared: "));
        assert!(tab_note(None, false, true).contains("Double-click to keep it"));
    }

    #[test]
    fn the_overflow_row_says_where_edits_land_else_the_title() {
        assert_eq!(menu_explain(None, "Scripts", false), "Scripts");
        assert_eq!(menu_explain(Some(&Scope::Everywhere), "warthog", true), "Unsaved \u{b7} Shared: edits apply to every map that uses this tag");
    }

    #[test]
    fn tabs_of_one_name_are_told_apart_by_their_keys() {
        let s = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let names = s(&["kit", "kit", "kit", "Rules"]);
        let keys = s(&[
            "tag:alpha:itmc:objects\\test\\kit",
            "tag:alpha:itmc:objects\\other\\kit",
            "tag:alpha:weap:objects\\test\\kit",
            "rules",
        ]);
        assert_eq!(told_apart(&names, &keys), s(&["kit \u{b7} test", "kit \u{b7} other", "kit \u{b7} weap", "Rules"]));
        // No part differs: the name stays.
        assert_eq!(told_apart(&s(&["a", "a"]), &s(&["x:a", "x:a"])), s(&["a", "a"]));
    }
}
