//! The pieces: by kind and in the order they are drawn, or by what covers
//! what, the front one first (docs/apps/studio/design/hud-ui.md, "Layers").

use std::collections::BTreeSet;

use dear_imgui_rs::{StyleVar, Ui};

use super::{Desk, Facts};
use crate::app::Action;
use crate::app::menus::MenusAction;
use crate::app::menus::layers::Stack;
use crate::app::pieces::{Piece, Sort};
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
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

const BY: [(&str, &str); 2] = [("Kinds", "Lists the pieces by what they are"), ("Layers", "Lists them by what covers what, the front one first")];
/// The most pieces a tooltip names.
const NAMED: usize = 4;

/// The names of the pieces `all`, the last first: nearest to the one asked of.
fn names(pieces: &[Piece], all: &[usize]) -> String {
    let some = all.iter().rev().take(NAMED).map(|n| pieces[*n].name.as_str()).collect::<Vec<_>>().join(", ");
    if all.len() > NAMED { format!("{some} and {} more", all.len() - NAMED) } else { some }
}

/// What piece `n` lies over and under, in words.
pub(super) fn covers(pieces: &[Piece], stack: &Stack, n: usize) -> String {
    let Some(level) = stack.level[n] else { return "It is not drawn at this state".to_owned() };
    let mut out = format!("Layer {} of {}", level + 1, stack.sheets);
    if !stack.over[n].is_empty() {
        out += &format!(". Over {}", names(pieces, &stack.over[n]));
    }
    if !stack.under[n].is_empty() {
        // The lowest of those over it lies on it.
        let under: Vec<usize> = stack.under[n].iter().rev().copied().collect();
        out += &format!(". Under {}", names(pieces, &under));
    }
    out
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
        let picked = f.piece().filter(|p| self.at.as_ref() != Some(&p.id));
        if let Some(piece) = picked {
            self.folded.remove(&piece.sort);
            if !fits(piece, &self.typed) {
                self.typed.clear();
            }
        }
        search(ui, "hud-find", Tip::new("Search the pieces", "Shows only the pieces with these words"), "Search the pieces", &mut self.typed, room[0]);
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, y + space::ICON]);
        let layers = cx.app.menus.by_layer;
        if let Some(n) = tabs::switch(ui, "hud-pieces-by", &BY, usize::from(layers)) {
            cx.actions.push(Action::Menus(MenusAction::ByLayer(n == 1)));
        }
        let head = size::SEARCH + size::TOOL + 2.0 * space::ICON;
        ui.set_cursor_screen_pos([x, y + size::TOOL + 2.0 * space::ICON]);
        let h = (room[1] - head - space::ICON).max(size::ROW);
        scroll(ui, "##hud-pieces", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let go = picked.is_some();
            let mut shown = 0;
            let stack = if layers { cx.app.menus_stack(&f.front) } else { None };
            if let Some(stack) = &stack {
                for n in (0..f.pieces.len()).rev().filter(|n| fits(&f.pieces[*n], &self.typed)) {
                    let over = stack.over[n].len();
                    let note = if over == 0 { String::new() } else { format!("over {over}") };
                    row(cx, f, desk, n, go, Some((&note, &covers(&f.pieces, stack, n))));
                    shown += 1;
                }
            }
            for sort in Sort::ALL.into_iter().filter(|_| stack.is_none()) {
                let rows: Vec<usize> = (0..f.pieces.len()).filter(|n| f.pieces[*n].sort == sort && fits(&f.pieces[*n], &self.typed)).collect();
                shown += rows.len();
                if rows.is_empty() || !self.group(ui, sort, rows.len()) {
                    continue;
                }
                for n in rows {
                    row(cx, f, desk, n, go, None);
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

/// Piece `n`, scrolled to when it was picked elsewhere (`go`). Among the
/// layers it has a note and a line of its own.
fn row(cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, n: usize, go: bool, layer: Option<(&str, &str)>) {
    let ui = cx.ui;
    let piece = &f.pieces[n];
    let on = f.picked == Some(n);
    let note = match (piece.drawn, piece.changed) {
        (true, _) if layer.is_some() => layer.unwrap_or_default().0,
        (_, true) => "changed",
        (false, _) => "not drawn",
        _ => "",
    };
    let does = layer.map_or_else(|| piece.notes.first().map_or("A press picks it, a double click goes to its values", String::as_str), |(_, does)| does);
    let id = format!("hud-piece-{}", piece.id);
    let hit = Row::new(&id, &piece.name).icon(icon(piece.sort)).tree(usize::from(layer.is_none()), None).note(note).selected(on, cx.focused).dim(!piece.drawn).does(does).show(ui);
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

    fn named(name: &str) -> Piece {
        Piece {
            id: "text:4".into(),
            name: name.into(),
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
            part: None,
        }
    }

    #[test]
    fn a_piece_says_what_it_covers_and_what_covers_it() {
        let pieces = ["back", "bar", "word"].map(named);
        let stack = Stack::of(&[(0.0, 9.0), (1.0, 8.0), (2.0, 7.0)].map(|(a, b)| Piece { id: a.to_string(), at: [a, a, b, b], ..named("") }), &Default::default());
        assert_eq!(covers(&pieces, &stack, 1), "Layer 2 of 3. Over back. Under word");
        assert_eq!(covers(&pieces, &stack, 0), "Layer 1 of 3. Under bar, word", "the one that lies on it first");
    }

    #[test]
    fn a_piece_is_found_by_its_name_its_words_and_its_place() {
        let piece = named("rounds_total");
        for typed in ["", "Rounds", " 108 ", "text:4"] {
            assert!(fits(&piece, typed), "{typed}");
        }
        assert!(!fits(&piece, "shield"));
    }
}
