use std::path::PathBuf;

use scenario_edit::fixture;

use super::*;
use crate::app::map_cards_tests::Temp;

/// ick over its own data, with a level of ours open from a file.
fn opened(t: &Temp) -> App {
    let map: PathBuf = t.0.join("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    app.wait_loads();
    assert!(app.session.is_open());
    app
}

fn change(name: Option<&str>, rows: Vec<Row>) -> Change {
    let name = name.map_or_else(|| journal::name_of(&rows), str::to_owned);
    serde_json::from_value(json!({"id": "c-0001", "name": name, "at": "2026-12-26T10:00:00Z", "by": "owner", "rows": rows})).unwrap()
}

fn field(key: &str, field: &str, maps: Value, before: Value, after: Value) -> Row {
    serde_json::from_value(json!({"kind": "field", "patch": "p1", "key": key, "field": field, "maps": maps, "before": before, "after": after})).unwrap()
}

#[test]
fn a_level_is_kept_with_its_camera_as_home_comes_forward_and_opens_there_again() {
    let t = Temp::new("work-camera");
    let mut app = opened(&t);
    app.note_work_at(100);
    let first = app.work_list();
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!((first[0].kind, first[0].at), (Kind::Level, 100));

    // Not written down again at once, but as it is left it is.
    app.session.camera_mut().yaw = 1.25;
    app.session.camera_mut().target = [3.0, 4.0, 5.0];
    app.note_work_at(101);
    assert_eq!(app.work_list()[0].at, 100);
    app.dispatch(Action::ShowHome);
    app.note_work_at(102);
    let left = app.work_list().remove(0);
    let camera = left.camera.unwrap();
    assert_eq!((left.at, camera[3], &camera[..3]), (102, 1.25, &[3.0, 4.0, 5.0][..]));

    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(app.loaded_map().is_none());
    app.dispatch(Action::OpenWork { id: left.id(), landed: false });
    app.wait_loads();
    assert!(app.loaded_map().is_some());
    assert_eq!((app.session.camera().yaw, app.session.camera().target), (1.25, [3.0, 4.0, 5.0]));
    assert_eq!(app.front_page(), Page::World);
}

#[test]
fn a_levels_sky_is_kept_and_opens_on_its_own_page_again() {
    let t = Temp::new("work-sky");
    let mut app = opened(&t);
    app.open_page("sky").unwrap();
    app.note_work_at(100);
    let sky = app.work_list().into_iter().find(|i| i.kind == Kind::Sky).expect("the sky's page was in front");
    assert_eq!(sky.words(), format!("Sky of {}", sky.map));

    app.dispatch(Action::CloseDoc(Doc::Map));
    app.dispatch(Action::OpenWork { id: sky.id(), landed: false });
    app.wait_loads();
    assert_eq!(app.front_page(), Page::Sky);
}

#[test]
fn a_restart_has_the_same_list_and_a_tools_page_is_never_on_it() {
    let t = Temp::new("work-restart");
    let mut app = opened(&t);
    app.note_work_at(100);
    app.open_page("shortcuts").unwrap();
    app.note_work_at(200);
    let list = app.work_list();
    assert_eq!(list.len(), 1);

    let mut next = App::new();
    next.set_data_root(t.0.join("data"));
    assert_eq!(next.work_list(), list);
}

#[test]
fn what_is_taken_off_can_be_put_back_and_its_level_with_it() {
    let t = Temp::new("work-off");
    let mut app = opened(&t);
    app.remember_level(Opened::Content { slug: "halo2".into(), path: "/disc".into(), map: "lockout".into() });
    app.note_work_at(100);
    let list = app.work_list();
    let lockout = list.iter().find(|i| i.title == "lockout").expect("a level opened before the list was kept");
    app.work_forget(&lockout.id()).unwrap();
    assert!(app.work_list().iter().all(|i| i.title != "lockout"));
    assert_eq!(app.work_taken_off(), Some("lockout"));
    app.work_put_back();
    assert!(app.work_list().iter().any(|i| i.title == "lockout"));
    assert!(app.recent_levels().iter().any(|r| r.with.to_json_pub()["map"] == "lockout"));
    assert_eq!(app.work_taken_off(), None);
}

#[test]
fn a_level_opened_by_name_and_from_its_disc_is_one_row() {
    let t = Temp::new("work-once");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.remember_level(Opened::Select("lockout".into()));
    app.remember_level(Opened::Content { slug: "halo2".into(), path: "/disc".into(), map: "lockout".into() });
    let ids: Vec<_> = app.work_list().iter().map(Item::id).collect();
    assert_eq!(ids, ["world||lockout"]);
}

#[test]
fn the_first_steps_stay_done_and_news_is_new_once() {
    let t = Temp::new("work-begun");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    assert_eq!(app.first_steps(false), [false; 4]);
    app.pairing.play_state = crate::play::warm::PlayState::Playing;
    app.note_work();
    assert!(!app.news_seen("tracks"));
    app.see_news("tracks");

    let mut next = App::new();
    next.set_data_root(t.0.join("data"));
    assert_eq!(next.first_steps(true), [true, false, false, true]);
    assert!(next.news_seen("tracks"));
    let mut next = opened(&t);
    assert!(next.first_steps(true)[1]);
}

#[test]
fn what_changed_is_the_name_given_or_what_the_rows_say() {
    let hog = r"vehi:objects\vehicles\warthog\warthog";
    let tag = Item { key: format!("tag:lockout:{hog}"), map: "lockout".into(), kind: Kind::Tag, ..Item::default() };
    let level = Item { key: "world".into(), map: "lockout".into(), ..Item::default() };
    let other = Item { map: "midship".into(), ..level.clone() };

    let one = change(None, vec![field(hog, "mass", json!(["lockout"]), json!(5), json!(8))]);
    let words = tag.said(&one).unwrap();
    assert!(words.ends_with(": 5 to 8"), "{words}");
    assert_eq!(level.said(&one), tag.said(&one));
    assert_eq!(other.said(&one), None, "it is of another level");

    let named = change(Some("A heavier Warthog"), one.rows.clone());
    assert_eq!(tag.said(&named).as_deref(), Some("A heavier Warthog"));

    let two = change(None, vec![one.rows[0].clone(), field(hog, "drag", json!("all"), json!(1), json!(2))]);
    assert!(tag.said(&two).unwrap().ends_with(", and 1 more"));
    assert_eq!(level.said(&two), level.said(&one), "a change to every level is no news of this one");
}

#[test]
fn a_tag_is_the_same_by_its_tab_and_by_its_link() {
    let tab = Item { key: r"tag:lockout:bipd:objects\elite".into(), map: "lockout".into(), kind: Kind::Tag, ..Item::default() };
    let link = Item { key: r"tag:bipd:objects\elite@lockout".into(), kind: Kind::Tag, ..Item::default() };
    assert_eq!(tab.tag(), Some(r"bipd:objects\elite"));
    assert_eq!(link.tag(), tab.tag());
}
