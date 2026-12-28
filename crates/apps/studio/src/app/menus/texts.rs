//! The words the menus and the HUDs draw: which string of its map a text is,
//! what it says in each language, where else it is drawn, and what is typed
//! over it. What is typed is a draft of the string (`app::string_drafts`), as
//! on the Strings table, and shows in every picture as it is typed.

use std::collections::BTreeMap;

use tags::localization::Language;
use tags::say::Say;

use crate::app::App;
use crate::app::pieces::Front;
use crate::app::ui_screens::{Typed, over_words};

pub use crate::app::localized_strings::language_name;

/// What the words of `say` are called in a list of languages.
pub fn say_name(say: Say) -> &'static str {
    match say {
        Say::Longest => "Longest",
        Say::Stretched => "Stretched",
        Say::Ids => "String IDs",
        say => language_name(say.language().unwrap_or(Language::English)),
    }
}

/// A text of a screen or a HUD that is a string of its map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The piece that draws it.
    pub piece: String,
    pub map: String,
    pub id: u32,
    pub name: String,
    /// What it says, in the order of `Language::ALL`: what is typed over what
    /// is saved over the map's own.
    pub words: [Option<String>; 9],
    /// The same without what is not saved.
    pub saved: [Option<String>; 9],
}

/// The words that are over those of the tables, as they were last read.
#[derive(Debug, Default)]
pub struct Kept {
    /// Save writes just the listed language while the dock has the keyboard.
    pub dock_focus: bool,
    pub(crate) dock: Dock,
    index: Option<UseIndex>,
    /// What `saved` was read of: the package, its writes and the maps.
    of: Option<(String, u64, (u64, u64), Vec<String>)>,
    /// Those a package has.
    saved: Typed,
    /// Those with the drafts over them.
    now: Typed,
}

impl App {
    /// The strings `front` draws, piece by piece. It has to be the one that is
    /// shown.
    pub fn menus_texts(&mut self, front: &Front) -> Vec<Text> {
        let told: Vec<(String, u32, Option<String>, [Option<String>; 9])> = match front {
            Front::Menu(_) => self.ui_screens.told().into_iter().map(|t| (t.piece, t.id, t.name, t.words)).collect(),
            Front::Hud(_) => self.hud_told(),
            _ => Vec::new(),
        };
        let map = match front {
            Front::Menu(tag) => self.ui_screens.map_of(tag),
            _ => self.hud.opened.clone().unwrap_or_default(),
        };
        let kept = &self.menus.typed;
        let over = |all: &Typed, id: u32, words: &[Option<String>; 9]| over_words(words, all.get(&(map.clone(), id)));
        told.into_iter()
            .map(|(piece, id, name, words)| Text {
                saved: over(&kept.saved, id, &words),
                words: over(&kept.now, id, &words),
                piece,
                map: map.clone(),
                id,
                name: name.unwrap_or_else(|| format!("{id:#010x}")),
            })
            .collect()
    }

    /// The string piece `piece` of `front` draws.
    pub fn menus_text(&mut self, front: &Front, piece: &str) -> Option<Text> {
        self.menus_texts(front).into_iter().find(|t| t.piece == piece)
    }

    /// Every screen or HUD of its map that draws `text`, and the piece.
    pub fn menus_text_uses(&mut self, front: &Front, text: &Text) -> Vec<(Front, String)> {
        match front {
            Front::Menu(_) => self.ui_screens.told_by(text.id).into_iter().map(|(tag, piece)| (Front::Menu(tag), piece)).collect(),
            Front::Hud(_) => self.hud_told_by(text.id).into_iter().map(|(name, piece)| (Front::Hud(name), piece)).collect(),
            _ => Vec::new(),
        }
    }

    /// The words over those of the map the HUD pictures are of.
    pub(super) fn menus_hud_words(&self) -> BTreeMap<u32, [Option<String>; 9]> {
        let map = self.menus_hud_map().unwrap_or_default();
        self.menus.typed.now.iter().filter(|((of, _), _)| *of == map).map(|((_, id), words)| (*id, words.clone())).collect()
    }

    /// The pictures are drawn with the words there are now, once a frame.
    pub(crate) fn menus_follow_words(&mut self) {
        self.menus_read_words();
        let now = self.menus.typed.now.clone();
        let map = self.hud.opened.clone().unwrap_or_default();
        let hud = now.iter().filter(|((of, _), _)| *of == map).map(|((_, id), words)| (*id, words.clone())).collect();
        if self.hud.set_typed(hud) {
            self.hud.redraw();
            self.menus.huds.forget();
        }
        self.ui_screens.set_typed(now);
        self.menus_said();
    }
}

impl App {
    /// Reads what the package has, and what is typed over it.
    fn menus_read_words(&mut self) {
        let package = self.patch_package(None);
        let mut maps = vec![crate::app::screen_kit::ui_kit::preview::MENU_MAP.to_owned(), self.ui_screens.ingame_map().to_owned()];
        maps.extend(self.hud.opened.clone());
        maps.extend(self.loaded_map().map(str::to_owned));
        maps.sort();
        maps.dedup();
        let of = (package, self.string_drafts.revision(), self.strings_source_revision(), maps);
        if self.menus.typed.of.as_ref() != Some(&of) {
            let mut saved = Typed::new();
            for map in &of.3 {
                for o in crate::app::localized_strings::saved(&self.data_root(), &of.0, map) {
                    saved.entry((map.clone(), o.id.0)).or_default()[o.language as usize] = Some(o.text);
                }
            }
            (self.menus.typed.saved, self.menus.typed.of) = (saved, Some(of.clone()));
        }
        let mut now = self.menus.typed.saved.clone();
        let filter = crate::app::string_drafts::DraftFilter { package: Some(of.0), ..Default::default() };
        for (key, words) in self.string_drafts.matching(&filter) {
            if let (Ok(id), Ok(language)) = (::workspace::strings::parse_id(&key.id), key.language.parse::<Language>()) {
                now.entry((key.map, id.0)).or_default()[language as usize] = Some(words);
            }
        }
        if self.menus.typed.now != now {
            self.menus.typed.now = now;
            self.menus_seen_forget();
        }
    }

    /// Another number once words are typed, saved or put back.
    pub fn menus_words_rev(&self) -> u64 {
        self.string_drafts.edit_revision()
    }
}

impl App {
    /// Makes `text` say `words` in `language`. What is typed until the
    /// keyboard leaves it is one step.
    pub(crate) fn menus_type(&mut self, text: &Text, language: Language, words: &str) {
        let shown = text.saved[language as usize].clone().unwrap_or_default();
        let key = self.menus_draft(text, language);
        let said = (words != shown).then(|| words.to_owned());
        self.string_drafts.typed(&key, said, &shown, &text.name);
        self.menus.words_last = true;
    }

    /// `text` says what it did before it was typed over.
    pub(crate) fn menus_type_back(&mut self, text: &Text, language: Language) {
        let key = self.menus_draft(text, language);
        self.string_drafts.put_back(&key, text.saved[language as usize].as_deref(), &text.name);
        self.menus.words_last = true;
    }

    fn menus_draft(&mut self, text: &Text, language: Language) -> crate::app::string_drafts::DraftKey {
        let key = crate::app::string_drafts::DraftKey {
            map: text.map.clone(),
            language: language.code().to_owned(),
            id: ::workspace::strings::id_text(tags::StringId(text.id)),
            package: self.patch_package(None),
        };
        self.string_drafts.listed = Some(crate::app::string_drafts::DraftGroup {
            map: key.map.clone(), language: key.language.clone(), package: key.package.clone(),
        });
        key
    }

    /// How many strings are typed and not saved.
    pub fn menus_unsaved_words(&self) -> usize {
        self.string_drafts.len()
    }

    /// Writes every word that was typed to the package it is for.
    #[cfg(feature = "native")]
    pub(crate) fn menus_save_words(&mut self) {
        self.string_drafts.seal();
        self.dispatch(crate::app::Action::SaveAllStrings);
    }
}

/// Where one use can be previewed. Item prompts are drawn by the game,
/// outside the HUD's widget list, so have a sample state but no piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Use {
    pub front: Front,
    pub piece: Option<String>,
    pub state: &'static str,
}

#[derive(Debug, Default)]
pub(crate) struct Dock {
    pub map: String,
    pub id: Option<String>,
    pub name: Option<String>,
    pub query: String,
    pub language: String,
    pub uses: Vec<Use>,
    pub showing: Option<usize>,
    pub rev: u64,
    /// A menus.set request, consumed by the next drawing of the dock.
    pub reveal: bool,
}

#[derive(Debug)]
struct UseIndex {
    map: String,
    rev: u64,
    source: (u64, u64),
    hud: BTreeMap<u32, Vec<Use>>,
    /// The map of a screen is independent of the screen picked in Studio.
    menu: Option<String>,
    reading: bool,
}

/// item.txt, item.pickup_message through item.switch_to_from_ai_message.
/// Each field is a string ID, including on weapons that share a HUD.
const PROMPTS: [&str; 10] = [
    "Pickup prompt", "Swap prompt", "Pickup or dual wield", "Swap or dual wield",
    "Dual wield", "Picked up", "One item", "Several items", "Switch weapon", "Switch with ally",
];

fn prompt_ids(bytes: &[u8]) -> impl Iterator<Item = (u32, &'static str)> + '_ {
    bytes.chunks_exact(4).zip(PROMPTS).filter_map(|(word, state)| {
        let id = u32::from_le_bytes(word.try_into().ok()?);
        (id != 0 && id != u32::MAX).then_some((id, state))
    })
}

/// Follow the actual biped HUD interface references. A weapon's reticle
/// belongs to the weapon, not to the player receiving its pickup prompt.
fn player_huds(doc: &crate::app::TagDoc) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for unit in doc.tags().iter().filter(|t| t.group.0 == *b"bipd" && t.size >= hud_edit::model::UNIT_HUD_INTERFACES as u32 + 8) {
        let Some(at) = unit.address.checked_add(hud_edit::model::UNIT_HUD_INTERFACES as u32) else { continue };
        let Some(block) = doc.read(unit.id, at, 8) else { continue };
        let count = tags::bytes::u32_at(&block, 0);
        let first = tags::bytes::u32_at(&block, 4);
        if count == 0 || count >= 64 {
            continue;
        }
        let Some(rows) = doc.read(unit.id, first, 8 * count) else { continue };
        for row in rows.chunks_exact(8) {
            let id = map::TagId(tags::bytes::u32_at(row, 4));
            if let Some(hud) = doc.tag(id).filter(|tag| tag.group.0 == *b"nhdt") {
                names.insert(hud.name.clone());
            }
        }
    }
    names
}

impl App {
    fn index_string_uses(&mut self, map: &str) -> UseIndex {
        let mut hud = BTreeMap::<u32, Vec<Use>>::new();
        let mut players = player_huds(&self.tags);
        for tag in self.tags.tags().iter().filter(|t| t.group.0 == *b"nhdt") {
            let Some((widgets, _)) = self.hud_widgets_of(&tag.name) else {
                players.remove(&tag.name);
                continue;
            };
            if widgets.is_empty() {
                players.remove(&tag.name);
            }
            for widget in widgets.iter().filter(|w| w.key.kind == hud_edit::WidgetKind::Text && w.string() != 0) {
                hud.entry(widget.string()).or_default().push(Use {
                    front: Front::Hud(tag.name.clone()),
                    piece: Some(crate::app::pieces::id_of(widget.key)),
                    state: "HUD text",
                });
            }
        }
        let items = self.tags.tags().iter().filter(|t| matches!(&t.group.0, b"weap" | b"eqip") && t.size >= 0xf4);
        for tag in items {
            let Some(at) = tag.address.checked_add(0xcc) else { continue };
            let Some(bytes) = self.tags.read(tag.id, at, 4 * PROMPTS.len() as u32) else { continue };
            for (id, state) in prompt_ids(&bytes) {
                let uses = hud.entry(id).or_default();
                for name in &players {
                    let usage = Use { front: Front::Hud(name.clone()), piece: None, state };
                    if !uses.contains(&usage) {
                        uses.push(usage);
                    }
                }
            }
        }
        self.sync_ui_disc();
        let menu = self.ui_screens.retail().into_iter().find(|tag| self.ui_screens.map_of(tag) == map);
        let reading = self.ui_screens.reading();
        UseIndex { map: map.to_owned(), rev: self.tags.rev(), source: self.strings_source_revision(), hud, menu, reading }
    }

    /// A browser can finish reading the disc after it has shown the HUDs.
    pub(crate) fn menus_string_index_changed(&self) -> bool {
        self.menus.typed.index.as_ref().is_some_and(|index| {
            index.source != self.strings_source_revision() || index.reading && !self.ui_screens.reading()
        })
    }

    /// Build the HUD side once per document edit. The menu disc already
    /// keeps its own reverse index, so look up only the requested ID there.
    pub(crate) fn menus_string_uses(&mut self, map: &str, id: &str) -> Vec<Use> {
        let Ok(id) = ::workspace::strings::parse_id(id) else { return Vec::new() };
        if self.loaded_map() != Some(map) {
            return Vec::new();
        }
        self.sync_tags();
        let rev = self.tags.rev();
        if self.menus_string_index_changed() || self.menus.typed.index.as_ref().is_none_or(|i| i.map != map || i.rev != rev) {
            self.menus.typed.index = Some(self.index_string_uses(map));
        }
        let Some(index) = &self.menus.typed.index else { return Vec::new() };
        let mut uses = index.hud.get(&id.0).cloned().unwrap_or_default();
        if let Some(tag) = index.menu.as_deref()
            && let Some(disc) = self.ui_screens.disc_of(tag)
        {
            for (tag, piece) in disc.string_screens(id.0) {
                if self.ui_screens.map_of(&tag) == map {
                    let usage = Use { front: Front::Menu(tag), piece: Some(piece), state: "Menu text" };
                    if !uses.contains(&usage) {
                        uses.push(usage);
                    }
                }
            }
        }
        uses
    }

    pub(crate) fn menus_preview_string(&mut self, n: usize) -> Result<(), String> {
        let dock = &self.menus.typed.dock;
        let usage = dock.uses.get(n).cloned().ok_or("Choose a use listed for this string")?;
        if self.loaded_map() != Some(dock.map.as_str()) {
            return Err("The string belongs to another level".into());
        }
        let language = dock.language.parse::<Language>().map_err(|why| why.to_string())?;
        self.menus_go(super::View::Screens)?;
        self.menus.play.rest();
        self.menus_pick(usage.front.clone());
        self.run_menus(super::MenusAction::Say(tags::say::Say::In(language)));
        if let Some(piece) = usage.piece {
            self.dispatch(Self::piece_pick(&usage.front, Some(&piece)));
        }
        self.menus.typed.dock.showing = Some(n);
        self.menus.strings = Some(true);
        Ok(())
    }
}

#[cfg(test)]
mod string_tests {
    use super::*;

    #[test]
    fn prompt_ids_preserve_the_item_slot_and_skip_empty_fields() {
        let bytes: Vec<u8> = [0x12000001, 0, u32::MAX, 0x12000002].into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(prompt_ids(&bytes).collect::<Vec<_>>(), [(0x12000001, "Pickup prompt"), (0x12000002, "Swap or dual wield")]);
        assert_eq!(prompt_ids(&bytes[..15]).count(), 1);
    }
}
