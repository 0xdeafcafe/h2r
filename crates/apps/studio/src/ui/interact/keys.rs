//! The keys pressed as chords of the shortcut table
//! (`app::shortcuts::TABLE`). It names nothing of `App`, so the browser
//! build reads its keys with it too.

use dear_imgui_rs::{Key, Ui};

use crate::app::shortcuts::{self, Chord, Run};

/// The Dear ImGui key a table row names.
pub(crate) fn key_of(name: &str) -> Option<Key> {
    Some(match name {
        "A" => Key::A,
        "B" => Key::B,
        "C" => Key::C,
        "D" => Key::D,
        "E" => Key::E,
        "F" => Key::F,
        "G" => Key::G,
        "H" => Key::H,
        "I" => Key::I,
        "J" => Key::J,
        "K" => Key::K,
        "L" => Key::L,
        "M" => Key::M,
        "N" => Key::N,
        "O" => Key::O,
        "P" => Key::P,
        "Q" => Key::Q,
        "R" => Key::R,
        "S" => Key::S,
        "T" => Key::T,
        "U" => Key::U,
        "V" => Key::V,
        "W" => Key::W,
        "X" => Key::X,
        "Y" => Key::Y,
        "Z" => Key::Z,
        "0" => Key::Key0,
        "1" => Key::Key1,
        "2" => Key::Key2,
        "3" => Key::Key3,
        "4" => Key::Key4,
        "5" => Key::Key5,
        "6" => Key::Key6,
        "7" => Key::Key7,
        "8" => Key::Key8,
        "9" => Key::Key9,
        "Enter" => Key::Enter,
        "Delete" => Key::Delete,
        "Backspace" => Key::Backspace,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        "Space" => Key::Space,
        "Home" => Key::Home,
        "End" => Key::End,
        "Left" => Key::LeftArrow,
        "Right" => Key::RightArrow,
        "Up" => Key::UpArrow,
        "Down" => Key::DownArrow,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "F1" => Key::F1,
        "F2" => Key::F2,
        "F5" => Key::F5,
        "F6" => Key::F6,
        "F7" => Key::F7,
        "F8" => Key::F8,
        "F9" => Key::F9,
        "F11" => Key::F11,
        "F12" => Key::F12,
        "/" => Key::Slash,
        "." => Key::Period,
        "," => Key::Comma,
        ";" => Key::Semicolon,
        "[" => Key::LeftBracket,
        "]" => Key::RightBracket,
        "=" => Key::Equal,
        "-" => Key::Minus,
        _ => return None,
    })
}

/// The keys of the table's shell rows, each once.
fn shell_keys() -> Vec<&'static str> {
    let mut keys = Vec::new();
    for row in shortcuts::TABLE {
        if matches!(row.run, Run::Shell(_)) && !keys.contains(&row.chord.key) {
            keys.push(row.chord.key);
        }
    }
    keys
}

/// The chords pressed this frame, of the keys the shell answers. Cmd is
/// Cmd or Ctrl, as everywhere in Studio, but for Tab: Cmd and Tab are the
/// system's. The arrows and undo repeat while held; nothing else does (a
/// held Cmd+V pastes once).
pub(crate) fn pressed(ui: &Ui) -> Vec<Chord> {
    let io = ui.io();
    let (cmd, shift, alt) = (io.key_ctrl() || io.key_super(), io.key_shift(), io.key_alt());
    shell_keys()
        .into_iter()
        .filter(|name| {
            let repeat = matches!(*name, "Up" | "Down" | "Z" | "Y");
            key_of(name).is_some_and(|k| ui.is_key_pressed_with_repeat(k, repeat))
        })
        .map(|key| {
            let tab = key == "Tab";
            Chord { key, cmd: cmd && !tab, ctrl: cmd && tab, shift, alt }
        })
        .collect()
}

/// Press `chord` and let it go, for the frame about to be drawn: a key the
/// system's menu took that the page in front answers. Dear ImGui keeps the
/// two apart by a frame. A modifier let go since the key was pressed is held
/// for it again.
#[cfg(feature = "native")]
pub(crate) fn press(io: &mut dear_imgui_rs::Io, chord: Chord) {
    let Some(key) = key_of(chord.key) else { return };
    // Dear ImGui swaps Cmd and Ctrl on a Mac; the window reads either.
    let command = io.key_super() || io.key_ctrl();
    let missing: Vec<Key> = [
        (chord.cmd, command, Key::ModSuper),
        (chord.ctrl, command, Key::ModCtrl),
        (chord.shift, io.key_shift(), Key::ModShift),
        (chord.alt, io.key_alt(), Key::ModAlt),
    ]
    .into_iter()
    .filter(|(wants, held, _)| *wants && !held)
    .map(|(.., modifier)| modifier)
    .collect();
    for modifier in &missing {
        io.add_key_event(*modifier, true);
    }
    io.add_key_event(key, true);
    io.add_key_event(key, false);
    for modifier in &missing {
        io.add_key_event(*modifier, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key the table names is one the window can read: a row with a
    /// key this file does not know would never fire.
    #[test]
    fn every_key_of_the_table_is_a_key_the_window_reads() {
        for row in shortcuts::all() {
            assert!(key_of(row.chord.key).is_some(), "{:?} ({})", row.chord.key, row.label);
        }
        assert_eq!(key_of("Hyper"), None);
    }

    #[test]
    fn the_shell_reads_each_of_its_keys_once() {
        let keys = shell_keys();
        for (i, k) in keys.iter().enumerate() {
            assert!(!keys[i + 1..].contains(k), "{k}");
        }
        for want in ["C", "X", "V", "D", "Z", "F", "/", "Escape", "Delete", "Up", "Down"] {
            assert!(keys.contains(&want), "{want}");
        }
    }
}
