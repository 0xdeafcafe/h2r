//! Block-out mode's kind in Find placements (docs/apps/studio/blockout.md, "The
//! block-out tools"): the package's brushes under one **Block-out** header,
//! beside Volumes and AI and objectives. The
//! header is the type, so a row carries no type chip: its name and its size.
//!
//! A click picks the brush (`Blockout::selected`, the pick the World makes),
//! and the pick is a hop to its bench (`app::frame::sync`). The picture, the
//! grid, the gauges and the handles are `viewport/blockout.rs`; the brush's
//! settings are the bench, `ui/frame/brush_lens.rs`; the grid size is in the
//! World's Show popover (`ui/layers.rs`).

use dear_imgui_rs::{Condition, Ui};

use super::outliner;
use crate::app::blockout::Blockout;
use crate::theme::icon;

/// A brush's row: its id and its size in block-out units.
pub(crate) fn caption(id: &str, size: [u16; 3]) -> String {
    format!("{id}  {}x{}x{} u", size[0], size[1], size[2])
}

/// The brushes that show under `filter`, by index in the document.
pub(crate) fn shown(b: &Blockout, filter: &str) -> Vec<usize> {
    let Some(doc) = b.doc().filter(|_| b.on) else { return Vec::new() };
    (0..doc.brushes.len())
        .filter(|&i| {
            let brush = &doc.brushes[i];
            let row = caption(&brush.id, brush.size);
            if let Some(group) = &brush.group {
                outliner::matches(filter, "Block-out", &format!("{group} {row}"), i)
            } else {
                outliner::matches(filter, "Block-out", &row, i)
            }
        })
        .collect()
}

/// The Block-out kind: a header that opens to the brushes. `pick` is the
/// brush a click chose. Nothing is drawn while the mode is off.
pub(crate) fn outline(ui: &Ui, b: &Blockout, filter: &str, revealed: &mut Option<String>, pick: &mut Option<String>) {
    let Some(doc) = b.doc().filter(|_| b.on) else { return };
    let rows = shown(b, filter);
    if !filter.is_empty() && rows.is_empty() {
        return;
    }
    let total = doc.brushes.len();
    let count = if filter.is_empty() { total.to_string() } else { format!("{} of {total}", rows.len()) };
    let reveal = b.selected.is_some() && b.selected != *revealed;
    *revealed = b.selected.clone();
    let mut node = ui
        .tree_node_config("block-blockout")
        .label(format!("{}  Block-out  ({count})", icon::BOX))
        .span_avail_width(true);
    if !filter.is_empty() || reveal {
        node = node.opened(true, Condition::Always);
    }
    let Some(_node) = node.push() else { return };
    let row = |i: usize, pick: &mut Option<String>| {
        let brush = &doc.brushes[i];
        let selected = b.selected.as_deref() == Some(brush.id.as_str());
        let clicked = ui
            .selectable_config(format!("{}###brush-{}", caption(&brush.id, brush.size), brush.id))
            .selected(selected)
            .build();
        if reveal && selected {
            ui.set_scroll_here_y(0.5);
        }
        if clicked {
            *pick = Some(brush.id.clone());
        }
    };
    let (alone, grouped) = split_groups(doc, &rows);
    for i in alone {
        row(i, pick);
    }
    // A group is a node of its own: its header picks the group (as picking any
    // member does), and it opens to the members.
    for (name, members) in grouped {
        let holds_pick = b.selected.as_deref().is_some_and(|s| members.iter().any(|&i| doc.brushes[i].id == s));
        let mut node = ui
            .tree_node_config(format!("block-group-{name}"))
            .label(format!("{name}  ({})", members.len()))
            .open_on_arrow(true)
            .selected(holds_pick)
            .span_avail_width(true);
        if !filter.is_empty() || (reveal && holds_pick) {
            node = node.opened(true, Condition::Always);
        }
        let open = node.push();
        if ui.is_item_clicked() && !ui.is_item_toggled_open() {
            *pick = members.first().map(|&i| doc.brushes[i].id.clone());
        }
        if open.is_some() {
            for i in members {
                row(i, pick);
            }
        }
    }
}

/// The shown brushes split into those in no group and, in the order each
/// group first shows, the groups with their brushes.
pub(crate) fn split_groups(doc: &blockout_build::Document, rows: &[usize]) -> (Vec<usize>, Vec<(String, Vec<usize>)>) {
    let mut alone = Vec::new();
    let mut grouped: Vec<(String, Vec<usize>)> = Vec::new();
    for &i in rows {
        match &doc.brushes[i].group {
            None => alone.push(i),
            Some(g) => match grouped.iter_mut().find(|(n, _)| n == g) {
                Some((_, m)) => m.push(i),
                None => grouped.push((g.clone(), vec![i])),
            },
        }
    }
    (alone, grouped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode() -> Blockout {
        let doc = blockout_build::Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: floor, shape: floor_plate, size: [1000, 1000, 16], at: [-5, -5, -0.16]}\n  - {id: ramp, kind: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0]}\n",
        )
        .unwrap();
        let mut b = Blockout::default();
        b.open_in_memory("yard", doc, None);
        b
    }

    #[test]
    fn the_outline_lists_the_brushes_with_no_type_chip() {
        let b = mode();
        assert_eq!(shown(&b, ""), vec![0, 1]);
        assert_eq!(caption("ramp", [512, 256, 128]), "ramp  512x256x128 u");
        // The header names the type, so a filter on a brush's name finds it and
        // the header's own name finds every brush.
        assert_eq!(shown(&b, "ramp"), vec![1]);
        assert_eq!(shown(&b, "block-out"), vec![0, 1]);
        assert!(shown(&b, "nothing").is_empty());
    }

    #[test]
    fn grouped_brushes_are_nodes_in_the_order_each_group_first_shows() {
        let doc = blockout_build::Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: a, shape: block, size: [64, 64, 64], at: [0, 0, 0], group: red}\n  - {id: b, shape: block, size: [64, 64, 64], at: [1, 0, 0]}\n  - {id: c, shape: block, size: [64, 64, 64], at: [2, 0, 0], group: blue}\n  - {id: d, shape: block, size: [64, 64, 64], at: [3, 0, 0], group: red}\n",
        )
        .unwrap();
        let (alone, grouped) = split_groups(&doc, &(0..4).collect::<Vec<usize>>());
        assert_eq!(alone, vec![1]);
        assert_eq!(grouped, vec![("red".to_owned(), vec![0, 3]), ("blue".to_owned(), vec![2])]);
        // A filter that hides a member leaves it out of its group's node.
        let (alone, grouped) = split_groups(&doc, &[3]);
        assert!(alone.is_empty());
        assert_eq!(grouped, vec![("red".to_owned(), vec![3])]);
    }

    #[test]
    fn the_kind_is_only_there_while_the_mode_is_on() {
        let mut b = mode();
        b.on = false;
        assert!(shown(&b, "").is_empty());
    }
}
