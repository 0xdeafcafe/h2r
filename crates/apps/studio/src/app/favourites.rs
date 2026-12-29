//! The Disc browser's user-local favourites and most recently visited tags.
//! Collections belong to the mounted source. A package opened over its base
//! map has its own collection. Switching maps preserves recent visit order.
//!
//! The lists change at once; a thread of their own writes them
//! ([`Writer`]), for a write is only done when the drive says it is, and
//! every tag opened for the first time makes one.
use super::{App, disc_search::DiscIndex, tag_doc::TagDoc};
use map::TagId;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;

const RECENT_LIMIT: usize = 32;

// Map, datum and group/path. The path verifies the datum when a file is
// replaced, and lets a named bookmark survive tag table reordering.
type Bookmark = (String, u32, String, String);
type Collections = BTreeMap<String, Vec<Bookmark>>;

/// One change of the lists, done to those shown and to those in the file.
#[derive(Clone)]
struct Step {
    shelf: String,
    mark: Bookmark,
    recent: bool,
    on: bool,
    /// The other tags of the map with the mark's group and path: their
    /// bookmarks stay.
    twins: Vec<u32>,
}

impl Step {
    fn apply(&self, lists: &mut Collections) {
        let (mark, list) = (&self.mark, lists.entry(self.shelf.clone()).or_default());
        list.retain(|(map, id, group, path)| {
            map != &mark.0 || group != &mark.2 || path != &mark.3 || self.twins.contains(id)
        });
        if self.on {
            list.insert(0, mark.clone());
        }
        if self.recent {
            list.truncate(RECENT_LIMIT);
        }
    }
}

/// The thread the file is written on, and what it has not told of yet.
struct Writer {
    steps: mpsc::Sender<Step>,
    /// How many steps a write was of, and the lists as the file has them.
    done: mpsc::Receiver<(usize, io::Result<Collections>)>,
    waiting: usize,
    thread: JoinHandle<()>,
}

impl Writer {
    fn start(file: PathBuf) -> io::Result<Self> {
        let (steps, due) = mpsc::channel::<Step>();
        let (tell, done) = mpsc::channel();
        let thread = std::thread::Builder::new().name("studio-bookmarks".into()).spawn(move || {
            while let Ok(first) = due.recv() {
                let steps: Vec<Step> = std::iter::once(first).chain(due.try_iter()).collect();
                // Nobody listens once ick is closing; the file is written all the same.
                let _ = tell.send((steps.len(), Favourites::write(&file, &steps)));
                super::new_map::wake();
            }
        })?;
        Ok(Self { steps, done, waiting: 0, thread })
    }
}

pub(crate) struct Favourites {
    file: Option<PathBuf>,
    lists: Collections,
    writer: Option<Writer>,
}

impl Default for Favourites {
    fn default() -> Self {
        if cfg!(test) {
            Self {
                file: None,
                lists: Collections::new(),
                writer: None,
            }
        } else {
            Self::at(content::store::default_data_root())
        }
    }
}

/// What was changed last is in the file before ick ends.
impl Drop for Favourites {
    fn drop(&mut self) {
        if let Some(Writer { steps, thread, .. }) = self.writer.take() {
            drop(steps);
            let _ = thread.join();
        }
    }
}

impl Favourites {
    pub(super) fn at(root: PathBuf) -> Self {
        let file = root.join("studio").join("tag-bookmarks.json");
        Self {
            lists: Self::read(&file).unwrap_or_default(),
            file: Some(file),
            writer: None,
        }
    }

    fn read(file: &Path) -> io::Result<Collections> {
        match fs::read(file) {
            Ok(data) => serde_json::from_slice(&data).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Collections::new()),
            Err(e) => Err(e),
        }
    }

    /// Does `steps` to the lists in the file, which another ick may have
    /// changed since, and answers them as they are then.
    fn write(file: &Path, steps: &[Step]) -> io::Result<Collections> {
        fs::create_dir_all(file.parent().expect("the ick data directory"))?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(file.with_extension("lock"))?;
        guard.lock()?;
        let mut lists = Self::read(file)?;
        for step in steps {
            step.apply(&mut lists);
        }
        content::store::write_atomic(file, &serde_json::to_vec(&lists)?)?;
        Ok(lists)
    }

    fn list(&self, shelf: &str) -> &[Bookmark] {
        self.lists.get(shelf).map(Vec::as_slice).unwrap_or_default()
    }

    /// Changes the lists now, and the file on its thread. An error is that
    /// the thread did not start; one of the write comes from [`Self::poll`].
    fn change(
        &mut self,
        shelf: String,
        mark: Bookmark,
        recent: bool,
        on: bool,
        doc: &TagDoc,
    ) -> io::Result<()> {
        // Repeated selection by the document and its inspector is one visit.
        if recent && self.list(&shelf).first() == Some(&mark) {
            return Ok(());
        }
        let twins = doc
            .tags()
            .iter()
            .filter(|t| t.id.0 != mark.1 && t.name == mark.3 && super::kinds::group_id(t.group) == mark.2)
            .map(|t| t.id.0)
            .collect();
        let step = Step { shelf, mark, recent, on, twins };
        step.apply(&mut self.lists);
        let Some(file) = &self.file else { return Ok(()) };
        if self.writer.is_none() {
            self.writer = Some(Writer::start(file.clone())?);
        }
        let writer = self.writer.as_mut().expect("started above");
        writer.steps.send(step).map_err(|_| io::Error::other("the thread that writes them stopped"))?;
        writer.waiting += 1;
        Ok(())
    }

    /// Takes what was written since, with another ick's changes once none
    /// of ours is on its way, and says why one was not.
    fn poll(&mut self) -> Option<io::Error> {
        let writer = self.writer.as_mut()?;
        let mut failed = None;
        while let Ok((steps, wrote)) = writer.done.try_recv() {
            writer.waiting -= steps;
            match wrote {
                Ok(lists) if writer.waiting == 0 => self.lists = lists,
                Ok(_) => {}
                Err(e) => failed = Some(e),
            }
        }
        failed
    }
}

impl App {
    fn shelf(&self, recent: bool, browsed: bool) -> String {
        let source = self
            .source()
            .map(|s| s.path())
            .or_else(|| self.session.source().map(|s| s.path.as_path()));
        let package = (!browsed).then(|| self.opened_package()).flatten();
        let pack = (!browsed).then(|| self.opened_pack_map()).flatten();
        serde_json::json!([
            source.map(|p| p.to_string_lossy()),
            package,
            pack,
            if recent { "recent" } else { "favourites" }
        ])
        .to_string()
    }

    fn bookmark(&self, id: TagId, browsed: bool) -> Option<Bookmark> {
        let doc = if browsed {
            self.shown_tags()
        } else {
            &self.tags
        };
        let tag = doc.tag(id)?;
        let map = if browsed {
            self.browsing()
        } else {
            super::disc::open_map_name(self)
        }?;
        Some((
            map.to_owned(),
            id.0,
            super::kinds::group_id(tag.group),
            tag.name.clone(),
        ))
    }

    fn change_bookmark(
        &mut self,
        mark: Bookmark,
        browsed: bool,
        recent: bool,
        on: bool,
    ) -> io::Result<()> {
        let shelf = self.shelf(recent, browsed);
        let doc = self
            .tag_browse
            .as_ref()
            .filter(|_| browsed)
            .map_or(&self.tags, |b| &b.doc);
        self.favourites.change(shelf, mark, recent, on, doc)
    }

    pub(crate) fn set_tag_favourite(&mut self, id: TagId, on: bool) -> Result<(), String> {
        let browsed = self.browsing().is_some();
        let mark = self.bookmark(id, browsed).ok_or("Select a tag first")?;
        self.change_bookmark(mark, browsed, false, on)
            .map_err(|e| format!("Save tag favourites: {e}"))
    }

    pub(crate) fn tag_is_favourite(&self, id: TagId) -> bool {
        self.saved_tags(false).contains(&id)
    }

    /// Takes what the bookmarks' thread wrote ([`App::poll_loads`]).
    pub(super) fn poll_bookmarks(&mut self) {
        if let Some(e) = self.favourites.poll() {
            self.error(format!("The favourite and recent tags could not be saved: {e}"));
        }
    }

    /// Whether the file has every change made to the bookmarks, for a test
    /// that reads it.
    #[cfg(test)]
    pub(crate) fn bookmarks_are_written(&mut self) -> bool {
        self.poll_bookmarks();
        self.favourites.writer.as_ref().is_none_or(|w| w.waiting == 0)
    }

    pub(super) fn remember_tag(&mut self, id: TagId, browsed: bool) {
        let Some(mark) = self.bookmark(id, browsed) else {
            return;
        };
        if let Err(e) = self.change_bookmark(mark, browsed, true, true) {
            self.error(format!("Save recent tags: {e}"));
        }
    }

    /// Saved tags in the displayed document, with stale entries omitted.
    pub(crate) fn saved_tags(&self, recent: bool) -> Vec<TagId> {
        let Some(map) = self.browsing().or_else(|| super::disc::open_map_name(self)) else {
            return Vec::new();
        };
        let doc = self.shown_tags();
        self.favourites
            .list(&self.shelf(recent, self.browsing().is_some()))
            .iter()
            .filter(|(m, ..)| m.eq_ignore_ascii_case(map))
            .filter_map(|(_, datum, group, path)| {
                let matches = |t: &super::tag_doc::TagEntry| {
                    super::kinds::group_id(t.group) == *group && t.name == *path
                };
                doc.tag(TagId(*datum))
                    .filter(|t| matches(t))
                    .or_else(|| doc.tags().iter().find(|t| matches(t)))
                    .map(|t| t.id)
            })
            .collect()
    }

    /// A command search can compare stable identities before reading any maps.
    pub(super) fn recent_command_tags(&self) -> Vec<String> {
        self.favourites.list(&self.shelf(true, self.browsing().is_some())).iter()
            .map(|(map, _, group, path)| format!("tag:{map}:{group}:{path}"))
            .collect()
    }

    /// Across all maps, using the browser's index so outdated bookmarks
    /// cannot open a different tag that reused the same datum.
    pub(crate) fn disc_saved_tags(&self, recent: bool, index: &DiscIndex) -> Vec<(String, TagId)> {
        self.favourites
            .list(&self.shelf(recent, self.browsing().is_some()))
            .iter()
            .filter_map(|(map, datum, group, path)| {
                let matches = |t: &super::disc_search::DiscTag| {
                    t.map.eq_ignore_ascii_case(map) && t.group == *group && t.path == *path
                };
                let row = index
                    .row_for(map, *datum)
                    .map(|i| &index.rows[i])
                    .filter(|t| matches(t))
                    .or_else(|| index.rows.iter().find(|t| matches(t)))?;
                Some((row.map.clone(), TagId(row.tag)))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::Temp;

    fn visit(path: &str) -> Step {
        Step { shelf: "recent".into(), mark: ("a".into(), 1, "deca".into(), path.into()), recent: true, on: true, twins: Vec::new() }
    }

    /// The writer waits for the lock another ick has; a visit does not wait
    /// for the writer, and is in the file once ick is gone.
    #[test]
    fn a_visit_does_not_wait_for_the_drive() {
        let t = Temp::new("bookmarks-aside");
        let mut kept = Favourites::at(t.0.clone());
        let file = kept.file.clone().unwrap();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let held = File::create(file.with_extension("lock")).unwrap();
        held.lock().unwrap();
        let doc = TagDoc::default();
        kept.change("recent".into(), visit("metal").mark, true, true, &doc).unwrap();
        kept.change("recent".into(), visit("glass").mark, true, true, &doc).unwrap();
        let paths = |lists: &Collections| lists["recent"].iter().map(|m| m.3.clone()).collect::<Vec<_>>();
        assert_eq!(paths(&kept.lists), ["glass", "metal"], "shown at once");
        assert!(!file.exists(), "nothing is written while another has the lock");
        assert!(kept.poll().is_none());
        drop(held);
        drop(kept);
        assert_eq!(paths(&Favourites::read(&file).unwrap()), ["glass", "metal"]);
    }

    #[test]
    fn a_tag_of_the_same_name_keeps_its_own_bookmark() {
        let mut lists = Collections::new();
        visit("metal").apply(&mut lists);
        let mut other = visit("metal");
        other.mark.1 = 2;
        other.twins = vec![1];
        other.apply(&mut lists);
        assert_eq!(lists["recent"].iter().map(|m| m.1).collect::<Vec<_>>(), [2, 1]);
        other.twins.clear();
        other.apply(&mut lists);
        assert_eq!(lists["recent"].iter().map(|m| m.1).collect::<Vec<_>>(), [2], "one that moved is one bookmark");
    }
}
