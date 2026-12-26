//! A new material's page: a picture for each thing to start from
//! (docs/apps/studio/design/material.md, "States").

use shader_edit::graph::{Op, Template};

use super::preview::Preview;
use super::sheet::{Sheet, edit};
use crate::ui::kit::card::{CARD, Card};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words::Words;
use crate::ui::shell::Cx;

/// The cards of a line where there is room for them.
const ACROSS: usize = 4;
const GAP: f32 = 2.0 * space::EDGE;

/// Every start, and one with nothing in it.
fn starts() -> impl Iterator<Item = (Option<Template>, &'static str, &'static str)> {
    Template::ALL.into_iter().map(|t| (Some(t), t.label(), t.about())).chain([(None, "Empty", "A surface and nothing else")])
}

/// The page of graph `id`, called `name`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, id: u64, name: &str, sheet: &mut Sheet, preview: &mut Preview) {
    let ui = cx.ui;
    let pictures = preview.cards(cx.gpu);
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = cx.room;
    let across = (((w - GAP) / (CARD[0] + GAP)) as usize).clamp(1, ACROSS);
    let count = Template::ALL.len() + 1;
    let wide = across as f32 * (CARD[0] + GAP) - GAP;
    let tall = count.div_ceil(across) as f32 * (CARD[1] + GAP) - GAP + 2.0 * size::ROW + GAP;
    let at = [x + ((w - wide) * 0.5).max(GAP).round(), y + ((h - tall) * 0.4).max(GAP).round()];
    ui.set_cursor_screen_pos(at);
    ui.group(|| {
        Words::Strong.show(ui, &cx.studio.fonts(), "Start from");
        Words::Dim.show(ui, &cx.studio.fonts(), "Every part of it can be changed after");
    });
    let top = at[1] + 2.0 * size::ROW + GAP;
    let mut picked = None;
    for (n, (template, label, about)) in starts().enumerate() {
        let cell = [(n % across) as f32, (n / across) as f32];
        ui.set_cursor_screen_pos([at[0] + cell[0] * (CARD[0] + GAP), top + cell[1] * (CARD[1] + GAP)]);
        let card = Card {
            id: &format!("material-start-{n}"),
            tip: Tip::new(label, about),
            note: about,
            picture: template.and_then(|_| pictures.get(n).copied().flatten()),
            icon: Icon::Material,
            selected: false,
            off: None,
        };
        if card.show(ui).clicked {
            picked = Some(template);
        }
    }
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
