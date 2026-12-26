//! What is wrong with a material of our own, a row each: a press goes to
//! the node, and a press on the last column puts it right.

use dear_imgui_rs::{Key, Ui};

use super::sheet::{Sheet, edit};
use super::words::{Fix, Wrong};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon;
use crate::ui::kit::row::{Column, table_head, table_row};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{mid, tight};
use crate::ui::shell::Cx;

const WHERE_W: f32 = 180.0;
const FIX_W: f32 = 220.0;
/// The icon before the first column.
const LEAD: f32 = size::ICON + space::ICON;

fn columns() -> [Column<'static>; 3] {
    [("What is wrong", 0.0), ("Where", WHERE_W), ("Put it right", FIX_W)].map(|(title, width)| Column { title, width, right: false })
}

/// What the last column says.
fn fix_words(w: &Wrong) -> &str {
    match &w.fix {
        Some(Fix::Edit(words, _)) => words,
        Some(Fix::Picture) => "Pick a picture\u{2026}",
        None => "",
    }
}

/// The table, for graph `id`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet) {
    let ui = cx.ui;
    if sheet.wrong.is_empty() {
        super::node::words_in(ui, "Nothing is wrong with it");
        return;
    }
    table_head(ui, "material-problems", &columns(), None);
    let mut asked = None;
    for (n, w) in sheet.wrong.iter().enumerate() {
        let place = w.node.and_then(|node| sheet.graph.node(node)).map_or("The whole material", |node| node.title());
        if let Some(fixes) = line(ui, n, w, place) {
            asked = Some((w.clone(), fixes));
        }
    }
    let Some((wrong, fixes)) = asked else { return };
    if let Some(node) = wrong.node {
        sheet.go(node);
    }
    match wrong.fix {
        Some(Fix::Edit(_, ops)) if fixes => cx.actions.push(edit(id, ops)),
        Some(Fix::Picture) => cx.show_pane("properties"),
        _ => {}
    }
}

/// A row. Whether it was pressed, and if so whether to put it right.
fn line(ui: &Ui, n: usize, w: &Wrong, place: &str) -> Option<bool> {
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail()[0];
    let level = if w.error { Level::Error } else { Level::Warning };
    let on = tight(ui, || {
        icon::draw_at(ui, level.icon(), [x + space::FIELD, mid(y, size::ROW, 14.0)], 14.0, 1.0);
        ui.set_cursor_screen_pos([x + LEAD, y]);
        table_row(ui, &format!("material-problem-{n}"), &columns(), &[&w.why, place, fix_words(w)], false, false, None)
    });
    if on.key(ui, Key::Enter) {
        return Some(true);
    }
    on.clicked.then(|| ui.io().mouse_pos()[0] >= right - FIX_W)
}
