//! The Level pane of a script editor: the things of the level a script can
//! name, to drag into a step or to put in at the cursor
//! (docs/apps/studio/design/scripts.md, "Things from the level"). The level's
//! scripts and the game types each have one, of the kinds they can name.

use std::collections::BTreeSet;

use dear_imgui_rs::{ListClipper, Ui};
use script_names::{Index, Name, Target};

use super::level_things as thing;
use crate::app::App;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Carried};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::Touch;
use crate::ui::kit::{bar, feedback, steps, tabs};
use crate::ui::shell::Cx;

/// A kind that is listed: its switch, and the group of the level's names and
/// the kinds of it that are listed.
#[derive(Debug)]
pub(in crate::ui::screens) struct Kind {
    id: &'static str,
    icon: Icon,
    words: &'static str,
    group: &'static str,
    kinds: &'static [&'static str],
    /// It is listed from the start.
    on: bool,
}

/// What a script of the level can name.
pub(in crate::ui::screens) const OF_SCRIPTS: &[Kind] = &[
    Kind { id: "script-level-volumes", icon: Icon::Volume, words: "Trigger volumes", group: "trigger_volume", kinds: &["trigger_volume"], on: true },
    Kind { id: "script-level-squads", icon: Icon::Squad, words: "Squads", group: "ai", kinds: &["squad"], on: true },
    Kind { id: "script-level-flags", icon: Icon::Flag, words: "Flags", group: "cutscene_flag", kinds: &["cutscene_flag"], on: true },
    Kind { id: "script-level-objects", icon: Icon::Crate, words: "Objects with names", group: "object_name", kinds: &[], on: false },
    Kind { id: "script-level-sounds", icon: Icon::Sound, words: "Sounds", group: "sound", kinds: &[], on: false },
];

/// What a game type can name: by the label it has on the level, or a squad.
pub(in crate::ui::screens) const OF_RULES: &[Kind] = &[
    Kind { id: "script-level-areas", icon: Icon::Volume, words: "Areas with labels", group: "rules:label:zone", kinds: &[], on: true },
    Kind { id: "script-level-labels", icon: Icon::Flag, words: "Flags and objects with labels", group: "rules:label:object", kinds: &[], on: true },
    Kind { id: "script-level-spawns", icon: Icon::Players, words: "Spawns with labels", group: "rules:label:spawn", kinds: &[], on: true },
    Kind { id: "script-level-squads", icon: Icon::Squad, words: "Squads", group: "rules:squad", kinds: &[], on: true },
    Kind { id: "script-level-weapons", icon: Icon::Weapon, words: "Weapons", group: "tag:weap", kinds: &[], on: false },
];

const SCOPES: [&str; 3] = ["Near here", "Used in this script", "Whole level"];
const SCOPES_DO: [&str; 3] = [
    "The nearest to what this script names",
    "What this script names",
    "Everything a script can name",
];

pub(in crate::ui::screens) struct Things {
    of: &'static [Kind],
    find: String,
    scope: usize,
    kinds: Vec<bool>,
    picked: Option<Name>,
}

/// Where a thing is, when it is a volume or a squad.
fn place(app: &App, name: &Name) -> Option<[f32; 3]> {
    let level = app.session.scenario()?;
    let Target::Level { block, indices } = name.target.as_ref()? else { return None };
    let index = *indices.first()?;
    match block.as_str() {
        "trigger_volumes" => {
            let frame = &level.volumes.triggers.get(index)?.frame;
            Some(frame.center().unwrap_or(frame.origin))
        }
        "squads" => level.encounters().now.squads.get(index)?.centre(),
        _ => None,
    }
}

/// The middle of the things a script names.
fn middle(all: &[[f32; 3]]) -> Option<[f32; 3]> {
    let many = all.len() as f32;
    (!all.is_empty()).then(|| std::array::from_fn(|n| all.iter().map(|p| p[n]).sum::<f32>() / many))
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum()
}

/// Lets the row just drawn be dragged into a step.
fn carry(ui: &Ui, at: &Touch, name: &Name, icon: Icon) {
    drag::carry(ui, at, || Carried { what: steps::cargo(&name.kind, &name.name), name: name.name.clone(), icon, picture: None, count: 1 });
}

impl Things {
    pub(in crate::ui::screens) fn new(of: &'static [Kind]) -> Self {
        Self { of, find: String::new(), scope: 2, kinds: of.iter().map(|k| k.on).collect(), picked: None }
    }

    /// The rows: the things of the kinds asked for that pass the search.
    fn rows(&self, app: &App, index: &Index, scope: usize, used: &BTreeSet<String>) -> Vec<Name> {
        let want = self.find.trim().to_lowercase();
        let mut rows = Vec::new();
        for (on, kind) in self.kinds.iter().zip(self.of) {
            if !on {
                continue;
            }
            let names = index.groups().find(|(key, _)| *key == kind.group).map_or(&[][..], |(_, names)| names);
            rows.extend(names.iter().filter(|n| {
                (kind.kinds.is_empty() || kind.kinds.contains(&n.kind.as_str()))
                    && (want.is_empty() || n.name.to_lowercase().contains(&want))
                    && (scope != 1 || used.contains(&n.name.to_lowercase()))
            }).cloned());
        }
        if scope == 0 {
            let here: Vec<_> = index.groups().flat_map(|(_, names)| names).filter(|n| used.contains(&n.name.to_lowercase())).filter_map(|n| place(app, n)).collect();
            if let Some(here) = middle(&here) {
                rows.retain(|n| place(app, n).is_some());
                rows.sort_by(|a, b| {
                    let far = |n| place(app, n).map_or(f32::MAX, |p| apart(p, here));
                    far(a).total_cmp(&far(b))
                });
            }
        }
        rows
    }

    /// The pane, for a script that has the names `used`, in small letters.
    /// `puts` is what a row says it is for, and one can be dragged when there
    /// are steps to drop it on. The thing to put into the script, when one
    /// was opened.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, index: &Index, used: &BTreeSet<String>, puts: &str, carries: bool) -> Option<Name> {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        dock.search(|area| search(ui, "script-level-find", Tip::new("Find on this level", "Looks at the names of the kinds that are on"), "Find on this level", &mut self.find, area.width()));
        let rows = self.rows(cx.app, index, self.scope, used);
        if self.picked.as_ref().is_none_or(|p| !rows.contains(p)) {
            self.picked = rows.first().cloned();
        }
        if let Some(picked) = &self.picked {
            dock.top(size::SCRIPT_PICTURE, |area| thing::picture(cx, picked, area));
        }
        let kinds_w = self.of.len() as f32 * (size::TOOL + bar::next_width());
        dock.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "script-level-tools", area.width(), kinds_w, |end, _| match end {
            bar::End::Left => {
                if let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_tips(ui, &SCOPES, &SCOPES_DO, "script-level-scope", self.scope)) {
                    self.scope = n;
                }
            }
            bar::End::Right => {
                for (on, kind) in self.kinds.iter_mut().zip(self.of) {
                    if Tool::new(kind.id, kind.icon, kind.words, "Lists them, or leaves them out").switch(*on).show(ui) {
                        *on = !*on;
                    }
                    bar::next(ui);
                }
            }
        }));
        let mut put = None;
        dock.fill(|area| {
            if index.is_empty() {
                feedback::empty(ui, "script-level-closed", Icon::Level, "No level to list", "Open one, or run a match: what it has is listed here", None, area.size());
                return;
            }
            if rows.is_empty() {
                feedback::empty(ui, "script-level-none", Icon::Search, "Nothing by that name", "Turn more kinds on, or look in the whole level", None, area.size());
                return;
            }
            Rows::default().scroll(ui, "##script-level", area.size(), || {
                for n in ListClipper::new(rows.len()).items_height(size::TREE_ROW).begin(ui).iter() {
                    let Some(name) = rows.get(n) else { continue };
                    let id = format!("script-thing-{}-{}", name.kind, name.name);
                    let about = thing::about(cx.app, name);
                    let icon = thing::icon_of(name);
                    let on = self.picked.as_ref() == Some(name);
                    let hit = Row::new(&id, &name.name).icon(icon).note(&about).does(puts).selected(on, focused).show(ui);
                    if carries {
                        carry(ui, &hit.at, name, icon);
                    }
                    if hit.clicked {
                        self.picked = Some(name.clone());
                    }
                    if hit.opened {
                        put = Some(name.clone());
                    }
                }
            });
        });
        put
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_here_is_near_the_middle_of_what_the_script_names() {
        assert_eq!(middle(&[]), None);
        let here = middle(&[[0.0, 0.0, 0.0], [4.0, 2.0, 0.0]]).unwrap();
        assert_eq!(here, [2.0, 1.0, 0.0]);
        assert!(apart([2.0, 1.0, 0.0], here) < apart([9.0, 1.0, 0.0], here));
    }

    #[test]
    fn a_kind_is_switched_by_one_control() {
        for of in [OF_SCRIPTS, OF_RULES] {
            let ids: BTreeSet<_> = of.iter().map(|k| k.id).collect();
            assert_eq!(ids.len(), of.len());
            assert_eq!(Things::new(of).kinds.len(), of.len());
        }
    }
}
