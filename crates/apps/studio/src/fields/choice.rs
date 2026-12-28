//! An enumeration is one combo, however few its choices. A hole in a
//! definition never renumbers the values in its list.
use super::{Cx, Row, picker, row, rows};
use crate::app::{Action, TagAction};
use crate::theme;
use crate::ui::kit::field::{Combo, Shown};

/// What the field shows for `current`, and whether the definition names it.
fn display(names: &[String], current: u32) -> (String, bool) {
    if names.get(current as usize).is_some_and(|s| row::is_name(s)) {
        (row::choice_text(names, current), true)
    } else {
        (format!("Unknown ({current})"), false)
    }
}

impl Cx<'_, '_> {
    /// The combo of a value's names. A definition that names none has its
    /// number typed in a dialog. A value outside the names is kept and
    /// shown amber.
    pub(super) fn choice(
        &mut self,
        r: &Row,
        current: u32,
        names: &[String],
        width: f32,
        default: Option<f64>,
    ) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let (shown, known) = display(names, current);
        let options = picker::values(names, "");
        let facts = self.facts(r);
        let tip = rows::tip(r, &facts);
        let change = self.change(r);
        if options.is_empty() {
            let made = if r.read_only.is_some() { Shown::new } else { Shown::opens };
            let field = Shown { change, off: r.read_only, ..made("choice", tip, &shown, width) };
            if field.show(ui).clicked && r.read_only.is_none() {
                self.open_picker(r, picker::What::Number);
            }
            return None;
        }
        let unset = current == 0 || Some(f64::from(current)) == default || matches!(shown.as_str(), "None" | "Default");
        let ink = if !known { theme::WARN } else { rows::ink(unset) };
        let on = options.iter().position(|c| c.value == current).unwrap_or(usize::MAX);
        let list: Vec<&str> = options.iter().map(|c| c.name.as_str()).collect();
        let open = r.read_only.is_none() && self.row_key(r, "edit");
        let picked = Combo::new("choice", tip, &shown, width).change(change).ink(ink).off(r.read_only).open(open).choose(ui, &list, on);
        if let Some(value) = picked.and_then(|n| options.get(n)).map(|c| c.value).filter(|v| *v != current) {
            let bytes = value.to_le_bytes()[..r.field.kind.width() as usize].to_vec();
            self.write(r.address, bytes, &r.field.name);
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        (!known).then(|| ("The definition does not name this value".to_owned(), theme::WARN))
    }
}
