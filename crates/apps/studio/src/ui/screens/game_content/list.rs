//! The list at the left: the game types by where they come from. A press on
//! a place shows its game types alone, a press on one picks it.

use std::collections::BTreeMap;

use super::{ORIGINS, act, groups, icon, origin_words, send};
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Origin, Row as Item, RowAction};
use crate::app::patch_store::package_label;
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::row::Row;
use crate::ui::shell::Cx;

struct Saved {
    name: String,
    package: String,
    path: String,
}

/// The other content collections underneath Objects in the Content pane.
pub(super) struct Collections {
    types_open: bool,
    groups_open: BTreeMap<String, bool>,
    saved_open: [bool; 2],
    saved_revision: Option<u64>,
    saved: [Vec<Saved>; 2],
}

impl Default for Collections {
    fn default() -> Self {
        Self { types_open: true, groups_open: BTreeMap::new(), saved_open: [false; 2], saved_revision: None, saved: Default::default() }
    }
}

impl Collections {
    fn read_saved(&mut self, app: &App) {
        let rev = app.game_collections_revision();
        if self.saved_revision == Some(rev) {
            return;
        }
        self.saved_revision = Some(rev);
        self.saved = [
            app.skull_sets().into_iter().map(|set| Saved { name: set.set.name, package: set.package, path: set.path }).collect(),
            app.campaigns().into_iter().map(|(package, path, manifest)| Saved { name: manifest.campaign.name, package, path }).collect(),
        ];
        for rows in &mut self.saved {
            rows.sort_by_cached_key(|row| row.name.to_lowercase());
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, query: &str) {
        let ui = cx.ui;
        let rows: Vec<_> = cx.app.game_content_cached().iter().filter(|row| row.matches(query)).cloned().collect();
        let root = Row::new("content-collection-1", "Game types").tree(0, (!rows.is_empty()).then_some(self.types_open)).icon(Icon::Script)
            .note(&rows.len().to_string()).does("Browse rules, presets and their uses in playlists").show(ui);
        if let Some(open) = root.fold {
            self.types_open = open;
        }
        if root.clicked || root.opened {
            cx.app.game_setup.objects.show = Some(false);
        }
        if self.types_open {
            for (name, members) in groups(&rows) {
                let origin = members[0].origin;
                let id = format!("object-game-types-{}-{name}", origin.word());
                let open = self.groups_open.entry(id.clone()).or_insert(origin == Origin::Package);
                let hit = Row::new(&id, &name).tree(1, Some(*open)).icon(place(origin).0)
                    .note(&members.len().to_string()).does("Expand to see the game types in this group").show(ui);
                if let Some(to) = hit.fold {
                    *open = to;
                } else if hit.clicked || hit.opened {
                    *open = !*open;
                }
                if !*open { continue; }
                for row in members {
                    let id = format!("object-game-type-{}", row.id);
                    let hit = Row::new(&id, &row.title).tree(2, None).icon(icon(row)).does(&row.about).show(ui);
                    if hit.clicked || hit.opened {
                        cx.app.game_setup.content_query.clear();
                        cx.app.game_setup.content_selected = Some(row.id.clone());
                        send(cx, SetupAction::ContentOrigin(None));
                    }
                    if hit.opened {
                        act(cx, row, RowAction::Open);
                    }
                }
            }
        }

        self.read_saved(cx.app);
        for (n, (page, name, icon)) in [("skulls", "Skull sets", Icon::Skull), ("campaigns", "Campaigns", Icon::Flag)].into_iter().enumerate() {
            let rows: Vec<_> = self.saved[n].iter().filter(|row| {
                query.split_whitespace().all(|word| row.name.to_lowercase().contains(word) || row.package.to_lowercase().contains(word))
            }).collect();
            let hit = Row::new(page, name).tree(0, (!rows.is_empty()).then_some(self.saved_open[n])).icon(icon)
                .note(&rows.len().to_string()).does("Opens this collection in its own tab").show(ui);
            if let Some(open) = hit.fold {
                self.saved_open[n] = open;
            }
            if hit.clicked || hit.opened {
                cx.actions.push(Action::Go(crate::app::shell::Dest::Key(page.into())));
            }
            if !self.saved_open[n] { continue; }
            for row in rows {
                let id = format!("{page}-{}-{}", row.package, row.path);
                let hit = Row::new(&id, &row.name).tree(1, None).icon(icon).of(package_label(&row.package))
                    .does("Opens this saved item in its editor").show(ui);
                if hit.clicked || hit.opened {
                    let (package, path) = (row.package.clone(), row.path.clone());
                    cx.actions.push(Action::Go(crate::app::shell::Dest::Key(page.into())));
                    send(cx, if n == 0 { SetupAction::OpenSkulls { package, path } } else { SetupAction::OpenCampaign { package, path } });
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct List {
    /// The places folded away.
    shut: Vec<Origin>,
}

fn place(origin: Origin) -> (Icon, &'static str) {
    match origin {
        Origin::Package => (Icon::Package, "The game types in your packages"),
        Origin::BuiltIn => (Icon::Disc, "The game's own, and those that come with Studio"),
        Origin::Example => (Icon::Reference, "Small scripts to learn from"),
    }
}

impl List {
    /// Whether one was picked, for its card to come into view.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        let ui = cx.ui;
        let query = cx.app.game_setup.content_query.clone();
        let mut rows: Vec<Item> = cx.app.game_content_cached().iter().filter(|r| r.matches(&query)).cloned().collect();
        rows.sort_by_cached_key(|r| r.title.to_lowercase());
        let origin = cx.app.game_setup.content_origin;
        let on = cx.app.game_setup.content_selected.clone();
        let mut picked = false;
        Area::here(ui, cx.room).scroll(ui, "##content-types", |column| column.put(|_| {
            let all = Row::new("content-all", "All").tree(0, None).icon(Icon::Script).selected(origin.is_none() && on.is_none(), cx.focused);
            if all.note(&rows.len().to_string()).does("Shows every game type").show(ui).clicked {
                cx.app.game_setup.content_selected = None;
                send(cx, SetupAction::ContentOrigin(None));
            }
            for from in ORIGINS {
                let of: Vec<&Item> = rows.iter().filter(|r| r.origin == from).collect();
                let (shape, does) = place(from);
                let open = !self.shut.contains(&from);
                let id = format!("content-from-{}", from.word());
                let head = Row::new(&id, origin_words(from)).tree(0, (!of.is_empty()).then_some(open)).icon(shape).dim(of.is_empty());
                let hit = head.selected(origin == Some(from) && on.is_none(), cx.focused).note(&of.len().to_string()).does(does).show(ui);
                if let Some(to) = hit.fold {
                    self.shut.retain(|o| *o != from);
                    if !to {
                        self.shut.push(from);
                    }
                }
                if hit.clicked {
                    cx.app.game_setup.content_selected = None;
                    send(cx, SetupAction::ContentOrigin(Some(from)));
                }
                if !open {
                    continue;
                }
                for row in of {
                    let id = format!("content-type-{}", row.id);
                    let whose = if from == Origin::Package { package_label(row.source.trim_start_matches("Package ")) } else { "" };
                    let line = Row::new(&id, &row.title).tree(1, None).icon(icon(row)).of(whose).does(&row.about);
                    let hit = line.selected(on.as_deref() == Some(row.id.as_str()), cx.focused).show(ui);
                    if hit.clicked {
                        cx.app.game_setup.content_selected = Some(row.id.clone());
                        if origin.is_some_and(|o| o != from) {
                            send(cx, SetupAction::ContentOrigin(None));
                        }
                        picked = true;
                    }
                    if hit.opened {
                        act(cx, row, RowAction::Open);
                    }
                }
            }
        }));
        picked
    }
}
