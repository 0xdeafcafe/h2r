//! The open playlists against the ones Live serves
//! (docs/apps/studio/design/playlists.md, "Live"): read them, say what
//! would change, serve these instead, and put the last ones back.
//!
//! Nothing is served before what Live has was read here, and nothing when
//! Live has other playlists by then: [`PlaylistLive`] holds what was read.
//! The playlists a publish replaced are kept on disk, so they can be put
//! back after Studio was closed too.

use std::path::PathBuf;

use hopper_edit::choices::variant_label;
use hopper_edit::map_variants::{self, level_name};
use hopper_edit::model::{self, EditHopper, EditRecord};
use hopper_edit::players;
use live_proto::hopper::map_variants::{Table, read_beside, write_beside};
use live_proto::hopper::{HopperFile, VARIANT_AT};
use live_proto::maps::MapId;
use serde_json::{Value, json};

use super::commands::playlist_title;
use super::live_account::Served;
use super::{App, Doc, ToolKind};

/// What the Live part of the page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaylistLiveAction {
    /// Open the playlists Live serves.
    Open,
    /// Read what Live serves, to see what the open ones would change.
    Compare,
    /// Serve the open ones.
    Publish,
    /// Serve the ones the last publish replaced.
    PutBack,
}

/// What is different about one playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// 0 to 15.
    pub playlist: usize,
    pub title: String,
    /// Each a sentence with no stop.
    pub words: Vec<String>,
}

/// The playlists Live served when they were read.
struct Seen {
    served: Served,
    base: HopperFile,
    hoppers: Vec<EditHopper>,
}

/// What the page knows of Live.
#[derive(Default)]
pub struct PlaylistLive {
    seen: Option<Seen>,
    /// [`App::playlist_changes`]'s answer for these playlists.
    said: Option<(Vec<EditHopper>, Vec<Change>)>,
    /// What the last of these did, or why it was refused.
    pub last: Option<Result<String, String>>,
}

impl PlaylistLive {
    /// Whether what Live serves was read.
    pub fn read(&self) -> bool {
        self.seen.is_some()
    }

    /// Which playlists were read: the file's SHA-256.
    pub fn hash(&self) -> Option<String> {
        self.seen.as_ref().map(|s| s.served.hash())
    }
}

/// Playlists and the file their entries come from.
#[derive(Clone, Copy)]
struct Side<'a> {
    base: &'a HopperFile,
    hoppers: &'a [EditHopper],
}

/// What makes two entries the same but for their weight: the level, the
/// game type's bytes and the map variant.
type Plays = (u32, Vec<u8>, Option<MapId>);

fn plays(base: &HopperFile, r: &EditRecord) -> Plays {
    let game = model::slot_bytes(base, r).map(|slot| slot[VARIANT_AT..].to_vec()).unwrap_or_default();
    (r.id, game, r.map_variant)
}

/// "Team Slayer on Lockout".
fn entry_words(base: &HopperFile, r: &EditRecord) -> String {
    let game = model::entry_variant(base, r).map_or_else(|| "A game type that can't be read".to_owned(), |v| game_name(&v));
    let forged = if r.map_variant.is_some() { ", as a Forge map" } else { "" };
    format!("{game} on {}{forged}", level_name(r.id))
}

/// What a game type is called: its name, else its kind.
pub fn game_name(v: &variants::GameVariant) -> String {
    let label = variant_label(v);
    match label.split_once(" - ") {
        Some(("(unnamed)", kind)) => kind.to_owned(),
        Some((name, _)) => name.to_owned(),
        None => label,
    }
}

/// What `to` has that `from` has not, playlist by playlist.
fn describe(from: Side, to: Side) -> Vec<Change> {
    let mut out = Vec::new();
    for (was, now) in from.hoppers.iter().zip(to.hoppers) {
        let title = playlist_title(if model::is_unused(now) { was } else { now });
        let words = match (model::is_unused(was), model::is_unused(now)) {
            (true, true) => continue,
            (false, true) => vec!["Taken off".to_owned()],
            (true, false) => {
                let n = now.records.len();
                let size = players::of(now).map(|p| p.words()).unwrap_or_default();
                vec![format!("New: {}, {size}, {n} {}", players::sort(now).to_lowercase(), if n == 1 { "entry" } else { "entries" })]
            }
            (false, false) => changed((from.base, was), (to.base, now)),
        };
        if !words.is_empty() {
            out.push(Change { playlist: now.index, title, words });
        }
    }
    out
}

fn changed((from, was): (&HopperFile, &EditHopper), (to, now): (&HopperFile, &EditHopper)) -> Vec<String> {
    let mut out = Vec::new();
    if was.title != now.title {
        out.push(format!("Called {}, was {}", now.title, was.title));
    }
    if was.description != now.description {
        out.push("Another description".to_owned());
    }
    let (kind, kind_was) = (players::sort(now), players::sort(was));
    if kind != kind_was {
        out.push(format!("{kind}, was {}", kind_was.to_lowercase()));
    }
    let size = |h| players::of(h).map(|p| p.words()).unwrap_or_default();
    if size(was) != size(now) {
        out.push(format!("{}, was {}", size(now), size(was)));
    }
    let fields = |h: &EditHopper| (h.name.clone(), h.limits, h.dwords.clone());
    if out.is_empty() && fields(was) != fields(now) {
        out.push("Other waits, ranks or party sizes".to_owned());
    }

    let mut left: Vec<Option<(Plays, &EditRecord)>> = was.records.iter().map(|r| Some((plays(from, r), r))).collect();
    let (mut added, mut order) = (0, Vec::new());
    for r in &now.records {
        let key = plays(to, r);
        // The same weight first, so that of two equal entries the one that
        // changed is the one said.
        let same = |weight: bool| {
            left.iter().position(|l| l.as_ref().is_some_and(|(k, o)| *k == key && (!weight || o.weight() == r.weight())))
        };
        match same(true).or_else(|| same(false)) {
            Some(at) => {
                let (_, old) = left[at].take().expect("found");
                order.push(at);
                if old.weight() != r.weight() {
                    out.push(format!("{}: weight {}, was {}", entry_words(to, r), r.weight(), old.weight()));
                }
            }
            None => {
                added += 1;
                out.push(format!("Adds {}", entry_words(to, r)));
            }
        }
    }
    let gone: Vec<&EditRecord> = left.iter().flatten().map(|(_, r)| *r).collect();
    out.extend(gone.iter().map(|r| format!("Takes out {}", entry_words(from, r))));
    if added == 0 && gone.is_empty() && !order.is_sorted() {
        out.push("Its entries in another order, which plays the same".to_owned());
    }
    out
}

impl App {
    /// [`super::Action::PlaylistLive`].
    pub(super) fn run_playlist_live(&mut self, action: PlaylistLiveAction) {
        let done = match self.playlists_refusal() {
            Some(why) => Err(why.to_owned()),
            None => match action {
                PlaylistLiveAction::Open => self.playlist_live_open(),
                PlaylistLiveAction::Compare => self.playlist_live_compare(),
                PlaylistLiveAction::Publish => self.playlist_live_publish(),
                PlaylistLiveAction::PutBack => self.playlist_live_put_back(),
            },
        };
        match &done {
            Ok(words) => self.info(words.clone()),
            Err(why) => self.error(why.clone()),
        }
        self.playlist_live.last = Some(done);
    }

    /// Keeps `served` as what Live has.
    fn playlists_seen(&mut self, served: Served) -> Result<(), String> {
        let (base, _) = hopper_edit::read_file(&served.bytes).map_err(|e| format!("The playlists on Live can't be read: {e}"))?;
        let mut hoppers = model::load(&base);
        map_variants::give(&mut hoppers, &served.table)?;
        self.playlist_live.seen = Some(Seen { served, base, hoppers });
        self.playlist_live.said = None;
        Ok(())
    }

    fn playlist_live_open(&mut self) -> Result<String, String> {
        let served = self.live_account.read_playlists()?;
        self.hoppers.open_served(&served.bytes, &served.table)?;
        self.playlists_seen(served)?;
        self.set_tab_item(Doc::Playlists, None, None);
        self.hopper_selected = 0;
        self.hopper_preset = None;
        self.tool = ToolKind::Playlists;
        self.refresh_playlist_sources();
        Ok("Opened the playlists Live serves".to_owned())
    }

    fn playlist_live_compare(&mut self) -> Result<String, String> {
        if !self.hoppers.is_open() {
            return Err("Open the playlists Live serves first".to_owned());
        }
        let served = self.live_account.read_playlists()?;
        self.playlists_seen(served)?;
        Ok(match self.playlist_changes().len() {
            0 => "Live serves these playlists".to_owned(),
            1 => "1 playlist is not as Live has it".to_owned(),
            n => format!("{n} playlists are not as Live has them"),
        })
    }

    fn playlist_live_publish(&mut self) -> Result<String, String> {
        let hash = self.playlist_live.hash().ok_or("Compare with Live first, to see what this changes for everyone")?;
        let (bytes, table) = self.hoppers.to_serve().map_err(|e| e.to_string())?;
        let next = Served { bytes, table };
        if self.playlist_live.seen.as_ref().is_some_and(|s| s.served == next) {
            return Err("Live serves these playlists already".to_owned());
        }
        let changed = self.playlist_changes().len();
        let done = self.live_account.replace_playlists(&hash, &next)?;
        let kept = self.keep_playlists(&done.before);
        let took = done.variants.is_ok();
        // Without the second step Live has the file alone, so publishing
        // again sends the rest.
        self.playlists_seen(if took { next } else { Served { table: Table::new(), ..next } })?;
        let mut words = match changed {
            1 => "Published: 1 playlist changed for everyone on Live".to_owned(),
            n => format!("Published: {n} playlists changed for everyone on Live"),
        };
        if let Err(why) = done.variants {
            words += &format!(". Their Forge maps were refused, so those entries play the plain level until you publish again: {why}");
        }
        if let Err(why) = kept {
            words += &format!(". The ones it replaced could not be kept to put back: {why}");
        }
        Ok(words)
    }

    fn playlist_live_put_back(&mut self) -> Result<String, String> {
        let old = self.kept_playlists()?;
        let now = self.live_account.read_playlists()?;
        if now == old {
            return Err("Live serves those playlists already".to_owned());
        }
        let done = self.live_account.replace_playlists(&now.hash(), &old)?;
        let kept = self.keep_playlists(&done.before);
        let took = done.variants.is_ok();
        self.playlists_seen(if took { old } else { Served { table: Table::new(), ..old } })?;
        let mut words = "Live serves the playlists from before again".to_owned();
        if let Err(why) = done.variants {
            words += &format!(". Their Forge maps were refused, so those entries play the plain level: {why}");
        }
        if let Err(why) = kept {
            words += &format!(". The ones this replaced could not be kept: {why}");
        }
        Ok(words)
    }

    /// The file the playlists of the last publish are kept in, their map
    /// variants beside it.
    fn kept_path(&self) -> PathBuf {
        self.data_root().join("playlists/replaced.dat")
    }

    /// Whether there are playlists to put back.
    pub fn playlists_kept(&self) -> bool {
        self.kept_path().is_file()
    }

    fn keep_playlists(&self, before: &Served) -> Result<(), String> {
        let path = self.kept_path();
        let write = || {
            std::fs::create_dir_all(path.parent().expect("in a folder"))?;
            std::fs::write(&path, &before.bytes)?;
            write_beside(&path, &before.bytes, &before.table)
        };
        write().map_err(|e: std::io::Error| format!("{}: {e}", path.display()))
    }

    fn kept_playlists(&self) -> Result<Served, String> {
        let path = self.kept_path();
        let bytes = std::fs::read(&path).map_err(|_| "Nothing was published from here, so there is nothing to put back".to_owned())?;
        let table = read_beside(&path, &bytes)?;
        Ok(Served { bytes, table })
    }

    /// What the open playlists would change on Live, as it was read; empty
    /// when they are the same or Live was not read.
    pub fn playlist_changes(&mut self) -> &[Change] {
        let (Some(now), Some(base), Some(seen)) = (self.hoppers.hoppers(), self.hoppers.base(), &self.playlist_live.seen) else {
            return &[];
        };
        if self.playlist_live.said.as_ref().is_none_or(|(of, _)| of != now) {
            let changes = describe(Side { base: &seen.base, hoppers: &seen.hoppers }, Side { base, hoppers: now });
            self.playlist_live.said = Some((now.to_vec(), changes));
        }
        self.playlist_live.said.as_ref().map_or(&[], |(_, c)| c)
    }

    /// `playlist.live.changes`'s answer.
    pub fn playlist_live_json(&mut self) -> Value {
        let changes: Vec<Value> =
            self.playlist_changes().iter().map(|c| json!({"playlist": c.playlist, "title": c.title, "words": c.words})).collect();
        json!({
            "seen": self.playlist_live.hash(),
            "changes": changes,
            "errors": self.hoppers.errors(),
            "can_put_back": self.playlists_kept(),
        })
    }
}

#[cfg(test)]
#[path = "playlist_live_tests.rs"]
mod tests;
