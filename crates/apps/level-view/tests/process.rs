//! The process as Studio runs it: started on a socket, told to open a
//! level, its picture read from a ring (docs/apps/studio/level-view.md).
//! No retail data: the map is scenario-edit's invented fixture, which the
//! renderer's flat view draws with no executable.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use agent_proto::picture::{self, Opened, Ring};
use agent_proto::{Client, Endpoint, code};
use level_view::wire::{self, OpenParams, State, Status, method};
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(60);

/// The process, ended and its folder removed when dropped.
struct Process {
    child: Child,
    dir: PathBuf,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + LIMIT;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "no {what} in {LIMIT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// None with no GPU, said as a skip.
fn start(name: &str) -> Option<(Process, Client)> {
    if let Err(why) = gfx::GfxContext::headless() {
        assert!(
            std::env::var_os("H2_REQUIRE_GPU").is_none(),
            "H2_REQUIRE_GPU is set and there is no GPU adapter: {why:?}"
        );
        eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}");
        return None;
    }
    // A socket's path is short: the system's temporary folder on a Mac is
    // long enough to be refused.
    let dir = PathBuf::from(if cfg!(unix) { "/tmp" } else { "." })
        .join(format!("h2lv-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("s");
    // GitHub builds the tests on one machine and runs them on another, where
    // the runner says the program is.
    let program = std::env::var_os("NEXTEST_BIN_EXE_level-view")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_level-view").into());
    let child = Command::new(program)
        .arg("--socket")
        .arg(&socket)
        .env_remove(agent_proto::editor::PARENT_ENV)
        .spawn()
        .unwrap();
    let process = Process { child, dir };
    let mut client = wait_for("socket", || {
        Client::connect_to(&Endpoint::Unix(socket.clone())).ok()
    });
    client.set_timeout(Some(LIMIT)).unwrap();
    Some((process, client))
}

fn open(client: &mut Client, map: &Path) -> u64 {
    open_as(client, map, false)
}

fn open_as(client: &mut Client, map: &Path, keep: bool) -> u64 {
    let params = OpenParams {
        name: "fixture".into(),
        map: map.to_owned(),
        region: None,
        store: None,
        shared: None,
        discs: Vec::new(),
        bakes: None,
        data: None,
        custom: false,
        objects: Vec::new(),
        keep,
    };
    let opened = client.call(method::OPEN, json!(params)).unwrap();
    serde_json::from_value::<wire::Opened>(opened)
        .unwrap()
        .serial
}

fn status(client: &mut Client) -> Status {
    serde_json::from_value(client.call(method::STATUS, Value::Null).unwrap()).unwrap()
}

fn refusal(client: &mut Client, method: &str, params: Value) -> i64 {
    match client.call(method, params) {
        Err(agent_proto::CallError::Rpc(e)) => e.code,
        other => panic!("{method} is refused: {other:?}"),
    }
}

/// A camera over the fixture's floor, looking down at it.
fn over_the_floor() -> Value {
    let half = scenario_edit::fixture::TEX_FLOOR / 2.0;
    json!({"eye": [half, -2.0, 3.5], "yaw": std::f32::consts::FRAC_PI_2, "pitch": -0.75, "fov": 70.0})
}

#[test]
fn the_process_opens_a_level_and_publishes_its_picture() {
    let Some((process, mut client)) = start("open") else {
        return;
    };
    assert_eq!(status(&mut client).state, State::Empty);
    assert_eq!(
        refusal(
            &mut client,
            agent_proto_render::method::RENDER_CAPTURE,
            Value::Null
        ),
        code::UNAVAILABLE
    );

    let map = process.dir.join("fixture.map");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
    client
        .call(
            agent_proto::host_window::method::RESIZE,
            json!({"width": 320, "height": 200}),
        )
        .unwrap();
    // The fixture's materials have no program: the flat view draws it.
    client.call(method::LOOK, json!({"view": "flat"})).unwrap();
    let serial = open(&mut client, &map);
    client
        .call(agent_proto_render::method::RENDER_VIEW, over_the_floor())
        .unwrap();
    let ready = wait_for("level", || {
        let s = status(&mut client);
        assert_ne!(s.state, State::Failed, "{:?}", s.why);
        (s.state == State::Ready).then_some(s)
    });
    assert_eq!(
        (ready.serial, ready.name.as_deref(), ready.frames),
        (serial, Some("fixture"), 0),
        "nobody reads: nothing is drawn"
    );
    assert!(
        ready.gaps.iter().any(|g| g.starts_with("sky model")),
        "{:?}",
        ready.gaps
    );

    // The picture, as Studio reads it.
    let opened: Opened = serde_json::from_value(
        client
            .call(picture::OPEN, json!({"transport": "ring", "width": 320}))
            .unwrap(),
    )
    .unwrap();
    let ring = Ring::open(opened.path.as_deref().unwrap()).unwrap();
    let mut pixels = Vec::new();
    let frame = wait_for("frame", || ring.read_newest(&mut pixels));
    assert_eq!(
        (frame.width, frame.height, frame.tick),
        (320, 200, Some(serial))
    );
    assert_eq!(frame.camera.unwrap().near, level_view::level::NEAR);
    let clear = |p: &&[u8]| p[3] != 255;
    assert!(
        pixels.chunks_exact(4).all(|p| p[3] == 255),
        "the picture is opaque: {} pixels are not, the first {:?}",
        pixels.chunks_exact(4).filter(clear).count(),
        pixels.chunks_exact(4).find(clear)
    );
    let colours: std::collections::HashSet<_> =
        pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
    assert!(colours.len() > 1, "the floor shows over the sky");

    // It settles, then draws nothing more until something changes.
    let capture = client
        .call(agent_proto_render::method::RENDER_CAPTURE, Value::Null)
        .unwrap();
    let shot = PathBuf::from(capture["path"].as_str().unwrap());
    let image = agent_proto_render::compare::read_png(&shot).unwrap();
    assert_eq!((image.width, image.height), (320, 200));
    std::fs::remove_file(&shot).unwrap();
    let settled = status(&mut client);
    assert!(settled.settled);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(status(&mut client).frames, settled.frames);
    ring.read_newest(&mut pixels);
    let before = ring.newest();
    client
        .call(
            agent_proto_render::method::RENDER_VIEW_LIVE,
            json!({"eye": [0.0, 0.0, 40.0], "yaw": 0.0, "pitch": 1.2, "fov": 70.0}),
        )
        .unwrap();
    wait_for("frame of the new camera", || {
        (ring.newest() > before).then_some(())
    });

    // The connection's end closes its picture.
    let path = opened.path.unwrap();
    drop(client);
    wait_for("closed picture", || (!path.exists()).then_some(()));
}

#[test]
fn a_newer_level_replaces_one_that_does_not_open() {
    let Some((process, mut client)) = start("newer") else {
        return;
    };
    let first = open(&mut client, &process.dir.join("missing.map"));
    let failed = wait_for("failure", || {
        Some(status(&mut client)).filter(|s| s.state == State::Failed)
    });
    assert_eq!(failed.serial, first);
    assert!(failed.why.unwrap().starts_with("fixture: "));
    assert_eq!(
        refusal(
            &mut client,
            agent_proto_render::method::RENDER_CAPTURE,
            Value::Null
        ),
        code::UNAVAILABLE
    );

    let map = process.dir.join("fixture.map");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
    let second = open(&mut client, &map);
    assert_eq!(second, first + 1);
    wait_for("level", || {
        (status(&mut client).state == State::Ready).then_some(())
    });
    assert_eq!(
        refusal(
            &mut client,
            method::PLACE,
            json!({"serial": first, "placements": []})
        ),
        code::INVALID_PARAMS
    );
    client
        .call(method::PLACE, json!({"serial": second, "placements": []}))
        .unwrap();
}

/// An edit's copy of the level replaces the picture once it is read, and
/// one that does not read leaves the picture there.
#[test]
fn a_level_read_again_keeps_its_picture_until_the_new_one() {
    let Some((process, mut client)) = start("again") else {
        return;
    };
    let map = process.dir.join("fixture.map");
    std::fs::write(&map, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
    client
        .call(
            agent_proto::host_window::method::RESIZE,
            json!({"width": 160, "height": 100}),
        )
        .unwrap();
    client.call(method::LOOK, json!({"view": "flat"})).unwrap();
    let first = open(&mut client, &map);
    client
        .call(agent_proto_render::method::RENDER_VIEW, over_the_floor())
        .unwrap();
    let opened: Opened = serde_json::from_value(
        client
            .call(picture::OPEN, json!({"transport": "ring", "width": 160}))
            .unwrap(),
    )
    .unwrap();
    let ring = Ring::open(opened.path.as_deref().unwrap()).unwrap();
    let mut pixels = Vec::new();
    let frame = wait_for("frame", || ring.read_newest(&mut pixels));
    assert_eq!(frame.tick, Some(first));
    // An edit's copy is sent once the whole level is up.
    wait_for("the whole level", || {
        ring.read_newest(&mut pixels);
        (!status(&mut client).reading).then_some(())
    });

    let broken = open_as(&mut client, &process.dir.join("missing.map"), true);
    let kept = wait_for("the failed read", || {
        Some(status(&mut client)).filter(|s| s.serial == broken && s.why.is_some())
    });
    assert_eq!((kept.state, kept.shown), (State::Ready, Some(first)));

    // An image of no bitmap of the level: held, and said to be undrawn.
    let file = process.dir.join("image.rgba");
    std::fs::write(&file, [255; 16]).unwrap();
    let image = json!({"width": 2, "height": 2, "file": &file});
    client
        .call(
            method::IMAGE,
            json!({"serial": broken, "tag": 1, "pixels": image}),
        )
        .unwrap();
    wait_for("the undrawn image", || {
        (status(&mut client).undrawn == [1]).then_some(())
    });

    let copy = process.dir.join("copy.map");
    std::fs::copy(&map, &copy).unwrap();
    let again = open_as(&mut client, &copy, true);
    wait_for("the new picture", || {
        ring.read_newest(&mut pixels)
            .filter(|f| f.tick == Some(again))
    });
    let shown = status(&mut client);
    assert_eq!((shown.state, shown.why), (State::Ready, None));
    assert_eq!(shown.undrawn, [1], "it is still held");
}

#[test]
fn it_answers_as_a_game_does_and_names_what_it_has_not() {
    let Some((_process, mut client)) = start("answers") else {
        return;
    };
    let methods: Vec<String> = serde_json::from_value(
        client
            .call(agent_proto::method::METHODS, Value::Null)
            .unwrap(),
    )
    .unwrap();
    assert!(
        methods.iter().any(|m| m == "render.picture.open")
            && methods.iter().any(|m| m == "level.open")
    );
    let session: agent_proto::Status = serde_json::from_value(
        client
            .call(agent_proto::method::STATUS, Value::Null)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(session.at.phase, agent_proto::Phase::Loading);
    assert_eq!(
        refusal(&mut client, "tag.write", json!({})),
        code::METHOD_NOT_FOUND
    );
    assert_eq!(
        refusal(&mut client, method::LOOK, json!({"suns": 1})),
        code::INVALID_PARAMS
    );
    assert_eq!(
        refusal(&mut client, picture::OPEN, json!({"transport": "stream"})),
        code::INVALID_PARAMS
    );
    assert_eq!(
        refusal(&mut client, picture::CLOSE, json!({"id": 9})),
        code::GONE
    );
    assert_eq!(
        refusal(
            &mut client,
            agent_proto_render::method::RENDER_CAPTURE,
            json!({"tick": 4})
        ),
        code::INVALID_PARAMS
    );
}

/// A renderer change rebuilds this process and not the game: no path in
/// the lock file, optional and test dependencies included, leads to a game
/// crate. (`render-bridge` is left out: the lock reaches it through a test
/// of `hooks`, which this process does not link.)
#[test]
fn the_process_links_no_game_crate() {
    let lock =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../Cargo.lock"))
            .unwrap();
    let mut needs = std::collections::HashMap::new();
    for package in lock.split("[[package]]").skip(1) {
        let name = package
            .split_once("name = \"")
            .and_then(|(_, r)| r.split_once('"'))
            .map(|(n, _)| n)
            .unwrap();
        let list = package
            .split_once("dependencies = [")
            .and_then(|(_, r)| r.split_once(']'))
            .map_or("", |(l, _)| l);
        let list: Vec<&str> = list
            .split('"')
            .skip(1)
            .step_by(2)
            .filter_map(|d| d.split(' ').next())
            .collect();
        needs.entry(name).or_insert_with(Vec::new).extend(list);
    }
    let mut from = std::collections::HashMap::from([(level_view::BIN, "")]);
    let mut queue = vec![level_view::BIN];
    while let Some(at) = queue.pop() {
        for &next in needs.get(at).into_iter().flatten() {
            from.entry(next).or_insert_with(|| {
                queue.push(next);
                at
            });
        }
    }
    assert!(from.contains_key("native-render"), "the lock was read");
    for game in ["game-core", "game-render", "agent", "boot"] {
        assert_eq!(from.get(game), None, "level-view reaches {game}");
    }
}
