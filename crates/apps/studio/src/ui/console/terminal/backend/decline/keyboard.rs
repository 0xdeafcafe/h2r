//! The pinned term-keys encoder takes macOS virtual key codes, modifier bits
//! and text committed by the platform input method.
use super::super::KeyStroke;
use term_core::Terminal;
use term_keys::keys::{
    KeyAction, KeyEventType, KeyInput, KeyModes, OptionAsMeta, committed_text, flags, translate,
};

pub(super) fn encode(state: &Terminal, event: KeyStroke<'_>) -> Vec<u8> {
    let modes = state.modes();
    let modes = KeyModes {
        app_cursor: modes.app_cursor,
        app_keypad: modes.app_keypad,
        newline: modes.linefeed_newline,
        kitty_flags: state.kitty_keyboard_flags(),
        option_as_meta: OptionAsMeta::Both,
        composing: false,
    };
    let Some(keycode) = event.keycode else {
        return committed_text(None, modes, event.text);
    };
    let mut modifiers = 0;
    if event.shift {
        modifiers |= flags::SHIFT;
    }
    if event.ctrl {
        modifiers |= flags::CONTROL;
    }
    if event.alt {
        // Both Option keys send Meta in the Console. The encoder checks
        // for a side bit as well as the layout-independent Option flag.
        modifiers |= flags::OPTION | flags::LEFT_OPTION;
    }
    let input = KeyInput {
        keycode,
        chars: event.text.into(),
        chars_ignoring_mods: event.text.into(),
        chars_unshifted: event.plain.map_or_else(String::new, |c| c.to_string()),
        ascii: event.plain,
        flags: modifiers,
        numpad: keycode == 0x4c, // keypad Enter
        event: if event.repeat {
            KeyEventType::Repeat
        } else {
            KeyEventType::Press
        },
        ..KeyInput::default()
    };
    match translate(&input, modes) {
        KeyAction::Send(bytes) => bytes,
        KeyAction::ToTextInput => committed_text(Some(&input), modes, event.text),
        KeyAction::Ignore | KeyAction::ToMenu => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_core::{ImagePool, Term};

    #[test]
    fn control_chords_and_committed_text_follow_the_foreground_programs_keyboard_mode() {
        let mut term = Term::new(20, 3, 0, ImagePool::new(0));
        let ctrl_c = KeyStroke {
            keycode: Some(0x08),
            plain: Some('c'),
            text: "c",
            ctrl: true,
            shift: false,
            alt: false,
            repeat: false,
        };
        assert_eq!(encode(&term.state, ctrl_c), b"\x03");
        let ime = KeyStroke {
            keycode: None,
            plain: None,
            text: "界",
            ctrl: false,
            ..ctrl_c
        };
        assert_eq!(encode(&term.state, ime), "界".as_bytes());
        term.advance(b"\x1b[>1u");
        assert_eq!(encode(&term.state, ctrl_c), b"\x1b[99;5u");
        term.advance(b"\x1b[>24u");
        assert_eq!(encode(&term.state, ime), b"\x1b[0;;30028u");
    }
}
