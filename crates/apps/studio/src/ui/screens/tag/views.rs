//! Specialised tag views and links into the running game.
use super::{View, form, show};
use crate::app::shell::{Dest, LinkPage};
use crate::app::tag_doc::{Access, TagEntry};
use crate::app::Action;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

/// A live link is a destination, not a second, truncated object table.
/// Leave the tag on its previous view so Back cannot reopen Running game.
fn live(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let previous = cx.studio.tags.before_live.as_ref().filter(|(address, _)| cx.app.drawn_link().is_some_and(|l| l.address == *address));
    show(cx.app, previous.map_or("data", |(_, lens)| lens.as_str()));
    // The Objects page keeps its picked handle across filters. It resets
    // paging itself only when the query changes.
    cx.app.pairing.engine_live.set_filter(&t.name);
    let address = LinkPage::Objects.address();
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
        View::Form | View::Bytes | View::Values => return,
        View::Kind if cx.app.shows_model(cx.page) => return,
        View::Kind => {
            show(cx.app, View::Form.id());
            form::draw(cx, t);
        }
    }
}

/// How the weapon `t` is held is the VR page's.
fn grips(cx: &mut Cx<'_, '_>, t: &TagEntry) {
    let act = Some(("Open in VR", "The weapon in the hand, on the VR page"));
    if !feedback::empty(cx.ui, "tag-grips", Icon::Headset, "Held in a headset", "Its hands, its muzzle and its scope are set on the VR page", act, cx.room) {
        return;
    }
    let data = cx.app.data_root();
    let desk = &mut cx.app.vr_desk;
    desk.open_here(&data);
    match desk.choose_tag(&t.name) {
        Ok(()) => {
            desk.view = crate::app::vr_desk::View::Weapons;
            cx.actions.push(Action::Go(crate::app::shell::Dest::Key("vr".into())));
        }
        Err(why) => cx.app.info(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::graph::Address;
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

    /// The bar is drawn before the page: the view a press on it asks for is
    /// another screen's, and this one must not take the tag back to its form.
    #[test]
    fn the_bar_opens_the_editor_of_the_kind() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::blind([1440.0, 900.0]).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let map = scenario_edit::fixture::fixture_with_textured_bsp();
        let (mut app, ..) = tag_tests::opened_with_registry(dir.path(), map, tags::registry::Registry::builtin());
        // The tags are read as the first frames are drawn.
        h.frames(&mut app, 4).unwrap();
        app.frame.world_beside = Some(false);
        let shader = app.tags.tags().iter().find(|t| t.group.0 == *b"shad").unwrap().id;
        app.hop_to(app.tag_address(shader).unwrap(), "data");
        h.frames(&mut app, 4).unwrap();
        h.step(&mut app, &Step::Click("###tag-lens-0".into(), Button::Left)).unwrap();
        h.frames(&mut app, 4).unwrap();
        assert_eq!(app.drawn_link().unwrap().lens, "primary");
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
