//! The drawer of a narrow tag page (docs/apps/studio/tag-editing.md,
//! "Panels on short windows"): under 1100 points the aside does not fit
//! beside the form, so its parts are two buttons on the tab row
//! (**Preview**, **Links 67**), icons where the words do not fit beside
//! the tabs. One opens the drawer, 320 wide and the body's height, over
//! the form's right edge; the same button or Escape closes it. The tag's
//! changes are its **Changes** tab.

use dear_imgui_rs::Ui;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::tag_doc::TagEntry;
use crate::app::tag_view::DrawerPart;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// The buttons' words: each part, with its count when it has one.
pub fn labels(links: Option<usize>) -> [String; 2] {
    let links = match links {
        Some(n) if n > 0 => format!("Links {n}"),
        _ => "Links".to_owned(),
    };
    [DrawerPart::Preview.label().to_owned(), links]
}

/// The counts the buttons show for the tag at `address`.
pub fn counts(app: &mut App, st: &mut super::TagsUi, address: &Address) -> [String; 2] {
    labels(super::aside::link_total(app, st, address))
}

/// The buttons' width on the tab row, gaps included: as words, or as
/// icons with `icons`.
pub fn width(ui: &Ui, labels: &[String; 2], icons: bool) -> f32 {
    let gap = ui.clone_style().item_spacing()[0];
    if icons {
        return (theme::control_h() + gap) * labels.len() as f32;
    }
    labels.iter().map(|l| theme::action_width(ui, l, theme::ButtonKind::Secondary) + gap).sum()
}

/// The buttons, from the cursor: a click opens its part, or closes the
/// drawer when that part is open. With `icons` each is its glyph (the
/// aside rail's: a sound's player for a sound), its words the tooltip.
pub fn buttons(ui: &Ui, app: &mut App, labels: &[String; 2], icons: bool, sound: bool) {
    let open = app.tag_views.live.drawer;
    for (i, part) in DrawerPart::ALL.into_iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        let on = open == Some(part);
        let tip = match part {
            DrawerPart::Preview => "The preview, over the form's right edge (Escape closes it)",
            DrawerPart::Links => "What this tag uses and what uses it",
        };
        let clicked = if icons {
            let glyph = match part {
                DrawerPart::Preview if sound => theme::icon::SOUND,
                DrawerPart::Preview => theme::icon::EYE,
                DrawerPart::Links => theme::icon::TREE,
            };
            let id = format!("tag-drawer-{}", part.id());
            let clicked = theme::icon_button(ui, glyph, &id, &format!("{}: {tip}", labels[i]), on);
            crate::ui::controls::record(crate::ui::controls::Kind::Tool, &format!("{glyph}##{id}"));
            clicked
        } else {
            let kind = if on { theme::ButtonKind::Secondary } else { theme::ButtonKind::Ghost };
            let label = format!("{}###tag-drawer-{}", labels[i], part.id());
            let clicked = kind.draw(ui, &label);
            // The head's tab row is chrome: its buttons are of the controls' grammar.
            crate::ui::controls::record(crate::ui::controls::Kind::Action, &label);
            ui.set_item_tooltip(tip);
            clicked
        };
        if clicked {
            app.tag_views.live.drawer = if on { None } else { Some(part) };
        }
    }
}

/// The drawer's body: the part open.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &Ui,
    app: &mut App,
    st: &mut super::TagsUi,
    part: DrawerPart,
    t: &TagEntry,
    key: &TagKey,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    sound: bool,
    actions: &mut Vec<Action>,
) {
    match part {
        DrawerPart::Preview => {
            super::aside::preview(ui, app, st, t, key, gpu, pictures, sound, f32::INFINITY);
            super::more(ui, app, st, t, actions);
        }
        DrawerPart::Links => super::links(ui, app, st, &Address::tag(key), t.id, super::LINK_ROWS.1, actions),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_carry_their_counts() {
        assert_eq!(labels(Some(67)), ["Preview", "Links 67"]);
        assert_eq!(labels(None), ["Preview", "Links"]);
    }
}
