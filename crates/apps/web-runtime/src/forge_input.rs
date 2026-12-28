//! The page's keyboard and mouse for Forge's monitor
//! (docs/apps/web-runtime/web-forge.md, "Controls"). The desktop's window
//! offers each key and mouse event to Forge first
//! (`app::forge_overlay::key`) and gives the game what Forge does not take;
//! this does the same by the DOM's key codes, which have the same names.

use std::sync::atomic::{AtomicBool, Ordering};

use game::forge_controls;
use input::forge::Key;

static SHIFT: AtomicBool = AtomicBool::new(false);
static COMMAND: AtomicBool = AtomicBool::new(false);

/// What a key is to Forge: the desktop window's own table.
fn key_of(code: &str, command: bool, shift: bool) -> Option<Key> {
    if command {
        return (code == "KeyZ").then_some(if shift { Key::Redo } else { Key::Undo });
    }
    Some(match code {
        "Tab" => Key::Toggle,
        "KeyW" => Key::Forward,
        "KeyS" => Key::Backward,
        "KeyA" => Key::StrafeLeft,
        "KeyD" => Key::StrafeRight,
        "KeyE" => Key::Rise,
        "KeyQ" => Key::Fall,
        "ShiftLeft" => Key::Thrust,
        "ControlLeft" => Key::Fine,
        "KeyF" => Key::Objects,
        "KeyT" => Key::Tools,
        "KeyG" => Key::Settings,
        "KeyH" => Key::Overlays,
        "KeyM" => Key::Menu,
        "KeyC" => Key::Duplicate,
        "KeyV" => Key::Select,
        "KeyY" => Key::AreaShape,
        "KeyZ" if shift => Key::Redo,
        "KeyZ" => Key::Undo,
        "Delete" | "Backspace" => Key::Delete,
        "Escape" => Key::Back,
        "Enter" | "NumpadEnter" => Key::Enter,
        "Space" => Key::Accept,
        _ => return None,
    })
}

/// Whether Forge takes the key `code`. The page sends no repeats.
pub fn key(code: &str, down: bool) -> bool {
    match code {
        "ShiftLeft" | "ShiftRight" => SHIFT.store(down, Ordering::Relaxed),
        "MetaLeft" | "MetaRight" => COMMAND.store(down, Ordering::Relaxed),
        _ => {}
    }
    key_of(
        code,
        COMMAND.load(Ordering::Relaxed),
        SHIFT.load(Ordering::Relaxed),
    )
    .is_some_and(|key| forge_controls::key(key, down, false))
}

/// Whether Forge takes the mouse button (the DOM's 0 left, 2 right).
pub fn mouse_button(button: u32, down: bool) -> bool {
    matches!(button, 0 | 2) && forge_controls::mouse_button(button == 0, down)
}

/// Whether Forge takes the look.
pub fn mouse_look(dx: f64, dy: f64) -> bool {
    forge_controls::mouse_look(dx as f32, dy as f32)
}

/// The wheel turned `notches`, up for more.
pub fn mouse_wheel(notches: f64) {
    forge_controls::mouse_wheel(notches as f32);
}

/// The game lost focus.
pub fn release() {
    SHIFT.store(false, Ordering::Relaxed);
    COMMAND.store(false, Ordering::Relaxed);
    forge_controls::release_keys();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_the_desktops() {
        assert_eq!(key_of("Tab", false, false), Some(Key::Toggle));
        assert_eq!(key_of("KeyQ", false, false), Some(Key::Fall));
        assert_eq!(key_of("KeyQ", true, false), None);
        assert_eq!(key_of("KeyZ", true, false), Some(Key::Undo));
        assert_eq!(key_of("KeyZ", false, true), Some(Key::Redo));
        assert_eq!(key_of("F1", false, false), None);
    }
}
