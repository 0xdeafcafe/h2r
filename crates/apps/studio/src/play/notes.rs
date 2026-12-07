//! The link pill menu's lines under its rows: what is not working, in the
//! editor's words (docs/apps/studio/design-standards.md, "Editor words").
//! Method names, codes and durations never reach them: the raw reasons stay
//! in `LinkView::unavailable` (the agent API's `link.unavailable`), and a
//! line's tooltip says what the engine would do about it in plain words.

/// What a line is about. A list holds one line per kind; the newest wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// The engine build lacks calls Studio would use.
    Missing,
    /// A call to the engine went unanswered; the line offers Retry.
    Timeout,
    /// Waiting for the live view's first frame of this map.
    Waiting,
    /// The engine refused or could not show something Studio asked.
    Refused,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub kind: NoteKind,
    /// The one quiet line.
    pub line: String,
    /// Longer plain words, shown on hover.
    pub tip: Option<String>,
}

/// The lines, one per kind.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes(Vec<Note>);

impl Notes {
    /// Add a line; one of the same kind already there is replaced.
    pub fn push(&mut self, note: Note) {
        self.0.retain(|n| n.kind != note.kind);
        self.0.push(note);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Note> {
        self.0.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, kind: NoteKind) -> bool {
        self.0.iter().any(|n| n.kind == kind)
    }
}

pub const TIMEOUT_LINE: &str = "The engine didn't answer";

/// The one line for a build that lacks calls: the live-edit calls alone get
/// their own words, anything else the general ones.
pub fn missing_line(only_live_edits: bool) -> &'static str {
    if only_live_edits {
        "This engine build can't take live edits: moves, deletes and respawns stay in Studio until you rebuild it"
    } else {
        "This engine build is older than Studio: some live features stay in Studio until you rebuild it"
    }
}

/// Whether text holds a dotted lowercase name like `world.object.set`.
pub fn names_a_method(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .any(|word| {
            // A sentence's full stop is not part of the name.
            let mut parts = word.trim_end_matches('.').split('.');
            let first = parts.next().unwrap_or("");
            let rest: Vec<&str> = parts.collect();
            !rest.is_empty()
                && std::iter::once(first).chain(rest).all(|p| {
                    !p.is_empty()
                        && p.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                        && p.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                })
        })
}

/// A raw reason as a line: the leading `method: ` dropped; a line that still
/// names a method gets general words, the raw text going to the tooltip.
pub fn plain(raw: &str) -> (String, Option<String>) {
    let body = match raw.split_once(": ") {
        Some((head, rest)) if names_a_method(head) && !head.contains(' ') => rest,
        _ => raw,
    };
    if names_a_method(body) || body.contains("(code ") {
        ("The engine couldn't do part of that".into(), None)
    } else {
        let mut line = body.trim().trim_end_matches('.').to_owned();
        if let Some(c) = line.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        (line, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_names_are_found_and_prose_is_not() {
        assert!(names_a_method("Moving requires world.object.set."));
        assert!(names_a_method("editor.link: no answer"));
        assert!(!names_a_method("The engine didn't answer"));
        assert!(!names_a_method("Edits stay here: co-op session."));
    }

    #[test]
    fn plain_drops_the_method_prefix() {
        let (line, _) = plain("editor.marks: mark 2: out of view");
        assert_eq!(line, "Mark 2: out of view");
        let (line, _) = plain("the game does not offer session.claim");
        assert!(!names_a_method(&line));
    }

    #[test]
    fn one_line_per_kind_and_the_newest_wins() {
        let mut notes = Notes::default();
        for text in ["a", "b", "c"] {
            notes.push(Note { kind: NoteKind::Timeout, line: text.into(), tip: None });
        }
        notes.push(Note { kind: NoteKind::Waiting, line: "w".into(), tip: None });
        let lines: Vec<_> = notes.iter().map(|n| n.line.as_str()).collect();
        assert_eq!(lines, ["c", "w"]);
    }
}
