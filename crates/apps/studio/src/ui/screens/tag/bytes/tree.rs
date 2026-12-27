//! The fields beside the bytes: the tag, then a row for each field with how
//! far in it is, a list's entries under it. A row picks its bytes, and a
//! double click goes to what it points at.

use std::collections::HashSet;

use dear_imgui_rs::{ListClipper, Ui};
use tags::registry::Kind;

use super::{Bytes, at};
use crate::app::byte_map::{self, ByteMap, NodeKind, Tone};
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App, tag_tree};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::size;
use crate::ui::tags::class;

/// The rows there are: every field whose own list and entry are open.
pub(super) fn visible(map: &ByteMap, open: &HashSet<usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < map.nodes.len() {
        out.push(i);
        i = if map.nodes[i].has_children(i) && !open.contains(&i) { map.nodes[i].end } else { i + 1 };
    }
    out
}

pub(super) fn draw(ui: &Ui, app: &App, b: &mut Bytes, tag: &TagEntry, actions: &mut Vec<Action>) {
    let doc = app.shown_tags();
    let focused = ui.is_window_focused();
    let rows = visible(&b.map, &b.open);
    if std::mem::take(&mut b.to_node)
        && let Some(nth) = b.node.and_then(|n| rows.iter().position(|r| *r == n))
    {
        let (y, h) = ((nth + 1) as f32 * size::ROW, ui.window_size()[1]);
        if y < ui.scroll_y() || y + size::ROW > ui.scroll_y() + h {
            ui.set_scroll_y((y - (h / 3.0).floor()).max(0.0));
        }
    }
    let (mut picked, mut fold, mut opened) = (None, None, false);
    for k in ListClipper::new(rows.len() + 1).items_height(size::ROW).begin(ui).iter() {
        let Some(&i) = k.checked_sub(1).and_then(|k| rows.get(k)) else {
            let long = at(b.map.size);
            let head = Row::new("tag-bytes-tag", tag_tree::leaf(&tag.name)).icon(class::icon(tag.group)).note(&long).does("Goes to its first byte");
            if head.show(ui).clicked {
                b.go(0);
            }
            continue;
        };
        let n = &b.map.nodes[i];
        let words = match n.field().map(|f| &f.kind) {
            Some(Kind::Block(_)) => {
                let name = n.field().map(crate::fields::row::label).unwrap_or_default();
                format!("{name}, {}", n.count)
            }
            Some(Kind::Pad { .. }) => "Padding".to_owned(),
            _ if n.kind == NodeKind::Element => byte_map::element_words(n.index, &byte_map::value_text(doc, tag.id, n)),
            _ => b.map.words(doc, tag.id, i),
        };
        let here = b.map.in_tag(n.address);
        let place = if here { at(b.map.offset(n.address)) } else { String::new() };
        let id = format!("tag-bytes-node-{i}");
        let hit = Row::new(&id, &words)
            .tree(usize::from(n.depth) + 1, n.has_children(i).then(|| b.open.contains(&i)))
            .note(&place)
            .dim(n.tone() == Tone::Pad)
            .does(if here { "Picks its bytes" } else { "Its bytes are outside the tag's own" })
            .selected(b.node == Some(i), focused)
            .show(ui);
        if hit.fold.is_some() {
            fold = Some(i);
        } else if hit.opened || hit.clicked {
            picked = Some(i);
            opened = hit.opened;
        }
    }
    let w = ui.content_region_avail()[0];
    if b.map.nodes.is_empty() {
        feedback::message(ui, Level::Info, "ick has no field names for this tag", w);
    } else if b.map.truncated {
        feedback::message(ui, Level::Info, "The rest of its fields are not listed", w);
    }
    if let Some(i) = fold
        && !b.open.remove(&i)
    {
        b.open.insert(i);
    }
    if let Some(i) = picked {
        b.pick_node(i);
        if opened {
            b.follow(app, tag.id, actions);
        }
    }
}
