//! The Pose page's keys (docs/apps/studio/pose-studio.md, "Controls"): one
//! table, read by the stage's tooltips and its key map, so no key is
//! written by hand. The keys are in the Mac's glyphs, as the tag page's
//! (`ui::tags::keys`), and read as words elsewhere.

use crate::ui::tags::keys::{Key, platform};

const fn k(id: &'static str, words: &'static str, keys: &'static str) -> Key {
    Key { id, words, keys }
}

/// Every key of the page, in the order its key map lists them.
pub const POSE: &[Key] = &[
    k("rotate", "Rotate tool", "E"),
    k("move", "Move tool (IK on a hand or a foot)", "W"),
    k("look", "Look tool", "Q"),
    k("space", "Local or world axes", "X"),
    k("bones", "Show or hide the bones", "H"),
    k("pin", "Pin the hand or foot", "P"),
    k("frame", "Frame the character", "F"),
    k("frame_bone", "Frame the selected bone", "\u{21e7}F"),
    k("front", "Front view", "1"),
    k("side", "Side view", "2"),
    k("three_quarter", "Three-quarter view", "3"),
    k("back", "Back view", "4"),
    k("reset_view", "Reset the camera", "0"),
    k("parent", "Select the parent", "["),
    k("child", "Select the first child", "]"),
    k("previous", "Previous sibling", "\u{2191}"),
    k("next", "Next sibling", "\u{2193}"),
    k("opposite", "The bone on the other side", "Tab"),
    k("deselect", "Deselect", "\u{238b}"),
    k("reset_bone", "Reset the bone", "\u{2325}R"),
    k("reset_pose", "Reset the pose", "\u{21e7}\u{2325}R"),
    k("mirror_bone", "Mirror the bone to its opposite", "M"),
    k("mirror_pose", "Mirror the pose", "\u{21e7}M"),
    k("nudge", "Nudge the bone 1\u{b0} (10\u{b0} with \u{21e7})", "\u{2318}\u{2190}\u{2192}\u{2191}\u{2193}"),
    k("undo", "Undo", "\u{2318}Z"),
    k("redo", "Redo", "\u{21e7}\u{2318}Z"),
    k("save", "Save the pose", "\u{2318}S"),
    k("find", "Search the bones", "\u{2318}F"),
    k("light_next", "Next light preset (the one before with \u{21e7})", "L"),
    k("fold", "Fold the right column", "\u{2325}\u{2318}0"),
    k("keys", "This key map", "?"),
];

/// The mouse on the stage, as the key map lists it after the keys.
pub const MOUSE: &[(&str, &str)] = &[
    ("Drag", "Orbit, or a handle under the pointer"),
    ("Right drag", "Pan (also middle drag, Space + drag)"),
    ("Wheel", "Zoom toward the pointer"),
    ("Click", "Select a bone; on nothing, deselect"),
    ("\u{2325} click", "The next bone under the pointer"),
    ("Double-click", "Frame the bone, or the character"),
    ("\u{2325} drag", "Turn the key light"),
];

/// The keys of `id` as this platform writes them; empty for an unknown id.
pub fn keys(id: &str) -> String {
    POSE.iter().find(|k| k.id == id).map_or_else(String::new, |k| platform(k.keys))
}

/// `words` and the keys of `id`, as a tooltip shows them: `Rotate (E)`.
pub fn tip(words: &str, id: &str) -> String {
    crate::ui::controls::tip_with_key(words, Some(&keys(id)).filter(|k| !k.is_empty()).map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_every_key_has_words() {
        let mut ids: Vec<&str> = POSE.iter().map(|k| k.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "an id twice");
        assert!(POSE.iter().all(|k| !k.words.is_empty() && !k.keys.is_empty()));
        assert_eq!(tip("Rotate", "rotate"), "Rotate (E)");
        assert_eq!(tip("Nothing", "none"), "Nothing");
    }
}
