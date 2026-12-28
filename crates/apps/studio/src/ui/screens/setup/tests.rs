//! The Skulls and Campaigns pages as a person works them. What an edit does
//! to a set or a campaign, and Save, are `app::game_setup`'s own tests.

use dear_imgui_rs::Key;

use super::*;
use crate::app::game_setup::campaign::{CampaignEdit, LevelState, Pickable};
use crate::app::game_setup::skulls::SkullsEdit;
use crate::app::shell::LinkPage;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};

const SKULLS: &str = "screen-skulls>";
const MISSIONS: &str = "screen-campaigns>";

fn step(h: &mut Headless, app: &mut App, step: Step) {
    let said = format!("{step:?}");
    h.step(app, &step).unwrap_or_else(|e| panic!("{said}: {e}"));
    h.frames(app, 3).unwrap();
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    step(h, app, Step::Click(part.to_owned(), Mouse::Left));
}

fn add_skull(h: &mut Headless, app: &mut App, key: &str) {
    press(h, app, &format!("{SKULLS}###skull-card-{key}"));
    step(h, app, Step::Key(Key::Space, 1));
}

/// `test` on page `key`, with a data folder that has nothing in it.
fn page(key: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(dir.path().to_path_buf());
    app.open_page(key).unwrap();
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app);
}

/// The Campaigns page with three missions.
fn campaign(test: impl FnOnce(&mut Headless, &mut App)) {
    page("campaigns", |h, app| {
        for map in ["one", "two", "three"] {
            let add = CampaignEdit::Add { game: "halo2".into(), map: map.into(), name: map.into(), at: None };
            app.dispatch(Action::GameSetup(SetupAction::Campaign(add)));
        }
        h.frames(app, 3).unwrap();
        test(h, app);
    });
}

fn order(app: &App) -> Vec<&str> {
    app.game_setup.campaign.missions.iter().map(|m| m.map.as_str()).collect()
}

#[test]
fn a_skull_has_a_box_only_when_it_is_in_the_set() {
    page("skulls", |h, app| {
        assert!(h.scene.find("win:pane-skulls-sets").is_ok(), "the saved ones are in front of the Library");
        press(h, app, &format!("{SKULLS}###skull-card-iron"));
        assert_eq!(app.game_setup.skulls.selected, 11);
        assert!(app.game_setup.skulls.set.on.is_empty(), "one press only picks it");
        let tick = format!("{SKULLS}##skull-card-iron-has");
        assert!(h.scene.find(&tick).is_err());
        step(h, app, Step::Key(Key::Space, 1));
        assert_eq!(app.game_setup.skulls.set.on, ["iron"]);
        press(h, app, &tick);
        assert!(app.game_setup.skulls.set.on.is_empty());
        step(h, app, Step::Click(format!("{SKULLS}###skull-card-iron"), Mouse::Double));
        assert_eq!(app.game_setup.skulls.set.on, ["iron"], "a double press adds it");
    });
}

#[test]
fn filtering_skulls_keeps_their_real_indices_and_never_changes_the_set() {
    page("skulls", |h, app| {
        let shown = |h: &Headless, key: &str| h.scene.find(&format!("{SKULLS}###skull-card-{key}")).is_ok();
        press(h, app, "tools-skulls>###skull-filter-2");
        assert!(shown(h, "famine") && shown(h, "blind") && shown(h, "low_gravity"));
        assert!(!shown(h, "iron") && !shown(h, "acrophobia"));
        press(h, app, &format!("{SKULLS}###skull-card-famine"));
        assert_eq!(app.game_setup.skulls.selected, 4);
        step(h, app, Step::Key(Key::Tab, 1));
        if app.game_setup.skulls.selected == 6 {
            step(h, app, Step::Key(Key::LeftArrow, 1));
        }
        assert_eq!(app.game_setup.skulls.selected, 4, "keyboard navigation is at Famine");
        step(h, app, Step::Key(Key::RightArrow, 1));
        assert_eq!(app.game_setup.skulls.selected, 6, "Blind follows Famine here");
        step(h, app, Step::Key(Key::Space, 1));
        assert_eq!(app.game_setup.skulls.set.on, ["blind"]);
        press(h, app, "tools-skulls>###skull-filter-1");
        assert!(shown(h, "blind") && !shown(h, "famine"));
        press(h, app, "tools-skulls>###skull-filter-0");
        press(h, app, "tools-skulls>##skull-find");
        step(h, app, Step::Type("OUTskirts blind".into()));
        assert!(shown(h, "blind") && !shown(h, "iron"));
        assert_eq!(app.game_setup.skulls.set.on, ["blind"]);
        step(h, app, Step::Key(Key::Escape, 1));
        assert!(shown(h, "iron"));
        assert_eq!(app.game_setup.skulls.selected, 6);
    });
}

#[test]
fn duplicating_a_set_keeps_the_original_and_undo_returns_to_its_file() {
    page("skulls", |h, app| {
        add_skull(h, app, "iron");
        let package = app.save_package(None).unwrap();
        let path = app.skulls_save(&package).unwrap();
        let kind = content::package::Kind::Data;
        let original = crate::app::package_doc::item_file(&app.data_root(), &package, kind, &path).unwrap().unwrap();
        h.frames(app, 3).unwrap();
        press(h, app, "tools-skulls>##skulls-copy");
        let page = &app.game_setup.skulls;
        assert_eq!(page.set.name, "My skulls 2");
        assert_eq!(page.set.on, ["iron"]);
        assert_eq!(page.selected, 11);
        assert!(page.source.is_none() && page.dirty());
        let destination = app.skulls_destination(&package).path;
        assert_ne!(destination, path);
        assert_eq!(app.edit_steps(true, 1), ["Duplicate the skull set"]);
        press(h, app, "tools-skulls>###skull-filter-1");
        assert!(h.scene.find("screen-skulls>###skull-card-iron").is_ok());
        assert!(h.scene.find("screen-skulls>###skull-card-blind").is_err());
        assert!(app.game_setup.skulls.step(true));
        assert_eq!(app.skulls_destination(&package).path, path);
        assert!(!app.game_setup.skulls.dirty());
        assert_eq!(app.edit_steps(false, 1), ["Duplicate the skull set"]);
        assert!(app.game_setup.skulls.step(false));
        assert_eq!(app.skulls_destination(&package).path, destination);
        assert!(app.game_setup.skulls.dirty());
        let copy = app.skulls_save(&package).unwrap();
        assert_eq!(copy, destination);
        assert_eq!(app.skulls_destination(&package).path, copy);
        assert!(!app.game_setup.skulls.dirty());
        assert_eq!(crate::app::package_doc::item_file(&app.data_root(), &package, kind, &path).unwrap(), Some(original));
    });
}

#[test]
fn a_dial_shows_that_it_was_moved_and_goes_back() {
    page("skulls", |h, app| {
        press(h, app, &format!("{SKULLS}###skull-card-low_gravity"));
        let value = |app: &App| app.game_setup.skulls.set.value("low_gravity", "gravity_scale");
        let was = value(app);
        let dial = SkullsEdit::Dial { skull: "low_gravity".into(), key: "gravity_scale".into(), value: 0.25 };
        app.dispatch(Action::GameSetup(SetupAction::Skulls(dial)));
        h.frames(app, 3).unwrap();
        press(h, app, "pane-skulls-about>##dial-low_gravity-gravity_scale-mark");
        assert_eq!(value(app), was);
        assert!(app.game_setup.skulls.set.tuning.is_empty(), "nothing is kept of it");
    });
}

#[test]
fn new_asks_before_it_puts_a_changed_set_away() {
    page("skulls", |h, app| {
        press(h, app, "tools-skulls>##skulls-new");
        assert!(app.game_setup.skulls.pending.is_none(), "there is nothing to lose");
        add_skull(h, app, "iron");
        press(h, app, "tools-skulls>##skulls-new");
        assert!(app.game_setup.skulls.pending.is_some());
        step(h, app, Step::Key(Key::Escape, 1));
        assert!(app.game_setup.skulls.pending.is_none(), "Escape is Cancel");
        assert_eq!(app.game_setup.skulls.set.on, ["iron"]);
        press(h, app, "tools-skulls>##skulls-new");
        press(h, app, "###skulls-replace-discard");
        assert!(app.game_setup.skulls.set.on.is_empty() && !app.game_setup.skulls.dirty());
    });
}

#[test]
fn a_campaign_with_no_level_to_play_says_where_they_come_from() {
    page("campaigns", |h, app| {
        assert!(h.scene.find("win:pane-campaigns-saved").is_ok(), "the saved ones are in front of the Library");
        for from in ["disc", "folder", "games"] {
            assert!(h.scene.find(&format!("{MISSIONS}###campaign-from-{from}")).is_ok(), "{from}");
        }
        press(h, app, &format!("{MISSIONS}###campaign-from-games"));
        assert_eq!(app.front_page(), Page::Link(LinkPage::Games), "Games is in front");
    });
}

#[test]
fn a_mission_is_moved_by_its_row_and_by_the_keys() {
    campaign(|h, app| {
        for one in [Step::Hover(format!("{MISSIONS}###mission-one")), Step::Down, Step::Move(format!("{MISSIONS}###mission-three"))] {
            h.step(app, &one).unwrap();
        }
        step(h, app, Step::Up);
        assert_eq!(app.game_setup.campaign.missions.len(), 3);
        assert_ne!(order(app)[0], "one", "it left its place: {:?}", order(app));

        app.dispatch(Action::GameSetup(SetupAction::Campaign(CampaignEdit::New)));
        app.dispatch(Action::GameSetup(SetupAction::ResolveCampaign(Resolve::Discard)));
        assert!(order(app).is_empty());
    });
    campaign(|h, app| {
        press(h, app, &format!("{MISSIONS}###mission-two"));
        assert_eq!(app.game_setup.campaign.selected, Some(1));
        step(h, app, Step::Key(Key::Delete, 1));
        assert_eq!(order(app), ["one", "three"]);
        press(h, app, "tools-campaigns>##campaign-undo-remove");
        assert_eq!(order(app), ["one", "two", "three"], "back in its place");
        press(h, app, &format!("{MISSIONS}###mission-one"));
        h.hold(Key::ModAlt, true);
        step(h, app, Step::Key(Key::DownArrow, 1));
        h.hold(Key::ModAlt, false);
        assert_eq!(order(app), ["two", "one", "three"]);
        assert_eq!(app.game_setup.campaign.selected, Some(1), "it is still the one picked");
    });
}

#[test]
fn n_focuses_the_docked_levels_and_escape_leaves_them_open() {
    campaign(|h, app| {
        press(h, app, &format!("{MISSIONS}###mission-one"));
        let open = |h: &Headless| h.scene.items.iter().any(|i| i.label.contains("campaign-more-disc"));
        assert!(open(h));
        step(h, app, Step::Key(Key::N, 1));
        step(h, app, Step::Type("one".into()));
        step(h, app, Step::Key(Key::Escape, 1));
        assert!(open(h));
        assert_eq!(order(app).len(), 3);
    });
}

#[test]
fn the_start_belongs_to_the_picked_mission() {
    campaign(|h, app| {
        let set = CampaignEdit::Set { index: 0, set: serde_json::json!({ "start": 2 }) };
        app.dispatch(Action::GameSetup(SetupAction::Campaign(set)));
        press(h, app, &format!("{MISSIONS}###mission-one"));
        let ([_, mission, _, _], _) = h.scene.find(&format!("{MISSIONS}###mission-one")).unwrap();
        let ([_, start, _, _], _) = h.scene.find(&format!("{MISSIONS}##mission-start-mark")).unwrap();
        let ([_, next, _, _], _) = h.scene.find(&format!("{MISSIONS}###mission-two")).unwrap();
        assert!(mission < start && start < next, "start settings follow their mission");
        press(h, app, &format!("{MISSIONS}##mission-start-mark"));
        assert_eq!(app.game_setup.campaign.missions[0].start, None);
        assert!(h.scene.items.iter().all(|i| !i.label.contains("mission-locate")));
    });
}

#[test]
fn what_a_mission_is_played_on_is_marked_and_goes_back() {
    campaign(|h, app| {
        press(h, app, &format!("{MISSIONS}###mission-one"));
        let set = CampaignEdit::Set { index: 0, set: serde_json::json!({ "difficulty": "legendary" }) };
        app.dispatch(Action::GameSetup(SetupAction::Campaign(set)));
        h.frames(app, 3).unwrap();
        press(h, app, "pane-campaigns-about>##mission-difficulty-mark");
        assert_eq!(app.game_setup.campaign.missions[0].difficulty, None);
    });
}

#[test]
fn a_level_is_found_by_its_name_its_map_or_its_game() {
    let level = Pickable { game: "halo3".into(), map: "010_jungle".into(), name: "Sierra 117".into(), state: LevelState::Ready };
    for typed in ["", "sierra", "jungle", "halo 3", "117 HALO"] {
        assert!(missions::has(&level, typed), "{typed}");
    }
    assert!(!missions::has(&level, "halo 2"));
}

#[test]
fn the_skull_filter_shows_membership_and_duplicate_is_reversible() {
    page("skulls", |h, app| {
        let old = app.game_setup.skulls.set.name.clone();
        press(h, app, "tools-skulls>##skulls-copy");
        assert_ne!(app.game_setup.skulls.set.name, old);
        assert!(app.game_setup.skulls.step(true));
        assert_eq!(app.game_setup.skulls.set.name, old);
        h.frames(app, 3).unwrap();
        add_skull(h, app, "blind");
        press(h, app, "tools-skulls>###skull-filter-1");
        assert!(h.scene.find("screen-skulls>###skull-card-blind").is_ok());
        assert!(h.scene.find("screen-skulls>###skull-card-envy").is_err());
        assert!(app.game_setup.skulls.step(true));
        h.frames(app, 3).unwrap();
        assert!(h.scene.find("screen-skulls>###skull-card-blind").is_err());
        press(h, app, "tools-skulls>###skull-filter-2");
        assert!(h.scene.find("screen-skulls>###skull-card-low_gravity").is_ok());
        assert!(h.scene.find("screen-skulls>###skull-card-iron").is_err());
    });
}

#[test]
fn skulls_empty_filter_recovers_and_members_open_without_toggling() {
    page("skulls", |h, app| {
        press(h, app, "tools-skulls>###skull-filter-1");
        press(h, app, "screen-skulls>###skull-reset");
        add_skull(h, app, "iron");
        press(h, app, "screen-skulls>###skull-card-envy");
        press(h, app, "pane-skulls-about>###skull-member-iron");
        assert_eq!(app.game_setup.skulls.selected, 11);
        assert_eq!(app.game_setup.skulls.set.on, ["iron"]);
        assert!(h.scene.find("pane-skulls-about>###skull-member-iron").is_err());
    });
}
