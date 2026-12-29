//! What was converted (docs/apps/studio/imports.md): which Halo 1 and Halo 3
//! maps are in the tag store, which are not, which failed and why, which are
//! stale against the converter, and what each conversion left out. The Games
//! page (`app::games`) and the `imports.*` calls read it.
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
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cmd_import::{Game, Kind, Source, Status};
use h1_store::key::Game as StoreGame;
use h1_store::{LevelEntry, LevelKind, SourceKind, away};
use serde_json::{Value, json};

use super::App;
use super::content_sources::source_id;
use super::games::What;
use super::imports_titles::{self, Group};

/// How long a read of the store stands before the window reads it again.
const FRESH: Duration = Duration::from_secs(2);
/// Lines of a log the view and `imports.log` keep.
pub const LOG_LINES: usize = 200;
/// Gaps listed on a map's row; the rest are counted.
const GAPS_SHOWN: usize = 8;

/// The store folder a game's conversions fill: the registered game's store
/// place (`game_registry::Store`, as the level store holds it); `None` for
/// the host, whose extract is not an import of this view.
pub fn store_game(game: Game) -> Option<StoreGame> {
    let store = game_registry::find(game.key())?.store()?;
    StoreGame::from_dir(store.dir)
}

/// The agent API's id of a game.
pub fn game_id(game: StoreGame) -> &'static str {
    game.dir()
}

pub fn game_named(id: &str) -> Option<StoreGame> {
    StoreGame::from_dir(id)
}

/// What the Games page shows of the conversions (`App::imports`), which
/// `imports.view` reads and sets.
#[derive(Default)]
pub struct Imports {
    /// The game whose levels were shown last: an index of [`StoreGame::all`].
    pub tab: usize,
    /// The search over the games and their levels.
    pub query: String,
    pub show: super::games::Show,
    /// The level picked, of the game that is.
    pub picked: Option<String>,
    /// Read the selected section only on request, never on the draw path.
    pub log: Option<ImportLog>,
    /// The last read of the stores and when.
    read: Option<(Instant, Arc<[GameRead]>)>,
    /// Home's conversion summaries, derived from this read and the current scan.
    pub(super) home_rows: Option<Vec<super::home_attention::Row>>,
}

pub struct ImportLog {
    pub game: StoreGame,
    pub map: Option<String>,
    pub path: Option<PathBuf>,
    pub lines: Vec<String>,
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
    /// The levels this ick would convert to the same again.
    pub current: BTreeSet<String>,
    /// The levels that were deleted, with what they are while their files
    /// are still there.
    pub deleted: BTreeMap<String, Option<Level>>,
    /// The store's revision, which moves as a tag or a level does.
    pub revision: Option<String>,
}

/// The name the store of `game` gives the map file `map`.
pub fn stem_in(game: StoreGame, map: &str) -> String {
    if game == StoreGame::Halo1 { h1_store::sources::ce_stem(map) } else { map.to_lowercase() }
}

/// A level entry of the store.
#[derive(Clone, Debug)]
pub struct Level {
    pub kind: &'static str,
    pub source: &'static str,
    /// What its game calls it, where the conversion wrote that down.
    pub name: Option<String>,
}

/// One map of the Imports list.
#[derive(Clone, Debug)]
pub struct MapRow {
    pub game: StoreGame,
    pub stem: String,
    /// The game's name of the map (`imports_titles`).
    pub title: String,
    pub group: Group,
    /// The source the store's level entry says it was converted from
    /// (`disc`, `pc`, `custom_edition`).
    pub from: Option<&'static str>,
    /// `converting`, `failed`, `stale`, `converted`, `deleted` or
    /// `not_converted`.
    pub state: &'static str,
    /// The source (an id of `content.sources`) that holds it, when the disc folder does.
    pub source: Option<String>,
    pub kind: Option<&'static str>,
    pub errors: Vec<String>,
    pub losses: Vec<String>,
    /// A refused level: its closure reaches an errored tag.
    pub refused: usize,
    /// It is converted, and as this ick would do it.
    pub current: bool,
    /// It was deleted: whether its files are still there.
    pub deleted: Option<bool>,
}

impl MapRow {
    /// Everything the conversion named for this map.
    pub fn gaps(&self) -> usize {
        self.errors.len() + self.losses.len() + self.refused
    }

    /// A map that needs a look: not converted, failed, out of date, or
    /// converted with errors or refused tags. What a conversion only left
    /// out or changed (`losses`) is expected and does not make it one.
    pub fn is_problem(&self) -> bool {
        // A map in the running conversion keeps its earlier errors until the
        // run ends, and one that was deleted is as somebody wants it.
        if matches!(self.state, "converting" | "deleted") {
            return false;
        }
        !matches!(self.state, "converted" | "converting") || !self.errors.is_empty() || self.refused > 0
    }

    /// Order for both attention lists. A map that is only waiting for
    /// conversion is useful in Imports but needs no warning on Home.
    pub fn trouble(&self) -> Option<u8> {
        if !self.is_problem() {
            return None;
        }
        match self.state {
            "failed" => Some(0),
            "not_converted" => Some(4),
            _ if !self.errors.is_empty() => Some(1),
            _ if self.refused > 0 => Some(2),
            "stale" => Some(3),
            _ => None,
        }
    }

    /// The map's gaps by tag kind.
    pub fn gap_groups(&self) -> Vec<GapGroup> {
        gap_groups(&self.errors, &self.losses)
    }

    /// The row as the agent API gives it.
    pub fn json(&self, all: bool) -> Value {
        let cut = |v: &[String]| -> Vec<String> {
            if all { v.to_vec() } else { v.iter().take(GAPS_SHOWN).cloned().collect() }
        };
        json!({
            "game": game_id(self.game),
            "map": self.stem,
            "title": self.title,
            "group": self.group.id(),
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
            "gap_groups": self
                .gap_groups()
                .iter()
                .map(|g| json!({"kind": g.kind, "severity": g.severity, "count": g.items.len()}))
                .collect::<Vec<_>>(),
        })
    }
}

/// One tag kind's gaps of a map: the errors or the losses of its tags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GapGroup {
    /// The tag's group code (`bitm`, `shdr`), else `other`.
    pub kind: String,
    /// `error` (a tag the conversion could not write) or `left_out` (what
    /// it dropped or changed).
    pub severity: &'static str,
    /// Each gap without its kind: the tag's path and why.
    pub items: Vec<String>,
}

/// A tag group code in words, for the gap lists; an unknown code as it is.
pub fn kind_name(code: &str) -> &str {
    match code {
        "bitm" => "Bitmaps",
        "shdr" => "Shaders",
        "snd!" => "Sounds",
        "scnr" => "Levels",
        "effe" => "Effects",
        "efsc" => "Effect scenery",
        "beam" => "Beams",
        "bloc" => "Crates",
        "weap" => "Weapons",
        "vehi" => "Vehicles",
        "mode" => "Models",
        "coll" => "Collision models",
        "phmo" => "Physics models",
        "proj" => "Projectiles",
        "other" => "Other",
        other => other,
    }
}

/// `<kind> <path>: <why>` as `(kind, "<path>: <why>")`; a line with no kind
/// is `("other", the line)`.
fn split_kind(line: &str) -> (String, String) {
    let head = line.split(": ").next().unwrap_or(line);
    match line.split_once(' ') {
        Some((kind, rest)) if head.contains(' ') => (kind.to_owned(), rest.to_owned()),
        _ => ("other".to_owned(), line.to_owned()),
    }
}

/// `errors` then `losses`, grouped by tag kind: the errors first, the
/// biggest group of a severity first.
pub fn gap_groups(errors: &[String], losses: &[String]) -> Vec<GapGroup> {
    let mut out: Vec<GapGroup> = Vec::new();
    for (severity, lines) in [("error", errors), ("left_out", losses)] {
        let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for line in lines {
            let (kind, rest) = split_kind(line);
            by.entry(kind).or_default().push(rest);
        }
        let mut groups: Vec<GapGroup> = by.into_iter().map(|(kind, items)| GapGroup { kind, severity, items }).collect();
        groups.sort_by(|a, b| b.items.len().cmp(&a.items.len()).then_with(|| a.kind.cmp(&b.kind)));
        out.extend(groups);
    }
    out
}

/// What a game's maps add up to: the states and the gaps by severity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub converted: usize,
    pub converting: usize,
    pub failed: usize,
    pub stale: usize,
    pub not_converted: usize,
    /// Maps with any gap.
    pub with_gaps: usize,
    pub errors: usize,
    pub refused: usize,
    pub left_out: usize,
}

impl Summary {
    pub fn of(rows: &[MapRow]) -> Summary {
        let mut s = Summary::default();
        for r in rows {
            match r.state {
                "converted" => s.converted += 1,
                "converting" => s.converting += 1,
                "failed" => s.failed += 1,
                "stale" => s.stale += 1,
                _ => s.not_converted += 1,
            }
            s.with_gaps += usize::from(r.gaps() > 0);
            s.errors += r.errors.len();
            s.refused += r.refused;
            s.left_out += r.losses.len();
        }
        s
    }

    pub fn json(&self) -> Value {
        json!({
            "converted": self.converted, "converting": self.converting, "failed": self.failed,
            "stale": self.stale, "not_converted": self.not_converted, "with_gaps": self.with_gaps,
            "gaps": {"errors": self.errors, "refused": self.refused, "left_out": self.left_out},
        })
    }
}

/// One source of the disc folder with its true state: what the store holds
/// of it, not only what the installer's dry run says.
#[derive(Clone, Debug)]
pub struct SourceRow {
    /// A `content.sources` id.
    pub id: String,
    pub kind: Kind,
    /// The installer's own state (`content.sources`): `new`, `stale`,
    /// `installed`, `installing`.
    pub install: &'static str,
    /// `converting`, `converted`, `stale`, `partial` or `not_converted`.
    pub state: &'static str,
    pub maps: usize,
    /// Its maps the store holds.
    pub converted: usize,
}

/// The store's level `source` word of a source kind.
fn level_source(kind: Kind) -> Option<&'static str> {
    match kind {
        // Loose Halo 3 maps are stored as disc sources too.
        Kind::Halo1Xbox | Kind::Halo3Xbox | Kind::Halo3XboxDlc => Some("disc"),
        Kind::Halo1Pc => Some("pc"),
        Kind::Halo1Ce => Some("custom_edition"),
        _ => None,
    }
}

/// A source's true state from the installer's `install` state and how many
/// of its `maps` the store holds.
pub fn source_state(install: &str, maps: usize, converted: usize) -> &'static str {
    if install == "installing" {
        "converting"
    } else if install == "stale" && converted > 0 {
        "stale"
    } else if maps > 0 && converted >= maps {
        "converted"
    } else if converted > 0 {
        "partial"
    } else {
        "not_converted"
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
/// the whole file when `stem` is `None`, without those that only say when.
pub fn log_lines(text: &str, stem: Option<&str>, max: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().filter(|l| came_at(l).is_none()).collect();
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

/// A line of `import.log`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub words: String,
    /// The level whose heading it is under.
    pub level: Option<String>,
    /// It is that heading.
    pub head: bool,
    /// It says what went wrong.
    pub bad: bool,
    /// How long the level took, on its heading: `5:12`.
    pub time: String,
    /// When it came, by the clock here: `14:02:11`. Empty in a log of an
    /// ick that did not note it.
    pub at: String,
}

/// The time an `at 1796997780` line says the lines after it came, by the
/// clock here (`h1_import::console::Lines`).
fn came_at(line: &str) -> Option<String> {
    let secs = line.strip_prefix("  at ")?.parse::<u64>().ok()?;
    let (.., h, min) = super::films::local_time(secs.checked_mul(1000)?);
    Some(format!("{h:02}:{min:02}:{:02}", secs % 60))
}

/// The seconds a `took 312.4 s` line says, as a clock would.
fn took(line: &str) -> Option<String> {
    let s = line.trim().strip_prefix("took ")?.strip_suffix(" s")?.parse::<f64>().ok()?;
    let s = s.round() as u64;
    Some(format!("{}:{:02}", s / 60, s % 60))
}

/// The whole of `import.log`. `errors` is what the store says went wrong
/// with each level ([`parse_errors`]).
pub fn log_all(text: &str, errors: &BTreeMap<String, Vec<String>>) -> Vec<LogLine> {
    let mut level: Option<String> = None;
    let mut wrong: Vec<(&str, &str)> = Vec::new();
    let mut now = String::new();
    let mut lines = text
        .lines()
        .filter_map(|line| match came_at(line) {
            Some(at) => {
                now = at;
                None
            }
            None => Some((line, now.clone())),
        })
        .peekable();
    std::iter::from_fn(|| lines.next().map(|(line, at)| (line, at, lines.peek().and_then(|(next, _)| took(next)))))
        .filter(|(line, ..)| took(line).is_none())
        .map(|(line, at, time)| {
            let head = line.trim_end().strip_prefix("== ").and_then(|l| l.strip_suffix(" =="));
            if let Some(stem) = head {
                level = Some(stem.to_owned());
                let of = errors.get(&stem.to_lowercase()).map_or(&[][..], |e| e.as_slice());
                wrong = of.iter().filter_map(|e| e.split_once(' ')?.1.split_once(": ")).collect();
            }
            let told = |(path, why): &(&str, &str)| line.contains(path) && line.contains(why);
            let bad = line.contains("NOT listed") || line.contains("the new import failed") || line.contains("could not be converted") || line.trim_start().starts_with("error ") || wrong.iter().any(told);
            let time = time.filter(|_| head.is_some()).unwrap_or_default();
            LogLine { words: head.unwrap_or(line).to_owned(), level: level.clone(), head: head.is_some(), bad, time, at }
        })
        .collect()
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
    let level = |mut e: LevelEntry| {
        let name = e.info.names.remove("en");
        (e.stem, Level { kind: kind_word(e.kind), source: source_word(e.source), name })
    };
    let levels = LevelEntry::list_in(game, tags).into_iter().map(level).collect();
    let mut deleted: BTreeMap<String, Option<Level>> = away::freed(game, tags).into_iter().map(|stem| (stem, None)).collect();
    deleted.extend(away::held(game, tags).into_iter().map(level).map(|(stem, level)| (stem, Some(level))));
    GameRead {
        game: Some(game),
        converter: Some(text("converter").trim().to_owned()).filter(|c| !c.is_empty()),
        last_import_ms: std::fs::metadata(&log).and_then(|m| m.modified()).ok().and_then(ms_of),
        log,
        levels,
        errors,
        refused,
        losses: parse_losses(&text("losses.txt")),
        current: tags.parent().map(|data| ark_install::current_levels(data, game)).unwrap_or_default(),
        deleted,
        revision: h1_store::Store::read_revision_of(game, tags),
    }
}

/// The store folder a source of the disc folder fills.
fn source_game(s: &Source) -> Option<StoreGame> {
    store_game(s.kind.game())
}

impl App {
    /// Every game's conversions, read now (a read within [`FRESH`] stands).
    pub(super) fn imports_read(&mut self, force: bool) -> Arc<[GameRead]> {
        if !force
            && let Some((at, read)) = &self.imports.read
            && at.elapsed() < FRESH
        {
            return read.clone();
        }
        let tags = ::content::store::tags_root(&self.data_root());
        let read: Arc<[GameRead]> = StoreGame::all().into_iter().map(|g| read_game(&tags, g)).collect();
        self.imports.home_rows = None;
        self.imports.read = Some((Instant::now(), read.clone()));
        for (game, levels) in read.iter().filter_map(|r| Some((r.game?, &r.levels))) {
            for (stem, name) in levels.iter().filter_map(|(stem, level)| Some((stem, level.name.as_deref()?))) {
                self.content.names.put(game.dir(), &tags.join(game.dir()), stem, Some(name));
            }
        }
        self.keep_level_names();
        read
    }

    /// Home and Imports share the store read's lifetime. Do not copy
    /// logs or walk every map for each frame of the welcome page.
    pub(super) fn cached_home_rows(&self) -> Option<&[super::home_attention::Row]> {
        let (at, _) = self.imports.read.as_ref()?;
        if at.elapsed() >= FRESH {
            return None;
        }
        self.imports.home_rows.as_deref()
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

    /// The sources of the disc folder that convert into `game`'s store, one
    /// per kind: the installer's states are by kind, so two folders of one
    /// kind are one source with their maps together.
    pub fn imports_sources(&self, game: StoreGame) -> Vec<Source> {
        let Some(found) = self.content() else { return Vec::new() };
        let mut out: Vec<Source> = Vec::new();
        for s in found.scan.sources.iter().filter(|s| source_game(s) == Some(game) && s.kind.status() != Status::Unsupported) {
            match out.iter_mut().find(|o| o.kind == s.kind) {
                Some(have) => {
                    for m in &s.maps {
                        if !have.maps.contains(m) {
                            have.maps.push(m.clone());
                        }
                    }
                    have.maps.sort();
                }
                None => out.push(s.clone()),
            }
        }
        out
    }

    /// `game`'s sources with the state the store shows for each: how many of
    /// its maps `rows` (from [`Self::imports_rows`]) hold converted.
    pub fn imports_source_rows(&self, game: StoreGame, rows: &[MapRow]) -> Vec<SourceRow> {
        self.imports_sources(game)
            .iter()
            .map(|s| {
                let install = self.content_state(s);
                let from = level_source(s.kind);
                let converted = s
                    .maps
                    .iter()
                    .filter(|m| {
                        rows.iter().any(|r| {
                            r.stem == stem_in(game, m) && matches!(r.state, "converted" | "stale") && (from.is_none() || r.from.is_none() || r.from == from)
                        })
                    })
                    .count();
                SourceRow { id: source_id(s), kind: s.kind, install, state: source_state(install, s.maps.len(), converted), maps: s.maps.len(), converted }
            })
            .collect()
    }

    /// The Imports view's maps of `game`: every map of the disc folder's
    /// sources and every level of the store, one row each.
    pub fn imports_rows(&mut self, game: StoreGame, force: bool) -> Vec<MapRow> {
        let reads = self.imports_read(force);
        let empty = GameRead::default();
        let read = reads.iter().find(|r| r.game == Some(game)).unwrap_or(&empty);
        let sources = self.imports_sources(game);
        let blank = |stem: &str, state: &'static str| MapRow {
            game,
            stem: stem.to_owned(),
            title: self.name_in_store(game, stem),
            group: imports_titles::group_of(game, stem, None),
            from: None,
            state,
            source: None,
            kind: None,
            errors: Vec::new(),
            losses: Vec::new(),
            refused: 0,
            current: false,
            deleted: None,
        };
        let mut rows: BTreeMap<String, MapRow> = BTreeMap::new();
        if game.dir() == "campaign-evolved" && self.campaign_evolved_import_source("e10").is_some() {
            let mut row = blank("e10", "not_converted");
            row.group = Group::Campaign;
            row.source = Some("campaign-evolved-windows".into());
            rows.insert("e10".into(), row);
        }
        for s in &sources {
            let id = source_id(s);
            let state = self.content_state(s);
            for map in &s.maps {
                let stem = stem_in(game, map);
                let row = rows.entry(stem.clone()).or_insert_with(|| blank(&stem, "not_converted"));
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
            let row = rows.entry(stem.clone()).or_insert_with(|| blank(stem, "converted"));
            row.kind = Some(level.kind);
            row.current = read.current.contains(stem);
            row.from = Some(level.source);
            row.group = imports_titles::group_of(game, stem, Some(level.kind));
            // The source the level was converted from holds it, when the folder has that source.
            if let Some(s) = sources.iter().find(|s| level_source(s.kind) == Some(level.source) && s.maps.iter().any(|m| stem_in(game, m) == *stem)) {
                row.source = Some(source_id(s));
            }
            if row.state != "converting" {
                let stale = !read.current.contains(stem) && row.source.as_deref().is_some_and(|id| {
                    sources.iter().any(|s| source_id(s) == id && self.content_state(s) == "stale")
                });
                row.state = if stale { "stale" } else { "converted" };
            }
        }
        for (stem, was) in &read.deleted {
            let row = match was {
                Some(level) => {
                    let row = rows.entry(stem.clone()).or_insert_with(|| blank(stem, "deleted"));
                    (row.from, row.group) = (Some(level.source), imports_titles::group_of(game, stem, Some(level.kind)));
                    row
                }
                // One no disc here has is gone for good.
                None => match rows.get_mut(stem) {
                    Some(row) => row,
                    None => continue,
                },
            };
            if row.kind.is_none() {
                row.deleted = Some(was.is_some());
                row.state = if row.state == "converting" { "converting" } else { "deleted" };
            }
        }
        for (stem, row) in &mut rows {
            row.errors = read.errors.get(stem).cloned().unwrap_or_default();
            row.losses = read.losses.get(stem).cloned().unwrap_or_default();
            row.refused = read.refused.get(stem).copied().unwrap_or(0);
            if row.state == "not_converted" && (!row.errors.is_empty() || row.refused > 0) {
                row.state = "failed";
            }
            if game.dir() == "campaign-evolved" && stem == "e10" && let Some(job) = self.campaign_evolved_import_latest() {
                match job["status"].as_str() {
                    Some("running") => row.state = "converting",
                    Some("failed") if row.state != "converted" => {
                        row.state = "failed";
                        if let Some(error) = job["error"].as_str() { row.errors.push(error.to_owned()); }
                    }
                    _ => {}
                }
                if let Some(losses) = job["losses"].as_object() {
                    row.losses.extend(losses.iter().map(|(reason, count)| format!("{reason}: {count}")));
                }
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
        for game in StoreGame::all() {
            if only.is_some_and(|g| g != game) {
                continue;
            }
            let rows = self.imports_rows(game, false);
            let sources: Vec<Value> = self
                .imports_source_rows(game, &rows)
                .iter()
                .map(|s| {
                    let p = progress.as_ref().filter(|p| p.source == s.id);
                    json!({
                        "id": s.id, "kind": s.kind.slug(), "label": s.kind.label(), "state": s.state, "install": s.install,
                        "maps": s.maps, "converted": s.converted,
                        "job": p.map(|p| p.job),
                        "progress": p.map(|p| json!({"done": p.done, "total": p.total, "line": p.line})),
                    })
                })
                .collect();
            let empty = GameRead::default();
            let read = read.iter().find(|r| r.game == Some(game)).unwrap_or(&empty);
            let maps: Vec<Value> = rows
                .iter()
                .filter(|r| state.is_none_or(|s| r.state == s || (s == "problem" && r.is_problem())))
                .filter(|r| query.is_empty() || r.stem.contains(&query))
                .map(|r| r.json(all))
                .collect();
            games.push(json!({
                "game": game_id(game),
                "label": super::store_levels::label(game),
                "converter": read.converter,
                "last_import_ms": read.last_import_ms,
                "log": read.log,
                "counts": Summary::of(&rows).json(),
                "sources": sources,
                "maps": maps,
            }));
        }
        json!({
            "open": self.imports_visible(),
            "folder": self.content().map(|f| f.folder.clone()),
            "scanning": self.content().is_none(),
            "converting": progress.as_ref().map(|p| json!({"source": p.source, "job": p.job, "done": p.done, "total": p.total, "line": p.line})),
            "last_install": last,
            "games": games,
        })
    }

    pub fn show_import_log(&mut self, game: StoreGame) {
        let map = self.imports.picked.clone();
        if let Some(tour) = &self.games.tour {
            let lines = tour.log.as_ref().filter(|(of, _)| *of == game)
                .into_iter().flat_map(|(_, lines)| lines)
                .filter(|line| map.is_none() || line.level == map)
                .map(|line| line.words.clone()).collect();
            self.imports.log = Some(ImportLog { game, map, path: None, lines });
            return;
        }
        let (path, lines) = match self.imports_log_text(game) {
            Ok((path, text)) => (Some(path), log_lines(&text, map.as_deref(), LOG_LINES)),
            Err(why) => (None, vec![why]),
        };
        self.imports.log = Some(ImportLog { game, map, path, lines });
    }

    /// Every line of `game`'s last import log; none before the first.
    pub fn imports_log_all(&mut self, game: StoreGame) -> Vec<LogLine> {
        if let Some(tour) = &self.games.tour {
            return tour.log.as_ref().filter(|(of, _)| *of == game).map_or_else(Vec::new, |(_, lines)| lines.clone());
        }
        let Ok((_, text)) = self.imports_log_text(game) else { return Vec::new() };
        let read = self.imports_read(false);
        let none = BTreeMap::new();
        log_all(&text, read.iter().find(|r| r.game == Some(game)).map_or(&none, |r| &r.errors))
    }

    /// The text of `game`'s last import log, whole.
    pub fn imports_log_text(&self, game: StoreGame) -> Result<(PathBuf, String), String> {
        let path = ::content::store::tags_root(&self.data_root()).join(game.dir()).join("import.log");
        std::fs::read_to_string(&path).map(|t| (path.clone(), t)).map_err(|_| {
            format!("{} has no import log yet ({}): no conversion has run under this data root", super::store_levels::label(game), path.display())
        })
    }

    /// Whether some of what was converted from `s` would be better for
    /// being converted again, by the last read of the store. The installer
    /// also has something to look at after a disc was moved.
    pub(super) fn imports_older(&self, s: &Source) -> bool {
        let Some(game) = source_game(s) else { return self.content_state(s) == "stale" };
        let read = self.imports.read.as_ref().and_then(|(_, reads)| reads.iter().find(|r| r.game == Some(game)));
        let held: Vec<String> = s.maps.iter().map(|m| stem_in(game, m)).filter(|m| read.is_some_and(|r| r.levels.contains_key(m))).collect();
        let current = |stem: &String| read.is_some_and(|r| r.current.contains(stem));
        self.content_state(s) == "stale" && (held.is_empty() || !held.iter().all(current))
    }

    /// Convert `stem` of `game`, or all of the source named by `source`
    /// that is not converted, or with `force` convert it again: the install
    /// job's id.
    pub fn imports_convert(&mut self, game: StoreGame, source: Option<&str>, stem: Option<&str>, force: bool) -> Result<(u64, String), String> {
        self.poll_content();
        let what = What { levels: stem.iter().map(|s| stem_in(game, s)).collect(), again: force };
        let id = match (source, stem) {
            (Some(s), _) => {
                let found = self.content_source(s)?;
                if source_game(&found) != Some(game) {
                    return Err(format!("{s} is not a {} source", super::store_levels::label(game)));
                }
                source_id(&found)
            }
            (None, Some(stem)) => {
                let stem = stem_in(game, stem);
                self.imports_sources(game)
                    .iter()
                    .find(|s| s.maps.iter().any(|m| stem_in(game, m) == stem))
                    .map(source_id)
                    .ok_or_else(|| format!("no source of the disc folder holds {} {stem}", super::store_levels::label(game)))?
            }
            (None, None) => {
                let mut of = self.imports_sources(game);
                of.sort_by_key(|s| self.content_state(s) == "installed");
                of.first().map(source_id).ok_or_else(|| format!("the disc folder holds no {} source", super::store_levels::label(game)))?
            }
        };
        let job = self.content_install_with(&id, &what)?;
        self.imports_forget();
        Ok((job, id))
    }

    /// Open the converted store entry. Only reconversion needs the original source.
    pub fn imports_open(&mut self, game: StoreGame, stem: &str) -> Result<(), String> {
        let rows = self.imports_rows(game, true);
        let row = rows.iter().find(|r| r.stem.eq_ignore_ascii_case(stem)).ok_or_else(|| format!("no {} map {stem}", super::store_levels::label(game)))?;
        if row.state == "not_converted" || row.state == "failed" {
            return Err(format!("{} {} is {}: convert it first", super::store_levels::label(game), row.stem, row.state.replace('_', " ")));
        }
        let action = super::Action::OpenStoreLevel { game, map: row.stem.clone() };
        self.perform(action, false).map(|_| ()).map_err(|e| e.to_string())
    }

    /// The share a running conversion or Campaign Evolved import has done
    /// (`42%`, `…` with no measure yet), for the page's head and its
    /// tooltip; `None` while nothing converts.
    pub fn imports_share(&self) -> Option<String> {
        let share = |done: u64, total: u64| {
            (done * 100).checked_div(total).map_or_else(|| "\u{2026}".to_owned(), |p| format!("{}%", p.min(100)))
        };
        if let Some(far) = self.games_far() {
            return Some(far.share.map_or_else(|| "\u{2026}".to_owned(), |s| format!("{s}%")));
        }
        let job = self.campaign_evolved_import_latest().filter(|p| p["status"] == "running")?;
        Some(share(job["done"].as_u64().unwrap_or(0), job["total"].as_u64().unwrap_or(0)))
    }

    /// Whether a task of [`App::activity`] is a conversion the Games page
    /// shows: the install job a source converts on, or a Campaign Evolved
    /// import. The footer's activity element opens the page for it.
    pub fn imports_task(&self, task: &super::activity::Task) -> bool {
        task.key.starts_with("import:")
            || self
                .content_progress()
                .filter(|p| p.finished.is_none())
                .is_some_and(|p| task.job == Some(p.job))
    }

    /// The Games page is in front.
    pub fn imports_visible(&self) -> bool {
        self.front_page() == super::shell::Page::Link(super::shell::LinkPage::Games)
    }

    /// Bring the Games page to the front, on the first of `game`'s sources,
    /// opening it in the strip the first time, or, with `open` false, close
    /// it.
    pub fn imports_show(&mut self, open: bool, game: Option<StoreGame>) {
        if let Some(g) = game {
            self.imports_pick_game(g);
        }
        if open {
            self.open_link_page(super::shell::LinkPage::Games);
            self.imports_forget();
        } else {
            self.close_link_page(super::shell::LinkPage::Games);
        }
    }

    /// The levels shown are `game`'s.
    pub fn imports_pick_game(&mut self, game: StoreGame) {
        self.imports.tab = StoreGame::all().iter().position(|x| *x == game).unwrap_or(0);
        self.games_pick_store(game);
    }

    /// Whether the kind is one the Imports view converts.
    pub fn imports_kind(kind: Kind) -> bool {
        store_game(kind.game()).is_some()
    }
}

/// `ms` as `2026-12-11 14:03` in the local time zone.
pub fn stamp(ms: u64) -> String {
    let (y, m, d, h, min) = super::films::local_time(ms);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}")
}

#[cfg(test)]
#[path = "imports_tests.rs"]
mod tests;
