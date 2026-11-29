//! Translate ImGui's platform text (including composed characters) and its
//! non-text keys into the sequences consumed by the PTY's foreground program.
mod keys;

use super::backend::{KeyStroke, TerminalBackend};
use dear_imgui_rs::{Key, Ui, sys};
use std::ffi::{CStr, CString};

pub(super) fn copy(ui: &Ui, backend: &dyn TerminalBackend) -> bool {
    let io = ui.io();
    if !(io.key_super() || (io.key_ctrl() && io.key_shift())) || !ui.is_key_pressed(Key::C) {
        return false;
    }
    if let Ok(text) = CString::new(backend.copy_text()) {
        // SAFETY: the owned C string outlives the synchronous clipboard call.
        ui.with_bound_context(|| unsafe { sys::igSetClipboardText(text.as_ptr()) });
    }
    true
}

pub(super) fn bytes(
    ui: &Ui,
    backend: &mut dyn TerminalBackend,
    application_cursor: bool,
    bracketed_paste: bool,
) -> Vec<u8> {
    let io = ui.io();
    let shift = io.key_shift();
    let ctrl = io.key_ctrl();
    let alt = io.key_alt();
    if (io.key_super() || (ctrl && shift)) && ui.is_key_pressed(Key::V) {
        return paste(ui, bracketed_paste);
    }
    if io.key_super() {
        return Vec::new();
    }
    let stroke = KeyStroke {
        keycode: None,
        plain: None,
        text: "",
        shift,
        alt,
        ctrl,
        repeat: false,
    };
    let repeat = |key| !ui.is_key_pressed_with_repeat(key, false);
    let mut out = Vec::new();
    if ctrl && !alt {
        for &(key, keycode, plain, shifted) in keys::PRINTABLE {
            if !ui.is_key_pressed(key) {
                continue;
            }
            let mut buf = [0; 4];
            let text = if shift { shifted } else { plain }.encode_utf8(&mut buf);
            if let Some(encoded) = backend.encode_key(KeyStroke {
                keycode: Some(keycode),
                plain: Some(plain),
                text,
                repeat: repeat(key),
                ..stroke
            }) {
                out.extend(encoded);
            } else if let Some(byte) = keys::control(plain) {
                out.push(byte);
            }
        }
    } else {
        // ImGui's queue carries text committed by the OS, including IME and
        // dead keys. Associate a physical key only when ImGui has a matching
        // key down. An IME commit can contain text without any key event.
        let committed = ui.with_bound_context(|| {
            // SAFETY: copy the bound context's queue before the next ImGui call.
            let queue = unsafe { &(*sys::igGetIO_Nil()).InputQueueCharacters };
            if queue.Size == 0 {
                return String::new();
            }
            let chars = unsafe { std::slice::from_raw_parts(queue.Data, queue.Size as usize) };
            chars
                .iter()
                .filter_map(|&n| char::from_u32(n))
                .filter(|c| !c.is_control())
                .collect()
        });
        for ch in committed.chars() {
            let physical = keys::PRINTABLE.iter().find(|&&(key, _, plain, shifted)| {
                (ch == plain || ch == shifted) && ui.is_key_down(key)
            });
            let (keycode, plain, repeated) = physical
                .map_or((None, None, false), |&(key, code, plain, _)| {
                    (Some(code), Some(plain), repeat(key))
                });
            let mut buf = [0; 4];
            let text = ch.encode_utf8(&mut buf);
            // AltGr and Option may have been consumed to produce this text.
            let meta = alt && !ctrl && ch.is_ascii();
            if let Some(encoded) = backend.encode_key(KeyStroke {
                keycode,
                plain,
                text,
                alt: meta,
                ctrl: false,
                repeat: repeated,
                ..stroke
            }) {
                out.extend(encoded);
            } else {
                if meta {
                    out.push(27);
                }
                out.extend_from_slice(text.as_bytes());
            }
        }
    }
    for &(key, keycode, legacy) in keys::SPECIAL {
        if !ui.is_key_pressed(key) {
            continue;
        }
        if let Some(encoded) = backend.encode_key(KeyStroke {
            keycode: Some(keycode),
            repeat: repeat(key),
            ..stroke
        }) {
            out.extend(encoded);
        } else {
            let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
            legacy.append(&mut out, application_cursor, modifier);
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
