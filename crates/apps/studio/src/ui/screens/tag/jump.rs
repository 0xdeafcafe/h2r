//! **Jump to** (⌘J): one search over the tag's sections and every field of
//! its layouts, those in folded sections and in the first entry of nested
//! lists as well. Up and Down walk what it finds, Return goes there.

use std::collections::BTreeSet;

use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;

use crate::app::{Action, App};
use crate::fields::find::Schema;
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::size;
use crate::ui::tags::{TagsUi, go_to, outline};

/// A place in the tag.
struct Spot {
    words: String,
    /// The lists it is in.
    of: String,
    section: bool,
    path: String,
}

#[derive(Default)]
pub(in crate::ui) struct Jump {
    pub open: bool,
    query: String,
    on: usize,
    spots: Vec<Spot>,
}

/// The tag's sections, then its fields.
fn spots(app: &App, st: &TagsUi, id: TagId) -> Vec<Spot> {
    let none = BTreeSet::new();
    let ask = outline::Ask { own_first: app.tag_views.live.own_first, flipped: &none, shown: &st.panel.settings.form };
    let sections = outline::nodes(app.shown_tags(), id, &ask).into_iter().filter(|node| node.depth == 0).filter_map(|node| match node.target {
        outline::Target::Field(path) => Some(Spot { words: node.label, of: String::new(), section: true, path }),
        _ => None,
    });
    let fields = Schema::of(app.shown_tags(), id, &[]).fields.into_iter().filter_map(|f| {
        let of = f.lists.join(" \u{203a} ");
        f.first.map(|path| Spot { words: f.label, of, section: false, path })
    });
    sections.chain(fields).collect()
}

fn fits(spot: &Spot, typed: &str) -> bool {
    let words = format!("{} {} {}", spot.of, spot.words, spot.path).to_lowercase();
    typed.to_lowercase().split_whitespace().all(|word| words.contains(word))
}

pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, actions: &mut Vec<Action>) {
    if st.jump.open && st.jump.spots.is_empty() {
        st.jump.spots = spots(app, st, id);
        st.jump.query.clear();
        st.jump.on = 0;
    }
    let Jump { open, query, on, spots } = &mut st.jump;
    let mut go = None;
    crate::ui::kit::dialog::Dialog::new("Jump to###tag-jump").lead("Go to a section or field in this tag.").show(ui, open, |d| {
        let path = d.body(|| {
            if d.search("jump-filter", "Section, field or path", query) {
                *on = 0;
            }
            let hits: Vec<&Spot> = spots.iter().filter(|s| fits(s, query)).collect();
            if hits.is_empty() {
                feedback::empty(ui, "tag-jump-none", Icon::Search, "No section or field with those words", "", None, [d.width(), size::dialog_row()]);
                return None;
            }
            *on = d.step(*on, hits.len());
            d.list("##jump-list", hits.len(), false, || {
                let mut rows = ListClipper::new(hits.len()).items_height(size::dialog_row()).begin(ui);
                rows.include_item_by_index(*on);
                for i in rows.iter() {
                    let spot = hits[i];
                    let note = if spot.section { "Section" } else { "" };
                    let id = format!("jump-{i}");
                    if d.pick(Row::new(&id, &spot.words).of(&spot.of).note(note).does("Goes there"), *on == i) {
                        *on = i;
                    }
                }
            });
            Some(hits[*on].path.clone())
        });
        let answer = d.action("tag-jump", "Go", false, path.is_none().then_some("Find a section or field first"));
        if answer == Some(true) { go = path; }
        answer.is_some()
    });
    if !st.jump.open {
        st.jump.spots.clear();
    }
    if let Some(path) = go {
        // With no room for both, the form takes the place of the list.
        app.tag_views.live.find.hidden = st.found.alone;
        go_to(app, id, &path, actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_found_by_its_name_its_list_or_its_path() {
        let spot = Spot { words: "Error angle".into(), of: "Barrels".into(), section: false, path: "barrels[0].error_angle".into() };
        assert!(fits(&spot, "") && fits(&spot, "barrels angle") && fits(&spot, "ERROR_angle"));
        assert!(!fits(&spot, "seat"));
    }
}
