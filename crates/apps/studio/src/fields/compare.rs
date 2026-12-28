//! Compare two elements (docs/apps/studio/editor-tags.md, "The form"):
//! another element of the same list, or the same element in another tag
//! of the same group. Rows follow the layout's order, a bar marks the
//! ones that differ, and **Only differing** leaves the others out.
//!
//! [`lines`] is the comparison as data. Under 1700 pt it opens in the
//! element's place, from the element menu's **Compare with** ([`Cx::compare_in_place`]);
//! the second pane draws the same table with [`table`].
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use std::sync::Arc;

use dear_imgui_rs::{TableColumnWidth, Ui};
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Kind, Layout};

use super::{Cx, Row, row, titles};
use crate::app::{TagDoc, tag_api};
use crate::theme;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::layout;
use crate::ui::kit::row::Table;
use crate::ui::kit::tips::Tip;

/// One element of a comparison: its tag and address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub tag: TagId,
    pub at: u32,
}

/// One field of a comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: String,
    /// The field's step in its element's path.
    pub name: String,
    pub left: String,
    pub right: String,
    pub differs: bool,
}

/// A field's value as a comparison cell: a list by its count, data by its
/// length, anything else as `tag.read` gives it.
fn cell(doc: &TagDoc, side: Side, f: &Field) -> String {
    match &f.kind {
        Kind::Block(child) => match doc.block(side.tag, side.at + f.offset, child) {
            Some((1, _)) => "1 element".to_owned(),
            Some((n, _)) => format!("{n} elements"),
            None => "outside the tag".to_owned(),
        },
        Kind::Data => match doc.pair(side.tag, side.at + f.offset) {
            Some((len, _)) => format!("{len} bytes"),
            None => "outside the tag".to_owned(),
        },
        _ => titles::value_words(&titles::cell(doc, side.tag, side.at, f)),
    }
}

/// The named fields of two elements laid out by `layout`, side by side.
pub fn lines(doc: &TagDoc, layout: &Layout, left: Side, right: Side) -> Vec<Line> {
    layout
        .fields
        .iter()
        .filter(|f| f.named && !matches!(f.kind, Kind::Pad { .. }))
        .map(|f| {
            let (l, r) = (cell(doc, left, f), cell(doc, right, f));
            Line {
                label: row::label(f),
                name: tag_api::step_name(layout, f),
                differs: l != r,
                left: l,
                right: r,
            }
        })
        .collect()
}

/// The comparison as `tag.table` answers it.
pub fn json(lines: &[Line]) -> Value {
    json!({
        "differing": lines.iter().filter(|l| l.differs).count(),
        "rows": lines.iter().map(|l| json!({
            "field": l.name,
            "label": l.label,
            "left": l.left,
            "right": l.right,
            "differs": l.differs,
        })).collect::<Vec<_>>(),
    })
}

/// The comparison's table: field, left, right; a differing row barred.
/// `heads` names the two sides.
pub fn table(ui: &Ui, id: &str, lines: &[Line], heads: (&str, &str), only_differing: bool) {
    let Some(table) = Table::data(ui, id, 3, [0.0; 2]) else {
        return;
    };
    table.column("Field", Some(TableColumnWidth::Stretch(1.0)));
    table.column(heads.0, Some(TableColumnWidth::Stretch(1.2)));
    table.column(heads.1, Some(TableColumnWidth::Stretch(1.2)));
    table.head(&[]);
    for l in lines.iter().filter(|l| l.differs || !only_differing) {
        table.row(0.0);
        table.next_cell();
        if l.differs {
            // The table's leading cell padding is the gutter before its label.
            let gutter = crate::ui::kit::tokens::density::space().cell_padding[0];
            layout::Area::here(ui, [0.0, ui.text_line_height()])
                .pad(layout::Pad { left: -gutter, ..Default::default() })
                .stick(layout::Stick::Left, [size::TAB_LINE, ui.text_line_height()])
                .paint(theme::ACCENT);
        }
        words::body(ui, &l.label);
        table.next_cell();
        words::body(ui, &l.left);
        table.next_cell();
        if l.differs {
            words::body(ui, &l.right);
        } else {
            words::muted(ui, &l.right);
        }
    }
}

impl Cx<'_, '_> {
    /// The comparison of the shown element with element `other` of the
    /// list in row `r`, in the element's place: its line (the two
    /// elements, **Only differing**, **Back to element**), then the table.
    /// Whether it is still open.
    pub(super) fn compare_in_place(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, shown: u32, other: u32) -> bool {
        let ui = self.ui;
        let (doc, tag) = (self.doc, self.tag);
        let mut view = self.st.settings.form.table(tag, &r.path);
        let titles = titles::of_list(doc, tag, r.address, list, child);
        let side = |i: u32| Side { tag, at: list.address + i * child.size };
        let lines = lines(doc, child, side(shown), side(other));
        let differing = lines.iter().filter(|l| l.differs).count();
        let summary = format!("Compare  \u{b7}  {differing} of {} fields differ", lines.len());
        let (left, right) = (titles::text(&titles, shown), titles::text(&titles, other));
        let back = layout::column(ui, |column| {
            column.gap(space::GROUP);
            let back = column.put(|width| controls(ui, width, &summary, &mut view.only_differing));
            column.put(|_| table(ui, "##compare-in-place", &lines, (&left, &right), view.only_differing));
            back
        });
        if back {
            view.compare = None;
        }
        let open = view.compare.is_some();
        if self.st.settings.form.table(tag, &r.path) != view {
            self.st.settings.form.set_table(tag, &r.path, view);
            self.st.settings_changed = true;
        }
        open
    }
}

fn controls(ui: &Ui, width: f32, summary: &str, only_differing: &mut bool) -> bool {
    let only = Tip::new("Only differing", "Leaves out the fields that are the same");
    let back = Button::new("compare-back", "Back to the entry", "Closes the comparison").beside_field();
    let sizes = [
        [ui.calc_text_size(summary)[0].ceil(), ui.text_line_height()],
        [(size::CHECK + space::tab() + ui.calc_text_size(only.name)[0]).ceil(), size::button()],
        [back.natural(ui), size::field()],
    ];
    let mut pressed = false;
    layout::flow(ui, width, [space::WORD, space::GROUP], &sizes, |i, area| match i {
        0 => words::muted(ui, words::fit(ui, summary, area.width())),
        1 => { button::check(ui, "compare-only", &only, only_differing, false, None); }
        _ => pressed = back.width(area.width()).show(ui),
    });
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests;

    /// The invented weapon's two parts differ in their item and value.
    #[test]
    fn a_comparison_bars_the_fields_that_differ() {
        let dir = std::env::temp_dir().join(format!("h2studio-compare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let layout = app.tags.layout(weap).unwrap().clone();
        let child = layout
            .fields
            .iter()
            .find_map(|f| match &f.kind {
                Kind::Block(c) if f.name == "parts" => Some(c.clone()),
                _ => None,
            })
            .unwrap();
        let side = |i: u32| Side { tag: weap, at: tag_tests::PARTS + i * child.size };
        let got = lines(&app.tags, &child, side(0), side(1));
        let value = got.iter().find(|l| l.name == "value").unwrap();
        assert_eq!((value.left.as_str(), value.right.as_str(), value.differs), ("7", "9", true));
        let same = lines(&app.tags, &child, side(0), side(0));
        assert!(same.iter().all(|l| !l.differs));
        assert_eq!(json(&got)["differing"], json!(got.iter().filter(|l| l.differs).count()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
