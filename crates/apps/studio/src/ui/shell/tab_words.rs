//! What a document's tab says about it when the pointer is on it
//! (docs/apps/studio/frame.md, "Documents").

use crate::app::frame::Scope;

/// Where a tag's edits land, as one sentence.
fn scope_line(scope: Option<&Scope>) -> Option<String> {
    match scope? {
        Scope::Level(map) => Some(format!("Edits apply to {map} only")),
        Scope::Everywhere => Some("Shared: edits apply to every map that uses this tag".to_owned()),
    }
}

/// The note in a tab's tooltip, one fact a line.
pub(super) fn tab_note(scope: Option<&Scope>, dirty: bool, preview: bool) -> String {
    let mut lines = Vec::new();
    lines.extend(scope_line(scope));
    if dirty {
        lines.push("Unsaved edits".to_owned());
    }
    if preview {
        lines.push("Preview: the next tag you open takes this tab. Double click to keep it".to_owned());
    }
    lines.push("Middle click closes it, right click shows more".to_owned());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell::told_apart;

    #[test]
    fn the_note_names_the_map_and_how_to_close() {
        let note = tab_note(Some(&Scope::Level("03a_oldmombasa".into())), true, false);
        assert_eq!(
            note.lines().collect::<Vec<_>>(),
            ["Edits apply to 03a_oldmombasa only", "Unsaved edits", "Middle click closes it, right click shows more"]
        );
        assert!(tab_note(Some(&Scope::Everywhere), false, true).starts_with("Shared: "));
        assert!(tab_note(None, false, true).contains("Double click to keep it"));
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
