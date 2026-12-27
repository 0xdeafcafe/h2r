//! **Rename it everywhere**: one of the level's names, in every field that
//! uses it. The dialog says which fields change, what keeps the old name
//! and what would break, before anything does. A name the level has
//! already is merged into.

use dear_imgui_rs::{ListClipper, Ui};

use crate::app::App;
use crate::app::frame::plural;
use crate::app::string_ids::{self as names, Only, Plan};
use crate::app::tag_doc::TagDoc;
use crate::app::tag_tree;
use crate::fields::RenameName;
use crate::ui::controls;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::tags::{TagsUi, class};

const DIALOG: &str = "Rename a name everywhere###tag-rename";
/// What stands under the list: the foot.
const UNDER: f32 = space::WORD + size::DIALOG_BUTTON[1];

/// What giving `from` the name `to` does. One the level has takes the
/// fields of both.
fn plan(doc: &TagDoc, from: &str, to: &str) -> Result<Plan, String> {
    let merge = doc.string_id(to).is_some();
    names::plan(doc, &[from.to_owned()], to, merge, &Only::default())
}

/// What the button that does `plan` says.
fn does(plan: Option<&Plan>) -> &'static str {
    match plan {
        Some(p) if !p.adds => "Merge",
        _ => "Rename",
    }
}

/// What `plan` changes, in words.
fn changes(plan: &Plan) -> String {
    let fields = plural(plan.change.len(), "field", "fields");
    let tags = plural(names::tags_of(&plan.change), "tag", "tags");
    match plan.adds {
        true => format!("{fields} in {tags} will be called {}", plan.to),
        false => format!("The level has {} already: {fields} in {tags} will join it", plan.to),
    }
}

/// The fields `plan` changes, each its tag and its place, in `room`.
fn list(ui: &Ui, doc: &TagDoc, plan: &Plan, room: [f32; 2]) {
    scroll(ui, "##tag-rename-list", room, || {
        for i in ListClipper::new(plan.change.len()).items_height(size::ROW).begin(ui).iter() {
            let u = &plan.change[i];
            let Some(t) = doc.tag(u.tag) else { continue };
            Row::new(&format!("tag-rename-{i}"), tag_tree::leaf(&t.name)).icon(class::icon(t.group)).note(&u.place()).does(&t.name).show(ui);
        }
    });
}

/// Draw the dialog, while a name is asked about.
pub(in crate::ui::screens) fn draw(ui: &Ui, app: &mut App, st: &mut TagsUi) {
    let Some(RenameName { from, mut to }) = st.panel.rename.take() else {
        st.renaming = None;
        return;
    };
    let mut want = true;
    controls::dialog(ui, DIALOG, &mut want, [440.0, 380.0], [600.0, 560.0], || {
        let [w, _] = ui.content_region_avail();
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("New name", "What every field that says the old name says instead").note(&from);
        TextField::new("tag-rename-to", tip, "New name", w).show(ui, &mut to);
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);

        let typed = to.trim();
        let doc = app.shown_tags();
        let now = (doc.rev(), typed.to_owned());
        if st.renaming.as_ref().is_none_or(|(of, _)| *of != now) {
            st.renaming = Some((now, plan(doc, &from, typed)));
        }
        let made = st.renaming.as_ref().map(|(_, made)| made);
        let same = typed == from;
        let mut off = same.then_some("Type another name first");
        match made {
            Some(Ok(plan)) => {
                feedback::message(ui, Level::Info, &changes(plan), w);
                for warning in &plan.warnings {
                    feedback::message(ui, Level::Warning, &warning.text, w);
                }
                if plan.change.is_empty() {
                    off = Some("No field that uses the name can be changed");
                }
                let room = [w, (ui.content_region_avail()[1] - UNDER).max(size::ROW)];
                list(ui, doc, plan, room);
            }
            Some(Err(why)) if !same && !typed.is_empty() => {
                feedback::message(ui, Level::Error, why, w);
                off = Some("The level cannot take that name");
            }
            _ => {
                off = Some("Type another name first");
                let room = [w, (ui.content_region_avail()[1] - UNDER).max(size::ROW)];
                feedback::empty(ui, "tag-rename-none", Icon::Text, "Type the new name", "The fields that change are listed here", None, room);
            }
        }
        let plan = made.and_then(|made| made.as_ref().ok());
        let foot = menu::dialog_foot(ui, "tag-rename", does(plan), false, off);
        if let Some(plan) = plan.filter(|_| foot == Some(true)) {
            match app.string_apply(plan) {
                Ok(done) => app.info(format!("{from} is {} in {}", plan.to, plural(done.fields, "field", "fields"))),
                Err(why) => app.error(why),
            }
        }
        foot.is_some()
    });
    st.panel.rename = want.then_some(RenameName { from, to });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(adds: bool, fields: usize) -> Plan {
        let field = |i: usize| names::Use { tag: map::TagId(i as u32 / 2), path: format!("seats[{i}].label"), address: i as u32 };
        Plan { from: vec!["old".into()], to: "new".into(), adds, change: (0..fields).map(field).collect(), keep: Vec::new(), warnings: Vec::new() }
    }

    #[test]
    fn a_name_the_level_has_is_merged_into() {
        assert_eq!((does(None), does(Some(&made(true, 1))), does(Some(&made(false, 1)))), ("Rename", "Rename", "Merge"));
        assert_eq!(changes(&made(true, 3)), "3 fields in 2 tags will be called new");
        assert_eq!(changes(&made(false, 1)), "The level has new already: 1 field in 1 tag will join it");
    }
}
