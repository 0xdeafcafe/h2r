//! The list at the left: the game types by where they come from. A press on
//! a place shows its game types alone, a press on one picks it.

use super::{ORIGINS, act, icon, origin_words, send};
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Origin, Row as Item, RowAction};
use crate::app::patch_store::package_label;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::row::Row;
use crate::ui::shell::Cx;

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
