//! Window input to `input::backend::keyboard::KeyboardMouse` names.
//!
//! Keys go by physical position (`winit::keyboard::KeyCode`, the W3C
//! `KeyboardEvent.code` set), so WASD stays WASD on AZERTY and Dvorak
//! layouts. Every name produced here is one `input::bindings` accepts; a
//! test checks that against `canonical_key`.

use input::bindings::MouseButton;
use winit::keyboard::KeyCode;

/// The logical text path is separate from physical pad bindings. Preedit
/// belongs to the OS; never submit it or let its editing keys drive the pad.
pub(crate) fn text_input(
    keyboard: &input::backend::keyboard::KeyboardMouse,
    name: Option<&str>,
    logical: &winit::keyboard::Key,
    text: Option<&str>,
    down: bool,
    composing: bool,
) -> bool {
    use input::backend::keyboard::TextAction;
    use winit::keyboard::{Key, NamedKey};
    let control = match logical {
        Key::Named(NamedKey::Backspace) => Some(TextAction::Backspace),
        Key::Named(NamedKey::Enter) => Some(TextAction::Accept),
        Key::Named(NamedKey::Escape) => Some(TextAction::Cancel),
        _ => None,
    };
    let candidate = composing
        || control.is_some()
        || matches!(
            logical,
            Key::Character(_)
                | Key::Dead(_)
                | Key::Named(
                    NamedKey::Shift
                        | NamedKey::Control
                        | NamedKey::Alt
                        | NamedKey::AltGraph
                        | NamedKey::CapsLock
                )
        );
    let action = if composing {
        None
    } else {
        control.or_else(|| text.map(|s| TextAction::Insert(s.into())))
    };
    keyboard.text_key(name, down, candidate, action)
}

/// The W3C `code` name for a key the input layer knows, or `None` for keys
/// it has no binding name for (and for Cmd/Super, which the shell keeps for
/// host shortcuts).
pub fn key_name(code: KeyCode) -> Option<&'static str> {
    use KeyCode::*;
    Some(match code {
        KeyA => "KeyA",
        KeyB => "KeyB",
        KeyC => "KeyC",
        KeyD => "KeyD",
        KeyE => "KeyE",
        KeyF => "KeyF",
        KeyG => "KeyG",
        KeyH => "KeyH",
        KeyI => "KeyI",
        KeyJ => "KeyJ",
        KeyK => "KeyK",
        KeyL => "KeyL",
        KeyM => "KeyM",
        KeyN => "KeyN",
        KeyO => "KeyO",
        KeyP => "KeyP",
        KeyQ => "KeyQ",
        KeyR => "KeyR",
        KeyS => "KeyS",
        KeyT => "KeyT",
        KeyU => "KeyU",
        KeyV => "KeyV",
        KeyW => "KeyW",
        KeyX => "KeyX",
        KeyY => "KeyY",
        KeyZ => "KeyZ",
        Digit0 => "Digit0",
        Digit1 => "Digit1",
        Digit2 => "Digit2",
        Digit3 => "Digit3",
        Digit4 => "Digit4",
        Digit5 => "Digit5",
        Digit6 => "Digit6",
        Digit7 => "Digit7",
        Digit8 => "Digit8",
        Digit9 => "Digit9",
        F1 => "F1",
        F2 => "F2",
        F3 => "F3",
        F4 => "F4",
        F5 => "F5",
        F6 => "F6",
        F7 => "F7",
        F8 => "F8",
        F9 => "F9",
        F10 => "F10",
        F11 => "F11",
        F12 => "F12",
        Space => "Space",
        Enter | NumpadEnter => "Enter",
        Escape => "Escape",
        Tab => "Tab",
        Backspace => "Backspace",
        CapsLock => "CapsLock",
        Delete => "Delete",
        Insert => "Insert",
        Home => "Home",
        End => "End",
        PageUp => "PageUp",
        PageDown => "PageDown",
        ArrowUp => "ArrowUp",
        ArrowDown => "ArrowDown",
        ArrowLeft => "ArrowLeft",
        ArrowRight => "ArrowRight",
        ShiftLeft => "ShiftLeft",
        ShiftRight => "ShiftRight",
        ControlLeft => "ControlLeft",
        ControlRight => "ControlRight",
        AltLeft => "AltLeft",
        AltRight => "AltRight",
        Comma => "Comma",
        Period => "Period",
        Slash => "Slash",
        Semicolon => "Semicolon",
        Quote => "Quote",
        BracketLeft => "BracketLeft",
        BracketRight => "BracketRight",
        Backslash => "Backslash",
        Minus => "Minus",
        Equal => "Equal",
        Backquote => "Backquote",
        _ => return None,
    })
}

/// The input layer's mouse button for a window mouse button.
pub fn mouse_button(b: winit::event::MouseButton) -> Option<MouseButton> {
    use winit::event::MouseButton as W;
    Some(match b {
        W::Left => MouseButton::Left,
        W::Right => MouseButton::Right,
        W::Middle => MouseButton::Middle,
        W::Back => MouseButton::Back,
        W::Forward => MouseButton::Forward,
        W::Other(_) => return None,
    })
}

/// Host shortcuts, recognised while Cmd (Super) is held. Keys pressed with
/// Cmd never reach the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Cmd+Q: quit.
    Quit,
    /// Cmd+F or Cmd+Enter: toggle borderless fullscreen.
    Fullscreen,
    /// Cmd+P: pause or resume the guest.
    Pause,
}

pub fn shortcut(code: KeyCode) -> Option<Shortcut> {
    match code {
        KeyCode::KeyQ => Some(Shortcut::Quit),
        KeyCode::KeyF | KeyCode::Enter => Some(Shortcut::Fullscreen),
        KeyCode::KeyP => Some(Shortcut::Pause),
        _ => None,
    }
}

/// What a key does with the debug menu (docs/extensions/debug-menu/debug-menu.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    /// The menu takes it (the guest never sees the press); `None` is a key
    /// it swallows without using, while it is open.
    Take(Option<debug_menu::Key>),
    /// Not the menu's: as before.
    Pass,
}

/// Backquote opens and closes the menu (it is bound to nothing and not in
/// docs/platform/input/host-keyboard.md). While open: the arrows move and change,
/// PageUp/PageDown page, Home/End jump, Enter or Space selects, Escape
/// goes back (clearing a search first), Backspace erases a search letter
/// or goes back, `f` stars the selected row, and any other letter, digit
/// or `/ - . _` types a search over every section. Modifiers and function
/// keys are not the menu's; the rest are swallowed.
pub fn menu_key(code: KeyCode, open: bool) -> MenuKey {
    use debug_menu::{Key, Nav};
    if code == KeyCode::Backquote {
        return MenuKey::Take(Some(Key::Toggle));
    }
    if !open {
        return MenuKey::Pass;
    }
    if let Some(c) = printable(code) {
        return MenuKey::Take(Some(Key::Char(c)));
    }
    use KeyCode as K;
    match code {
        K::ShiftLeft
        | K::ShiftRight
        | K::ControlLeft
        | K::ControlRight
        | K::AltLeft
        | K::AltRight
        | K::SuperLeft
        | K::SuperRight
        | K::F1
        | K::F2
        | K::F3
        | K::F4
        | K::F5
        | K::F6
        | K::F7
        | K::F8
        | K::F9
        | K::F10
        | K::F11
        | K::F12 => MenuKey::Pass,
        _ => MenuKey::Take(match code {
            K::ArrowUp => Some(Key::Nav(Nav::Up)),
            K::ArrowDown => Some(Key::Nav(Nav::Down)),
            K::ArrowLeft => Some(Key::Nav(Nav::Left)),
            K::ArrowRight => Some(Key::Nav(Nav::Right)),
            K::PageUp => Some(Key::Nav(Nav::PageUp)),
            K::PageDown => Some(Key::Nav(Nav::PageDown)),
            K::Home => Some(Key::Nav(Nav::Home)),
            K::End => Some(Key::Nav(Nav::End)),
            K::Enter | K::NumpadEnter => Some(Key::Nav(Nav::Select)),
            K::Space => Some(Key::Space),
            K::Escape => Some(Key::Nav(Nav::Back)),
            K::Backspace => Some(Key::Erase),
            _ => None,
        }),
    }
}

/// The character a key types into the menu's search.
fn printable(code: KeyCode) -> Option<char> {
    use KeyCode::*;
    Some(match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        Digit0 => '0',
        Digit1 => '1',
        Digit2 => '2',
        Digit3 => '3',
        Digit4 => '4',
        Digit5 => '5',
        Digit6 => '6',
        Digit7 => '7',
        Digit8 => '8',
        Digit9 => '9',
        Minus => '-',
        Period => '.',
        Slash => '/',
        _ => return None,
    })
}

/// What the shell knows when a mouse button changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseContext {
    /// `AppConfig::mouse_capture`.
    pub capture_enabled: bool,
    /// The cursor is captured now.
    pub captured: bool,
    /// Cmd (Super) is held: the mouse belongs to the host.
    pub super_held: bool,
    /// Pressed (true) or released.
    pub down: bool,
    /// The left button.
    pub left: bool,
    /// A menu owns the screen and the mouse is its pointer
    /// ([`input::pointer::menu_up`]).
    pub menu_up: bool,
}

/// What to do with a mouse button event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    /// Capture the cursor; the click itself is not forwarded.
    Capture,
    /// Forward to the keyboard+mouse pad.
    Forward,
    /// Feed the menu pointer ([`input::pointer`]).
    Pointer,
    /// Drop it.
    Ignore,
}

/// Mouse routing. While Cmd is held nothing is captured or forwarded (Cmd
/// releases capture, and a Cmd-click must not grab it back). Without
/// capture enabled, buttons always go to the pad. While a menu is up the
/// mouse is its pointer and is never captured.
pub fn mouse_action(c: MouseContext) -> MouseAction {
    if c.super_held {
        MouseAction::Ignore
    } else if c.menu_up {
        MouseAction::Pointer
    } else if !c.capture_enabled || c.captured {
        MouseAction::Forward
    } else if c.down && c.left {
        MouseAction::Capture
    } else {
        MouseAction::Ignore
    }
}

/// A window position (physical pixels) as a point of the presented frame:
/// `[0, 1]` on both axes, top-left origin. `None` outside the frame (the
/// bars around it). Before a frame has been drawn (`viewport` empty) the
/// frame is the whole window.
pub fn frame_point(
    at: (f64, f64),
    viewport: crate::scale::Viewport,
    window: (u32, u32),
) -> Option<[f32; 2]> {
    let (x, y, w, h) = if viewport.is_empty() {
        (0.0, 0.0, f64::from(window.0), f64::from(window.1))
    } else {
        (
            f64::from(viewport.x),
            f64::from(viewport.y),
            f64::from(viewport.width),
            f64::from(viewport.height),
        )
    };
    if !(w > 0.0 && h > 0.0 && at.0.is_finite() && at.1.is_finite()) {
        return None;
    }
    let (u, v) = ((at.0 - x) / w, (at.1 - y) / h);
    ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some([u as f32, v as f32])
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::backend::keyboard::KeyboardMouse;
    use input::bindings::{Bindings, canonical_key};
    use input::host::HostButton;

    #[test]
    fn an_open_menu_takes_the_keys_it_uses_and_types_the_rest_into_its_search() {
        use debug_menu::{Key, Nav};
        assert_eq!(
            menu_key(KeyCode::PageDown, true),
            MenuKey::Take(Some(Key::Nav(Nav::PageDown)))
        );
        assert_eq!(
            menu_key(KeyCode::Home, true),
            MenuKey::Take(Some(Key::Nav(Nav::Home)))
        );
        assert_eq!(
            menu_key(KeyCode::Backspace, true),
            MenuKey::Take(Some(Key::Erase))
        );
        assert_eq!(
            menu_key(KeyCode::KeyG, true),
            MenuKey::Take(Some(Key::Char('g')))
        );
        assert_eq!(
            menu_key(KeyCode::Digit4, true),
            MenuKey::Take(Some(Key::Char('4')))
        );
        assert_eq!(menu_key(KeyCode::ShiftLeft, true), MenuKey::Pass);
        assert_eq!(menu_key(KeyCode::F5, true), MenuKey::Pass);
        assert_eq!(menu_key(KeyCode::Tab, true), MenuKey::Take(None));
        assert_eq!(menu_key(KeyCode::KeyG, false), MenuKey::Pass);
    }

    #[test]
    fn backquote_is_the_menu_and_an_open_menu_takes_every_key() {
        use debug_menu::{Key, Nav};
        assert_eq!(
            menu_key(KeyCode::Backquote, false),
            MenuKey::Take(Some(Key::Toggle))
        );
        assert_eq!(
            menu_key(KeyCode::Backquote, true),
            MenuKey::Take(Some(Key::Toggle))
        );
        assert_eq!(
            menu_key(KeyCode::ArrowUp, false),
            MenuKey::Pass,
            "closed: the game's"
        );
        assert_eq!(menu_key(KeyCode::KeyW, false), MenuKey::Pass);
        assert_eq!(
            menu_key(KeyCode::ArrowDown, true),
            MenuKey::Take(Some(Key::Nav(Nav::Down)))
        );
        assert_eq!(
            menu_key(KeyCode::Enter, true),
            MenuKey::Take(Some(Key::Nav(Nav::Select)))
        );
        assert_eq!(
            menu_key(KeyCode::Space, true),
            MenuKey::Take(Some(Key::Space))
        );
        assert_eq!(
            menu_key(KeyCode::Escape, true),
            MenuKey::Take(Some(Key::Nav(Nav::Back)))
        );
        assert_eq!(
            menu_key(KeyCode::Tab, true),
            MenuKey::Take(None),
            "swallowed"
        );
        // Backquote is no binding of the default table.
        let b =
            Bindings::from_toml(include_str!("../../../../docs/input/input-default.toml")).unwrap();
        assert!(!format!("{b:?}").to_lowercase().contains("backquote"));
    }

    /// Every `KeyCode` winit can deliver that we name.
    fn all_named() -> Vec<(KeyCode, &'static str)> {
        use KeyCode::*;
        let codes = [
            KeyA,
            KeyB,
            KeyC,
            KeyD,
            KeyE,
            KeyF,
            KeyG,
            KeyH,
            KeyI,
            KeyJ,
            KeyK,
            KeyL,
            KeyM,
            KeyN,
            KeyO,
            KeyP,
            KeyQ,
            KeyR,
            KeyS,
            KeyT,
            KeyU,
            KeyV,
            KeyW,
            KeyX,
            KeyY,
            KeyZ,
            Digit0,
            Digit1,
            Digit2,
            Digit3,
            Digit4,
            Digit5,
            Digit6,
            Digit7,
            Digit8,
            Digit9,
            F1,
            F2,
            F3,
            F4,
            F5,
            F6,
            F7,
            F8,
            F9,
            F10,
            F11,
            F12,
            Space,
            Enter,
            NumpadEnter,
            Escape,
            Tab,
            Backspace,
            CapsLock,
            Delete,
            Insert,
            Home,
            End,
            PageUp,
            PageDown,
            ArrowUp,
            ArrowDown,
            ArrowLeft,
            ArrowRight,
            ShiftLeft,
            ShiftRight,
            ControlLeft,
            ControlRight,
            AltLeft,
            AltRight,
            Comma,
            Period,
            Slash,
            Semicolon,
            Quote,
            BracketLeft,
            BracketRight,
            Backslash,
            Minus,
            Equal,
            Backquote,
        ];
        codes
            .into_iter()
            .map(|c| (c, key_name(c).unwrap_or_else(|| panic!("{c:?} unnamed"))))
            .collect()
    }

    #[test]
    fn every_name_is_accepted_by_the_input_layer() {
        for (code, name) in all_named() {
            assert!(
                canonical_key(name).is_some(),
                "{code:?} -> {name} rejected by input::bindings"
            );
        }
    }

    #[test]
    fn names_match_the_w3c_code_spelling() {
        // winit's KeyCode Debug spelling is the W3C `code` value.
        for (code, name) in all_named() {
            if code != KeyCode::NumpadEnter {
                assert_eq!(format!("{code:?}"), name);
            }
        }
    }

    #[test]
    fn host_keys_are_not_forwarded() {
        assert_eq!(key_name(KeyCode::SuperLeft), None);
        assert_eq!(key_name(KeyCode::SuperRight), None);
        assert_eq!(key_name(KeyCode::Fn), None);
    }

    #[test]
    fn default_bindings_through_the_map() {
        let kb = KeyboardMouse::new(Bindings::default());
        assert!(kb.key_down(key_name(KeyCode::Space).unwrap()));
        assert!(kb.key_down(key_name(KeyCode::KeyW).unwrap()));
        assert!(kb.key_down(key_name(KeyCode::Escape).unwrap()));
        assert!(kb.key_down(key_name(KeyCode::ControlLeft).unwrap()));
        let s = kb.state();
        assert!(s.buttons.contains(HostButton::South), "Space is A");
        assert!(s.buttons.contains(HostButton::Start), "Escape is Start");
        assert!(
            s.buttons.contains(HostButton::LeftStick),
            "Ctrl is crouch (left thumb)"
        );
        assert_eq!(s.left_stick, (0.0, 1.0), "W is forward");
        kb.key_up("KeyW");
        assert_eq!(kb.state().left_stick, (0.0, 0.0));
        kb.mouse_button(mouse_button(winit::event::MouseButton::Left).unwrap(), true);
        assert_eq!(kb.state().right_trigger, 1.0, "left mouse fires");
        assert_eq!(mouse_button(winit::event::MouseButton::Other(9)), None);
    }

    #[test]
    fn shortcuts() {
        assert_eq!(shortcut(KeyCode::KeyQ), Some(Shortcut::Quit));
        assert_eq!(shortcut(KeyCode::Enter), Some(Shortcut::Fullscreen));
        assert_eq!(shortcut(KeyCode::KeyW), None);
    }
    #[test]
    fn mouse_routing() {
        let c = MouseContext {
            capture_enabled: true,
            captured: false,
            super_held: false,
            down: true,
            left: true,
            menu_up: false,
        };
        assert_eq!(mouse_action(c), MouseAction::Capture);
        assert_eq!(
            mouse_action(MouseContext {
                super_held: true,
                ..c
            }),
            MouseAction::Ignore,
            "Cmd-click must not recapture"
        );
        assert_eq!(
            mouse_action(MouseContext {
                super_held: true,
                captured: true,
                ..c
            }),
            MouseAction::Ignore,
            "nothing is forwarded while Cmd is held"
        );
        assert_eq!(
            mouse_action(MouseContext {
                super_held: true,
                capture_enabled: false,
                ..c
            }),
            MouseAction::Ignore
        );
        assert_eq!(
            mouse_action(MouseContext { left: false, ..c }),
            MouseAction::Ignore,
            "only left captures"
        );
        assert_eq!(
            mouse_action(MouseContext { down: false, ..c }),
            MouseAction::Ignore
        );
        assert_eq!(
            mouse_action(MouseContext {
                captured: true,
                ..c
            }),
            MouseAction::Forward
        );
        assert_eq!(
            mouse_action(MouseContext {
                captured: true,
                down: false,
                ..c
            }),
            MouseAction::Forward
        );
        assert_eq!(
            mouse_action(MouseContext {
                capture_enabled: false,
                left: false,
                ..c
            }),
            MouseAction::Forward
        );
    }

    #[test]
    fn a_window_position_is_a_point_of_the_presented_frame() {
        use crate::scale::Viewport;
        let bars = Viewport { x: 100, y: 0, width: 800, height: 600 };
        assert_eq!(frame_point((100.0, 0.0), bars, (1000, 600)), Some([0.0, 0.0]));
        assert_eq!(frame_point((500.0, 300.0), bars, (1000, 600)), Some([0.5, 0.5]));
        assert_eq!(frame_point((50.0, 300.0), bars, (1000, 600)), None, "in a bar");
        assert_eq!(
            frame_point((500.0, 300.0), Viewport::default(), (1000, 600)),
            Some([0.5, 0.5]),
            "no frame yet: the window"
        );
        assert_eq!(frame_point((f64::NAN, 0.0), bars, (1000, 600)), None);
    }

    #[test]
    fn a_menu_up_takes_the_mouse_as_a_pointer() {
        let c = MouseContext {
            capture_enabled: true,
            captured: false,
            super_held: false,
            down: true,
            left: true,
            menu_up: true,
        };
        assert_eq!(mouse_action(c), MouseAction::Pointer);
        for ctx in [
            MouseContext { down: false, ..c },
            MouseContext { left: false, ..c },
            MouseContext { captured: true, ..c },
            MouseContext { capture_enabled: false, ..c },
        ] {
            assert_eq!(mouse_action(ctx), MouseAction::Pointer, "{ctx:?}");
        }
        assert_eq!(
            mouse_action(MouseContext { super_held: true, ..c }),
            MouseAction::Ignore,
            "Cmd still hands the mouse to the host"
        );
        assert_eq!(
            mouse_action(MouseContext { menu_up: false, ..c }),
            MouseAction::Capture,
            "no menu, no pointer: mouse look is unchanged"
        );
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;
    use input::{
        backend::keyboard::{KeyboardMouse, TextAction},
        bindings::Bindings,
    };
    use winit::keyboard::{Key, NamedKey};

    #[test]
    fn logical_text_uses_layout_and_controls_are_captured_only_in_a_field() {
        let kb = KeyboardMouse::new(Bindings::default());
        let character = Key::Character("É".into());
        assert!(!text_input(
            &kb,
            Some("KeyW"),
            &character,
            Some("É"),
            true,
            false
        ));
        kb.set_text_target(Some(9));
        assert!(text_input(
            &kb,
            Some("KeyW"),
            &character,
            Some("É"),
            true,
            false
        ));
        assert!(text_input(
            &kb,
            Some("ShiftLeft"),
            &Key::Named(NamedKey::Shift),
            None,
            true,
            false
        ));
        for (key, name) in [
            (NamedKey::Backspace, "Backspace"),
            (NamedKey::Enter, "Enter"),
            (NamedKey::Escape, "Escape"),
        ] {
            assert!(text_input(
                &kb,
                Some(name),
                &Key::Named(key),
                None,
                true,
                false
            ));
        }
        assert_eq!(
            kb.take_text(9),
            vec![
                TextAction::Insert("É".into()),
                TextAction::Backspace,
                TextAction::Accept,
                TextAction::Cancel
            ]
        );
        assert!(!text_input(
            &kb,
            Some("ArrowLeft"),
            &Key::Named(NamedKey::ArrowLeft),
            None,
            true,
            false
        ));
        kb.set_text_target(None);
        assert!(
            text_input(
                &kb,
                Some("Enter"),
                &Key::Named(NamedKey::Enter),
                None,
                true,
                false
            ),
            "held repeat"
        );
        text_input(
            &kb,
            Some("Enter"),
            &Key::Named(NamedKey::Enter),
            None,
            false,
            false,
        );
        assert!(!text_input(
            &kb,
            Some("Enter"),
            &Key::Named(NamedKey::Enter),
            None,
            true,
            false
        ));
    }
    #[test]
    fn ime_preedit_and_dead_keys_do_not_type_or_drive_the_pad() {
        let kb = KeyboardMouse::new(Bindings::default());
        kb.set_text_target(Some(8));
        assert!(text_input(
            &kb,
            Some("Quote"),
            &Key::Dead(Some('´')),
            None,
            true,
            false
        ));
        assert!(text_input(
            &kb,
            Some("Enter"),
            &Key::Named(NamedKey::Enter),
            Some("x"),
            true,
            true
        ));
        assert!(kb.take_text(8).is_empty());
        assert!(kb.commit_text("中é"));
        assert_eq!(kb.take_text(8), vec![TextAction::Insert("中é".into())]);
    }
}
