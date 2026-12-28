//! One worker per open, independent of World visibility, its socket and
//! the menu lifetime. Closing the document drops the receiver and token.
use std::io::{Read, Seek, SeekFrom, Write};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, mpsc};

use ::level_view::atlas::{Atlas, Survey};
use crate::app::rendered_bsp::pictures::Prepared;
use ::level_view::atlas_picture::{Renderer, has_detail};
use content_hash::{Hasher, Sha256};
use paced_work::{Unit, Units};
use scenario_edit::{MapSource, Session, geometry::LitWorld};

pub(super) enum Event {
    Plan(Arc<Atlas>, Vec<Prepared>),
    Ready(usize, Prepared),
    Failed(Option<usize>, String),
    Warning(String),
    Done,
}

#[derive(Default)]
pub struct Cache(Option<Batch>);

struct Batch {
    world: u64,
    replies: mpsc::Receiver<Event>,
    _owner: Arc<()>,
    complete: bool,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache").field("world", &self.0.as_ref().map(|b| b.world)).finish()
    }
}

impl Cache {
    pub(super) fn step(&mut self, session: &mut Session, atlas: Option<Arc<Atlas>>, current: Option<u16>) -> Vec<Event> {
        let world = session.world_rev();
        if self.0.as_ref().is_some_and(|b| b.world != world) { self.0 = None; }
        if self.0.is_none() {
            let (done, replies) = mpsc::channel();
            let owner = Arc::new(());
            let cancel = Arc::downgrade(&owner);
            self.0 = Some(Batch { world, replies, _owner: owner, complete: false });
            let source = session.source().cloned();
            let survey = atlas.is_none().then(|| Survey::read(session));
            let loaded = session.take_picker_geometry();
            let spawn = std::thread::Builder::new().name("BSP pictures".into()).spawn(move || {
                let atlas = atlas.unwrap_or_else(|| {
                    let atlas = Arc::new(survey.unwrap().build());
                    let layers = atlas.parts.iter().map(Prepared::plan).collect();
                    let _ = done.send(Event::Plan(atlas.clone(), layers));
                    atlas
                });
                let result = source.ok_or_else(|| "No level file".to_owned())
                    .and_then(|source| draw(source, loaded, &atlas, current, &|event| { let _ = done.send(event); }, cancel));
                if let Err(reason) = result { let _ = done.send(Event::Failed(None, reason)); }
                let _ = done.send(Event::Done);
            });
            if let Err(e) = spawn {
                self.0.as_mut().unwrap().complete = true;
                return vec![Event::Failed(None, format!("Could not start the picture worker: {e}"))];
            }
        }
        let mut events = Vec::new();
        if let Some(batch) = &mut self.0 {
            while !batch.complete {
                match batch.replies.try_recv() {
                    Ok(Event::Done) => batch.complete = true,
                    Ok(event) => events.push(event),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        batch.complete = true;
                        events.push(Event::Failed(None, "The picture worker stopped unexpectedly".into()));
                    }
                }
            }
        }
        events
    }

    pub(super) fn drawing(&self) -> bool {
        self.0.as_ref().is_some_and(|b| !b.complete)
    }
}

/// The store knows its image's SHA-256. A resolved package can override
/// that image. Hash just the map when it is a region of a disc.
fn level_hash(source: &MapSource, cancel: &Weak<()>) -> Option<Sha256> {
    if source.bytes.is_none() && let Some(hash) = source.store_hash().and_then(|s| s.parse().ok()) {
        return Some(hash);
    }
    let (mut reader, offset, mut left) = source.reader_region().ok()?;
    reader.seek(SeekFrom::Start(offset)).ok()?;
    let mut hasher = Hasher::default();
    let mut buf = vec![0; 256 * 1024];
    while left != 0 {
        cancel.upgrade()?;
        let n = left.min(buf.len() as u64) as usize;
        reader.read_exact(&mut buf[..n]).ok()?;
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    Some(hasher.finish())
}

/// Where every level's pictures are kept.
fn kept_in() -> PathBuf {
    agent_proto::cache_dir().join("studio/bsp-pictures/v3")
}

/// The pictures of the disc's levels, drawn before one is opened: a list of
/// levels for the queue that gets things ready (`app::ready_work`). A level
/// that was drawn whole leaves a mark beside its pictures, named by its name,
/// size and header, so that a later start need not read it.
pub(crate) struct Plans {
    disc: Arc<editor_core::MapSource>,
    /// By map and by name.
    levels: Vec<(String, String)>,
}

impl Plans {
    pub(crate) fn new(disc: Arc<editor_core::MapSource>, levels: Vec<(String, String)>) -> Self {
        Self { disc, levels }
    }

    fn mark(&self, level: &str) -> Result<PathBuf, String> {
        let key = crate::app::palettes::maps_key(vec![level.to_owned()], |name| self.disc.location(name))?;
        Ok(kept_in().join(format!("{key}.drawn")))
    }
}

impl Units for Plans {
    fn list(&self) -> Result<Vec<Unit>, String> {
        let kept = |level: &str| self.mark(level).is_ok_and(|mark| mark.is_file());
        Ok(self.levels.iter().map(|(level, name)| Unit { name: name.clone(), kept: kept(level) }).collect())
    }

    fn make(&self, at: usize) -> Result<(), String> {
        let (level, _) = self.levels.get(at).ok_or("no such level")?;
        let (path, region) = self.disc.location(level).map_err(|e| format!("{e:#}"))?;
        let source = MapSource::region(&path, region);
        let mut session = Session::default();
        session.keep_picker_geometry = true;
        session.open_named(source.clone(), level).map_err(|e| e.to_string())?;
        let atlas = Survey::read(&session).build();
        let loaded = session.take_picker_geometry();
        drop(session);
        let wrong = RefCell::new(None);
        let tell = |event| {
            if let Event::Failed(_, why) | Event::Warning(why) = event {
                wrong.borrow_mut().get_or_insert(why);
            }
        };
        let owner = Arc::new(());
        draw(source, loaded, &atlas, None, &tell, Arc::downgrade(&owner))?;
        if let Some(why) = wrong.take() {
            return Err(why);
        }
        save(&self.mark(level)?, &[]).map_err(|e| e.to_string())
    }
}

fn save(path: &Path, rgba: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(rgba)?;
    temp.persist(path)?;
    Ok(())
}

fn draw(
    source: MapSource, loaded: Option<LitWorld>, atlas: &Atlas,
    current: Option<u16>, tell: &dyn Fn(Event), cancel: Weak<()>,
) -> Result<(), String> {
    let dir = level_hash(&source, &cancel).map(|hash| kept_in().join(hash.to_string()));
    let cancelled = || cancel.strong_count() == 0;
    if dir.is_none() && !cancelled() {
        tell(Event::Warning("Could not read the level for the picture cache".into()));
    }
    let mut missing = Vec::new();
    for i in 0..atlas.parts.len() {
        if cancelled() { return Ok(()); }
        let path = dir.as_ref().map(|d| d.join(format!("{i}.rgba")));
        if let Some(file) = &path {
            match std::fs::read(file) {
                Ok(bytes) if has_detail(&bytes) => {
                    tell(Event::Ready(i, Prepared::rendered(bytes, atlas.parts[i].frame)));
                    continue;
                }
                Ok(_) => { tell(Event::Warning("Damaged BSP picture. Drawing it again.".into())); }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => { tell(Event::Warning(format!("Could not read the BSP picture: {e}"))); }
            }
        }
        missing.push((i, path));
    }
    if missing.is_empty() || cancelled() { return Ok(()); }
    missing.sort_by_key(|&(i, _)| Some(i as u16) != current);
    let mut renderer = Renderer::new(&source, loaded)?;
    for (i, path) in missing {
        if cancelled() { break; }
        match renderer.draw(atlas, i) {
            Ok(layer) => {
                if let Some(reason) = layer.warning {
                    tell(Event::Warning(format!("BSP {i}: {reason}")));
                } else if let Some(path) = path && let Err(e) = save(&path, &layer.rgba) {
                    tell(Event::Warning(format!("Could not save the BSP picture: {e}")));
                }
                tell(Event::Ready(i, Prepared::rendered(layer.rgba, atlas.parts[i].frame)));
            }
            Err(reason) => { tell(Event::Failed(Some(i), reason)); }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_reports_a_missing_source_without_a_world_frame_or_menu() {
        let mut cache = Cache::default();
        let atlas = Atlas { parts: vec![Default::default()], ..Atlas::default() };
        let events = cache.step(&mut Session::new(), Some(Arc::new(atlas)), None);
        let batch = cache.0.as_ref().expect("started without a live renderer");
        let first = events.into_iter().next().unwrap_or_else(|| {
            batch.replies.recv_timeout(std::time::Duration::from_secs(2)).unwrap()
        });
        assert!(matches!(first, Event::Failed(None, reason) if reason == "No level file"));
    }

    #[test]
    fn level_key_covers_only_the_map_and_prefers_resolved_package_bytes() {
        let mut disc = tempfile::NamedTempFile::new().unwrap();
        disc.write_all(b"beforeMAPafter").unwrap();
        let mut source = MapSource::region(disc.path(), Some((6, 3)));
        let owner = Arc::new(());
        let cancel = Arc::downgrade(&owner);
        assert_eq!(level_hash(&source, &cancel), Some(Sha256::of(b"MAP")));
        source.bytes = Some(Arc::from(&b"package"[..]));
        assert_eq!(level_hash(&source, &cancel), Some(Sha256::of(b"package")));
        drop(owner);
        assert_eq!(level_hash(&source, &cancel), None);
    }
}
