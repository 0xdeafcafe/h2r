//! Shared state for the Disc tree and its socket methods.
use map::TagId;

use super::disc_search::Grouping;
use super::disc_values;
use super::side_reads::Then;
use super::{App, NavAction, TagAction, tag_api, tag_doc::TagDoc};

/// Whether a search can be stopped with what it found kept: here what it
/// finds comes when it is through.
pub const STOPS: bool = false;

#[derive(Default)]
pub struct DiscState {
    pub query: String,
    pub any: bool,
    pub grouping: Grouping,
    pub values: Option<disc_values::Results>,
    pub value_job: Option<disc_values::Job>,
    pub error: Option<String>,
    pub browse_field: Option<(String, TagId, String)>,
}

impl DiscState {
    /// How far the search of every level's values is, while it runs.
    pub fn reading(&self) -> Option<String> {
        self.value_job.is_some().then(|| "Reading every level".to_owned())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DiscAction {
    Search {
        query: String,
        any: bool,
    },
    Group(Grouping),
    Values,
    /// End the search of the values.
    Stop,
    Names,
    Favourite {
        tag: TagId,
        on: bool,
    },
    Open {
        map: String,
        tag: TagId,
        field: Option<String>,
    },
}

/// The open map can also come from a package or an in-memory project build.
pub(super) fn open_map_name(app: &App) -> Option<&str> {
    app.loaded_map().or_else(|| app.session.map_name())
}

impl App {
    pub(crate) fn disc_action(&mut self, action: DiscAction) -> Result<(), String> {
        match action {
            DiscAction::Search { query, any } => {
                self.disc.query = query;
                self.disc.any = any;
                self.disc.value_job = None;
                self.disc.values = None;
            }
            DiscAction::Group(grouping) => self.disc.grouping = grouping,
            DiscAction::Names => {
                self.disc.values = None;
                self.disc.value_job = None;
            }
            DiscAction::Values => {
                self.disc.values = None;
                self.disc.value_job = None;
                self.disc.error = None;
                self.disc.value_job = Some(disc_values::Job::start(
                    self,
                    &self.disc.query,
                    self.disc.any,
                    200,
                )?);
            }
            DiscAction::Stop => self.disc.value_job = None,
            DiscAction::Favourite { tag, on } => self.set_tag_favourite(tag, on)?,
            DiscAction::Open { map, tag, field } => self.open_disc_tag(&map, tag, field)?,
        }
        Ok(())
    }

    pub(crate) fn poll_disc_values(&mut self) {
        let Some(done) = self
            .disc
            .value_job
            .as_ref()
            .and_then(disc_values::Job::poll)
        else {
            return;
        };
        self.disc.value_job = None;
        match done {
            Ok(results) => self.disc.values = Some(results),
            Err(why) => self.disc.error = Some(why),
        }
    }

    fn open_disc_tag(
        &mut self,
        map: &str,
        tag: TagId,
        field: Option<String>,
    ) -> Result<(), String> {
        self.sync_tags();
        let local = self.session.is_open()
            && open_map_name(self).is_some_and(|m| m.eq_ignore_ascii_case(map));
        let current = self.browsing().is_some_and(|m| m.eq_ignore_ascii_case(map));
        if !local && !current {
            let again = DiscAction::Open { map: map.to_owned(), tag, field: field.clone() };
            if self.browse_waits(map, Some(Then::Run(super::Action::Disc(again)))) {
                return Ok(());
            }
        }
        // Validate the destination before replacing the inspected map. The same
        // datum in two levels commonly names two different tags.
        let next = if local || current {
            None
        } else {
            Some(self.open_browse(map)?)
        };
        let doc: &TagDoc = if local {
            &self.tags
        } else {
            next.as_ref()
                .map(|b| &b.doc)
                .unwrap_or_else(|| self.shown_tags())
        };
        let checked = doc
            .tag(tag)
            .ok_or_else(|| format!("Tag is missing from {map}"))
            .and_then(|_| field.as_ref().map_or(Ok(()), |path| tag_api::field_focus(doc, tag, path).map(|_| ())));
        if let Err(e) = checked {
            // A browse kept aside with its edits stays kept.
            if let Some(b) = next {
                self.keep_browse(b);
            }
            return Err(e);
        }
        if field.is_some() {
            self.tag_fields.tab.clear();
            self.tag_fields.search.clear();
            self.tag_fields.changed = false;
        }
        if local {
            self.set_browse(None);
            self.navigate(NavAction::SelectTag(tag))?;
            if field.is_some() {
                self.navigate(NavAction::Go {
                    tag,
                    path: field,
                    element: None,
                })?;
            }
            self.disc.browse_field = None;
        } else {
            if let Some(browse) = next {
                self.set_browse(Some(browse));
            }
            self.run_tag(TagAction::Select(tag));
            self.disc.browse_field = field.map(|path| (map.to_owned(), tag, path));
        }
        self.show_disc_inspector(local.then_some(tag));
        Ok(())
    }
}
