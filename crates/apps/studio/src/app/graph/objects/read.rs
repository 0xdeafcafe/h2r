//! Keep the live level's outgoing edges over edits. Only a tag whose draft
//! mark moved (including an undo back to zero) needs another layout walk.
use super::{Arc, Book, Gather, HashMap, Index, Kind, Level, Slots, TagKey};
use crate::app::{
    App, tag_api,
    tag_doc::{TagDoc, TagEntry},
};
use map::TagId;
use scenario_edit::Scenario;

#[derive(Default)]
struct Links {
    mark: (u64, u64),
    targets: Vec<TagId>,
    slots: Slots,
    name: Option<String>,
    incomplete: bool,
}

impl Links {
    fn read(doc: &TagDoc, scenario: Option<&Scenario>, tag: &TagEntry) -> Self {
        let refs = doc.tag_refs(tag.id, scenario);
        let mut out = Self { incomplete: refs.incomplete, ..Default::default() };
        if Kind::of(tag.group).is_some() {
            out.name = tag_api::authored_name(doc, tag.id);
        }
        let block = match &tag.group.0 {
            b"weap" => Some("0x2a8["),
            b"matg" => Some("0x138["),
            _ => None,
        };
        for link in refs.links {
            if let Some(prefix) = block
                && let Some((slot, field)) = link.path.strip_prefix(prefix).and_then(|s| s.split_once("].0x"))
                && let (Ok(slot), Ok(field)) = (slot.parse(), u32::from_str_radix(field, 16))
            {
                out.slots.push((slot, field, out.targets.len() as u32));
            }
            out.targets.push(link.tag);
        }
        out
    }
}

#[derive(Default)]
struct Live {
    links: HashMap<TagId, Links>,
    #[cfg(test)]
    reads: Vec<(std::thread::ThreadId, TagId)>,
}

impl Live {
    fn patch(&mut self, doc: &TagDoc, scenario: Option<&Scenario>, placement: u64, tag: &TagEntry) {
        let mark = (doc.draft_mark(tag.id), if scenario.is_some_and(|s| s.tag == tag.id) { placement } else { 0 });
        if self.links.get(&tag.id).is_some_and(|old| old.mark == mark) {
            return;
        }
        #[cfg(test)]
        self.reads.push((std::thread::current().id(), tag.id));
        let mut links = Links::read(doc, scenario, tag);
        links.mark = mark;
        self.links.insert(tag.id, links);
    }

    /// The open document's worker sends even unnamed rows in map order.
    /// Edits and changed placements invalidate only the owners they affect.
    #[cfg(not(feature = "native"))]
    fn seed(&mut self, doc: &TagDoc, list: &h2_web::tag_lists::MapTags) {
        for (tag, row) in doc.tags().iter().zip(&list.tags) {
            if tag.group != row.key.group {
                continue;
            }
            let Some(targets) = row.uses.iter().map(|&i| doc.tags().get(i as usize).map(|t| t.id)).collect::<Option<Vec<_>>>() else {
                continue;
            };
            self.links.insert(tag.id, Links { targets, slots: row.slots.clone(), ..Default::default() });
        }
    }

    fn add(&self, all: &mut Gather, doc: &TagDoc, map_name: Option<&str>) {
        let mut level = Level::default();
        let sorted = all.keys.len();
        let mut ids = HashMap::new();
        for tag in doc.tags() {
            let key = TagKey::new(tag.group, &tag.name);
            let id = all.keys[..sorted].binary_search(&key).unwrap_or_else(|_| {
                all.keys.push(key);
                all.keys.len() - 1
            });
            ids.insert(tag.id, id);
        }
        for tag in doc.tags() {
            let id = ids[&tag.id];
            let links = &self.links[&tag.id];
            let name = if tag.group.0 == *b"scnr" { map_name } else { links.name.as_deref() };
            if let Some(name) = name {
                all.names.insert(id, name.to_owned());
            }
            all.incomplete |= links.incomplete;
            // Keep positions even for unresolved references.
            level.edges.insert(id, links.targets.iter().map(|t| ids.get(t).copied().unwrap_or(usize::MAX)).collect());
            if !links.slots.is_empty() {
                level.slots.insert(id, links.slots.clone());
            }
        }
        all.include(level);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Stamp {
    level: Option<u64>,
    revision: u64,
    placement: u64,
    map: Option<String>,
    title: Option<String>,
}

#[derive(Default)]
struct State {
    stamp: Option<Stamp>,
    live: Live,
    here: Arc<Book>,
    index: Option<Arc<Index>>,
    // The other maps' memberships are unchanged when a live tag is edited.
    rest: Option<Gather>,
    all: Option<Arc<Book>>,
}

impl State {
    fn current(&self, stamp: &Stamp, index: Option<&Arc<Index>>) -> bool {
        self.stamp.as_ref() == Some(stamp)
            && index.is_none_or(|ix| self.all.is_some() && self.index.as_ref().is_some_and(|old| Arc::ptr_eq(old, ix)))
    }

    fn start(&mut self, stamp: &Stamp, index: Option<Arc<Index>>) {
        if self.stamp.as_ref().is_none_or(|s| (s.level, &s.map) != (stamp.level, &stamp.map)) {
            *self = Self::default();
        }
        if let Some(ix) = index
            && self.index.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &ix))
        {
            self.index = Some(ix);
            self.rest = None;
            self.all = None;
        }
    }

    fn finish(&mut self, stamp: Stamp, doc: &TagDoc, every: bool) {
        if self.stamp.as_ref() != Some(&stamp) {
            let mut here = Gather::default();
            self.live.add(&mut here, doc, stamp.title.as_deref());
            self.here = Arc::new(here.finish());
            self.all = None;
        }
        if every && let Some(ix) = &self.index {
            let mut all = self.rest.get_or_insert_with(|| ix.gather(stamp.map.as_deref())).clone();
            if stamp.map.as_ref().is_some_and(|m| ix.maps.keys().any(|key| key.eq_ignore_ascii_case(m))) {
                self.live.add(&mut all, doc, stamp.title.as_deref());
            }
            self.all = Some(Arc::new(all.finish()));
        }
        self.stamp = Some(stamp);
    }
}

#[cfg(not(feature = "native"))]
struct Progress {
    stamp: Stamp,
    at: usize,
    maps: Vec<String>,
    rest: Option<Gather>,
}

#[derive(Default)]
pub(crate) struct Cache {
    state: State,
    pub generation: u64,
    #[cfg(feature = "native")]
    job: Option<std::sync::mpsc::Receiver<State>>,
    #[cfg(not(feature = "native"))]
    progress: Option<Progress>,
}

impl Cache {
    #[cfg(feature = "native")]
    fn collect(&mut self, wait: bool) -> Result<(), String> {
        use std::sync::mpsc::TryRecvError;
        let Some(job) = &self.job else { return Ok(()) };
        let result = if wait { job.recv().map_err(|_| TryRecvError::Disconnected) } else { job.try_recv() };
        match result {
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                return Err("The tag reader stopped".into());
            }
            Ok(state) => self.state = state,
        }
        self.job = None;
        self.generation += 1;
        Ok(())
    }

    #[cfg(feature = "native")]
    fn prepare(
        &mut self,
        stamp: Stamp,
        doc: &TagDoc,
        scenario: Option<&Scenario>,
        index: Option<Arc<Index>>,
        wait: bool,
        titles: HashMap<usize, String>,
    ) -> Result<bool, String> {
        self.collect(wait)?;
        if self.job.is_some() {
            return Ok(false);
        }
        if self.state.current(&stamp, index.as_ref()) {
            return Ok(true);
        }
        let doc = doc.search_snapshot();
        let scenario = scenario.cloned();
        let mut state = std::mem::take(&mut self.state);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("library-objects".into())
            .spawn(move || {
                let every = index.is_some();
                state.start(&stamp, index);
                if every
                    && state.rest.is_none()
                    && let Some(ix) = &state.index
                {
                    let mut rest = ix.gather(stamp.map.as_deref());
                    rest.names = titles;
                    state.rest = Some(rest);
                }
                for tag in doc.tags() {
                    state.live.patch(&doc, scenario.as_ref(), stamp.placement, tag);
                }
                state.finish(stamp, &doc, every);
                let _ = tx.send(state);
            })
            .map_err(|e| e.to_string())?;
        self.job = Some(rx);
        self.collect(wait)?;
        Ok(self.job.is_none())
    }

    // The browser receives both the open map and disc lists from workers.
    // Patch local drafts in slices and publish only a complete level.
    #[cfg(not(feature = "native"))]
    fn prepare(
        &mut self,
        stamp: Stamp,
        doc: &TagDoc,
        scenario: Option<&Scenario>,
        index: Option<Arc<Index>>,
        seed: Option<&h2_web::tag_lists::MapTags>,
    ) -> Result<bool, String> {
        use timeline::host_clock::Instant;
        if self.state.current(&stamp, index.as_ref()) {
            return Ok(true);
        }
        let every = index.is_some();
        if self.progress.as_ref().is_none_or(|p| p.stamp != stamp)
            || index.as_ref().is_some_and(|ix| self.state.index.as_ref().is_none_or(|old| !Arc::ptr_eq(old, ix)))
        {
            self.state.start(&stamp, index);
            if self.state.live.links.is_empty()
                && let Some(list) = seed
            {
                self.state.live.seed(doc, list);
            }
            self.progress = Some(Progress { stamp: stamp.clone(), at: 0, maps: Vec::new(), rest: None });
        }
        let progress = self.progress.as_mut().unwrap();
        let at = &mut progress.at;
        let start = Instant::now();
        while let Some(t) = doc.tags().get(*at) {
            self.state.live.patch(doc, scenario, stamp.placement, t);
            *at += 1;
            if *at % 8 == 0 && start.elapsed().as_millis() >= 4 {
                return Ok(false);
            }
        }
        if every
            && self.state.rest.is_none()
            && let Some(ix) = &self.state.index
        {
            if progress.rest.is_none() {
                progress.rest = Some(ix.begin());
                progress.maps =
                    ix.maps.keys().filter(|m| !stamp.map.as_ref().is_some_and(|here| here.eq_ignore_ascii_case(m))).cloned().collect();
            }
            while let Some(map) = progress.maps.pop() {
                ix.include_map(progress.rest.as_mut().unwrap(), &ix.maps[&map]);
                if start.elapsed().as_millis() >= 4 {
                    return Ok(false);
                }
            }
            self.state.rest = progress.rest.take();
        }
        self.state.finish(stamp, doc, every);
        self.progress = None;
        self.generation += 1;
        Ok(true)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The window never waits. A socket read can join the same worker.
    pub(crate) fn library_objects(&mut self, index: Option<Arc<Index>>, wait: bool) -> Result<Option<Arc<Book>>, String> {
        let map = self.loaded_map().map(str::to_owned);
        let title = map.as_ref().map(|m| self.name_of_map(m)).filter(|n| Some(n) != map.as_ref());
        let stamp = Stamp { level: self.tags.for_rev, revision: self.tags.rev(), placement: self.session.placement_rev(), map, title };
        let every = index.is_some();
        #[cfg(feature = "native")]
        let ready = {
            let mut titles = HashMap::new();
            if let Some(ix) = &index
                && (wait || self.objects.job.is_none())
                && !self.objects.state.current(&stamp, Some(ix))
            {
                for (name, entry) in &ix.maps {
                    let Some(id) = entry.scenario.as_ref().and_then(|k| ix.key_id(k)) else { continue };
                    let title = self.name_of_map(name);
                    if title != *name {
                        titles.insert(id as usize, title);
                    }
                }
            }
            self.objects.prepare(stamp, &self.tags, self.session.scenario(), index, wait, titles)?
        };
        #[cfg(not(feature = "native"))]
        let ready = {
            let _ = wait;
            self.objects.prepare(stamp, &self.tags, self.session.scenario(), index, self.start.links.as_ref())?
        };
        if !ready {
            return Ok(None);
        }
        Ok(if every { self.objects.state.all.clone() } else { Some(self.objects.state.here.clone()) })
    }
}

#[cfg(all(test, feature = "native"))]
#[test]
fn only_the_worker_reads_links_and_only_the_changed_owner_is_read_again() {
    use crate::app::{Action, tag_tests};
    use serde_json::Value;

    let temp = crate::play::testing::Temp::new("object-worker");
    let (mut app, ..) = tag_tests::app(&temp.0);
    app.wait_loads();
    app.sync_tags();
    let id = tag_tests::weap_id();
    let count = app.tags.tags().len();
    let ui = std::thread::current().id();
    let parts = |app: &mut App| {
        let book = app.library_objects(None, true).unwrap().unwrap();
        let weapon = book.objects.iter().find(|t| t.kind == Kind::Weapons).unwrap();
        weapon.parts.values().map(Vec::len).sum::<usize>()
    };
    let _ = app.library_objects(None, false).unwrap();
    let before = parts(&mut app);
    assert!(before > 0);
    assert_eq!(parts(&mut app), before);
    assert_eq!(app.objects.state.live.reads.len(), count);
    let change = tag_api::set_field(&app.tags, id, "parts[0].item", &Value::Null).unwrap();
    app.dispatch(Action::Tag(change));
    assert!(parts(&mut app) < before);
    assert_eq!(app.objects.state.live.reads.len(), count + 1);
    app.tags.undo().unwrap();
    assert_eq!(parts(&mut app), before);
    let reads = &app.objects.state.live.reads;
    assert_eq!(reads.len(), count + 2);
    assert!(reads[count..].iter().all(|&(_, tag)| tag == id));
    assert!(reads.iter().all(|&(thread, _)| thread != ui));
}
