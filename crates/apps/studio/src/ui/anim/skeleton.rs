//! The Animation window's skeleton: the document's nodes as a tree, found
//! by name or `#index`, narrowed to keyed or moving nodes, branches
//! folded. The timeline lists the same rows, so a search narrows both
//! (`app::anim::skeleton_rows`, shared with `anim.nodes`).

use std::collections::BTreeSet;

use anim_edit::AnimDoc;
use dear_imgui_rs::Ui;
use tags::anim_keys::Kind;

use crate::app::anim::{NodeFilter, SkeletonRow, parent_of, skeleton_rows};
use crate::theme::{self, Density, TreeRow};
use crate::ui::controls;

/// The indent a tree row takes a level, and its chevron's gutter
/// (`theme::tree_row`).
const INDENT: f32 = 16.0;
const GUTTER: f32 = 8.0;

#[derive(Default)]
pub(crate) struct Skeleton {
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

    /// The search, filter and tree in the available height, laid out for a
    /// narrow column (about 200 pt) beside the view: the search across the
    /// column, the filter tabs with their counts where they fit, compact
    /// rows whose indent stops before the labels are squeezed out, and a
    /// footer with the count and, while narrowed, Show all. The node
    /// clicked.
    pub fn panel(
        &mut self,
        ui: &Ui,
        doc: &AnimDoc,
        rows: &[SkeletonRow],
        selected: usize,
    ) -> Option<usize> {
        let width = ui.content_region_avail()[0];
        theme::search(
            ui,
            "anim-skeleton-search",
            "Find a node or #index",
            &mut self.query,
            width,
        );
        let counts = filter_counts(doc);
        let counted: Vec<String> = ["All", "Keyed", "Moving"]
            .iter()
            .zip(counts)
            .map(|(l, n)| format!("{l} {n}"))
            .collect();
        let plain = ["All", "Keyed", "Moving"];
        let labels: Vec<&str> = if controls::segmented_width(ui, &counted) <= width {
            counted.iter().map(String::as_str).collect()
        } else {
            plain.to_vec()
        };
        let on = NodeFilter::ALL
            .iter()
            .position(|f| *f == self.filter)
            .unwrap_or(0);
        if let Some(pick) = controls::segmented(ui, &labels, "anim-skeleton-filter", on) {
            self.filter = NodeFilter::ALL[pick];
        }
        let narrowed = !self.query.trim().is_empty() || self.filter != NodeFilter::All;
        let mut picked = None;
        let spacing = ui.clone_style().item_spacing()[1];
        let footer = theme::control_h() + spacing;
        let list_h = (ui.content_region_avail()[1] - footer).max(theme::row_h() * 3.0);
        crate::theme::fixed_pane(ui, "##anim-skeleton", [0.0, list_h], || {
            let _compact = theme::density(ui, Density::Compact);
            if rows.is_empty() {
                ui.text_disabled("No node matches");
                return;
            }
            let bring = self.shown != Some(selected);
            let row_w = ui.content_region_avail()[0];
            let deepest = max_depth(row_w);
            // One row to the next, and the last row's foot, in the list's
            // unscrolled terms (`cursor_pos`), for the whole-row end below.
            let (mut step, mut foot) = (0.0f32, 0.0f32);
            for row in rows {
                let x = ui.cursor_screen_pos()[0];
                let depth = row.depth.min(deepest);
                let label_room = row_w - GUTTER - depth as f32 * INDENT - 20.0 - 8.0;
                let trailing = key_summary(row.keys).map(|full| {
                    let fits = label_room - ui.calc_text_size(&full)[0] - 8.0 >= MIN_LABEL;
                    if fits {
                        full
                    } else {
                        row.keys.iter().sum::<usize>().to_string()
                    }
                });
                let open =
                    (row.children && !narrowed).then(|| !self.collapsed.contains(&row.node));
                // An ancestor listed only for a match below reads faint.
                let faint = (!row.matched).then(|| theme::tree_label_ink(theme::FAINT));
                let row_top = ui.cursor_pos()[1];
                let clicked = theme::tree_row(
                    ui,
                    &format!("anim-node-{}", row.node),
                    TreeRow {
                        depth,
                        open,
                        selected: row.node == selected,
                        icon: None,
                        label: &row.label,
                        note: None,
                        trailing: trailing.as_deref(),
                    },
                );
                drop(faint);
                ui.set_item_tooltip(row_tip(row, depth < row.depth));
                // A row's hit box reaches over the spacing to the next
                // (`theme::row_press_box`): its foot is the next row's top.
                step = ui.cursor_pos()[1] - row_top;
                foot = row_top + step;
                if row.node == selected && bring {
                    // The rows' start in the same (unscrolled) terms as `row_top`:
                    // `cursor_start_pos` is already moved by the scroll.
                    let start = ui.cursor_start_pos()[1] + ui.scroll_y();
                    ui.set_scroll_y(centred_scroll(row_top, step, start, ui.window_size()[1]));
                }
                if clicked {
                    let mouse = ui.io().mouse_pos()[0];
                    if open.is_some() && on_chevron(mouse, x, depth) {
                        if !self.collapsed.remove(&row.node) {
                            self.collapsed.insert(row.node);
                        }
                    } else {
                        picked = Some(row.node);
                    }
                }
            }
            // Scrolled to its end, the list still starts on a whole row:
            // its content runs on to make the furthest scroll a whole
            // number of rows.
            let start = ui.cursor_start_pos()[1] + ui.scroll_y();
            let extra = whole_row_end(foot, start, ui.window_size()[1], step);
            if extra > 0.0 {
                ui.set_cursor_pos([ui.cursor_pos()[0], foot + extra - 1.0]);
                ui.dummy([1.0, 1.0]);
            }
        });
        self.shown = Some(picked.unwrap_or(selected));
        let count = if narrowed {
            let matched = rows.iter().filter(|r| r.matched).count();
            format!("{matched} of {} nodes", doc.nodes().len())
        } else {
            format!("{} nodes", doc.nodes().len())
        };
        let left = ui.cursor_pos()[0];
        ui.align_text_to_frame_padding();
        ui.text_colored(theme::FAINT, count);
        if narrowed {
            let text = "Show all";
            let w = ui.calc_text_size(text)[0] + 2.0 * theme::space().bar_control_pad;
            ui.same_line_with_pos(left + width - w);
            if controls::ghost(ui, text, "anim-skeleton-show-all") {
                self.query.clear();
                self.filter = NodeFilter::All;
            }
            ui.set_item_tooltip("Clear the search and filter");
        }
        picked
    }
}

/// The scroll that brings a row at `top` (`step` from one row to the
/// next, the list starting at `start`) to the middle of a `visible` tall
/// list, rounded to a whole row so the top row shows whole.
pub(super) fn centred_scroll(top: f32, step: f32, start: f32, visible: f32) -> f32 {
    if step <= 0.0 {
        return 0.0;
    }
    let rows = ((top - start - (visible - step) * 0.5) / step).round().max(0.0);
    rows * step
}

/// How far past its last row's `foot` a list's content runs so that its
/// furthest scroll is a whole number of rows (`step` apart, from `start`,
/// the window padding above and below), and the top row shows whole there
/// too. Dear ImGui's furthest scroll is the content less the `visible`
/// height; 0 for a list that does not scroll.
pub(super) fn whole_row_end(foot: f32, start: f32, visible: f32, step: f32) -> f32 {
    let furthest = foot + start - visible;
    if step <= 0.0 || furthest <= 0.0 {
        return 0.0;
    }
    let short = step - furthest.rem_euclid(step);
    if short < 0.5 || step - short < 0.5 { 0.0 } else { short }
}

/// The narrowest a row's label gets before its indent stops growing.
const MIN_LABEL: f32 = 64.0;

/// The deepest indent a row of `width` points takes, leaving its label
/// `MIN_LABEL` points: a deep skeleton in a narrow column keeps its names
/// readable, and the tooltip carries the true depth.
pub(super) fn max_depth(width: f32) -> usize {
    ((width - GUTTER - 20.0 - 8.0 - MIN_LABEL) / INDENT)
        .floor()
        .max(1.0) as usize
}

/// How many nodes each filter keeps: all, keyed (a key on any channel),
/// moving (a channel with two keys or more), as `app::anim`'s filter.
pub(super) fn filter_counts(doc: &AnimDoc) -> [usize; 3] {
    let mut counts = [doc.nodes().len(), 0, 0];
    for node in 0..doc.nodes().len() {
        let keys = Kind::ALL.map(|k| doc.keys(node, k).len());
        counts[1] += usize::from(keys.iter().any(|&n| n > 0));
        counts[2] += usize::from(keys.iter().any(|&n| n > 1));
    }
    counts
}

/// A row's tooltip: its name and index, its keys a channel, and why it is
/// listed or drawn shallower than it is.
pub(super) fn row_tip(row: &SkeletonRow, capped: bool) -> String {
    let mut tip = format!("{}  #{}", row.label, row.node);
    let keys: Vec<String> = ["Rotation", "Translation", "Scale"]
        .iter()
        .zip(row.keys)
        .filter(|(_, n)| *n > 0)
        .map(|(c, n)| format!("{c} {n}"))
        .collect();
    tip.push('\n');
    if keys.is_empty() {
        tip.push_str("No keys");
    } else {
        tip.push_str(&format!("Keys: {}", keys.join(" · ")));
    }
    if capped {
        tip.push_str(&format!("\nDepth {}", row.depth));
    }
    if !row.matched {
        tip.push_str("\nListed for a match below it");
    }
    tip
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
    fn a_revealed_row_scrolls_to_the_middle_on_a_whole_row() {
        // Rows 24 apart from 8, a list 130 tall: row 10 (top 248).
        let s = centred_scroll(248.0, 24.0, 8.0, 130.0);
        assert_eq!(s % 24.0, 0.0, "the top row shows whole");
        let shown = 248.0 - s;
        assert!(shown > 8.0 && shown + 24.0 <= 130.0, "row 10 shows, at {shown}");
        assert_eq!(centred_scroll(32.0, 24.0, 8.0, 130.0), 0.0, "a row near the top needs no scroll");
    }

    #[test]
    fn a_list_scrolled_to_its_end_starts_on_a_whole_row() {
        // 33 rows 24 apart from 0, a list 300 tall: the furthest scroll
        // (792 - 300 = 492) is 12 short of 21 whole rows (504).
        let extra = whole_row_end(792.0, 0.0, 300.0, 24.0);
        assert_eq!(extra, 12.0);
        assert_eq!((792.0 + extra - 300.0) % 24.0, 0.0);
        // With padding above and below it counts twice.
        assert_eq!((780.0 + whole_row_end(780.0, 6.0, 300.0, 24.0) + 6.0 - 300.0) % 24.0, 0.0);
        assert_eq!(whole_row_end(504.0, 0.0, 600.0, 24.0), 0.0, "a list that does not scroll");
        assert_eq!(whole_row_end(780.0, 0.0, 300.0, 24.0), 0.0, "already whole");
    }

    #[test]
    fn a_200_point_column_keeps_labels_readable() {
        // 200 pt less the window padding and the scrollbar.
        let deepest = max_depth(172.0);
        let label = 172.0 - GUTTER - deepest as f32 * INDENT - 28.0;
        assert!(label >= MIN_LABEL, "{deepest} levels leave {label}");
        assert!(deepest >= 4, "a vehicle's suspension reads as a tree");
        assert_eq!(max_depth(40.0), 1, "an indent is kept however narrow");
    }

    #[test]
    fn filter_counts_match_the_filters() {
        let mut doc = AnimDoc::new(
            "invented".to_owned(),
            4,
            vec![
                Node {
                    name: Some("root".into()),
                    parent: -1,
                },
                Node {
                    name: Some("arm".into()),
                    parent: 0,
                },
                Node {
                    name: Some("hand".into()),
                    parent: 1,
                },
            ],
        )
        .unwrap();
        let q = [0.0, 0.0, 0.0, 1.0];
        doc.set_key(1, Kind::Rotation, 0, q, None).unwrap();
        doc.set_key(2, Kind::Translation, 0, [0.0; 4], None)
            .unwrap();
        doc.set_key(2, Kind::Translation, 3, [1.0, 0.0, 0.0, 0.0], None)
            .unwrap();
        assert_eq!(filter_counts(&doc), [3, 2, 1]);
        for (filter, n) in NodeFilter::ALL.into_iter().zip(filter_counts(&doc)) {
            let rows = skeleton_rows(&doc, "", filter, &BTreeSet::new());
            assert_eq!(rows.iter().filter(|r| r.matched).count(), n, "{filter:?}");
        }
    }

    #[test]
    fn a_row_tip_names_keys_depth_and_why_it_is_listed() {
        let row = SkeletonRow {
            node: 4,
            depth: 9,
            label: "lb_tire".into(),
            children: false,
            keys: [2, 0, 1],
            matched: false,
        };
        let tip = row_tip(&row, true);
        assert!(
            tip.starts_with("lb_tire  #4\nKeys: Rotation 2 · Scale 1"),
            "{tip}"
        );
        assert!(tip.contains("Depth 9"));
        assert!(tip.contains("match below"));
        let plain = row_tip(
            &SkeletonRow {
                keys: [0; 3],
                matched: true,
                ..row
            },
            false,
        );
        assert_eq!(plain, "lb_tire  #4\nNo keys");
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
