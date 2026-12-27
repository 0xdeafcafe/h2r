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

/// What a language is called in English.
pub fn language_name(language: Language) -> &'static str {
    match language {
        Language::English => "English",
        Language::Japanese => "Japanese",
        Language::German => "German",
        Language::French => "French",
        Language::Spanish => "Spanish",
        Language::Italian => "Italian",
        Language::Korean => "Korean",
        Language::Chinese => "Chinese",
        Language::Portuguese => "Portuguese",
    }
}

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
    /// What `saved` was read of: the package, its writes and the maps.
    #[cfg(feature = "native")]
    of: Option<(String, u64, Vec<String>)>,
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

#[cfg(feature = "native")]
impl App {
    /// Reads what the package has, and what is typed over it.
    fn menus_read_words(&mut self) {
        let package = self.patch_package(None);
        let mut maps = vec![crate::app::screen_kit::ui_kit::preview::MENU_MAP.to_owned(), self.ui_screens.ingame_map().to_owned()];
        maps.extend(self.hud.opened.clone());
        maps.sort();
        maps.dedup();
        let of = (package, self.string_drafts.revision(), maps);
        if self.menus.typed.of.as_ref() != Some(&of) {
            let mut saved = Typed::new();
            for map in &of.2 {
                for o in crate::api::strings::saved(&self.data_root(), &of.0, map) {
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
        self.menus.typed.now = now;
    }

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

    fn menus_draft(&self, text: &Text, language: Language) -> crate::app::string_drafts::DraftKey {
        crate::app::string_drafts::DraftKey {
            map: text.map.clone(),
            language: language.code().to_owned(),
            id: ::workspace::strings::id_text(tags::StringId(text.id)),
            package: self.patch_package(None),
        }
    }

    /// Another number once words are saved or put back.
    pub fn menus_words_rev(&self) -> u64 {
        self.string_drafts.revision()
    }

    /// How many words are typed and not saved.
    pub fn menus_unsaved_words(&self) -> usize {
        self.string_drafts.len()
    }

    /// Writes every word that was typed to the package it is for.
    pub(crate) fn menus_save_words(&mut self) {
        self.string_drafts.seal();
        self.dispatch(crate::app::Action::SaveAllStrings);
    }
}

/// The browser has no Strings screen, which writes them (`web/gated.rs`).
#[cfg(not(feature = "native"))]
impl App {
    fn menus_read_words(&mut self) {}

    pub fn menus_words_rev(&self) -> u64 {
        0
    }
}
