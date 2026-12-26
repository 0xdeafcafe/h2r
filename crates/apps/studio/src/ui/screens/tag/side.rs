//! The panes beside a tag: what it looks or sounds like, the curve that is
//! open, its changes, its links and its history.

use dear_imgui_rs::StyleVar;
use map::FourCC;
use ::tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::tag_doc::TagEntry;
use crate::fields;
use crate::theme;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place};
use crate::ui::tags::{self, preview::{PeekKind, peek_kind}};

/// The links listed before **Show all**.
const LINKS: usize = 8;

/// The panes a tag of `group` has. One with nothing to show is left out:
/// a tag with no preview has no Preview pane.
pub(in crate::ui::screens) fn panes(group: FourCC, curve: bool) -> Vec<Pane> {
    let mut panes = Vec::new();
    if peek_kind(group) != PeekKind::Info {
        panes.push(Pane::new("preview", "Preview", Icon::Show, Place::Right).size(size::RIGHT.0));
    }
    if curve {
        panes.push(Pane::new("curve", "Curve", Icon::Curve, Place::Right).size(size::RIGHT.0));
    }
    panes.push(Pane::new("changes", "Changes", Icon::Undo, Place::Below));
    panes.push(Pane::new("links", "Links", Icon::Link, Place::Below));
    panes.push(Pane::new("history", "History", Icon::Clock, Place::Below));
    panes
}

/// Pane `id` of tag `t`.
pub(in crate::ui::screens) fn draw(id: &str, cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let ui = cx.ui;
    let room = cx.room;
    let _dense = theme::density(ui, theme::Density::Compact);
    let _round = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
    let key = TagKey::new(t.group, t.name.clone());
    let (app, studio, gpu, actions) = (&mut *cx.app, &mut *cx.studio, &mut *cx.gpu, &mut *cx.actions);
    let st = &mut studio.tags;
    theme::inset_pane(ui, &format!("##tag-side-{id}"), room, || match id {
        "preview" => {
            let sound = matches!(&t.group.0, b"snd!" | b"lsnd");
            tags::aside::preview(ui, app, st, t, &key, gpu, &mut studio.map_list, sound, room[1]);
        }
        "curve" => fields::curve::panel(ui, app.shown_tags(), &mut st.panel, actions),
        "changes" => tags::changes::body(ui, app, &mut st.changes, &mut st.changes_view, t.id, actions),
        "links" => tags::links(ui, app, st, &Address::tag(&key), t.id, LINKS, actions),
        _ => tags::more(ui, app, st, t, actions),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(group: &[u8; 4], curve: bool) -> Vec<&'static str> {
        panes(FourCC(*group), curve).iter().map(|p| p.id).collect()
    }

    #[test]
    fn a_tag_with_nothing_to_preview_has_no_preview_pane() {
        assert_eq!(ids(b"bitm", false), ["preview", "changes", "links", "history"]);
        assert_eq!(ids(b"matg", false), ["changes", "links", "history"]);
    }

    #[test]
    fn a_curve_that_is_open_has_a_pane() {
        assert_eq!(ids(b"matg", true), ["curve", "changes", "links", "history"]);
    }
}
