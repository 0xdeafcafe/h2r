//! The keys pressed as chords of the shortcut table
//! (`app::shortcuts::TABLE`). It names nothing of `App`, so the browser
//! build reads its keys with it too.

use dear_imgui_rs::{Key, Ui};

use crate::app::shortcuts::{Chord, bindings};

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
        "F3" => Key::F3,
        "F4" => Key::F4,
        "F10" => Key::F10,
        "'" => Key::Apostrophe,
        "\\" => Key::Backslash,
        "`" => Key::GraveAccent,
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

/// Current modifiers, including Ctrl+Tab on systems which reserve Cmd+Tab.
pub(crate) fn held(ui: &Ui, key: &'static str) -> Chord {
    let io = ui.io();
    let command = io.key_ctrl() || io.key_super();
    let tab = key == "Tab";
    Chord { key, cmd: command && !tab, ctrl: command && tab, shift: io.key_shift(), alt: io.key_alt() }
}

#[derive(Default)]
struct Capture {
    armed: Option<usize>,
    taken: Option<(usize, Chord)>,
    game_key: Option<(usize, Chord)>,
}

thread_local! {
    static CAPTURE: std::cell::RefCell<Capture> = std::cell::RefCell::default();
}

/// Only the next frame is armed. Closing the page, changing panes or
/// suspending a recording for a menu cannot swallow future shortcuts.
pub(crate) fn arm(ui: &Ui) {
    CAPTURE.with_borrow_mut(|s| s.armed = Some(ui.frame_count() + 1));
}

pub(crate) fn recording() -> bool {
    CAPTURE.with_borrow(|s| s.armed.is_some())
}

pub(crate) fn recorded(ui: &Ui) -> Option<Chord> {
    CAPTURE.with_borrow(|s| s.taken.filter(|(f, _)| *f == ui.frame_count()).map(|(_, chord)| chord))
}

/// Before the shell, menus or Play see a press. Tab stays with keyboard
/// navigation. Escape belongs to the recorder until it has cancelled.
pub(crate) fn begin_keys(ui: &Ui) {
    let frame = ui.frame_count();
    CAPTURE.with_borrow_mut(|s| {
        s.taken = None;
        s.game_key = None;
        let armed = s.armed.take() == Some(frame) && !ui.io().want_text_input()
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        let names = if armed { bindings::KEYS } else { &["F5", "F6"][..] };
        for &name in names {
            let Some(key) = key_of(name) else { continue };
            if name == "Tab" || !ui.is_key_pressed_with_repeat(key, false) { continue }
            if armed && matches!(key, Key::Enter | Key::Space) && crate::ui::kit::keys::steering() { continue }
            let chord = held(ui, name);
            if armed {
                s.taken = Some((frame, chord));
            } else if bindings::displaced_game_key(chord) {
                // Still pass the physical key to the newly assigned command.
                s.game_key = Some((frame, chord));
            } else {
                continue;
            }
            // SAFETY: the previous frame armed the recorder on this UI
            // thread. Lock only this press, leaving future frames alone.
            unsafe {
                dear_imgui_rs::sys::igSetKeyOwner(
                    key as dear_imgui_rs::sys::ImGuiKey,
                    ui.get_id("##shortcut-capture").raw(),
                    dear_imgui_rs::sys::ImGuiInputFlags_LockThisFrame as _,
                );
            }
        }
    });
}

/// Read assignable keys including those which have no factory binding.
pub(crate) fn pressed(ui: &Ui) -> Vec<Chord> {
    if recorded(ui).is_some() { return Vec::new() }
    let mut keys: Vec<_> = bindings::KEYS.iter().copied()
        .filter(|name| {
            let repeat = matches!(*name, "Up" | "Down" | "Z" | "Y");
            key_of(name).is_some_and(|k| ui.is_key_pressed_with_repeat(k, repeat))
        })
        .map(|name| held(ui, name))
        .collect();
    if let Some((_, chord)) = CAPTURE.with_borrow(|s| s.game_key.filter(|(f, _)| *f == ui.frame_count()))
        && !keys.contains(&chord)
    {
        keys.push(chord);
    }
    keys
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
        for row in crate::app::shortcuts::all() {
            assert!(bindings::KEYS.contains(&row.chord.key));
            assert!(key_of(row.chord.key).is_some(), "{:?} ({})", row.chord.key, row.label);
        }
        assert_eq!(key_of("Hyper"), None);
    }

    #[test]
    fn the_shell_reads_each_of_its_keys_once() {
        let keys = bindings::KEYS;
        for (i, k) in keys.iter().enumerate() {
            assert!(!keys[i + 1..].contains(k), "{k}");
        }
        for want in ["C", "X", "V", "D", "Z", "F", "/", "Escape", "Delete", "Up", "Down"] {
            assert!(keys.contains(&want), "{want}");
        }
    }
}
