//! The head of a pane that has sides: the sides at the left, its tools at
//! the right, then the search row. Each has its place whatever the pane
//! shows, so going from one side to another moves nothing over the list.

use dear_imgui_rs::Ui;

use super::bar;
use super::field::Combo;
use super::layout::{Area, Dock, Edge, Len, Pad, Stick};
use super::menu::MenuRow;
use super::tabs;
use super::tips::Tip;
use super::tokens::size;

/// A pane's sides, and the room its tools have on every one of them.
pub(crate) struct PaneHead<'a> {
    pub id: &'a str,
    /// What the sides are, on the list they fold into where the pane is
    /// narrow.
    pub tip: Tip<'a>,
    /// Each side's name and what it shows.
    pub sides: &'a [(&'a str, &'a str)],
    pub on: usize,
    /// How wide its tools are. The room is kept on the sides that turn them
    /// off, and a side says why rather than leave one out.
    pub tools: f32,
}

impl PaneHead<'_> {
    /// The head and its search row, at the top of `dock`. The side picked.
    pub(crate) fn show<T>(&self, ui: &Ui, dock: &mut Dock<'_>, tools: impl FnOnce(), find: impl FnOnce(Area) -> T) -> (Option<usize>, Option<T>) {
        let picked = self.bar(ui, dock, tools);
        (picked, dock.search(find))
    }

    /// The head alone, over a list that draws its own search row.
    pub(crate) fn bar(&self, ui: &Ui, dock: &mut Dock<'_>, tools: impl FnOnce()) -> Option<usize> {
        let mut picked = None;
        dock.top(size::PANE_TOOLS, |head| {
            bar::pane_header(ui, head.width(), || {
                let strip = head.pad(Pad::sides(bar::PANE_INSET, 0.0));
                let strip = strip.stick(Stick::Centre, [strip.width(), size::TOOL]);
                let ([left, top], [right, _]) = strip.corners();
                bar::line_at(ui, top, [left, right]);
                let mut parts = Dock::new(ui, strip);
                let tools_at = (self.tools > 0.0).then(|| parts.gap(bar::PANE_INSET).cut(Edge::Right, Len::Is(self.tools)));
                picked = parts.rest().draw(ui, |area| self.sides(ui, area.width())).flatten();
                if let Some(at) = tools_at {
                    at.draw(ui, |_| tools());
                }
            });
        });
        picked
    }

    /// All of the sides where they fit, else a list of them under the same
    /// names.
    fn sides(&self, ui: &Ui, width: f32) -> Option<usize> {
        if tabs::switch_width(ui, self.sides) <= width {
            return tabs::switch(ui, self.id, self.sides, self.on);
        }
        let mut picked = None;
        let shown = self.sides.get(self.on).map_or("", |side| side.0);
        Combo::new(self.id, self.tip, shown, width).bar().list(ui, || {
            for (n, (name, does)) in self.sides.iter().enumerate() {
                if MenuRow::from_label(&format!("{name}###{}-{n}", self.id)).does(does).radio(n == self.on).show(ui) {
                    picked = Some(n);
                }
            }
        });
        picked
    }
}
