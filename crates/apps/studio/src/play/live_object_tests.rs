//! The In the game section over an invented sample of the fixture map: a
//! biped a player drives, the weapon they hold, a projectile in flight and
//! the weapon the scenario's first entry made.
use agent_proto::live::Player;
use scenario_edit::BlockKind;
use scenario_edit::fixture;
use scenario_edit::layers::LayerId;
use serde_json::json;

use super::*;
use crate::app::{Action, NavAction, Selection};
use crate::play::testing::Temp;
use crate::ui::inspector::has_scene_pick;

const UNIT: u32 = 0x0100_0001;
const HELD: u32 = 0x0100_0002;
const SHOT: u32 = 0x0100_0003;
const PLACED: u32 = 0x0100_0004;

fn object(id: u32, x: f32) -> Object {
    Object {
        id,
        position: [x, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        scale: 1.0,
        body: 1.0,
        ..Default::default()
    }
}

/// The fixture map with a matching paired sample on show.
fn paired(name: &str) -> (Temp, App) {
    let temp = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    app.dispatch(Action::OpenSource(temp.map("example")));
    app.sync_tags();
    app.pairing.stream_map = json!({
        "epoch": 1, "name": "example", "checksum": app.session.source_checksum(),
    });
    app.layers.set(LayerId::Live, true);
    let weapon = Some(fixture::id(2).0);
    app.pairing.shown = Some(Sample {
        epoch: 1,
        tick: 1,
        stale: false,
        cameras: Vec::new(),
        objects: vec![
            Object { shield: 0.5, ..object(UNIT, 10.0) },
            Object { kind: 2, tag: weapon, parent: Some(UNIT), ..object(HELD, 1.0) },
            Object { kind: 5, velocity: [3.0, 4.0, 0.0], ..object(SHOT, 20.0) },
            Object { kind: 2, tag: weapon, placement: Some(0), ..object(PLACED, 30.0) },
        ],
        players: vec![Player {
            name: "Invented".into(),
            team: 1,
            unit: Some(UNIT),
            held: Some(HELD),
            ..Default::default()
        }],
    });
    (temp, app)
}

fn pick(app: &mut App, id: u32) {
    let object = *app.pairing.shown.as_ref().unwrap().objects.iter().find(|o| o.id == id).unwrap();
    let hit = select::Hit { object: id, placement: None, tag: object.tag, point: [0.0; 3], distance: 1.0 };
    let picked = select::apply(app, hit, false);
    app.stage_dispatch(picked);
}

#[test]
fn a_picked_players_unit_shows_its_player_and_what_it_holds() {
    let (_t, mut app) = paired("live-object-unit");
    assert_eq!(selected(&app), None, "nothing is selected");
    pick(&mut app, UNIT);
    let live = selected(&app).unwrap();
    assert_eq!(live.player, Some(("Invented".into(), 1)));
    let weapon = app.tags.tag(fixture::id(2)).unwrap().name.clone();
    assert_eq!(live.holds.as_deref(), Some(weapon.as_str()));
    let rows = live.rows();
    let value = |label: &str| rows.iter().find(|r| r.0 == label).map(|r| r.2.as_str());
    assert_eq!((value("Team"), value("Shield"), value("Health")), (Some("Blue"), Some("50%"), Some("100%")));
    assert_eq!(value("Carried by"), None);
}

/// A projectile has no tag in the fixture: its state still shows, and the
/// Outliner opens Properties for it.
#[test]
fn a_loose_object_shows_its_state_without_a_tag() {
    let (_t, mut app) = paired("live-object-loose");
    assert!(!has_scene_pick(&app));
    pick(&mut app, SHOT);
    let live = selected(&app).unwrap();
    assert_eq!((live.id, live.speed, live.tag.as_deref()), (SHOT, 5.0, None));
    assert!(has_scene_pick(&app));
}

#[test]
fn a_carried_object_is_placed_in_the_world_and_names_its_holder() {
    let (_t, mut app) = paired("live-object-carried");
    pick(&mut app, HELD);
    assert_eq!(app.selection(), Some(Selection::Tag(fixture::id(2))));
    let live = selected(&app).unwrap();
    assert_eq!(live.position, Some([11.0, 0.0, 0.0]), "relative to the unit at x = 10");
    assert_eq!(live.on.as_deref(), Some("Invented"));
    // The same tag chosen in the tree is no one object.
    app.dispatch(Action::Navigate(NavAction::SelectTag(fixture::id(2))));
    assert_eq!(selected(&app), None);
}

#[test]
fn a_selected_placement_shows_the_object_the_game_made_from_it() {
    let (_t, mut app) = paired("live-object-placement");
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    assert_eq!(selected(&app).map(|o| o.id), Some(PLACED));
    app.pairing.shown.as_mut().unwrap().objects.retain(|o| o.id != PLACED);
    assert_eq!(selected(&app), None, "picked up and gone");
    // Another map's game says nothing of this one's placements.
    app.pairing.stream_map["name"] = json!("another");
    app.pairing.stream_map["checksum"] = json!(1);
    pick(&mut app, UNIT);
    assert_eq!(selected(&app), None);
}
