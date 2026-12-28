//! The panes beside a tag (docs/apps/studio/design/tags.md, "Beside the
//! form"): what it looks or sounds like ([`preview`]), the curve that is
//! open, its changes ([`changes`]), what it is linked to ([`links`]) and
//! its history ([`history`]). A screen of tags keeps one [`Panes`].

use ::tags::repo::TagKey;
use dear_imgui_rs::StyleVar;
use map::FourCC;

use super::{changes, history, links, preview};
use crate::app::tag_doc::TagEntry;
use crate::fields;
use crate::theme;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place};

/// The panes a tag of `group` has. One with nothing to show is left out:
/// a tag with no preview has no Preview pane.
pub(in crate::ui) fn panes(group: FourCC, curve: bool) -> Vec<Pane> {
    let mut panes = Vec::new();
    if preview::has(group) {
        panes.push(Pane {
            top_height: Some(size::TAG_PREVIEW),
            ..Pane::new("preview", "Preview", Icon::Show, Place::Right)
        });
    }
    if curve {
        panes.push(Pane::new("curve", "Curve", Icon::Curve, Place::Right).size(size::RIGHT.0));
    }
    panes.push(Pane::new("changes", "Changes", Icon::Undo, Place::Below));
    panes.push(Pane::new("used-by", "Used by", Icon::Link, Place::Below));
    panes.push(Pane::new("uses", "Uses", Icon::Reference, Place::Below));
    panes.push(Pane::new("history", "History", Icon::Clock, Place::Below));
    panes
}

/// The panes beside a tag's bytes: what they mean has the whole height, and
/// the rest are its tabs.
pub(super) fn beside_bytes(curve: bool) -> Vec<Pane> {
    let mut all = vec![Pane::new("bytes", "Bytes", Icon::Bytes, Place::Right)];
    // A tag of no class has no preview.
    all.extend(panes(FourCC([0; 4]), curve));
    all.into_iter().map(|p| Pane { place: Place::Right, size: size::RIGHT.0, ..p }).collect()
}

/// The panes of the globals by what each value does: their areas at the left,
/// and what an area comes to over the changes where it has anything.
#[cfg(feature = "native")]
pub(super) fn beside_values(comes_to: bool) -> Vec<Pane> {
    let mut all = vec![Pane::new("globals", "Globals", Icon::Settings, Place::Left)];
    if comes_to {
        all.push(Pane::new("comes-to", "What it comes to", Icon::Graph, Place::Right));
    }
    all.extend(panes(FourCC([0; 4]), false));
    all
}

/// What the panes keep between frames.
#[derive(Default)]
pub(in crate::ui) struct Panes {
    pub(super) preview: preview::Preview,
    pub(super) enlarged: bool,
    links: links::Links,
    history: history::History,
    changed: usize,
}

impl Panes {
    /// Read what the tabs count, of the tag `t` in front. Once a frame.
    pub(in crate::ui) fn sync(&mut self, cx: &mut Cx<'_, '_>, t: &TagEntry) {
        let key = TagKey::new(t.group, t.name.clone());
        self.enlarged = self.preview.expanded(t.id) && !cx.app.frame.aside_folded && super::view_of(cx.app) == Some(super::View::Form);
        self.links.sync(cx.app, &mut cx.studio.tags, &key, t.id);
        // The Library's **What uses it** opened the tag.
        if std::mem::take(&mut cx.studio.library.show_uses) {
            cx.app.frame.aside_folded = false;
            cx.show_pane("used-by");
        }
        self.changed = changes::count(cx, t.id);
    }

    /// The count after pane `id`'s name.
    pub(in crate::ui) fn note(&self, id: &str) -> Option<String> {
        match id {
            "changes" => (self.changed > 0).then(|| self.changed.to_string()),
            "used-by" => self.links.count(links::Side::UsedBy),
            "uses" => self.links.count(links::Side::Uses),
            _ => None,
        }
    }

    /// The first `most` things that use the tag, for a list of them in
    /// another pane.
    pub(in crate::ui) fn users(&self, most: usize) -> Vec<links::User> {
        self.links.users(most)
    }

    /// Open `user` of the tag `t`, with the key that opens beside held or not.
    pub(in crate::ui) fn open_user(&self, cx: &mut Cx<'_, '_>, t: &TagEntry, user: &links::User) {
        let beside = cx.ui.io().key_ctrl() || cx.ui.io().key_super();
        links::open_user(cx.app, &TagKey::new(t.group, t.name.clone()), user, beside, cx.actions);
    }

    /// Pane `id` of tag `t`.
    pub(in crate::ui) fn draw(&mut self, id: &str, cx: &mut Cx<'_, '_>, t: &TagEntry) {
        let key = TagKey::new(t.group, t.name.clone());
        match id {
            "preview" => preview::draw(cx, &mut self.preview, t),
            "curve" => curve(cx),
            "changes" => changes::draw(cx, t.id),
            "used-by" => links::draw(cx, &mut self.links, links::Side::UsedBy, &key),
            "uses" => links::draw(cx, &mut self.links, links::Side::Uses, &key),
            _ => history::draw(cx, &mut self.history, t),
        }
    }
}

/// The docked curve editor shared with Material.
fn curve(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    let _round = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
    let (app, st, actions) = (&*cx.app, &mut cx.studio.tags, &mut *cx.actions);
    crate::ui::kit::pane::window::inset(ui, "##tag-side-curve", cx.room, || fields::curve::panel(ui, app.shown_tags(), &mut st.panel, actions));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(group: &[u8; 4], curve: bool) -> Vec<&'static str> {
        panes(FourCC(*group), curve).iter().map(|p| p.id).collect()
    }

    #[test]
    fn a_tag_with_nothing_to_preview_has_no_preview_pane() {
        assert_eq!(ids(b"bitm", false), ["preview", "changes", "used-by", "uses", "history"]);
        assert_eq!(ids(b"matg", false), ["changes", "used-by", "uses", "history"]);
    }

    #[test]
    fn the_bytes_have_every_pane_in_one_place() {
        let all = beside_bytes(true);
        assert_eq!(all.iter().map(|p| p.id).collect::<Vec<_>>(), ["bytes", "curve", "changes", "used-by", "uses", "history"]);
        assert!(all.iter().all(|p| p.place == Place::Right));
    }

    #[test]
    #[cfg(feature = "native")]
    fn the_globals_have_their_areas_at_the_left() {
        let ids = |comes_to| beside_values(comes_to).iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(true), ["globals", "comes-to", "changes", "used-by", "uses", "history"]);
        assert_eq!(ids(false), ["globals", "changes", "used-by", "uses", "history"]);
        assert_eq!(beside_values(true)[0].place, Place::Left);
    }

    #[test]
    fn a_curve_that_is_open_has_a_pane() {
        assert_eq!(ids(b"matg", true), ["curve", "changes", "used-by", "uses", "history"]);
    }
}
