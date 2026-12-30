//! Problems (docs/apps/studio/studio-redesign.md, "The shell"): one list over
//! every check and build error, read by the Problems panel
//! (`ui/problems.rs`) and `problems.list` (`api/problems.rs`).
//!
//! A problem has a **source**: `game` (what the running game says is wrong
//! with the open level, `app::game_says`), `check` (`check.run`'s models and sounds, the
//! open script, the netgame flags the game leaves out, `app::flag_rules`,
//! collision too deep for the game to walk, `app::level_tree`, more of
//! something than an original Xbox keeps, `app::limits`, player starts
//! in walls, baked light out of date and ways down with no way up,
//! `problems::level`, and tags changed with no package holding it,
//! `problems::unpackaged`),
//! `ui` (`ui.check`), `hud` (`hud.check` and the HUD kit's), `package`
//! (the manifest checks `h2 package check` runs over the packages under
//! `<data>/packages/`, a file that holds bytes of the user's own store, and
//! the conflict rows of the last `package.diff` of each level: a package
//! off for it, a field a later package takes), `build` (what the game's package set refuses
//! to load, as the boot log says it) and `xbox` (what an export for the
//! original Xbox has room for and leaves out, while that check is on,
//! `app::xbox`). Each row names what it opens: a tag
//! (`asset`, with the `field` the finding names), a package or one of its
//! items, or the tool that holds the screen or the HUD.
//!
//! [`Action::OpenProblem`] opens a row, as the panel's double-click does:
//! the document in front and, for a tag, the field the finding names.
//!
//! [`Action::OpenProblem`]: super::Action::OpenProblem

pub(crate) mod level;
pub(crate) mod round;
pub(crate) mod unpackaged;

use serde_json::{Value, json};

use super::assets::{AssetId, read_set};
use super::mods::Conflict;
use super::shell::{Dest, Page};
use super::{App, Doc, ToolKind, rules_edit, tag_api};
use crate::api::checks::{CHECKS, ContentCheck, Finding, Severity};

/// Every source, in the order the panel lists them.
pub const SOURCES: [&str; 8] =
    [super::game_says::AREA, "check", "ui", "hud", "package", "build", "ground", super::xbox::AREA];
const WEAPON_PICTURE_AREA: &str = "hud.weapon-picture";
/// The area of the row that says the World's own picture stopped
/// (`play::level_view`).
pub(crate) const DRAWING: &str = "level.picture";

/// The source a check's findings belong to: the content checks' areas
/// `ui` and `hud` are their own sources, `models` and `sounds` are `check`.
pub fn source_of(area: &str) -> &'static str {
    match area {
        "ui" => "ui",
        "hud" => "hud",
        "package" => "package",
        "build" => "build",
        "ground" => "ground",
        super::game_says::AREA => super::game_says::AREA,
        super::xbox::AREA => super::xbox::AREA,
        _ => "check",
    }
}

/// A source's name in the panel.
pub fn source_label(source: &str) -> &'static str {
    match source {
        "check" => "Checks",
        "ui" => "UI",
        "hud" => "HUD",
        "package" => "Packages",
        "ground" => "AI ground",
        super::game_says::AREA => "Running game",
        super::xbox::AREA => super::xbox::NAME,
        _ => "Build",
    }
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub source: &'static str,
    /// The check's area (`models`, `sounds`, `ui`, `hud`), `package` or `build`.
    pub area: String,
    pub code: String,
    pub severity: Severity,
    pub message: String,
    /// What it is about: a tag, a clip, `screen/state`, a HUD, a package.
    pub target: String,
    /// The file that holds it, when there is one.
    pub path: Option<String>,
    /// What opens: `tag:<group>:<path>`, `package:<id>` or `item:<id>:<n>`.
    pub asset: Option<String>,
    /// The tool that holds it, when it is not an asset.
    pub tool: Option<ToolKind>,
    /// The field of the tag the finding names.
    pub field: Option<String>,
    /// The line and column (1-based) a script finding is at.
    pub at: Option<(u32, u32)>,
}

impl Problem {
    /// The message as the pane says it: without the call that would edit the
    /// field, which is for an agent. The row goes to the field.
    pub fn words(&self) -> &str {
        self.message.split(" (tag.set path ").next().unwrap_or_default()
    }

    pub fn json(&self) -> Value {
        let mut v = json!({
            "source": self.source,
            "area": self.area,
            "code": self.code,
            "severity": self.severity.name(),
            "message": self.message,
            "target": self.target,
        });
        for (key, value) in [
            ("path", self.path.clone()),
            ("asset", self.asset.clone()),
            ("field", self.field.clone()),
            ("tool", self.tool.map(|t| crate::api::tool_name(t).to_owned())),
        ] {
            if let Some(s) = value {
                v[key] = json!(s);
            }
        }
        if let Some((line, col)) = self.at {
            v["line"] = json!(line);
            v["col"] = json!(col);
        }
        v
    }
}

/// How often and since when the running game has said a row of source
/// `game`, and where in the level that is.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub times: u32,
    /// Seconds into the level when it was first read, when the game says how
    /// long the level has run.
    pub first: Option<f32>,
    pub kind: &'static str,
    /// Where the one thing it is about is. None for several, or none.
    pub position: Option<[f32; 3]>,
    /// The game's own words.
    pub said: String,
    /// The script and the line (1-based) it stopped at.
    pub line: Option<(String, u32)>,
}

impl Seen {
    fn add_to(&self, row: &mut Value) {
        row["kind"] = json!(self.kind);
        row["times"] = json!(self.times);
        row["said"] = json!(self.said);
        for (key, value) in [
            ("first_seen", self.first.map(|s| json!(s))),
            ("position", self.position.map(|p| json!(p))),
            ("script", self.line.as_ref().map(|(script, line)| json!({"name": script, "line": line}))),
        ] {
            if let Some(value) = value {
                row[key] = value;
            }
        }
    }
}

/// Whose findings Everything open lists besides the level's and the
/// packages': the menus' and the HUDs' only while no level is in front
/// ([`App::problems_here`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Here {
    pub ui: bool,
    pub hud: bool,
}

impl Here {
    pub fn has(self, p: &Problem) -> bool {
        match p.source {
            "ui" => self.ui,
            // A weapon of this level with no picture is the level's own.
            "hud" => self.hud || p.area == WEAPON_PICTURE_AREA,
            _ => true,
        }
    }
}

/// A finding that says how things are and leaves nothing to put right: a
/// menu's words over the screen beneath it, a check with nothing to run on,
/// tag memory with room left. The method that found it answers with it
/// (`ui.check`, `check.run`, `model.check`); the list leaves it out.
fn aside(f: &Finding) -> bool {
    f.severity == Severity::Note
        && (f.area == "ui" || f.code == "model.tag_memory" || (f.area == "hud" && f.code.ends_with(".skipped")))
}

/// What a weapon of the disc has none of on purpose: a turret has no
/// first-person model, and a campaign weapon none for the Elite.
const WEAPON_HAS_NONE: [&str; 4] =
    ["model.no_model", "model.no_first_person", "model.first_person_no_model", "model.first_person_no_animations"];

/// Whether `f` is about a tag nobody has edited, and is so because the game
/// shipped with it that way. A marker is the render model's, so an edit of
/// any model can take one away.
fn as_shipped(tags: &super::tag_doc::TagDoc, f: &Finding) -> bool {
    let marker = f.code == "model.missing_marker";
    if !marker && !WEAPON_HAS_NONE.contains(&f.code.as_str()) {
        return false;
    }
    let Some(id) = tag_api::find_tag(tags, &f.target) else { return false };
    let model = |group: ::map::FourCC| matches!(&group.0, b"mode" | b"hlmt");
    !tags.in_project(id) && !(marker && tags.tags().iter().any(|t| model(t.group) && tags.in_project(t.id)))
}

/// The list as last read, and what ran.
#[derive(Clone, Debug, Default)]
pub struct Problems {
    pub rows: Vec<Problem>,
    /// `{source, check, findings}` per check that ran.
    pub ran: Vec<Value>,
    /// `{source, check?, why}` per check that could not run.
    pub skipped: Vec<Value>,
    /// Whether the list has been read at all.
    pub checked: bool,
    /// A package or item the browser is to show, set by opening a row.
    pub reveal: Option<String>,
    /// A finding to select on the next drawing of the pane.
    pub(crate) pick_for_view: Option<Problem>,
    /// The conflict table's rows from the last build of each level
    /// (`package.diff` with a map): a package off for a level, and a field
    /// or an asset a later package takes. They list under `package`, and a
    /// refresh keeps them: only a later diff of the level replaces them.
    pub levels: Vec<Conflict>,
    pub(crate) weapon_picture_gaps: Vec<workspace::sandbox_source::WeaponPictureGap>,
    /// What else is known of the running game's rows, by their code.
    pub(crate) seen: std::collections::HashMap<String, Seen>,
    /// A check waits for the walkable floor to be read.
    pub(crate) floor: bool,
    /// That the World's own picture stopped (`play::level_view`).
    pub(crate) drawing: Option<&'static str>,
}

impl Problems {
    pub(crate) fn set_weapon_picture_gaps(&mut self, gaps: &[workspace::sandbox_source::WeaponPictureGap]) {
        if self.weapon_picture_gaps == gaps {
            return;
        }
        let rows = gaps.iter().map(|gap| {
            // The row is cut at its end, so what is wrong comes first.
            let name = gap.weapon.path.rsplit('\\').next().unwrap_or(&gap.weapon.path).replace('_', " ");
            let result = if gap.panel.is_some() {
                "The weapon keeps its own panel."
            } else {
                "The weapon has no panel of its own."
            };
            Problem {
                source: "hud",
                area: WEAPON_PICTURE_AREA.into(),
                code: WEAPON_PICTURE_AREA.into(),
                severity: Severity::Warning,
                message: format!("The {name} has no picture of its own on the HUD. {}. {result}", gap.why.trim_end_matches('.')),
                target: gap.weapon.to_string(),
                path: None,
                asset: None,
                tool: Some(ToolKind::Hud),
                field: None,
                at: None,
            }
        }).collect();
        self.weapon_picture_gaps = gaps.to_vec();
        self.replace_rows(WEAPON_PICTURE_AREA, rows);
    }

    pub(super) fn replace_job_rows(&mut self, rows: Vec<Problem>) {
        self.replace_rows("jobs", rows);
    }

    /// The rows of `area` in place of the ones it had.
    pub(crate) fn replace_rows(&mut self, area: &str, rows: Vec<Problem>) {
        self.rows.retain(|p| p.area != area);
        self.rows.extend(rows);
        self.sort();
    }

    /// The rows a build of `map` gave, in place of the last ones for it.
    pub fn set_levels(&mut self, map: &str, rows: Vec<Conflict>) {
        self.levels.retain(|c| !c.map.eq_ignore_ascii_case(map));
        self.levels.extend(rows);
    }

    /// Take a fresh read of `sources` in place of what the list held for them.
    pub fn merge(&mut self, fresh: Problems, sources: &[&str]) {
        let keep = |v: &Value| !sources.iter().any(|s| v["source"] == *s);
        self.rows.retain(|p| !sources.contains(&p.source));
        self.ran.retain(keep);
        self.skipped.retain(keep);
        self.rows.extend(fresh.rows);
        self.ran.extend(fresh.ran);
        self.skipped.extend(fresh.skipped);
        self.checked = true;
        self.sort();
    }

    /// Worst first, then by source and target.
    fn sort(&mut self) {
        let order = |s: &str| SOURCES.iter().position(|x| *x == s);
        self.rows.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then_with(|| order(a.source).cmp(&order(b.source)))
                .then_with(|| a.target.cmp(&b.target))
        });
    }

    /// The rows of `source` (every one when `None`).
    pub fn of<'a>(&'a self, source: Option<&'a str>) -> impl Iterator<Item = &'a Problem> {
        self.rows
            .iter()
            .filter(move |p| source.is_none_or(|s| p.source == s))
    }

    /// The rows of `source`, or with `None` those of what is open (`here`).
    pub fn listed<'a>(&'a self, source: Option<&'a str>, here: Here) -> impl Iterator<Item = &'a Problem> {
        self.of(source).filter(move |p| source.is_some() || here.has(p))
    }

    /// The navigation badge counts the errors and warnings of what is open.
    /// A note asks nothing of anyone: the panel lists it, uncounted.
    pub fn badge(&self, here: Here) -> (usize, Severity) {
        self.listed(None, here).fold((0, Severity::Note), |(count, worst), p| {
            (count + usize::from(p.severity != Severity::Note), worst.max(p.severity))
        })
    }

    /// The rows counted by severity and source.
    pub fn counts(&self, source: Option<&str>) -> Value {
        let n = |s: Severity| self.of(source).filter(|p| p.severity == s).count();
        let by_source: serde_json::Map<String, Value> = SOURCES
            .iter()
            .map(|s| ((*s).to_owned(), json!(self.of(Some(*s)).count())))
            .collect();
        json!({
            "error": n(Severity::Error),
            "warning": n(Severity::Warning),
            "note": n(Severity::Note),
            "total": self.of(source).count(),
            "by_source": by_source,
        })
    }

    pub(crate) fn row_json(&self, p: &Problem) -> Value {
        let mut row = p.json();
        if let Some(seen) = self.seen(p) {
            seen.add_to(&mut row);
        }
        row
    }

    /// Whether there is nothing to list because no check has run. What the
    /// running game says is there without one.
    pub(crate) fn unread(&self) -> bool {
        !self.checked && self.rows.is_empty()
    }

    /// What else is known of `p`, when the running game said it.
    pub fn seen(&self, p: &Problem) -> Option<&Seen> {
        (p.area == super::game_says::AREA).then(|| self.seen.get(&p.code)).flatten()
    }

    /// What `problems.list` answers.
    pub fn json(&self, source: Option<&str>) -> Value {
        let keep = |v: &&Value| source.is_none_or(|s| v["source"] == s);
        json!({
            "problems": self.of(source).map(|p| self.row_json(p)).collect::<Vec<_>>(),
            "counts": self.counts(source),
            "ran": self.ran.iter().filter(keep).collect::<Vec<_>>(),
            "skipped": self.skipped.iter().filter(keep).collect::<Vec<_>>(),
        })
    }
}

/// The field a model finding names in its message, `(tag.set path <p>)`.
fn field_of(message: &str) -> Option<String> {
    let rest = message.split("(tag.set path ").nth(1)?;
    let path = rest.split(')').next()?.trim();
    (!path.is_empty()).then(|| path.to_owned())
}

fn from_finding(app: &App, source: &'static str, f: &Finding) -> Problem {
    // A finding about a tag of the open map names it `group:path`.
    let asset = (source == "check"
        && tag_api::find_tag(&app.tags, &f.target).is_some())
    .then(|| format!("tag:{}", f.target));
    Problem {
        source,
        area: f.area.to_owned(),
        code: f.code.clone(),
        severity: f.severity,
        message: f.message.clone(),
        target: f.target.clone(),
        path: f.path.clone(),
        field: asset.as_ref().and_then(|_| field_of(&f.message)),
        at: None,
        asset,
        tool: match source {
            "ui" => Some(ToolKind::UiScreens),
            "hud" => Some(ToolKind::Hud),
            _ => None,
        },
    }
}

/// A refusal or an override of one level, as a row of `package`: a package
/// off for the level is a warning, a field a later package takes a note.
fn from_conflict(c: &Conflict) -> Problem {
    let refused = c.kind == "refused";
    Problem {
        source: "package",
        area: "package".to_owned(),
        code: format!("package.{}", c.kind),
        severity: if refused {
            Severity::Warning
        } else {
            Severity::Note
        },
        message: if refused {
            format!("{c_package} is off for {}: {}", c.map, c.why, c_package = c.package)
        } else {
            format!("{}: {}", c.map, c.why)
        },
        target: format!("{}: {}", c.map, c.package),
        path: None,
        asset: Some(format!("package:{}", c.package)),
        tool: None,
        field: c.path.clone(),
        at: None,
    }
}

fn from_package(f: &::workspace::Finding) -> Problem {
    let (code, target, asset) = match f.item {
        Some(n) => (
            "package.item",
            format!("{} item {n}", f.package),
            format!("item:{}:{n}", f.package),
        ),
        None => (
            "package.set",
            f.package.clone(),
            format!("package:{}", f.package),
        ),
    };
    Problem {
        source: "package",
        area: "package".to_owned(),
        code: code.to_owned(),
        severity: Severity::Error,
        message: f.what.clone(),
        target,
        path: f.file.clone(),
        asset: Some(asset),
        tool: None,
        field: None,
        at: None,
    }
}

/// The open script's diagnostics as rows of `check`, area `scripts`: each
/// carries its line and column, and opens at them ([`App::open_problem`]).
fn script_rows(app: &mut App) -> Vec<Problem> {
    app.rules.refresh();
    let asset = app.doc_asset(Doc::Rules);
    let title = app.rules.title.clone();
    rules_edit::problems(&app.rules.text, &app.rules.analysis.diagnostics)
        .into_iter()
        .map(|p| Problem {
            source: "check",
            area: "scripts".to_owned(),
            code: if p.code.is_empty() {
                "script.diagnostic".to_owned()
            } else {
                format!("script.{}", p.code)
            },
            severity: match p.severity {
                "error" => Severity::Error,
                "warning" => Severity::Warning,
                _ => Severity::Note,
            },
            message: p.message,
            target: format!("{title}:{}", p.line),
            path: None,
            asset: asset.clone(),
            tool: Some(ToolKind::Playlists),
            field: None,
            at: Some((p.line, p.col)),
        })
        .collect()
}

impl App {
    /// The World's own picture stopped being drawn.
    pub(crate) fn level_drawing_rows(&self) -> Vec<Problem> {
        let row = |message: &str| Problem {
            source: "check",
            area: DRAWING.to_owned(),
            code: format!("{DRAWING}.stopped"),
            severity: Severity::Warning,
            message: message.to_owned(),
            target: self.session.map_name().unwrap_or("The level").to_owned(),
            path: None,
            asset: None,
            tool: None,
            field: None,
            at: None,
        };
        self.problems.drawing.map(row).into_iter().collect()
    }
}

/// Whether a read of `source` (every one when `None`) covers `of`.
fn wants(source: Option<&str>, of: &str) -> bool {
    source.is_none_or(|w| w == of)
}

/// Read the problems of `source` (every one when `None`) over `checks`: the
/// registered content checks, and the packages under `<data>/packages/`.
/// A check that cannot run is under `skipped`, not a row. All of it here and
/// now; the window goes on while it checks ([`round`]).
pub fn gather(app: &mut App, source: Option<&str>, checks: &[ContentCheck]) -> Problems {
    let mut out = Problems::default();
    app.sync_tags();
    for c in checks.iter().filter(|c| wants(source, source_of(c.area))) {
        let found = (c.run)(app, None);
        take_found(app, c, found, &mut out);
    }
    rest(app, source, &mut out);
    if wants(source, "package") || wants(source, "build") {
        let read = Packages::read(&app.data_root(), &app.tags_root(), wants(source, "package"));
        package_rows(app, source, &read, &mut out);
    }
    out
}

/// What check `c` found, as rows.
fn take_found(app: &mut App, c: &ContentCheck, found: Result<Vec<Finding>, String>, out: &mut Problems) {
    let src = source_of(c.area);
    let mut found = match found {
        Ok(found) => found,
        Err(why) => return out.skipped.push(json!({"source": src, "check": c.name, "why": why})),
    };
    found.retain(|f| !aside(f));
    if c.area == "encounters" && app.is_disc_level() {
        let new = app.new_encounter_findings();
        found.retain(|f| new.contains(&f.message));
    }
    if c.area == "models" && app.is_disc_level() {
        found.retain(|f| !as_shipped(&app.tags, f));
    }
    out.ran.push(json!({"source": src, "check": c.name, "findings": found.len()}));
    out.rows
        .extend(found.iter().map(|f| from_finding(app, src, f)));
}

/// What the open level, its tags, the script, the running game and the
/// original Xbox say: all but the registered checks and the packages.
fn rest(app: &mut App, source: Option<&str>, out: &mut Problems) {
    let wanted = |s: &str| wants(source, s);
    if wanted("check") && app.rules.opened {
        let rows = script_rows(app);
        out.ran.push(json!({"source": "check", "check": "script.analysis", "findings": rows.len()}));
        out.rows.extend(rows);
    }
    if wanted("check") && app.session.scenario().is_some() {
        app.scenario_bsps();
        let rows = app.bsp_rows();
        out.ran.push(json!({"source": "check", "check": "level.structures", "findings": rows.len()}));
        out.rows.extend(rows);
        let rows = app.left_out_flag_rows();
        out.ran.push(json!({"source": "check", "check": "scenario.flags", "findings": rows.len()}));
        out.rows.extend(rows);
        let rows = app.placement_problems();
        out.ran.push(json!({"source": "check", "check": level::AREA, "findings": rows.len()}));
        out.rows.extend(rows);
        // What is walked to is read behind the pane (`App::poll_problem_floor`).
        app.problems.floor = true;
        app.recheck_readiness();
        let rows = app.deep_level_rows();
        out.ran.push(json!({"source": "check", "check": "level.collision", "findings": rows.len()}));
        out.rows.extend(rows);
        let rows = app.limit_rows();
        out.ran.push(json!({"source": "check", "check": "level.limits", "findings": rows.len()}));
        out.rows.extend(rows);
    }
    if wanted("check") && app.tags.is_open() {
        let rows = app.unpackaged_rows();
        out.ran.push(json!({"source": "check", "check": unpackaged::AREA, "findings": rows.len()}));
        out.rows.extend(rows);
    }
    if wanted("check") {
        // What the pictures of the map's objects lack, as they last told it.
        out.rows.extend(app.picture_rows());
        out.rows.extend(app.level_drawing_rows());
    }
    if wanted(super::game_says::AREA) {
        let rows = app.game_says_rows();
        match app.game_says_off() {
            // With no game there is nothing to read, which is no check that failed.
            Some(why) if source.is_some() => out.skipped.push(json!({"source": super::game_says::AREA, "check": "game.log", "why": why})),
            Some(_) => {}
            None => out.ran.push(json!({"source": super::game_says::AREA, "check": "game.log", "findings": rows.len()})),
        }
        out.rows.extend(rows);
    }
    if wanted("hud") {
        out.rows.extend(app.problems.rows.iter().filter(|row| row.area == WEAPON_PICTURE_AREA).cloned());
    }
    if wanted("ground") {
        let rows = app.ground_problem_rows();
        out.ran.push(json!({"source": "ground", "check": "ground.build", "findings": rows.len()}));
        out.rows.extend(rows);
    }
    if wanted(super::xbox::AREA) {
        let found = app.xbox_problems();
        out.ran.extend(found.ran);
        out.skipped.extend(found.skipped);
        out.rows.extend(found.rows);
        if source.is_some() && !app.xbox_watched() {
            out.skipped.push(json!({"source": super::xbox::AREA, "check": "map.check", "why": "the check for the original Xbox is off"}));
        }
    }
}

/// What is wrong with the packages of the data folder by themselves, read
/// from their files and the tag store: nothing of it is the window's.
struct Packages {
    found: Vec<::workspace::Finding>,
    /// What the game's package set refuses to load.
    refused: Vec<String>,
}

impl Packages {
    /// `whole`: each package's files too, not only whether the set loads.
    fn read(data: &std::path::Path, store: &std::path::Path, whole: bool) -> Self {
        let set = read_set(data);
        let mut found = Vec::new();
        if whole {
            let local: Vec<::workspace::Loaded> = set
                .on
                .iter()
                .filter(|e| matches!(e.origin, ::workspace::Origin::Local(_)))
                .map(|e| e.loaded.clone())
                .collect();
            found.extend(local.iter().flat_map(::workspace::check_package));
            found.extend(::workspace::check_set(&local));
            // A file that is a raw resource or a tag file of the user's own
            // store: the retail list on their machine.
            found.extend(local.iter().flat_map(|l| ::workspace::store_findings(store, l)));
        }
        Self { found, refused: set.problems }
    }
}

/// The rows of sources `package` and `build`.
fn package_rows(app: &mut App, source: Option<&str>, read: &Packages, out: &mut Problems) {
    if wants(source, "package") {
        out.ran.push(json!({
            "source": "package", "check": "package.check", "findings": read.found.len()
        }));
        out.rows.extend(read.found.iter().map(from_package));
        let conflicts = app.problems.levels.clone();
        out.ran.push(json!({
            "source": "package", "check": "package.diff", "findings": conflicts.len()
        }));
        out.rows.extend(conflicts.iter().map(from_conflict));
    }
    if wants(source, "build") {
        out.rows.extend(app.job_problem_rows());
        out.rows.extend(app.rebuild.problem_rows());
        out.rows.extend(app.blockout.live.problem_rows(app.blockout.map().unwrap_or_default()));
        // The open map's imported mesh: materials drawn with the ruler.
        let imported = app.structure_problem_rows();
        out.ran.push(json!({
            "source": "build", "check": "structure.import", "findings": imported.len()
        }));
        out.rows.extend(imported);
        out.ran.push(json!({
            "source": "build", "check": "packages.load", "findings": read.refused.len()
        }));
        out.rows.extend(read.refused.iter().map(|line| Problem {
            source: "build",
            area: "build".to_owned(),
            code: "build.package".to_owned(),
            severity: Severity::Error,
            message: line.clone(),
            target: String::new(),
            path: None,
            asset: None,
            tool: None,
            field: None,
            at: None,
        }));
    }
}

impl App {
    /// Whose findings Everything open lists. With a level in front that is
    /// the level's own: what is wrong with a menu waits on the Menus page.
    pub fn problems_here(&self) -> Here {
        let page = matches!(self.front_page(), Page::World | Page::Scripts | Page::Cinematics | Page::Sky);
        let elsewhere = !(page && self.tabs.has(Doc::Map));
        Here { ui: elsewhere, hud: elsewhere }
    }

    /// [`Action::RefreshProblems`]: check `source` again (every source when
    /// `None`), between frames where the window or the socket goes on
    /// meanwhile ([`round`]).
    pub(crate) fn check_problems(&mut self, source: Option<&str>) {
        if self.loads.reads_aside() || self.reads.socket {
            self.start_check(source, CHECKS);
        } else {
            self.refresh_problems(source);
        }
    }

    /// `problems.list`: read `source` again (every source when `None`) over
    /// the registered checks, here and now.
    pub fn refresh_problems(&mut self, source: Option<&str>) {
        self.refresh_problems_over(source, CHECKS);
    }

    /// [`Self::refresh_problems`] over the given checks.
    pub fn refresh_problems_over(&mut self, source: Option<&str>, checks: &[ContentCheck]) {
        let fresh = gather(self, source, checks);
        let sources: Vec<&str> = match source {
            Some(s) => SOURCES.iter().copied().filter(|x| *x == s).collect(),
            None => SOURCES.to_vec(),
        };
        self.problems.merge(fresh, &sources);
        if source.is_none() {
            // A round under way has nothing newer to say.
            self.checking = None;
        }
    }

    /// Each frame the pane shows, once a check asked: the walkable floor is
    /// read on its own thread, and what it says joins the list.
    pub(crate) fn poll_problem_floor(&mut self) {
        if !self.problems.floor {
            return;
        }
        self.poll_readiness();
        if !self.readiness.pending() {
            self.problems.floor = false;
            let rows = self.placement_problems();
            self.problems.replace_rows(level::AREA, rows);
        }
    }

    /// Refresh the findings that can belong to this asset and return its rows.
    pub fn refresh_asset_problems(
        &mut self,
        asset: &str,
        source: Option<&str>,
        checks: &[ContentCheck],
    ) -> Result<Problems, String> {
        let (ran, skipped) = if matches!(AssetId::parse(asset)?, AssetId::Item(..)) {
            // Package checks and the open script can name items. The other
            // checks name tags or tools and cannot contribute item findings.
            let mut ran = Vec::new();
            if source.is_none_or(|s| s == "package") {
                let packages = gather(self, Some("package"), &[]);
                ran.extend(packages.ran.iter().cloned());
                self.problems.merge(packages, &["package"]);
            }
            if source.is_none_or(|s| s == "check") {
                let mut script = gather(self, Some("check"), &[]);
                script.rows.retain(|p| p.area == "scripts");
                script.ran.retain(|v| v["check"] == "script.analysis");
                ran.extend(script.ran.iter().cloned());
                self.problems.rows.retain(|p| p.area != "scripts");
                self.problems.ran.retain(|v| v["check"] != "script.analysis");
                self.problems.rows.extend(script.rows);
                self.problems.ran.extend(script.ran);
                self.problems.checked = true;
                self.problems.sort();
            }
            (ran, Vec::new())
        } else {
            self.refresh_problems_over(source, checks);
            (self.problems.ran.clone(), self.problems.skipped.clone())
        };
        Ok(Problems {
            rows: self.asset_problems(asset),
            ran,
            skipped,
            seen: self.problems.seen.clone(),
            ..Problems::default()
        })
    }

    /// The rows about the document `doc`: its asset's rows, and for the
    /// documents with no asset of their own the rows its tool holds: a
    /// HUD's checks (not the kit's), the screen shown at its state, the
    /// open script's diagnostics. The header's count and `problems.list`
    /// with an `asset` read this.
    pub fn doc_problems(&self, doc: Doc) -> Vec<&Problem> {
        let asset = self.doc_asset(doc);
        let screen = match (doc, self.ui_screens.pick.as_ref()) {
            (Doc::Ui, Some(super::ui_screens::Pick::Native { screen, state })) => {
                Some(format!("{screen}/{state}"))
            }
            _ => None,
        };
        self.problems
            .rows
            .iter()
            .filter(|p| match doc {
                Doc::Hud => p.source == "hud" && !p.code.starts_with("hud.kit"),
                Doc::Rules => p.area == "scripts",
                Doc::Ui if screen.is_some() => p.source == "ui" && Some(&p.target) == screen.as_ref(),
                _ => asset.is_some() && p.asset == asset,
            })
            .collect()
    }

    /// How many rows [`Self::doc_problems`] has: the number on the
    /// header's **Check**.
    pub fn doc_problem_count(&self, doc: Doc) -> usize {
        self.doc_problems(doc).len()
    }

    /// The rows about asset `id`: those that name it, and those of a
    /// document whose asset it is ([`Self::doc_problems`]).
    pub fn asset_problems(&self, id: &str) -> Vec<Problem> {
        let norm = |s: &str| s.replace('/', "\\");
        let id = norm(id);
        let mut rows: Vec<Problem> = self
            .problems
            .rows
            .iter()
            .filter(|p| p.asset.as_deref().is_some_and(|a| norm(a) == id))
            .cloned()
            .collect();
        for doc in [Doc::Hud, Doc::Ui, Doc::Rules] {
            if self.doc_asset(doc).is_some_and(|a| norm(&a) == id) {
                for p in self.doc_problems(doc) {
                    if !rows.contains(p) {
                        rows.push(p.clone());
                    }
                }
            }
        }
        rows
    }

    /// [`Action::OpenProblem`](super::Action::OpenProblem): the document of row `index`, in front: a tag
    /// in its editor with the finding's field shown, a package or item in
    /// the browser, a screen or a HUD in its tool. Every route goes through
    /// the one resolver ([`App::go`]), so a row opens the tab a review or a
    /// pick of the same asset opens.
    pub(super) fn open_problem(&mut self, index: usize) {
        let Some(p) = self.problems.rows.get(index).cloned() else {
            return self.error(format!("no problem {index} in the list"));
        };
        if p.area == "geometry.seams" && let Ok(face) = super::graph::Address::parse(&p.target) {
            self.pairing.inspect.lens = 0;
            self.hop_to(face, "primary");
            return;
        }
        if p.area == level::AREA {
            return self.show_placement_problem(&p, false);
        }
        if let Some(id) = self.game_says_of(&p) {
            return self.go_to_game_says(id);
        }
        if p.area == "jobs"
            && let Some((job, line)) = p.code.strip_prefix("job.").and_then(|s| s.split_once('.'))
            && let (Ok(id), Ok(seq)) = (job.parse(), line.parse())
        {
            self.jobs.reveal = Some((id, seq));
            return;
        }
        if p.area == super::bsp_problems::AREA {
            return self.open_bsp_problem(&p);
        }
        if p.area == super::limits::AREA {
            return self.show_limits(Some(&p.target));
        }
        if p.area == super::flag_rules::AREA {
            return self.open_left_out_flag(&p.target);
        }
        // An engine compile error: its source file, in the outside editor.
        if p.area == super::rebuild::AREA {
            match (&p.path, p.at) {
                (Some(path), Some((line, col))) => self.open_source_file(std::path::Path::new(path), line, col),
                _ => self.info(format!("{}: no file to open", p.message)),
            }
            return;
        }
        let gone = if p.area == super::xbox::AREA && p.asset.is_none() {
            self.open_xbox_row(&p)
        } else if let Some((line, col)) = p.at {
            // A script finding: the editor, with the cursor on the line.
            let gone = self.go(Dest::Key("rules".into()));
            let rows = rules_edit::problems(&self.rules.text, &self.rules.analysis.diagnostics);
            if let Some(row) = rows.iter().find(|r| r.line == line && r.col == col) {
                self.rules.want_cursor = Some(row.at);
                self.rules.cursor = row.at;
            }
            gone
        } else if let Some(asset) = &p.asset {
            if asset.starts_with("tag:") {
                match &p.field {
                    Some(field) => self.go(Dest::Field { asset: asset.clone(), field: field.clone() }),
                    None => self.go(Dest::Key(asset.clone())),
                }
            } else if let Some((package, _)) = asset.strip_prefix("item:").and_then(|r| r.rsplit_once(':')) {
                // The package's page lists the item: one that does not build
                // has no editor of its own to open.
                self.go(Dest::Key(format!("package:{package}")))
            } else if asset.starts_with("package:") {
                self.go(Dest::Key(asset.clone()))
            } else {
                // The browser is a panel of World: it edits the level.
                let gone = self.go(Dest::Level);
                self.problems.reveal = Some(asset.clone());
                gone
            }
        } else if let Some(tool) = p.tool {
            self.go(Dest::Tool(tool))
        } else {
            self.info(format!("{}: nothing to open", p.message));
            Ok(())
        };
        if let Err(e) = gone {
            self.error(e);
        }
    }
}
