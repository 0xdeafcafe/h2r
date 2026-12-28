//! What a screen asks of the tags of every map, by the native build's names
//! (`app/disc.rs`; docs/apps/studio-web/web-editor.md, "Every level's
//! values"). The page has one level open: its tags are looked through here, as
//! they are changed, a few each frame. The page's host reads the others in a
//! worker, one after another, and what each has is added as it comes.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use map::TagId;
use serde_json::json;
use timeline::host_clock::Instant;

use super::disc_values::{self, Results};
use super::{App, NavAction};
use crate::web::start::Ask;
use ::tag_document::query::Query;

/// The most values that are listed, as in `h2studio`.
const LIMIT: usize = 200;
/// A frame's time for the open level's tags.
const FRAME_BUDGET: Duration = Duration::from_millis(4);
/// Tags read between two looks at the clock.
const STEP: usize = 8;

/// Whether a search can be stopped with what it found kept.
pub const STOPS: bool = true;

#[derive(Clone, Debug, PartialEq)]
pub enum DiscAction {
    /// Show a tag of `map`, at `field` when one is named.
    Open { map: String, tag: TagId, field: Option<String> },
    /// Look for the words in the values of every tag.
    Search { query: String, any: bool },
    Values,
    /// End the search, and keep what it found.
    Stop,
}

#[derive(Default)]
pub struct DiscState {
    query: String,
    any: bool,
    pub values: Option<Results>,
    pub value_job: Option<Job>,
    pub error: Option<String>,
}

impl DiscState {
    /// How far the search is, while it runs.
    pub fn reading(&self) -> Option<String> {
        let job = self.value_job.as_ref()?;
        Some(match (&job.at, &job.own) {
            (Some((map, done, of)), _) if job.others => format!("Reading {map}, {} of {of}", done + 1),
            (_, Some(own)) => format!("Reading {}", own.map),
            _ => "Reading every level".to_owned(),
        })
    }
}

/// The open level's own tags, while they are looked through.
struct Own {
    map: String,
    /// The next tag, by its place.
    next: usize,
}

/// A search under way.
pub struct Job {
    query: Query,
    any: bool,
    /// The disc it is of ([`crate::web::start::Start::discs`]).
    disc: u32,
    own: Option<Own>,
    /// Whether the host still reads the other levels, and where it is.
    others: bool,
    at: Option<(String, usize, usize)>,
}

impl App {
    pub(super) fn run_disc(&mut self, action: DiscAction) -> Result<(), String> {
        match action {
            DiscAction::Open { map, tag, field } if self.loaded_map() == Some(map.as_str()) => {
                self.go_to_tag(NavAction::Go { tag, path: field, element: None })
            }
            DiscAction::Open { map, tag, field } => self.open_at_field(&map, tag, field),
            DiscAction::Search { query, any } => {
                self.stop_values();
                self.disc = DiscState { query, any, ..DiscState::default() };
                Ok(())
            }
            DiscAction::Values => self.find_values(),
            DiscAction::Stop => {
                self.stop_values();
                Ok(())
            }
        }
    }

    fn stop_values(&mut self) {
        if self.disc.value_job.take().is_some_and(|job| job.others) {
            self.start.ask(Ask::StopValues);
        }
    }

    fn find_values(&mut self) -> Result<(), String> {
        self.stop_values();
        (self.disc.values, self.disc.error) = (None, None);
        let (text, any) = (self.disc.query.clone(), self.disc.any);
        let query = disc_values::parse(&text, any, LIMIT)?;
        let open = self.loaded_map().filter(|_| self.tags.is_open()).map(str::to_owned);
        let maps: Vec<_> = self
            .start
            .maps()
            .filter(|m| query.includes_map(&m.name))
            .map(|m| json!({ "name": m.name, "file": m.file(), "structures": open.as_ref() == Some(&m.name) }))
            .collect();
        let own = open.filter(|name| query.includes_map(name)).map(|map| Own { map, next: 0 });
        let others = !maps.is_empty();
        if own.is_none() && !others {
            return Err("No level of the open disc is one the words ask for".into());
        }
        if others {
            self.start.ask(Ask::Values(json!({ "query": text, "any": any, "room": LIMIT, "maps": maps }).to_string()));
        }
        self.disc.values = Some(Results::default());
        self.disc.value_job = Some(Job { query, any, disc: self.start.discs, own, others, at: None });
        Ok(())
    }

    /// Look through some more of the open level's tags, and end the search
    /// when nothing more is to come. Once a frame.
    pub(crate) fn poll_disc_values(&mut self) {
        let Some(mut job) = self.disc.value_job.take() else { return };
        // The host ends its part by itself when another disc is opened.
        job.others &= job.disc == self.start.discs;
        let results = self.disc.values.get_or_insert_default();
        if let Some(mut own) = job.own.take() {
            if self.map.as_deref() != Some(&own.map[..]) || !self.tags.is_open() {
                results.problems.push(format!("{}: it was closed before it was read through", own.map));
            } else {
                let (start, stop) = (Instant::now(), AtomicBool::new(false));
                let all = self.tags.tags().len();
                while own.next < all && !results.truncated && start.elapsed() < FRAME_BUDGET {
                    let tags = own.next..(own.next + STEP).min(all);
                    own.next = tags.end;
                    disc_values::scan_tags(results, &own.map, &self.tags, &job.query, job.any, LIMIT, &stop, tags);
                }
                if own.next < all && !results.truncated {
                    job.own = Some(own);
                }
            }
        }
        if results.truncated && job.others {
            job.others = false;
            self.start.ask(Ask::StopValues);
        }
        if job.own.is_some() || job.others {
            self.disc.value_job = Some(job);
        }
    }

    /// The host reads `map`, after `done` of `of`.
    pub(crate) fn values_reading(&mut self, map: String, done: usize, of: usize) {
        if let Some(job) = &mut self.disc.value_job {
            job.at = Some((map, done, of));
        }
    }

    /// What the host found in a level.
    pub(crate) fn values_found(&mut self, found: &str) {
        if !self.disc.value_job.as_ref().is_some_and(|job| job.others) {
            return;
        }
        let found = serde_json::from_str(found).ok().as_ref().and_then(Results::from_json);
        let results = self.disc.values.get_or_insert_default();
        let Some(found) = found else {
            results.problems.push("What the page's worker found does not read".into());
            return;
        };
        add(results, found);
    }

    /// The host has no more levels to read, or says why it reads none.
    pub(crate) fn values_done(&mut self, why: Option<String>) {
        let Some(job) = self.disc.value_job.as_mut().filter(|job| job.others) else { return };
        job.others = false;
        if why.is_some() {
            self.disc.error = why;
        }
    }
}

/// Adds what another level has, up to the most that are listed.
fn add(results: &mut Results, found: Results) {
    let room = LIMIT.saturating_sub(results.hits.len());
    results.truncated |= found.truncated || found.hits.len() > room;
    results.hits.extend(found.hits.into_iter().take(room));
    results.problems.extend(found.problems);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::disc_values::Hit;
    use serde_json::Value;

    fn hits(map: &str, many: usize) -> Results {
        let hit = Hit {
            map: map.into(),
            tag: 1,
            group: "weap".into(),
            name: "Rifle".into(),
            path: "rifle".into(),
            field: "speed".into(),
            value: Value::Null,
            display: "1".into(),
            target: None,
        };
        Results { hits: vec![hit; many], ..Results::default() }
    }

    #[test]
    fn levels_add_up_to_the_most_that_are_listed() {
        let mut all = hits("lockout", LIMIT - 2);
        add(&mut all, hits("zanzibar", 2));
        assert_eq!((all.hits.len(), all.truncated), (LIMIT, false));
        add(&mut all, Results { problems: vec!["turf: cut short".into()], ..Results::default() });
        assert_eq!((all.problems.len(), all.truncated), (1, false));
        add(&mut all, hits("turf", 1));
        assert_eq!((all.hits.len(), all.truncated), (LIMIT, true));
    }
}
