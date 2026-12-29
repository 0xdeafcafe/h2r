//! File > Share map (docs/apps/studio/shared-recipes.md): the shared copy of
//! a map New map made, built on a thread of its own by
//! `starter_map::shared`. The working map stays as it is; the copy is what
//! others play, and only its recipe leaves this machine.
use std::sync::{Arc, Mutex, mpsc};

use level_read::cutter::OffDisc;
use starter_map::shared::{self, Shared, Tools};

use super::App;
use super::structure::StructureError::{self, Failed, Refused};

/// The map being shared, and the last one that was.
#[derive(Default)]
pub(crate) struct Sharing {
    running: Option<Running>,
    /// Whether the last copy was made.
    went: Option<bool>,
}

struct Running {
    /// The package.
    name: String,
    /// What is being built, in words for the player.
    doing: Arc<Mutex<String>>,
    ended: mpsc::Receiver<Result<Shared, StructureError>>,
}

/// Why a map cannot be shared as it is, or what went wrong on the way.
fn told(e: starter_map::Error) -> StructureError {
    match e {
        starter_map::Error::Recipe(why) => Refused(why),
        other => Failed(other.to_string()),
    }
}

/// A shared copy, as the log and the status line say it.
fn receipt(name: &str, s: &Shared) -> Vec<String> {
    let mut lines: Vec<_> = s.left_out.iter().map(|what| format!("{name}, shared without {what}")).collect();
    lines.push(format!(
        "{name} is ready to share: {}. Others are sent its recipe and build it from their own disc. `h2 live maps publish {}` puts it on Live",
        s.map_id,
        s.dir.display()
    ));
    lines
}

impl App {
    /// The package being shared and what is done to it now.
    pub fn sharing(&self) -> Option<(&str, String)> {
        let r = self.sharing.running.as_ref()?;
        Some((&r.name, r.doing.lock().unwrap_or_else(|e| e.into_inner()).clone()))
    }

    /// Whether the last copy to share was made. None before the first.
    pub(super) fn shared_well(&self) -> Option<bool> {
        self.sharing.went
    }

    /// Why File > Share map can't run, if it can't.
    pub fn share_map_off(&self) -> Option<&'static str> {
        if self.sharing.running.is_some() {
            return Some("A map is being shared");
        }
        if self.new_map_running().is_some() {
            return Some("A new map is building");
        }
        if self.structure_package().is_none() {
            return Some("Open a map made by New map first");
        }
        self.structures_unsaved().then_some("Save the map first")
    }

    /// Why no map is built now: one is being shared, and is read meanwhile.
    pub(super) fn held_by_sharing(&self) -> Result<(), String> {
        match self.sharing() {
            Some((name, _)) => Err(format!("{name} is being shared: ask again when that is done")),
            None => Ok(()),
        }
    }

    /// Starts making the shared copy of package `name`, a map made by New
    /// map, as it is saved (`map.share`).
    pub fn share_map(&mut self, name: &str) -> Result<(), StructureError> {
        self.held_by_sharing().map_err(Refused)?;
        if self.new_map_running().is_some() {
            return Err(Refused("a map is being built: ask again when it is done".into()));
        }
        self.made_by_new_map(name, "map.share shares")?;
        self.saved_before(name, "what is shared is what is")?;
        let source = self.whole_disc().ok_or_else(|| {
            Refused("Open your Halo 2 disc first: a shared map is built from it, as it is for whoever gets it.".into())
        })?;
        // The ground, the sky and the water as they are now.
        super::environment::level_docs::flush(self);
        let (data, package) = (self.data_root(), name.to_owned());
        let elsewhere = Some(self.levels_here().elsewhere(&source));
        self.start_sharing(name, move |say| {
            let off = OffDisc { source, cache: agent_proto::cache_dir(), elsewhere };
            let disc = |stem: &str| off.map(stem);
            shared::share(&data, &package, &Tools { disc: &disc, cut: &off, say }).map_err(told)
        })
    }

    fn start_sharing(
        &mut self,
        name: &str,
        work: impl FnOnce(&dyn Fn(&str)) -> Result<Shared, StructureError> + Send + 'static,
    ) -> Result<(), StructureError> {
        let doing = Arc::new(Mutex::new(format!("Building {name} from your disc")));
        let (tx, ended) = mpsc::channel();
        let told = doing.clone();
        std::thread::Builder::new()
            .name("share-map".into())
            .spawn(move || {
                let say = |what: &str| what.clone_into(&mut told.lock().unwrap_or_else(|e| e.into_inner()));
                // Nobody listens once Studio closes.
                let _ = tx.send(work(&say));
                super::new_map::wake();
            })
            .map_err(|e| Failed(format!("no thread to share {name} on: {e}")))?;
        self.info(format!("making the shared copy of {name}..."));
        self.sharing.running = Some(Running { name: name.to_owned(), doing, ended });
        Ok(())
    }

    /// File > Share map: the open map's.
    pub(crate) fn run_share_map(&mut self) {
        let Some(name) = self.structure_package() else { return };
        if let Err(why) = self.share_map(&name) {
            self.error(why.to_string());
        }
    }

    /// Picks up a finished copy (each frame).
    pub(crate) fn poll_sharing(&mut self) {
        let Some(r) = &self.sharing.running else { return };
        let result = match r.ended.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(Failed(STOPPED.into())),
        };
        let _ = self.end_sharing(result);
    }

    /// Waits for the copy being made (`map.share`, tests).
    pub fn wait_sharing(&mut self) -> Result<Shared, StructureError> {
        let r = self.sharing.running.as_ref().ok_or_else(|| Refused("no map is being shared".into()))?;
        let result = r.ended.recv().unwrap_or_else(|_| Err(Failed(STOPPED.into())));
        self.end_sharing(result)
    }

    fn end_sharing(&mut self, result: Result<Shared, StructureError>) -> Result<Shared, StructureError> {
        let name = self.sharing.running.take().map(|r| r.name).unwrap_or_default();
        self.sharing.went = Some(result.is_ok());
        match &result {
            Ok(s) => {
                self.refresh_packages();
                self.game_maps_stale = true;
                for line in receipt(&name, s) {
                    self.info(line);
                }
            }
            Err(why) => self.error(format!("{name} is not shared: {why}")),
        }
        result
    }
}

const STOPPED: &str = "the build stopped short";

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(dir: &std::path::Path) -> Shared {
        Shared {
            dir: dir.to_path_buf(),
            map_id: "ab".repeat(32),
            recipe: "cd".repeat(32),
            bytes: 900,
            left_out: vec!["the scripts as you changed it: the shared map has New map's own".into()],
        }
    }

    #[test]
    fn a_map_is_shared_on_its_own_thread_and_nothing_is_built_meanwhile() {
        let t = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(t.path().to_path_buf());
        let (go, wait) = mpsc::channel::<()>();
        let (said, heard) = mpsc::channel::<()>();
        let at = copy(t.path());
        let gives = at.clone();
        app.start_sharing("field", move |say| {
            say("Building Field from your disc: the structures");
            said.send(()).unwrap();
            wait.recv().unwrap();
            Ok(gives)
        })
        .unwrap();
        heard.recv().unwrap();
        assert_eq!(app.sharing(), Some(("field", "Building Field from your disc: the structures".into())));
        let task = app.activity().into_iter().find(|t| t.key == "share").expect("in the footer");
        assert!(task.line().contains("the structures"), "{}", task.line());
        app.poll_sharing();
        assert!(app.sharing().is_some(), "it is not done");
        assert_eq!(app.share_map_off(), Some("A map is being shared"));
        assert!(app.held_by_sharing().unwrap_err().starts_with("field is being shared"));
        assert!(matches!(app.share_map("field"), Err(Refused(_))));

        go.send(()).unwrap();
        assert_eq!(app.wait_sharing(), Ok(at.clone()));
        assert!(app.sharing().is_none() && app.held_by_sharing().is_ok());
        assert!(app.activity().iter().all(|t| t.key != "share"));
        let said = app.status().unwrap().text().to_owned();
        assert!(said.contains(&at.map_id) && said.contains("recipe"), "{said}");
    }

    #[test]
    fn a_map_that_cannot_be_shared_says_why() {
        let mut app = App::new();
        assert_eq!(app.share_map_off(), Some("Open a map made by New map first"));
        assert!(matches!(app.wait_sharing(), Err(Refused(_))));
        app.start_sharing("field", |_| Err(Refused("the ground of Field was changed after it was built".into())))
            .unwrap();
        assert!(app.wait_sharing().is_err());
        assert!(app.status().unwrap().text().contains("field is not shared: the ground of Field"));
    }
}
