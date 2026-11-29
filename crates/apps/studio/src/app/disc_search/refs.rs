//! Map-local reference graphs. The browser primes one map on a worker;
//! both the window and socket read the same completed graph.
use super::{App, DiscIndex, DocInput, TagDoc, open_map_name, tag_api, with_doc};
use scenario_edit::Scenario;
use std::collections::{BTreeSet, HashMap};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

#[derive(Clone, Debug)]
pub struct Reference {
    pub row: usize,
    /// Field path in the tag which owns the reference.
    pub field: String,
    focusable: bool,
}

impl Reference {
    /// The inspector can focus a typed field. Scanned offsets and
    /// scenario-session fields missing from the registry open their owner.
    pub fn focus(&self) -> Option<&str> {
        self.focusable.then_some(self.field.as_str())
    }
}

#[derive(Default)]
pub struct Relations {
    pub uses: Vec<Reference>,
    pub used_by: Vec<Reference>,
    pub incomplete: bool,
}

#[derive(Default)]
pub(super) struct Graph {
    pub(super) outgoing: HashMap<usize, Vec<Reference>>,
    pub(super) incoming: HashMap<usize, Vec<Reference>>,
    pub(super) incomplete: bool,
}

impl Graph {
    fn read(
        doc: &TagDoc,
        scenario: Option<&Scenario>,
        lookup: &HashMap<u32, usize>,
        stop: &AtomicBool,
    ) -> Result<Arc<Graph>, String> {
        let mut graph = Graph::default();
        for tag in doc.tags() {
            if stop.load(Ordering::Relaxed) {
                return Err("Reference scan cancelled".into());
            }
            let Some(&owner) = lookup.get(&tag.id.0) else {
                continue;
            };
            let refs = doc.tag_refs(tag.id, scenario);
            graph.incomplete |= refs.incomplete;
            for link in refs.links {
                let Some(&target) = lookup.get(&link.tag.0) else {
                    continue;
                };
                let focusable = link.found == "field"
                    && (scenario.is_none_or(|s| tag.id != s.tag)
                        || tag_api::field_focus(doc, tag.id, &link.via).is_ok());
                graph.outgoing.entry(owner).or_default().push(Reference {
                    row: target,
                    field: link.via.clone(),
                    focusable,
                });
                graph.incoming.entry(target).or_default().push(Reference {
                    row: owner,
                    field: link.via,
                    focusable,
                });
            }
        }
        Ok(Arc::new(graph))
    }
}

type Scan = Result<Arc<Graph>, String>;

pub(super) struct GraphJob {
    pub(super) map: String,
    stop: Arc<AtomicBool>,
    result: mpsc::Receiver<Scan>,
}

impl Drop for GraphJob {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl DiscIndex {
    fn start_graph(&self, app: &App, map: &str) -> Result<GraphJob, String> {
        let input = DocInput::capture(app, map);
        let registry = app.tags.registry();
        let scenario = app
            .session
            .scenario()
            .filter(|_| open_map_name(app).is_some_and(|n| n.eq_ignore_ascii_case(map)))
            .cloned();
        let lookup = self
            .by_map
            .get(&map.to_ascii_lowercase())
            .ok_or("Unknown Disc map")?
            .clone();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("disc-reference-scan".into())
            .spawn(move || {
                let scan = input
                    .open(registry)
                    .and_then(|doc| Graph::read(&doc, scenario.as_ref(), &lookup, &cancel));
                let _ = tx.send(scan);
            })
            .map_err(|e| format!("Could not start reference scan: {e}"))?;
        Ok(GraphJob {
            map: map.into(),
            stop,
            result,
        })
    }

    /// Transfer a finished graph to the cache. A socket call requesting the
    /// map that's already being scanned can wait for that exact job.
    fn collect_graph(&self, wait: Option<&str>) {
        let mut pending = self.worker.borrow_mut();
        let Some(job) = pending.as_ref() else { return };
        let disconnected = || Err("Reference scan stopped.".to_owned());
        let scan = if wait == Some(job.map.as_str()) {
            job.result.recv().unwrap_or_else(|_| disconnected())
        } else {
            match job.result.try_recv() {
                Ok(scan) => scan,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => disconnected(),
            }
        };
        self.graphs.borrow_mut().insert(job.map.clone(), scan);
        pending.take();
    }

    /// Schedule at most one cold map per worker. The browser draws progress
    /// until every map containing a result is ready. Other panes share the
    /// worker and completed maps.
    pub fn prepare_graphs(
        &self,
        app: &App,
        hits: &[usize],
    ) -> Result<Option<(usize, usize)>, String> {
        self.collect_graph(None);
        let mut maps = BTreeSet::new();
        let mut prev = None;
        for &i in hits {
            let map = self.rows.get(i).ok_or("Unknown Disc tag")?.map.as_str();
            if prev != Some(map) {
                maps.insert(map);
                prev = Some(map);
            }
        }
        let cached = self.graphs.borrow();
        let mut next = None;
        let mut done = 0;
        for &map in &maps {
            match cached.get(map) {
                Some(Ok(_)) => done += 1,
                Some(Err(e)) => return Err(format!("{map}: {e}")),
                None => {
                    next.get_or_insert(map);
                }
            }
        }
        let Some(next) = next else { return Ok(None) };
        drop(cached);
        if self.worker.borrow().is_none() {
            *self.worker.borrow_mut() = Some(self.start_graph(app, next)?);
        }
        Ok(Some((done, maps.len())))
    }

    pub(super) fn graph(&self, app: &App, map: &str) -> Scan {
        if let Some(graph) = self.graphs.borrow().get(map) {
            return graph.clone();
        }
        self.collect_graph(Some(map));
        if let Some(graph) = self.graphs.borrow().get(map) {
            return graph.clone();
        }
        let lookup = self
            .by_map
            .get(&map.to_ascii_lowercase())
            .ok_or("Unknown Disc map")?;
        let scenario = app
            .session
            .scenario()
            .filter(|_| open_map_name(app).is_some_and(|n| n.eq_ignore_ascii_case(map)));
        let result = with_doc(app, map, |doc| {
            Graph::read(doc, scenario, lookup, &AtomicBool::new(false))
        })
        .and_then(|r| r);
        self.graphs.borrow_mut().insert(map.into(), result.clone());
        result
    }
}
