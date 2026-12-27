use std::time::Duration;

use building_chunks::mass::Skin;
use building_chunks::{Mass, Source, Stock};
use building_kit::{Corner, Material};
use serde_json::json;

use super::*;

mod cutting;

/// The length of a bay of [`hall`].
const BAY: f32 = 2.5;

fn quad(mass: &mut Mass, p: [Vec3; 4], normal: Vec3) {
    let corner = |p: Vec3| Corner { position: p, normal, uv: [p[0] + p[1], p[2]] };
    for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
        mass.skins.push(Skin { corners: t.map(corner), material: 0, object: None });
    }
}

/// An invented hall 6 deep and 3 high along x, its front of `bays` bays: a
/// wall, then a pilaster that stands out.
fn hall(bays: usize) -> Mass {
    let mut m = Mass::default();
    let (d, h, out, l) = (6.0, 3.0, -0.3, BAY * bays as f32);
    let (up, front) = ([0.0, 0.0, 1.0], [0.0, -1.0, 0.0]);
    for i in 0..bays {
        let a = BAY * i as f32;
        let (b, c) = (a + 2.0, a + BAY);
        quad(&mut m, [[a, 0.0, 0.0], [b, 0.0, 0.0], [b, 0.0, h], [a, 0.0, h]], front);
        quad(&mut m, [[b, out, 0.0], [c, out, 0.0], [c, out, h], [b, out, h]], front);
        quad(&mut m, [[b, 0.0, 0.0], [b, out, 0.0], [b, out, h], [b, 0.0, h]], [-1.0, 0.0, 0.0]);
        quad(&mut m, [[c, out, 0.0], [c, 0.0, 0.0], [c, 0.0, h], [c, out, h]], [1.0, 0.0, 0.0]);
        quad(&mut m, [[b, out, h], [c, out, h], [c, 0.0, h], [b, 0.0, h]], up);
    }
    quad(&mut m, [[0.0, d, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, h], [0.0, d, h]], [-1.0, 0.0, 0.0]);
    quad(&mut m, [[l, 0.0, 0.0], [l, d, 0.0], [l, d, h], [l, 0.0, h]], [1.0, 0.0, 0.0]);
    quad(&mut m, [[l, d, 0.0], [0.0, d, 0.0], [0.0, d, h], [l, d, h]], [0.0, 1.0, 0.0]);
    quad(&mut m, [[0.0, 0.0, h], [l, 0.0, h], [l, d, h], [0.0, d, h]], up);
    m
}

/// A [`hall`] of five bays with a niche 1 wide, 2 high and 0.8 deep in the
/// middle one: a doorway to look at.
fn doored() -> Mass {
    let mut m = hall(5);
    let (x, h) = (2.0 * BAY, 3.0);
    // The bay's own wall, and nothing else, lies there.
    m.skins.retain(|s| !s.points().iter().all(|p| p[1] == 0.0 && p[0] >= x && p[0] <= x + 2.0));
    let (a, b, c, d) = (x + 0.5, x + 1.5, 2.0, 0.8);
    let front = [0.0, -1.0, 0.0];
    for ([p, q], [r, s], y) in [([x, a], [0.0, h], 0.0), ([b, x + 2.0], [0.0, h], 0.0), ([a, b], [c, h], 0.0), ([a, b], [0.0, c], d)] {
        quad(&mut m, [[p, y, r], [q, y, r], [q, y, s], [p, y, s]], front);
    }
    quad(&mut m, [[a, 0.0, 0.0], [a, d, 0.0], [a, d, c], [a, 0.0, c]], [1.0, 0.0, 0.0]);
    quad(&mut m, [[b, d, 0.0], [b, 0.0, 0.0], [b, 0.0, c], [b, d, c]], [-1.0, 0.0, 0.0]);
    quad(&mut m, [[a, d, c], [b, d, c], [b, 0.0, c], [a, 0.0, c]], [0.0, 0.0, -1.0]);
    m
}

fn source(key: &str, mass: Mass) -> Source {
    let recipe = json!({"key": key, "name": key, "level": "invented", "style": "forerunner", "kind": "building", "ground": 0.0, "cut": []});
    Source::of(serde_json::from_value(recipe).unwrap(), mass, [0.0, -1.0], false)
}

/// `app` with two invented halls as the only style of its disc.
pub(crate) fn with_halls(app: &mut App) {
    with(app, vec![source("hall-1", hall(3)), source("hall-2", hall(5))]);
}

/// `app` with these buildings as the only style of its disc.
fn with(app: &mut App, halls: Vec<Source>) {
    let style = Style::new("invented", "Invented", &["invented"], &[]);
    let stock = Stock {
        sources: halls,
        materials: vec![Material::new("stone_wall", false)],
        colours: vec![Some([120, 130, 140])],
        notes: Vec::new(),
    };
    let sources = app.halo2_sources();
    app.building.styles = Some((sources.clone(), vec![style.clone()]));
    app.building.ready = Some((sources, Arc::new(Ready::of(&style, stock))));
}

/// Waits for the job that runs.
fn done(app: &mut App) {
    assert!(app.wait_building(Duration::from_secs(120)), "it ends");
    assert_eq!(app.building.problem(), None);
}

/// A hall of three bays in hand.
pub(crate) fn with_one(app: &mut App) {
    with_halls(app);
    first_in_hand(app);
}

/// The same, and the other hall of its style has a doorway.
pub(crate) fn with_doors(app: &mut App) {
    with(app, vec![source("hall-1", hall(3)), source("hall-2", doored())]);
    first_in_hand(app);
}

/// The middle of the front of the hall in hand, over 0,0 and facing +x.
pub(crate) fn front(app: &App) -> Vec3 {
    let hand = app.building.hand().unwrap();
    let [low, _] = hand.held.mass.bounds();
    hand.frame.point([low[0] + BAY + 1.0, low[1] + 0.3, 1.2])
}

fn first_in_hand(app: &mut App) {
    let ready = app.building.ready.as_ref().unwrap().1.clone();
    app.building_work(Of::Ready(ready), "Opening", |ready, _| {
        let held = ready.styled.hold(0, &[]).unwrap();
        Ok(Done::Opened { hand: Box::new(InHand::new(ready, held)), name: "hall".into(), file: None, standing: None })
    })
    .unwrap();
    done(app);
}

fn long(app: &App) -> f32 {
    app.building.hand().unwrap().held.judged.size[0]
}

#[test]
fn an_offer_gives_cards_that_open_and_others_like_them() {
    let mut app = App::new();
    with_halls(&mut app);
    let ask = Ask { count: 4, ..Ask::default() };
    app.building_offer(None, ask.clone()).unwrap();
    assert!(matches!(app.building_offer(None, ask.clone()), Err(Refused(_))), "one job at a time");
    done(&mut app);
    let cards: Vec<u32> = app.building.offer().cards.iter().map(|c| c.id).collect();
    assert!(!cards.is_empty() && cards.len() <= 4);
    assert!(app.building.offer().cards.iter().all(|c| c.picture.is_some()));

    app.building_open_card(cards[0]).unwrap();
    done(&mut app);
    assert_eq!(app.building.name(), "invented-1");
    app.building_offer(None, Ask { like: Some(Like::Card(cards[0])), ..ask.clone() }).unwrap();
    done(&mut app);
    app.building_offer(None, Ask { like: Some(Like::Hand), ..ask }).unwrap();
    done(&mut app);
    // The last offer's cards are gone.
    assert!(matches!(app.building_open_card(cards[0]), Err(Invalid(_))));
}

#[test]
fn a_pull_is_one_step_and_undo_takes_it_back() {
    let mut app = App::new();
    with_one(&mut app);
    assert!((long(&app) - 3.0 * BAY).abs() < 1e-3);
    app.building_step("x-high", Move::Pull(2)).unwrap();
    done(&mut app);
    assert!((long(&app) - 5.0 * BAY).abs() < 1e-3);
    app.building_undo_redo(true).unwrap();
    assert!((long(&app) - 3.0 * BAY).abs() < 1e-3);
    assert!(app.building.can_redo());
    app.building_undo_redo(false).unwrap();
    assert!((long(&app) - 5.0 * BAY).abs() < 1e-3);
    assert!(matches!(app.building_step("door", Move::Pull(1)), Err(Invalid(_))));
    assert!(matches!(app.building_step("x-high", Move::Swap(0)), Err(Refused(_))), "nothing was looked for");

    // One that cannot be done changes nothing.
    app.building_step("x-high", Move::Pull(-20)).unwrap();
    assert!(app.wait_building(Duration::from_secs(120)));
    assert!(app.building.problem().is_some());
    assert!((long(&app) - 5.0 * BAY).abs() < 1e-3);
}

#[test]
fn what_fits_at_an_end_can_be_taken() {
    let mut app = App::new();
    with_one(&mut app);
    app.building_fits("x-high").unwrap();
    done(&mut app);
    let fitting = app.building.fitting().unwrap();
    assert_eq!(fitting.handle, "x-high");
    assert!(!fitting.list.is_empty());
    let step = fitting.list[0].0.step.clone();
    app.building_step("x-high", Move::Swap(0)).unwrap();
    done(&mut app);
    assert_eq!(app.building.hand().unwrap().held.steps, [step]);
    assert!(app.building.fitting().is_none(), "that was of the building before");
}

#[test]
fn a_storey_is_made_as_high_as_asked_in_one_step() {
    let mut app = App::new();
    with_one(&mut app);
    let high = |app: &App| app.building.hand().unwrap().held.judged.size[2];
    app.building_step("storey-1", Move::Height(4.5)).unwrap();
    done(&mut app);
    assert!((high(&app) - 4.5).abs() < 1e-3);
    app.building_undo_redo(true).unwrap();
    assert!((high(&app) - 3.0).abs() < 1e-3);
    for (id, does) in [("roof", Move::Height(4.0)), ("storey-1", Move::Close), ("storey-1", Move::Pull(1))] {
        assert!(matches!(app.building_step(id, does), Err(Invalid(_))), "{id}");
    }
    assert!(matches!(app.building_fits("storey-1"), Err(Invalid(_))));
    // More than its walls can be stretched changes nothing, and says so.
    app.building_step("storey-1", Move::Height(90.0)).unwrap();
    assert!(app.wait_building(Duration::from_secs(120)));
    assert!(app.building.problem().unwrap().contains(" m high"));
}

#[test]
fn an_opening_goes_in_a_wall_and_is_taken_away_again() {
    let mut app = App::new();
    with_doors(&mut app);
    let count = |app: &App| app.building.hand().unwrap().held.judged.openings;
    assert!(matches!(app.building_adds([0.0, 0.0, 1.0], Puts::Opening), Err(Invalid(_))), "no wall is there");
    let at = front(&app);
    app.building_adds(at, Puts::Opening).unwrap();
    done(&mut app);
    let fitting = app.building.fitting().unwrap();
    assert_eq!((fitting.handle.as_str(), fitting.list.len()), ("opening", 1));
    app.building_step("opening", Move::Swap(0)).unwrap();
    done(&mut app);
    assert_eq!(count(&app), 1);
    let hand = app.building.hand().unwrap();
    assert_eq!(hand.called_by("opening-1"), "Opening 1, front");
    app.building_step("opening-1", Move::Close).unwrap();
    done(&mut app);
    assert_eq!(count(&app), 0);
    app.building_undo_redo(true).unwrap();
    app.building_undo_redo(true).unwrap();
    assert_eq!((count(&app), app.building.hand().unwrap().held.steps.len()), (0, 0));
}

#[test]
fn another_of_the_same_shape_takes_its_name_and_its_place() {
    let mut app = App::new();
    with_one(&mut app);
    let at = Stand { at: [4.0, 5.0, 0.0], turn: 30.0 };
    app.building.set_ghost(Some(at));
    app.building.carry(false);
    app.building_offer(Some("invented"), Ask { count: 3, like: Some(Like::Shape), ..Ask::default() }).unwrap();
    done(&mut app);
    let cards: Vec<u32> = app.building.offer().cards.iter().map(|c| c.id).collect();
    assert!(!cards.is_empty());
    // One after the other: each lies as the first did.
    for id in &cards {
        let steps = app.building.card(*id).unwrap().0.made.steps.clone();
        app.building_open_card(*id).unwrap();
        done(&mut app);
        let ghost = app.building.ghost().unwrap();
        assert_eq!((app.building.name(), ghost.at), ("hall", at.at));
        let quarters = (ghost.turn - at.turn) / 90.0;
        assert!((quarters - quarters.round()).abs() < 1e-3, "{ghost:?}");
        assert_eq!(app.building.hand().unwrap().held.steps, steps);
    }
    for _ in &cards {
        app.building_undo_redo(true).unwrap();
    }
    assert_eq!((app.building.ghost(), app.building.name()), (Some(at), "hall"));
    assert!((long(&app) - 3.0 * BAY).abs() < 1e-3);
}

#[test]
fn the_ghost_keeps_its_other_end_where_it_is() {
    let mut app = App::new();
    with_one(&mut app);
    for turn in [0.0, 90.0, 37.0] {
        let at = Stand { at: [10.0, 20.0, 1.0], turn };
        app.building.set_ghost(Some(at));
        let far = |app: &App| {
            let hand = app.building.hand().unwrap();
            let end = hand.handles.iter().find(|h| h.id == "x-low").unwrap();
            app.building.ghost().unwrap().point(hand.grip(end).0)
        };
        let before = far(&app);
        app.building_step("x-high", Move::Pull(1)).unwrap();
        done(&mut app);
        let after = far(&app);
        assert!((0..3).all(|k| (before[k] - after[k]).abs() < 1e-2), "{turn}: {before:?} {after:?}");
        app.building_undo_redo(true).unwrap();
        assert_eq!(app.building.ghost().unwrap().at.map(|x| (x * 100.0).round()), [1000.0, 2000.0, 100.0]);
    }
}

#[test]
fn another_takes_the_place_of_one_that_was_put_down() {
    let mut app = App::new();
    with_one(&mut app);
    assert!(app.building.is_carried(), "it goes with the pointer");
    let at = Stand { at: [4.0, 5.0, 0.0], turn: 90.0 };
    app.building.set_ghost(Some(at));
    app.building.carry(false);
    with_one(&mut app);
    assert_eq!((app.building.ghost(), app.building.is_carried()), (Some(at), false));
    app.building.stand_another();
    assert!(app.building.is_carried());
    assert!(!app.building.is_as_it_stands());
}

#[test]
fn a_pull_is_said_as_a_person_would() {
    let mut app = App::new();
    with_one(&mut app);
    let hand = app.building.hand().unwrap();
    let end = hand.handles.iter().find(|h| h.id == "x-high").unwrap();
    assert_eq!([2, 1, 0, -1].map(|n| pulled(end, n)), ["2 more bays", "1 more bay", "As it is", "1 bay less"]);
    let up = hand.handles.iter().find(|h| h.id == "up").unwrap();
    assert_eq!(hand.called(up), "Top");
    // The hall's front is its long side: its ends are to the right and left.
    let sides = ["x-low", "x-high"].map(|id| hand.called(hand.handles.iter().find(|h| h.id == id).unwrap()));
    assert!(sides.contains(&"Left".to_owned()) && sides.contains(&"Right".to_owned()), "{sides:?}");
}

#[test]
fn a_file_is_kept_by_name_and_opens_again() {
    let t = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(t.path().into());
    with_one(&mut app);
    assert!(matches!(app.building_save(None, false), Err(NoDocument(_))));
    app.open_package_for_test("yard");
    assert!(matches!(app.building_save(Some("The Hall"), false), Err(Invalid(_))));
    let at = app.building_save(None, false).unwrap();
    assert!(at.ends_with("maps/yard/sources/yard/hall.building.yaml"));
    assert_eq!(app.building_files(), ["hall"]);

    app.building_step("x-high", Move::Pull(1)).unwrap();
    done(&mut app);
    // Its own file is written over, another's is not.
    app.building_save(None, false).unwrap();
    app.building_save(Some("gate"), false).unwrap();
    assert!(matches!(app.building_save(Some("hall"), false), Err(Refused(_))));

    app.building_open_file("hall").unwrap();
    done(&mut app);
    assert!((long(&app) - 4.0 * BAY).abs() < 1e-3);
    assert_eq!(app.building.name(), "hall");
    assert!(matches!(app.building_open_file("shed"), Err(NoDocument(_))));
}

#[test]
fn a_building_is_placed_only_in_a_map_it_can_be_built_into() {
    let t = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(t.path().into());
    let place = |app: &mut App| app.building_place([0.0, 0.0], Some(0.0), 0.0, None).err();
    assert!(matches!(place(&mut app), Some(Refused(_))), "nothing is in hand");
    with_one(&mut app);
    assert_eq!(app.building.hand().unwrap().wrong(), None);
    assert!(matches!(place(&mut app), Some(Refused(_))), "no map is open");
    app.open_package_for_test("yard");
    // It was not made by New map.
    assert!(matches!(place(&mut app), Some(Refused(_))));
    assert!(app.building_files().is_empty(), "nothing was written");
    assert_eq!(app.building.stands(), None);
}

#[test]
fn a_name_for_a_file_is_plain() {
    assert!(is_name("delta-stone-1"));
    for bad in ["", "-a", "Hall", "a b", "../a", "a.b"] {
        assert!(!is_name(bad), "{bad}");
    }
}
