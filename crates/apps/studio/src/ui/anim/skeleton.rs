//! The Animation window's skeleton: the document's nodes as a tree, found
//! by name or `#index`, narrowed to keyed or moving nodes, branches
//! folded. The timeline lists the same rows, so a search narrows both
//! (`app::anim::skeleton_rows`, shared with `anim.nodes`).

use std::collections::BTreeSet;

use anim_edit::AnimDoc;
use dear_imgui_rs::Ui;

use crate::app::anim::{NodeFilter, SkeletonRow, parent_of, skeleton_rows};
use crate::theme::{self, TreeRow};
use crate::ui::controls;

/// The indent a tree row takes a level, and its chevron's gutter
/// (`theme::tree_row`).
const INDENT: f32 = 16.0;
const GUTTER: f32 = 8.0;

#[derive(Default)]
pub(super) struct Skeleton {
    pub query: String,
    pub filter: NodeFilter,
    pub collapsed: BTreeSet<usize>,
    /// The node the list last showed selected, to bring a selection made
    /// elsewhere (the viewport, a check) into view once.
    shown: Option<usize>,
}

impl Skeleton {
    pub fn rows(&self, doc: &AnimDoc) -> Vec<SkeletonRow> {
        skeleton_rows(doc, &self.query, self.filter, &self.collapsed)
    }

    /// Unfold every ancestor of `node`, so selecting it in the viewport
    /// shows its row.
    pub fn reveal(&mut self, doc: &AnimDoc, node: usize) {
        let nodes = doc.nodes();
        let mut at = parent_of(nodes, node);
        // A parent cycle ends after one pass over the skeleton.
        for _ in 0..nodes.len() {
            let Some(p) = at else { break };
            self.collapsed.remove(&p);
            at = parent_of(nodes, p);
        }
    }

    /// The search, filter and tree in `height` points; the node clicked.
    pub fn panel(
        &mut self,
        ui: &Ui,
        doc: &AnimDoc,
        rows: &[SkeletonRow],
        selected: usize,
        height: f32,
    ) -> Option<usize> {
        let width = ui.content_region_avail()[0];
        theme::search(
            ui,
            "anim-skeleton-search",
            "Find a node or #index",
            &mut self.query,
            width,
        );
        let labels = ["All", "Keyed", "Moving"];
        let on = NodeFilter::ALL
            .iter()
            .position(|f| *f == self.filter)
            .unwrap_or(0);
        if let Some(pick) = controls::segmented(ui, &labels, "anim-skeleton-filter", on) {
            self.filter = NodeFilter::ALL[pick];
        }
        let narrowed = !self.query.trim().is_empty() || self.filter != NodeFilter::All;
        let mut picked = None;
        let footer = ui.text_line_height_with_spacing();
        let list_h = (height - ui.cursor_pos()[1] - footer).max(theme::row_h() * 3.0);
        ui.child_window("##anim-skeleton")
            .size([0.0, list_h])
            .build(ui, || {
                if rows.is_empty() {
                    ui.text_disabled("No node matches");
                    return;
                }
                let bring = self.shown != Some(selected);
                for row in rows {
                    let x = ui.cursor_screen_pos()[0];
                    let trailing = key_summary(row.keys);
                    let open =
                        (row.children && !narrowed).then(|| !self.collapsed.contains(&row.node));
                    let note = (!row.matched).then_some("parent");
                    let clicked = theme::tree_row(
                        ui,
                        &format!("anim-node-{}", row.node),
                        TreeRow {
                            depth: row.depth,
                            open,
                            selected: row.node == selected,
                            icon: None,
                            label: &row.label,
                            note,
                            trailing: trailing.as_deref(),
                        },
                    );
                    if row.node == selected && bring {
                        ui.set_scroll_here_y(0.5);
                    }
                    if clicked {
                        let mouse = ui.io().mouse_pos()[0];
                        if open.is_some() && on_chevron(mouse, x, row.depth) {
                            if !self.collapsed.remove(&row.node) {
                                self.collapsed.insert(row.node);
                            }
                        } else {
                            picked = Some(row.node);
                        }
                    }
                }
            });
        self.shown = Some(picked.unwrap_or(selected));
        let count = if narrowed {
            let matched = rows.iter().filter(|r| r.matched).count();
            format!("{matched} of {} nodes", doc.nodes().len())
        } else {
            format!("{} nodes", doc.nodes().len())
        };
        ui.text_disabled(count);
        picked
    }
}

/// Whether a click at `mouse_x` on a row drawn from `row_x` at `depth`
/// hit its chevron (the 16 pt gutter after the indent, with slack).
pub(super) fn on_chevron(mouse_x: f32, row_x: f32, depth: usize) -> bool {
    let gutter = row_x + GUTTER + depth as f32 * INDENT;
    (gutter - 4.0..gutter + INDENT + 4.0).contains(&mouse_x)
}

/// Keys per channel for the row's right edge: `R2 T1`, none when unkeyed.
pub(super) fn key_summary(keys: [usize; 3]) -> Option<String> {
    let parts: Vec<String> = ["R", "T", "S"]
        .iter()
        .zip(keys)
        .filter(|(_, n)| *n > 0)
        .map(|(c, n)| format!("{c}{n}"))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_edit::Node;

    #[test]
    fn the_key_summary_skips_unkeyed_channels() {
        assert_eq!(key_summary([0, 0, 0]), None);
        assert_eq!(key_summary([2, 0, 1]).as_deref(), Some("R2 S1"));
    }

    #[test]
    fn the_chevron_follows_the_indent() {
        assert!(on_chevron(10.0 + GUTTER + 4.0, 10.0, 0));
        assert!(
            !on_chevron(10.0 + GUTTER + 4.0, 10.0, 2),
            "a deeper row's chevron is further in"
        );
        assert!(on_chevron(10.0 + GUTTER + 2.0 * INDENT + 8.0, 10.0, 2));
        assert!(!on_chevron(200.0, 10.0, 0), "the label selects");
    }

    #[test]
    fn revealing_a_node_unfolds_its_ancestors_only() {
        let doc = AnimDoc::new(
            "invented".to_owned(),
            2,
            vec![
                Node {
                    name: Some("root".into()),
                    parent: -1,
                },
                Node {
                    name: Some("mid".into()),
                    parent: 0,
                },
                Node {
                    name: Some("tip".into()),
                    parent: 1,
                },
                Node {
                    name: Some("other".into()),
                    parent: 0,
                },
            ],
        )
        .unwrap();
        let mut skeleton = Skeleton {
            collapsed: BTreeSet::from([0, 1, 3]),
            ..Default::default()
        };
        assert_eq!(skeleton.rows(&doc).len(), 1);
        skeleton.reveal(&doc, 2);
        assert_eq!(skeleton.collapsed, BTreeSet::from([3]));
        let shown: Vec<_> = skeleton.rows(&doc).iter().map(|r| r.node).collect();
        assert_eq!(shown, [0, 1, 2, 3]);
    }
}
