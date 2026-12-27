//! The pieces, by kind and in the order they are drawn.

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};

use super::{Desk, Facts};
use crate::app::pieces::{Piece, Sort};
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::shell::Cx;

fn icon(sort: Sort) -> Icon {
    match sort {
        Sort::Picture => Icon::Picture,
        Sort::Text => Icon::Text,
        Sort::Button => Icon::Controller,
        Sort::List => Icon::List,
        Sort::Message => Icon::Chat,
        Sort::Mark => Icon::Pin,
    }
}

/// Whether `piece` has the words searched for, in its name, its words or
/// its place in the tag.
fn fits(piece: &Piece, typed: &str) -> bool {
    let typed = typed.trim().to_lowercase();
    [Some(piece.name.as_str()), Some(piece.id.as_str()), piece.text.as_deref()].into_iter().flatten().any(|s| s.to_lowercase().contains(&typed))
}

#[derive(Default)]
pub(super) struct Tree {
    typed: String,
    /// The kinds that are folded.
    folded: BTreeSet<Sort>,
    /// The piece it was last at: one picked anywhere else is scrolled to.
    at: Option<String>,
}

impl Tree {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let room = cx.room;
        search(ui, "hud-find", Tip::new("Search the pieces", "Shows only the pieces with these words"), "Search the pieces", &mut self.typed, room[0]);
        let h = (room[1] - size::SEARCH - space::ICON).max(size::ROW);
        scroll(ui, "##hud-pieces", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let go = f.piece().is_some_and(|p| self.at.as_ref() != Some(&p.id));
            let mut shown = 0;
            for sort in Sort::ALL {
                let rows: Vec<usize> = (0..f.pieces.len()).filter(|n| f.pieces[*n].sort == sort && fits(&f.pieces[*n], &self.typed)).collect();
                shown += rows.len();
                if rows.is_empty() || !self.group(ui, sort, rows.len()) {
                    continue;
                }
                for n in rows {
                    row(cx, f, desk, n, go);
                }
            }
            if f.pieces.is_empty() {
                feedback::empty(ui, "hud-no-pieces", Icon::Layers, "It has no pieces", "Nothing of it is drawn", None, [room[0], 5.0 * size::ROW]);
            } else if shown == 0 {
                feedback::empty(ui, "hud-find-none", Icon::Search, "Nothing by that name", "Search for part of a name, or of the words it draws", None, [room[0], 5.0 * size::ROW]);
            }
        });
        self.at = f.piece().map(|p| p.id.clone());
    }

    /// A kind's row, and whether its pieces show: while something is
    /// searched for, always.
    fn group(&mut self, ui: &Ui, sort: Sort, count: usize) -> bool {
        let open = !self.typed.trim().is_empty() || !self.folded.contains(&sort);
        let words = sort.words().1;
        let hit = Row::new(&format!("hud-{words}"), words).icon(icon(sort)).note(&count.to_string()).tree(0, Some(open)).does("Folds and opens the group").show(ui);
        if (hit.fold.is_some_and(|to| to != open) || hit.clicked) && !self.folded.remove(&sort) {
            self.folded.insert(sort);
        }
        open
    }
}

/// Piece `n`, scrolled to when it was picked elsewhere (`go`).
fn row(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, n: usize, go: bool) {
    let ui = cx.ui;
    let piece = &f.pieces[n];
    let on = f.picked == Some(n);
    let note = match (piece.drawn, piece.changed) {
        (_, true) => "changed",
        (false, _) => "not drawn",
        _ => "",
    };
    let does = piece.notes.first().map_or("A press picks it, a double click goes to its values", String::as_str);
    let id = format!("hud-piece-{}", piece.id);
    let hit = Row::new(&id, &piece.name).icon(icon(piece.sort)).tree(1, None).note(note).selected(on, cx.focused).dim(!piece.drawn).does(does).show(ui);
    if on && go && !ui.is_item_visible() {
        ui.set_scroll_here_y(0.5);
    }
    if hit.clicked && !on {
        desk.pick(cx, f, Some(n));
    }
    if hit.opened {
        desk.type_it = true;
        cx.show_pane("properties");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_is_found_by_its_name_its_words_and_its_place() {
        let piece = Piece {
            id: "text:4".into(),
            name: "rounds_total".into(),
            sort: Sort::Text,
            at: [0.0; 4],
            drawn: true,
            changed: false,
            stays: None,
            keeps: None,
            held: None,
            anchor: hud_edit::shapes::Anchor::Centre,
            text: Some("108".into()),
            notes: Vec::new(),
        };
        for typed in ["", "Rounds", " 108 ", "text:4"] {
            assert!(fits(&piece, typed), "{typed}");
        }
        assert!(!fits(&piece, "shield"));
    }
}
