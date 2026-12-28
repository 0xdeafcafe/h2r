//! The New dialog's fields and what it says of a starter, the same
//! wherever the map is built.

use std::path::Path;

use starter_map::{Kind, Template, replaced};

use crate::app::App;

/// The New dialog's fields.
#[derive(Clone, Debug)]
pub struct NewMapForm {
    pub route: usize,
    pub(crate) destination: crate::app::new_asset::PackageDraft,
    pub(crate) saves_to: String,
    pub(crate) suggest_title: bool,
    pub(crate) suggest_package: bool,
    pub package: String,
    pub rules: Option<String>,
    pub voice: Option<String>,
    pub query: String,
    pub modes: Option<Vec<starter_map::Mode>>,
    pub title: String,
    pub kind: Kind,
    /// A starter's name (`map.templates`).
    pub template: &'static str,
    /// The new map takes the place of the one of its name.
    pub replace: bool,
    /// The source level's bases, weapons and goals come along.
    pub bring: bool,
    /// The map name looked up last, and what is said of the map that has it.
    pub there: (String, Option<There>),
    /// Build was pressed: the dialog closes when the new map opens.
    pub built: bool,
}

/// A map that has the name the dialog was given.
#[derive(Clone, Debug, PartialEq)]
pub struct There {
    pub title: String,
    /// What it has that a new map in its place has not.
    pub holds: String,
}

impl NewMapForm {
    /// The map that is called `name`, looked up when the name is another. The
    /// yes to replacing was to the last one.
    pub fn look_up(&mut self, data: &Path, name: &str) -> Option<&There> {
        if self.there.0 != name {
            if !self.there.0.is_empty() {
                self.replace = false;
            }
            self.there = (name.to_owned(), There::of(data, name));
        }
        self.there.1.as_ref()
    }
}

impl There {
    fn of(data: &Path, name: &str) -> Option<Self> {
        if name.is_empty() || !hostfs::exists(content::store::maps_dir(data).join(name)).unwrap_or(false) {
            return None;
        }
        let mut holds = vec!["its level".to_owned(), "all that is placed in it".to_owned()];
        holds.extend(replaced::holds(data, name));
        let last = holds.pop().unwrap_or_default();
        Some(There { title: replaced::title(data, name), holds: format!("{} and {last}", holds.join(", ")) })
    }
}

impl Default for NewMapForm {
    fn default() -> Self {
        Self {
            route: 0,
            destination: Default::default(),
            saves_to: String::new(),
            suggest_title: true,
            suggest_package: true,
            package: String::new(),
            rules: None,
            voice: None,
            query: String::new(),
            modes: None,
            title: String::new(),
            kind: Kind::Multiplayer,
            template: starter_map::FIRST,
            replace: false,
            bring: false,
            there: Default::default(),
            built: false,
        }
    }
}

impl App {
    /// Why a new level from `template` cannot have its source's bases and
    /// weapons, if it cannot.
    pub(crate) fn bring_refusal(&mut self, template: &Template, kind: Kind) -> Option<String> {
        if !App::BRINGS_BASES {
            return Some("Only ick on a computer can bring them".into());
        }
        let level = self.name_of_map(template.common(kind).base);
        match self.structure_shelf() {
            Ok(pack) => starter_map::bring::off(template, kind, &level, pack.as_deref().map(|p| &p.index)),
            Err(why) => Some(why),
        }
    }
}

/// Two lines short enough to sit next to the source picture.
pub(crate) fn starter_facts(t: &Template, kind: Kind) -> [String; 2] {
    let count = |n: usize, noun: &str| format!("{n} {noun}{}", if n == 1 { "" } else { "s" });
    match kind {
        Kind::Multiplayer => [
            format!("{}, {}", count(t.multiplayer.spawns.len(), "start"), count(t.multiplayer.flags.len(), "goal")),
            count(t.multiplayer.items.len(), "equipment spawner"),
        ],
        Kind::Campaign => [
            format!("One squad of {}", t.campaign.ai.squad.count),
            count(t.campaign.ai.zone.firing_positions.len(), "firing position"),
        ],
    }
}
