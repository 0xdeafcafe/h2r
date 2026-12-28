//! The whole loop against invented games and an invented builder: the
//! `h2`s are shell scripts that put a [`Game`]'s socket where the launch
//! asked for one, and the builder writes one over the other.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent::Access;
use agent_proto::picture::{Opened, Ring, SlotMeta, Transport};
use agent_proto::sim::SessionKind;
use agent_proto::{Endpoint, RpcError};
use scenario_edit::BlockKind;
use serde_json::{Value, json};
use studio_proto::method as m;

use crate::api::Api;
use crate::app::rebuild::Part;
use crate::app::{Action, App};
use crate::play::testing::{Temp, fake::Game};
use crate::play::tests::move_flag;
use crate::play::picture::Picture;
use crate::play::{Play, launch, local};

const FLAG_AT: [f32; 3] = [5.0, 6.0, 7.0];
/// Starts one invented game asks for at most: their sockets' links go.
pub(super) const STARTS: u32 = 8;

/// An invented game with a picture of one shade, and what it was sent.
pub(in crate::play) struct Shown {
    pub game: Game,
    _ring: Ring,
    ring: PathBuf,
    pub params: Arc<Mutex<Vec<Value>>>,
    /// Gone with it: what runs beside this game ends then.
    pub alive: Arc<()>,
}

impl Shown {
    pub fn start(t: &Temp, tag: &str, map: &str, shade: u8) -> Shown {
        let game = Game::start(tag, map, SessionKind::Local);
        game.agent.add_method("render.view", Access::Act, |_| Ok(json!({})));
        let params: Arc<Mutex<Vec<Value>>> = Arc::default();
        let sent = Arc::clone(&params);
        game.agent.add_method(agent_proto::hot::method::RENDER_PARAM, Access::Act, move |p| {
            sent.lock().unwrap().push(p);
            Ok(json!({}))
        });
        let path = t.0.join(format!("{tag}.ring"));
        let ring = Ring::create(&path, (8, 8)).unwrap();
        // Presented long after any status: the World's cut shows it.
        let meta = SlotMeta {
            camera: None, frame: 1, tick: Some(100), present: 1 << 40, time_us: 16_000, width: 4, height: 2,
        };
        ring.publish(meta, &[shade; 32]);
        Shown { game, _ring: ring, ring: path, params, alive: Arc::default() }
    }

    /// Studio's picture of it. The invented game answers
    /// `render.picture.open` with a refusal: it presents nothing.
    pub fn picture(&self) -> Picture {
        let opened = Opened {
            id: 1,
            transport: Transport::Ring,
            path: Some(self.ring.clone()),
            size: [8, 8],
            format: "rgba8".into(),
            fps: 60,
        };
        Picture::with_ring(Ring::open(&self.ring).unwrap(), opened, Instant::now())
    }

    /// An `h2` that is this game: it links the socket the launch names to
    /// the game's and keeps the level it was given.
    fn h2(&self, t: &Temp) -> String {
        format!(
            "[ \"$1\" = settings ] && exit 1\n\
             cp \"$H2_MAP_DIR/example.map\" '{}'\n\
             ln -s '{}' \"${}\"\n\
             exec sleep 60\n",
            t.0.join("given.map").display(),
            self.game.path.display(),
            agent_proto::ENV,
        )
    }
}

pub(in crate::play) fn script(path: &Path, body: &str) {
    let _ = std::fs::remove_file(path);
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A checkout with an `h2` built in it, its game at rest on an edited
/// level, and the game a rebuild gives.
pub(super) struct Rig {
    pub play: Play,
    pub app: App,
    pub old: Shown,
    pub new: Shown,
    pub first: u32,
    pub t: Temp,
}

impl Drop for Rig {
    fn drop(&mut self) {
        for n in self.first..self.first + STARTS {
            let _ = std::fs::remove_file(launch::socket_for_launch(n));
        }
        let _ = std::fs::remove_dir_all(launch::scratch());
    }
}

impl Rig {
    /// `first` keeps this test's sockets apart from the other tests'.
    pub fn new(tag: &str, first: u32) -> Rig {
        let t = Temp::new(tag);
        let disc = t.0.join("disc");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        std::fs::write(disc.join("default.xbe"), b"invented").unwrap();
        let source = disc.join("maps/example.map");
        std::fs::copy(t.map("example"), &source).unwrap();
        let root = t.0.join("checkout");
        std::fs::create_dir_all(root.join("crates/apps/cli")).unwrap();
        std::fs::create_dir_all(root.join("target/release/.fingerprint")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        std::fs::write(root.join("crates/apps/cli/Cargo.toml"), "").unwrap();

        let old = Shown::start(&t, &format!("{tag}-old"), "example", 40);
        let new = Shown::start(&t, &format!("{tag}-new"), "example", 80);
        script(&root.join("target/release/h2"), &old.h2(&t));
        script(&root.join("new-h2"), &new.h2(&t));

        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.rebuild.pictures = Some(t.0.join("pictures"));
        app.rebuild.builder = Some(t.0.join("builder"));
        app.dispatch(Action::OpenSource(source));
        move_flag(&mut app, FLAG_AT);
        app.pairing.live_world = true;
        let mut play = Play::new();
        play.launches = first;
        play.h2_path = root.join("target/release/h2").display().to_string();
        let mut rig = Rig { play, app, old, new, first, t };
        rig.until("the old game's picture", |play, app| {
            play.is_paired()
                && !play.world_cut.waiting()
                && app.pairing.picture.as_mut().is_some_and(|p| p.snapshot(Instant::now()).is_some())
        });
        assert!(rig.app.pairing.held, "the level's game is at rest");
        rig
    }

    pub fn root(&self) -> PathBuf {
        self.t.0.join("checkout")
    }

    /// The binary `part`'s next start is told to run, with no links in its
    /// path: a Mac's temp folder is one.
    pub fn runs_instead(&self, part: Part) -> Option<PathBuf> {
        self.app.rebuild.run_instead(part).map(|p| p.canonicalize().unwrap())
    }

    /// The picture of the game the link leads to, once Studio's own open
    /// of it was refused.
    fn feed(&mut self) {
        let Some(Endpoint::Unix(socket)) = self.play.endpoint().filter(|_| self.play.is_paired()) else { return };
        if !self.app.pairing.picture.as_ref().is_some_and(Picture::dead) {
            return;
        }
        let Ok(to) = std::fs::read_link(socket) else { return };
        let shown = if to == self.old.game.path { &self.old } else { &self.new };
        self.app.pairing.picture = Some(shown.picture());
    }

    /// Frames of the window, the build's among them.
    pub fn until(&mut self, what: &str, mut done: impl FnMut(&Play, &mut App) -> bool) {
        let end = Instant::now() + Duration::from_secs(40);
        while Instant::now() < end {
            self.app.poll_jobs();
            self.play.update(&mut self.app);
            self.feed();
            if done(&self.play, &mut self.app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for {what}: {}; log: {:?}",
            self.app.rebuild.json(),
            self.app.log().iter().map(|l| &l.status).collect::<Vec<_>>()
        );
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        Api::new().call(&mut self.app, method, params)
    }

    /// Rebuild with `builder` and give the end's status.
    pub fn rebuild(&mut self, builder: &str) -> Value {
        self.rebuild_with(json!({}), builder)
    }

    pub fn rebuild_with(&mut self, params: Value, builder: &str) -> Value {
        script(&self.t.0.join("builder"), builder);
        let v = self.call(m::GAME_REBUILD, params).unwrap();
        assert_eq!(v["state"], "building", "{v}");
        self.until("the rebuild's end", |_, app| !app.rebuild.busy());
        self.call(m::GAME_REBUILD_STATUS, Value::Null).unwrap()
    }

    fn pid(&self) -> Option<u32> {
        self.play.child.as_ref().map(|c| c.id())
    }
}

/// Cargo's words for two crates, then the new binary in place of the old.
pub(super) const BUILDS: &str = r#"echo "$@" > args
echo '   Compiling clock v0.1.0 (/x)' >&2
printf '    Building [==>       ] 1/2: clock\r' >&2
echo '{"reason":"compiler-artifact","target":{"name":"clock"},"fresh":false}'
echo '   Compiling cli v0.1.0 (/x)' >&2
rm target/release/h2 && cp new-h2 target/release/h2
echo '{"reason":"build-finished","success":true}'
"#;

pub(super) fn shade(path: &Value) -> u8 {
    let bytes = std::fs::read(path.as_str().expect("a picture's path")).unwrap();
    bitmap_edit::decode_png(&bytes).unwrap().2[0]
}

/// The brief's loop: the build works, and the new game stands on the same
/// level with the unsaved edit, at rest, at the same camera, with the live
/// value, and the two pictures are the old game's and the new one's.
#[test]
fn a_rebuild_starts_the_new_game_where_the_old_one_was() {
    let mut rig = Rig::new("rebuild-ok", 7100);
    let name = local::rows()[0]["name"].as_str().unwrap().to_owned();
    let was = local::rows()[0]["value"].as_f64().unwrap_or(0.0);
    rig.app.pairing.engine.set_param(&name, Some(was));
    let camera = *rig.app.session.camera();
    let pid = rig.pid();
    std::fs::remove_file(rig.t.0.join("given.map")).unwrap();

    let v = rig.rebuild(BUILDS);
    let r = &v["result"];
    assert_eq!((&v["state"], &r["running"]), (&json!("done"), &json!("new")), "{v}");
    assert_eq!(r["crates"], json!(["clock", "cli"]), "{v}");
    assert_eq!(r["why"], Value::Null, "{v}");
    for key in ["build_s", "boot_s", "first_picture_s"] {
        assert!(r[key].is_f64(), "{key}: {v}");
    }
    assert_eq!((shade(&r["before"]), shade(&r["after"])), (40, 80));

    assert!(rig.pid().is_some() && rig.pid() != pid, "another process");
    assert_eq!(rig.play.launches, rig.first + 2, "one start for it");
    assert!(rig.app.pairing.held, "at rest again");
    assert_eq!(*rig.app.session.camera(), camera);
    assert!(rig.app.is_dirty(), "the edit is still unsaved");
    let mut given = scenario_edit::Session::new();
    given.open(scenario_edit::MapSource::file(rig.t.0.join("given.map"))).unwrap();
    let at = given.scenario().unwrap().get(BlockKind::NetgameFlags, 0, "position").unwrap().as_vec3();
    assert_eq!(at, Some(FLAG_AT), "the new game was given the unsaved edit");
    assert!(
        rig.new.params.lock().unwrap().iter().any(|p| p["name"] == name.as_str()),
        "the live value reached the new game"
    );
    let args = std::fs::read_to_string(rig.root().join("args")).unwrap();
    assert_eq!(args.trim(), "build -p cli --bin h2 --profile release --message-format=json");
    rig.app.pairing.engine.set_param(&name, None);
}

/// A compile error is a row with its place, in the answer and in the Error
/// List, where opening it opens the file. The game never notices.
#[test]
fn a_compile_error_is_a_row_and_the_old_game_runs_on() {
    let mut rig = Rig::new("rebuild-error", 7200);
    let file = rig.root().join("crates/engine/clock/src/lib.rs");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "").unwrap();
    let pid = rig.pid();
    let v = rig.rebuild(
        r#"echo '   Compiling clock v0.1.0 (/x)' >&2
echo '{"reason":"compiler-message","target":{"name":"clock"},"message":{"level":"error","message":"mismatched types","code":{"code":"E0308"},"spans":[{"file_name":"crates/engine/clock/src/lib.rs","line_start":12,"column_start":5,"is_primary":true,"label":"expected `u32`, found `f32`","expansion":null}]}}'
echo '{"reason":"compiler-message","target":{"name":"clock"},"message":{"level":"error","message":"aborting due to 1 previous error","code":null,"spans":[]}}'
echo 'error: could not compile `clock` (lib) due to 1 previous error' >&2
exit 101
"#,
    );
    assert_eq!((&v["state"], &v["result"]["stage"], &v["result"]["running"]), (&json!("failed"), &json!("build"), &json!("old")), "{v}");
    assert_eq!(
        v["errors"],
        json!([{"file": file, "line": 12, "col": 5, "crate": "clock", "code": "E0308",
                "message": "mismatched types: expected `u32`, found `f32`"}])
    );
    assert_eq!(rig.pid(), pid, "the same game");
    assert!(rig.play.is_paired());

    let row = rig.app.problems.rows.iter().position(|p| p.area == "engine").expect("a row in the Error List");
    rig.app.dispatch(Action::OpenProblem(row));
    assert_eq!(rig.app.rebuild.opened, Some((file, 12, 5)));

    // The next build's start takes the row away.
    let v = rig.rebuild(BUILDS);
    assert_eq!(v["state"], "done", "{v}");
    assert!(rig.app.problems.rows.iter().all(|p| p.area != "engine"));
}

/// The build works and its game exits at once: the binary from before runs
/// again, and the answer has the reason and the old game's picture.
#[test]
fn a_new_game_that_does_not_start_gives_the_old_one_back() {
    let mut rig = Rig::new("rebuild-dead", 7300);
    let good = std::fs::read(rig.root().join("target/release/h2")).unwrap();
    script(&rig.root().join("new-h2"), "[ \"$1\" = settings ] && exit 1\necho 'the clock stopped'\nexit 3\n");
    let v = rig.rebuild(BUILDS);
    let r = &v["result"];
    assert_eq!((&v["state"], &r["stage"], &r["running"]), (&json!("failed"), &json!("start"), &json!("old")), "{v}");
    let why = r["why"].as_str().unwrap();
    assert!(why.contains("exited with code 3: the clock stopped"), "{why}");
    assert!(why.contains("from before the build runs again"), "{why}");
    assert_eq!(shade(&r["before"]), 40);
    assert_eq!((&r["after"], &r["boot_s"]), (&Value::Null, &Value::Null), "{v}");
    assert!(rig.play.is_paired() && rig.pid().is_some());
    let kept = rig.root().join("target/release/h2-before");
    assert_eq!(rig.runs_instead(Part::Game), Some(kept.canonicalize().unwrap()));

    // A second bad build does not write the broken binary over the kept one,
    // and a good one runs from its own place again.
    let v = rig.rebuild(BUILDS);
    assert_eq!(v["result"]["running"], "old", "{v}");
    assert_eq!(std::fs::read(&kept).unwrap(), good);
    let body = rig.new.h2(&rig.t);
    script(&rig.root().join("new-h2"), &body);
    let v = rig.rebuild(BUILDS);
    assert_eq!((&v["state"], &v["result"]["running"]), (&json!("done"), &json!("new")), "{v}");
}

#[test]
fn a_cancelled_build_leaves_the_game_and_its_binary_alone() {
    let mut rig = Rig::new("rebuild-cancel", 7400);
    let pid = rig.pid();
    let h2 = rig.root().join("target/release/h2");
    let was = std::fs::read(&h2).unwrap();
    script(&rig.t.0.join("builder"), "echo '   Compiling clock v0.1.0 (/x)' >&2\nsleep 60\n");
    assert_eq!(rig.call(m::GAME_REBUILD_CANCEL, Value::Null).unwrap_err().code, studio_proto::code::REFUSED);
    rig.call(m::GAME_REBUILD, json!({})).unwrap();
    rig.until("the first crate", |_, app| app.rebuild.step() == "clock");
    let task = rig.app.activity().into_iter().find(|t| t.key == "rebuild").expect("the footer's line");
    assert!(task.line().contains("clock"), "{}", task.line());
    let twice = rig.call(m::GAME_REBUILD, json!({})).unwrap_err();
    assert!(twice.message.contains("already running"), "{}", twice.message);

    assert_eq!(rig.call(m::GAME_REBUILD_CANCEL, Value::Null).unwrap()["requested"], true);
    rig.until("the build's end", |_, app| !app.rebuild.busy());
    let v = rig.call(m::GAME_REBUILD_STATUS, Value::Null).unwrap();
    assert_eq!((&v["state"], &v["result"]["running"]), (&json!("cancelled"), &json!("old")), "{v}");
    assert_eq!(rig.pid(), pid);
    assert_eq!(std::fs::read(&h2).unwrap(), was);
}

/// `check: true` type-checks: nothing restarts.
#[test]
fn a_check_restarts_nothing() {
    let mut rig = Rig::new("rebuild-check", 7500);
    let pid = rig.pid();
    script(&rig.t.0.join("builder"), "echo \"$@\" > args\necho '    Checking clock v0.1.0 (/x)' >&2\n");
    rig.call(m::GAME_REBUILD, json!({"check": true, "profile": "play"})).unwrap();
    rig.until("the check's end", |_, app| !app.rebuild.busy());
    let v = rig.call(m::GAME_REBUILD_STATUS, Value::Null).unwrap();
    assert_eq!((&v["state"], &v["result"]["check"]), (&json!("done"), &json!(true)), "{v}");
    assert_eq!(rig.pid(), pid);
    let args = std::fs::read_to_string(rig.root().join("args")).unwrap();
    assert_eq!(args.trim(), "check -p cli --bin h2 --profile play --message-format=json");
}

/// `game.stop` while the new game is on its way ends the loop too.
#[test]
fn stopping_the_new_game_ends_the_rebuild() {
    let mut rig = Rig::new("rebuild-stop", 7600);
    // A game that opens no socket is on its way for as long as it lives.
    script(&rig.root().join("new-h2"), "[ \"$1\" = settings ] && exit 1\nexec sleep 60\n");
    script(&rig.t.0.join("builder"), BUILDS);
    rig.call(m::GAME_REBUILD, json!({})).unwrap();
    let started = rig.play.launches;
    rig.until("the new game's start", |play, _| play.launches > started);
    assert!(rig.call(m::GAME_REBUILD_CANCEL, Value::Null).unwrap_err().message.contains("game.stop"));
    rig.call(m::GAME_STOP, Value::Null).unwrap();
    rig.until("the rebuild's end", |_, app| !app.rebuild.busy());
    let v = rig.call(m::GAME_REBUILD_STATUS, Value::Null).unwrap();
    assert_eq!((&v["state"], &v["result"]["running"]), (&json!("cancelled"), &json!("none")), "{v}");
    assert!(rig.play.child.is_none());
}
