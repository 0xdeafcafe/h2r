//! What this platform calls things: its keys, its file manager, itself. The
//! app's text is written as a Mac says it, and [`say`] and [`keys`] put it in
//! this platform's words.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::{Host, host};

/// Whether the keyboard has Cmd and Option. In a browser that is the
/// visitor's.
pub fn apple_keys() -> bool {
    static APPLE: OnceLock<bool> = OnceLock::new();
    *APPLE.get_or_init(crate::sys::apple_keys)
}

/// The key that does what Cmd does on a Mac.
pub fn command() -> &'static str {
    if apple_keys() { "Cmd" } else { "Ctrl" }
}

/// The key that does what Option does on a Mac.
pub fn option() -> &'static str {
    if apple_keys() { "Option" } else { "Alt" }
}

/// The program that shows folders, inside a sentence: `the Finder`.
pub fn file_manager() -> &'static str {
    manager(host())
}

fn manager(host: Host) -> &'static str {
    match host {
        Host::Mac => "the Finder",
        Host::Windows => "Explorer",
        _ => "the file manager",
    }
}

/// The words on a button that shows a file where it is.
pub fn show_in_manager() -> &'static str {
    shows(host())
}

fn shows(host: Host) -> &'static str {
    match host {
        Host::Mac => "Show in Finder",
        Host::Windows => "Show in Explorer",
        _ => "Show in its folder",
    }
}

/// Where the system keeps passwords, inside a sentence: `the Keychain`.
pub fn secrets() -> &'static str {
    store(host())
}

fn store(host: Host) -> &'static str {
    match host {
        Host::Mac => "the Keychain",
        Host::Windows => "Windows Credential Manager",
        _ => "the system's password store",
    }
}

/// This machine, inside a sentence: `this Mac`.
pub fn this_computer() -> &'static str {
    computer(host())
}

fn computer(host: Host) -> &'static str {
    match host {
        Host::Mac => "this Mac",
        Host::Windows => "this PC",
        _ => "this computer",
    }
}

/// A chord as this keyboard has it: `Shift+Cmd+Z` is the Mac's `⇧⌘Z`, and
/// `Shift+Ctrl+Z` elsewhere. Written as words or as the Mac's own marks.
pub fn keys(chord: &str) -> String {
    if apple_keys() { marks(chord) } else { spelt(chord) }
}

/// Each modifier: its word in the shortcut table, the Mac's mark, and its
/// word on any other keyboard. The Mac's order.
const MODIFIERS: [(&str, char, &str); 4] =
    [("Ctrl+", '\u{2303}', "Ctrl+"), ("Alt+", '\u{2325}', "Alt+"), ("Shift+", '\u{21e7}', "Shift+"), ("Cmd+", '\u{2318}', "Ctrl+")];

fn marks(chord: &str) -> String {
    let (mut out, mut key) = (String::new(), chord);
    for (word, mark, _) in MODIFIERS {
        if let Some(rest) = key.strip_prefix(word) {
            key = rest;
            out.push(mark);
        }
    }
    out.push_str(match key {
        "Del" | "Delete" | "Backspace" => "\u{232b}",
        "Esc" | "Escape" => "\u{238b}",
        "Enter" | "Return" => "\u{23ce}",
        "Tab" => "\u{21e5}",
        key => key,
    });
    out
}

fn spelt(chord: &str) -> String {
    let mut out = String::with_capacity(chord.len());
    for c in chord.chars() {
        match (MODIFIERS.iter().find(|(_, mark, _)| *mark == c), c) {
            (Some((_, _, word)), _) => out.push_str(word),
            (None, '\u{23ce}') => out.push_str("Enter"),
            (None, '\u{232b}') => out.push_str("Backspace"),
            (None, '\u{238b}') => out.push_str("Esc"),
            (None, c) => out.push(c),
        }
    }
    out.replace("Cmd+", "Ctrl+")
}

/// A sentence written for a Mac, in this platform's words.
pub fn say(text: &str) -> Cow<'_, str> {
    say_on(text, host(), apple_keys())
}

/// [`say`] for words that are written in the app itself and are wanted for as
/// long as it runs: a pane's name.
pub fn fixed(text: &'static str) -> &'static str {
    static SAID: Mutex<BTreeMap<&'static str, &'static str>> = Mutex::new(BTreeMap::new());
    match say(text) {
        Cow::Borrowed(_) => text,
        Cow::Owned(here) => SAID.lock().unwrap_or_else(PoisonError::into_inner).entry(text).or_insert_with(|| Box::leak(here.into_boxed_str())),
    }
}

/// [`say`] as `host` would have it, with or without an Apple keyboard: for a
/// test that a text can be said on every platform.
pub fn say_on(text: &str, host: Host, apple: bool) -> Cow<'_, str> {
    let this = computer(host);
    let capital = this.replacen('t', "T", 1);
    let places = [
        ("Show in Finder", shows(host)),
        ("the Finder", manager(host)),
        ("this Mac", this),
        ("This Mac", &capital),
        ("the Keychain", store(host)),
        ("your Keychain", store(host)),
    ];
    let named = [("Cmd", "Ctrl"), ("Option", "Alt")];
    let places = places.into_iter().filter(|_| host != Host::Mac);
    let mut out = Cow::Borrowed(text);
    for (mac, here) in places.chain(named.into_iter().filter(|_| !apple)) {
        if whole(&out, mac).next().is_some() {
            out = Cow::Owned(put(&out, mac, here));
        }
    }
    out
}

/// Where `word` stands in `text` as a word of its own.
fn whole<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(at, _)| at).filter(move |&at| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn put(text: &str, word: &str, here: &str) -> String {
    let (mut out, mut from) = (String::with_capacity(text.len()), 0);
    for at in whole(text, word) {
        out.push_str(&text[from..at]);
        out.push_str(here);
        from = at + word.len();
    }
    out.push_str(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_is_written_as_each_keyboard_has_it() {
        for (chord, mac, other) in [
            ("Cmd+W", "\u{2318}W", "Ctrl+W"),
            ("Alt+Cmd+W", "\u{2325}\u{2318}W", "Alt+Ctrl+W"),
            ("Shift+Cmd+T", "\u{21e7}\u{2318}T", "Shift+Ctrl+T"),
            ("Cmd+Return", "\u{2318}\u{23ce}", "Ctrl+Return"),
            ("Del", "\u{232b}", "Del"),
            ("Space", "Space", "Space"),
            ("", "", ""),
        ] {
            assert_eq!(marks(chord), mac);
            assert_eq!(spelt(chord), other);
        }
        assert_eq!(spelt("\u{21e7}\u{2318}Z"), "Shift+Ctrl+Z");
        assert_eq!(spelt("\u{2318}\u{23ce}"), "Ctrl+Enter");
        assert_eq!(marks("\u{21e7}\u{2318}Z"), "\u{21e7}\u{2318}Z");
    }

    #[test]
    fn a_sentence_for_a_mac_is_said_as_each_platform_says_it() {
        let text = "Shows it in the Finder of this Mac. Cmd and a click pick several, Option shows the keys";
        assert_eq!(say_on(text, Host::Mac, true), text);
        assert_eq!(say_on(text, Host::Windows, false), "Shows it in Explorer of this PC. Ctrl and a click pick several, Alt shows the keys");
        assert_eq!(say_on(text, Host::Linux, false), "Shows it in the file manager of this computer. Ctrl and a click pick several, Alt shows the keys");
        assert_eq!(say_on("It stays in your Keychain", Host::Windows, false), "It stays in Windows Credential Manager");
        assert_eq!(say_on("It stays in the Keychain", Host::Linux, false), "It stays in the system's password store");
        assert_eq!(say_on("Shift+Cmd+Z", Host::Linux, false), "Shift+Ctrl+Z");
        // A visitor with a Mac has its keys, and its browser no Finder.
        assert_eq!(say_on("Cmd and this Mac's files", Host::Browser, true), "Cmd and this computer's files");
    }

    #[test]
    fn a_word_inside_another_is_left() {
        for text in ["Options", "Command", "this Machine"] {
            assert_eq!(say_on(text, Host::Linux, false), text);
        }
    }

    #[test]
    fn a_mac_is_never_made_to_copy_its_words() {
        assert!(matches!(say_on("this Mac", Host::Mac, true), Cow::Borrowed(_)));
    }
}
