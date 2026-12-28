//! What the panes of a page say of what is picked: bands that stay as they
//! were left, facts, and counts.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::field::note;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::tips::Tip;

/// `1 clip`, `3 clips`.
pub(in crate::ui::screens) fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A fact in a pane: what it is called, and what it is, whole in its tip.
pub(in crate::ui::screens) fn fact(ui: &Ui, id: &str, name: &str, does: &str, words: &str) {
    let tip = Tip::new(name, does).note(words);
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| note(ui, &crate::ui::kit::words::fit(ui, words, w)));
}

/// A band of a pane that stays as it was left. Whether it is open.
pub(in crate::ui::screens) fn band(ui: &Ui, shut: &mut BTreeSet<&'static str>, id: &'static str, words: &str, count: &str) -> bool {
    let mut open = !shut.contains(id);
    if form::band(ui, id, words, count, &mut open) {
        if open { shut.remove(id) } else { shut.insert(id) };
    }
    open
}
