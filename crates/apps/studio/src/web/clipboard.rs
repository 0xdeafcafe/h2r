//! The page owns the system clipboard only for the lifetime of a browser
//! event. Dear ImGui and Studio share the context's local text buffer.

use dear_imgui_rs::Key;

/// Whether the browser's `navigator.platform` is an Apple one, whose
/// command key is Cmd.
pub(super) fn apple(platform: &str) -> bool {
    ["Mac", "iPhone", "iPad"].iter().any(|p| platform.starts_with(p))
}

/// Only the ordinary clipboard chords belong to the browser. Shift+Cmd+V
/// belongs to Clip, Alt+Cmd+C to Cinematics, and bare letters to the tools.
pub(super) fn browser_key(key: &str, ctrl: bool, meta: bool, shift: bool, alt: bool) -> bool {
    ctrl != meta && !shift && !alt && matches!(key, "c" | "C" | "x" | "X" | "v" | "V")
}

/// The same destination for a browser menu choice and a keyboard shortcut.
/// The focused part handles the command during this call.
pub(super) trait Target {
    fn local_text(&self) -> String;
    fn set_local_text(&mut self, text: &str);
    fn route(&mut self, key: Key);
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reply {
    Ignore,
    Write(String),
    Pasted,
}

pub(super) fn transfer(target: &mut impl Target, event: &str, read: impl FnOnce() -> Option<String>) -> Reply {
    let key = match event {
        "copy" => Key::C,
        "cut" => Key::X,
        "paste" => {
            // An empty string would ask Studio to paste its last typed
            // clip. A file, a denied read or an empty clipboard must not.
            let Some(text) = read().filter(|s| !s.is_empty() && !s.contains('\0')) else {
                return Reply::Ignore;
            };
            target.set_local_text(&text);
            target.route(Key::V);
            return Reply::Pasted;
        }
        _ => return Reply::Ignore,
    };

    // Isolate this write. A field with no copyable text or a panel that
    // declines the command must not publish the previous selection. A
    // second copy of the same words is still a fresh write.
    let previous = target.local_text();
    target.set_local_text("");
    target.route(key);
    let text = target.local_text();
    if text.is_empty() {
        target.set_local_text(&previous);
        Reply::Ignore
    } else {
        Reply::Write(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Panel {
        text: String,
        selection: Option<String>,
        handled: Vec<Key>,
    }

    impl Target for Panel {
        fn local_text(&self) -> String {
            self.text.clone()
        }

        fn set_local_text(&mut self, text: &str) {
            self.text = text.to_owned();
        }

        fn route(&mut self, key: Key) {
            self.handled.push(key);
            match key {
                Key::V => self.selection = Some(self.text.clone()),
                Key::C | Key::X => {
                    if let Some(selected) = &self.selection {
                        self.text.clone_from(selected);
                    }
                    if key == Key::X {
                        self.selection = None;
                    }
                }
                _ => panic!("unexpected clipboard key"),
            }
        }
    }

    #[test]
    fn only_plain_command_chords_leave_the_canvas() {
        for key in ["c", "X", "v"] {
            assert!(browser_key(key, true, false, false, false));
            assert!(browser_key(key, false, true, false, false));
            assert!(!browser_key(key, false, false, false, false));
            assert!(!browser_key(key, false, true, true, false));
            assert!(!browser_key(key, true, false, false, true));
            assert!(!browser_key(key, true, true, false, false));
        }
        assert!(!browser_key("s", true, false, false, false));
    }

    #[test]
    fn cmd_is_the_command_key_on_apple_computers_only() {
        assert!(["MacIntel", "iPhone", "iPad"].iter().all(|p| apple(p)));
        assert!(!["Win32", "Linux x86_64", ""].iter().any(|p| apple(p)));
    }

    #[test]
    fn copy_then_cut_the_same_selection_once_each_and_never_replay_it() {
        let text = "selected".to_owned();
        let mut panel = Panel {
            selection: Some(text.clone()),
            ..Panel::default()
        };
        for event in ["copy", "cut"] {
            assert_eq!(transfer(&mut panel, event, || unreachable!()), Reply::Write(text.clone()));
        }
        assert_eq!(panel.handled, [Key::C, Key::X]);
        assert_eq!(panel.selection, None);
        assert_eq!(transfer(&mut panel, "copy", || unreachable!()), Reply::Ignore);
        assert_eq!(panel.text, text);
    }

    #[test]
    fn only_a_readable_paste_reaches_the_owner_and_uses_that_events_text() {
        let mut panel = Panel {
            text: "earlier clip".into(),
            ..Panel::default()
        };
        for read in [None, Some(""), Some("a\0b")] {
            assert_eq!(transfer(&mut panel, "paste", || read.map(str::to_owned)), Reply::Ignore);
        }
        assert!(panel.handled.is_empty());
        assert_eq!(panel.text, "earlier clip");
        for text in ["  café\n東京\t", " ", "new value"] {
            assert_eq!(transfer(&mut panel, "paste", || Some(text.into())), Reply::Pasted);
            assert_eq!(panel.selection.as_deref(), Some(text));
        }
        assert_eq!(panel.handled, [Key::V, Key::V, Key::V]);
    }

    #[cfg(feature = "native")]
    #[test]
    fn studio_list_entries_survive_a_plain_text_transfer_between_windows() {
        use crate::app::interact::{BlockClip, Clip, Interact};
        let clip = Clip::Block(BlockClip {
            layout: "parts".into(),
            size: 2,
            elements: vec![vec![0, 0xff].into(), vec![1, 2].into()],
            from: None,
        });
        let mut source = Interact::default();
        source.set(clip.clone());
        let mut panel = Panel {
            selection: source.take_outgoing(),
            ..Panel::default()
        };
        let Reply::Write(text) = transfer(&mut panel, "copy", || unreachable!()) else {
            panic!("Studio did not publish its clip");
        };
        let mut other = Panel::default();
        assert_eq!(transfer(&mut other, "paste", || Some(text)), Reply::Pasted);
        let mut destination = Interact::default();
        destination.sync_system(other.selection.as_deref().unwrap());
        assert_eq!(destination.clip(), Some(&clip));
        assert_eq!(destination.take_outgoing(), None);
    }
}
