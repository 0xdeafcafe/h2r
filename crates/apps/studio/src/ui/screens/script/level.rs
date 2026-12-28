//! The Level pane: the things of the level a script can name, to drag into
//! a step or to put in at the cursor
//! (docs/apps/studio/design/scripts.md, "Things from the level").

use std::collections::BTreeSet;

use dear_imgui_rs::ListClipper;
use script_names::{Name, Target};
use script_steps::SlotKind;

use super::{shown, thing};
use crate::app::App;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::Cx;

/// What an entry of the list is carried as.
const CARRIED: &str = "script-thing";

/// The kinds listed: the icon, the words, and the group of the level's names
/// and the kinds of it that are listed.
const KINDS: [(&str, Icon, &str, &str, &[&str]); 5] = [
    ("script-level-volumes", Icon::Volume, "Trigger volumes", "trigger_volume", &["trigger_volume"]),
    ("script-level-squads", Icon::Squad, "Squads", "ai", &["squad"]),
    ("script-level-flags", Icon::Flag, "Flags", "cutscene_flag", &["cutscene_flag"]),
    ("script-level-objects", Icon::Crate, "Objects with names", "object_name", &[]),
    ("script-level-sounds", Icon::Sound, "Sounds", "sound", &[]),
];

const SCOPES: [&str; 3] = ["Near here", "Used in this script", "Whole level"];
const SCOPES_DO: [&str; 3] = [
    "The nearest to what this script names",
    "What this script names",
    "Everything a script can name",
];

pub(super) struct Things {
    find: String,
    scope: usize,
    kinds: [bool; KINDS.len()],
    picked: Option<Name>,
}

impl Default for Things {
    fn default() -> Self {
        Self { find: String::new(), scope: 2, kinds: [true, true, true, false, false], picked: None }
    }
}

/// The part of a step a thing of the level's goes in.
pub(super) fn slot_of(kind: &str) -> SlotKind {
    match kind {
        "trigger_volume" => SlotKind::Volume,
        "squad" | "squad_start" => SlotKind::Squad,
        "script" => SlotKind::Script,
        "global" => SlotKind::Global,
        _ => SlotKind::Name,
    }
}

/// The thing carried, when it is one of this list: its part and its name.
pub(super) fn carried(c: &Carried) -> Option<(SlotKind, String)> {
    let Cargo::Entry { of, key } = &c.what else { return None };
    let (kind, name) = key.split_once(':').filter(|_| of == CARRIED)?;
    Some((slot_of(kind), name.to_owned()))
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

impl Things {
    /// The rows: the things of the kinds asked for that pass the search.
    fn rows(&self, app: &App, scope: usize, used: &BTreeSet<String>) -> Vec<Name> {
        let index = app.level_name_index();
        let want = self.find.trim().to_lowercase();
        let mut rows = Vec::new();
        for (on, (.., group, kinds)) in self.kinds.iter().zip(KINDS) {
            if !on {
                continue;
            }
            let names = index.groups().find(|(key, _)| *key == group).map_or(&[][..], |(_, names)| names);
            rows.extend(names.iter().filter(|n| {
                (kinds.is_empty() || kinds.contains(&n.kind.as_str()))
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

    /// The pane. The thing to put into the script, when one was opened.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Option<Name> {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        let mut dock = Dock::new(ui, Area::here(ui, room));
        dock.search(|area| search(ui, "script-level-find", Tip::new("Find on this level", "Looks at the names of the kinds that are on"), "Find on this level", &mut self.find, area.width()));
        // The names the script has, whole: a place in a squad is the squad's.
        let used: BTreeSet<String> = shown(cx.app, |_, _, d| {
            d.text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | ';'))
                .filter_map(|w| w.split('/').next()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
        }).unwrap_or_default();
        let rows = self.rows(cx.app, self.scope, &used);
        if self.picked.as_ref().is_none_or(|p| !rows.contains(p)) {
            self.picked = rows.first().cloned();
        }
        if let Some(picked) = &self.picked {
            dock.top(size::SCRIPT_PICTURE, |area| thing::picture(cx, picked, area));
        }
        let kinds_w = KINDS.len() as f32 * (size::TOOL + bar::next_width());
        dock.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "script-level-tools", area.width(), kinds_w, |end, _| match end {
            bar::End::Left => {
                if let Some(n) = bar::centred(ui, size::FIELD, || tabs::segmented_tips(ui, &SCOPES, &SCOPES_DO, "script-level-scope", self.scope)) {
                    self.scope = n;
                }
            }
            bar::End::Right => {
                for (on, (id, icon, words, ..)) in self.kinds.iter_mut().zip(KINDS) {
                    if Tool::new(id, icon, words, "Lists them, or leaves them out").switch(*on).show(ui) {
                        *on = !*on;
                    }
                    bar::next(ui);
                }
            }
        }));
        let mut put = None;
        dock.fill(|area| {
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
                    let hit = Row::new(&id, &name.name).icon(icon).note(&about).does("Drag it into a step, or press Return to put it in").selected(on, focused).show(ui);
                    drag::carry(ui, &hit.at, || Carried {
                        what: Cargo::Entry { of: CARRIED.to_owned(), key: format!("{}:{}", name.kind, name.name) },
                        name: name.name.clone(),
                        icon,
                        picture: None,
                        count: 1,
                    });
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
    fn a_thing_carried_goes_in_the_part_of_its_kind() {
        let what = |of: &str, key: &str| Carried {
            what: Cargo::Entry { of: of.into(), key: key.into() },
            name: String::new(),
            icon: Icon::Crate,
            picture: None,
            count: 1,
        };
        assert_eq!(carried(&what(CARRIED, "squad:e1")), Some((SlotKind::Squad, "e1".to_owned())));
        assert_eq!(carried(&what(CARRIED, "trigger_volume:tv")), Some((SlotKind::Volume, "tv".to_owned())));
        assert_eq!(carried(&what("tabs", "squad:e1")), None);
    }

    #[test]
    fn near_here_is_near_the_middle_of_what_the_script_names() {
        assert_eq!(middle(&[]), None);
        let here = middle(&[[0.0, 0.0, 0.0], [4.0, 2.0, 0.0]]).unwrap();
        assert_eq!(here, [2.0, 1.0, 0.0]);
        assert!(apart([2.0, 1.0, 0.0], here) < apart([9.0, 1.0, 0.0], here));
    }
}
