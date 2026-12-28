//! Every map's characters, read on a worker, and one of them put on the
//! page.

use std::path::PathBuf;
use std::sync::mpsc::{self, TryRecvError};

use map::{Map, TagId};

use super::{Catalog, MapCharacters};
use crate::app::App;
use crate::app::anim::AnimError;
use crate::app::pose::{Character, CharacterRow, characters_in};
use crate::app::pose_ask::Ask;
use crate::app::side_reads::Then;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether there is a game to take a character of.
    pub(crate) fn pose_has_game(&self) -> bool {
        self.source().is_some()
    }

    /// The catalogue of every map's characters: started on the first ask
    /// for the open source (again when the source changes), and taken in
    /// as the worker reads each map.
    pub fn pose_catalog(&mut self) -> &Catalog {
        let source = self.source().map(|s| s.path().to_path_buf());
        let cat = &mut self.pose.catalog;
        if cat.source != source {
            *cat = Catalog { source: source.clone(), ..Catalog::default() };
            if let Some(src) = self.source() {
                let names = src.map_names();
                let homes: Vec<(String, Result<(PathBuf, Option<(u64, u64)>), String>)> = names
                    .iter()
                    .map(|n| (n.clone(), src.location(n).map_err(|e| format!("{e:#}"))))
                    .collect();
                let (tx, rx) = mpsc::channel();
                let spawned = std::thread::Builder::new().name("studio-pose-catalog".into()).spawn(move || {
                    for (map, home) in homes {
                        let rows = home.and_then(|(path, region)| read_map(&path, region));
                        if tx.send(MapCharacters { map, rows }).is_err() {
                            return;
                        }
                    }
                });
                let cat = &mut self.pose.catalog;
                cat.total = names.len();
                if spawned.is_ok() {
                    cat.rx = Some(rx);
                }
            }
        }
        let cat = &mut self.pose.catalog;
        if let Some(rx) = &cat.rx {
            loop {
                match rx.try_recv() {
                    Ok(m) => cat.maps.push(m),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        cat.rx = None;
                        break;
                    }
                }
            }
        }
        &self.pose.catalog
    }

    /// Put a picked character on the page ([`Self::pose_pick`]), once its
    /// map's tags are read. The head and the Character card name it, so
    /// the stat line keeps only a failure.
    pub(crate) fn pose_show(&mut self, map: &str, object: TagId) {
        let shown = self.shown_map_name().is_some_and(|n| n.eq_ignore_ascii_case(map));
        if !shown && self.browse_waits(map, Some(Then::Pose { map: map.to_owned(), object })) {
            return;
        }
        self.pose_ask(Ask::Show { map: map.to_owned(), object });
    }

    /// Put character `object` of map `map` on the page: the map is shown
    /// in the Tags tool read only first when it is not the one shown (the
    /// level open stays the level), then [`App::pose_open`].
    pub fn pose_pick(&mut self, map: &str, object: TagId) -> Result<&Character, AnimError> {
        let shown = |app: &App| app.shown_map_name().is_some_and(|n| n.eq_ignore_ascii_case(map));
        if !shown(self) {
            self.inline(|app| app.browse_tags(Some(map)));
            if !shown(self) {
                return Err(AnimError::Refused(format!("{map} did not open in the Tags tool")));
            }
        }
        self.pose_open(object)
    }
}

/// The characters of the map at `path` (`region` of it on a disc).
fn read_map(path: &std::path::Path, region: Option<(u64, u64)>) -> Result<Vec<CharacterRow>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let reader = std::io::BufReader::new(file);
    let mut map = match region {
        Some((base, len)) => Map::from_region(reader, base, len),
        None => Map::from_reader(reader),
    }
    .map_err(|e| e.to_string())?;
    characters_in(&mut map)
}
