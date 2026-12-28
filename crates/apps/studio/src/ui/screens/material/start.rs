//! A new material's page: a picture for each thing to start from
//! (docs/apps/studio/design/material.md, "States").

use shader_edit::graph::{Op, Template};

use super::preview::Preview;
use super::sheet::{Sheet, edit};
use crate::ui::kit::card::{CARD, Card};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::layout::{self, Area, Pad, Stick};
use crate::ui::kit::tokens::space;
use crate::ui::kit::words::Words;
use crate::ui::shell::Cx;

/// The cards of a line where there is room for them.
const ACROSS: usize = 4;

/// Every start, and one with nothing in it.
fn starts() -> impl Iterator<Item = (Option<Template>, &'static str, &'static str)> {
    Template::ALL.into_iter().map(|t| (Some(t), t.label(), t.about())).chain([(None, "Empty", "A surface and nothing else")])
}

/// The page of graph `id`, called `name`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, id: u64, name: &str, sheet: &mut Sheet, preview: &mut Preview) {
    let ui = cx.ui;
    let pictures = preview.cards(cx.gpu);
    let room = Area::here(ui, cx.room).pad(Pad::all(space::EDGE));
    let gap = [space::EDGE, space::EDGE];
    let grid_width = ACROSS as f32 * CARD[0] + (ACROSS - 1) as f32 * gap[0];
    let grid = room.stick(Stick::Top, [grid_width, room.height()]);
    let mut picked = None;
    grid.draw(ui, |area| {
        layout::column_wide(ui, area.width(), |column| {
            let fonts = cx.studio.fonts();
            column.put(|width| {
                let title = crate::ui::kit::words::fit(ui, "Start from", width);
                Words::Strong.show(ui, &fonts, &title);
            });
            column.put(|width| {
                let about = crate::ui::kit::words::fit(ui, "Every part of it can be changed after", width);
                Words::Dim.show(ui, &fonts, &about);
            });
            column.gap(space::EDGE);
            let cards: Vec<_> = starts().collect();
            let sizes = vec![CARD; cards.len()];
            column.put(|width| layout::flow(ui, width, gap, &sizes, |n, cell| {
                let (template, label, about) = cards[n];
                let card = Card {
                    id: &format!("material-start-{n}"),
                    tip: Tip::new(label, about),
                    note: about,
                    picture: template.and_then(|_| pictures.get(n).copied().flatten()),
                    icon: Icon::Material,
                    selected: false,
                    off: None,
                };
                let hit = if cell.width() >= CARD[0] { card.show(ui) } else { card.small(ui, cell.width(), "") };
                if hit.clicked {
                    picked = Some(template);
                }
            }));
        });
    });
    match picked {
        Some(None) => sheet.begun = true,
        Some(Some(template)) => {
            let mut ops = vec![Op::Start { template: Some(template) }];
            // Named after what it starts from until it has a name.
            if name.is_empty() || name == "New shader" {
                ops.push(Op::Rename { name: template.label().to_owned() });
            }
            cx.actions.push(edit(id, ops));
            sheet.view.fit(false);
        }
        None => {}
    }
}
