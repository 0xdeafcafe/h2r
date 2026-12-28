//! What is wrong with a material of our own, a row each: a press goes to
//! the node, and a press on the last column puts it right.

use super::sheet::{Sheet, edit};
use super::words::{Fix, Wrong};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::findings::{self, Finding, FindingHit, Layout};
use crate::ui::kit::layout::column;
use crate::ui::kit::tokens::size;
use crate::ui::shell::Cx;

/// What the last column says.
fn fix_words(w: &Wrong) -> &str {
    match &w.fix {
        Some(Fix::Edit(words, _)) => words,
        Some(Fix::Picture) => "Pick a picture\u{2026}",
        None if w.node.is_some() => "Show me",
        None => "",
    }
}

/// The table, for graph `id`.
pub(super) fn draw(cx: &mut Cx<'_, '_>, id: u64, sheet: &mut Sheet, inline: bool) {
    let ui = cx.ui;
    if sheet.wrong.is_empty() {
        super::node::words_in(ui, "Nothing is wrong with it");
        return;
    }
    let mut asked = None;
    column(ui, |column| {
        column.band(size::BAND, |_| findings::head_for(ui, "material-problems", None, Layout::Material));
        column.put(|_| {
            for (n, w) in sheet.wrong.iter().enumerate() {
                let place = w.node.and_then(|node| sheet.graph.node(node)).map_or("The whole material", |node| node.title());
                let where_ = format!("{}, {place}", sheet.graph.name);
                let level = if w.error { Level::Error } else { Level::Warning };
                let id = format!("material-problem-{n}");
                let selected = w.node.is_some_and(|node| sheet.view.picked.len() == 1 && sheet.view.picked.contains(&node.0));
                let does = match &w.fix {
                    Some(Fix::Edit(..)) => "Puts it right, as one step to undo",
                    Some(Fix::Picture) => "Choose a picture for this node",
                    None => "Show this node on the graph",
                };
                let row = Finding::new(&id, level, &w.why, &where_).fix(fix_words(w), does).selected(selected, cx.focused);
                if let Some(hit) = row.show_in(ui, Layout::Material).0 {
                    asked = Some((w.clone(), hit == FindingHit::Fix));
                }
            }
        });
    });
    let Some((wrong, fixes)) = asked else { return };
    if let Some(node) = wrong.node {
        sheet.go(node);
        cx.show_pane("properties");
        if inline && (!fixes || wrong.fix.is_none()) {
            cx.show_pane("graph");
        }
    }
    match wrong.fix {
        Some(Fix::Edit(_, ops)) if fixes => cx.actions.push(edit(id, ops)),
        Some(Fix::Picture) => {
            if fixes {
                sheet.pick_picture = wrong.node;
            }
            cx.show_pane("properties");
        }
        _ => {}
    }
}
