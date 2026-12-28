//! His bones as a tree, in the Bones pane, with how many keys each has.
//! What is picked here is picked in the picture and on the timeline too.

use std::collections::BTreeSet;

use dear_imgui_rs::StyleVar;

use super::super::model::parts::tools;
use super::picture::View;
use super::{act, doc_of};
use crate::app::anim::bench::{Act, Showing};
use crate::app::anim::sheet::key_frames;
use crate::app::anim::{NodeFilter, parent_of, skeleton_rows};
use crate::app::frame::plural;
use crate::app::shortcuts::Command;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::Cx;

const SHOWN: [(&str, &str); 3] = [("All", "Every bone he has"), ("Moved", "Only the bones the clip moves"), ("Keyed", "Only the bones with a key")];
const FILTERS: [NodeFilter; 3] = [NodeFilter::All, NodeFilter::Moving, NodeFilter::Keyed];

#[derive(Default)]
pub(super) struct Bones {
    typed: String,
    /// Which of [`SHOWN`].
    shown: usize,
    /// The bones whose own are folded away.
    folded: BTreeSet<usize>,
    /// The bone the tree last went to.
    here: Option<usize>,
}

impl Bones {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, view: &View) {
        let (ui, room) = (cx.ui, cx.room);
        tools(ui, || {
            let app = &mut *cx.app;
            let shown = &mut app.anim.bench.hands.bones;
            if Tool::new("bones-show", Icon::Show, "Bones", "Shows his bones over him").key(Bound::Panel("Show his bones, or not")).switch(*shown).show(ui) {
                *shown = !*shown;
            }
            bar::next(ui);
            let does = "Gives the other side what the bones picked have here, or swaps the sides of the whole clip with none picked";
            if Tool::new("bones-mirror", Icon::Mirror, "Mirror it", does).key(Bound::Panel("Mirror what is picked, or the whole clip")).off(super::no_mirror(app, s)).show(ui) {
                act(app, &Act::Mirror {});
            }
            bar::next(ui);
            let hold = &mut app.anim.bench.hands.hold;
            if Tool::new("bones-hold", Icon::Lock, "Hold", "A hand or a foot is dragged where it should be, and the limb follows").key(Bound::Panel("Move a hand or a foot with its limb, or alone")).switch(*hold).show(ui) {
                *hold = !*hold;
            }
            bar::gap(ui);
            if let Some(n) = tabs::switch(ui, "bones-shown", &SHOWN, self.shown) {
                self.shown = n;
            }
        });
        crate::ui::kit::layout::pane_search(ui, room[0], |area| {
            let key = Bound::Shell(Command::SearchLeft);
            let hint = format!("Search bones ({})", key.chord());
            search(ui, "bones-find", Tip::new("Search the bones", "Shows only the bones with these words, and what they hang from").key(key), &hint, &mut self.typed, area.width())
        });

        let h = (room[1] - size::PANE_TOOLS - size::PANE_SEARCH - space::ICON).max(size::ROW);
        let lead = cx.app.anim.bench.lead;
        let Some(doc) = doc_of(cx.app, s) else {
            feedback::empty(ui, "clip-bones-off", Icon::Bone, "It has no keys to change", s.why.as_deref().unwrap_or_default(), None, [room[0], h]);
            return;
        };
        let nodes = doc.nodes();
        let go = lead.filter(|_| self.here != lead);
        self.here = lead;
        // What the bone hangs from opens, so that it can be seen.
        let mut above = go.and_then(|n| parent_of(nodes, n));
        for _ in 0..nodes.len() {
            let Some(n) = above else { break };
            self.folded.remove(&n);
            above = parent_of(nodes, n);
        }
        let all = self.shown == 0 && self.typed.trim().is_empty();
        let rows = skeleton_rows(doc, &self.typed, FILTERS[self.shown], &self.folded);
        let count = plural(nodes.len(), "bone", "bones");
        let notes: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(n, row)| match key_frames(doc, row.node).len() {
                _ if row.hidden > 0 => format!("{} more", row.hidden),
                0 if n == 0 => count.clone(),
                0 => String::new(),
                keys => keys.to_string(),
            })
            .collect();
        scroll(ui, "##clip-bones", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            for (row, note) in rows.iter().zip(&notes) {
                let app = &mut *cx.app;
                let on = app.anim.bench.bones.contains(&row.node);
                let open = row.children.then(|| !all || !self.folded.contains(&row.node));
                let id = format!("clip-bone-{}", row.node);
                let hit = Row::new(&id, &row.label)
                    .icon(Icon::Bone)
                    .note(note)
                    .tree(row.depth, open)
                    .selected(on, cx.focused)
                    .dim(!row.matched)
                    .does("A press picks the bone, with Shift as well as the others, and a double click goes to it. The number is how many keys it has")
                    .show(ui);
                if go == Some(row.node) {
                    ui.set_scroll_here_y(0.5);
                }
                let more = ui.io().key_shift() || ui.io().key_super() || ui.io().key_ctrl();
                if hit.clicked {
                    if more { app.anim.bench.also_bone(row.node) } else { app.anim.bench.pick_bone(Some(row.node)) }
                    self.here = app.anim.bench.lead;
                }
                if hit.opened {
                    app.anim.bench.pick_bone(Some(row.node));
                    self.here = Some(row.node);
                    view.fit(app);
                }
                if hit.at.asks_menu(ui) && !app.anim.bench.bones.contains(&row.node) {
                    // The menu is about the bone it was opened on.
                    app.anim.bench.pick_bone(Some(row.node));
                    self.here = Some(row.node);
                }
                if let Some(_menu) = menu::context(ui, &id, &hit.at) {
                    super::menus::bone(ui, app, s);
                }
                match hit.fold.filter(|_| all) {
                    Some(true) => {
                        self.folded.remove(&row.node);
                    }
                    Some(false) => {
                        self.folded.insert(row.node);
                    }
                    None => {}
                }
            }
            if rows.is_empty() {
                let (words, hint) = match (self.typed.trim().is_empty(), self.shown) {
                    (false, _) => ("No bone by that name", "Search for part of its name"),
                    (_, 1) => ("No bone moves", "A bone moves once it has two keys that differ"),
                    _ => ("Nothing is keyed", "K keys the whole body at the playhead"),
                };
                feedback::empty(ui, "clip-bones-none", Icon::Bone, words, hint, None, [room[0], 5.0 * size::ROW]);
            }
        });
    }
}
