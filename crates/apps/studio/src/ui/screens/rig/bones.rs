//! The skeleton as a tree, in the Bones pane. A bone picked here is picked
//! in the picture too, and the tree goes to one picked there.

use std::collections::BTreeSet;

use dear_imgui_rs::StyleVar;

use super::super::model::parts::tools;
use super::bench::Making;
use super::picture::View;
use super::{Hand, matching, may_stay, mirror, posed, stay, stays};
use crate::app::anim::{NodeFilter, parent_of, rest_value, skeleton_rows, skeleton_rows_for};
use crate::app::frame::plural;
use crate::app::pose::{Character, RigBench};
use crate::app::shortcuts::Command;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, feedback, tabs};
use crate::ui::shell::Cx;

const SHOWN: [(&str, &str); 3] = [
    ("All", "Every bone he has"),
    ("Moved", "Only the bones that are not at rest at this frame"),
    ("Keyed", "Only the bones that have keys"),
];

#[derive(Default)]
pub(super) struct Bones {
    typed: String,
    shown: usize,
    /// The bones whose own are folded away.
    folded: BTreeSet<usize>,
    /// The bone last picked in the tree, which is in view already.
    here: Option<usize>,
}

impl Bones {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, c: &Character, hand: &mut Hand, view: &View, making: &mut Making) {
        let ui = cx.ui;
        let room = cx.room;
        let bench = cx.app.pose.bench;
        let (poses, changes) = (bench == RigBench::Pose, bench == RigBench::Bones);
        tools(ui, || {
            if changes {
                making.add_tool(cx, c, "bones-add");
                bar::next(ui);
                making.remove_tool(cx, c, "bones-remove");
            } else {
                let app = &mut *cx.app;
                if Tool::new("bones-show", Icon::Show, "Bones", "Shows his bones over him").key(Bound::Own("H")).switch(!app.pose.bones_hidden).show(ui) {
                    app.pose.bones_hidden = !app.pose.bones_hidden;
                }
                if poses {
                    bar::next(ui);
                    if Tool::new("bones-mirror", Icon::Mirror, "Mirror it", "Gives the other side the same as the bone picked, or swaps the sides when none is").key(Bound::Own("M")).show(ui) {
                        mirror(app, false);
                    }
                    bar::next(ui);
                    let end = may_stay(app);
                    let kept = end.is_ok_and(|end| stays(app, end));
                    let does = "The hand or foot picked stays where it is while the rest of him moves";
                    if Tool::new("bones-stay", Icon::Lock, "Stay", does).key(Bound::Own("P")).switch(kept).off(end.err()).show(ui) {
                        stay(app);
                    }
                }
            }
            bar::gap(ui);
            if let Some(n) = tabs::switch(ui, "bones-shown", &SHOWN, self.shown) {
                self.shown = n;
            }
        });
        crate::ui::kit::layout::pane_search(ui, room[0], |area| {
            let key = Bound::Shell(Command::SearchLeft);
            let hint = format!("Search bones ({})", key.chord());
            search(ui, "bones-find", Tip::new("Search the bones", "Shows only the bones with these words, and what they hang from").key(key), &hint, &mut self.typed, area.width());
        });

        let matched = (bench == RigBench::Match && self.shown != 0).then(|| cx.app.match_worked().ok()).flatten();
        let Ok(doc) = cx.app.anim_doc(c.doc) else { return };
        let nodes = doc.nodes();
        let go = std::mem::take(&mut hand.go).then_some(cx.app.pose.selected).flatten().filter(|n| self.here != Some(*n));
        if self.here != cx.app.pose.selected {
            self.here = None;
        }
        // What the bone hangs from opens, so that it can be seen.
        let mut above = go.and_then(|n| parent_of(nodes, n));
        for _ in 0..nodes.len() {
            let Some(n) = above else { break };
            self.folded.remove(&n);
            above = parent_of(nodes, n);
        }
        let rows = if self.shown == 0 {
            skeleton_rows(doc, &self.typed, NodeFilter::All, &self.folded)
        } else {
            let working = matched.as_ref().and_then(|worked| worked.made.as_ref().ok());
            let values = if bench == RigBench::Match { working.map(|made| &made.clip) } else { Some(doc) };
            let frame = if bench == RigBench::Match { cx.app.pose.matching.play.frame } else { 0.0 };
            let keyed = self.shown == 2;
            let rest = &c.rest;
            let shown = values.into_iter().flat_map(|clip| clip.channels().filter_map(move |(node, kind, _)| {
                if keyed {
                    return Some(node);
                }
                let value = clip.value_at(node, kind, frame)?;
                let rest = rest_value(kind, rest.get(node)?);
                (tags::anim_keys::distance(kind, rest, value) > 0.00001).then_some(node)
            })).collect();
            skeleton_rows_for(doc, &self.typed, &shown)
        };
        let count = plural(nodes.len(), "bone", "bones");
        let changed = match bench {
            RigBench::Pose => posed(cx.app, c),
            RigBench::Bones => making.new_bones(cx.app, c),
            RigBench::Match => BTreeSet::new(),
        };
        let folds = self.shown == 0 && self.typed.trim().is_empty();
        let h = (room[1] - size::PANE_TOOLS - size::PANE_SEARCH - space::ICON).max(size::ROW);
        scroll(ui, "##rig-bones", [room[0], h], || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            for (n, row) in rows.iter().enumerate() {
                let app = &mut *cx.app;
                let on = app.pose.selected == Some(row.node);
                let open = row.children.then(|| !folds || !self.folded.contains(&row.node));
                let kept = poses && stays(app, row.node);
                let hidden = (row.hidden > 0).then(|| format!("{} more", row.hidden));
                let note = hidden.as_deref().unwrap_or(if n == 0 { count.as_str() } else if kept { "stays" } else { "" });
                let id = format!("rig-bone-{}", row.node);
                let hit = Row::new(&id, &row.label)
                    .icon(Icon::Bone)
                    .note(note)
                    .tree(row.depth, open)
                    .selected(on, cx.focused)
                    .changed(changed.contains(&row.node))
                    .dim(!row.matched)
                    .does("A press picks the bone, a double click goes to it")
                    .show(ui);
                if bench == RigBench::Match {
                    matching::carry(ui, &hit.at, row.node, &row.label);
                }
                if on && go == Some(row.node) {
                    ui.set_scroll_here_y(0.5);
                }
                if hit.clicked || hit.opened {
                    self.here = Some(row.node);
                }
                if hit.clicked {
                    app.pose.selected = Some(row.node);
                }
                if hit.opened {
                    app.pose.selected = Some(row.node);
                    view.fit(app);
                }
                match hit.fold.filter(|_| folds) {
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
                    (_, 2) => ("No bones have keys", "Bones with a key appear here"),
                    _ => ("He is at rest", "The bones you turn and move are listed here"),
                };
                feedback::empty(ui, "rig-bones-none", Icon::Bone, words, hint, None, [room[0], 5.0 * size::ROW]);
            }
        });
    }
}
