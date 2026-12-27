//! What a split keeps as its pages change: which page rests and where, the
//! pressed half in front, a page of it closed, and nothing of it after a
//! restart. Which screens can stand beside another is
//! `ui/shell/halves_tests.rs`'s.

use map::TagId;

use super::*;
use crate::app::Action;
use crate::app::frame::TabOpen;
use crate::app::shell::LinkPage;
use crate::app::shell_tests::{Temp, app, kit_id};
use crate::app::tag_tests::weap_id;

const SHARE: f32 = 0.3;

fn tag(id: TagId) -> Page {
    Page::Doc(Doc::Tag(id))
}

fn focus(app: &mut App, id: TagId) {
    app.dispatch(Action::FocusDoc(Doc::Tag(id)));
}

/// A weapon and a kit open, the kit in front.
fn two_tags(files: &Temp) -> App {
    let mut app = app(&files.0);
    for id in [weap_id(), kit_id()] {
        app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    }
    assert_eq!(app.front_page(), tag(kit_id()));
    app
}

/// The same, with the weapon at rest at the right.
fn beside(files: &Temp) -> App {
    let mut app = two_tags(files);
    app.split_beside(tag(weap_id()), Side::Right).unwrap();
    app.frame.split.as_mut().unwrap().share = SHARE;
    assert!(!app.split_follows(true), "the page in front has not changed");
    app
}

/// The page that rests, and where.
fn rests(app: &App) -> Option<(Page, Side)> {
    app.split().map(|s| (s.page, s.side))
}

fn share(app: &App) -> f32 {
    app.split().unwrap().share
}

#[test]
fn the_page_in_front_stays_there_whichever_tab_is_moved() {
    let files = Temp::new("split-front");
    let mut app = two_tags(&files);
    let (chain, history) = (app.frame.chain.clone(), app.tabs.history().to_vec());
    app.split_beside(tag(weap_id()), Side::Right).unwrap();
    assert_eq!(rests(&app), Some((tag(weap_id()), Side::Right)));
    // Moved itself, the one in front has the document used last beside it.
    app.split_beside(tag(kit_id()), Side::Top).unwrap();
    assert_eq!(rests(&app), Some((tag(weap_id()), Side::Foot)));
    assert_eq!(app.front_page(), tag(kit_id()));
    assert_eq!((&app.frame.chain, app.tabs.history()), (&chain, history.as_slice()));
}

#[test]
fn the_sizes_are_kept_from_a_side_to_the_one_across() {
    let files = Temp::new("split-share");
    let mut app = beside(&files);
    app.split_beside(tag(weap_id()), Side::Left).unwrap();
    assert_eq!(share(&app), SHARE);
    app.split_beside(tag(weap_id()), Side::Top).unwrap();
    assert_eq!(share(&app), 0.5, "cut the other way they are even");
}

#[test]
fn only_an_open_tab_stands_beside_another() {
    let mut empty = App::new();
    let home = Page::Link(LinkPage::Home);
    assert_eq!(empty.split_beside(home, Side::Left), Err("Open a second document first".to_owned()));
    assert_eq!(empty.split_beside(tag(kit_id()), Side::Left), Err("That tab is not open".to_owned()));
    assert!(empty.split().is_none());

    let files = Temp::new("split-closed");
    let mut app = beside(&files);
    let before = app.split().cloned();
    assert!(app.split_beside(Page::Link(LinkPage::Films), Side::Left).is_err());
    assert_eq!(app.split().cloned(), before, "a refusal leaves the split as it was");
}

#[test]
fn the_half_pressed_comes_to_the_front_and_the_other_rests_where_it_stood() {
    let files = Temp::new("split-turn");
    let mut app = beside(&files);
    let kit = app.frame.chain.current().cloned();
    assert!(kit.is_some());
    app.split_turn();
    assert_eq!(app.front_page(), tag(weap_id()));
    assert!(app.split_follows(true));
    assert_eq!(rests(&app), Some((tag(kit_id()), Side::Left)));
    assert!((share(&app) - (1.0 - SHARE)).abs() < 1e-6, "neither changes its size");
    assert_eq!(app.split().unwrap().link, kit, "it rests on the link it was in front on");
    assert!(!app.split_follows(true), "it turns once");
    assert_eq!(rests(&app), Some((tag(kit_id()), Side::Left)));

    app.split_turn();
    assert!(app.split_follows(true));
    assert_eq!((app.front_page(), rests(&app)), (tag(kit_id()), Some((tag(weap_id()), Side::Right))));
    assert!((share(&app) - SHARE).abs() < 1e-6);
}

#[test]
fn a_page_of_the_split_that_closes_leaves_the_other_alone() {
    for (closed, left) in [(weap_id(), kit_id()), (kit_id(), weap_id())] {
        let files = Temp::new(&format!("split-close-{:x}", closed.0));
        let mut app = beside(&files);
        app.dispatch(Action::CloseDoc(Doc::Tag(closed)));
        assert!(!app.split_follows(true));
        assert!(app.split().is_none());
        assert_eq!(app.front_page(), tag(left));
        assert!(app.strip_pages().contains(&tag(left)));
    }
}

#[test]
fn a_split_that_ends_closes_neither_page() {
    let files = Temp::new("split-end");
    let mut app = beside(&files);
    let strip = app.strip_pages();
    app.split_end();
    assert!(app.split().is_none() && !app.split_follows(true));
    assert_eq!((app.front_page(), app.strip_pages()), (tag(kit_id()), strip));
}

#[test]
fn the_split_waits_behind_a_page_that_cannot_stand_beside_another() {
    let files = Temp::new("split-waits");
    let mut app = beside(&files);
    app.open_page("shortcuts").unwrap();
    assert!(!app.split_follows(false));
    assert_eq!(rests(&app), Some((tag(weap_id()), Side::Right)));
    // The page that rests comes forward: beside it the last that could.
    focus(&mut app, weap_id());
    assert!(app.split_follows(true));
    assert_eq!(rests(&app), Some((tag(kit_id()), Side::Left)));
}

#[test]
fn a_page_that_can_stand_there_takes_the_half_in_front() {
    let files = Temp::new("split-third");
    let mut app = beside(&files);
    app.open_page("skulls").unwrap();
    assert_eq!(app.front_page(), Page::Doc(Doc::Skulls));
    assert!(!app.split_follows(true));
    assert_eq!(rests(&app), Some((tag(weap_id()), Side::Right)));
    // The kit is not shown any more: closing it changes nothing.
    app.dispatch(Action::CloseDoc(Doc::Tag(kit_id())));
    assert!(!app.split_follows(true));
    focus(&mut app, weap_id());
    assert!(app.split_follows(true));
    assert_eq!(rests(&app), Some((Page::Doc(Doc::Skulls), Side::Left)));
}

#[test]
fn a_preview_does_not_take_the_tab_of_a_page_of_the_split() {
    let files = Temp::new("split-preview");
    let mut app = app(&files.0);
    app.dispatch(Action::OpenDoc(Doc::Tag(weap_id())));
    app.frame.tab_open = TabOpen::Preview;
    app.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
    let previews = |app: &App| app.tabs().iter().filter(|t| t.preview).count();
    assert_eq!(previews(&app), 1);
    app.split_beside(tag(weap_id()), Side::Right).unwrap();
    assert_eq!(previews(&app), 0);
}

#[test]
fn what_draws_the_page_at_rest_reads_and_changes_its_link_alone() {
    let files = Temp::new("split-drawing");
    let mut app = beside(&files);
    let chain = app.frame.chain.clone();
    let link = app.split().unwrap().link.clone();
    assert!(link.is_some() && link.as_ref() != chain.current());
    assert_eq!(app.drawn_link(), chain.current());
    let (front, left) = app.drawing(link.clone(), |app| {
        assert!(app.rests());
        assert_eq!(app.drawn_link(), link.as_ref());
        app.drawn_link_mut().unwrap().lens = "bytes".to_owned();
        app.front_page()
    });
    assert_eq!(front, tag(kit_id()), "the front is the front while the other draws");
    assert_eq!(left.unwrap().lens, "bytes");
    assert!(!app.rests());
    assert_eq!((app.drawn_link(), &app.frame.chain), (chain.current(), &chain));
}

#[test]
fn a_split_is_not_kept_over_a_restart() {
    let mut app = App::new();
    app.open_page("skulls").unwrap();
    app.open_page("campaigns").unwrap();
    let before = app.restore_snapshot();
    app.split_beside(Page::Doc(Doc::Skulls), Side::Right).unwrap();
    assert_eq!(app.restore_snapshot(), before, "nothing of it is written");
    let mut next = App::new();
    next.apply_restore(&app.restore_snapshot());
    assert!(next.split().is_none());
}
