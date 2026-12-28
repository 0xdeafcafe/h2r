//! **Copy to other tags**: the picked fields, set in the same place of
//! other tags of the class. The tags are ticked from a list; a tag that
//! has no such entry, or holds the values, is left as it is.

use dear_imgui_rs::{ListClipper, Ui};

use crate::app::frame::plural;
use crate::app::interact::ClipAction;
use crate::app::tag_doc::Access;
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::tight;
use crate::ui::tags::TagsUi;

const DIALOG: &str = "Copy to other tags###tag-copy-to";

fn fits(name: &str, typed: &str) -> bool {
    let name = name.to_lowercase();
    typed.to_lowercase().split_whitespace().all(|word| name.contains(word))
}

pub(super) fn draw(ui: &Ui, app: &App, st: &mut TagsUi, actions: &mut Vec<Action>) {
    let Some(mut ask) = st.panel.copy_to.take() else { return };
    let doc = app.shown_tags();
    let Some(group) = doc.tag(ask.tag).map(|t| t.group) else { return };
    let mut want = true;
    crate::ui::kit::dialog::Dialog::new(DIALOG).lead("Copy the selected fields to the tags you tick.").show(ui, &mut want, |d| {
        d.body(|| {
            d.search("tag-copy-to-find", "Tags of the same class", &mut ask.find);
            let other = |t: &&crate::app::tag_doc::TagEntry| t.group == group && t.id != ask.tag && t.access == Access::Edit;
            let list: Vec<_> = doc.tags().iter().filter(other).filter(|t| fits(&t.name, &ask.find)).collect();
            let room = [d.width(), size::dialog_row()];
            if list.is_empty() {
                feedback::empty(ui, "tag-copy-to-none", Icon::Search, "No other tag of this class can take it", "", None, room);
            } else {
                d.well("##tag-copy-to-list", list.len() as f32 * size::button(), || {
                    for i in ListClipper::new(list.len()).items_height(size::button()).begin(ui).iter() {
                        let t = list[i];
                        let mut on = ask.to.contains(&t.id);
                        let tip = Tip::new(&t.name, "Copies to this tag");
                        if tight(ui, || check(ui, &format!("tag-copy-to-{:08x}", t.id.0), &tip, &mut on, false, None)) {
                            if on { ask.to.insert(t.id) } else { ask.to.remove(&t.id) };
                        }
                    }
                });
            }
            crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| {
            let all = Button::new("tag-copy-to-all", "Tick all of these", "Ticks every tag listed").tone(Tone::Link).off(list.is_empty().then_some("None are listed"));
            if row.show(all) {
                ask.to.extend(list.iter().map(|t| t.id));
            }
            let none = Button::new("tag-copy-to-clear", "Tick none", "Takes every tick away").tone(Tone::Link).off(ask.to.is_empty().then_some("None are ticked"));
            if row.show(none) {
                ask.to.clear();
            }
            });
        });
        let n = ask.to.len();
        d.note(plural(n, "tag", "tags"));
        let foot = d.action("tag-copy-to", "Copy", false, (n == 0).then_some("Tick a tag first"));
        if foot == Some(true) {
            actions.push(Action::Clipboard(ClipAction::Spread {
                from: ask.tag,
                element: ask.element.clone(),
                names: ask.names.clone(),
                to: ask.to.iter().copied().collect(),
            }));
        }
        foot.is_some()
    });
    st.panel.copy_to = want.then_some(ask);
}

#[cfg(test)]
mod tests {
    use super::fits;

    #[test]
    fn a_tag_is_found_by_any_words_of_its_path() {
        let path = r"objects\weapons\rifle\battle_rifle\battle_rifle";
        assert!(fits(path, "") && fits(path, "WEAPONS battle") && !fits(path, "pistol"));
    }
}
