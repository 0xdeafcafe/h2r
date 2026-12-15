//! The drawer of a narrow tag page (docs/apps/studio/tag-editing.md,
//! "Panels on short windows"): under 1100 points the aside does not fit
//! beside the form, so its parts are three buttons with counts on the
//! view row (**Preview**, **Links 67**, **Changes 2**). One opens the
//! drawer, 320 wide and the body's height, over the form's right edge;
//! the same button or Escape closes it. The Changes body is the seam the
//! Changes lens fills; until it does, it holds the pending edits list.

use dear_imgui_rs::Ui;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::tag_doc::TagEntry;
use crate::app::tag_view::DrawerPart;
use crate::app::{Action, App};
use crate::fields::row;
use crate::theme;
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// The buttons' words: each part, with its count when it has one.
pub fn labels(links: Option<usize>, changes: Option<usize>) -> [String; 3] {
    let with = |word: &str, n: Option<usize>| match n {
        Some(n) if n > 0 => format!("{word} {n}"),
        _ => word.to_owned(),
    };
    [DrawerPart::Preview.label().to_owned(), with("Links", links), with("Changes", changes)]
}

/// The counts the buttons show for the tag at `address`.
pub fn counts(app: &mut App, st: &mut super::TagsUi, address: &Address, id: Option<map::TagId>) -> [String; 3] {
    let links = super::aside::link_total(app, st, address);
    let changes = id.and_then(|id| row::unsaved(app.shown_tags(), id));
    labels(links, changes)
}

/// The buttons' width on the view row, gaps included.
pub fn width(ui: &Ui, labels: &[String; 3]) -> f32 {
    let gap = ui.clone_style().item_spacing()[0];
    labels.iter().map(|l| theme::action_width(ui, l, theme::ButtonKind::Secondary) + gap).sum()
}

/// The three buttons, from the cursor: a click opens its part, or closes
/// the drawer when that part is open.
pub fn buttons(ui: &Ui, app: &mut App, labels: &[String; 3]) {
    let open = app.tag_views.live.drawer;
    for (i, part) in DrawerPart::ALL.into_iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        let on = open == Some(part);
        let kind = if on { theme::ButtonKind::Secondary } else { theme::ButtonKind::Ghost };
        if kind.draw(ui, format!("{}###tag-drawer-{}", labels[i], part.id())) {
            app.tag_views.live.drawer = if on { None } else { Some(part) };
        }
        ui.set_item_tooltip(match part {
            DrawerPart::Preview => "The preview, over the form's right edge (Escape closes it)",
            DrawerPart::Links => "What this tag uses and what uses it",
            DrawerPart::Changes => "This tag's changes and where they are kept",
        });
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
            super::aside::preview(ui, app, st, t, key, gpu, pictures, sound);
            super::more(ui, app, st, t, actions);
        }
        DrawerPart::Links => super::links(ui, app, st, &Address::tag(key), t.id, super::LINK_ROWS.1, actions),
        DrawerPart::Changes => changes(ui, app),
    }
}

/// The seam the Changes lens fills: today's pending edits list.
fn changes(ui: &Ui, app: &mut App) {
    crate::ui::patches::section(ui, app, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_carry_their_counts() {
        assert_eq!(labels(Some(67), Some(2)), ["Preview", "Links 67", "Changes 2"]);
        assert_eq!(labels(None, Some(0)), ["Preview", "Links", "Changes"]);
    }
}
