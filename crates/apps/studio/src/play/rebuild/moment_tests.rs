//! The moment carried over, or why not, against the invented games of
//! [`super::tests`] with an invented machine behind their `state.*`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent::{SnapshotMachine, Snapshots};
use agent_proto::state::{HashCheck, List, Loaded, Saved};
use agent_proto::{At, RpcError, code};
use serde_json::{Value, json};

use super::tests::{BUILDS, Rig, STARTS, Shown, script};
use crate::play::tests::move_flag;

/// The store the old game and the new one share, and what they were asked.
#[derive(Default)]
struct Shelf {
    dir: PathBuf,
    asked: Vec<&'static str>,
    /// What a save or a load answers in place of working.
    save: Option<RpcError>,
    load: Option<RpcError>,
    /// Whether a load finds the memory that was saved.
    differs: bool,
}

#[derive(Clone)]
struct Invented(Arc<Mutex<Shelf>>);

impl Invented {
    fn file(&self, name: &str) -> PathBuf {
        self.0.lock().unwrap().dir.join(format!("{name}.h2snap"))
    }

    /// Give `shown` this machine for as long as it lives.
    fn runs(&self, shown: &Shown) {
        shown.game.agent.set_snapshots(Box::new(self.clone()));
        let (agent, mut machine) = (shown.game.agent.clone(), self.clone());
        let alive = Arc::downgrade(&shown.alive);
        std::thread::spawn(move || {
            while alive.strong_count() > 0 {
                agent.run_snapshots(&mut machine);
                std::thread::sleep(Duration::from_millis(2));
            }
        });
    }

    fn asked(&self) -> Vec<&'static str> {
        self.0.lock().unwrap().asked.clone()
    }

    fn files(&self) -> usize {
        std::fs::read_dir(&self.0.lock().unwrap().dir).unwrap().count()
    }
}

impl Snapshots for Invented {
    fn list(&mut self) -> Result<List, RpcError> {
        Ok(List::default())
    }
    fn remove(&mut self, _: &str) -> Result<(), RpcError> {
        Ok(())
    }
    fn exists(&mut self, name: &str) -> bool {
        self.file(name).is_file()
    }
}

impl SnapshotMachine for Invented {
    fn blockers(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn save(&mut self, name: &str, _: bool, _: &At, _: bool) -> Result<Saved, RpcError> {
        let file = self.file(name);
        let mut shelf = self.0.lock().unwrap();
        shelf.asked.push("save");
        if let Some(e) = shelf.save.clone() {
            return Err(e);
        }
        std::fs::write(&file, "the machine").unwrap();
        Ok(Saved { name: name.into(), path: file.display().to_string(), ..Default::default() })
    }
    fn load(&mut self, name: &str, _: bool) -> Result<Loaded, RpcError> {
        let mut shelf = self.0.lock().unwrap();
        shelf.asked.push("load");
        if let Some(e) = shelf.load.clone() {
            return Err(e);
        }
        let hash = HashCheck { checked: true, equal: !shelf.differs, differing_mib: Vec::new() };
        Ok(Loaded { name: name.into(), tick: 4321, hash, ..Default::default() })
    }
}

/// A rig whose two games save and load.
fn rig(tag: &str, first: u32) -> (Rig, Invented) {
    let rig = Rig::new(tag, first);
    let dir = rig.t.0.join("shelf");
    std::fs::create_dir_all(&dir).unwrap();
    let machine = Invented(Arc::new(Mutex::new(Shelf { dir, ..Default::default() })));
    machine.runs(&rig.old);
    machine.runs(&rig.new);
    (rig, machine)
}

/// The end's `result`, of a rebuild that worked.
fn rebuilt(rig: &mut Rig) -> Value {
    let v = rig.rebuild(BUILDS);
    assert_eq!((&v["state"], &v["result"]["running"]), (&json!("done"), &json!("new")), "{v}");
    assert_eq!(v["result"]["why"], Value::Null, "{v}");
    v["result"].clone()
}

#[track_caller]
fn afresh(result: &Value, why: &str) {
    assert_eq!((&result["moment"]["held"], &result["moment"]["tick"]), (&json!(false), &Value::Null), "{result}");
    let said = result["moment"]["why"].as_str().unwrap();
    assert!(said.contains(why), "{said}");
}

/// The files Studio kept of the old games' levels.
fn kept_copies(rig: &Rig) -> usize {
    let copy = |n| crate::play::launch::scratch().join(format!("moment-{n}.map"));
    (rig.first..rig.first + STARTS).filter(|n| copy(*n).exists()).count()
}

#[test]
fn the_new_game_goes_on_from_the_old_ones_moment() {
    let (mut rig, machine) = rig("moment-held", 7700);
    let r = rebuilt(&mut rig);
    assert_eq!(r["moment"], json!({"held": true, "tick": 4321, "why": null}));
    assert_eq!(machine.asked(), ["save", "load"]);
    assert_eq!(rig.play.launches, rig.first + 2, "one start for it");
    assert!(r["first_picture_s"].as_f64() >= r["boot_s"].as_f64());
    assert_eq!((machine.files(), kept_copies(&rig)), (0, 0), "nothing of it is left");
    let line = rig.app.rebuild.last().unwrap().line();
    assert!(line.contains("at the same moment (tick 4321)"), "{line}");
}

/// The snapshot holds the level the old game was started with, so an edit
/// since would be undone by it.
#[test]
fn an_edit_since_the_start_starts_the_level_afresh() {
    let (mut rig, machine) = rig("moment-edited", 7710);
    move_flag(&mut rig.app, [9.0, 1.0, 2.0]);
    afresh(&rebuilt(&mut rig), "edits the old game was not started with");
    assert_eq!(machine.asked(), ["save"], "the new game was not asked");
    assert_eq!((machine.files(), kept_copies(&rig)), (0, 0));
}

#[test]
fn a_level_loaded_again_in_the_game_is_not_saved() {
    let (mut rig, machine) = rig("moment-reloaded", 7720);
    rig.play.own_reloaded = true;
    afresh(&rebuilt(&mut rig), "loaded again");
    assert!(machine.asked().is_empty());
}

/// A build that changes how state is written gives a game that would read
/// the old one's wrongly. The build after it goes on again.
#[test]
fn a_change_to_the_code_that_saves_starts_the_level_afresh() {
    let (mut rig, machine) = rig("moment-code", 7730);
    let krate = rig.root().join("crates/runtime/snapshot");
    std::fs::create_dir_all(krate.join("src")).unwrap();
    std::fs::write(krate.join("Cargo.toml"), "").unwrap();
    std::fs::write(krate.join("src/lib.rs"), "pub struct Header(u8);").unwrap();
    afresh(&rebuilt(&mut rig), "code that saves");
    assert!(machine.asked().is_empty());

    assert_eq!(rebuilt(&mut rig)["moment"]["held"], true);
    assert_eq!(machine.asked(), ["save", "load"]);
}

#[test]
fn a_game_too_busy_to_save_starts_the_level_afresh() {
    let (mut rig, machine) = rig("moment-busy", 7740);
    machine.0.lock().unwrap().save = Some(RpcError::new(code::BUSY, "a movie plays"));
    afresh(&rebuilt(&mut rig), "a movie plays");
    assert_eq!(machine.asked(), ["save"]);
    assert_eq!(rig.play.launches, rig.first + 2);
}

/// A load that was refused before it did anything leaves a good game: it
/// goes on, with no other start.
#[test]
fn a_refused_load_keeps_the_new_game() {
    let (mut rig, machine) = rig("moment-refused", 7750);
    machine.0.lock().unwrap().load = Some(RpcError::new(code::UNAVAILABLE, "kernel: version 9 (nothing was loaded)"));
    afresh(&rebuilt(&mut rig), "version 9");
    assert_eq!(machine.asked(), ["save", "load"]);
    assert_eq!(rig.play.launches, rig.first + 2);
}

/// One that stopped half way, or whose memory is not the one saved, leaves
/// a game that is neither: the new binary starts once more without it.
#[test]
fn a_broken_load_starts_the_new_game_once_more() {
    assert!(STARTS >= 6, "two rebuilds of up to two starts each");
    let (mut rig, machine) = rig("moment-broken", 7760);
    machine.0.lock().unwrap().differs = true;
    afresh(&rebuilt(&mut rig), "memory");
    assert_eq!(rig.play.launches, rig.first + 3);

    machine.0.lock().unwrap().load = Some(RpcError::new(code::UNAVAILABLE, "xapi: short (guest loaded before it)"));
    afresh(&rebuilt(&mut rig), "xapi: short");
    assert_eq!(rig.play.launches, rig.first + 5);
    assert_eq!((machine.files(), kept_copies(&rig)), (0, 0));
}

/// The new binary's game ends before its level: the old one runs again,
/// from the moment it was stopped at.
#[test]
fn the_old_game_comes_back_at_its_own_moment() {
    let (mut rig, machine) = rig("moment-back", 7770);
    script(&rig.root().join("new-h2"), "[ \"$1\" = settings ] && exit 1\nexit 3\n");
    let v = rig.rebuild(BUILDS);
    assert_eq!((&v["state"], &v["result"]["running"]), (&json!("failed"), &json!("old")), "{v}");
    assert_eq!(v["result"]["moment"]["held"], true, "{v}");
    assert_eq!(machine.asked(), ["save", "load"]);
}
