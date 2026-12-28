//! The shared keyboard layout for the UI thread. Indexes are for this
//! process only. Files use the context and original key, never row numbers.
use super::{Chord, Context, Run, Shortcut, TABLE};
use crate::shortcut_store;
use std::cell::RefCell;
use std::collections::BTreeMap;

pub(crate) const KEYS: &[&str] = &[
    "Escape", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    "`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "Backspace",
    "Tab", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "\\",
    "A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "Enter",
    "Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "Space", "Left", "Up", "Down", "Right",
    "Delete", "Home", "End", "PageUp", "PageDown",
];

pub(crate) type Layout = Vec<Option<Chord>>;
type File = BTreeMap<String, Option<String>>;
struct Personal {
    keys: Layout,
    problem: Option<&'static str>,
}

thread_local! {
    static PERSONAL: RefCell<Personal> = RefCell::new(read());
}

pub(crate) fn defaults() -> Layout {
    TABLE.iter().map(|r| Some(r.chord)).collect()
}

fn id(row: &Shortcut) -> String {
    format!("{}/{}", row.context.id(), row.chord.label())
}

pub(crate) fn parse(label: &str) -> Option<Chord> {
    let name = label.rsplit('+').next()?;
    let key = match name {
        "Del" => "Delete",
        "Esc" => "Escape",
        _ => *KEYS.iter().find(|k| **k == name)?,
    };
    let chord = Chord {
        key,
        cmd: label.split('+').any(|s| s == super::COMMAND_MODIFIER),
        ctrl: label.contains("Ctrl+"),
        shift: label.contains("Shift+"),
        alt: label.contains("Alt+"),
    };
    (chord.label() == label && !chord.ctrl && !(chord.cmd && key == "Tab")).then_some(chord)
}

/// Widgets which consume their own keystrokes need their own rebinding
/// support. Never promise that a key has changed when it would still fire.
pub(crate) fn editable(i: usize) -> bool {
    TABLE.get(i).is_some_and(|r| matches!(r.run, Run::Shell(_)) && !matches!(r.chord.key, "Escape" | "Tab"))
}

fn game(row: &Shortcut) -> bool {
    row.context == Context::Global && row.run == Run::Panel && matches!(row.chord.key, "F5" | "F6")
}

pub(crate) fn displaced_game_key(chord: Chord) -> bool {
    TABLE.iter().any(|row| row.chord == chord && game(row))
        && find(|row| row.chord == chord && game(row)).is_none()
}

pub(crate) fn removable(i: usize) -> bool {
    editable(i) || TABLE.get(i).is_some_and(game)
}

fn read() -> Personal {
    let mut keys = defaults();
    let result = shortcut_store::load().and_then(|saved| {
        let Some(text) = saved else { return Ok(()) };
        let file: File = serde_json::from_str(&text).map_err(|_| ())?;
        for (i, row) in TABLE.iter().enumerate() {
            let Some(label) = file.get(&id(row)) else { continue };
            keys[i] = match label {
                None if removable(i) => None,
                Some(label) if editable(i) => Some(parse(label).filter(|c| !matches!(c.key, "Escape" | "Tab")).ok_or(())?),
                _ => return Err(()),
            };
        }
        let rows = super::rows(effective_rows(&keys));
        if !super::clashes(&rows).is_empty() { return Err(()) }
        Ok(())
    });
    if result.is_err() {
        return Personal { keys: defaults(), problem: Some("Could not read your shortcuts. Reset all to use the standard keys.") };
    }
    Personal { keys, problem: None }
}

pub(crate) fn problem() -> Option<&'static str> {
    PERSONAL.with_borrow(|p| p.problem)
}

pub(crate) fn current() -> Layout {
    PERSONAL.with_borrow(|p| p.keys.clone())
}

fn effective_rows(keys: &[Option<Chord>]) -> impl Iterator<Item = Shortcut> + '_ {
    TABLE.iter().zip(keys).filter_map(|(row, key)| key.map(|chord| Shortcut { chord, ..*row }))
}

pub(super) fn find(mut test: impl FnMut(&Shortcut) -> bool) -> Option<Shortcut> {
    PERSONAL.with_borrow(|p| effective_rows(&p.keys).find(|row| test(row)))
}

pub(super) fn rows() -> Vec<super::Row> {
    PERSONAL.with_borrow(|p| super::rows(effective_rows(&p.keys)))
}

/// Each takeover (including any displaced keys) is one write and one undo.
pub(crate) fn save(keys: &Layout) -> Result<(), &'static str> {
    let err = "Could not save your shortcuts. Your previous keys still work.";
    if keys.len() != TABLE.len() || !super::clashes(&super::rows(effective_rows(keys))).is_empty() {
        return Err("Another command still uses this key");
    }
    let file: File = TABLE.iter().zip(keys)
        .filter(|(row, key)| **key != Some(row.chord))
        .map(|(row, key)| (id(row), key.map(|k| k.label())))
        .collect();
    let json = serde_json::to_string_pretty(&file).map_err(|_| err)?;
    shortcut_store::save(&json).map_err(|_| err)?;
    PERSONAL.with_borrow_mut(|p| {
        p.keys.clone_from(keys);
        p.problem = None;
    });
    Ok(())
}

pub(crate) fn conflicts(keys: &Layout, i: usize, chord: Chord) -> Vec<usize> {
    let row = &TABLE[i];
    let mut found = Vec::new();
    for (n, other) in super::rows(TABLE.iter().copied()).into_iter().enumerate() {
        let assigned = keys.get(n).copied().unwrap_or(Some(other.chord));
        if n == i || assigned != Some(chord) { continue }
        let same = row.context == other.context;
        let outer = row.context.within(other.context);
        let inner = other.context.within(row.context);
        // Keep deliberate local overrides when restoring a default.
        if same || (outer && !(row.over && chord == row.chord)) || (inner && !other.over) {
            found.push(n);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_keys_survive_reordering_and_reload_with_their_takeover() {
        let mut keys = defaults();
        let mv = TABLE.iter().position(|r| r.context == Context::Scene && r.chord == super::super::key("G")).unwrap();
        let play = TABLE.iter().position(|r| r.label == "Play" && game(r)).unwrap();
        let f5 = TABLE[play].chord;
        assert_eq!(conflicts(&keys, mv, f5), vec![play]);
        keys[play] = None;
        keys[mv] = Some(f5);
        save(&keys).unwrap();
        assert_eq!(read().keys, keys);
        assert_eq!(super::super::panel_text("Play"), "");
        save(&defaults()).unwrap();
        assert_eq!(read().keys, defaults());
    }
}
