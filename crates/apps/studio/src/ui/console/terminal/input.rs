//! Translate ImGui's platform text (including composed characters) and its
//! non-text keys into the sequences consumed by the PTY's foreground program.
use dear_imgui_rs::{Key, Ui, sys};
use std::ffi::{CStr, CString};
use vt100::Screen;

pub(super) fn bytes(ui: &Ui, screen: &Screen) -> Vec<u8> {
    let io = ui.io();
    let pressed = |key| ui.is_key_pressed_with_repeat(key, true);
    let clipboard_shortcut = io.key_super() || (io.key_ctrl() && io.key_shift());
    if clipboard_shortcut && pressed(Key::V) {
        return paste(ui, screen.bracketed_paste());
    }
    if clipboard_shortcut && pressed(Key::C) {
        if let Ok(text) = CString::new(screen.contents()) {
            // SAFETY: the caller supplies this frame's active context and the
            // owned C string lives through ImGui's synchronous clipboard call.
            ui.with_bound_context(|| unsafe { sys::igSetClipboardText(text.as_ptr()) });
        }
        return Vec::new();
    }
    if io.key_super() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if io.key_ctrl() && !io.key_alt() {
        const LETTERS: [Key; 26] = [
            Key::A,
            Key::B,
            Key::C,
            Key::D,
            Key::E,
            Key::F,
            Key::G,
            Key::H,
            Key::I,
            Key::J,
            Key::K,
            Key::L,
            Key::M,
            Key::N,
            Key::O,
            Key::P,
            Key::Q,
            Key::R,
            Key::S,
            Key::T,
            Key::U,
            Key::V,
            Key::W,
            Key::X,
            Key::Y,
            Key::Z,
        ];
        for (i, key) in LETTERS.iter().enumerate() {
            if pressed(*key) {
                out.push(i as u8 + 1);
            }
        }
        for (key, byte) in [
            (Key::Space, 0),
            (Key::LeftBracket, 27),
            (Key::Backslash, 28),
            (Key::RightBracket, 29),
            (Key::Key6, 30),
            (Key::Minus, 31),
        ] {
            if pressed(key) {
                out.push(byte);
            }
        }
    } else {
        ui.with_bound_context(|| {
            // SAFETY: the Unicode queue belongs to the bound context for this
            // frame. Copy it before leaving the closure or calling ImGui again.
            let queue = unsafe { &(*sys::igGetIO_Nil()).InputQueueCharacters };
            if queue.Size > 0 {
                let chars = unsafe { std::slice::from_raw_parts(queue.Data, queue.Size as usize) };
                for c in chars.iter().filter_map(|&n| char::from_u32(n)) {
                    if !c.is_control() {
                        if io.key_alt() && !io.key_ctrl() && c.is_ascii() {
                            out.push(27);
                        }
                        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                }
            }
        });
    }

    let modifier =
        1 + u8::from(io.key_shift()) + 2 * u8::from(io.key_alt()) + 4 * u8::from(io.key_ctrl());
    for (key, seq) in [
        (Key::Enter, "\r"),
        (Key::KeypadEnter, "\r"),
        (Key::Backspace, "\x7f"),
        (Key::Escape, "\x1b"),
        (Key::Tab, if io.key_shift() { "\x1b[Z" } else { "\t" }),
    ] {
        if pressed(key) {
            out.extend_from_slice(seq.as_bytes());
        }
    }
    for (key, code) in [
        (Key::UpArrow, 'A'),
        (Key::DownArrow, 'B'),
        (Key::RightArrow, 'C'),
        (Key::LeftArrow, 'D'),
        (Key::Home, 'H'),
        (Key::End, 'F'),
        (Key::F1, 'P'),
        (Key::F2, 'Q'),
        (Key::F3, 'R'),
        (Key::F4, 'S'),
    ] {
        if pressed(key) {
            if modifier > 1 {
                out.extend_from_slice(format!("\x1b[1;{modifier}{code}").as_bytes());
            } else {
                let ss3 = screen.application_cursor()
                    || matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4);
                out.extend_from_slice(&[27, if ss3 { b'O' } else { b'[' }, code as u8]);
            }
        }
    }
    for (key, code) in [
        (Key::Insert, 2),
        (Key::Delete, 3),
        (Key::PageUp, 5),
        (Key::PageDown, 6),
        (Key::F5, 15),
        (Key::F6, 17),
        (Key::F7, 18),
        (Key::F8, 19),
        (Key::F9, 20),
        (Key::F10, 21),
        (Key::F11, 23),
        (Key::F12, 24),
    ] {
        if pressed(key) {
            let seq = if modifier > 1 {
                format!("\x1b[{code};{modifier}~")
            } else {
                format!("\x1b[{code}~")
            };
            out.extend_from_slice(seq.as_bytes());
        }
    }
    out
}

fn paste(ui: &Ui, bracketed: bool) -> Vec<u8> {
    ui.with_bound_context(|| {
        // SAFETY: copy the clipboard backend's NUL-terminated result while the
        // context is bound, before the next clipboard call.
        let ptr = unsafe { sys::igGetClipboardText() };
        if ptr.is_null() {
            return Vec::new();
        }
        let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
        let text = text.replace("\r\n", "\n").replace('\n', "\r");
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\r' | '\t'))
            .collect();
        if bracketed {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.into_bytes()
        }
    })
}
