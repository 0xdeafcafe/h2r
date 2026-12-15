//! The strings step of `h2 import halo3`: every string list (`unic`) of the
//! map as a Halo 2 `unic` in the store, `halo3\<path>`, carrying its English
//! rows as its payload (docs/games/h3/import.md, "Strings").
//!
//! A row is the string id's name and its text (`h3_map::locale`), in the
//! form a level build reads a vehicle's prompt from
//! (`tag_writers::locales::rows_payload`, `sandbox_source::prompt_text`): a
//! Halo 3 vehicle's seat prompt `mongoose_enter_driver` finds "Hold
//! U+E448 to drive Mongoose" in `halo3\ui\hud\hud_messages`. Halo 3's
//! button codes become Halo 2's ([`halo2_text`]); a code with no Halo 2
//! equivalent is dropped from the text and counted in the report, and so is
//! each prompt a vehicle of the map names that no stored list has text for.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek};

use h1_store::key::Game;
use h1_store::{Built, Refs, Source, Store};
use h3_map::FourCc;
use h3_map::locale::Locale;
use h3_map::resource::MapSet;
use map::FourCC;
use tags::repo::TagKey;

use crate::h3_store_import::{CONVERTER, Counts, MapReport};
use crate::h3_store_level::note_variant;

/// The language the stored rows are in: English, [`h3_map::locale::LANGUAGES`]'s first.
const ENGLISH: usize = 0;

/// Halo 3's button codes in its text and Halo 2's for the same action.
/// Halo 3's are named by its controls screen (salvation's English rows, the
/// code then the action: U+E443 Jump, U+E447 Melee Attack, ...); the
/// interaction prompts ("Hold U+E445 to drive", "to open door", "to arm
/// bomb") use U+E445. Halo 2's are its localized text input actions
/// (`h1_contract::hud::glyph`). docs/games/h3/notes/2026-12-14-locale-layout.md.
pub const BUTTONS: [(char, char); 9] = [
    ('\u{e445}', '\u{e448}'), // interact (enter, flip, board, use) -> action
    ('\u{e45d}', '\u{e448}'), // action / reload right weapon -> action / reload
    ('\u{e443}', '\u{e446}'), // jump
    ('\u{e447}', '\u{e44a}'), // melee
    ('\u{e446}', '\u{e449}'), // swap weapons -> switch weapon
    ('\u{e44a}', '\u{e44d}'), // use right weapon -> fire
    ('\u{e44e}', '\u{e451}'), // zoom
    ('\u{e453}', '\u{e456}'), // move stick
    ('\u{e454}', '\u{e457}'), // look stick
];

/// The literal pad buttons both games draw at the same code points: A, B,
/// X, Y and the rest (U+E100 A and U+E101 B in Halo 3's menu legends
/// "Select / Back", U+E102 X for its Use Equipment; Halo 2's in
/// docs/platform/input/button-icons.md).
const LITERAL: std::ops::RangeInclusive<char> = '\u{e100}'..='\u{e111}';

/// Halo 3's action substitutions: the range [`BUTTONS`] maps from.
const ACTIONS: std::ops::RangeInclusive<char> = '\u{e400}'..='\u{e4ff}';

/// `text` with Halo 3's button codes as Halo 2's: a mapped action becomes
/// Halo 2's, a literal button stays, and an action code Halo 2 has no
/// equivalent for is dropped and counted in `unmapped`. Other text stays.
pub fn halo2_text(text: &str, unmapped: &mut BTreeMap<char, usize>) -> String {
    text.chars()
        .filter_map(|c| {
            if LITERAL.contains(&c) || !ACTIONS.contains(&c) {
                return Some(c);
            }
            match BUTTONS.iter().find(|(h3, _)| *h3 == c) {
                Some((_, h2)) => Some(*h2),
                None => {
                    *unmapped.entry(c).or_default() += 1;
                    None
                }
            }
        })
        .collect()
}

/// What the strings step did.
#[derive(Clone, Debug, Default)]
pub struct StringStep {
    /// The `unic` tags put.
    pub lists: Counts,
    /// The rows they carry.
    pub rows: usize,
    /// Each vehicle prompt of the map with no text in a stored list:
    /// `<vehicle>: <prompt name>`.
    pub missing: Vec<String>,
    /// Each Halo 3 button code with no Halo 2 equivalent, and how often it
    /// was dropped.
    pub unmapped: BTreeMap<char, usize>,
}

impl StringStep {
    /// Its part of the import's report.
    pub fn line(&self) -> String {
        let n = self.lists.new + self.lists.reused + self.lists.variant;
        let unmapped: Vec<String> = self.unmapped.iter().map(|(c, k)| format!("U+{:04X} x{k}", *c as u32)).collect();
        let mut line = format!("string lists {n} ({} English rows)", self.rows);
        if !self.missing.is_empty() {
            line.push_str(&format!("; prompts with no text: {}", self.missing.join(", ")));
        }
        if !unmapped.is_empty() {
            line.push_str(&format!("; button codes dropped: {}", unmapped.join(", ")));
        }
        line
    }
}

/// The stored `unic` `key` over `rows`: the Halo 2 tag with its English
/// range `[0, n)` and the rows as its payload, as a Halo 1 list is stored
/// (`h1_assets::text::store`); a level build mints them into its table.
pub fn list_tag(key: TagKey, rows: &[(String, String)]) -> Result<Built, String> {
    if rows.iter().any(|(_, t)| t.chars().any(|c| c as u32 > 0xffff)) {
        return Err("text has a character outside the Basic Multilingual Plane".into());
    }
    let c = tag_writers::locales::unic_range(0, rows.len()).map_err(|e| e.to_string())?;
    let payload = tag_writers::locales::rows_payload(rows);
    Built::new_in(Game::Halo3, key, &c.root, &c.raw, Some(h3_convert::objects::SELF_ID), &Refs::new(), Some(&payload)).map_err(|e| e.to_string())
}

/// The prompt names a vehicle names: its flip message and each seat's
/// entry prompt (`vehi +0x408`, `seats[].enter_seat_string`).
fn prompt_names<R: Read + Seek>(set: &mut MapSet<R>, id: h3_map::TagId) -> h3_map::Result<Vec<String>> {
    let tag = set.main.read_typed(id)?;
    let mut ids = vec![tag.root.int("flip_message").unwrap_or(0) as u32];
    for seat in tag.root.block("seats").unwrap_or_default() {
        ids.push(seat.int("enter_seat_string").unwrap_or(0) as u32);
    }
    Ok(ids.into_iter().filter(|&i| i != 0).filter_map(|i| set.main.string_id(i).map(str::to_owned)).collect())
}

/// Puts the map's string lists, as the import's step: failures are named
/// errors of the report, never a stop.
pub fn strings<R: Read + Seek>(store: &mut Store, source: &Source, set: &mut MapSet<R>, report: &mut MapReport, variants: &mut BTreeMap<TagKey, String>) {
    let prefix = Game::Halo3.prefix();
    let mut step = StringStep::default();
    let locale = match Locale::read(&mut set.main) {
        Ok(l) => l,
        Err(e) => {
            report.errors.push((TagKey::new(FourCC(*b"matg"), format!("{prefix}globals\\globals")), format!("the language tables: {e}")));
            report.strings = step;
            return;
        }
    };
    let mut texts: HashMap<String, String> = HashMap::new();
    for id in set.main.tags_of_group(FourCc::new("unic").expect("four bytes")) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let key = h3_convert::structure::key(prefix, FourCC(*b"unic"), &name);
        let built = (|| -> Result<(Built, usize), String> {
            let rows: Vec<(String, String)> = locale
                .list(&mut set.main, id, ENGLISH)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|(n, t)| (n, halo2_text(&t, &mut step.unmapped)))
                .collect();
            for (n, t) in &rows {
                texts.entry(n.clone()).or_insert_with(|| t.clone());
            }
            Ok((list_tag(key.clone(), &rows)?, rows.len()))
        })();
        match built.and_then(|(b, n)| Ok((store.put_built(source, CONVERTER, &b).map_err(|e| e.to_string())?, b, n))) {
            Ok((o, b, n)) => {
                note_variant(variants, &b.tag.key, &o);
                step.lists.add(&o);
                step.rows += n;
            }
            Err(e) => report.errors.push((key, e)),
        }
    }
    let mut missing = BTreeSet::new();
    for id in set.main.tags_of_group(FourCc::new("vehi").expect("four bytes")) {
        let vehicle = set.main.tag_name(id).unwrap_or("?").to_owned();
        match prompt_names(set, id) {
            Ok(names) => {
                missing.extend(names.into_iter().filter(|n| texts.get(n).is_none_or(String::is_empty)).map(|n| format!("{vehicle}: {n}")))
            }
            Err(e) => {
                missing.insert(format!("{vehicle}: its prompts did not read: {e}"));
            }
        }
    }
    step.missing = missing.into_iter().collect();
    report.strings = step;
}

#[cfg(test)]
#[path = "h3_store_strings_tests.rs"]
mod tests;
