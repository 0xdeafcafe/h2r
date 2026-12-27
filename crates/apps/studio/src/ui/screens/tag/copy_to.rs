//! **Copy to other tags**: the picked fields, set in the same place of
//! other tags of the class. The tags are ticked from a list; a tag that
//! has no such entry, or holds the values, is left as it is.

use dear_imgui_rs::{ListClipper, Ui};

use crate::app::frame::plural;
use crate::app::interact::ClipAction;
use crate::app::tag_doc::Access;
use crate::app::{Action, App};
use crate::ui::controls;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::feedback;
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll, tight};
use crate::ui::tags::TagsUi;

const DIALOG: &str = "Copy to other tags###tag-copy-to";
/// The rows under the list: how many are picked, and the foot.
const UNDER: f32 = size::FORM_ROW + 2.0 * space::WORD + size::DIALOG_BUTTON[1];

fn fits(name: &str, typed: &str) -> bool {
    let name = name.to_lowercase();
    typed.to_lowercase().split_whitespace().all(|word| name.contains(word))
}

pub(super) fn draw(ui: &Ui, app: &App, st: &mut TagsUi, actions: &mut Vec<Action>) {
    let Some(mut ask) = st.panel.copy_to.take() else { return };
    let doc = app.shown_tags();
    let Some(group) = doc.tag(ask.tag).map(|t| t.group) else { return };
    let mut want = true;
    crate::ui::kit::dialog::dialog(ui, DIALOG, &mut want, [480.0, 420.0], [640.0, 560.0], || {
        let [w, _] = ui.content_region_avail();
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find a tag", "Lists only the tags with these words in their path");
        search(ui, "tag-copy-to-find", tip, "Tags of the same class", &mut ask.find, w);
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);
        let other = |t: &&crate::app::tag_doc::TagEntry| t.group == group && t.id != ask.tag && t.access == Access::Edit;
        let list: Vec<_> = doc.tags().iter().filter(other).filter(|t| fits(&t.name, &ask.find)).collect();
        let room = [w, (ui.content_region_avail()[1] - UNDER).max(size::ROW)];
        if list.is_empty() {
            feedback::empty(ui, "tag-copy-to-none", Icon::Search, "No other tag of this class can take it", "", None, room);
        } else {
            scroll(ui, "##tag-copy-to-list", room, || {
                for i in ListClipper::new(list.len()).items_height(size::BUTTON).begin(ui).iter() {
                    let t = list[i];
                    let mut on = ask.to.contains(&t.id);
                    let tip = Tip::new(&t.name, "Copies to this tag");
                    if tight(ui, || check(ui, &format!("tag-copy-to-{:08x}", t.id.0), &tip, &mut on, false, None)) {
                        if on { ask.to.insert(t.id) } else { ask.to.remove(&t.id) };
                    }
                }
            });
        }
        let all = Button::new("tag-copy-to-all", "Tick all of these", "Ticks every tag listed").tone(Tone::Link).off(list.is_empty().then_some("None are listed"));
        if all.show(ui) {
            ask.to.extend(list.iter().map(|t| t.id));
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let none = Button::new("tag-copy-to-clear", "Tick none", "Takes every tick away").tone(Tone::Link).off(ask.to.is_empty().then_some("None are ticked"));
        if none.show(ui) {
            ask.to.clear();
        }
        let n = ask.to.len();
        let does = if n == 0 { "Copy".to_owned() } else { format!("Copy to {}", plural(n, "tag", "tags")) };
        let foot = menu::dialog_foot(ui, "tag-copy-to", &does, false, (n == 0).then_some("Tick a tag first"));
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
