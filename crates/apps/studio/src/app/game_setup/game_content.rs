//! Game content (docs/apps/studio/game-setup.md, "Game content"): the game
//! types, one row per `.rules` file. A game type is one file, its rules and
//! its presets (docs/formats/rules/rules-presets.md): the built-in and
//! example scripts (`Mode::catalogue`'s starters) and the packages' `rules`
//! and `variant` items. A row says where it comes from, how many presets
//! and handlers it has, whether it builds and which playlist entries name
//! one of its presets, and offers Open (the game type page), Playtest,
//! Map setup (Firefight and Siege) and Reveal file.
//!
//! In the browser nothing plays a script and no folder shows its file: those
//! two are h2studio's.
//!
//! Films and clips live in Captures and map variants in Forge: they are no
//! rows here.
//!
//! No toolkit here: `ui::screens::game_content` draws the page and
//! `game_content.*` (`api::game_setup`) reads and opens the same rows
//! through [`App::game_content_rows`] and [`App::game_content_open`].

use std::path::PathBuf;

use content::package::Kind as ItemKind;
use rules::types::Type;
use serde_json::{Value, json};

use super::MapMode;
use super::game_type::Lens;
use super::presets::PresetEdit;
use crate::app::App;
use crate::app::rules_edit;
use crate::play::mode::Mode;

/// The page's address kind (`game-content`), for the frame that hosts it
/// as a tab.
pub const KIND: &str = "game-content";

/// Where a game type's file comes from: the page's filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// One of the engine's own scripts.
    BuiltIn,
    /// One of the examples that ship with the editor.
    Example,
    /// A package's `rules` or `variant` item.
    Package,
}

impl Origin {
    pub const ALL: [Self; 3] = [Self::BuiltIn, Self::Example, Self::Package];

    /// The filter's word (`game_content.list {origin}`).
    pub fn word(self) -> &'static str {
        match self {
            Self::BuiltIn => "built-in",
            Self::Example => "example",
            Self::Package => "package",
        }
    }

    /// The filter chip's words.
    pub fn plural(self) -> &'static str {
        match self {
            Self::BuiltIn => "Built in",
            Self::Example => "Examples",
            Self::Package => "Packages",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.word() == word)
    }
}

/// What a row's buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    /// The game type page (on its Rules lens, or the lens asked for).
    Open,
    /// Start it: a map mode's own test, else Launch on the open level.
    Playtest,
    /// The game type page on its Map setup lens (Firefight and Siege).
    MapSetup,
    /// Show the file in the Finder (a package's item).
    Reveal,
}

impl RowAction {
    pub const ALL: [Self; 4] = [Self::Open, Self::Playtest, Self::MapSetup, Self::Reveal];

    /// The action's word (`game_content.open {action}`).
    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Playtest => "playtest",
            Self::MapSetup => "map-setup",
            Self::Reveal => "reveal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Playtest => "Playtest",
            Self::MapSetup => "Map setup",
            Self::Reveal => "Reveal file",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.word() == word)
    }
}

/// One game type: one `.rules` file.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Stable across reads: a play mode's id for a starter (`type:slayer`,
    /// `script:siege`, `firefight`), a package item's asset id
    /// (`item:<package>:<n>`).
    pub id: String,
    pub title: String,
    pub origin: Origin,
    /// "Built in", "Example", "Package <id>".
    pub source: String,
    /// Its presets, by name, in the file's order.
    pub presets: Vec<String>,
    /// What it is, in a line: the script's own `about "..."`, else what its
    /// type is ([`says`]). Never empty.
    pub about: String,
    /// The type it says it is; `None` for a script that names none we know.
    pub kind: Option<Type>,
    /// The kind whose weapons and vehicles it plays with, one of the seven
    /// retail ones (`rules::ir::Header::item_kind`).
    pub items: Type,
    /// Its `on` handlers.
    pub handlers: usize,
    /// Whether it builds.
    pub ok: bool,
    /// "Builds", or the first problem with its line.
    pub checks: String,
    /// The playlist entries naming one of its presets: "Rumble Pit entry 3".
    pub used_by: Vec<String>,
    /// The key the game type page opens it on: a starter's label
    /// (`Slayer (built in)`) or the item's asset id.
    pub game_type: String,
    /// The map mode it is authored as, for Firefight and Siege.
    pub map_mode: Option<MapMode>,
    pub actions: Vec<RowAction>,
    /// What Launch is given to play it: a script key, a game type key or
    /// a `.rules` path.
    pub plays: Option<String>,
    /// A package item's file.
    pub path: Option<PathBuf>,
}

impl Row {
    /// Every word of `query` is in its title, source or presets' names.
    pub fn matches(&self, query: &str) -> bool {
        let hay = format!("{} {} {}", self.title, self.source, self.presets.join(" ")).to_lowercase();
        query.split_whitespace().all(|w| hay.contains(&w.to_lowercase()))
    }

    /// "3 presets", "1 preset", "No presets".
    pub fn presets_text(&self) -> String {
        match self.presets.len() {
            0 => "No presets".into(),
            1 => "1 preset".into(),
            n => format!("{n} presets"),
        }
    }

    /// "4 handlers", "1 handler", "None".
    pub fn handlers_text(&self) -> String {
        match self.handlers {
            0 => "None".into(),
            1 => "1 handler".into(),
            n => format!("{n} handlers"),
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "origin": self.origin.word(),
            "source": self.source,
            "presets": self.presets,
            "about": self.about,
            "type": self.kind.map(Type::name),
            "handlers": self.handlers,
            "ok": self.ok,
            "checks": self.checks,
            "used_by": self.used_by,
            "game_type": self.game_type,
            "map_mode": self.map_mode.map(MapMode::word),
            "actions": self.actions.iter().map(|a| a.word()).collect::<Vec<_>>(),
        })
    }
}

/// The id of the row of the starter a map mode plays (`firefight`,
/// `script:siege`).
pub fn mode_row(mode: MapMode) -> String {
    Mode::catalogue()
        .into_iter()
        .find(|e| MapMode::of(&e.label.to_ascii_lowercase()) == Some(mode))
        .map_or_else(|| mode.word().to_owned(), |e| e.mode.id())
}

/// What a type is, for one of its scripts that does not say. `name` is the
/// script's: two of ours are games of their own on Slayer's engine.
fn says(name: &str, kind: Option<Type>) -> &'static str {
    match (name, kind) {
        ("Infection", _) => "Zombies with swords against everyone else. Whoever a zombie kills joins them, until no human is left or the time runs out.",
        ("Bounce Hunt", _) => "A point for each superbounce, and three for the first one on a spot. Low gravity is an option.",
        (_, Some(Type::Slayer)) => "A point for each kill. First to the score limit wins, alone or in teams.",
        (_, Some(Type::Ctf)) => "Take the other team's flag from its base and carry it back to your own.",
        (_, Some(Type::Assault)) => "Carry the bomb into the other team's base, arm it and guard it until it goes off.",
        (_, Some(Type::Oddball)) => "Hold the ball: the longer you or your team have it, the higher the score.",
        (_, Some(Type::Koth)) => "Hold the hill: time counts while nobody else is standing in it.",
        (_, Some(Type::Juggernaut)) => "One player is the Juggernaut and scores for kills. Kill them and you take their place.",
        (_, Some(Type::Territories)) => "Teams hold places on the map, and each one they own counts towards the score.",
        (_, Some(Type::Party)) => "A party game with rules of its own.",
        (_, Some(Type::Firefight)) => "Fight off waves of enemies together, each harder than the last.",
        (_, Some(Type::Siege)) => "Attackers take the map's territories, then the defenders' flag stand.",
        (_, Some(Type::Incursion)) => "An expedition whose next stretch is built as you travel.",
        (_, None) => "A script that does not say what type of game it is.",
    }
}

/// The type a script that does not build names on its `word` line, `type`
/// or `uses`.
fn type_line(src: &str, word: &str) -> Option<Type> {
    src.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        (words.next()? == word).then(|| words.next().and_then(Type::named)).flatten()
    })
}

/// A game type in the list of the kind whose weapons and vehicles it plays
/// with ([`App::game_types_by_kind`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The kind, as the engine index a `forge_doc::games::GameSet` holds.
    pub engine: i32,
    pub title: String,
    /// "Built in", "Example", "Package <id>".
    pub source: String,
    /// What opens it (`Action::OpenPage`).
    pub page: String,
}

/// What a file's text gives a row.
struct Said {
    presets: Vec<String>,
    about: String,
    kind: Option<Type>,
    items: Type,
    handlers: usize,
    ok: bool,
    checks: String,
}

fn read(name: &str, src: &str) -> Said {
    let c = rules::lang::diagnose(src);
    let presets = c.presets.iter().map(|p| p.name.clone()).collect();
    let handlers = src.lines().filter(|l| l.trim_start().starts_with("on ")).count();
    let (ok, checks) = match (&c.ir, c.errors().next()) {
        (Some(_), _) => (true, "Builds".to_owned()),
        (None, Some(d)) => (false, format!("line {}: {}", d.pos.line, d.message)),
        (None, None) => (false, "Does not build".to_owned()),
    };
    let kind = c.ir.as_ref().map(|ir| ir.header.game_type).or_else(|| type_line(src, "type"));
    // A script that does not build is listed where its lines say it goes.
    let items = c.ir.as_ref().map_or_else(
        || kind.filter(|ty| ty.is_retail()).or_else(|| type_line(src, "uses")).unwrap_or(Type::Slayer),
        |ir| ir.header.item_kind(),
    );
    let about = c.ir.as_ref().map(|ir| ir.header.about.trim().to_owned()).filter(|a| !a.is_empty());
    Said { presets, about: about.unwrap_or_else(|| says(name, kind).to_owned()), kind, items, handlers, ok, checks }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Saved skull sets and campaigns change on a write, or when the
    /// browser receives a new package set.
    pub(crate) fn game_collections_revision(&self) -> u64 {
        let written = self.game_setup.written;
        #[cfg(not(feature = "native"))]
        let written = written.wrapping_add(self.package_sets.rev());
        written
    }

    /// The open playlist file's entries as `(where, variant name)`, in the
    /// playlists that are in use: "Rumble Pit entry 3".
    fn content_entries(&self) -> Vec<(String, String)> {
        let Some(hoppers) = self.hoppers.hoppers() else { return Vec::new() };
        hoppers
            .iter()
            .enumerate()
            .filter(|(_, h)| !hopper_edit::model::is_unused(h))
            .flat_map(|(i, h)| {
                let title = [&h.title, &h.name].into_iter().find(|t| !t.is_empty()).cloned().unwrap_or_else(|| format!("Playlist {}", i + 1));
                h.records
                    .iter()
                    .enumerate()
                    .filter_map(move |(n, r)| r.variant.as_ref().map(|v| (format!("{title} entry {}", n + 1), v.name.trim().to_owned())))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Every game type, read now: the built-ins and examples in the
    /// catalogue's order, then the packages' by title.
    pub fn game_content_rows(&mut self) -> Vec<Row> {
        let entries = self.content_entries();
        let used = |presets: &[String]| -> Vec<String> {
            entries.iter().filter(|(_, name)| presets.iter().any(|p| p.eq_ignore_ascii_case(name))).map(|(at, _)| at.clone()).collect()
        };
        let mut rows = Vec::new();
        // A game type is a file: an engine game with no script is none.
        let starters: Vec<_> = Mode::catalogue()
            .into_iter()
            .filter(|e| e.mode != Mode::Default)
            .filter_map(|e| e.mode.starter().and_then(|s| rules_edit::find_starter(&s)).map(|(label, src)| (e, label, src)))
            .collect();
        let titles: Vec<String> = starters.iter().map(|(e, _, _)| e.label.clone()).collect();
        for (e, label, src) in starters {
            // A built-in preset listed as a game of its own (Duel is one of
            // Slayer's) is not a file: its file's row lists it.
            if let Some(name) = rules_edit::declared_name(src)
                && name != e.label
                && titles.contains(&name)
            {
                continue;
            }
            let map_mode = MapMode::of(&e.label.to_ascii_lowercase());
            let Said { presets, about, kind, items, handlers, ok, checks } = read(&e.label, src);
            let origin = if label.ends_with("(example)") { Origin::Example } else { Origin::BuiltIn };
            let mut actions = vec![RowAction::Open, RowAction::Playtest];
            if map_mode.is_some() {
                actions.push(RowAction::MapSetup);
            }
            let plays = match &e.mode {
                Mode::GameType(k) | Mode::Script(k) => Some(k.clone()),
                Mode::Firefight => Some("firefight".to_owned()),
                _ => None,
            };
            rows.push(Row {
                id: e.mode.id(),
                title: e.label.clone(),
                origin,
                source: if origin == Origin::Example { "Example".into() } else { "Built in".into() },
                used_by: used(&presets),
                presets,
                about,
                kind,
                items,
                handlers,
                ok,
                checks,
                game_type: label,
                map_mode,
                actions,
                plays,
                path: None,
            });
        }
        let set = self.package_set();
        let mut items = Vec::new();
        for entry in &set.on {
            // A baked package's game types are the built-ins listed above.
            let ::workspace::Origin::Local(dir) = &entry.origin else { continue };
            let id = entry.loaded.package.name();
            for (n, item) in entry.loaded.package.manifest.items.iter().enumerate() {
                if !matches!(item.kind, ItemKind::Rules | ItemKind::Variant) {
                    continue;
                }
                let Some(source) = item.source.as_deref() else { continue };
                // A wave set builds into the map, and a `.h2variant` is an
                // export: neither is a game type's file.
                if !source.ends_with(".rules") {
                    continue;
                }
                let path = Some(dir.join(source));
                let file = source.rsplit('/').next().unwrap_or(source);
                let text = path.as_deref().and_then(|p| hostfs::read_to_string(p).ok());
                // The name the file declares, else its file's.
                let title = text.as_deref().and_then(crate::app::rules_edit::declared_name).unwrap_or_else(|| file.strip_suffix(".rules").unwrap_or(file).to_owned());
                let Said { presets, about, kind, items: plays_as, handlers, ok, checks } = match &text {
                    Some(text) => read(&title, text),
                    None => Said {
                        presets: Vec::new(),
                        about: "Its file is not where the package says it is.".to_owned(),
                        kind: None,
                        items: Type::Slayer,
                        handlers: 0,
                        ok: false,
                        checks: "The source file does not read".to_owned(),
                    },
                };
                let asset = format!("item:{id}:{n}");
                items.push(Row {
                    id: asset.clone(),
                    title,
                    origin: Origin::Package,
                    source: format!("Package {id}"),
                    used_by: used(&presets),
                    presets,
                    about,
                    kind,
                    items: plays_as,
                    handlers,
                    ok,
                    checks,
                    game_type: asset,
                    map_mode: None,
                    #[cfg(feature = "native")]
                    actions: vec![RowAction::Open, RowAction::Playtest, RowAction::Reveal],
                    #[cfg(not(feature = "native"))]
                    actions: vec![RowAction::Open, RowAction::Playtest],
                    plays: path.as_ref().map(|p| p.display().to_string()),
                    path,
                });
            }
        }
        items.sort_by_cached_key(|r| r.title.to_lowercase());
        rows.extend(items);
        rows
    }

    /// The rows the page draws: [`Self::game_content_rows`] kept between
    /// frames, read again after a save or a refresh.
    pub fn game_content_cached(&mut self) -> &[Row] {
        // The page's own files changed.
        #[cfg(not(feature = "native"))]
        {
            let at = self.package_sets.rev();
            if std::mem::replace(&mut self.game_setup.rows_rev, at) != at {
                self.game_setup.rows = None;
            }
        }
        if self.game_setup.rows.is_none() {
            self.game_setup.rows = Some(self.game_content_rows());
        }
        self.game_setup.rows.as_deref().expect("just read")
    }

    /// Every game type under the kind whose weapons and vehicles it plays
    /// with, for **Appears in** (`ui::appears_in`): the packages' first,
    /// then the built-ins, the kind's own at their head, and the examples.
    pub fn game_types_by_kind(&mut self) -> Vec<Listed> {
        // A package's file that is gone has no kind to be listed under.
        let mut rows: Vec<&Row> = self.game_content_cached().iter().filter(|r| r.kind.is_some()).collect();
        rows.sort_by_key(|r| match r.origin {
            Origin::Package => 0,
            Origin::BuiltIn if r.id.strip_prefix("type:") == Some(r.items.name()) => 1,
            Origin::BuiltIn => 2,
            Origin::Example => 3,
        });
        rows.into_iter()
            .map(|r| Listed {
                engine: i32::from(r.items.engine()),
                title: r.title.clone(),
                source: r.source.clone(),
                page: format!("game-type:{}", r.game_type),
            })
            .collect()
    }

    /// The rows Game content shows now: [`Self::game_content_cached`]
    /// with its filter and search applied.
    pub fn game_content_shown(&mut self) -> Vec<Row> {
        let origin = self.game_setup.content_origin;
        let query = self.game_setup.content_query.clone();
        self.game_content_cached().iter().filter(|r| origin.is_none_or(|k| r.origin == k) && r.matches(&query)).cloned().collect()
    }

    /// Why `act` cannot run on `row` now, in words; `None` when it can. A
    /// changed script is no refusal: opening another asks Save, Discard or
    /// Cancel first.
    pub fn game_content_refusal(&mut self, row: &Row, act: RowAction) -> Option<String> {
        if !row.actions.contains(&act) {
            return Some(format!("{} has no {}", row.title, act.label()));
        }
        match act {
            RowAction::Playtest => match row.map_mode {
                #[cfg(not(feature = "native"))]
                Some(MapMode::Firefight) => Some(crate::app::script_page::NO_GAME.to_owned()),
                Some(mode) => self.map_mode_blocker().map(|why| format!("{}: {why}", mode.label())),
                #[cfg(not(feature = "native"))]
                None => Some(crate::app::script_page::NO_GAME.to_owned()),
                #[cfg(feature = "native")]
                None => (!self.session.is_open()).then(|| "Open a level first: the game plays it there".to_owned()),
            },
            RowAction::Reveal => row.path.as_ref().is_none_or(|p| !p.exists()).then(|| "The file is not on disk".to_owned()),
            RowAction::Open | RowAction::MapSetup => None,
        }
    }

    /// What opening `row` would put in place of unsaved work: the open
    /// script, when it is another game type with unsaved edits.
    /// `game_content.open` refuses then unless `discard`; the page asks.
    pub fn game_content_replaces(&self, row: &Row, act: RowAction) -> Option<&'static str> {
        let opens = matches!(act, RowAction::Open | RowAction::MapSetup);
        (opens && Some(&row.game_type) != self.game_type_key().as_ref() && self.rules.busy()).then_some("the open script has unsaved edits")
    }

    /// Run `act` on the row `id` (`game_content.open`), Open on `lens`;
    /// answers what happened, in words. A script with unsaved edits is
    /// replaced only after Save, Discard or Cancel, or at once with
    /// `discard`.
    pub fn game_content_open(&mut self, id: &str, act: RowAction, lens: Option<Lens>, discard: bool) -> Result<String, String> {
        let rows = self.game_content_rows();
        let row = rows.iter().find(|r| r.id == id).cloned().ok_or_else(|| format!("no row {id}: game_content.list lists them"))?;
        if let Some(why) = self.game_content_refusal(&row, act) {
            return Err(why);
        }
        match act {
            RowAction::Open | RowAction::MapSetup => {
                let lens = if act == RowAction::MapSetup { Lens::MapSetup } else { lens.unwrap_or(Lens::Rules) };
                let open = self.game_type_open(&row.game_type, row.path.as_deref(), lens, discard)?;
                Ok(if open {
                    format!("{}: {}", row.title, lens.label())
                } else {
                    format!("{}: {} waits on Save, Discard or Cancel", row.title, lens.label())
                })
            }
            RowAction::Playtest => match row.map_mode {
                Some(mode) => self.playtest_map_mode(mode),
                #[cfg(not(feature = "native"))]
                None => Err(crate::app::script_page::NO_GAME.to_owned()),
                #[cfg(feature = "native")]
                None => {
                    let plays = row.plays.as_deref().ok_or_else(|| format!("{} cannot be played", row.title))?;
                    crate::api::game_link::launch_variant(self, Some(plays)).map_err(|e| e.message)?;
                    Ok(format!("started {}", row.title))
                }
            },
            #[cfg(not(feature = "native"))]
            RowAction::Reveal => Err("A page has no folder to show it in".to_owned()),
            #[cfg(feature = "native")]
            RowAction::Reveal => {
                let path = row.path.clone().expect("refused above without a file");
                self.reveal_path(&path.display().to_string());
                Ok(format!("revealed {}", path.display()))
            }
        }
    }

    /// Open the row `id` on its Presets lens with `preset` in front. A
    /// changed script asks first, and then opens on its first preset.
    pub fn game_content_preset(&mut self, id: &str, preset: &str) -> Result<String, String> {
        let said = self.game_content_open(id, RowAction::Open, Some(Lens::Presets), false)?;
        if self.rules.replacing.is_some() {
            return Ok(said);
        }
        self.preset_apply(PresetEdit::Select(preset.to_owned()))
    }

    /// The page as `game_content.list` states it: the rows that match
    /// `query` and `origin`, and the map mode it was opened for.
    #[cfg(feature = "native")]
    pub fn game_content_json(&mut self, query: &str, origin: Option<Origin>) -> Value {
        let rows: Vec<Value> = self
            .game_content_rows()
            .iter()
            .filter(|r| origin.is_none_or(|k| r.origin == k) && r.matches(query))
            .map(Row::json)
            .collect();
        json!({
            "shown": self.game_setup.hub,
            "focus": self.game_setup.hub_focus.map(MapMode::word),
            "rows": rows,
        })
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn filters_and_actions_read_back_from_their_words() {
        for k in Origin::ALL {
            assert_eq!(Origin::of(k.word()), Some(k));
        }
        for a in RowAction::ALL {
            assert_eq!(RowAction::of(a.word()), Some(a));
        }
    }

    #[test]
    fn a_preset_opens_in_front_on_the_presets_lens() {
        let mut app = App::new();
        app.game_content_preset("type:slayer", "Duel").unwrap();
        assert_eq!(app.game_setup.game_type.lens, Lens::Presets);
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Duel"));
        assert!(app.game_content_preset("type:slayer", "Not one of them").is_err());
    }

    #[test]
    fn a_script_that_does_not_build_still_says_its_type() {
        let Said { about, kind, items, ok, checks, .. } = read("Mine", "rules \"Mine\" 1\ntype ctf\n\non nothing_like_it {\n");
        assert!(!ok && checks.starts_with("line "), "{checks}");
        assert_eq!((kind, items), (Some(Type::Ctf), Type::Ctf));
        assert_eq!(about, says("Mine", Some(Type::Ctf)));
    }

    #[test]
    fn a_game_type_is_listed_under_the_kind_its_items_follow() {
        let items = |src: &str| read("Mine", src).items;
        assert_eq!(items("rules \"Mine\" 1\ntype ctf\nuses ctf\n"), Type::Ctf);
        assert_eq!(items("rules \"Mine\" 1\ntype party\nuses juggernaut\n"), Type::Juggernaut);
        assert_eq!(items("rules \"Mine\" 1\ntype party\n"), Type::Slayer);
        // The same from the lines of one that does not build.
        let broken = "\n\non nothing_like_it {\n";
        assert_eq!(items(&format!("rules \"Mine\" 1\ntype party\nuses juggernaut{broken}")), Type::Juggernaut);
        assert_eq!(items(&format!("rules \"Mine\" 1\ntype party{broken}")), Type::Slayer);

        let mut app = App::new();
        let listed = app.game_types_by_kind();
        let of = |title: &str| listed.iter().find(|l| l.title == title).unwrap_or_else(|| panic!("{title} is listed"));
        assert_eq!(of("King of the Hill").engine, 4);
        assert_eq!(of("Firefight").engine, 2);
        assert_eq!(of("Firefight").page, "game-type:Firefight (built in)");
        assert_eq!(listed.iter().find(|l| l.engine == 2).unwrap().title, "Slayer", "a kind's own is first");
        let known = forge_doc::games::GameSet::ALL;
        assert!(listed.iter().all(|l| known.has(l.engine)), "each is under a row: {listed:?}");
    }

    /// Only game types: every row is a `.rules` file that the game type
    /// page opens, Firefight has its map setup, and a built-in names its
    /// presets.
    #[test]
    fn the_rows_are_the_game_types_and_firefight_has_a_map_setup() {
        let mut app = App::new();
        let rows = app.game_content_rows();
        let ff = rows.iter().find(|r| r.id == "firefight").expect("Firefight is listed");
        assert_eq!(ff.map_mode, Some(MapMode::Firefight));
        assert_eq!(ff.game_type, "Firefight (built in)");
        assert!(ff.actions.contains(&RowAction::MapSetup) && ff.actions.contains(&RowAction::Open));
        assert!(rows.iter().all(|r| r.origin != Origin::Package), "no package is on");
        assert!(rows.iter().any(|r| r.origin == Origin::Example));
        assert!(rows.iter().all(|r| rules_edit::find_starter(&r.game_type).is_some()), "each row is a file");
        for r in &rows {
            assert!(r.about.len() > 10 && r.kind.is_some(), "{} says what it is: {:?}", r.title, r.about);
        }
        assert!(ff.matches("fire"), "{ff:?}");
        assert!(!ff.matches("fire nothing-like-it"));
        assert!(ff.used_by.is_empty(), "no playlist file is open");
        // Duel is one of Slayer's presets, not a file of its own.
        let slayer = rows.iter().find(|r| r.title == "Slayer").expect("Slayer is listed");
        assert!(slayer.presets.iter().any(|p| p == "Duel"), "{slayer:?}");
        assert!(!rows.iter().any(|r| r.title == "Duel"), "Duel is Slayer's preset, listed under it");
    }
}

/// Shared by the dock and game_content.open. An explicit choice survives
/// visiting another page. Without a level the script library comes first.
#[derive(Default)]
pub(crate) struct ObjectSelection {
    pub show: Option<bool>,
    pub query: String,
    pub id: Option<map::TagId>,
    pub place: Option<usize>,
    pub angle: Option<f32>,
}
