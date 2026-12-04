//! The title screen's prompt names the keyboard's key
//! (`docs/platform/input/button-icons.md`, "The title prompt").
//!
//! The title screen (`ui\screens\game_shell\start_screen\start_screen` in
//! `mainmenu.map`) shows string `start_screen_0`, "PRESS START TO
//! CONTINUE". The screen also takes A, so on the keyboard the prompt names
//! the key bound to A: "PRESS SPACE TO CONTINUE" on the default bindings.
//! It is answered through the localized-string lookup's providers
//! (`community_variants`' hook on `0x1a0180`) by the string's id, only:
//!
//! - in the main menu's map (string ids are numbered per map),
//! - with the game's language English (the text is English; another
//!   language keeps its own retail prompt),
//! - while the keyboard's icon set is showing
//!   ([`crate::icons::keyboard_select_word_now`]): a pad keeps "START".

use guest_layout::memory::GuestMemory;

/// `start_screen_0` in `mainmenu.map`: "PRESS START TO CONTINUE" (row 1331
/// of the English table, the first of the start screen's `unic`'s two;
/// read from the disc with `h2 strings mainmenu --tag
/// ui\screens\game_shell\start_screen\start_screen`).
pub const START_SCREEN_PROMPT: u32 = 0x0e00_1811;

/// The loaded cache's header; its `+0x10` is 2 for the main menu
/// (`crate::mod_slots::CACHE_HEADER`).
const CACHE_HEADER: u32 = crate::mod_slots::CACHE_HEADER;
const CACHE_TYPE: u32 = 0x10;
const MAIN_MENU: u16 = 2;
/// The game's language (`0x11cae0` fills it, -1 before; 0 is English).
const LANGUAGE: u32 = 0x0047_ff38;
const ENGLISH: u32 = 0;

/// The prompt for string `id` with `select` the keyboard's select key's
/// word, when the main menu is loaded and the language is English.
pub fn prompt(id: u32, main_menu: bool, language: u32, select: Option<String>) -> Option<String> {
    if id != START_SCREEN_PROMPT || !main_menu || language != ENGLISH {
        return None;
    }
    Some(format!("PRESS {} TO CONTINUE", select?))
}

/// The lookup's answer for string `id` (see the module docs), or `None` to
/// leave it to the others.
pub fn text(id: u32, m: &dyn GuestMemory) -> Option<String> {
    if id != START_SCREEN_PROMPT {
        return None;
    }
    let main_menu = m
        .u32(CACHE_HEADER)
        .ok()
        .filter(|&h| h != 0)
        .and_then(|h| m.u16(h.wrapping_add(CACHE_TYPE)).ok())
        == Some(MAIN_MENU);
    let language = m.u32(LANGUAGE).unwrap_or(u32::MAX);
    prompt(id, main_menu, language, crate::icons::keyboard_select_word_now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_title_names_the_select_key() {
        let space = || Some("SPACE".to_owned());
        assert_eq!(
            prompt(START_SCREEN_PROMPT, true, ENGLISH, space()).as_deref(),
            Some("PRESS SPACE TO CONTINUE")
        );
        // A pad (no keyboard word) keeps the retail prompt.
        assert_eq!(prompt(START_SCREEN_PROMPT, true, ENGLISH, None), None);
        // Another map's id with the same number is not the title's.
        assert_eq!(prompt(START_SCREEN_PROMPT, false, ENGLISH, space()), None);
        // Another language keeps its own retail text; so does a language
        // not chosen yet.
        assert_eq!(prompt(START_SCREEN_PROMPT, true, 2, space()), None);
        assert_eq!(prompt(START_SCREEN_PROMPT, true, u32::MAX, space()), None);
        // Other strings are left alone.
        assert_eq!(prompt(0x1300_028c, true, ENGLISH, space()), None);
    }
}
