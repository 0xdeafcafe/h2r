//! ImGui names and macOS virtual key codes (HIToolbox Events.h) for term-keys.
//! The VT100 backend uses the legacy xterm encodings in the last column.
use dear_imgui_rs::Key;

pub(super) const PRINTABLE: &[(Key, u16, char, char)] = &[
    (Key::A, 0x00, 'a', 'A'),
    (Key::B, 0x0B, 'b', 'B'),
    (Key::C, 0x08, 'c', 'C'),
    (Key::D, 0x02, 'd', 'D'),
    (Key::E, 0x0E, 'e', 'E'),
    (Key::F, 0x03, 'f', 'F'),
    (Key::G, 0x05, 'g', 'G'),
    (Key::H, 0x04, 'h', 'H'),
    (Key::I, 0x22, 'i', 'I'),
    (Key::J, 0x26, 'j', 'J'),
    (Key::K, 0x28, 'k', 'K'),
    (Key::L, 0x25, 'l', 'L'),
    (Key::M, 0x2E, 'm', 'M'),
    (Key::N, 0x2D, 'n', 'N'),
    (Key::O, 0x1F, 'o', 'O'),
    (Key::P, 0x23, 'p', 'P'),
    (Key::Q, 0x0C, 'q', 'Q'),
    (Key::R, 0x0F, 'r', 'R'),
    (Key::S, 0x01, 's', 'S'),
    (Key::T, 0x11, 't', 'T'),
    (Key::U, 0x20, 'u', 'U'),
    (Key::V, 0x09, 'v', 'V'),
    (Key::W, 0x0D, 'w', 'W'),
    (Key::X, 0x07, 'x', 'X'),
    (Key::Y, 0x10, 'y', 'Y'),
    (Key::Z, 0x06, 'z', 'Z'),
    (Key::Key0, 0x1D, '0', ')'),
    (Key::Key1, 0x12, '1', '!'),
    (Key::Key2, 0x13, '2', '@'),
    (Key::Key3, 0x14, '3', '#'),
    (Key::Key4, 0x15, '4', '$'),
    (Key::Key5, 0x17, '5', '%'),
    (Key::Key6, 0x16, '6', '^'),
    (Key::Key7, 0x1A, '7', '&'),
    (Key::Key8, 0x1C, '8', '*'),
    (Key::Key9, 0x19, '9', '('),
    (Key::Space, 0x31, ' ', ' '),
    (Key::Apostrophe, 0x27, '\'', '"'),
    (Key::Comma, 0x2B, ',', '<'),
    (Key::Minus, 0x1B, '-', '_'),
    (Key::Period, 0x2F, '.', '>'),
    (Key::Slash, 0x2C, '/', '?'),
    (Key::Semicolon, 0x29, ';', ':'),
    (Key::Equal, 0x18, '=', '+'),
    (Key::LeftBracket, 0x21, '[', '{'),
    (Key::Backslash, 0x2A, '\\', '|'),
    (Key::RightBracket, 0x1E, ']', '}'),
    (Key::GraveAccent, 0x32, '`', '~'),
];

pub(super) fn control(plain: char) -> Option<u8> {
    match plain {
        'a'..='z' => Some(plain as u8 - b'a' + 1),
        ' ' => Some(0),
        '[' => Some(27),
        '\\' => Some(28),
        ']' => Some(29),
        '6' => Some(30),
        '-' => Some(31),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Legacy {
    Byte(u8),
    Tab,
    Cursor(u8),
    Function(u8),
    Tilde(u8),
}

impl Legacy {
    pub(super) fn append(self, out: &mut Vec<u8>, application_cursor: bool, modifier: u8) {
        match self {
            Self::Byte(byte) => out.push(byte),
            Self::Tab if modifier & 1 == 0 => out.extend_from_slice(b"\x1b[Z"),
            Self::Tab => out.push(b'\t'),
            Self::Cursor(code) | Self::Function(code) if modifier > 1 => {
                out.extend_from_slice(format!("\x1b[1;{modifier}{}", char::from(code)).as_bytes());
            }
            Self::Cursor(code) | Self::Function(code) => {
                let ss3 = application_cursor || matches!(self, Self::Function(_));
                out.extend_from_slice(&[27, if ss3 { b'O' } else { b'[' }, code]);
            }
            Self::Tilde(code) if modifier > 1 => {
                out.extend_from_slice(format!("\x1b[{code};{modifier}~").as_bytes());
            }
            Self::Tilde(code) => out.extend_from_slice(format!("\x1b[{code}~").as_bytes()),
        }
    }
}

use Legacy::*;
pub(super) const SPECIAL: &[(Key, u16, Legacy)] = &[
    (Key::Enter, 0x24, Byte(b'\r')),
    (Key::KeypadEnter, 0x4C, Byte(b'\r')),
    (Key::Escape, 0x35, Byte(27)),
    (Key::Backspace, 0x33, Byte(127)),
    (Key::Tab, 0x30, Tab),
    (Key::UpArrow, 0x7E, Cursor(b'A')),
    (Key::DownArrow, 0x7D, Cursor(b'B')),
    (Key::RightArrow, 0x7C, Cursor(b'C')),
    (Key::LeftArrow, 0x7B, Cursor(b'D')),
    (Key::Home, 0x73, Cursor(b'H')),
    (Key::End, 0x77, Cursor(b'F')),
    (Key::Insert, 0x72, Tilde(2)),
    (Key::Delete, 0x75, Tilde(3)),
    (Key::PageUp, 0x74, Tilde(5)),
    (Key::PageDown, 0x79, Tilde(6)),
    (Key::F1, 0x7A, Function(b'P')),
    (Key::F2, 0x78, Function(b'Q')),
    (Key::F3, 0x63, Function(b'R')),
    (Key::F4, 0x76, Function(b'S')),
    (Key::F5, 0x60, Tilde(15)),
    (Key::F6, 0x61, Tilde(17)),
    (Key::F7, 0x62, Tilde(18)),
    (Key::F8, 0x64, Tilde(19)),
    (Key::F9, 0x65, Tilde(20)),
    (Key::F10, 0x6D, Tilde(21)),
    (Key::F11, 0x67, Tilde(23)),
    (Key::F12, 0x6F, Tilde(24)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_obeys_cursor_mode_and_modifier_bits() {
        let mut bytes = Vec::new();
        Cursor(b'A').append(&mut bytes, false, 1);
        Cursor(b'A').append(&mut bytes, true, 1);
        Cursor(b'A').append(&mut bytes, true, 6); // Ctrl+Shift
        Tab.append(&mut bytes, false, 2);
        Tilde(3).append(&mut bytes, false, 5);
        assert_eq!(bytes, b"\x1b[A\x1bOA\x1b[1;6A\x1b[Z\x1b[3;5~");
        assert_eq!(control('c'), Some(3));
    }
}
