//! The command bar's keyboard: the actions of the preview pane that have
//! keys, the filters its prefixes make, and the field's caret.
use dear_imgui_rs::{InputTextCallbackHandler, Key, TextCallbackData};

/// An action of the selected row reachable without the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shortcut {
    /// Cmd/Ctrl+Enter: the tag in a kept tab beside the front one.
    Beside,
    /// Cmd/Ctrl+Shift+E: the tag in the Tags home.
    Reveal,
    /// Cmd/Ctrl+Shift+C: the tag's path (plain Cmd+C is the field's).
    Copy,
    /// Cmd/Ctrl+Y: play or stop the previewed sound.
    Sound,
}

/// The keys [`shortcut`] reads, for the frame's press checks.
pub(super) const KEYS: [Key; 5] = [Key::Enter, Key::KeypadEnter, Key::E, Key::C, Key::Y];

/// What `key` pressed with these modifiers asks for.
pub(super) fn shortcut(command: bool, shift: bool, key: Key) -> Option<Shortcut> {
    if !command {
        return None;
    }
    match (key, shift) {
        (Key::Enter | Key::KeypadEnter, false) => Some(Shortcut::Beside),
        (Key::E, true) => Some(Shortcut::Reveal),
        (Key::C, true) => Some(Shortcut::Copy),
        (Key::Y, false) => Some(Shortcut::Sound),
        _ => None,
    }
}

/// The modifier's name on this platform.
pub(super) const COMMAND: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// A scope of the bar, one per prefix character of `command.list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filter {
    All,
    Commands,
    Tags,
    Objects,
    Places,
    Values,
}

impl Filter {
    pub const ALL: [Filter; 6] = [
        Filter::All,
        Filter::Commands,
        Filter::Tags,
        Filter::Objects,
        Filter::Places,
        Filter::Values,
    ];

    pub fn prefix(self) -> Option<char> {
        match self {
            Filter::All => None,
            Filter::Commands => Some('>'),
            Filter::Tags => Some('#'),
            Filter::Objects => Some('@'),
            Filter::Places => Some(':'),
            Filter::Values => Some('='),
        }
    }

    /// The chip's text; Quick open's unprefixed scope is its destinations.
    pub fn label(self, open: bool) -> &'static str {
        match self {
            Filter::All if open => "Go to",
            Filter::All => "All",
            Filter::Commands => "> Commands",
            Filter::Tags => "# Tags",
            Filter::Objects => "@ Objects",
            Filter::Places => ": Places",
            Filter::Values => "= Values",
        }
    }

    pub fn of(query: &str) -> Filter {
        let first = query.trim_start().chars().next();
        Filter::ALL
            .into_iter()
            .find(|f| f.prefix().is_some() && f.prefix() == first)
            .unwrap_or(Filter::All)
    }

    /// `query` moved to this scope, keeping its words.
    pub fn apply(self, query: &str) -> String {
        let mut words = query.trim_start();
        if let Some(prefix) = Filter::of(words).prefix() {
            words = words[prefix.len_utf8()..].trim_start();
        }
        match self.prefix() {
            Some(prefix) => format!("{prefix}{words}"),
            None => words.to_owned(),
        }
    }
}

/// Puts the caret at the end, unselected, the first frame the field is
/// active after focus was asked for: a focus request selects all, so the
/// next letter typed would replace the query.
pub(in crate::ui) struct CaretEnd<'a>(pub &'a mut bool);

impl InputTextCallbackHandler for CaretEnd<'_> {
    fn on_always(&mut self, mut data: TextCallbackData<'_>) {
        if std::mem::take(self.0) {
            let end = data.str().len();
            data.set_cursor_pos(end);
            data.set_selection_start(end);
            data.set_selection_end(end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_need_the_command_key() {
        assert_eq!(shortcut(true, false, Key::Enter), Some(Shortcut::Beside));
        assert_eq!(
            shortcut(true, false, Key::KeypadEnter),
            Some(Shortcut::Beside)
        );
        assert_eq!(shortcut(false, false, Key::Enter), None);
        assert_eq!(shortcut(true, true, Key::E), Some(Shortcut::Reveal));
        assert_eq!(shortcut(true, true, Key::C), Some(Shortcut::Copy));
        // The field's own copy.
        assert_eq!(shortcut(true, false, Key::C), None);
        assert_eq!(shortcut(true, false, Key::Y), Some(Shortcut::Sound));
    }

    #[test]
    fn a_filter_swaps_the_prefix_and_keeps_the_words() {
        assert_eq!(Filter::Tags.apply("rifle"), "#rifle");
        assert_eq!(Filter::Commands.apply(" # rifle"), ">rifle");
        assert_eq!(Filter::All.apply("@rifle"), "rifle");
        assert_eq!(Filter::Values.apply(""), "=");
        assert_eq!(Filter::of("  >redo"), Filter::Commands);
        assert_eq!(Filter::of("redo"), Filter::All);
        for f in Filter::ALL {
            assert_eq!(Filter::of(&f.apply("x")), f);
        }
    }
}
