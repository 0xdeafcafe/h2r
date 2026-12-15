//! Game content (docs/apps/studio/game-setup.md, "Game content"): one
//! searchable list of what a game is played with. A row is a game type
//! (a retail type's script), a rules script (a built-in, an example or a
//! package's `rules` item), a saved game variant, a map variant (Forge) or
//! a film. Each row says where it comes from, what it sets, whether it
//! checks, and where it is used, and offers the actions that apply: Edit
//! script, Edit variants and Map setup open the game type page
//! ([`super::game_type`]) on that lens, Playtest starts it, and Open hands
//! a map variant to Forge and a film to the player.
//!
//! No toolkit here: `ui::game_setup::content_*` draws the page and
//! `game_content.*` (`api::game_setup`) reads and opens the same rows
//! through [`App::game_content_rows`] and [`App::game_content_open`].

use std::path::{Path, PathBuf};

use content::package::Kind as ItemKind;
use serde_json::{Value, json};
use variants::{GameType, portable};

use super::MapMode;
use super::game_type::Lens;
use super::game_variants::{self, VariantsEdit};
use crate::app::films;
use crate::app::forge_variants;
use crate::app::rules_edit;
use crate::app::App;
use crate::play::mode::Mode;

/// The page's address kind (`game-content:library`), for the frame that
/// hosts it as a tab.
pub const KIND: &str = "game-content";

/// Why Game content's pick has no inspector
/// ([`App::game_content_pick_hidden`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickHidden {
    /// Nothing matches the search and kind: the rows say so.
    NoResults,
    /// The kind shown is another: the pick is one of these.
    Kind(RowKind),
    /// The search leaves it out.
    Search,
}

/// What a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A retail game type's script.
    GameType,
    /// A rules script: a built-in, an example or a package's item.
    Script,
    /// A `.h2variant` of the game's `game-variants` folder.
    Variant,
    /// A Forge map variant: a package's `map-variant` item or a file the
    /// game saved.
    MapVariant,
    /// A recorded game.
    Film,
    /// A clip of a film: Theater's saved range (`films.clips.*`).
    Clip,
}

impl RowKind {
    pub const ALL: [Self; 6] = [Self::GameType, Self::Script, Self::Variant, Self::MapVariant, Self::Film, Self::Clip];

    /// The kind's word (`game_content.list {kind}`).
    pub fn word(self) -> &'static str {
        match self {
            Self::GameType => "game-type",
            Self::Script => "script",
            Self::Variant => "variant",
            Self::MapVariant => "map-variant",
            Self::Film => "film",
            Self::Clip => "clip",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GameType => "Game type",
            Self::Script => "Script",
            Self::Variant => "Game variant",
            Self::MapVariant => "Map variant",
            Self::Film => "Film",
            Self::Clip => "Clip",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.word() == word)
    }
}

/// What a row's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    /// The game type page on its Script lens.
    EditScript,
    /// The game type page on its Variants lens (a variant row opens its
    /// file there).
    EditVariants,
    /// The game type page on its Map setup lens (Firefight and Siege).
    MapSetup,
    /// Start it: a map mode's own test, else Launch on the open level.
    Playtest,
    /// A map variant in Forge, a film or a clip in the player.
    Open,
}

impl RowAction {
    pub const ALL: [Self; 5] = [Self::EditScript, Self::EditVariants, Self::MapSetup, Self::Playtest, Self::Open];

    /// The action's word (`game_content.open {action}`).
    pub fn word(self) -> &'static str {
        match self {
            Self::EditScript => "edit-script",
            Self::EditVariants => "edit-variants",
            Self::MapSetup => "map-setup",
            Self::Playtest => "playtest",
            Self::Open => "open",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::EditScript => "Edit script",
            Self::EditVariants => "Edit variants",
            Self::MapSetup => "Map setup",
            Self::Playtest => "Playtest",
            Self::Open => "Open",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.word() == word)
    }

    /// The game type page's lens it opens, for the three that open one.
    pub fn lens(self) -> Option<Lens> {
        match self {
            Self::EditScript => Some(Lens::Script),
            Self::EditVariants => Some(Lens::Variants),
            Self::MapSetup => Some(Lens::MapSetup),
            Self::Playtest | Self::Open => None,
        }
    }
}

/// One row of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Stable across reads: a play mode's id for a starter or a saved
    /// variant (`type:slayer`, `script:siege`, `firefight`,
    /// `variant:<path>`), an asset id for a package item or a saved map
    /// variant (`item:<package>:<n>`, `forge:<map>:<file>`), and
    /// `film:<path>` for a film, `clip:<from>-<to>:<film>` for a clip.
    pub id: String,
    pub kind: RowKind,
    pub title: String,
    /// Where it comes from: built in, an example, a package, the
    /// `game-variants` folder, the game's saves, the films folder.
    pub source: String,
    /// What it sets, one line.
    pub settings: String,
    /// What its check found, one line; `ok` is false when it fails.
    pub checks: String,
    pub ok: bool,
    /// Where it is used, one line.
    pub usage: String,
    /// The game type its script and variants belong to: a starter's label
    /// (`Slayer (built in)`) or a script item's asset id. The key the game
    /// type page is opened on.
    pub game_type: Option<String>,
    /// The map mode it is authored as, for Firefight and Siege.
    pub map_mode: Option<MapMode>,
    pub actions: Vec<RowAction>,
    /// What Launch is given to play it: a script key, a game type key, a
    /// `.rules` or a `.h2variant` path.
    pub plays: Option<String>,
    /// The file it is: a saved variant, a script item's source, a film.
    pub path: Option<PathBuf>,
}

impl Row {
    /// Every word of `query` is in its title, kind, source or settings.
    pub fn matches(&self, query: &str) -> bool {
        let hay = format!("{} {} {} {}", self.title, self.kind.label(), self.source, self.settings).to_lowercase();
        query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind.word(),
            "title": self.title,
            "source": self.source,
            "settings": self.settings,
            "checks": self.checks,
            "ok": self.ok,
            "usage": self.usage,
            "game_type": self.game_type,
            "map_mode": self.map_mode.map(MapMode::word),
            "actions": self.actions.iter().map(|a| a.word()).collect::<Vec<_>>(),
        })
    }
}

/// A clip's row id and page key: its range, then its film's file (its
/// film id when the file is gone), `clip:<from>-<to>:<film>`
/// ([`crate::app::App::open_page`]).
pub fn clip_id(c: &films::ClipRow) -> String {
    let film = c.film_path.as_ref().map_or_else(|| c.clip.film.clone(), |p| p.display().to_string());
    format!("clip:{}-{}:{film}", c.clip.from_tick, c.clip.to_tick)
}

/// A `.h2variant` of the `game-variants` folder, read.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedVariant {
    pub name: String,
    pub path: PathBuf,
    pub game_type: GameType,
    /// The script its record names, by hash prefix; `None` for a variant
    /// that plays its own game type.
    pub script: Option<[u8; 8]>,
    /// What the reader found wrong with the record.
    pub problems: usize,
}

/// The saved variants of `data`'s `game-variants` folder, by name. A file
/// that does not read is left out, as the page's own list leaves it.
pub fn saved_variants(data: &Path) -> Vec<SavedVariant> {
    let dir = data.join(game_variants::DIR);
    let Ok(read) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<SavedVariant> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == portable::EXTENSION))
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let (v, problems) = portable::import(&text).ok()?;
            let s = v.ext().script;
            let script = (s.mode == variants::ext::Mode::Rules).then_some(s.prefix);
            Some(SavedVariant { name: v.name(), game_type: v.game_type(), script, problems: problems.len(), path })
        })
        .collect();
    out.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    out
}

/// The id of the row of the starter a map mode plays (`firefight`,
/// `script:siege`).
pub fn mode_row(mode: MapMode) -> String {
    Mode::catalogue()
        .into_iter()
        .find(|e| MapMode::of(&e.label.to_ascii_lowercase()) == Some(mode))
        .map_or_else(|| mode.word().to_owned(), |e| e.mode.id())
}

/// The starter label of the retail game type's script that plays `ty`.
pub fn retail_starter(ty: GameType) -> Option<String> {
    Mode::for_game_type(&ty.label()).and_then(|m| m.starter())
}

/// "4 options · 2 event handlers": what a script's source declares.
fn script_counts(src: &str) -> String {
    let count = |prefix: &str| src.lines().filter(|l| l.trim_start().starts_with(prefix)).count();
    format!("{} options \u{b7} {} event handlers", count("option "), count("on "))
}

fn saved_line(n: usize) -> String {
    match n {
        0 => "No saved variants".into(),
        1 => "1 saved variant".into(),
        n => format!("{n} saved variants"),
    }
}

fn entries_line(n: usize, open: bool) -> String {
    match (open, n) {
        (false, _) => "no playlist file open".into(),
        (true, 0) => "in no playlist entry".into(),
        (true, 1) => "in 1 playlist entry".into(),
        (true, n) => format!("in {n} playlist entries"),
    }
}

/// A rules script that is a package's item.
struct ScriptItem {
    id: String,
    title: String,
    package: String,
    path: Option<PathBuf>,
    text: Option<String>,
    prefix: Option<[u8; 8]>,
}

impl App {
    /// The open playlist file's entries as `(variant name, game type)`, in
    /// the playlists that are in use; `None` with no file open.
    fn content_entries(&self) -> Option<Vec<(String, GameType)>> {
        let hoppers = self.hoppers.hoppers()?;
        Some(
            hoppers
                .iter()
                .filter(|h| !hopper_edit::model::is_unused(h))
                .flat_map(|h| h.records.iter())
                .filter_map(|r| r.variant.as_ref())
                .map(|v| (v.name.trim().to_owned(), GameType::from_engine(v.engine as i32)))
                .collect(),
        )
    }

    /// Every row of the page, read now: the game types and scripts, the
    /// saved game variants, the map variants and the films, each group in
    /// order of title. The films come once their folder's scan (started
    /// here when none has run) is done.
    pub fn game_content_rows(&mut self) -> Vec<Row> {
        if !self.films.scanned && !self.films.scanning() {
            let root = self.data_root();
            self.films.rescan(&root);
        }
        let data = self.data_root();
        let entries = self.content_entries();
        let open = entries.is_some();
        let entries = entries.unwrap_or_default();
        let saved = saved_variants(&data);
        let set = self.package_set();

        // The packages' scripts, read and built once.
        let mut items: Vec<ScriptItem> = Vec::new();
        for entry in &set.on {
            let id = entry.loaded.package.name();
            let dir = set.listed.iter().find(|l| l.id == id).and_then(|l| l.dir.as_deref());
            for (n, item) in entry.loaded.package.manifest.items.iter().enumerate() {
                if !matches!(item.kind, ItemKind::Rules | ItemKind::Variant) {
                    continue;
                }
                let Some(source) = item.source.as_deref() else { continue };
                // A wave set builds into the map and has no editor.
                if source.ends_with(".firefight.json") {
                    continue;
                }
                let path = dir.map(|d| Path::new(d).join(source));
                let text = path.as_deref().and_then(|p| std::fs::read_to_string(p).ok());
                let prefix = text.as_deref().and_then(|t| rules::compile(t).ok()).map(|ir| rules_edit::script_prefix(&ir));
                let file = source.rsplit('/').next().unwrap_or(source);
                items.push(ScriptItem {
                    id: format!("item:{id}:{n}"),
                    title: file.split('.').next().unwrap_or(file).to_owned(),
                    package: id.to_string(),
                    path,
                    text,
                    prefix,
                });
            }
        }

        // The game type a saved variant belongs to.
        let owner = |v: &SavedVariant| -> Option<String> {
            match v.script {
                Some(p) => rules_edit::starter_of(p).or_else(|| items.iter().find(|s| s.prefix == Some(p)).map(|s| s.id.clone())),
                None => retail_starter(v.game_type),
            }
        };
        let owners: Vec<Option<String>> = saved.iter().map(&owner).collect();
        // Saved variants and playlist entries of a game type.
        let usage = |key: Option<&str>, retail: Option<GameType>| -> String {
            let mine: Vec<&SavedVariant> =
                saved.iter().zip(&owners).filter(|(_, o)| key.is_some() && o.as_deref() == key).map(|(v, _)| v).collect();
            let used = entries
                .iter()
                .filter(|(name, ty)| retail == Some(*ty) || mine.iter().any(|v| v.name.eq_ignore_ascii_case(name)))
                .count();
            format!("{} \u{b7} {}", saved_line(mine.len()), entries_line(used, open))
        };

        let mut rows = Vec::new();
        for e in Mode::catalogue().into_iter().filter(|e| e.mode != Mode::Default) {
            let starter = e.mode.starter().and_then(|s| rules_edit::find_starter(&s));
            let key = starter.as_ref().map(|(label, _)| label.clone());
            let retail = starter.as_ref().and_then(|(label, _)| super::game_type::retail_of(label));
            let map_mode = MapMode::of(&e.label.to_ascii_lowercase());
            let (settings, checks, ok) = match &starter {
                Some((label, src)) => match rules_edit::starter_prefix(label) {
                    Some(_) => (script_counts(src), "Builds".to_owned(), true),
                    None => (script_counts(src), "Does not build: open it to see Problems".to_owned(), false),
                },
                None => ("Played by the engine".to_owned(), "No script to check".to_owned(), true),
            };
            let source = match (&e.mode, &key) {
                (_, Some(label)) if label.ends_with("(example)") => "Example",
                (Mode::GameType(_), _) => "Built in: retail game type",
                _ => "Built in",
            };
            let mut actions = Vec::new();
            if key.is_some() {
                actions.extend([RowAction::EditScript, RowAction::EditVariants]);
            }
            if map_mode.is_some() {
                actions.push(RowAction::MapSetup);
            }
            actions.push(RowAction::Playtest);
            let plays = match &e.mode {
                Mode::GameType(k) | Mode::Script(k) => Some(k.clone()),
                Mode::Firefight => Some("firefight".to_owned()),
                _ => None,
            };
            rows.push(Row {
                id: e.mode.id(),
                kind: if matches!(e.mode, Mode::GameType(_)) { RowKind::GameType } else { RowKind::Script },
                title: e.label.clone(),
                source: source.to_owned(),
                settings,
                checks,
                ok,
                usage: usage(key.as_deref(), retail),
                game_type: key,
                map_mode,
                actions,
                plays,
                path: None,
            });
        }
        let mut scripts: Vec<Row> = items
            .iter()
            .map(|s| {
                let (checks, ok) = match (&s.text, s.prefix) {
                    (None, _) => ("The source file does not read".to_owned(), false),
                    (Some(_), Some(_)) => ("Builds".to_owned(), true),
                    (Some(_), None) => ("Does not build: open it to see Problems".to_owned(), false),
                };
                Row {
                    id: s.id.clone(),
                    kind: RowKind::Script,
                    title: s.title.clone(),
                    source: format!("Package {}", s.package),
                    settings: s.text.as_deref().map_or_else(String::new, script_counts),
                    checks,
                    ok,
                    usage: usage(Some(s.id.as_str()), None),
                    game_type: Some(s.id.clone()),
                    map_mode: None,
                    actions: vec![RowAction::EditScript, RowAction::EditVariants, RowAction::Playtest],
                    plays: s.path.as_ref().map(|p| p.display().to_string()),
                    path: s.path.clone(),
                }
            })
            .collect();
        scripts.sort_by_cached_key(|r| r.title.to_lowercase());
        rows.extend(scripts);
        for (v, owner) in saved.iter().zip(owners) {
            let settings = match v.script {
                None => format!("{} \u{b7} no script", v.game_type.label()),
                Some(p) => match rules_edit::starter_of(p) {
                    Some(label) => format!("Script: {}", label.split(" (").next().unwrap_or(&label)),
                    None => match items.iter().find(|s| s.prefix == Some(p)) {
                        Some(s) => format!("Script: {} (package {})", s.title, s.package),
                        None => format!("Custom script {}", rules_edit::hex_prefix(p)),
                    },
                },
            };
            let (checks, ok) = match v.problems {
                0 => ("Reads".to_owned(), true),
                1 => ("1 setting the game would correct".to_owned(), false),
                n => (format!("{n} settings the game would correct"), false),
            };
            let used = entries.iter().filter(|(name, _)| v.name.eq_ignore_ascii_case(name)).count();
            let mut actions = vec![RowAction::EditVariants];
            if owner.is_some() {
                actions.push(RowAction::EditScript);
            }
            actions.push(RowAction::Playtest);
            rows.push(Row {
                id: Mode::Variant(v.path.clone()).id(),
                kind: RowKind::Variant,
                title: v.name.clone(),
                source: format!("{} folder", game_variants::DIR),
                settings,
                checks,
                ok,
                usage: entries_line(used, open),
                game_type: owner,
                map_mode: None,
                actions,
                plays: Some(v.path.display().to_string()),
                path: Some(v.path.clone()),
            });
        }
        for p in forge_variants::packaged(&set) {
            rows.push(Row {
                id: p.asset.clone(),
                kind: RowKind::MapVariant,
                title: if p.doc.title.trim().is_empty() { p.file.clone() } else { p.doc.title.clone() },
                source: format!("Package {}", p.package),
                settings: format!("{} edits{}", p.doc.ops.len(), if p.doc.waves.is_some() { " \u{b7} waves" } else { "" }),
                checks: "Reads".to_owned(),
                ok: true,
                usage: String::new(),
                game_type: None,
                map_mode: None,
                actions: vec![RowAction::Open],
                plays: None,
                path: p.path.clone(),
            });
        }
        for s in forge_variants::stored(&data).unwrap_or_default().into_iter().filter(|s| s.saved) {
            rows.push(Row {
                id: forge_variants::asset_id(&s.map, &s.file),
                kind: RowKind::MapVariant,
                title: s.name.clone(),
                source: "Saved in the game".to_owned(),
                settings: format!("On {}", films::title_words(&s.map)),
                checks: "Reads".to_owned(),
                ok: true,
                usage: String::new(),
                game_type: None,
                map_mode: None,
                actions: vec![RowAction::Open],
                plays: None,
                path: None,
            });
        }
        for f in &self.films.films {
            let what = f.game_type.clone().unwrap_or_else(|| f.variant.clone());
            let (checks, ok) = match f.retired.as_ref().or(f.problem.as_ref()) {
                Some(why) => (why.clone(), false),
                None => ("Replays".to_owned(), true),
            };
            rows.push(Row {
                id: format!("{}:{}", films::FILM, f.path.display()),
                kind: RowKind::Film,
                title: format!("{what} on {}", f.map_title(None)),
                source: "Films".to_owned(),
                settings: format!("{} \u{b7} {}", films::clock(f.seconds()), films::date_line(f.started_ms)),
                checks,
                ok,
                usage: match f.players.len() {
                    1 => "1 player".to_owned(),
                    n => format!("{n} players"),
                },
                game_type: None,
                map_mode: None,
                actions: vec![RowAction::Open],
                plays: None,
                path: Some(f.path.clone()),
            });
        }
        for c in &self.films.clips {
            let (checks, ok) = match &c.problem {
                Some(why) => (why.clone(), false),
                None => ("Replays".to_owned(), true),
            };
            rows.push(Row {
                id: clip_id(c),
                kind: RowKind::Clip,
                title: c.title(),
                source: "Theater's clips".to_owned(),
                settings: format!("{} \u{b7} {}", films::clock(c.seconds()), films::title_words(&c.map)),
                checks,
                ok,
                usage: String::new(),
                game_type: None,
                map_mode: None,
                actions: vec![RowAction::Open],
                plays: None,
                path: c.film_path.clone(),
            });
        }
        rows
    }

    /// The rows the page draws: [`Self::game_content_rows`] kept between
    /// frames, read again after a save, a refresh, or when the films'
    /// scan finishes.
    pub fn game_content_cached(&mut self) -> &[Row] {
        let scanned = self.films.scanned;
        if self.game_setup.rows.as_ref().is_none_or(|(s, _)| *s != scanned) {
            let rows = self.game_content_rows();
            self.game_setup.rows = Some((self.films.scanned, rows));
        }
        &self.game_setup.rows.as_ref().expect("just read").1
    }

    /// The rows Game content shows now: [`Self::game_content_cached`]
    /// with its kind and search applied.
    pub fn game_content_shown(&mut self) -> Vec<Row> {
        let kind = self.game_setup.content_kind;
        let query = self.game_setup.content_query.clone();
        self.game_content_cached()
            .iter()
            .filter(|r| kind.is_none_or(|k| r.kind == k) && r.matches(&query))
            .cloned()
            .collect()
    }

    /// The row the inspector shows: the pick while it is among the rows
    /// shown. A pick the kind or the search hides has no inspector, so no
    /// action runs on a row out of sight; it comes back with the row.
    pub fn game_content_selected(&mut self) -> Option<Row> {
        let pick = self.game_setup.content_pick.clone()?;
        self.game_content_shown().into_iter().find(|r| r.id == pick)
    }

    /// Why the pick is not in the inspector, when it is not
    /// (`ui::game_setup::content_detail`): no result at all (the rows'
    /// own empty line says so, the inspector adds nothing), its kind left
    /// out by the kind shown, or the search. `None` while it is shown, or
    /// with no pick or a pick no longer listed.
    pub fn game_content_pick_hidden(&mut self) -> Option<PickHidden> {
        let pick = self.game_setup.content_pick.clone()?;
        let shown = self.game_content_shown();
        if shown.iter().any(|r| r.id == pick) {
            return None;
        }
        if shown.is_empty() {
            return Some(PickHidden::NoResults);
        }
        let kind = self.game_setup.content_kind;
        let row = self.game_content_cached().iter().find(|r| r.id == pick)?.kind;
        Some(match kind {
            Some(k) if k != row => PickHidden::Kind(row),
            _ => PickHidden::Search,
        })
    }

    /// How many rows the search matches, of every row: Game content's
    /// "3 of 82 match" (`None` with no search).
    pub fn game_content_matches(&mut self) -> Option<(usize, usize)> {
        let query = self.game_setup.content_query.clone();
        if query.trim().is_empty() {
            return None;
        }
        let rows = self.game_content_cached();
        Some((rows.iter().filter(|r| r.matches(&query)).count(), rows.len()))
    }

    /// Why `act` cannot run on `row` now, in words; `None` when it can. A
    /// changed script or variant is no refusal: opening another asks
    /// Save, Discard or Cancel first.
    pub fn game_content_refusal(&mut self, row: &Row, act: RowAction) -> Option<String> {
        if !row.actions.contains(&act) {
            return Some(format!("{} has no {}", row.title, act.label()));
        }
        match act {
            RowAction::Playtest => match row.map_mode {
                Some(mode) => self.map_mode_blocker().map(|why| format!("{}: {why}", mode.label())),
                None => (!self.session.is_open()).then(|| "Open a level first: the game plays it there".to_owned()),
            },
            RowAction::EditScript | RowAction::EditVariants | RowAction::MapSetup | RowAction::Open => None,
        }
    }

    /// What an editing action on `row` would put in place of unsaved
    /// work: the script (a different game type over a changed script) or
    /// the variant (a saved variant over a changed one). `game_content.open`
    /// refuses then unless `discard`; the page asks.
    pub fn game_content_replaces(&self, row: &Row, act: RowAction) -> Option<&'static str> {
        act.lens()?;
        let other_type = row.game_type.is_some() && row.game_type != self.game_type_key();
        if other_type && self.rules.busy() {
            return Some("the open script has unsaved edits");
        }
        (act == RowAction::EditVariants && row.kind == RowKind::Variant && self.game_setup.variants.dirty())
            .then_some("the open game variant has unsaved edits")
    }

    /// Run `act` on the row `id` (`game_content.open`); answers what
    /// happened, in words. A script or variant with unsaved edits is
    /// replaced only after Save, Discard or Cancel, or at once with
    /// `discard`.
    pub fn game_content_open(&mut self, id: &str, act: RowAction, discard: bool) -> Result<String, String> {
        let rows = self.game_content_rows();
        let row = rows.iter().find(|r| r.id == id).cloned().ok_or_else(|| format!("no row {id}: game_content.list lists them"))?;
        if let Some(why) = self.game_content_refusal(&row, act) {
            return Err(why);
        }
        self.game_setup.content_pick = Some(row.id.clone());
        match act {
            RowAction::EditScript | RowAction::EditVariants | RowAction::MapSetup => {
                let lens = act.lens().expect("an editing action has a lens");
                let mut waits = false;
                match &row.game_type {
                    Some(key) => {
                        // A script item opens from its own file.
                        let file = rows.iter().find(|r| &r.id == key).and_then(|r| r.path.clone());
                        waits |= !self.game_type_open(key, file.as_deref(), lens, discard)?;
                    }
                    // A variant whose script this editor does not have:
                    // the Game variants page edits it on its own.
                    None => self.show_variants_page(),
                }
                let variant = (act == RowAction::EditVariants && row.kind == RowKind::Variant)
                    .then(|| row.path.clone())
                    .flatten();
                if waits && let Some(held) = &mut self.game_setup.game_type.held {
                    // The script asks first: the variant waits with the
                    // rest of the request, and opens once it goes through.
                    held.variant = variant;
                } else if let Some(path) = variant {
                    let edit = VariantsEdit::File(path);
                    if discard {
                        self.variants_apply_now(edit)?;
                    } else {
                        self.variants_apply(edit)?;
                        waits |= self.game_setup.variants.pending.is_some();
                    }
                }
                Ok(if waits {
                    format!("{}: {} waits on Save, Discard or Cancel", row.title, act.label())
                } else {
                    format!("{}: {}", row.title, act.label())
                })
            }
            RowAction::Playtest => match row.map_mode {
                Some(mode) => self.playtest_map_mode(mode),
                None => {
                    let plays = row.plays.as_deref().ok_or_else(|| format!("{} cannot be played", row.title))?;
                    crate::api::game_link::launch_variant(self, Some(plays)).map_err(|e| e.message)?;
                    Ok(format!("started {}", row.title))
                }
            },
            // A row's id is its key: the one resolver opens a film or a
            // clip on the Captures page and a map variant in Forge.
            RowAction::Open => {
                self.open_page(&row.id)?;
                Ok(match row.kind {
                    RowKind::MapVariant => format!("opened {} in Forge", row.title),
                    _ => format!("opened {}", row.title),
                })
            }
        }
    }

    /// The Game variants page of Game setup, for a variant with no game
    /// type here.
    fn show_variants_page(&mut self) {
        if let Err(why) = self.open_page("game-variants") {
            self.error(why);
        }
    }

    /// The page as `game_content.list` states it: the rows that match
    /// `query` and `kind`, the selected row and the map mode it was opened
    /// for.
    pub fn game_content_json(&mut self, query: &str, kind: Option<RowKind>) -> Value {
        let rows: Vec<Value> = self
            .game_content_rows()
            .iter()
            .filter(|r| kind.is_none_or(|k| r.kind == k) && r.matches(query))
            .map(Row::json)
            .collect();
        json!({
            "shown": self.game_setup.hub,
            "pick": self.game_setup.content_pick,
            "focus": self.game_setup.hub_focus.map(MapMode::word),
            "rows": rows,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_actions_read_back_from_their_words() {
        for k in RowKind::ALL {
            assert_eq!(RowKind::of(k.word()), Some(k));
        }
        for a in RowAction::ALL {
            assert_eq!(RowAction::of(a.word()), Some(a));
        }
        assert_eq!(RowAction::MapSetup.lens(), Some(Lens::MapSetup));
        assert_eq!(RowAction::Open.lens(), None);
    }

    #[test]
    fn the_starters_list_with_their_actions_and_firefight_has_a_map_setup() {
        let mut app = App::new();
        let rows = app.game_content_rows();
        let ff = rows.iter().find(|r| r.id == "firefight").expect("Firefight is listed");
        assert_eq!(ff.map_mode, Some(MapMode::Firefight));
        assert_eq!(ff.game_type.as_deref(), Some("Firefight (built in)"));
        assert!(ff.actions.contains(&RowAction::MapSetup) && ff.actions.contains(&RowAction::EditScript));
        assert!(rows.iter().any(|r| r.kind == RowKind::GameType));
        assert!(ff.matches("fire"), "{ff:?}");
        assert!(!ff.matches("fire nothing-like-it"));
    }
}
