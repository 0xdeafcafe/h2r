//! The game type page (docs/apps/studio/game-setup.md, "Game type page"):
//! one game type, the script open in the rules editor, seen through three
//! lenses. **Script** is the rules script editor, **Variants** the game
//! variants that play it (a retail type's scriptless variants, or the
//! variants whose record names this script), and **Map setup** the open
//! map's Firefight or Siege layout for those two modes. Each lens saves on
//! its own, to its own place: the script to the edit target, a variant to
//! the `game-variants` folder, a layout to the open map's map variant.
//! There is no save of all three.
//!
//! No toolkit here: `ui::game_script::game_type_page` draws it and
//! `game_type.*` (`api::game_setup`) reads, switches and saves it.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use variants::GameType;

use super::game_content::{SavedVariant, saved_variants};
use super::{MapMode, Saved};
use crate::app::rules_edit::{self, Replacement};
use crate::app::{App, Doc};

/// The page's address kind (`game-type:<key>`), for the frame that hosts
/// one tab per game type.
pub const KIND: &str = "game-type";

/// The page's lenses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lens {
    #[default]
    Script,
    Variants,
    MapSetup,
}

impl Lens {
    pub const ALL: [Self; 3] = [Self::Script, Self::Variants, Self::MapSetup];

    /// The lens's word (`game_type.lens {lens}`, the address's lens).
    pub fn word(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Variants => "variants",
            Self::MapSetup => "map-setup",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Script => "Script",
            Self::Variants => "Variants",
            Self::MapSetup => "Map setup",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.word() == word)
    }
}

/// The page's state in the App.
#[derive(Default)]
pub struct GameTypePage {
    pub lens: Lens,
    /// A request for another game type waiting on the open script's Save,
    /// Discard or Cancel ([`App::rules_resolve`]).
    pub held: Option<Held>,
    /// Where the script's Save writes, by the target, file and title it
    /// was worked out for ([`App::rules_save_place`]).
    save_place: Option<(String, Option<RulesPlace>)>,
}

/// Where the script's Save writes ([`App::rules_save_place`]): the edit
/// target and the file in it. `copy` when the script was read from
/// somewhere else (another package, a file outside the packages), so the
/// header shows **Opened from** and **Save copy to** apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesPlace {
    pub package: String,
    /// The file Save writes: the opened one, or `rules/<name>` in the
    /// package.
    pub file: String,
    pub copy: bool,
}

/// A game type request held whole while the script it replaces asks
/// first: what it opens once the replacement goes through (its lens, a
/// variant file), and the page and lens Cancel puts back. Nothing of it
/// shows until then.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub lens: Lens,
    pub variant: Option<PathBuf>,
    /// The page in front when it was asked for (`App::page_key`).
    pub back: String,
    pub back_lens: Lens,
}

/// What the page knows of its game type.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeInfo {
    /// A starter's label or a script item's asset id; `None` for a script
    /// that is neither (a blank one, a file outside the packages).
    pub key: Option<String>,
    pub title: String,
    /// The retail game type it plays, for a retail type's script.
    pub retail: Option<GameType>,
    pub map_mode: Option<MapMode>,
}

/// The open game variant as the Variants lens of another game type's
/// page sees it ([`App::variants_elsewhere`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Elsewhere {
    pub name: String,
    /// The game type it plays, in words.
    pub plays: String,
    /// The starter label that opens that game type's page.
    pub home: Option<String>,
}

/// A starter label's name: `Slayer (built in)` is `Slayer`.
fn starter_name(label: &str) -> &str {
    label.split(" (").next().unwrap_or(label).trim()
}

/// The retail game type the starter labelled `label` plays, by its name.
pub fn retail_of(label: &str) -> Option<GameType> {
    let name = starter_name(label);
    GameType::ALL.into_iter().find(|t| t.label().eq_ignore_ascii_case(name))
}

/// The map mode the starter labelled `label` is authored as.
pub fn map_mode_of(label: &str) -> Option<MapMode> {
    MapMode::of(&starter_name(label).to_ascii_lowercase())
}

/// A script hash's first 8 bytes from its hex.
fn prefix_of_hex(hex: &str) -> Option<[u8; 8]> {
    let mut out = [0u8; 8];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

impl App {
    /// The game type the page is on: the open script's starter label when
    /// it is an unsaved starter, else its package item's asset id.
    pub fn game_type_key(&self) -> Option<String> {
        if !self.rules.opened {
            return None;
        }
        match &self.rules.path {
            None => rules_edit::find_starter(&self.rules.title).map(|(label, _)| label).filter(|label| *label == self.rules.title),
            Some(_) => self.doc_asset(Doc::Rules),
        }
    }

    pub fn game_type_info(&self) -> TypeInfo {
        let key = self.game_type_key();
        let starter = key.as_deref().filter(|k| !k.starts_with("item:"));
        TypeInfo {
            title: self.rules.title.clone(),
            retail: starter.and_then(retail_of),
            map_mode: starter.and_then(map_mode_of),
            key,
        }
    }

    /// The open script's hash prefix, as its analysis (run again when the
    /// text changed) states it; `None` while it does not build.
    pub fn game_type_prefix(&mut self) -> Option<[u8; 8]> {
        let hash = self.rules.refresh().check.as_ref()?.hash.clone()?;
        prefix_of_hex(&hash)
    }

    /// The saved game variants that play this game type: a retail type's
    /// scriptless ones, and those whose record names this script.
    pub fn game_type_variants(&mut self) -> Vec<SavedVariant> {
        let retail = self.game_type_info().retail;
        let prefix = self.game_type_prefix();
        saved_variants(&self.data_root())
            .into_iter()
            .filter(|v| match v.script {
                Some(p) => prefix == Some(p),
                None => retail.is_some_and(|t| t == v.game_type),
            })
            .collect()
    }

    /// Open the game type `key` (a starter's label, or a script item's
    /// asset id with its `file`) on `lens`. A different script replaces
    /// the open one through the editor's one dirty check: with unsaved
    /// edits it waits on Save, Discard or Cancel
    /// ([`App::rules_replace`]) unless `discard`. Answers whether the game
    /// type is open now.
    ///
    /// A request that waits is held whole ([`Held`]): the lens stays, and
    /// the edited script comes forward (reopened when its tab was closed)
    /// to ask. Save or Discard then opens the request
    /// ([`Self::game_type_settle`]); Cancel puts back the page and lens.
    pub fn game_type_open(&mut self, key: &str, file: Option<&Path>, lens: Lens, discard: bool) -> Result<bool, String> {
        if self.game_type_key().as_deref() != Some(key) {
            let next = match (key.starts_with("item:"), file) {
                (true, Some(file)) => Replacement::Path(file.to_path_buf()),
                (true, None) => return Err(format!("{key}: the script item has no file to open")),
                (false, _) => Replacement::Starter(key.to_owned()),
            };
            let back = self.page_key(self.front_page());
            let open = if discard {
                self.rules.replace_with(&next)?;
                true
            } else {
                self.rules_replace(next)?
            };
            if !open {
                let back_lens = self.game_setup.game_type.lens;
                self.game_setup.game_type.held = Some(Held { lens, variant: None, back, back_lens });
                self.open_page("rules")?;
                return Ok(false);
            }
        }
        self.game_setup.game_type.lens = lens;
        self.open_doc(Doc::Rules);
        Ok(true)
    }

    /// The script's answer reached a held request ([`Held`]): a
    /// replacement that went through opens what was asked for (its lens,
    /// its variant file); Cancel, or a replacement that failed, puts back
    /// the page and lens it came from.
    pub(crate) fn game_type_settle(&mut self, opened: bool) -> Result<(), String> {
        let Some(held) = self.game_setup.game_type.held.take() else { return Ok(()) };
        if !opened {
            self.game_setup.game_type.lens = held.back_lens;
            return self.open_page(&held.back);
        }
        self.game_setup.game_type.lens = held.lens;
        self.open_doc(Doc::Rules);
        match held.variant {
            Some(path) => self.variants_apply(super::game_variants::VariantsEdit::File(path)),
            None => Ok(()),
        }
    }

    /// The open game variant plays another game type than the page's:
    /// its name, the game type it plays, and that type's starter label,
    /// which opens its page again (`None` for a script none of the
    /// starters is). The Variants lens then shows no form, Save or Use it
    /// for it, so nothing typed on this page goes into another type's
    /// variant; the variant itself stays open, unsaved edits and all.
    pub fn variants_elsewhere(&mut self) -> Option<Elsewhere> {
        if !self.rules.opened {
            return None;
        }
        let info = self.game_type_info();
        let page_prefix = self.game_type_prefix();
        let script = self.variants_script();
        let e = self.variants_editor();
        let v = e.current()?;
        let ty = v.game_type();
        let prefix = e.script_prefix();
        if info.retail == Some(ty) || (prefix.is_some() && prefix == page_prefix) {
            return None;
        }
        let name = v.name();
        let retail = || rules_edit::starters().into_iter().map(|(label, _)| label).find(|label| retail_of(label) == Some(ty));
        let home = match &script {
            Some((_, Some(starter))) => Some(starter.clone()),
            _ => retail(),
        };
        let plays = home.as_deref().map_or_else(|| ty.label().to_owned(), |h| starter_name(h).to_owned());
        Some(Elsewhere { name, plays, home })
    }

    /// Where the script's Save writes (`App::save_rules_item`): the opened
    /// file when it is in the edit target, else a new `rules/<name>` there
    /// (a copy when it was read from elsewhere). `None` with no target.
    /// Worked out again only when the target, the file or the title
    /// changes: it reads the packages.
    pub fn rules_save_place(&mut self) -> Option<RulesPlace> {
        let target = self.edit_target();
        let key = format!("{target:?}|{:?}|{}", self.rules.path, self.rules.title);
        if let Some((k, place)) = &self.game_setup.game_type.save_place
            && *k == key
        {
            return place.clone();
        }
        let place = target.map(|package| {
            let dir = crate::app::sound_import::package_dir(&self.data_root(), &package).ok();
            match (&self.rules.path, dir) {
                (Some(path), Some(dir)) if path.starts_with(&dir) => {
                    let file = path.strip_prefix(&dir).unwrap_or(path.as_path()).display().to_string();
                    RulesPlace { package, file, copy: false }
                }
                (opened, _) => {
                    let name = rules_edit::script_file_name(&self.rules.title);
                    let name = if name.contains("..") || name.contains(':') {
                        format!("{}.rules", crate::app::edit_target::slug_of(&self.rules.title))
                    } else {
                        name
                    };
                    RulesPlace { package, file: format!("rules/{name}"), copy: opened.is_some() }
                }
            }
        });
        self.game_setup.game_type.save_place = Some((key, place.clone()));
        place
    }

    /// Show `lens` of the page.
    pub fn game_type_lens(&mut self, lens: Lens) {
        self.game_setup.game_type.lens = lens;
        self.open_doc(Doc::Rules);
    }

    /// Why `lens` cannot save now; `None` when it can. Nothing to save is
    /// not a refusal: Save writes what is open.
    pub fn game_type_save_refusal(&mut self, lens: Lens) -> Option<String> {
        match lens {
            Lens::Script => (!self.rules.opened).then(|| "no script is open".to_owned()),
            Lens::Variants => {
                if self.variants_editor().current().is_none() {
                    return Some("no game variant is open".to_owned());
                }
                // Save here writes this game type's variant, never another's.
                self.variants_elsewhere().map(|other| {
                    format!(
                        "the open variant, {}, plays {}: open {} to save it, or start a new {} variant here",
                        other.name, other.plays, other.plays, self.rules.title
                    )
                })
            }
            Lens::MapSetup => match self.game_type_info().map_mode {
                None => Some(format!("{} has no map setup: only Firefight and Siege place their own marks", self.rules.title)),
                Some(_) => self.map_mode_blocker().map(str::to_owned),
            },
        }
    }

    /// The lens has unsaved edits.
    pub fn game_type_dirty(&self, lens: Lens) -> bool {
        match lens {
            Lens::Script => self.rules.dirty(),
            Lens::Variants => self.game_setup.variants.dirty(),
            Lens::MapSetup => match self.game_type_info().map_mode {
                Some(MapMode::Firefight) => self.firefight_dirty(),
                Some(MapMode::Siege) => self.game_setup.siege.dirty(),
                None => false,
            },
        }
    }

    /// Save one lens, to its own place (`SetupAction::SaveLens`,
    /// `game_type.save`). Answers what was written. The other lenses are
    /// not touched.
    pub fn game_type_save(&mut self, lens: Lens) -> Result<String, String> {
        if let Some(why) = self.game_type_save_refusal(lens) {
            return Err(why);
        }
        match lens {
            Lens::Script => {
                let target = self.edit_target().ok_or_else(|| crate::app::edit_target::NO_TARGET.to_owned())?;
                let path = self.save_rules_item(&target).map_err(|e| e.to_string())?;
                Ok(format!("saved {}", path.display()))
            }
            Lens::Variants => {
                let path = self.variants_save()?;
                Ok(format!("saved {}", path.display()))
            }
            Lens::MapSetup => {
                let what = match self.game_type_info().map_mode {
                    Some(MapMode::Firefight) => Saved::Firefight,
                    Some(MapMode::Siege) => Saved::Siege,
                    None => unreachable!("refused above"),
                };
                self.save_setup(what)?;
                Ok("saved the map variant".to_owned())
            }
        }
    }

    /// The page as `game_type.status` states it.
    pub fn game_type_json(&mut self) -> Value {
        let info = self.game_type_info();
        let lenses: Vec<Value> = Lens::ALL
            .into_iter()
            .map(|lens| {
                json!({
                    "lens": lens.word(),
                    "dirty": self.game_type_dirty(lens),
                    "save_refused": self.game_type_save_refusal(lens),
                })
            })
            .collect();
        let variants: Vec<Value> = self
            .game_type_variants()
            .into_iter()
            .map(|v| json!({"name": v.name, "file": v.path.display().to_string(), "type": super::game_variants::type_key(v.game_type)}))
            .collect();
        json!({
            "key": info.key,
            "title": info.title,
            "retail_type": info.retail.map(super::game_variants::type_key),
            "map_mode": info.map_mode.map(MapMode::word),
            "lens": self.game_setup.game_type.lens.word(),
            "lenses": lenses,
            "variants": variants,
            "pending_replace": self.rules.replacing.as_ref().map(Replacement::label),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lenses_read_back_and_starters_name_their_type_and_mode() {
        for lens in Lens::ALL {
            assert_eq!(Lens::of(lens.word()), Some(lens));
        }
        assert_eq!(retail_of("Slayer (built in)"), Some(GameType::Slayer));
        assert_eq!(retail_of("Firefight (built in)"), None);
        assert_eq!(map_mode_of("Firefight (built in)"), Some(MapMode::Firefight));
        assert_eq!(map_mode_of("Siege (built in)"), Some(MapMode::Siege));
        assert_eq!(prefix_of_hex("0102030405060708ff"), Some([1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(prefix_of_hex("01"), None);
    }

    #[test]
    fn a_starter_opens_on_its_lens_and_a_changed_script_waits_for_a_choice() {
        let mut app = App::new();
        assert!(app.game_type_open("Firefight (built in)", None, Lens::MapSetup, false).unwrap());
        assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
        assert_eq!(app.game_setup.game_type.lens, Lens::MapSetup);
        assert_eq!(app.game_type_info().map_mode, Some(MapMode::Firefight));
        // An opened starter is unsaved: another waits on Save, Discard or
        // Cancel, and Cancel keeps the script.
        let other = rules_edit::starters().into_iter().map(|(l, _)| l).find(|l| l != "Firefight (built in)").unwrap();
        assert!(!app.game_type_open(&other, None, Lens::Script, false).unwrap());
        assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
        assert!(app.rules.replacing.is_some());
        app.rules_resolve(rules_edit::Resolve::Cancel).unwrap();
        assert!(app.rules.replacing.is_none());
        assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
        assert!(!app.game_type_open(&other, None, Lens::Script, false).unwrap());
        app.rules_resolve(rules_edit::Resolve::Discard).unwrap();
        assert_eq!(app.game_type_key(), Some(other));
        // A lens with nothing to save says why.
        let why = app.game_type_save_refusal(Lens::Variants).unwrap();
        assert!(why.contains("no game variant"), "{why}");
        assert!(app.game_type_save_refusal(Lens::MapSetup).is_some());
    }
}
