//! Socket calls while a level loads on its worker (`app::loading`): the
//! call that started the open answers once the level is in, and the calls
//! after it wait their turn (docs/apps/studio/loading.md, "The agent API").
use super::*;

#[test]
fn calls_wait_while_a_level_loads_and_the_opening_call_answers_with_it_in() {
    let t = Temp::new("load-hold");
    for name in ["alpha", "beta"] {
        std::fs::write(t.path(&format!("{name}.map")), fixture::fixture()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    let sock = t.path("s.sock");
    let (_listener, rx) = server::listen(&sock).unwrap();
    let client = std::thread::spawn(move || {
        let mut c = studio_proto::cli::connect(&sock).unwrap();
        c.set_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
        let opened = c.call(m::DOC_OPEN, json!({"map": "alpha"})).unwrap();
        let maps = c.call(m::SOURCE_MAPS, Value::Null).unwrap();
        (opened, maps)
    });
    let mut api = Api::new();
    api.window = true;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut held = 0;
    while !client.is_finished() {
        api.pump(&mut app, &rx);
        held = held.max(api.held());
        assert!(std::time::Instant::now() < deadline, "the calls were never answered");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (opened, maps) = client.join().unwrap();
    assert!(held >= 1, "doc.open waited for its level");
    assert!(opened.is_object(), "{opened}");
    assert_eq!(maps["loaded"], "alpha", "{maps}");
    assert_eq!(app.loaded_map(), Some("alpha"));
    assert!(!app.loads.busy());
    assert_eq!(api.held(), 0);
}

#[test]
fn a_browse_waits_for_its_map_on_the_worker_and_the_next_call_sees_it() {
    let t = Temp::new("browse-hold");
    for name in ["alpha", "beta"] {
        std::fs::write(t.path(&format!("{name}.map")), fixture::fixture()).unwrap();
    }
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.loads.background = true;
    app.dispatch(Action::OpenSource(t.0.clone()));
    let sock = t.path("s.sock");
    let (_listener, rx) = server::listen(&sock).unwrap();
    let client = std::thread::spawn(move || {
        let mut c = studio_proto::cli::connect(&sock).unwrap();
        c.set_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
        let browsed = c.call(m::TAG_BROWSE, json!({"map": "beta"})).unwrap();
        let list = c.call(m::TAG_LIST, json!({})).unwrap();
        (browsed, list)
    });
    let mut api = Api::new();
    api.window = true;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut held = 0;
    while !client.is_finished() {
        api.pump(&mut app, &rx);
        held = held.max(api.held());
        assert!(std::time::Instant::now() < deadline, "the calls were never answered");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (browsed, list) = client.join().unwrap();
    assert!(held >= 1, "tag.browse waited for its map");
    assert_eq!((&browsed["map"], &browsed["browsing"]), (&json!("beta"), &json!(true)), "{browsed}");
    assert_eq!(list["map"], "beta", "{list}");
    assert_eq!(api.held(), 0);
}

#[test]
fn with_no_window_a_hud_is_built_on_a_worker_and_its_call_is_held() {
    let t = Temp::new("hud-hold");
    std::fs::write(t.path("alpha.map"), fixture::fixture()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.dispatch(Action::OpenSource(t.0.clone()));
    app.dispatch(Action::SelectMap("alpha".into()));
    let sock = t.path("s.sock");
    let (_listener, rx) = server::listen(&sock).unwrap();
    let client = std::thread::spawn(move || {
        let mut c = studio_proto::cli::connect(&sock).unwrap();
        c.set_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
        let opened = c.call("hud.design", json!({"game": "halo2", "view": "compare"}));
        let maps = c.call(m::SOURCE_MAPS, Value::Null).unwrap();
        (format!("{:?}", opened.unwrap_err()), maps)
    });
    let (mut api, mut play) = (Api::new(), crate::play::Play::new());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut held = 0;
    while !client.is_finished() {
        api.serve_once(&mut app, &mut play, &rx, std::time::Duration::from_millis(2));
        held = held.max(api.held());
        assert!(std::time::Instant::now() < deadline, "the calls were never answered");
    }
    let (why, maps) = client.join().unwrap();
    assert!(held >= 1, "hud.design waited for its HUDs");
    assert!(why.contains("tags are not read yet"), "{why}");
    assert_eq!(maps["loaded"], "alpha", "{maps}");
    assert_eq!(api.held(), 0);
}
