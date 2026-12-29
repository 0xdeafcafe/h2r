//! The panes of the Shortcuts page, the smallest whole screen, and the
//! window's own at its foot.

use std::sync::MutexGuard;

use dear_imgui_rs::Key;

use super::*;
use crate::app::Action;
use crate::app::frame::Drawer;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const PLACES: &str = "win:###pane-shortcuts-places";
const PROBLEMS: &str = "win:###pane-window-problems";

#[test]
fn the_top_pane_can_ask_for_height_without_changing_the_column_width() {
    let preview = Pane::new("preview", "Preview", crate::ui::kit::icon::Icon::Show, Place::Right);
    let changes = Pane::new("changes", "Changes", crate::ui::kit::icon::Icon::Undo, Place::Below);
    let mut items = [Item { pane: preview, kind: Kind::Own, leads: true }, Item { pane: changes, kind: Kind::Own, leads: true }];
    let groups = [Group { place: Place::Right, here: vec![0], on: 0 }, Group { place: Place::Below, here: vec![1], on: 0 }];
    assert_eq!(usual(&items, &groups, Place::Below, 768.0), changes.size);
    items[0].pane.top_height = Some(size::TAG_PREVIEW);
    assert_eq!(usual(&items, &groups, Place::Below, 768.0), 448.0);
    assert_eq!(usual(&items, &groups, Place::Right, 768.0), preview.size);
}

struct Rig {
    h: Headless,
    app: App,
    _turn: MutexGuard<'static, ()>,
}

impl Rig {
    fn new() -> Option<Self> {
        let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let h = Headless::new([1400.0, 900.0], 1.0).ok()?;
        let mut rig = Self { h, app: App::new(), _turn: turn };
        rig.app.dispatch(Action::OpenPage("shortcuts".into()));
        rig.wait();
        Some(rig)
    }

    /// Long enough for the keyboard to reach where it was sent.
    fn wait(&mut self) {
        for _ in 0..5 {
            self.h.frame(&mut self.app, 1.0 / 60.0).unwrap();
        }
    }

    fn step(&mut self, step: Step) {
        self.h.step(&mut self.app, &step).unwrap();
        self.wait();
    }

    fn click(&mut self, at: &str) {
        self.step(Step::Click(at.into(), Button::Left));
    }

    fn alt(&mut self, key: Key) {
        self.h.hold(Key::ModAlt, true);
        self.step(Step::Key(key, 1));
        self.h.hold(Key::ModAlt, false);
        self.wait();
    }

    fn rect(&self, target: &str) -> Option<[f32; 4]> {
        self.h.scene.find(target).ok().map(|(r, _)| r)
    }

    fn drag(&mut self, from: [f32; 2], by: [f32; 2]) {
        self.step(Step::Move(format!("{},{}", from[0], from[1])));
        self.step(Step::Down);
        self.step(Step::Move(format!("{},{}", from[0] + by[0], from[1] + by[1])));
        self.step(Step::Up);
    }

    fn drag_item(&mut self, target: &str, by: [f32; 2]) {
        let [left, top, right, bottom] = self.rect(target).expect(target);
        self.drag([(left + right) * 0.5, (top + bottom) * 0.5], by);
    }

    fn has(&self) -> Part {
        self.h.studio.shell.has
    }

    fn pick(&mut self, id: &'static str) {
        self.h.studio.shell.pick(id);
        self.wait();
    }
}

/// Over every screen, with all the shared panes beside it: what starts in
/// front at the left is the page's own where it has one.
#[test]
fn no_page_with_a_pane_of_its_own_at_the_left_starts_on_the_library() {
    use crate::app::Doc;
    use crate::app::game_setup::game_type::Lens;
    use crate::app::shell_tests::{Temp, app};
    use crate::app::tag_tests::weap_id;

    let files = Temp::new("own-left");
    // A tag and a game type are open, for the pages that have panes only then.
    let mut app = app(&files.0);
    app.dispatch(Action::OpenDoc(Doc::Tag(weap_id())));
    app.dispatch(Action::FocusDoc(Doc::Tag(weap_id())));
    app.sync_bench();
    app.game_setup.game_type.lens = Lens::Presets;
    let shell = Shell::new();
    let mut had = Vec::new();
    for (n, screen) in shell.screens.iter().enumerate() {
        let shared = shell.shared.iter().enumerate().map(|(i, p)| Item { pane: p.pane(), kind: Kind::Shared(i), leads: true });
        let own = screen.panes(&app).into_iter().map(|pane| Item { pane, kind: Kind::Own, leads: true });
        let items: Vec<Item> = shared.chain(own).collect();
        let here: Vec<usize> = (0..items.len()).filter(|&i| items[i].pane.place == Place::Left).collect();
        let front = &items[here[shell.starts(Some(n), Place::Left, &items, &here)]];
        if here.iter().any(|&i| matches!(items[i].kind, Kind::Own)) {
            assert!(matches!(front.kind, Kind::Own), "{} starts on {}", screen.id(), front.pane.id);
            had.push(screen.id());
        } else if screen.id() == "tag" {
            assert_eq!(front.pane.id, LIBRARY, "a tag as its fields has none of its own");
        }
    }
    for id in ["campaigns", "skulls", "game-type", "clip"] {
        assert!(had.contains(&id), "{id} has one: {had:?}");
    }
}

/// The first tab at the left is what is in the document in front, then the
/// Library and the Package.
#[test]
fn the_library_and_the_package_follow_the_pages_own_tab() {
    let app = App::new();
    let shell = Shell::new();
    let left = |n: Option<usize>| -> Vec<&'static str> {
        shell.items(n, &app, Page::World, false).iter().filter(|i| i.pane.place == Place::Left).map(|i| i.pane.id).collect()
    };
    assert_eq!(left(None), [LIBRARY, "package"], "no level is open");
    let campaigns = shell.screens.iter().position(|s| s.id() == "campaigns");
    assert_eq!(left(campaigns), ["saved", LIBRARY, "package"]);

    let own = shell.screens.iter().position(|s| s.id() == "package");
    let items = shell.items(own, &app, Page::Doc(crate::app::Doc::Package), false);
    let tabs: Vec<_> = items.iter().filter(|i| i.pane.place == Place::Left).map(|i| i.pane.words).collect();
    assert_eq!(tabs, ["Library", "Package"], "the list of packages is the Package there");
}

#[test]
fn a_pane_let_go_docks_where_the_side_says() {
    let none = |_: Place| false;
    let all = |_: Place| true;
    let cases = [
        (None, Side::Left, Some(Place::Left)),
        (None, Side::Right, Some(Place::Right)),
        (None, Side::Foot, Some(Place::Foot)),
        (None, Side::Middle, None),
        (Some(Place::Left), Side::Middle, Some(Place::Left)),
        (Some(Place::Left), Side::Foot, None),
        (Some(Place::Right), Side::Foot, Some(Place::Below)),
        (Some(Place::Below), Side::Top, Some(Place::Right)),
    ];
    for (on, side, to) in cases {
        assert_eq!(landing(on, side, none), to, "{on:?} {side:?}");
    }
    assert_eq!(landing(Some(Place::Right), Side::Foot, all), None, "there is a pane below already: beside its tab instead");
}

#[test]
fn the_seven_foot_panes_appear_in_drawing_order() {
    let Some(mut rig) = Rig::new() else { return };
    let mut left = 0.0;
    for id in ["problems", "jobs", "changes", "limits", "review", "console", "chat"] {
        let rect = rig.rect(&format!("##edge-row>###edge-{id}")).expect(id);
        assert!(rect[0] >= left, "{id}: {rect:?}");
        left = rect[2];
    }
    for id in ["changes", "limits", "review"] {
        rig.pick(id);
        assert_eq!(rig.app.frame.drawer, Drawer::parse(id));
        assert!(rig.rect(&format!("win:###pane-window-{id}")).is_some(), "{id}");
    }
}

/// assistant.png: a tall pane at the right. Docked elsewhere, it comes back
/// there.
#[test]
fn chat_at_the_foot_brings_the_assistant_to_its_own_place() {
    const PANE: &str = "win:###pane-shortcuts-assistant";
    let Some(mut rig) = Rig::new() else { return };
    let page = rig.rect("win:###screen-shortcuts").unwrap();
    rig.click("##edge-row>###edge-chat");
    let [left, top, right, bottom] = rig.rect(PANE).expect("the assistant");
    assert!(left > 700.0 && right > 1390.0, "at the right: {left} to {right}");
    assert!(bottom - top > page[3] - page[1], "as tall as the page: {top} to {bottom}");
    assert!(rig.app.frame.drawer.is_none());
    assert!(rig.rect("##edge-row>###edge-chat").is_none(), "its word goes from the foot");

    rig.click("##assistant-Close");
    assert!(rig.rect(PANE).is_none());
    rig.app.frame.panes.edit("shortcuts").dock("assistant", Place::Left, Place::Right);
    rig.app.frame.drawer = Some(Drawer::Chat);
    rig.wait();
    assert!(rig.rect(PANE).expect("the assistant again")[0] < 100.0, "where it was docked");
}

/// The assistant is not put behind the next page's own pane, and that pane is
/// back in front once it was picked over the assistant.
#[test]
fn the_assistant_stays_in_front_when_another_page_comes() {
    let Some(mut rig) = Rig::new() else { return };
    let mut open = |rig: &mut Rig, page: &str| {
        rig.app.dispatch(Action::OpenPage(page.into()));
        rig.wait();
        let panes = &rig.app.frame.panes;
        [panes.rect("assistant").is_some(), panes.rect("setup").is_some()]
    };
    assert_eq!(open(&mut rig, "training"), [false, true], "Setup is its own");
    open(&mut rig, "shortcuts");
    rig.app.frame.assistant.front = true;
    rig.wait();
    assert_eq!(open(&mut rig, "training"), [true, false], "Setup covers the assistant");
    // What a click in the page shows does not cover it either.
    rig.h.studio.shell.reveal(&mut rig.app, "setup");
    rig.wait();
    assert!(rig.app.frame.panes.rect("assistant").is_some());

    open(&mut rig, "shortcuts");
    rig.click("##assistant-Close");
    assert_eq!(open(&mut rig, "training"), [false, true]);
    rig.app.frame.assistant.front = true;
    rig.wait();
    rig.pick("setup");
    assert_eq!(rig.app.frame.panes.rect("assistant"), None, "a pane that is picked comes in front");
}

/// A word at the window's edge slides its pane out over the page with the
/// keyboard in it; Escape and a click on the page put it away.
#[test]
fn a_pane_put_away_slides_out_until_the_keyboard_leaves_it() {
    let Some(mut rig) = Rig::new() else { return };
    assert!(rig.rect(PROBLEMS).is_none(), "the window's own start put away");
    let page = rig.rect("win:###screen-shortcuts").unwrap();
    rig.click("##edge-row>###edge-problems");
    assert!(rig.rect(PROBLEMS).is_some());
    assert_eq!(rig.has(), Part::Out);
    assert_eq!(rig.rect("win:###screen-shortcuts"), Some(page), "it lies over the page");
    assert_eq!(rig.app.frame.drawer, None, "it is not docked");
    rig.step(Step::Key(Key::Escape, 1));
    assert!(rig.rect(PROBLEMS).is_none(), "Escape puts it away");
    assert_eq!(rig.has(), Part::Document);

    rig.click("##edge-row>###edge-problems");
    rig.click("win:###screen-shortcuts@700,200");
    assert!(rig.rect(PROBLEMS).is_none(), "so does a click on the page");
}

/// The pin docks what slid out, and puts away what is docked. A docked pane
/// takes its room from the page and the others are its tabs.
#[test]
fn the_pin_docks_a_pane_and_puts_it_away() {
    let Some(mut rig) = Rig::new() else { return };
    let page = rig.rect("win:###screen-shortcuts").unwrap();
    rig.click("##edge-row>###edge-problems");
    rig.click("##problems-Pin");
    assert_eq!(rig.app.frame.drawer, Some(Drawer::Problems));
    let docked = rig.rect("win:###screen-shortcuts").unwrap();
    assert!(docked[3] < page[3], "{docked:?} {page:?}");
    assert!(rig.rect("win:##edge-row").is_none(), "none is put away");
    rig.click("##problems-Hide");
    assert_eq!(rig.app.frame.drawer, None);
    assert_eq!(rig.rect("win:###screen-shortcuts"), Some(page));
}

#[test]
fn dragging_the_open_output_edge_and_pinning_on_the_first_press() {
    let mut rig = Rig::new().expect("headless Studio");
    let output = "win:###pane-window-jobs";
    let page = "win:###screen-shortcuts";
    let before = rig.rect(page).unwrap();
    rig.click("##edge-row>###edge-jobs");
    let [x, y, right, bottom] = rig.rect(output).unwrap();
    rig.drag([(x + right) * 0.5, y + size::PANE_GAP * 0.5], [0.0, -72.0]);
    let grown = rig.rect(output).expect("a drag keeps the drawer open");
    assert!((grown[1] - (y - 72.0)).abs() <= 2.0, "{grown:?}, was {y} to {bottom}");
    assert_eq!(rig.rect(page), Some(before));
    rig.click("##jobs-Pin");
    assert_eq!(rig.app.frame.drawer, Some(Drawer::Jobs));
    let docked = rig.rect(output).unwrap();
    assert_eq!(docked[3] - docked[1], grown[3] - grown[1]);
    assert!(rig.rect(page).unwrap()[3] < before[3]);
}

#[test]
fn each_side_drawer_keeps_its_size_when_it_docks_and_resets_at_the_grip() {
    let page = "win:###screen-shortcuts";
    let grip = "##drawer-grip-places";
    for (side, edge, drag) in [
        (Place::Left, "##edge-side>###edge-places", [64.0, 0.0]),
        (Place::Right, "##edge-row>###edge-places", [-64.0, 0.0]),
    ] {
        let mut rig = Rig::new().expect("headless Studio");
        rig.app.frame.panes.edit("shortcuts").dock("places", side, Place::Left);
        rig.wait();
        rig.click("##places-Hide");
        let document = rig.rect(page).unwrap();
        rig.click(edge);
        let width = |rig: &Rig| {
            let [left, _, right, _] = rig.rect(PLACES).expect("Places stays open");
            right - left
        };
        let usual = width(&rig);
        rig.drag_item(grip, drag);
        assert_eq!(width(&rig), usual + 64.0, "{side:?}");
        assert_eq!(rig.rect(page), Some(document), "{side:?}");
        rig.click("##places-Pin");
        assert_eq!(width(&rig), usual + 64.0, "{side:?}");
        assert_ne!(rig.rect(page), Some(document), "{side:?}");
        rig.click("700,300");
        assert_eq!(width(&rig), usual + 64.0, "a pinned pane keeps its room");

        let splitter = format!("win:###splitter-{}", side.id());
        rig.step(Step::Click(splitter, Button::Double));
        assert_eq!(width(&rig), usual, "{side:?}");
        rig.click("##places-Hide");
        rig.click(edge);
        rig.drag_item(grip, drag);
        rig.step(Step::Click(grip.into(), Button::Double));
        assert_eq!(width(&rig), usual, "{side:?}");
        rig.click("700,300");
        assert!(rig.rect(PLACES).is_none(), "{side:?}");
    }
}

#[test]
fn the_foot_drawers_keep_separate_heights_across_a_session_restore() {
    let mut rig = Rig::new().expect("headless Studio");
    let jobs = "win:###pane-window-jobs";
    let height = |rig: &Rig, pane: &str| {
        let [_, y, _, bottom] = rig.rect(pane).expect(pane);
        bottom - y
    };
    rig.click("##edge-row>###edge-jobs");
    let usual = height(&rig, jobs);
    rig.drag_item("##drawer-grip-jobs", [0.0, -90.0]);
    rig.click("##edge-row>###edge-jobs");
    rig.click("##edge-row>###edge-problems");
    assert_eq!(height(&rig, PROBLEMS), usual, "each pane has its own height");
    rig.drag_item("##drawer-grip-problems", [0.0, 500.0]);
    assert_eq!(height(&rig, PROBLEMS), 80.0);
    rig.click("##problems-Close");

    let saved = rig.app.restore_snapshot();
    rig.app = App::new();
    rig.app.apply_restore(&saved);
    rig.app.dispatch(Action::OpenPage("shortcuts".into()));
    rig.h.studio.shell = Shell::new();
    rig.wait();
    rig.click("##edge-row>###edge-jobs");
    assert_eq!(height(&rig, jobs), usual + 90.0);
    rig.click("##jobs-Pin");
    let splitter = "win:###splitter-foot";
    rig.drag_item(splitter, [0.0, -32.0]);
    assert_eq!(height(&rig, jobs), usual + 122.0);
    rig.step(Step::Click(splitter.into(), Button::Double));
    assert_eq!(height(&rig, jobs), usual);
    assert_eq!(rig.app.frame.panes.pane_size(WINDOW, "problems", Place::Foot), Some(Some(80.0)));
}

#[test]
fn an_outside_press_leaves_running_output_open_until_it_is_closed_explicitly() {
    let mut rig = Rig::new().expect("headless Studio");
    let dir = tempfile::tempdir().unwrap();
    rig.app.jobs.tour_entry(dir.path(), "check-package", "running", "Checking the package", Some(0.5)).unwrap();
    let jobs = "win:###pane-window-jobs";
    rig.click("##edge-row>###edge-jobs");
    rig.click("win:###screen-shortcuts@700,100");
    assert!(rig.rect(jobs).is_some());
    rig.app.dispatch(Action::ShowHome);
    rig.wait();
    assert!(rig.rect(jobs).is_some(), "running work stays in view across pages");
    rig.click("##jobs-Close");
    assert!(rig.rect(jobs).is_none());
    assert!(rig.app.jobs.running().next().is_some(), "closing the panel leaves the work running");
}

#[test]
fn the_pane_menu_sends_the_arrows_and_return_to_the_grip() {
    let mut rig = Rig::new().expect("headless Studio");
    let height = |rig: &Rig| {
        let [_, y, _, bottom] = rig.rect(PROBLEMS).expect("Problems stays open");
        bottom - y
    };
    rig.click("##edge-row>###edge-problems");
    for pinned in [false, true] {
        if pinned {
            rig.click("##problems-Pin");
        }
        let usual = height(&rig);
        rig.click("##problems-Pane menu");
        rig.click("###menu-pane-resize");
        rig.step(Step::Key(Key::UpArrow, 1));
        assert_eq!(height(&rig), usual + 8.0, "pinned: {pinned}");
        rig.step(Step::Key(Key::Enter, 1));
        assert_eq!(height(&rig), usual, "pinned: {pinned}");
    }
}

#[test]
fn shell_panel_uses_the_same_pin_and_saved_sizes_as_the_drawer() {
    use serde_json::json;
    use studio_proto::method;

    let mut rig = Rig::new().expect("headless Studio");
    let mut api = crate::api::Api::new();
    let jobs = "win:###pane-window-jobs";
    let set = |api: &mut crate::api::Api, rig: &mut Rig, state| {
        let result = api.call(&mut rig.app, method::SHELL_PANEL, state).unwrap();
        rig.wait();
        result
    };
    set(&mut api, &mut rig, json!({"panel":"jobs", "size":420, "pinned":true}));
    let [_, top, _, bottom] = rig.rect(jobs).unwrap();
    assert_eq!(bottom - top, 420.0);
    set(&mut api, &mut rig, json!({"panel":"jobs", "pinned":false}));
    assert!(rig.rect(jobs).is_none());
    rig.click("##edge-row>###edge-jobs");
    let [_, top, _, bottom] = rig.rect(jobs).unwrap();
    assert_eq!(bottom - top, 420.0);
    set(&mut api, &mut rig, json!({"panel":"jobs", "size":null}));
    let [_, top, _, bottom] = rig.rect(jobs).unwrap();
    assert_eq!(bottom - top, size::DRAWER_HEIGHT);
}

/// Option and a number go to a docked pane, Option and 0 to the document,
/// and the document's tab is only lit while the document has the keyboard.
#[test]
fn the_keys_move_between_the_document_and_its_panes() {
    let Some(mut rig) = Rig::new() else { return };
    assert_eq!(rig.has(), Part::Document);
    rig.alt(Key::Key1);
    assert_eq!(rig.has(), Part::Pane(Place::Left));
    rig.alt(Key::Key0);
    assert_eq!(rig.has(), Part::Document);
    rig.alt(Key::F6);
    assert_eq!(rig.has(), Part::Pane(Place::Left));
    rig.step(Step::Key(Key::Escape, 1));
    assert_eq!(rig.has(), Part::Document, "Escape leaves a pane");
}

/// F11 leaves the document alone and brings the panes back, and so does a
/// double click on the document's tab. A pane asked for brings them all.
#[test]
fn every_pane_folds_away_and_comes_back() {
    let Some(mut rig) = Rig::new() else { return };
    let (pane, page) = (rig.rect(PLACES).unwrap(), rig.rect("win:###screen-shortcuts").unwrap());
    rig.step(Step::Key(Key::F11, 1));
    assert!(rig.rect(PLACES).is_none());
    assert!(rig.rect("win:###screen-shortcuts").unwrap()[0] < page[0], "the document takes the room");
    assert!(rig.app.frame.panes.layout("shortcuts").away.is_empty(), "the arrangement is as it was");
    rig.click("##edge-side>###edge-places");
    assert_eq!(rig.has(), Part::Out, "one slides out while the rest stay away");
    rig.step(Step::Key(Key::F11, 1));
    assert_eq!((rig.rect(PLACES), rig.rect("win:###screen-shortcuts")), (Some(pane), Some(page)));

    rig.step(Step::Key(Key::F11, 1));
    rig.alt(Key::Key1);
    assert_eq!((rig.rect(PLACES), rig.has()), (Some(pane), Part::Pane(Place::Left)));

    let tab = "##document-tabs>###page-shortcuts";
    rig.step(Step::Click(tab.into(), Button::Double));
    assert!(rig.rect(PLACES).is_none());
    rig.step(Step::Click(tab.into(), Button::Double));
    assert_eq!(rig.rect(PLACES), Some(pane));
}

/// The Library and the Package are beside every page, the Level with one
/// open. The left put away leaves their names down the window's side, on
/// this page and the next.
#[test]
fn nothing_hides_the_names_at_the_left() {
    let Some(mut rig) = Rig::new() else { return };
    let app = App::new();
    let shell = Shell::new();
    let left = |n: Option<usize>, page: Page| -> Vec<&'static str> {
        shell.items(n, &app, page, false).iter().filter(|i| i.pane.place == Place::Left).map(|i| i.pane.id).collect()
    };
    for page in [Page::World, Page::Link(crate::app::shell::LinkPage::Home), Page::Link(crate::app::shell::LinkPage::Settings)] {
        assert_eq!(left(None, page), [LIBRARY, "package"], "{page:?}");
    }
    // A package's own page has the list of them all in the Package's place.
    let own = Page::Doc(crate::app::Doc::Package);
    assert_eq!(left(shell.screen_of(&app, own), own), [LIBRARY, crate::app::panes::PACKAGES]);
    let names = ["##edge-side>###edge-places", "##edge-side>###edge-library", "##edge-side>###edge-package"];
    assert!(rig.rect(names[1]).is_none(), "docked, they are its tabs");
    rig.app.frame.panes.put_away("shortcuts", Place::Left);
    rig.wait();
    let at = names.map(|name| rig.rect(name).expect(name));
    assert!(at.windows(2).all(|p| p[0][3] <= p[1][1]) && at.iter().all(|r| r[3] - r[1] > r[2] - r[0]), "{at:?}");
    rig.app.dispatch(Action::ShowHome);
    rig.wait();
    assert!(rig.rect(names[1]).is_some() && rig.rect(names[2]).is_some(), "Home keeps them");
    rig.click(names[1]);
    assert!(rig.rect("win:###pane-home-library").is_some() || rig.has() == Part::Out);
    // Closing it from the Window menu puts it away, no more.
    rig.app.frame.panes.show("home", LIBRARY, Place::Left);
    rig.wait();
    assert!(rig.rect(names[1]).is_none());
    rig.pick(LIBRARY);
    assert!(rig.rect(names[1]).is_some());
}

/// Home folds the Library and the Package to their names and a page brings
/// them back, in the frame that shows it. What is folded or unfolded by
/// hand holds for that place.
#[test]
fn home_folds_the_left_and_a_page_unfolds_it() {
    let Some(mut rig) = Rig::new() else { return };
    let [name, home] = ["##edge-side>###edge-library", "win:###screen-home"];
    let docked = |rig: &Rig| rig.app.frame.panes.seen.iter().any(|p| p.id == LIBRARY && p.docked);
    assert!(rig.rect(PLACES).is_some() && docked(&rig));

    rig.app.dispatch(Action::ShowHome);
    rig.h.frame(&mut rig.app, 1.0 / 60.0).unwrap();
    assert!(!docked(&rig) && rig.rect(name).is_some(), "folded at once, the names stay");
    let wide = rig.rect(home).expect("Home");
    rig.wait();
    assert_eq!(rig.rect(home), Some(wide), "Home is laid out once, at its new width");

    // Slid out and pinned by hand, it stays on Home.
    rig.click(name);
    assert_eq!(rig.has(), Part::Out);
    rig.click("##library-Pin");
    assert!(docked(&rig) && rig.rect(home).unwrap()[0] > wide[0]);
    rig.app.dispatch(Action::OpenPage("shortcuts".into()));
    rig.wait();
    assert!(docked(&rig));
    rig.click("##places-Hide");
    assert!(!docked(&rig));
    rig.app.dispatch(Action::ShowHome);
    rig.wait();
    assert!(docked(&rig), "the page's choice is not Home's");

    rig.click("##library-Hide");
    rig.app.dispatch(Action::OpenPage("shortcuts".into()));
    rig.wait();
    assert!(!docked(&rig), "nor Home's the page's");
}

/// An agent folds every pane with no window to press in, and what brings
/// one back here is told to the App.
#[test]
fn the_app_folds_the_panes_and_hears_when_one_comes_back() {
    let Some(mut rig) = Rig::new() else { return };
    let docked = |rig: &Rig| rig.app.frame.panes.seen.iter().any(|p| p.id == LIBRARY && p.docked);
    assert!(docked(&rig));
    rig.app.frame.panes.folded = true;
    rig.wait();
    assert!(!docked(&rig) && rig.app.frame.panes.folded);
    rig.app.frame.library.focus = true;
    rig.wait();
    assert!(docked(&rig) && !rig.app.frame.panes.folded);
}

/// Cmd and ; goes to the pane at the left, from away too: to its search
/// when it has one (`the_left_panes_search_has_a_key`), else to its rows.
#[test]
fn the_left_pane_with_no_search_takes_the_keyboard_itself() {
    let Some(mut rig) = Rig::new() else { return };
    rig.app.frame.panes.put_away("shortcuts", Place::Left);
    rig.wait();
    assert!(rig.rect(PLACES).is_none());
    rig.h.hold(Key::ModCtrl, true);
    rig.step(Step::Key(Key::Semicolon, 1));
    rig.h.hold(Key::ModCtrl, false);
    rig.wait();
    rig.wait();
    assert!(rig.rect(PLACES).is_some());
    assert_eq!(rig.has(), Part::Pane(Place::Left));
}

#[test]
fn the_gap_beside_a_pane_sizes_it_and_a_double_click_gives_its_usual_size() {
    let Some(mut rig) = Rig::new() else { return };
    let width = |rig: &Rig| rig.rect(PLACES).map(|r| r[2] - r[0]).unwrap();
    let usual = width(&rig);
    let [x, y, right, bottom] = rig.rect("win:###splitter-left").unwrap();
    let middle = [(x + right) * 0.5, (y + bottom) * 0.5];
    rig.step(Step::Move(format!("{},{}", middle[0], middle[1])));
    rig.step(Step::Down);
    rig.step(Step::Move(format!("{},{}", middle[0] + 60.0, middle[1])));
    rig.step(Step::Up);
    assert!((width(&rig) - usual - 60.0).abs() <= 2.0, "{} from {usual}", width(&rig));
    rig.step(Step::Click("win:###splitter-left".into(), Button::Double));
    assert_eq!(width(&rig), usual);
    assert!(rig.app.frame.panes.layout("shortcuts").sizes.is_empty(), "nothing is kept for the usual size");
}

/// A pane closed is brought back by the Window menu where it was moved to.
#[test]
fn a_closed_pane_comes_back_where_it_was_moved() {
    let Some(mut rig) = Rig::new() else { return };
    rig.app.frame.panes.edit("shortcuts").dock("places", Place::Right, Place::Left);
    rig.wait();
    let page = rig.rect("win:###screen-shortcuts").unwrap();
    assert!(rig.rect(PLACES).unwrap()[0] >= page[2], "it is at the right of the document");
    rig.click("##places-Close");
    assert!(rig.rect(PLACES).is_none());
    rig.pick("places");
    assert!(rig.rect(PLACES).unwrap()[0] >= page[2]);
    assert_eq!(rig.has(), Part::Pane(Place::Right), "it comes back with the keyboard");
    rig.pick("places");
    assert!(rig.rect(PLACES).is_none(), "picked while it shows, it closes");
}

/// A double click on a title fills the window with the pane, and another
/// puts the rest back.
#[test]
fn a_title_double_clicked_fills_the_window() {
    let Some(mut rig) = Rig::new() else { return };
    let before = rig.rect(PLACES).unwrap();
    rig.step(Step::Click("###places".into(), Button::Double));
    let filled = rig.rect(PLACES).unwrap();
    assert!(filled[2] - filled[0] > 1300.0, "{filled:?}");
    assert!(rig.rect("win:###screen-shortcuts").is_none());
    rig.step(Step::Click("###places".into(), Button::Double));
    assert_eq!(rig.rect(PLACES), Some(before));
}
