//! The Skulls page of the Game setup document (docs/apps/studio/game-setup.md,
//! "Skulls"): every skull, the engine's fifteen and our own six, as a card
//! with its switch and what it does, and the open skull set
//! (`content::skull_set`): which skulls it turns on and the dials of our
//! skulls' effects. A set saves as a `data` item of the edit target,
//! `skulls/<name>.skulls.toml`.
//!
//! The words come from the game's own table (`content::skull_about`); which skulls a multiplayer game may name from
//! `live_proto::skulls::MULTIPLAYER`. The dials' defaults are the effects'
//! constants (`game_core::skulls_custom`).
use content::package::{Kind, Maps};
use content::skull_about::{ABOUT, SkullTier};
use content::skull_set::{self, KEYS, RETAIL, SkullSet};
use serde_json::{Value, json};

use super::super::App;
use super::super::edit_target::slug_of;
use super::super::package_doc::{self, Refusal};
use super::Replace;
use super::SaveAs;
use super::steps::Steps;

/// Where an open set was read from or last saved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub package: String,
    /// The item's source in the package.
    pub path: String,
}

/// The Skulls page's state.
pub struct SkullsPage {
    pub set: SkullSet,
    /// The set as last opened or saved: the page is dirty while it differs.
    pub saved: SkullSet,
    pub source: Option<Source>,
    /// Before the first save of a duplicate, undoing the copy also
    /// restores where Save goes. Redo detaches it again.
    copied_from: Option<Source>,
    /// The card the inspector shows: a skull's index.
    pub selected: usize,
    /// New or another saved set, asked for while this one has unsaved
    /// edits: it waits on Save, Discard or Cancel
    /// (`SetupAction::ResolveSkulls`).
    pub pending: Option<Replace>,
    /// The set before each edit since it was opened: the page's Undo and
    /// Redo, and Edit > Undo while the page is in front.
    pub steps: Steps<SkullSet>,
}

impl Default for SkullsPage {
    fn default() -> Self {
        let set = SkullSet::new("My skulls");
        Self { saved: set.clone(), set, source: None, copied_from: None, selected: 0, pending: None, steps: Steps::default() }
    }
}

/// Where Save would write the open set in a package, and what is saved
/// there already ([`App::skulls_destination`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub package: String,
    /// The set's own path when it was opened from or saved to this
    /// package, else `skulls/<slug of its name>.skulls.toml`.
    pub path: String,
    /// The name of a different set saved at `path`: one this set was not
    /// opened from or saved to. Save leaves it alone unless Replace is
    /// chosen.
    pub taken: Option<String>,
    /// When taken: the free name a copy saves under.
    pub copy: Option<String>,
}

/// An edit of the open set.
#[derive(Clone, Debug, PartialEq)]
pub enum SkullsEdit {
    Select(usize),
    /// Turn skull `index` on or off.
    Switch { index: usize, on: bool },
    /// Set a dial of one of our skulls.
    Dial { skull: String, key: String, value: f32 },
    Defaults(&'static str),
    Name(String),
    /// A new set with nothing on.
    New,
}

/// A skull as its card shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub index: usize,
    pub key: &'static str,
    pub name: &'static str,
    pub effect: &'static str,
    /// The level whose script stocks it.
    pub level: &'static str,
    /// Only a Legendary game places it.
    pub legendary: bool,
    /// Gold makes the game harder; silver is for fun.
    pub gold: bool,
    /// One of our own skulls (from index 15), whose effect is our code.
    pub ours: bool,
    /// A multiplayer game may name it.
    pub multiplayer: bool,
    pub on: bool,
}

/// Every skull's card for `set`, in the engine's order.
pub fn cards(set: &SkullSet) -> Vec<Card> {
    KEYS.iter()
        .enumerate()
        .map(|(index, &key)| {
            let about = &ABOUT[index];
            Card {
                index,
                key,
                name: about.name,
                effect: about.effect,
                level: about.level,
                legendary: about.legendary,
                gold: about.tier == SkullTier::Gold,
                ours: index >= RETAIL,
                multiplayer: u8::try_from(index).is_ok_and(|i| live_proto::skulls::MULTIPLAYER.contains(&i)),
                on: set.is_on(key),
            }
        })
        .collect()
}

/// A card as `skulls.list` answers it: with its dials and their values.
pub fn card_json(set: &SkullSet, card: &Card) -> Value {
    let dials: Vec<Value> = skull_set::dials(card.key)
        .map(|d| {
            json!({
                "key": d.key,
                "label": d.label,
                "help": d.help,
                "min": d.min,
                "max": d.max,
                "default": d.default,
                "whole": d.whole,
                "unit": d.unit,
                "value": set.value(card.key, d.key),
            })
        })
        .collect();
    json!({
        "index": card.index,
        "key": card.key,
        "name": card.name,
        "effect": card.effect,
        "level": card.level,
        "legendary": card.legendary,
        "tier": if card.gold { "gold" } else { "silver" },
        "ours": card.ours,
        "multiplayer": card.multiplayer,
        "on": card.on,
        "dials": dials,
    })
}

/// The skull a key or an index names.
pub fn skull_index(text: &str) -> Option<usize> {
    KEYS.iter().position(|k| *k == text).or_else(|| text.parse().ok().filter(|i| *i < KEYS.len()))
}

impl SkullsPage {
    pub fn dirty(&self) -> bool {
        self.set != self.saved
    }

    /// The original set at the step that split its copy from the file.
    pub(crate) fn duplicate_before(&self) -> Option<&SkullSet> {
        let before = self.steps.oldest(&self.set);
        (self.copied_from.is_some() && *before == self.saved).then_some(before)
    }

    /// Apply `edit`. A change to the set is a step of [`Self::steps`]:
    /// the letters of a name, or one dial dragged, are one step.
    pub fn apply(&mut self, edit: SkullsEdit) -> Result<(), String> {
        let before = self.set.clone();
        let run = match &edit {
            SkullsEdit::Name(_) => Some("name".to_owned()),
            SkullsEdit::Dial { skull, key, .. } => Some(format!("dial:{skull}:{key}")),
            _ => None,
        };
        if matches!(edit, SkullsEdit::Select(_)) {
            self.steps.seal();
        }
        match edit {
            SkullsEdit::Select(i) => {
                if i >= KEYS.len() {
                    return Err(format!("no skull {i}: 0 to {}", KEYS.len() - 1));
                }
                self.selected = i;
            }
            SkullsEdit::Switch { index, on } => {
                let key = KEYS.get(index).ok_or_else(|| format!("no skull {index}"))?;
                self.set.set_on(key, on).map_err(|e| e.0)?;
                self.selected = index;
            }
            SkullsEdit::Dial { skull, key, value } => {
                self.set.set_value(&skull, &key, value).map_err(|e| e.0)?;
            }
            SkullsEdit::Defaults(skull) => {
                let mut next = self.set.clone();
                for dial in skull_set::dials(skull) {
                    next.set_value(skull, dial.key, dial.default).map_err(|e| e.0)?;
                }
                self.set = next;
            }
            SkullsEdit::Name(name) => {
                let mut next = self.set.clone();
                next.name = name;
                next.validate().map_err(|e| e.0)?;
                self.set = next;
            }
            SkullsEdit::New => {
                *self = Self::default();
                return Ok(());
            }
        }
        if before != self.set && !self.steps.can_undo() {
            // An edit after undoing Duplicate abandons the redo branch.
            self.copied_from = None;
        }
        self.steps.record(before, &self.set, run);
        Ok(())
    }

    /// Take one step of the set's history back (`undo`) or forward:
    /// false with none that way.
    pub fn step(&mut self, undo: bool) -> bool {
        let at_start = !self.steps.can_undo();
        let Some(set) = self.steps.step(self.set.clone(), undo) else { return false };
        if let Some(from) = &self.copied_from {
            if undo && !self.steps.can_undo() && set == self.saved {
                self.source = Some(from.clone());
            } else if !undo && at_start {
                self.source = None;
            }
        }
        self.set = set;
        true
    }

    pub(super) fn discard(&mut self) {
        self.set = self.saved.clone();
        if let Some(from) = self.copied_from.take() {
            self.source = Some(from);
        }
        self.steps = Steps::default();
    }

    /// What `skulls.list` answers.
    pub fn json(&self) -> Value {
        let cards = cards(&self.set);
        json!({
            "name": self.set.name,
            "description": self.set.description,
            "dirty": self.dirty(),
            "source": self.source.as_ref().map(|s| json!({"package": s.package, "path": s.path})),
            "on": self.set.on,
            "skulls": cards.iter().map(|c| card_json(&self.set, c)).collect::<Vec<_>>(),
        })
    }
}

/// A skull set saved in a package of the set.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub package: String,
    pub path: String,
    pub set: SkullSet,
}

/// Leave space for the suffix both in the display name and in the
/// forty-character file slug. Otherwise long names can try one path forever.
fn free_name(name: &str, mut taken: impl FnMut(&str, &str) -> bool) -> String {
    let own = slug_of(name);
    for n in 2u64.. {
        let suffix = format!(" {n}");
        let limit = skull_set::MAX_NAME.min(40) - suffix.len();
        let stem: String = name.trim().chars().take(limit).collect();
        let candidate = format!("{}{suffix}", stem.trim_end());
        let slug = slug_of(&candidate);
        if slug != own && !taken(&candidate, &skull_set::source_of(&slug)) {
            return candidate;
        }
    }
    unreachable!("more occupied names than files")
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Called only after the open set is clean or the user chose Discard.
    /// Copy the saved version, including every dial, without writing either file.
    pub(super) fn duplicate_skulls(&mut self) -> Result<(), String> {
        let package = self.patch_package(None);
        let listed = self.skull_sets();
        let data = self.data_root();
        let page = &mut self.game_setup.skulls;
        let name = free_name(&page.saved.name, |name, path| {
            listed.iter().any(|l| l.set.name.eq_ignore_ascii_case(name))
                || package_doc::item_file(&data, &package, Kind::Data, path).ok().flatten().is_some()
        });
        let mut copy = page.saved.clone();
        copy.name = name;
        copy.validate().map_err(|_| "Choose a valid skull set to duplicate".to_owned())?;
        page.discard();
        page.copied_from = page.source.take();
        page.steps.record(page.saved.clone(), &copy, None);
        page.set = copy;
        Ok(())
    }

    /// The skull sets of the packages that are on: every `data` item whose
    /// source is a set's file and reads.
    pub fn skull_sets(&self) -> Vec<Listed> {
        let set = super::super::package_set::read_set(&self.data_root());
        let mut out = Vec::new();
        for loaded in set.loaded() {
            let manifest = &loaded.package.manifest;
            for item in &manifest.items {
                let Some(source) = item.source.as_deref().filter(|s| item.kind == Kind::Data && skull_set::is_source(s))
                else {
                    continue;
                };
                let Some(text) = loaded.files.get(source).and_then(|b| std::str::from_utf8(b).ok()) else {
                    continue;
                };
                if let Ok(parsed) = SkullSet::parse(text) {
                    out.push(Listed { package: manifest.package.id.clone(), path: source.to_owned(), set: parsed });
                }
            }
        }
        out
    }

    /// Open the set at `path` of local package `package`.
    pub fn skulls_open(&mut self, package: &str, path: &str) -> Result<(), Refusal> {
        let text = package_doc::item_file(&self.data_root(), package, Kind::Data, path)?
            .ok_or_else(|| Refusal::Params(format!("{package} has no data item {path}")))?;
        let set = SkullSet::parse(&text).map_err(|e| Refusal::Refused(format!("{path}: {}", e.0)))?;
        let page = &mut self.game_setup.skulls;
        page.saved = set.clone();
        page.set = set;
        page.copied_from = None;
        page.source = Some(Source { package: package.to_owned(), path: path.to_owned() });
        page.steps = Steps::default();
        Ok(())
    }

    /// Where Save would write the open set in local package `package`, and
    /// the name of a different set saved there: two names can give one
    /// file (`Winter Storm` and `Winter-Storm`).
    pub fn skulls_destination(&self, package: &str) -> Destination {
        let data = self.data_root();
        let page = &self.game_setup.skulls;
        let saved_name = |rel: &str| -> Option<String> {
            let text = package_doc::item_file(&data, package, Kind::Data, rel).ok().flatten()?;
            Some(SkullSet::parse(&text).map_or_else(|_| rel.to_owned(), |s| s.name))
        };
        let path = match &page.source {
            Some(s) if s.package == package => s.path.clone(),
            _ => skull_set::source_of(&slug_of(&page.set.name)),
        };
        let own = page.source.as_ref().is_some_and(|s| s.package == package && s.path == path);
        let taken = if own { None } else { saved_name(&path) };
        let copy = taken.as_ref().map(|_| free_name(&page.set.name, |_, path| saved_name(path).is_some()));
        Destination { package: package.to_owned(), path, taken, copy }
    }

    /// Save the open set in local package `package`: at its own path when it
    /// was opened from or saved to that package, else at
    /// `skulls/<slug of its name>.skulls.toml`. Answers the path. Refused
    /// when a different set is saved there ([`Self::skulls_save_as`]
    /// chooses).
    pub fn skulls_save(&mut self, package: &str) -> Result<String, Refusal> {
        let dest = self.skulls_destination(package);
        if let (Some(name), Some(copy)) = (&dest.taken, &dest.copy) {
            return Err(Refusal::Refused(format!(
                "{} in {package} holds the skull set {name}: save this one as a copy ({copy}) or replace it",
                dest.path
            )));
        }
        self.skulls_save_as(package, SaveAs::Replace)
    }

    /// [`Self::skulls_save`], with the choice made for a different set
    /// saved under the file: `Copy` renames this one to the free name and
    /// saves it beside, `Replace` overwrites it.
    pub fn skulls_save_as(&mut self, package: &str, how: SaveAs) -> Result<String, Refusal> {
        if how == SaveAs::Copy
            && let Some(name) = self.skulls_destination(package).copy
        {
            self.game_setup.skulls.apply(SkullsEdit::Name(name)).map_err(Refusal::Refused)?;
        }
        let path = self.skulls_destination(package).path;
        let page = &self.game_setup.skulls;
        let text = page.set.to_text().map_err(|e| Refusal::Refused(e.0))?;
        package_doc::put_item_file(&self.data_root(), package, Kind::Data, &path, Maps::default(), &text)?;
        self.game_setup.written += 1;
        let page = &mut self.game_setup.skulls;
        page.saved = page.set.clone();
        page.copied_from = None;
        page.source = Some(Source { package: package.to_owned(), path: path.clone() });
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_skull_has_a_card_with_the_games_words() {
        let mut set = SkullSet::new("x");
        set.set_on("low_gravity", true).unwrap();
        let cards = cards(&set);
        assert_eq!(cards.len(), 21);
        assert_eq!(cards[11].name, "Iron");
        assert!(!cards[11].ours);
        assert!(cards[16].ours && cards[16].on && cards[16].multiplayer, "Low Gravity is ours and plays in multiplayer");
        assert!(!cards[15].multiplayer, "Acrophobia is campaign only");
        let json = card_json(&set, &cards[17]);
        assert_eq!(json["dials"].as_array().unwrap().len(), 2, "Fall Damage has two dials");
        assert_eq!(json["dials"][0]["value"], json!(3.0));
        assert_eq!(skull_index("iron"), Some(11));
        assert_eq!(skull_index("20"), Some(20));
        assert_eq!(skull_index("21"), None);
    }

    #[test]
    fn numbered_copies_leave_room_in_the_slug_and_skip_taken_paths() {
        let full = "a".repeat(skull_set::MAX_NAME);
        let mut paths = Vec::new();
        let name = free_name(&full, |_, path| {
            paths.push(path.to_owned());
            paths.len() < 3
        });
        assert!(name.ends_with(" 4"));
        assert_ne!(paths[0], paths[1]);
        assert_ne!(paths[1], paths[2]);
        assert_eq!(slug_of(&name).len(), 40);
        assert!(SkullSet::new(&name).validate().is_ok());
    }

    #[test]
    fn edits_change_the_set_and_mark_it_dirty() {
        let mut page = SkullsPage::default();
        assert!(!page.dirty());
        page.apply(SkullsEdit::Switch { index: 11, on: true }).unwrap();
        assert!(page.dirty());
        assert_eq!(page.set.on, ["iron"]);
        assert_eq!(page.selected, 11);
        page.apply(SkullsEdit::Dial { skull: "low_gravity".into(), key: "gravity_scale".into(), value: 0.25 }).unwrap();
        assert_eq!(page.set.value("low_gravity", "gravity_scale"), Some(0.25));
        assert!(page.apply(SkullsEdit::Dial { skull: "iron".into(), key: "x".into(), value: 1.0 }).is_err());
        assert!(page.apply(SkullsEdit::Name(String::new())).is_err());
        assert!(page.apply(SkullsEdit::Switch { index: 99, on: true }).is_err());
        page.apply(SkullsEdit::New).unwrap();
        assert!(page.set.on.is_empty() && !page.dirty());
    }
}
