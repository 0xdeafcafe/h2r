//! The Disc browser's user-local favourites and most recently visited tags.
//! Collections belong to the mounted source. A package opened over its base
//! map has its own collection. Switching maps preserves recent visit order.
use super::{App, disc_search::DiscIndex, tag_doc::TagDoc};
use map::TagId;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;

const RECENT_LIMIT: usize = 32;

// Map, datum and group/path. The path verifies the datum when a file is
// replaced, and lets a named bookmark survive tag table reordering.
type Bookmark = (String, u32, String, String);
type Collections = BTreeMap<String, Vec<Bookmark>>;

pub(crate) struct Favourites {
    file: Option<PathBuf>,
    lists: Collections,
}

impl Default for Favourites {
    fn default() -> Self {
        if cfg!(test) {
            Self {
                file: None,
                lists: Collections::new(),
            }
        } else {
            Self::at(content::store::default_data_root())
        }
    }
}

impl Favourites {
    pub(super) fn at(root: PathBuf) -> Self {
        let file = root.join("studio").join("tag-bookmarks.json");
        Self {
            lists: Self::read(&file).unwrap_or_default(),
            file: Some(file),
        }
    }

    fn read(file: &std::path::Path) -> io::Result<Collections> {
        match fs::read(file) {
            Ok(data) => serde_json::from_slice(&data).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Collections::new()),
            Err(e) => Err(e),
        }
    }

    fn list(&self, shelf: &str) -> &[Bookmark] {
        self.lists.get(shelf).map(Vec::as_slice).unwrap_or_default()
    }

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
        let update = |lists: &mut Collections| {
            let list = lists.entry(shelf).or_default();
            list.retain(|(map, id, group, path)| {
                map != &mark.0
                    || group != &mark.2
                    || path != &mark.3
                    || (*id != mark.1
                        && doc.tag(TagId(*id)).is_some_and(|other| {
                            other.name == *path && super::kinds::group_id(other.group) == *group
                        }))
            });
            if on {
                list.insert(0, mark);
            }
            if recent {
                list.truncate(RECENT_LIMIT);
            }
        };
        if let Some(file) = &self.file {
            fs::create_dir_all(file.parent().expect("the ick data directory"))?;
            let guard = File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(file.with_extension("lock"))?;
            guard.lock()?;
            let mut lists = Self::read(file)?;
            update(&mut lists);
            content::store::write_atomic(file, &serde_json::to_vec(&lists)?)?;
            self.lists = lists;
        } else {
            update(&mut self.lists);
        }
        Ok(())
    }
}

#[cfg_attr(test, heard_macro::heard)]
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
