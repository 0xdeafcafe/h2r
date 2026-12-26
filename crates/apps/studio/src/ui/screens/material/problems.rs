//! What is wrong with a material of our own, a row each: a press goes to
//! the node, and a press on the last column puts it right.

use super::sheet::{Sheet, edit};
use super::words::{Fix, Wrong};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::findings::{self, Finding, FindingHit};
use crate::ui::shell::Cx;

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
    findings::head(ui, "material-problems", None);
    let mut asked = None;
    for (n, w) in sheet.wrong.iter().enumerate() {
        let place = w.node.and_then(|node| sheet.graph.node(node)).map_or("The whole material", |node| node.title());
        let level = if w.error { Level::Error } else { Level::Warning };
        let id = format!("material-problem-{n}");
        let row = Finding::new(&id, level, &w.why, place).fix(fix_words(w), "Puts it right, as one step to undo");
        if let Some(hit) = row.show(ui).0 {
            asked = Some((w.clone(), hit == FindingHit::Fix));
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
