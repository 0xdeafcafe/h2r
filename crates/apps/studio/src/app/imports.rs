//! The Imports view (docs/apps/studio/imports.md): which Halo 1 and Halo 3
//! maps are converted into the tag store, which are not, which failed and why,
//! which are stale against the converter, and what each conversion left out.
//!
//! The state is read from what the converters leave under
//! `<data>/tags/<game>/` (docs/games/h3/import.md, "Console and log"), not
//! kept apart from the run, so a conversion `h2 import` or `h2 play` ran shows
//! the same as one Studio ran:
//!
//! | File | Gives |
//! |---|---|
//! | `levels/<stem>.toml` | the map is converted (kind, source) |
//! | `errors.txt` | per level: each named error, and the levels refused |
//! | `losses.txt` | per level: what the conversion left out or changed (Halo 3) |
//! | `import.log` | everything of the last run, map by map under `== <stem> ==` |
//! | `converter` | the converters' version the store was imported under |
//!
//! A map's `state` is the first that holds: `converting` (its source's install
//! runs), `failed` (errors and no level entry), `stale` (converted, but its
//! source is out of date), `converted`, else `not_converted`. A converted map
//! with errors or losses carries them as `gaps`.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cmd_import::{Game, Kind, Source, Status};
use h1_store::key::Game as StoreGame;
use h1_store::{LevelEntry, LevelKind, SourceKind};
use serde_json::{Value, json};

use super::App;
use super::content_sources::source_id;

/// How long a read of the store stands before the window reads it again.
const FRESH: Duration = Duration::from_secs(2);
/// Lines of a log the view and `imports.log` keep.
pub const LOG_LINES: usize = 200;
/// Gaps listed on a map's row; the rest are counted.
const GAPS_SHOWN: usize = 8;

/// The store folder a game's conversions fill; `None` for Halo 2, whose
/// extract is not an import of this view.
pub fn store_game(game: Game) -> Option<StoreGame> {
    match game {
        Game::Halo1 => Some(StoreGame::Halo1),
        Game::Halo3 => Some(StoreGame::Halo3),
        Game::Halo2 => None,
    }
}

/// The agent API's and the tab's id of a game.
pub fn game_id(game: StoreGame) -> &'static str {
    game.dir()
}

pub fn game_named(id: &str) -> Option<StoreGame> {
    StoreGame::from_dir(id)
}

/// The Imports view's state (`App::imports`).
#[derive(Default)]
pub struct Imports {
    /// The dialog is open.
    pub open: bool,
    /// The tab: an index of [`StoreGame::ALL`].
    pub tab: usize,
    /// The search over the maps.
    pub query: String,
    /// Show only maps that are not converted, failed, stale or have gaps.
    pub only_problems: bool,
    /// The map (a stem of the tab's game) whose gaps and log the view shows.
    pub picked: Option<String>,
    /// The last refusal, under the list.
    pub note: Option<String>,
    /// The window opens the console on the last install's log (taken once).
    pub show_console: bool,
    /// The last read of the stores and when.
    read: Option<(Instant, Vec<GameRead>)>,
}

/// One game's conversions as the store files say.
#[derive(Clone, Debug, Default)]
pub struct GameRead {
    pub game: Option<StoreGame>,
    /// The converters' version the store was imported under.
    pub converter: Option<String>,
    /// When the last import ended (the log's modification time), ms since the epoch.
    pub last_import_ms: Option<u64>,
    pub log: PathBuf,
    pub levels: BTreeMap<String, Level>,
    /// Every level a store file names: errors, losses, entries.
    pub errors: BTreeMap<String, Vec<String>>,
    pub refused: BTreeMap<String, usize>,
    pub losses: BTreeMap<String, Vec<String>>,
}

/// A level entry of the store.
#[derive(Clone, Debug)]
pub struct Level {
    pub kind: &'static str,
    pub source: &'static str,
}

/// One map of the Imports list.
#[derive(Clone, Debug)]
pub struct MapRow {
    pub game: StoreGame,
    pub stem: String,
    /// `converting`, `failed`, `stale`, `converted` or `not_converted`.
    pub state: &'static str,
    /// The source (an id of `content.sources`) that holds it, when the disc folder does.
    pub source: Option<String>,
    pub kind: Option<&'static str>,
    pub errors: Vec<String>,
    pub losses: Vec<String>,
    /// A refused level: its closure reaches an errored tag.
    pub refused: usize,
}

impl MapRow {
    /// Everything the conversion named for this map.
    pub fn gaps(&self) -> usize {
        self.errors.len() + self.losses.len() + self.refused
    }

    /// The row as the agent API gives it.
    pub fn json(&self, all: bool) -> Value {
        let cut = |v: &[String]| -> Vec<String> {
            if all { v.to_vec() } else { v.iter().take(GAPS_SHOWN).cloned().collect() }
        };
        json!({
            "game": game_id(self.game),
            "map": self.stem,
            "state": self.state,
            "source": self.source,
            "kind": self.kind,
            "gaps": self.gaps(),
            "errors": cut(&self.errors),
            "error_count": self.errors.len(),
            "losses": cut(&self.losses),
            "loss_count": self.losses.len(),
            "refused": self.refused,
            "error": self.errors.first(),
        })
    }
}

/// `h1_store`'s `LevelKind` and `SourceKind` as words.
fn kind_word(k: LevelKind) -> &'static str {
    match k {
        LevelKind::Campaign => "campaign",
        LevelKind::Multiplayer => "multiplayer",
    }
}

fn source_word(s: SourceKind) -> &'static str {
    match s {
        SourceKind::Disc => "disc",
        SourceKind::Pc => "pc",
        SourceKind::CustomEdition => "custom_edition",
    }
}

/// `errors.txt`: `error\t<level>\t<group>\t<path>\t<why>[\t<converter>]` and
/// `refused\t<level>\t<group>\t<path>` lines, per level. A line this does not
/// know is skipped: the store's own reader names it, this only reads.
pub fn parse_errors(text: &str) -> (BTreeMap<String, Vec<String>>, BTreeMap<String, usize>) {
    let mut errors: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.splitn(6, '\t').collect();
        match f[..] {
            ["error", level, group, path, why] | ["error", level, group, path, why, _] => {
                errors.entry(level.to_owned()).or_default().push(format!("{group} {path}: {why}"));
            }
            ["refused", level, ..] => *refused.entry(level.to_owned()).or_default() += 1,
            _ => {}
        }
    }
    (errors, refused)
}

/// `losses.txt`: `== <level> ==` sections of `<tag>: <why>` lines.
pub fn parse_losses(text: &str) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut at: Option<String> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("== ").and_then(|l| l.strip_suffix(" ==")) {
            at = Some(name.to_owned());
        } else if let Some(level) = &at
            && !line.is_empty()
            && !line.starts_with('#')
        {
            out.entry(level.clone()).or_default().push(line.to_owned());
        }
    }
    out
}

/// The lines of `import.log` under `== <stem> ==`, or the last `max` lines of
/// the whole file when `stem` is `None`.
pub fn log_lines(text: &str, stem: Option<&str>, max: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let picked: Vec<&str> = match stem {
        None => lines,
        Some(stem) => {
            let head = format!("== {stem} ==");
            let Some(start) = lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&head)) else {
                return Vec::new();
            };
            let rest = &lines[start + 1..];
            let end = rest.iter().position(|l| l.starts_with("== ") && l.trim_end().ends_with(" ==")).unwrap_or(rest.len());
            rest[..end].to_vec()
        }
    };
    let from = picked.len().saturating_sub(max);
    picked[from..].iter().map(|l| (*l).to_owned()).collect()
}

fn ms_of(t: SystemTime) -> Option<u64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}

/// Reads one game's store files under the tags root `tags`. Nothing is
/// written; a file that is not there reads as empty.
pub fn read_game(tags: &Path, game: StoreGame) -> GameRead {
    let dir = tags.join(game.dir());
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    let (errors, refused) = parse_errors(&text("errors.txt"));
    let log = dir.join("import.log");
    let levels = LevelEntry::list_in(game, tags)
        .into_iter()
        .map(|e| (e.stem.clone(), Level { kind: kind_word(e.kind), source: source_word(e.source) }))
        .collect();
    GameRead {
        game: Some(game),
        converter: Some(text("converter").trim().to_owned()).filter(|c| !c.is_empty()),
        last_import_ms: std::fs::metadata(&log).and_then(|m| m.modified()).ok().and_then(ms_of),
        log,
        levels,
        errors,
        refused,
        losses: parse_losses(&text("losses.txt")),
    }
}

/// The store folder a source of the disc folder fills.
fn source_game(s: &Source) -> Option<StoreGame> {
    store_game(s.kind.game())
}

impl App {
    /// Every game's conversions, read now (a read within [`FRESH`] stands).
    fn imports_read(&mut self, force: bool) -> Vec<GameRead> {
        if !force
            && let Some((at, read)) = &self.imports.read
            && at.elapsed() < FRESH
        {
            return read.clone();
        }
        let tags = ::content::store::tags_root(&self.data_root());
        let read: Vec<GameRead> = StoreGame::ALL.into_iter().map(|g| read_game(&tags, g)).collect();
        self.imports.read = Some((Instant::now(), read.clone()));
        read
    }

    /// Drop the last read: the next one reads the files again.
    pub fn imports_forget(&mut self) {
        self.imports.read = None;
    }

    /// The converter version and the last import's time of `game`, from the
    /// last read.
    pub fn imports_header(&self, game: StoreGame) -> (Option<String>, Option<u64>) {
        self.imports
            .read
            .as_ref()
            .and_then(|(_, reads)| reads.iter().find(|r| r.game == Some(game)))
            .map_or((None, None), |r| (r.converter.clone(), r.last_import_ms))
    }

    /// The sources of the disc folder that convert into `game`'s store.
    pub fn imports_sources(&self, game: StoreGame) -> Vec<Source> {
        let Some(found) = self.content() else { return Vec::new() };
        found.scan.sources.iter().filter(|s| source_game(s) == Some(game) && s.kind.status() != Status::Unsupported).cloned().collect()
    }

    /// The Imports view's maps of `game`: every map of the disc folder's
    /// sources and every level of the store, one row each.
    pub fn imports_rows(&mut self, game: StoreGame, force: bool) -> Vec<MapRow> {
        let read = self.imports_read(force).into_iter().find(|r| r.game == Some(game)).unwrap_or_default();
        let sources = self.imports_sources(game);
        let mut rows: BTreeMap<String, MapRow> = BTreeMap::new();
        for s in &sources {
            let id = source_id(s);
            let state = self.content_state(s);
            for map in &s.maps {
                let row = rows.entry(map.to_lowercase()).or_insert_with(|| MapRow {
                    game,
                    stem: map.to_lowercase(),
                    state: "not_converted",
                    source: None,
                    kind: None,
                    errors: Vec::new(),
                    losses: Vec::new(),
                    refused: 0,
                });
                // The source nearest to done is the one named.
                if row.source.is_none() || state == "installing" {
                    row.source = Some(id.clone());
                }
                if state == "installing" {
                    row.state = "converting";
                }
            }
        }
        for (stem, level) in &read.levels {
            let row = rows.entry(stem.clone()).or_insert_with(|| MapRow {
                game,
                stem: stem.clone(),
                state: "converted",
                source: None,
                kind: None,
                errors: Vec::new(),
                losses: Vec::new(),
                refused: 0,
            });
            row.kind = Some(level.kind);
            if row.state != "converting" {
                let stale = row.source.as_deref().is_some_and(|id| {
                    sources.iter().any(|s| source_id(s) == id && self.content_state(s) == "stale")
                });
                row.state = if stale { "stale" } else { "converted" };
            }
        }
        for (stem, row) in &mut rows {
            row.errors = read.errors.get(stem).cloned().unwrap_or_default();
            row.losses = read.losses.get(stem).cloned().unwrap_or_default();
            row.refused = read.refused.get(stem).copied().unwrap_or(0);
            if row.state == "not_converted" && (!row.errors.is_empty() || row.refused > 0) {
                row.state = "failed";
            }
        }
        rows.into_values().collect()
    }

    /// The `imports.list` answer.
    pub fn imports_json(&mut self, only: Option<StoreGame>, state: Option<&str>, query: &str, all: bool, force: bool) -> Value {
        let read = self.imports_read(force);
        let progress = self.content_progress();
        let last = self.content_last_install().map(|(s, r)| json!({"source": s, "ok": r.is_ok(), "error": r.as_ref().err()}));
        let query = query.trim().to_lowercase();
        let mut games = Vec::new();
        for game in StoreGame::ALL {
            if only.is_some_and(|g| g != game) {
                continue;
            }
            let rows = self.imports_rows(game, false);
            let counts = |name: &str| rows.iter().filter(|r| r.state == name).count();
            let sources: Vec<Value> = self
                .imports_sources(game)
                .iter()
                .map(|s| {
                    let id = source_id(s);
                    let p = progress.as_ref().filter(|p| p.source == id);
                    json!({
                        "id": id, "kind": s.kind.slug(), "label": s.kind.label(), "state": self.content_state(s),
                        "maps": s.maps.len(),
                        "job": p.map(|p| p.job),
                        "progress": p.map(|p| json!({"done": p.done, "total": p.total, "line": p.line})),
                    })
                })
                .collect();
            let read = read.iter().find(|r| r.game == Some(game)).cloned().unwrap_or_default();
            let maps: Vec<Value> = rows
                .iter()
                .filter(|r| state.is_none_or(|s| r.state == s || (s == "problem" && (r.state != "converted" || r.gaps() > 0))))
                .filter(|r| query.is_empty() || r.stem.contains(&query))
                .map(|r| r.json(all))
                .collect();
            games.push(json!({
                "game": game_id(game),
                "label": super::store_levels::label(game),
                "converter": read.converter,
                "last_import_ms": read.last_import_ms,
                "log": read.log,
                "counts": {
                    "converted": counts("converted"), "converting": counts("converting"), "failed": counts("failed"),
                    "stale": counts("stale"), "not_converted": counts("not_converted"),
                    "with_gaps": rows.iter().filter(|r| r.gaps() > 0).count(),
                },
                "sources": sources,
                "maps": maps,
            }));
        }
        json!({
            "open": self.imports.open,
            "folder": self.content().map(|f| f.folder.clone()),
            "scanning": self.content().is_none(),
            "converting": progress.as_ref().map(|p| json!({"source": p.source, "job": p.job, "done": p.done, "total": p.total, "line": p.line})),
            "last_install": last,
            "games": games,
        })
    }

    /// The text of `game`'s last import log, whole.
    pub fn imports_log_text(&self, game: StoreGame) -> Result<(PathBuf, String), String> {
        let path = ::content::store::tags_root(&self.data_root()).join(game.dir()).join("import.log");
        std::fs::read_to_string(&path).map(|t| (path.clone(), t)).map_err(|_| {
            format!("{} has no import log yet ({}): no conversion has run under this data root", super::store_levels::label(game), path.display())
        })
    }

    /// Convert (or, with `force`, convert again) the source that holds
    /// `stem` of `game`, or the one named by `source`: the install job's id.
    pub fn imports_convert(&mut self, game: StoreGame, source: Option<&str>, stem: Option<&str>, force: bool) -> Result<(u64, String), String> {
        self.poll_content();
        let id = match (source, stem) {
            (Some(s), _) => {
                let found = self.content_source(s)?;
                if source_game(&found) != Some(game) {
                    return Err(format!("{s} is not a {} source", super::store_levels::label(game)));
                }
                source_id(&found)
            }
            (None, Some(stem)) => {
                let stem = stem.to_lowercase();
                self.imports_sources(game)
                    .iter()
                    .find(|s| s.maps.iter().any(|m| m.eq_ignore_ascii_case(&stem)))
                    .map(source_id)
                    .ok_or_else(|| format!("no source of the disc folder holds {} {stem}", super::store_levels::label(game)))?
            }
            (None, None) => {
                let mut of = self.imports_sources(game);
                of.sort_by_key(|s| self.content_state(s) == "installed");
                of.first().map(source_id).ok_or_else(|| format!("the disc folder holds no {} source", super::store_levels::label(game)))?
            }
        };
        let job = self.content_install_with(&id, force)?;
        self.imports_forget();
        Ok((job, id))
    }

    /// Open `stem` of `game` the way its Home card does.
    pub fn imports_open(&mut self, game: StoreGame, stem: &str) -> Result<(), String> {
        let rows = self.imports_rows(game, true);
        let row = rows.iter().find(|r| r.stem.eq_ignore_ascii_case(stem)).ok_or_else(|| format!("no {} map {stem}", super::store_levels::label(game)))?;
        if row.state == "not_converted" || row.state == "failed" {
            return Err(format!("{} {} is {}: convert it first", super::store_levels::label(game), row.stem, row.state.replace('_', " ")));
        }
        let stem = row.stem.clone();
        let source = row
            .source
            .as_deref()
            .and_then(|id| self.content_source(id).ok())
            .or_else(|| self.imports_sources(game).into_iter().next())
            .ok_or_else(|| "the disc folder holds no source of that game".to_owned())?;
        self.run_action(super::Action::OpenContent { kind: source.kind, path: source.path.clone(), map: stem });
        Ok(())
    }

    /// Open the Imports view on `game`'s tab.
    pub fn imports_show(&mut self, open: bool, game: Option<StoreGame>) {
        self.imports.open = open;
        if let Some(g) = game {
            self.imports.tab = StoreGame::ALL.iter().position(|x| *x == g).unwrap_or(0);
        }
        if open {
            self.imports_forget();
        }
    }

    /// Whether the kind is one the Imports view converts.
    pub fn imports_kind(kind: Kind) -> bool {
        store_game(kind.game()).is_some()
    }
}

/// `ms` as `2026-12-11 14:03` in UTC, for the list.
pub fn stamp(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

#[cfg(test)]
#[path = "imports_tests.rs"]
mod tests;
