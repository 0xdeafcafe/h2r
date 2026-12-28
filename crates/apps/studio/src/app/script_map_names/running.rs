//! The names of the level the running game plays, for a game type written
//! with no level open. The level is read off the source on a thread of its
//! own, once for each level the game goes to.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use editor_core::MapSource;
use scenario_edit::Scenario;
use script_names::{Builder, Index};
use tags::registry::Registry;

use super::{add_enums, add_tags, level};
use crate::app::App;
use crate::app::tag_doc::TagDoc;

#[derive(Default)]
pub(crate) struct Running {
    /// The level as the game calls it.
    of: String,
    job: Option<Receiver<Result<Index, String>>>,
    names: Option<Index>,
}

fn read(source: &Path, map: &str, registry: &'static Registry) -> Result<Index, String> {
    let source = MapSource::open(source).map_err(|e| format!("{e:#}"))?;
    let mut file = source.open_map(map).map_err(|e| format!("{e:#}"))?;
    let scenario = Scenario::read(&mut file).map_err(|e| e.to_string())?;
    let mut tags = TagDoc::new(registry);
    tags.load(&mut file).map_err(|e| e.to_string())?;
    let mut builder = Builder::default();
    level::add_level(&mut builder, &scenario, &tags);
    add_tags(&mut builder, &tags);
    add_enums(&mut builder);
    Ok(builder.finish())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The level the paired game plays, as the game calls it.
    pub(crate) fn running_level(&self) -> Option<&str> {
        let game = self.pairing.published.as_ref().filter(|s| s["state"] == "connected")?;
        game["map"].as_str().filter(|map| !map.is_empty())
    }

    /// Its names, once they are read. None while they are, with no game, and
    /// for a level the source has not.
    pub(super) fn running_names(&mut self) -> Option<Index> {
        let map = self.running_level()?.to_owned();
        if self.scripts.level_names.running.of != map {
            let source = self.source.as_ref()?.path().to_path_buf();
            let registry = self.tags.registry();
            let (tell, told) = channel();
            let of = map.clone();
            let started = std::thread::Builder::new().name("rules-level-names".into()).spawn(move || {
                let _ = tell.send(read(&source, &of, registry));
            });
            self.scripts.level_names.running = Running { of: map.clone(), job: started.is_ok().then_some(told), names: None };
        }
        let name = self.name_of_map(&map);
        let running = &mut self.scripts.level_names.running;
        if let Some(job) = &running.job {
            match job.try_recv() {
                Err(TryRecvError::Empty) => crate::perf::keep_drawing("the running level's names"),
                Err(TryRecvError::Disconnected) => running.job = None,
                Ok(names) => {
                    running.job = None;
                    match names {
                        Ok(names) => running.names = Some(names.of_level(&name)),
                        Err(why) => self.notice(format!("The names of {name} could not be read: {why}")),
                    }
                }
            }
        }
        self.scripts.level_names.running.names.clone()
    }
}
