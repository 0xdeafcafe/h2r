//! The game type page (docs/apps/studio/game-setup.md, "Game type page"):
//! one game type, its `.rules` file open in the rules editor, seen through
//! three lenses. **Rules** is the rules script editor, **Presets** the
//! file's `preset` blocks as forms ([`super::presets`]), and **Map setup**
//! the open map's Firefight or Siege layout for those two modes. The file
//! is one thing: its one Save writes the rules and the presets together, to
//! the edit target. Map setup saves on its own, to the open map's map
//! variant.
//!
//! The browser's page has the script and where it is saved: the presets are
//! text there, and nothing sets a map up (`app/browser/game_type.rs`).
//!
//! No toolkit here: `ui::screens::game_type` draws it and
//! `game_type.*` (`api::game_setup`) reads, switches and saves it.

#[cfg(feature = "native")]
use std::path::Path;

#[cfg(feature = "native")]
use serde_json::{Value, json};
use variants::GameType;

use super::MapMode;
#[cfg(feature = "native")]
use super::Saved;
#[cfg(feature = "native")]
use crate::app::rules_edit::Replacement;
use crate::app::rules_edit;
use crate::app::{App, Doc};

/// The page's address kind (`game-type:<key>`), for the frame that hosts
/// one tab per game type.
pub const KIND: &str = "game-type";

/// The page's lenses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lens {
    #[default]
    Rules,
    Presets,
    MapSetup,
}

impl Lens {
    pub const ALL: [Self; 3] = [Self::Rules, Self::Presets, Self::MapSetup];

    /// The lens's word (`game_type.lens {lens}`, the address's lens).
    pub fn word(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Presets => "presets",
            Self::MapSetup => "map-setup",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rules => "Rules",
            Self::Presets => "Presets",
            Self::MapSetup => "Map setup",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.word() == word)
    }

    /// The lens shows the `.rules` file (its rules or its presets), which
    /// saves as one.
    pub fn is_file(self) -> bool {
        matches!(self, Self::Rules | Self::Presets)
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
    save_place: Option<(String, RulesPlace)>,
}

/// Where the script's Save writes ([`App::rules_save_place`]): the save
/// package and the file in it. `copy` when the script was read from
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
/// first: the lens it opens on once the replacement goes through, and the
/// page and lens Cancel puts back. Nothing of it shows until then.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub lens: Lens,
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

    /// The script's answer reached a held request ([`Held`]): a
    /// replacement that went through opens it on its lens; Cancel, or a
    /// replacement that failed, puts back the page and lens it came from.
    pub(crate) fn game_type_settle(&mut self, opened: bool) -> Result<(), String> {
        let Some(held) = self.game_setup.game_type.held.take() else { return Ok(()) };
        if !opened {
            self.game_setup.game_type.lens = held.back_lens;
            return self.open_page(&held.back);
        }
        #[cfg(feature = "native")]
        {
            self.game_setup.presets.selected = None;
        }
        self.game_setup.game_type.lens = held.lens;
        self.open_doc(Doc::Rules);
        Ok(())
    }

    /// Where the script's Save writes (`App::save_rules_item`): the opened
    /// file when it is in the save package (the edit target, else Unsorted,
    /// `App::save_package`), else a new `rules/<name>` there (a copy when it
    /// was read from elsewhere). Worked out again only when the target, the
    /// file or the title changes: it reads the packages.
    pub fn rules_save_place(&mut self) -> RulesPlace {
        let package = self.patch_package(None);
        let key = format!("{package}|{:?}|{}", self.rules.path, self.rules.save_name());
        if let Some((k, place)) = &self.game_setup.game_type.save_place
            && *k == key
        {
            return place.clone();
        }
        let dir = crate::app::package_doc::local_dir(&self.data_root(), &package).ok();
        let place = match (&self.rules.path, dir) {
            (Some(path), Some(dir)) if path.starts_with(&dir) => {
                let file = path.strip_prefix(&dir).unwrap_or(path.as_path()).display().to_string();
                RulesPlace { package, file, copy: false }
            }
            (opened, _) => {
                let name = rules_edit::script_file_name(&self.rules.save_name());
                let name = if name.contains("..") || name.contains(':') {
                    format!("{}.rules", crate::app::slug::slug_of(&self.rules.save_name()))
                } else {
                    name
                };
                RulesPlace { package, file: format!("rules/{name}"), copy: opened.is_some() }
            }
        };
        self.game_setup.game_type.save_place = Some((key, place.clone()));
        place
    }

    /// Show `lens` of the page.
    pub fn game_type_lens(&mut self, lens: Lens) {
        self.game_setup.game_type.lens = lens;
        self.open_doc(Doc::Rules);
    }
}

/// Another game type in the page's place, what each lens saves, and the page
/// for the socket.
#[cfg(feature = "native")]
impl App {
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
                self.game_setup.game_type.held = Some(Held { lens, back, back_lens });
                self.open_page("rules")?;
                return Ok(false);
            }
            // Another file: its presets start from its first.
            self.game_setup.presets.selected = None;
        }
        self.game_setup.game_type.lens = lens;
        self.open_doc(Doc::Rules);
        Ok(true)
    }

    /// Why `lens` cannot save now; `None` when it can. Nothing to save is
    /// not a refusal: Save writes what is open.
    pub fn game_type_save_refusal(&mut self, lens: Lens) -> Option<String> {
        match lens {
            Lens::Rules | Lens::Presets => (!self.rules.opened).then(|| "no script is open".to_owned()),
            Lens::MapSetup => match self.game_type_info().map_mode {
                None => Some(format!("{} has no map setup: only Firefight and Siege place their own marks", self.rules.title)),
                Some(_) => self.map_mode_blocker().map(str::to_owned),
            },
        }
    }

    /// The lens has unsaved edits. Rules and Presets are one file: both
    /// show its unsaved mark, and Presets a number typed and not yet
    /// committed too.
    pub fn game_type_dirty(&self, lens: Lens) -> bool {
        match lens {
            Lens::Rules => self.rules.dirty(),
            Lens::Presets => self.rules.dirty() || !self.game_setup.presets.drafts.is_empty(),
            Lens::MapSetup => match self.game_type_info().map_mode {
                Some(MapMode::Firefight) => self.firefight_dirty(),
                Some(MapMode::Siege) => self.game_setup.siege.dirty(),
                None => false,
            },
        }
    }

    /// Save one lens, to its own place (`SetupAction::SaveLens`,
    /// `game_type.save`). Answers what was written. Rules and Presets save
    /// the file, rules and presets together, the numbers being typed
    /// committed first; Map setup saves the map variant alone.
    pub fn game_type_save(&mut self, lens: Lens) -> Result<String, String> {
        if let Some(why) = self.game_type_save_refusal(lens) {
            return Err(why);
        }
        match lens {
            Lens::Rules | Lens::Presets => {
                self.presets_flush()?;
                let target = self.save_package(None)?;
                let path = self.save_rules_item(&target).map_err(|e| e.to_string())?;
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
                    // Every lens is a tab on every view (`ui::screens::game_type`);
                    // a game type with no map setup says so on its Map setup.
                    "offered": true,
                    "dirty": self.game_type_dirty(lens),
                    "save_refused": self.game_type_save_refusal(lens),
                })
            })
            .collect();
        let presets: Vec<Value> = if self.rules.opened {
            self.presets_listed().into_iter().map(|l| json!({"name": l.name, "values": l.values})).collect()
        } else {
            Vec::new()
        };
        json!({
            "key": info.key,
            "title": info.title,
            "retail_type": info.retail.map(super::presets::type_key),
            "map_mode": info.map_mode.map(MapMode::word),
            "lens": self.game_setup.game_type.lens.word(),
            "lenses": lenses,
            "presets": presets,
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
        assert_eq!(Lens::of("script"), None, "the lens is Rules");
        assert!(Lens::Rules.is_file() && Lens::Presets.is_file() && !Lens::MapSetup.is_file());
        assert_eq!(retail_of("Slayer (built in)"), Some(GameType::Slayer));
        assert_eq!(retail_of("Firefight (built in)"), None);
        assert_eq!(map_mode_of("Firefight (built in)"), Some(MapMode::Firefight));
        assert_eq!(map_mode_of("Siege (built in)"), Some(MapMode::Siege));
    }

    #[test]
    fn a_starter_opens_on_its_lens_and_a_changed_script_waits_for_a_choice() {
        let mut app = App::new();
        assert!(app.game_type_open("Firefight (built in)", None, Lens::MapSetup, false).unwrap());
        assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
        assert_eq!(app.game_setup.game_type.lens, Lens::MapSetup);
        assert_eq!(app.game_type_info().map_mode, Some(MapMode::Firefight));
        // A changed script: another waits on Save, Discard or Cancel, and
        // Cancel keeps the script.
        let text = format!("{}\n", app.rules.text);
        app.rules.set_text(text);
        let other = rules_edit::starters().into_iter().map(|(l, _)| l).find(|l| l != "Firefight (built in)").unwrap();
        assert!(!app.game_type_open(&other, None, Lens::Rules, false).unwrap());
        assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
        assert!(app.rules.replacing.is_some());
        app.rules_resolve(rules_edit::Resolve::Cancel).unwrap();
        assert!(app.rules.replacing.is_none());
        assert_eq!(app.game_type_key().as_deref(), Some("Firefight (built in)"));
        assert!(!app.game_type_open(&other, None, Lens::Presets, false).unwrap());
        app.rules_resolve(rules_edit::Resolve::Discard).unwrap();
        assert_eq!(app.game_type_key(), Some(other));
        assert_eq!(app.game_setup.game_type.lens, Lens::Presets, "the request opens on its lens");
        // Rules and Presets are one file: either saves it.
        assert!(app.game_type_save_refusal(Lens::Presets).is_none());
        assert!(app.game_type_save_refusal(Lens::MapSetup).is_some());
    }
}
