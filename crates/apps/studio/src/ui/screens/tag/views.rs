//! Tag documents with a specialist view. Sound and structure documents
//! share the form's path and scope. Live opens Running game with a filter.

use dear_imgui_rs::Ui;
use super::{View, form, path, reach, show};
use crate::app::frame::{self, Link};
use crate::app::graph::Address;
use crate::app::shell::{Dest, LinkPage};
use crate::app::tag_doc::{Access, TagEntry};
use crate::app::{Action, App};
use crate::fields::{self, rich::DATA_TAB};
use crate::ui::Studio;
use crate::ui::console::TagRequest;
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::mid;
use crate::ui::kit::{bar, feedback, tabs, words};
use crate::ui::shell::Cx;
use crate::ui::tags::{self, keys, receipt};

/// The only views still hosted by the fallback frame. Keep the link's
/// lens identifiers so history and the numbered shortcuts agree.
fn options(link: &Link) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut views = Vec::new();
    if let Some(k) = frame::kind_tab_of(&link.address) {
        let name = if matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"sbsp") {
            "Structure"
        } else {
            k.label
        };
        views.push((name, "Shows the editor for this kind of tag", k.lens));
        for &(lens, label) in k.views.iter().skip(1) {
            views.push((label, "Shows the other view of this tag", lens));
        }
    }
    views.push(("Form", "Edits the fields by name", "data"));
    views.push(("Bytes", "Shows the same selection in the bytes", "bytes"));
    views
}

impl Studio {
    /// A single document bar, also at the narrowest split. The shell
    /// already owns Save, Saves to and travel through the document history.
    pub(in crate::ui) fn tag_head_rows(&mut self, ui: &Ui, app: &mut App, link: &Link, actions: &mut Vec<Action>) {
        const MORE: &str = "##tag-head-more-list";
        let Address::Tag { key, .. } = &link.address else { return };
        let entry = super::entry(app).cloned();
        if let Some(t) = &entry {
            self.tags.begin(app, t);
        } else {
            self.tags.show_view(app, &Address::tag(key).to_string());
        }
        self.tags.data_active = false;
        let [width, height] = ui.window_size();
        ui.set_cursor_screen_pos(ui.window_pos());
        bar::ground(ui, width, height);
        let [left, top] = ui.window_pos();
        let x = left + space::ICON;
        let y = mid(top, height, size::TOOL);
        let mut right = left + width - space::ICON - size::TOOL;
        ui.set_cursor_screen_pos([right, y]);
        if Tool::new("tag-head-more", Icon::More, "The whole tag", "Changes, live objects, copies and files").show(ui) {
            menu::open_below(ui, MORE, false);
        }
        if let Some(_menu) = menu::popup(ui, MORE) {
            let unsaved = entry.as_ref().filter(|t| t.access == Access::Edit)
                .map_or(0, |t| tags::changes::unsaved(app, &mut self.tags.changes, t.id));
            let can_open = entry.is_none().then_some("Open a level containing this tag first");
            let label = if unsaved > 0 { format!("Changes ({unsaved})") } else { "Changes".to_owned() };
            if MenuRow::new("tag-show-changes", &label).icon(Icon::Undo).does("Shows the Changes pane beside the form").off(can_open).show(ui) {
                show(app, "changes");
            }
            if MenuRow::new("tag-show-live", "Running game").icon(Icon::Controller).does("Shows live objects made from this tag").off(can_open).show(ui) {
                show(app, "live");
            }
            menu::rule(ui);
            let request = TagRequest::current(app);
            let chip = request.chip_width(ui);
            let compact = TagRequest::width_as(ui, false) + chip > width;
            request.draw_as(ui, compact, chip, actions);
            menu::rule(ui);
            let maps = app.index().ok().and_then(|ix| ix.reach(&link.address)).map(|m| m.len());
            self.tag_actions(ui, app, link, entry.as_ref(), unsaved, maps, actions);
        }
        let views = options(link);
        let on = views.iter().position(|v| v.2 == link.lens).unwrap_or(0);
        let labels: Vec<_> = views.iter().map(|&(words, tip, _)| (words, tip)).collect();
        let full = tabs::switch_width(ui, &labels);
        let picked = if right - x >= full + 280.0 {
            right -= full + space::ICON;
            ui.set_cursor_screen_pos([right, y]);
            tabs::switch(ui, "tag-lens", &labels, on)
        } else {
            let names: Vec<_> = views.iter().map(|v| v.0).collect();
            let w = (width * 0.3).clamp(68.0, 112.0);
            right -= w + space::ICON;
            ui.set_cursor_screen_pos([right, y]);
            let tip = Tip::new("Shown as", "Shows this tag in its editor, as fields or as bytes");
            Combo::new("tag-lens", tip, names[on], w).bar().choose(ui, &names, on)
        };
        if let Some(n) = picked.filter(|n| *n != on) {
            show(app, views[n].2);
        }
        self.tags.drawn = tags::SheetDrawn { top, bottom: top + height, first_row: None };
        let Some(t) = entry else {
            ui.set_cursor_screen_pos([x, y]);
            let name = key.path.rsplit('\\').next().unwrap_or(&key.path);
            words::muted(ui, words::fit_middle(ui, name, (right - x - space::WORD).max(1.0)));
            crate::ui::kit::tips::says(ui, &key.path);
            return;
        };
        let w = ((right - x) * 0.45).clamp(44.0, 200.0);
        right -= w + space::WORD;
        ui.set_cursor_screen_pos([right, y]);
        reach::draw(ui, app, &mut self.tags, t.id, w, keys::bound("scope"), actions);
        ui.set_cursor_screen_pos([x, mid(y, size::TOOL, size::BUTTON)]);
        path::draw(ui, app, &mut self.tags, t.id, (right - x - space::WORD).max(1.0), actions);
    }
}

/// A live link is a destination, not a second, truncated object table.
/// Leave the tag on its previous view so Back cannot reopen Running game.
fn live(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let previous = cx.studio.tags.before_live.as_ref().filter(|(address, _)| cx.app.drawn_link().is_some_and(|l| l.address == *address));
    show(cx.app, previous.map_or("data", |(_, lens)| lens.as_str()));
    // The Objects page keeps its picked handle across filters. It resets
    // paging itself only when the query changes.
    cx.app.pairing.engine_live.set_filter(&t.name);
    let address = LinkPage::Objects.address(&cx.app.write_target_name());
    cx.actions.push(Action::Go(Dest::Hop { address, lens: "primary".into() }));
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, t: &TagEntry, view: View) {
    cx.studio.tags.data_active = false;
    if let Access::None(why) = &t.access {
        return form::elsewhere(cx, t, why);
    }
    match view {
        View::Live => return live(cx, t),
        View::Grips => return grips(cx, t),
        View::Form | View::Bytes => return,
        View::Kind => {}
    }
    let ui = cx.ui;
    let (app, studio, actions) = (&mut *cx.app, &mut *cx.studio, &mut *cx.actions);
    let st = &mut studio.tags;
    let _dense = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
    crate::ui::kit::pane::window::inset(ui, "##tag-kind", cx.room, || {
        interact::panel(ui, interact::Panel::TagData);
        tags::access_band(ui, app, t);
        receipt::bands(ui, app, st, t, actions);
        st.panel.curve_docked = true;
        st.panel.block_keys |= fields::curve::is_open(&st.panel);
        tags::kind_view(ui, app, st, t.id, cx.gpu, &mut studio.map_list, actions);
        st.play_reference(app);
        if app.tag_fields.tab == DATA_TAB {
            show(app, View::Form.id());
        }
    });
}

/// How the weapon `t` is held is the VR page's.
fn grips(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let act = Some(("Open in VR", "The weapon in the hand, on the VR page"));
    if !feedback::empty(cx.ui, "tag-grips", Icon::Headset, "Held in a headset", "Its hands, its muzzle and its scope are set on the VR page", act, cx.room) {
        return;
    }
    let desk = &mut cx.app.vr_desk;
    desk.open_here();
    match desk.choose_tag(&t.name) {
        Ok(()) => {
            desk.view = crate::app::vr_desk::View::Weapons;
            cx.actions.push(Action::OpenPage("vr".into()));
        }
        Err(why) => cx.app.info(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Doc, tag_api, tag_tests};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn shared_edit_waits_for_the_dialog_and_cancel_keeps_the_value() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ..) = tag_tests::opened_with_registry(dir.path(), tag_tests::map(), tag_tests::registry());
        h.frames(&mut app, 4).unwrap();
        app.frame.world_beside = Some(false);
        let tag = tag_tests::weap_id();
        app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
        app.hop_to(app.tag_address(tag).unwrap(), "data");
        h.frames(&mut app, 4).unwrap();
        let action = tag_api::set_field(&app.tags, tag, "speed", &serde_json::json!(4.0)).unwrap();
        let why = format!("{} 0x40 is in data this tag shares with objects\\test\\kit: an edit here changes it too", crate::app::tag_doc::SHARED_PREFIX);
        for (button, speed) in [("###tag-shared-cancel", 2.5), ("###tag-shared-both", 4.0)] {
            assert!(app.hold_shared(crate::app::edit_target::TagsOf::Open, &action, &why));
            h.frames(&mut app, 3).unwrap();
            assert_eq!(tag_api::read_tag(&app.tags, tag).unwrap()["fields"]["speed"], serde_json::json!(2.5));
            h.step(&mut app, &Step::Click(button.into(), Button::Left)).unwrap();
            h.frames(&mut app, 3).unwrap();
            assert!(app.shared_ask(tag).is_none());
            assert_eq!(tag_api::read_tag(&app.tags, tag).unwrap()["fields"]["speed"], serde_json::json!(speed));
            assert!(h.scene.find("###tag-shared-both").is_err());
        }
    }

    #[test]
    fn following_live_preserves_the_picked_object_and_the_tag_view() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ..) = tag_tests::opened_with_registry(dir.path(), tag_tests::map(), tag_tests::registry());
        h.frames(&mut app, 4).unwrap();
        let tag = tag_tests::weap_id();
        app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
        app.hop_to(app.tag_address(tag).unwrap(), "bytes");
        h.frames(&mut app, 4).unwrap();
        app.pairing.engine_live.select(Some("weapon.e0000002".into()));
        show(&mut app, "live");
        h.frames(&mut app, 4).unwrap();
        let objects = &app.pairing.engine_live;
        assert_eq!(objects.filter, app.tags.tag(tag).unwrap().name);
        assert_eq!(objects.query.selected.as_deref(), Some("weapon.e0000002"));
        assert!(h.scene.find("##live-objects").is_err());
        assert!(app.frame.chain.links.iter().any(|link| matches!(link.address, Address::Tag { .. }) && link.lens == "bytes"));
    }
}
