//! The title screen's prompt names the keyboard's key
//! (`docs/platform/input/button-icons.md`, "The title prompt").
//!
//! The title screen (`ui\screens\game_shell\start_screen\start_screen` in
//! `mainmenu.map`) shows string `start_screen_0`, "PRESS START TO
//! CONTINUE". The screen also takes A, so on the keyboard the prompt names
//! the key bound to A: "PRESS SPACE TO CONTINUE" on the default bindings.
//! It is answered through the localized-string lookup's providers
//! (`community_variants`' hook on `0x1a0180`, which boot and the browser
//! both install) by the string's id, only:
//!
//! - when the retail text the lookup would copy, read from the same `unic`
//!   and the same resident language table, is the English prompt (string
//!   ids are numbered per map, and another language keeps its own prompt),
//! - while the keyboard's icon set is showing
//!   ([`crate::icons::keyboard_select_word_now`]): a pad keeps "START".

use guest_layout::locale::{EMPTY_STRING, LocaleTable, StringId};
use guest_layout::memory::GuestMemory;

/// `start_screen_0` in `mainmenu.map`: "PRESS START TO CONTINUE" (row 1331
/// of the English table, the first of the start screen's `unic`'s two;
/// read from the disc with `h2 strings mainmenu --tag
/// ui\screens\game_shell\start_screen\start_screen`).
pub const START_SCREEN_PROMPT: u32 = 0x0e00_1811;

/// The English table's text for [`START_SCREEN_PROMPT`].
const RETAIL_ENGLISH: &str = "PRESS START TO CONTINUE";

/// The tag instances (`0x1a01a1`: `[0x4e3b44] + (datum & 0xffff) * 16`,
/// its `+8` the tag's data).
const TAG_INSTANCES: u32 = 0x004e_3b44;
/// The globals tag (`matg`); the nine locale tables are at `+0x188`.
const GLOBALS_TAG: u32 = 0x004e_034c;
/// The game's language. The map load (`0x18ec60`) fills it before it loads
/// that one language's table (`0x1a01e0`); -1 before.
const LANGUAGE: u32 = 0x0047_ff38;
/// Language slots in `matg` and in a `unic`'s ranges.
const LANGUAGES: u32 = 9;
/// A `unic`'s per-language `(start, count)` pairs of `i16`s.
const UNIC_RANGES: u32 = 0x10;
/// The most bytes read of one string (the lookup copies at most 0xff units).
const MAX_BYTES: u32 = 0x400;

/// The prompt for the retail text `retail` with `select` the keyboard's
/// select key's word: the English prompt only.
pub fn prompt(retail: &str, select: Option<String>) -> Option<String> {
    if retail != RETAIL_ENGLISH {
        return None;
    }
    Some(format!("PRESS {} TO CONTINUE", select?))
}

/// The lookup's answer for string `id` of the `unic` `datum` (the lookup's
/// `edi` and `eax`; see the module docs), or `None` to leave it to the
/// others.
pub fn text(id: u32, datum: u32, m: &dyn GuestMemory) -> Option<String> {
    if id != START_SCREEN_PROMPT {
        return None;
    }
    let retail = retail_text(m, datum, id)?;
    prompt(&retail, crate::icons::keyboard_select_word_now())
}

/// The language whose table the lookup reads: the cached one, or before
/// it is cached the one resident table (the map load loads only that
/// language's). `None` when neither says.
fn language(m: &dyn GuestMemory, matg: u32) -> Option<u32> {
    let cached = m.u32(LANGUAGE).ok()?;
    if cached < LANGUAGES {
        return Some(cached);
    }
    let mut resident = (0..LANGUAGES)
        .filter(|&l| LocaleTable::in_globals(matg, l).is_loaded(m).unwrap_or(false));
    match (resident.next(), resident.next()) {
        (Some(only), None) => Some(only),
        _ => None,
    }
}

/// The text `0x1a0180` would copy for `id` of the `unic` `datum`, as a
/// string; `None` when it would copy nothing or the id is not in the
/// language's range.
fn retail_text(m: &dyn GuestMemory, datum: u32, id: u32) -> Option<String> {
    if datum == u32::MAX {
        return None;
    }
    let matg = m.u32(GLOBALS_TAG).ok().filter(|&g| g != 0)?;
    let language = language(m, matg)?;
    let table = LocaleTable::in_globals(matg, language);
    if !table.is_loaded(m).ok()? {
        return None;
    }
    let instances = m.u32(TAG_INSTANCES).ok()?;
    let unic = m.u32(instances.wrapping_add((datum & 0xffff) * 16).wrapping_add(8)).ok()?;
    let range = unic.wrapping_add(UNIC_RANGES).wrapping_add(language * 4);
    let start = i32::from(m.u16(range).ok()? as i16);
    let count = i32::from(m.u16(range.wrapping_add(2)).ok()? as i16);
    let at = table.find(m, start, count, StringId(id)).ok()?;
    if at == EMPTY_STRING {
        return None;
    }
    let mut bytes = Vec::new();
    for n in 0..MAX_BYTES {
        match m.u8(at.wrapping_add(n)).ok()? {
            0 => break,
            b => bytes.push(b),
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use guest_layout::locale::{entry_layout, layout};
    use guest_layout::memory::FlatMemory;

    use super::*;

    const BASE: u32 = 0x0040_0000;
    const MATG: u32 = 0x0060_0000;
    const INSTANCES: u32 = 0x0061_0000;
    const UNIC: u32 = 0x0062_0000;
    const INDEX: u32 = 0x0063_0000;
    const BLOB: u32 = 0x0064_0000;
    /// The `unic`'s datum: tag index 3.
    const DATUM: u32 = 0xe1a0_0003;

    /// A main menu whose one resident table is `language`'s, holding the
    /// prompt as `text`; the cached language is `cached`.
    fn memory(language: u32, text: &str, cached: u32) -> FlatMemory {
        let mut m = FlatMemory::new(BASE, 0x0030_0000);
        m.set_u32(GLOBALS_TAG, MATG).unwrap();
        m.set_u32(TAG_INSTANCES, INSTANCES).unwrap();
        m.set_u32(LANGUAGE, cached).unwrap();
        m.set_u32(INSTANCES + 3 * 16 + 8, UNIC).unwrap();
        // The unic's range for the language: entries 5..7.
        m.set_u16(UNIC + UNIC_RANGES + language * 4, 5).unwrap();
        m.set_u16(UNIC + UNIC_RANGES + language * 4 + 2, 2).unwrap();
        let table = LocaleTable::in_globals(MATG, language).addr;
        m.set_u32(table + layout::INDEX, INDEX).unwrap();
        m.set_u32(table + layout::BLOB, BLOB).unwrap();
        m.set_u32(table + layout::COUNT, 8).unwrap();
        m.write(table + layout::LOADED, &[1]).unwrap();
        let entry = INDEX + 6 * entry_layout::STRIDE;
        m.set_u32(entry + entry_layout::STRING_ID, START_SCREEN_PROMPT).unwrap();
        m.set_u32(entry + entry_layout::OFFSET, 0x10).unwrap();
        m.write(BLOB + 0x10, text.as_bytes()).unwrap();
        m
    }

    fn space() -> Option<String> {
        Some("SPACE".to_owned())
    }

    #[test]
    fn the_keyboard_title_names_the_select_key() {
        assert_eq!(prompt(RETAIL_ENGLISH, space()).as_deref(), Some("PRESS SPACE TO CONTINUE"));
        // A pad (no keyboard word) keeps the retail prompt.
        assert_eq!(prompt(RETAIL_ENGLISH, None), None);
        // Another language's text, or another string, is left alone.
        assert_eq!(prompt("APPUYEZ SUR START POUR CONTINUER", space()), None);
        assert_eq!(prompt("", space()), None);
    }

    #[test]
    fn the_retail_text_is_read_from_the_lookups_own_table() {
        let m = memory(0, RETAIL_ENGLISH, 0);
        assert_eq!(retail_text(&m, DATUM, START_SCREEN_PROMPT).as_deref(), Some(RETAIL_ENGLISH));
        // Another id is not in the range: nothing.
        assert_eq!(retail_text(&m, DATUM, 0x0e00_1812), None);
        // No unic: nothing, as the lookup copies nothing.
        assert_eq!(retail_text(&m, u32::MAX, START_SCREEN_PROMPT), None);
    }

    #[test]
    fn before_the_language_is_cached_the_resident_table_says_it() {
        // The title's first lookup: 0x47ff38 still -1, English resident.
        let m = memory(0, RETAIL_ENGLISH, u32::MAX);
        assert_eq!(retail_text(&m, DATUM, START_SCREEN_PROMPT).as_deref(), Some(RETAIL_ENGLISH));
        // A French disc before its language is cached keeps French.
        let french = "APPUYEZ SUR START POUR CONTINUER";
        let m = memory(2, french, u32::MAX);
        let retail = retail_text(&m, DATUM, START_SCREEN_PROMPT);
        assert_eq!(retail.as_deref(), Some(french));
        assert_eq!(prompt(&retail.unwrap(), space()), None);
    }

    #[test]
    fn with_no_table_resident_nothing_is_answered() {
        let mut m = memory(0, RETAIL_ENGLISH, u32::MAX);
        m.write(LocaleTable::in_globals(MATG, 0).addr + layout::LOADED, &[0]).unwrap();
        assert_eq!(retail_text(&m, DATUM, START_SCREEN_PROMPT), None);
        // The cached language's table not resident: nothing either.
        m.set_u32(LANGUAGE, 0).unwrap();
        assert_eq!(retail_text(&m, DATUM, START_SCREEN_PROMPT), None);
    }

    #[test]
    fn other_strings_are_left_alone() {
        let m = memory(0, RETAIL_ENGLISH, 0);
        assert_eq!(text(0x1300_028c, DATUM, &m), None);
    }
}
