//! The commits of a package that is kept in a Git repository, as entries.
//! Git is asked on a thread of its own, when a package changed and now and
//! then while History is looked at.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use ::workspace::history::{Commit, Repo};

use super::read::Source;
use super::{Detail, Entry, Kind, Sides, Thing, Who, detail, says};
use crate::App;
use crate::app::changes_history::ms_of;
use crate::app::package_journal::dir_of;

/// The most commits of a package that are listed.
const MOST: usize = 500;
/// A commit made elsewhere is seen after so long.
const AGAIN: Duration = Duration::from_secs(20);
/// The most files of a commit that are shown.
const FILES: usize = 60;

type Read = HashMap<String, Vec<Commit>>;

/// What Git said, by package.
#[derive(Debug, Default)]
pub(super) struct Commits {
    rev: u64,
    of: Read,
    /// The packages' revision that was asked for last, and when.
    asked: Option<(u64, Instant)>,
    coming: Option<Receiver<Read>>,
}

// One being read is asked for again by the copy.
impl Clone for Commits {
    fn clone(&self) -> Self {
        Self { rev: self.rev, of: self.of.clone(), asked: None, coming: None }
    }
}

/// The repository package folder `dir` is kept in, and the folder's path in
/// it. One that holds the whole data root is not the package's.
fn repo_of(dir: &Path, data: &Path) -> Option<(Repo, String)> {
    let dir = hostfs::canonicalize(dir).ok()?;
    let data = hostfs::canonicalize(data).unwrap_or_else(|_| data.to_owned());
    // Without this every package of a data root in a checkout asks Git.
    let top = dir.ancestors().find(|a| hostfs::exists(a.join(".git")).unwrap_or(false))?;
    if data.starts_with(top) {
        return None;
    }
    let repo = Repo::open(&dir).ok()?;
    let root = hostfs::canonicalize(repo.root()).ok()?;
    let within = hostfs::slash_path(dir.strip_prefix(&root).ok()?);
    Some((repo, within))
}

/// `2026-12-16T14:02:00+01:00` in Unix milliseconds.
fn time_of(date: &str) -> Option<u64> {
    let local = ms_of(&format!("{}Z", date.get(..19)?))?;
    let zone = &date[19..];
    if zone == "Z" {
        return Some(local);
    }
    let minutes = |a: usize, b: usize| zone.get(a..b)?.parse::<u64>().ok();
    let off = (minutes(1, 3)? * 60 + minutes(4, 6)?) * 60_000;
    if zone.starts_with('-') { local.checked_add(off) } else { local.checked_sub(off) }
}

fn entry(package: &str, name: &str, commit: &Commit) -> Entry {
    Entry {
        key: format!("commit:{package}/{}", commit.id),
        words: commit.subject.trim_end_matches('.').to_owned(),
        named: true,
        who: Who::Commit,
        by: commit.author.clone(),
        at: time_of(&commit.date).unwrap_or(0),
        package: name.to_owned(),
        kind: Kind::Package,
        about: "Saved outside Studio".to_owned(),
        ..Entry::default()
    }
}

impl App {
    /// Counts up as other commits are in.
    pub(super) fn past_commits_rev(&mut self) -> u64 {
        let packages = self.package_sets.rev();
        let commits = &mut self.past.reading.commits;
        match commits.coming.as_ref().map(Receiver::try_recv) {
            Some(Ok(read)) => {
                commits.coming = None;
                if commits.of != read {
                    commits.of = read;
                    commits.rev += 1;
                }
            }
            Some(Err(TryRecvError::Disconnected)) => commits.coming = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let stale = commits.asked.is_none_or(|(rev, at)| rev != packages || at.elapsed() > AGAIN);
        let rev = commits.rev;
        if !stale || commits.coming.is_some() {
            return rev;
        }
        commits.asked = Some((packages, Instant::now()));
        let data = self.data_root();
        let folders: Vec<(String, PathBuf)> = self.past_packages().into_iter().filter_map(|(id, _)| Some((id.clone(), dir_of(&data, &id).ok()??))).collect();
        let (tx, rx) = channel();
        let being_read = crate::app::being_read::BeingRead::begin();
        let read = move || {
            let _being_read = being_read;
            let one = |(id, dir): (String, PathBuf)| {
                let (repo, within) = repo_of(&dir, &data)?;
                Some((id, repo.under(&within, MOST).ok()?))
            };
            let _ = tx.send(folders.into_iter().filter_map(one).collect());
            crate::app::new_map::wake();
        };
        if std::thread::Builder::new().name("studio-commits".into()).spawn(read).is_ok() {
            self.past.reading.commits.coming = Some(rx);
        }
        rev
    }

    pub(super) fn past_commit_entries(&self) -> Vec<(Entry, Source)> {
        let of = |(package, commits): (&String, &Vec<Commit>)| {
            let name = self.package_name(package);
            commits.iter().map(|c| (entry(package, &name, c), Source::Commit { package: package.clone(), id: c.id.clone() })).collect::<Vec<_>>()
        };
        self.past.reading.commits.of.iter().flat_map(of).collect()
    }
}

/// A commit of a package, to be read of its repository.
pub(super) struct Whole {
    /// The package's folder, and the data root.
    dir: Option<PathBuf>,
    data: PathBuf,
    id: String,
}

impl Whole {
    pub(super) fn of(app: &App, package: &str, id: &str) -> Whole {
        let data = app.data_root();
        Whole { dir: dir_of(&data, package).ok().flatten(), data, id: id.to_owned() }
    }

    /// The files the commit changed of the package, before and after.
    pub(super) fn detail(&self) -> Detail {
        let id = self.id.as_str();
        let Some((repo, within)) = self.dir.as_ref().and_then(|dir| repo_of(dir, &self.data)) else { return Detail::default() };
        let files = repo.changed(id, &within).unwrap_or_default();
        let mut things: Vec<Thing> = files
            .iter()
            // What Studio keeps for itself, and what it makes from the rest.
            .filter(|f| !f.contains("journal.") && !f.ends_with(".lock"))
            .take(FILES)
            .map(|file| {
                let bytes = [true, false].map(|before| repo.bytes(id, file, before));
                let note = match &bytes {
                    [None, Some(_)] => "New",
                    [Some(_), None] => "Removed",
                    _ => "Changed",
                };
                let name = file.strip_prefix(within.as_str()).unwrap_or(file).trim_start_matches('/');
                let of = says::of_file(name);
                Thing { id: of.id, name: of.name, kind: of.kind, note: note.into(), sides: detail::sides_in(name, bytes), ..Thing::default() }
            })
            .collect();
        things.sort_by_key(|t| t.sides == Sides::None);
        Detail { things, ..Detail::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_of_a_commit_is_read_wherever_it_was_made() {
        let utc = ms_of("2026-12-16T13:02:00Z");
        assert_eq!(time_of("2026-12-16T14:02:00+01:00"), utc);
        assert_eq!(time_of("2026-12-16T07:32:00-05:30"), utc);
        assert_eq!(time_of("2026-12-16T13:02:00Z"), utc);
        assert_eq!(time_of("yesterday"), None);
    }

    #[test]
    fn a_repository_round_the_data_folder_is_not_a_packages_own() {
        let temp = crate::app::graph::tests::Temp::new("past-repo");
        let data = temp.path("data");
        let dir = data.join("packages").join("br");
        std::fs::create_dir_all(&dir).unwrap();
        ::workspace::history::init(&temp.path("")).unwrap();
        assert!(repo_of(&dir, &data).is_none());
        let own = temp.path("elsewhere");
        std::fs::create_dir_all(own.join("br")).unwrap();
        assert!(repo_of(&own.join("br"), &data).is_none(), "it is still the one round the data folder");
    }
}
