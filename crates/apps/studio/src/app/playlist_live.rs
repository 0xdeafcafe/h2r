//! The open playlists against the ones Live serves
//! (docs/apps/studio/design/playlists.md, "Live"): read them, say what
//! would change, serve these instead, and put the last ones back.
//!
//! Nothing is served before what Live has was read here, and nothing when
//! Live has other playlists by then: [`PlaylistLive`] holds what was read.
//! The playlists a publish replaced are kept on disk, so they can be put
//! back after Studio was closed too.

use std::path::PathBuf;

use hopper_edit::map_variants::{self, level_name};
use hopper_edit::model::{self, EditHopper, EditRecord};
use hopper_edit::players;
use live_proto::hopper::map_variants::{Table, read_beside, write_beside};
use live_proto::hopper::{HopperFile, VARIANT_AT};
use live_proto::maps::MapId;
use serde_json::{Value, json};

use super::live_account::Served;
use super::playlist_edit::{game_name, playlist_title};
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
    /// The same changes in aligned columns. The API keeps its prose.
    pub(crate) rows: Vec<Comparison>,
}

/// One field or one occurrence in the rotation. An empty side means that
/// occurrence is absent. A blank string is an existing, empty field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub label: String,
    pub map: Option<u32>,
    pub before: Option<Cell>,
    pub after: Option<Cell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    Words(String),
    Entry { weight: u32, total: u64 },
}

fn total(h: &EditHopper) -> u64 {
    h.records.iter().map(|r| u64::from(r.weight().clamp(1, model::MAX_WEIGHT))).sum()
}

fn entry(r: &EditRecord, total: u64) -> Cell {
    Cell::Entry { weight: r.weight(), total }
}

impl Comparison {
    fn field(label: &str, before: &str, after: &str) -> Self {
        Self {
            label: label.to_owned(), map: None,
            before: Some(Cell::Words(before.to_owned())), after: Some(Cell::Words(after.to_owned())),
        }
    }

    fn record(base: &HopperFile, r: &EditRecord, before: Option<Cell>, after: Option<Cell>) -> Self {
        Self { label: entry_words(base, r), map: Some(r.id), before, after }
    }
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

/// What `to` has that `from` has not, playlist by playlist.
fn describe(from: Side, to: Side) -> Vec<Change> {
    let mut out = Vec::new();
    for (was, now) in from.hoppers.iter().zip(to.hoppers) {
        let title = playlist_title(if model::is_unused(now) { was } else { now });
        let mut rows = Vec::new();
        let words = match (model::is_unused(was), model::is_unused(now)) {
            (true, true) => continue,
            (false, true) => vec!["Taken off".to_owned()],
            (true, false) => {
                let n = now.records.len();
                let size = players::of(now).map(|p| p.words()).unwrap_or_default();
                vec![format!("New: {}, {size}, {n} {}", players::sort(now).to_lowercase(), if n == 1 { "entry" } else { "entries" })]
            }
            (false, false) => changed((from.base, was), (to.base, now), &mut rows),
        };
        if !words.is_empty() {
            if model::is_unused(was) || model::is_unused(now) {
                let added = model::is_unused(was);
                let (base, h) = if added { (to.base, now) } else { (from.base, was) };
                let pair = |cell: Cell| if added { (None, Some(cell)) } else { (Some(cell), None) };
                for (field, value) in [
                    ("Kind", players::sort(h).to_owned()),
                    ("Players", players::of(h).map(|p| p.words()).unwrap_or_default()),
                    ("Description", h.description.clone()),
                ] {
                    if !value.is_empty() {
                        let (before, after) = pair(Cell::Words(value));
                        rows.push(Comparison { label: field.into(), map: None, before, after });
                    }
                }
                let sum = total(h);
                for r in &h.records {
                    let (before, after) = pair(entry(r, sum));
                    rows.push(Comparison::record(base, r, before, after));
                }
            }
            out.push(Change { playlist: now.index, title, words, rows });
        }
    }
    out
}

fn changed((from, was): (&HopperFile, &EditHopper), (to, now): (&HopperFile, &EditHopper), rows: &mut Vec<Comparison>) -> Vec<String> {
    let mut out = Vec::new();
    if was.title != now.title {
        rows.push(Comparison::field("Title", &was.title, &now.title));
        out.push(format!("Called {}, was {}", now.title, was.title));
    }
    if was.description != now.description {
        rows.push(Comparison::field("Description", &was.description, &now.description));
        out.push("Another description".to_owned());
    }
    let (kind, kind_was) = (players::sort(now), players::sort(was));
    if kind != kind_was {
        rows.push(Comparison::field("Kind", kind_was, kind));
        out.push(format!("{kind}, was {}", kind_was.to_lowercase()));
    }
    let size = |h| players::of(h).map(|p| p.words()).unwrap_or_default();
    if size(was) != size(now) {
        rows.push(Comparison::field("Players", &size(was), &size(now)));
        out.push(format!("{}, was {}", size(now), size(was)));
    }
    let fields = |h: &EditHopper| (h.name.clone(), h.limits, h.dwords.clone());
    if out.is_empty() && fields(was) != fields(now) {
        rows.push(Comparison::field("Waits, ranks or party sizes", "Current rules", "Revised rules"));
        out.push("Other waits, ranks or party sizes".to_owned());
    }

    // Reserve all exact matches before pairing changed duplicates. With
    // old weights [5, 10] and new [20, 5], only 10 became 20.
    let before_total = total(was);
    let after_total = total(now);
    let old_keys: Vec<_> = was.records.iter().map(|r| plays(from, r)).collect();
    let new_keys: Vec<_> = now.records.iter().map(|r| plays(to, r)).collect();
    let mut taken = vec![false; was.records.len()];
    let mut pairs = vec![None; now.records.len()];
    for exact in [true, false] {
        for (n, key) in new_keys.iter().enumerate() {
            if pairs[n].is_some() { continue; }
            if let Some(at) = old_keys.iter().enumerate().position(|(i, k)| {
                !taken[i] && k == key && (!exact || was.records[i].weight() == now.records[n].weight())
            }) {
                taken[at] = true;
                pairs[n] = Some(at);
            }
        }
    }
    for (r, at) in now.records.iter().zip(&pairs) {
        let after = entry(r, after_total);
        if let Some(at) = *at {
            let old = &was.records[at];
            if old.weight() != r.weight() {
                rows.push(Comparison::record(to, r, Some(entry(old, before_total)), Some(after)));
                out.push(format!("{}: weight {}, was {}", entry_words(to, r), r.weight(), old.weight()));
            }
        } else {
            rows.push(Comparison::record(to, r, None, Some(after)));
            out.push(format!("Adds {}", entry_words(to, r)));
        }
    }
    for (r, _) in was.records.iter().zip(&taken).filter(|(_, used)| !**used) {
        rows.push(Comparison::record(from, r, Some(entry(r, before_total)), None));
        out.push(format!("Takes out {}", entry_words(from, r)));
    }
    let changed_weights = rows.iter().any(|r| r.map.is_some() && r.before.is_some() && r.after.is_some());
    if taken.iter().all(|v| *v) && pairs.iter().all(Option::is_some) && !pairs.is_sorted()
        && (old_keys != new_keys || !changed_weights)
    {
        rows.push(Comparison::field("Entry order", "Current order", "Reordered"));
        out.push("Its entries in another order, which plays the same".to_owned());
    }
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// [`super::Action::PlaylistLive`].
    pub(super) fn run_playlist_live(&mut self, action: PlaylistLiveAction) {
        let done = match (!self.live_account.admin_now()).then_some(super::live_account::PLAYLISTS_NOT_ADMIN) {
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

#[cfg(test)]
mod comparison_tests {
    use super::*;

    #[test]
    fn exact_duplicates_keep_their_place_in_the_comparison() {
        let mut file = hopper_edit::HopperSession::new();
        file.new_default_set();
        let base = file.base().unwrap();
        let mut was = file.hoppers().unwrap()[0].clone();
        was.records.truncate(1);
        assert!(model::duplicate_record(&mut was, 0));
        was.records[0].dwords[0] = 5;
        was.records[1].dwords[0] = 10;
        let mut now = was.clone();
        now.records[0].dwords[0] = 20;
        now.records[1].dwords[0] = 5;
        let mut rows = Vec::new();
        let words = changed((base, &was), (base, &now), &mut rows);
        assert_eq!(rows.len(), 1);
        assert_eq!(words.len(), 1);
        assert_eq!(rows[0].before, Some(Cell::Entry { weight: 10, total: 15 }));
        assert_eq!(rows[0].after, Some(Cell::Entry { weight: 20, total: 25 }));
    }

    #[test]
    fn clearing_a_slot_keeps_the_old_rotation_visible_and_reverses_as_an_addition() {
        let mut file = hopper_edit::HopperSession::new();
        file.new_default_set();
        let base = file.base().unwrap();
        let normal = file.hoppers().unwrap();
        let mut cleared = normal.to_vec();
        model::clear_playlist(&mut cleared[0]);
        let a = Side { base, hoppers: normal };
        let b = Side { base, hoppers: &cleared };
        let off = describe(a, b);
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].rows.iter().filter(|r| r.map.is_some()).count(), normal[0].records.len());
        assert!(off[0].rows.iter().all(|r| r.before.is_some() && r.after.is_none()));
        let on = describe(b, a);
        assert_eq!(on.len(), 1);
        assert!(on[0].rows.iter().all(|r| r.before.is_none() && r.after.is_some()));
    }
}
