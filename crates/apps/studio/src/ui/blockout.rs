//! Block-out mode's kind in the Outline (docs/apps/studio/blockout.md, "The
//! block-out tools"): the package's brushes under one **Block-out** header,
//! beside Volumes and AI and objectives, in the Outline's own shape. The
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
        .filter(|&i| outliner::matches(filter, "Block-out", &caption(&doc.brushes[i].id, doc.brushes[i].size), i))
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
    for i in rows {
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
    }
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
    fn the_kind_is_only_there_while_the_mode_is_on() {
        let mut b = mode();
        b.on = false;
        assert!(shown(&b, "").is_empty());
    }
}
