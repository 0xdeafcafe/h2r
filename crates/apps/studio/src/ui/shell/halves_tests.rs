//! Two tags side by side: the one that rests changes nothing, a press in it
//! brings it to the front, and its cross gives the other all the room.

use std::sync::MutexGuard;

use super::*;
use crate::app::shell::LinkPage;
use crate::app::shell_tests::{Temp, app, kit_id};
use crate::app::tag_tests::weap_id;
use crate::app::{Action, Doc};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::kit::layout::Area;
use crate::ui::screens::tag;

struct Rig {
    h: Headless,
    app: App,
    _files: Temp,
    _turn: MutexGuard<'static, ()>,
}

fn weap() -> Page {
    Page::Doc(Doc::Tag(weap_id()))
}

fn kit() -> Page {
    Page::Doc(Doc::Tag(kit_id()))
}

impl Rig {
    /// A weapon and a kit open as their fields, the kit in front.
    fn new(name: &str) -> Option<Self> {
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let files = Temp::new(name);
        let h = Headless::new([1440.0, 900.0], 1.0).ok()?;
        let mut rig = Self { h, app: app(&files.0), _files: files, _turn: turn };
        for tag in [weap_id(), kit_id()] {
            rig.app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
            rig.wait(3);
            tag::show(&mut rig.app, "data");
            rig.wait(2);
        }
        Some(rig)
    }

    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.h.frame(&mut self.app, 1.0 / 60.0).unwrap();
        }
    }

    fn click(&mut self, at: &str) {
        self.h.step(&mut self.app, &Step::Click(at.into(), Button::Left)).unwrap();
        self.wait(3);
    }

    fn rect(&self, target: &str) -> Option<[f32; 4]> {
        self.h.scene.find(target).ok().map(|(r, _)| r)
    }
}

/// Everything that follows the page in front.
fn state(app: &App) -> impl PartialEq + std::fmt::Debug + use<> {
    let trail = app.doc_trail();
    (
        (app.front_page(), app.front_doc(), app.frame_view()["history"].clone(), (trail.0.to_vec(), trail.1)),
        (app.frame.chain.clone(), app.restore_snapshot(), app.tags.selected, app.log().len()),
        (app.doc_dirty(Doc::Tag(weap_id())), app.doc_dirty(Doc::Tag(kit_id())), app.tag_fields.clone(), app.tag_views.live.address.clone()),
    )
}

#[test]
fn a_document_that_rests_changes_nothing() {
    let Some(mut rig) = Rig::new("split-rests") else { return };
    rig.app.split_beside(weap(), Side::Right).unwrap();
    rig.wait(6);
    let split = rig.app.split().expect("it is split");
    assert_eq!((split.page, split.side, split.why.as_deref()), (weap(), Side::Right, None));
    let (front, rests) = (rig.rect("win:###screen-tag").unwrap(), rig.rect("win:###screen-tag-2").unwrap());
    assert!(front[2] < rests[0], "side by side: {front:?} {rests:?}");
    assert_eq!(front[1], rests[1], "level with each other");
    let before = state(&rig.app);
    for _ in 0..60 {
        rig.wait(1);
        assert!(rig.app.pairing.requests.is_empty(), "nothing is asked of a game");
        assert_eq!(state(&rig.app), before);
    }
    assert!(!rig.app.rests(), "and no page but the one in front is drawn after it");
}

#[test]
fn a_press_in_the_half_that_rests_brings_its_page_to_the_front() {
    let Some(mut rig) = Rig::new("split-press") else { return };
    rig.app.split_beside(weap(), Side::Right).unwrap();
    rig.wait(4);
    let before = rig.rect("win:###screen-tag-2").unwrap();
    rig.click("win:###screen-tag-2");
    assert_eq!(rig.app.front_page(), weap());
    let split = rig.app.split().expect("both are still shown");
    assert_eq!((split.page, split.side), (kit(), Side::Left), "the other rests where it stood");
    assert_eq!(rig.rect("win:###screen-tag-2"), Some(before), "nothing moved");
    // The cross over the one that rests leaves the one in front, alone.
    rig.click("##half-rests-Close");
    assert!(rig.app.split().is_none());
    assert_eq!(rig.app.front_page(), weap());
    assert!(rig.app.strip_pages().contains(&kit()), "its tab stays");
    assert!(rig.rect("win:###screen-tag-2").is_none());
}

#[test]
fn the_cross_over_the_page_in_front_shows_the_other_alone() {
    let Some(mut rig) = Rig::new("split-cross") else { return };
    // Moved to a side itself, the page in front stays in front.
    rig.app.split_beside(kit(), Side::Left).unwrap();
    rig.wait(4);
    let split = rig.app.split().unwrap();
    assert_eq!((rig.app.front_page(), split.page, split.side), (kit(), weap(), Side::Right));
    rig.click("##half-front-Close");
    assert_eq!((rig.app.front_page(), rig.app.split()), (weap(), None));
}

#[test]
fn the_split_waits_while_a_page_that_has_no_half_is_in_front() {
    let Some(mut rig) = Rig::new("split-waits") else { return };
    rig.app.split_beside(weap(), Side::Foot).unwrap();
    rig.wait(4);
    rig.app.open_page("shortcuts").unwrap();
    rig.wait(4);
    assert!(rig.app.split().is_some_and(|s| s.why.is_some()));
    assert!(rig.rect("win:###half-rests").is_none(), "it has all the room");
    rig.app.dispatch(Action::FocusDoc(Doc::Tag(kit_id())));
    rig.wait(4);
    assert!(rig.app.split().is_some_and(|s| s.why.is_none()));
    assert!(rig.rect("win:###half-rests").is_some());
    // A page of it that closes ends it.
    rig.app.dispatch(Action::CloseDoc(Doc::Tag(weap_id())));
    rig.wait(4);
    assert!(rig.app.split().is_none());
}

#[test]
fn a_page_that_cannot_stand_beside_another_says_why() {
    let Some(mut rig) = Rig::new("split-off") else { return };
    let shell = Shell::new();
    assert_eq!(shell.split_off(&mut rig.app, weap(), Side::Left), Ok(()));
    let home = shell.split_off(&mut rig.app, Page::Link(LinkPage::Home), Side::Left);
    assert_eq!(home, Err(NOT_BESIDE.to_owned()));
    tag::show(&mut rig.app, "bytes");
    let bytes = shell.split_off(&mut rig.app, weap(), Side::Left).unwrap_err();
    assert!(bytes.contains("Form"), "{bytes}");
}

#[test]
fn a_document_is_cut_in_two_at_each_side() {
    let r = Area::new([100.0, 50.0], [804.0, 604.0]);
    for side in Side::ALL {
        for share in [0.0, 0.3, 0.5, 1.0] {
            let [front, gap, rests] = cut(r, side, share);
            let along = usize::from(!side.upright());
            let (first, second) = if side.first() { (rests, front) } else { (front, rests) };
            assert_eq!(first.corners().0, r.corners().0);
            assert_eq!(first.corners().1[along], gap.corners().0[along]);
            assert_eq!(gap.size()[along], size::PANE_GAP);
            assert_eq!(gap.corners().1[along], second.corners().0[along]);
            assert_eq!(second.corners().1, r.corners().1);
            assert!(first.size()[along] >= size::LIST_SIDE_MIN && second.size()[along] >= size::LIST_SIDE_MIN);
        }
    }
    let [front, _, rests] = cut(Area::new([0.0, 0.0], [60.0, 40.0]), Side::Left, 0.5);
    assert!(front.width() > 0.0 && rests.width() > 0.0, "a room below both minima");
}

#[test]
fn a_split_gap_is_clipped_to_its_room() {
    let r = Area::new([10.0, 20.0], [2.0, 2.0]);
    for side in Side::ALL {
        let [front, gap, rests] = cut(r, side, 0.5);
        assert_eq!(gap, r);
        assert!(front.is_empty() && rests.is_empty());
        let (from, to) = r.corners();
        for half in [front, rests] {
            let (start, end) = half.corners();
            assert!((0..2).all(|i| start[i] >= from[i] && end[i] <= to[i]), "{half:?} outside {r:?}");
        }
    }
}
