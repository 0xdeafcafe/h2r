//! Films and screenshots (docs/apps/studio/films.md): the owner's recorded
//! games (`<data root>/films/*.h2film`) and the pictures the game saved
//! (`<data root>/screenshots/*.png`, and Theater's
//! `<data root>/films/screenshots/*.png`), across every data root beside
//! the active one (`data`, `data-vr`).
//!
//! This is the document: the rows, the browser's search, kind and sort,
//! the selection and the film player's state. The window draws it
//! (`ui::screens::captures`), the agent API reads and drives it (`api::films`), and the
//! one game session plays a film for it (`play::film`): the browser and
//! the API queue [`FilmOp`]s as `pair::Request::Film`, and the session
//! writes what the player answers back into [`Player`].
//!
//! Three addresses show it on the Bench: `films:library` (the browser),
//! `film:<path>` (the player) and `shot:<path>` (the screenshot viewer).

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use agent_proto::theater::{CameraMode, SeekSource, State};
use serde_json::{Value, json};

use crate::app::map_pack::Picture;
use crate::play::session::Stamp;

pub mod gallery;
pub mod png_meta;
#[cfg(test)]
pub mod tests;

pub use gallery::{Facets, Key, Only};

pub use super::shell::page::{FILM, LIBRARY, LIBRARY_REST, SHOT};

/// The film's speeds the player offers, slowest first.
pub const SPEEDS: [f64; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
/// What a jump moves, in seconds.
pub const JUMP_S: f64 = 10.0;
/// Halo 2's tick rate, for a film that does not say its own.
pub const DEFAULT_TPS: u16 = 30;

/// One player of a film, as its header names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerRow {
    pub name: String,
    pub team: i32,
    pub score: i64,
}

/// One film file.
#[derive(Clone, Debug, PartialEq)]
pub struct FilmRow {
    pub path: PathBuf,
    /// The data root it is under.
    pub root: PathBuf,
    pub id: String,
    /// The map file stem (`lockout`); empty when the film does not say.
    pub map: String,
    /// The game type (`Slayer`), from the variant, when it names one.
    pub game_type: Option<String>,
    /// The variant's own name.
    pub variant: String,
    /// When the game started, Unix milliseconds (else the file's time).
    pub started_ms: u64,
    pub length_ticks: u64,
    pub tps: u16,
    pub players: Vec<PlayerRow>,
    /// The film file and its `.h2stats`, in bytes.
    pub bytes: u64,
    /// Why the header could not be read; the row still lists.
    pub problem: Option<String>,
    /// Why this machine's game cannot replay the film: it was recorded
    /// before the simulation hooks the last game on its root ran
    /// (`film::installed`). The row lists, with no Watch.
    pub retired: Option<String>,
}

impl FilmRow {
    pub fn seconds(&self) -> f64 {
        self.length_ticks as f64 / f64::from(self.tps.max(1))
    }

    /// The map's name: the game's card for it when given, else its words.
    pub fn map_title(&self, card: Option<&str>) -> String {
        if let Some(name) = card.filter(|n| !n.is_empty()) {
            return name.to_owned();
        }
        if self.map.is_empty() {
            return "Unknown map".into();
        }
        title_words(&self.map)
    }

    pub fn json(&self) -> Value {
        json!({
            "kind": "film",
            "path": self.path.display().to_string(),
            "root": self.root.display().to_string(),
            "id": self.id,
            "map": self.map,
            "game_type": self.game_type,
            "variant": self.variant,
            "started_ms": self.started_ms,
            "date": date_line(self.started_ms),
            "length_ticks": self.length_ticks,
            "ticks_per_second": self.tps,
            "length_s": (self.seconds() * 10.0).round() / 10.0,
            "players": self.players.iter().map(|p| json!({"name": p.name, "team": p.team, "score": p.score})).collect::<Vec<_>>(),
            "bytes": self.bytes,
            "problem": self.problem,
            "retired": self.retired,
        })
    }
}

/// Theater's saved range of a film (`theater_ui::adapter::Clip`): the
/// film's id, its in and out ticks and its title. Clips live in one list
/// per data root, `<root>/films/theater-clips.json`, which Theater's Clips
/// tab and Studio both read and write ([`clips_file`]).
pub use boot::theater_ui::adapter::Clip;

/// The clip list of a data root: Theater's file, shared.
pub fn clips_file(root: &Path) -> PathBuf {
    boot::theater_ui::adapter::clips_path(&root.join("films"))
}

/// One clip, with the film it cuts resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipRow {
    /// The data root whose list holds it.
    pub root: PathBuf,
    /// The clip as the list holds it; its film and range are its identity.
    pub clip: Clip,
    /// The film file it cuts, when that film is on its root.
    pub film_path: Option<PathBuf>,
    pub map: String,
    pub tps: u16,
    /// Why it cannot play: its film is gone, unreadable or retired, or its
    /// range runs past the film's end.
    pub problem: Option<String>,
}

impl ClipRow {
    /// Its page key: its range, then its film's file (its film id when the
    /// file is gone), `clip:<from>-<to>:<film>` (`App::open_page`).
    pub fn id(&self) -> String {
        let film = self.film_path.as_ref().map_or_else(|| self.clip.film.clone(), |p| p.display().to_string());
        format!("clip:{}-{}:{film}", self.clip.from_tick, self.clip.to_tick)
    }

    /// The title Theater shows: the saved one, else the range.
    pub fn title(&self) -> String {
        if !self.clip.title.trim().is_empty() {
            return self.clip.title.clone();
        }
        let tps = f64::from(self.tps.max(1));
        format!("Clip {} \u{2013} {}", clock(self.clip.from_tick as f64 / tps), clock(self.clip.to_tick as f64 / tps))
    }

    pub fn seconds(&self) -> f64 {
        self.clip.to_tick.saturating_sub(self.clip.from_tick) as f64 / f64::from(self.tps.max(1))
    }

    /// The same clip: root, film and range (not the title).
    pub fn is(&self, root: &Path, clip: &Clip) -> bool {
        self.root == root && self.clip.same_range(clip)
    }

    pub fn json(&self) -> Value {
        let tps = f64::from(self.tps.max(1));
        let secs = |t: u64| (t as f64 / tps * 10.0).round() / 10.0;
        json!({
            "kind": "clip",
            "root": self.root.display().to_string(),
            "film": self.clip.film,
            "film_path": self.film_path.as_ref().map(|p| p.display().to_string()),
            "title": self.title(),
            "saved_title": self.clip.title,
            "from_tick": self.clip.from_tick,
            "to_tick": self.clip.to_tick,
            "from_s": secs(self.clip.from_tick),
            "to_s": secs(self.clip.to_tick),
            "length_s": (self.seconds() * 10.0).round() / 10.0,
            "map": self.map,
            "problem": self.problem,
        })
    }
}

/// `root`'s clips with their films found among `films`: a clip whose film
/// is not there, cannot be replayed or is shorter than the clip keeps its
/// row with the reason.
pub fn resolve_clips(root: &Path, clips: Vec<Clip>, films: &[FilmRow]) -> Vec<ClipRow> {
    clips
        .into_iter()
        .map(|clip| {
            let film = films.iter().find(|f| f.root == root && f.id == clip.film);
            let problem = match film {
                None => Some(format!("Its film ({}) is not in {}", clip.film, root.join("films").display())),
                Some(f) => f
                    .problem
                    .clone()
                    .or_else(|| f.retired.clone())
                    .or_else(|| range_problem(clip.from_tick, clip.to_tick, f.length_ticks)),
            };
            ClipRow {
                root: root.to_owned(),
                film_path: film.map(|f| f.path.clone()),
                map: film.map_or_else(String::new, |f| f.map.clone()),
                tps: film.map_or(DEFAULT_TPS, |f| f.tps),
                problem,
                clip,
            }
        })
        .collect()
}

/// Why `from..to` is not a range of a film `length` ticks long (0 when
/// the film does not say).
pub fn range_problem(from: u64, to: u64, length: u64) -> Option<String> {
    if from >= to {
        return Some(format!("The clip's out ({to}) is not after its in ({from})"));
    }
    (length > 0 && to > length).then(|| format!("The clip ends at tick {to}, after the film's end ({length})"))
}

/// Save a clip of `film` from `from` to `to` in its root's list. An empty
/// title takes Theater's "Clip N". A range already saved is refused.
pub fn add_clip(film: &FilmRow, from: u64, to: u64, title: Option<&str>) -> Result<Clip, String> {
    if let Some(why) = film.problem.as_ref().or(film.retired.as_ref()) {
        return Err(why.clone());
    }
    if let Some(why) = range_problem(from, to, film.length_ticks) {
        return Err(why);
    }
    let mut made = None;
    let mut taken = None;
    boot::theater_ui::adapter::update_clips(&clips_file(&film.root), |clips| {
        let clip = Clip { film: film.id.clone(), from_tick: from, to_tick: to, title: String::new() };
        if let Some(old) = clips.iter().find(|c| c.same_range(&clip)) {
            taken = Some(old.title.clone());
            return;
        }
        let n = clips.iter().filter(|c| c.film == film.id).count() + 1;
        let title = title.map(str::trim).filter(|t| !t.is_empty()).map_or_else(|| format!("Clip {n}"), str::to_owned);
        let clip = Clip { title, ..clip };
        clips.push(clip.clone());
        made = Some(clip);
    })?;
    match (made, taken) {
        (Some(clip), _) => Ok(clip),
        (None, Some(title)) => Err(format!("That range is already a clip ({title})")),
        (None, None) => Err("The clip was not saved".into()),
    }
}

/// Rename the clip of `clip`'s film and range in `root`'s list.
pub fn rename_clip(root: &Path, clip: &Clip, title: &str) -> Result<Clip, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A clip's title can't be empty".into());
    }
    let mut renamed = None;
    boot::theater_ui::adapter::update_clips(&clips_file(root), |clips| {
        if let Some(c) = clips.iter_mut().find(|c| c.same_range(clip)) {
            c.title = title.to_owned();
            renamed = Some(c.clone());
        }
    })?;
    renamed.ok_or_else(|| no_clip(root, clip))
}

/// Delete the clip of `clip`'s film and range from `root`'s list. The film
/// stays.
pub fn delete_clip(root: &Path, clip: &Clip) -> Result<(), String> {
    let mut gone = false;
    boot::theater_ui::adapter::update_clips(&clips_file(root), |clips| {
        let before = clips.len();
        clips.retain(|c| !c.same_range(clip));
        gone = clips.len() < before;
    })?;
    if gone { Ok(()) } else { Err(no_clip(root, clip)) }
}

fn no_clip(root: &Path, clip: &Clip) -> String {
    format!("No clip of {} from tick {} to {} in {}", clip.film, clip.from_tick, clip.to_tick, clips_file(root).display())
}

/// A camera pose written into a screenshot: where the eye was, in world
/// units, and where it looked, in radians (yaw about up from +x, pitch up
/// from level), with the horizontal field of view in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

impl Pose {
    /// `x,y,z,yaw,pitch,fov`, as the PNG's `h2:camera` text holds it.
    pub fn text(&self) -> String {
        let [x, y, z] = self.position;
        format!("{x:.4},{y:.4},{z:.4},{:.5},{:.5},{:.2}", self.yaw, self.pitch, self.fov)
    }

    pub fn parse(text: &str) -> Option<Pose> {
        let n: Vec<f32> = text.split(',').map(|v| v.trim().parse().ok()).collect::<Option<_>>()?;
        let [x, y, z, yaw, pitch, fov] = n[..] else { return None };
        n.iter().all(|v| v.is_finite()).then_some(Pose { position: [x, y, z], yaw, pitch, fov })
    }

    pub fn json(&self) -> Value {
        json!({"position": self.position, "yaw": self.yaw, "pitch": self.pitch, "fov": self.fov})
    }
}

/// What a screenshot says about itself (its PNG's `h2:` text chunks).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotMeta {
    pub map: Option<String>,
    pub camera: Option<Pose>,
    pub tick: Option<u64>,
    /// The film it was taken from.
    pub film: Option<String>,
}

impl ShotMeta {
    pub fn read(texts: &[(String, String)]) -> ShotMeta {
        let get = |key: &str| texts.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        ShotMeta {
            map: get(png_meta::MAP).filter(|m| !m.is_empty()).map(str::to_owned),
            camera: get(png_meta::CAMERA).and_then(Pose::parse),
            tick: get(png_meta::TICK).and_then(|t| t.parse().ok()),
            film: get(png_meta::FILM).filter(|f| !f.is_empty()).map(str::to_owned),
        }
    }

    pub fn texts(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(map) = &self.map {
            out.push((png_meta::MAP.to_owned(), map.clone()));
        }
        if let Some(camera) = &self.camera {
            out.push((png_meta::CAMERA.to_owned(), camera.text()));
        }
        if let Some(tick) = self.tick {
            out.push((png_meta::TICK.to_owned(), tick.to_string()));
        }
        if let Some(film) = &self.film {
            out.push((png_meta::FILM.to_owned(), film.clone()));
        }
        out
    }
}

/// One screenshot.
#[derive(Clone, Debug, PartialEq)]
pub struct ShotRow {
    pub path: PathBuf,
    pub root: PathBuf,
    pub bytes: u64,
    /// When it was taken: the name's nanoseconds (`h2-<ns>.png`), else the
    /// file's time, Unix milliseconds.
    pub taken_ms: u64,
    pub width: u32,
    pub height: u32,
    pub meta: ShotMeta,
}

impl ShotRow {
    /// Both map and camera are known: "Open level here" can place the camera.
    pub fn placeable(&self) -> bool {
        self.meta.map.is_some() && self.meta.camera.is_some()
    }

    pub fn json(&self) -> Value {
        json!({
            "kind": "screenshot",
            "path": self.path.display().to_string(),
            "root": self.root.display().to_string(),
            "bytes": self.bytes,
            "taken_ms": self.taken_ms,
            "date": date_line(self.taken_ms),
            "width": self.width,
            "height": self.height,
            "map": self.meta.map,
            "camera": self.meta.camera.map(|c| c.json()),
            "tick": self.meta.tick,
            "film": self.meta.film,
        })
    }
}

/// Which rows the browser shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    All,
    Films,
    Shots,
    /// Theater's saved clips, each a row of its own.
    Clips,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::All, Kind::Films, Kind::Shots, Kind::Clips];
    pub fn name(self) -> &'static str {
        match self {
            Kind::All => "All",
            Kind::Films => "Films",
            Kind::Shots => "Screenshots",
            Kind::Clips => "Clips",
        }
    }
}

/// The browser's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Newest,
    Oldest,
    Largest,
    Longest,
    Map,
}

impl Sort {
    pub const ALL: [Sort; 5] = [Sort::Newest, Sort::Oldest, Sort::Largest, Sort::Longest, Sort::Map];
    pub fn name(self) -> &'static str {
        match self {
            Sort::Newest => "Newest first",
            Sort::Oldest => "Oldest first",
            Sort::Largest => "Largest first",
            Sort::Longest => "Longest first",
            Sort::Map => "By map",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Sort::Newest => "newest",
            Sort::Oldest => "oldest",
            Sort::Largest => "largest",
            Sort::Longest => "longest",
            Sort::Map => "map",
        }
    }
    pub fn parse(id: &str) -> Option<Sort> {
        Sort::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// A row of the browser.
#[derive(Clone, Copy, Debug)]
pub enum Item<'a> {
    Film(&'a FilmRow),
    Shot(&'a ShotRow),
    /// A clip, and its film when that is there.
    Clip(&'a ClipRow, Option<&'a FilmRow>),
}

impl<'a> Item<'a> {
    pub fn key(&self) -> Key {
        match self {
            Item::Film(f) => Key::File(f.path.clone()),
            Item::Shot(s) => Key::File(s.path.clone()),
            Item::Clip(c, _) => Key::of_clip(c),
        }
    }
    /// Its file; a clip's is its film's, or its folder's when that is gone.
    pub fn path(&self) -> &'a Path {
        match self {
            Item::Film(f) => &f.path,
            Item::Shot(s) => &s.path,
            Item::Clip(c, _) => c.film_path.as_deref().unwrap_or(&c.root),
        }
    }
    /// The film it is, or is cut from.
    pub fn film(&self) -> Option<&'a FilmRow> {
        match self {
            Item::Film(f) => Some(f),
            Item::Shot(_) => None,
            Item::Clip(_, film) => *film,
        }
    }
    pub fn root(&self) -> &'a Path {
        match self {
            Item::Film(f) => &f.root,
            Item::Shot(s) => &s.root,
            Item::Clip(c, _) => &c.root,
        }
    }
    pub fn time_ms(&self) -> u64 {
        match self {
            Item::Film(f) => f.started_ms,
            Item::Shot(s) => s.taken_ms,
            Item::Clip(_, film) => film.map_or(0, |f| f.started_ms),
        }
    }
    pub fn bytes(&self) -> u64 {
        match self {
            Item::Film(f) => f.bytes,
            Item::Shot(s) => s.bytes,
            Item::Clip(..) => 0,
        }
    }
    pub fn map(&self) -> &'a str {
        match self {
            Item::Film(f) => &f.map,
            Item::Shot(s) => s.meta.map.as_deref().unwrap_or(""),
            Item::Clip(c, _) => &c.map,
        }
    }
    fn seconds(&self) -> f64 {
        match self {
            Item::Film(f) => f.seconds(),
            Item::Shot(_) => 0.0,
            Item::Clip(c, _) => c.seconds(),
        }
    }
    /// The words a search matches: the map, game type, variant, players,
    /// file name and date.
    fn words(&self) -> String {
        let name = self.path().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut words = vec![name, date_line(self.time_ms())];
        match self {
            Item::Film(f) => {
                words.extend([f.map.clone(), title_words(&f.map), f.variant.clone()]);
                words.extend(f.game_type.clone());
                words.extend(f.players.iter().map(|p| p.name.clone()));
            }
            Item::Shot(s) => {
                words.push("screenshot".into());
                words.extend(s.meta.map.iter().flat_map(|m| [m.clone(), title_words(m)]));
            }
            Item::Clip(c, film) => {
                words.extend([c.title(), c.map.clone(), title_words(&c.map)]);
                words.extend(film.iter().flat_map(|f| f.players.iter().map(|p| p.name.clone())));
            }
        }
        words.join(" ").to_lowercase()
    }
}

/// A finished scan.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub roots: Vec<PathBuf>,
    pub films: Vec<FilmRow>,
    pub shots: Vec<ShotRow>,
    /// Every root's saved clips, their films resolved.
    pub clips: Vec<ClipRow>,
    /// A root's clip list that could not be read, and why.
    pub clip_problems: Vec<(PathBuf, String)>,
}

/// The data roots to list: the active one, then `data` and `data-vr`
/// beside it, each only if it exists.
pub fn data_roots(active: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if active.is_dir() {
        roots.push(active.to_owned());
    }
    if let Some(parent) = active.parent() {
        for name in ["data", "data-vr"] {
            let root = parent.join(name);
            if root.is_dir() && !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

/// The folders of a root that hold screenshots.
pub fn shot_dirs(root: &Path) -> [PathBuf; 2] {
    [root.join("screenshots"), root.join("films").join("screenshots")]
}

/// Every film and screenshot under `roots`, newest first.
pub fn scan(roots: &[PathBuf]) -> Scan {
    let mut out = Scan { roots: roots.to_vec(), ..Scan::default() };
    for root in roots {
        for path in files(&root.join("films"), "h2film") {
            out.films.push(read_film(&path, root));
        }
        for dir in shot_dirs(root) {
            for path in files(&dir, "png") {
                if let Some(row) = read_shot(&path, root) {
                    out.shots.push(row);
                }
            }
        }
    }
    out.films.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then(a.path.cmp(&b.path)));
    out.shots.sort_by(|a, b| b.taken_ms.cmp(&a.taken_ms).then(a.path.cmp(&b.path)));
    for root in roots {
        match boot::theater_ui::adapter::load_clips(&clips_file(root)) {
            Ok(clips) => out.clips.extend(resolve_clips(root, clips, &out.films)),
            Err(why) => out.clip_problems.push((clips_file(root), why)),
        }
    }
    sort_clips(&mut out.clips, &out.films);
    out
}

/// Clips by their film, newest film first, then by their in tick.
fn sort_clips(clips: &mut [ClipRow], films: &[FilmRow]) {
    let started = |c: &ClipRow| c.film_path.as_ref().and_then(|p| films.iter().find(|f| &f.path == p)).map_or(0, |f| f.started_ms);
    clips.sort_by(|a, b| {
        started(b)
            .cmp(&started(a))
            .then_with(|| a.clip.film.cmp(&b.clip.film))
            .then(a.clip.from_tick.cmp(&b.clip.from_tick))
            .then(a.clip.to_tick.cmp(&b.clip.to_tick))
    });
}

fn files(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)))
        .collect();
    out.sort();
    out
}

fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// The film file `path`'s row: its header and its stats' summary, read
/// without inflating a tick. An unreadable film still lists, with why.
/// Why the game on `root` cannot replay `entry`: it was recorded before
/// the simulation hooks the last game there ran (`film::installed`).
fn retired(entry: &film::LibraryEntry, root: &Path) -> Option<String> {
    film::installed::read_hooks(root)
        .filter(|hooks| entry.predates(hooks))
        .map(|_| film::installed::OLDER_HOOKS.to_owned())
}

pub fn read_film(path: &Path, root: &Path) -> FilmRow {
    let bytes = size_of(path) + size_of(&path.with_extension("h2stats"));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut row = FilmRow {
        path: path.to_owned(),
        root: root.to_owned(),
        id: stem,
        map: String::new(),
        game_type: None,
        variant: String::new(),
        started_ms: modified_ms(path),
        length_ticks: 0,
        tps: DEFAULT_TPS,
        players: Vec::new(),
        bytes,
        problem: None,
        retired: None,
    };
    match film::LibraryEntry::read(path) {
        Ok(entry) => {
            row.retired = retired(&entry, root);
            let summary = entry.summary.clone();
            let meta = entry.meta;
            row.id = meta.id;
            row.map = meta.map;
            row.variant = meta.variant;
            if meta.started_ms > 0 {
                row.started_ms = meta.started_ms;
            }
            row.length_ticks = meta.length_ticks;
            row.tps = entry.ticks_per_second.filter(|t| *t > 0).unwrap_or(DEFAULT_TPS);
            row.players = meta
                .players
                .into_iter()
                .map(|p| PlayerRow { name: p.name, team: p.team, score: p.score })
                .collect();
            if let Some(s) = summary {
                if row.map.is_empty() {
                    row.map = s.level.clone();
                }
                if !s.game_type.is_empty() {
                    row.game_type = Some(title_words(&s.game_type));
                }
                if row.variant.is_empty() {
                    row.variant = s.variant_name.clone();
                }
                // The summary's scoreboard is the final one.
                if !s.players.is_empty() {
                    row.players = s
                        .players
                        .iter()
                        .map(|p| PlayerRow { name: p.name.clone(), team: p.team, score: p.score })
                        .collect();
                }
            }
            if row.game_type.is_none() {
                row.game_type = boot::theater_ui::adapter::game_type(&row.variant);
            }
            // Strip the map's folders: `scenarios\multi\lockout\lockout`.
            if let Some(last) = row.map.rsplit(['\\', '/']).next() {
                row.map = last.to_owned();
            }
        }
        Err(e) => row.problem = Some(format!("{e:#}")),
    }
    row
}

/// The screenshot `path`'s row: its size from the PNG's header and its
/// `h2:` text. `None` for a file that is not a PNG.
pub fn read_shot(path: &Path, root: &Path) -> Option<ShotRow> {
    let read = png_meta::read(path).ok()?;
    let taken_ms = path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("h2-"))
        .and_then(|n| n.parse::<u128>().ok())
        .map(|ns| (ns / 1_000_000) as u64)
        .filter(|ms| *ms > 0)
        .unwrap_or_else(|| modified_ms(path));
    Some(ShotRow {
        path: path.to_owned(),
        root: root.to_owned(),
        bytes: size_of(path),
        taken_ms,
        width: read.width,
        height: read.height,
        meta: ShotMeta::read(&read.texts),
    })
}

/// Delete a film: the film file, its stats and its pin.
pub fn delete_film(path: &Path) -> Result<(), String> {
    for extra in [path.with_extension("h2stats"), path.with_extension("h2film.saved")] {
        match std::fs::remove_file(&extra) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{}: {e}", extra.display()));
            }
            _ => {}
        }
    }
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A path the browser lists, and only those: a delete never reaches
/// another file.
fn listed(films: &Films, path: &Path) -> bool {
    films.films.iter().any(|f| f.path == path) || films.shots.iter().any(|s| s.path == path)
}

/// Words with their first letter raised: `zanzibar` is `Zanzibar`.
pub fn title_words(text: &str) -> String {
    boot::theater_ui::adapter::title_words(text)
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Bytes as the Finder says them: `38.7 MB`.
pub fn size_line(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}

/// The local calendar day and time of Unix milliseconds:
/// `(year, month 1-12, day, hour, minute)`.
pub fn local_time(ms: u64) -> (i64, u32, u32, u32, u32) {
    let secs = (ms / 1000) as i64;
    #[cfg(unix)]
    {
        // SAFETY: localtime_r writes the whole tm it is given.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let t: libc::time_t = secs as libc::time_t;
        if !unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return (
                i64::from(tm.tm_year) + 1900,
                (tm.tm_mon + 1) as u32,
                tm.tm_mday as u32,
                tm.tm_hour as u32,
                tm.tm_min as u32,
            );
        }
    }
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (y, m, d) = civil(days);
    (y, m, d, (rest / 3600) as u32, ((rest / 60) % 60) as u32)
}

/// The civil date of days since 1970-01-01 (Howard Hinnant's algorithm).
pub(super) fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `3 Dec 2026, 10:11`.
pub fn date_line(ms: u64) -> String {
    if ms == 0 {
        return "Unknown date".into();
    }
    let (y, m, d, h, min) = local_time(ms);
    format!("{d} {} {y}, {h:02}:{min:02}", MONTHS[(m as usize).clamp(1, 12) - 1])
}

/// The heading of the day a row falls in: `Today`, `Yesterday`, else
/// `Thursday 3 December` (with the year when it is not this one).
pub fn day_heading(ms: u64, now_ms: u64) -> String {
    if ms == 0 {
        return "Unknown date".into();
    }
    let day = |ms: u64| {
        let (y, m, d, ..) = local_time(ms);
        (y, m, d)
    };
    let (y, m, d) = day(ms);
    if (y, m, d) == day(now_ms) {
        return "Today".into();
    }
    if (y, m, d) == day(now_ms.saturating_sub(86_400_000)) {
        return "Yesterday".into();
    }
    const LONG: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ];
    // 1970-01-01 was a Thursday.
    let days = civil_days(y, m, d);
    let weekday = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"][days.rem_euclid(7) as usize];
    let month = LONG[(m as usize).clamp(1, 12) - 1];
    if y == day(now_ms).0 {
        format!("{weekday} {d} {month}")
    } else {
        format!("{weekday} {d} {month} {y}")
    }
}

/// Days since 1970-01-01 of a civil date.
pub(super) fn civil_days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// What the browser or the API asks the film session to do
/// (`pair::Request::Film`, answered by `play::film`).
#[derive(Clone, Debug, PartialEq)]
pub enum FilmOp {
    /// Start the session on this film: the game replays it from its game
    /// start, on the film's map.
    Open(PathBuf, Option<Stamp>),
    Play,
    Pause,
    Seek(u64),
    Speed(f64),
    /// Step this many ticks; the film is paused first.
    Step(u64),
    Camera(CameraRequest),
    /// Save the picture shown as a screenshot, with the map, tick and
    /// camera written into it.
    Screenshot,
    /// End the film's session.
    Close,
}

impl FilmOp {
    /// The `theater.*` method it is.
    pub fn method(&self) -> Option<&'static str> {
        use agent_proto::theater as t;
        Some(match self {
            FilmOp::Play => t::PLAY,
            FilmOp::Pause => t::PAUSE,
            FilmOp::Seek(_) => t::SEEK,
            FilmOp::Speed(_) => t::SPEED,
            FilmOp::Step(_) => t::STEP,
            FilmOp::Camera(_) => t::CAMERA,
            FilmOp::Screenshot => t::SCREENSHOT,
            FilmOp::Open(..) | FilmOp::Close => return None,
        })
    }

    /// Its parameters on the wire.
    pub fn params(&self) -> Value {
        match self {
            FilmOp::Seek(tick) => json!({"tick": tick}),
            FilmOp::Speed(speed) => json!({"speed": speed}),
            FilmOp::Step(ticks) => json!({"ticks": ticks}),
            FilmOp::Camera(c) => c.params(),
            _ => json!({}),
        }
    }
}

/// A camera the player is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraRequest {
    pub mode: CameraMode,
    /// A player of the film, by name: the one followed or looked through.
    pub player: Option<String>,
    /// Free camera: yaw and pitch offsets, radians.
    pub look: [f32; 2],
    /// Free camera: strafe, forward and rise, world units.
    pub movement: [f32; 3],
}

impl CameraRequest {
    pub fn mode(mode: CameraMode, player: Option<String>) -> Self {
        CameraRequest { mode, player, look: [0.0; 2], movement: [0.0; 3] }
    }

    fn params(&self) -> Value {
        let mut p = json!({"mode": self.mode});
        if let Some(player) = &self.player {
            p["player"] = json!(player);
        }
        if self.look != [0.0; 2] {
            p["look"] = json!(self.look);
        }
        if self.movement != [0.0; 3] {
            p["movement"] = json!(self.movement);
        }
        p
    }
}

/// Where the film's session is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    /// No film is playing.
    #[default]
    Idle,
    /// The game is starting on the film's map.
    Starting,
    /// The player answers `theater.state`.
    Playing,
    /// The session ended; why, when it did not end on request.
    Ended(Option<String>),
}

/// The film player: the film open, and what its session last said.
#[derive(Clone, Debug, Default)]
pub struct Player {
    pub film: Option<FilmRow>,
    pub phase: Phase,
    /// The latest `theater.state`.
    pub state: Option<State>,
    pub state_at: Option<Instant>,
    /// The longest distance seen for the jump in progress, by target: a
    /// jump's progress is the part of it run.
    seek_span: Option<(u64, u64)>,
    /// The camera asked for last (the state names the one in use).
    pub camera: Option<CameraRequest>,
    /// The latest refusal or problem, in the editor's words.
    pub note: Option<String>,
    /// The last screenshot captured from the film.
    pub last_shot: Option<PathBuf>,
    /// The picture area's size in pixels, as the window last drew it: the
    /// film's hidden window opens at it.
    pub view_size: Option<[u32; 2]>,
    /// The clip being played: the film seeks to its in and pauses at its
    /// out.
    pub clip: Option<ClipPlay>,
}

/// A clip the player plays: its range, and how far the play has got.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPlay {
    pub root: PathBuf,
    pub clip: Clip,
    pub title: String,
    /// The seek to the clip's in has been sent.
    pub sought: bool,
    /// The film reached the clip's out and was paused there.
    pub ended: bool,
}

impl ClipPlay {
    pub fn of(row: &ClipRow) -> Self {
        ClipPlay { root: row.root.clone(), clip: row.clip.clone(), title: row.title(), sought: false, ended: false }
    }
}

/// A jump in progress, as the transport says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Seeking {
    pub target: u64,
    pub source: SeekSource,
    /// 0 to 1.
    pub progress: f32,
}

impl Seeking {
    /// What the progress line says, in the editor's words.
    pub fn line(&self, tps: u16) -> String {
        let at = clock(self.target as f64 / f64::from(tps.max(1)));
        match self.source {
            SeekSource::Boot => format!("Starting the film's game again and running to {at}"),
            SeekSource::Forward => format!("Running forward to {at}"),
            SeekSource::Ring => format!("Jumping back to {at}"),
        }
    }
}

impl Player {
    /// The player on `film`, not playing.
    pub fn idle(film: FilmRow, view_size: Option<[u32; 2]>) -> Self {
        Player { film: Some(film), view_size, ..Player::default() }
    }

    /// Take a new `theater.state`.
    pub fn take_state(&mut self, state: State, now: Instant) {
        match (&state.seek, state.seeking) {
            (Some(seek), true) => {
                let span = match self.seek_span {
                    Some((target, span)) if target == seek.target => span.max(seek.remaining_ticks),
                    _ => seek.remaining_ticks,
                };
                self.seek_span = Some((seek.target, span.max(1)));
            }
            _ => self.seek_span = None,
        }
        self.state = Some(state);
        self.state_at = Some(now);
        self.phase = Phase::Playing;
    }

    /// The jump being served, if one is.
    pub fn seeking(&self) -> Option<Seeking> {
        let state = self.state.as_ref()?;
        let seek = state.seek.as_ref().filter(|_| state.seeking)?;
        let span = self.seek_span.filter(|(t, _)| *t == seek.target).map_or(1, |(_, s)| s);
        let progress = 1.0 - seek.remaining_ticks as f32 / span.max(1) as f32;
        Some(Seeking { target: seek.target, source: seek.source, progress: progress.clamp(0.0, 1.0) })
    }

    /// What the clip being played needs after a new state: the seek to its
    /// in once the film first answers, then a pause when the film runs to
    /// its out. A seek back inside the range arms the stop again.
    pub fn clip_step(&mut self) -> Option<FilmOp> {
        let state = self.state.clone()?;
        let clip = self.clip.as_mut()?;
        let (from, to) = (clip.clip.from_tick, clip.clip.to_tick);
        if !clip.sought {
            clip.sought = true;
            clip.ended = false;
            return Some(FilmOp::Seek(from));
        }
        if state.seeking {
            return None;
        }
        if state.tick < to {
            clip.ended = false;
            return None;
        }
        if clip.ended {
            return None;
        }
        clip.ended = true;
        (!state.paused).then_some(FilmOp::Pause)
    }

    /// Play the clip again from its in: the ops to send.
    pub fn replay_clip(&mut self) -> Vec<FilmOp> {
        let Some(clip) = self.clip.as_mut() else { return Vec::new() };
        clip.sought = true;
        clip.ended = false;
        self.note = None;
        vec![FilmOp::Seek(clip.clip.from_tick), FilmOp::Play]
    }

    pub fn tps(&self) -> u16 {
        self.film.as_ref().map_or(DEFAULT_TPS, |f| f.tps)
    }

    /// The tick shown and the film's length, in ticks.
    pub fn position(&self) -> (u64, u64) {
        match &self.state {
            Some(s) => (s.tick, s.length_ticks.max(1)),
            None => (0, self.film.as_ref().map_or(1, |f| f.length_ticks.max(1))),
        }
    }

    pub fn json(&self) -> Value {
        let phase = match &self.phase {
            Phase::Idle => json!("idle"),
            Phase::Starting => json!("starting"),
            Phase::Playing => json!("playing"),
            Phase::Ended(why) => json!({"ended": why}),
        };
        let (tick, length) = self.position();
        json!({
            "film": self.film.as_ref().map(|f| f.path.display().to_string()),
            "phase": phase,
            "tick": tick,
            "length_ticks": length,
            "paused": self.state.as_ref().map(|s| s.paused),
            "speed": self.state.as_ref().map(|s| s.speed),
            "camera": self.state.as_ref().map(|s| s.camera),
            "camera_player": self.state.as_ref().and_then(|s| s.camera_player.clone()),
            "seeking": self.seeking().map(|s| json!({
                "target": s.target,
                "progress": s.progress,
                "line": s.line(self.tps()),
            })),
            "note": self.note,
            "last_shot": self.last_shot.as_ref().map(|p| p.display().to_string()),
            "clip": self.clip.as_ref().map(|c| json!({
                "root": c.root.display().to_string(),
                "film": c.clip.film,
                "title": c.title,
                "from_tick": c.clip.from_tick,
                "to_tick": c.clip.to_tick,
                "ended": c.ended,
            })),
        })
    }
}

/// A picture decoded off the UI thread, for a thumbnail or the viewer.
pub struct Decoded {
    pub path: PathBuf,
    /// Thumbnail (`true`) or the whole picture.
    pub thumb: bool,
    pub picture: Result<Arc<Picture>, String>,
}

/// The longest edge of a thumbnail, in pixels.
pub const THUMB_EDGE: u32 = 480;

/// Decode `path`, whole or as a thumbnail.
pub fn decode(path: &Path, thumb: bool) -> Result<Arc<Picture>, String> {
    let image = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let image = if thumb { image.thumbnail(THUMB_EDGE, THUMB_EDGE) } else { image };
    let rgba = image.to_rgba8();
    let (w, h) = rgba.dimensions();
    crate::app::map_cards::picture(w, h, rgba.into_raw()).ok_or_else(|| "an empty picture".to_owned())
}

/// The pictures being decoded and those done.
#[derive(Default)]
pub struct Pictures {
    asked: std::collections::HashSet<(PathBuf, bool)>,
    done: std::collections::HashMap<(PathBuf, bool), Result<Arc<Picture>, String>>,
    sender: Option<mpsc::Sender<(PathBuf, bool)>>,
    results: Option<mpsc::Receiver<Decoded>>,
}

impl Pictures {
    /// The picture of `path`, once decoded; the first ask starts it.
    pub fn get(&mut self, path: &Path, thumb: bool) -> Option<&Result<Arc<Picture>, String>> {
        self.poll();
        let key = (path.to_owned(), thumb);
        if !self.done.contains_key(&key) && self.asked.insert(key.clone()) {
            self.sender().send(key.clone()).ok();
        }
        self.done.get(&key)
    }

    /// A picture given whole (a test's, or one just captured).
    pub fn put(&mut self, path: &Path, thumb: bool, picture: Arc<Picture>) {
        self.done.insert((path.to_owned(), thumb), Ok(picture));
    }

    /// Forget a file's pictures (it was deleted or written again).
    pub fn forget(&mut self, path: &Path) {
        self.done.retain(|(p, _), _| p != path);
        self.asked.retain(|(p, _)| p != path);
    }

    /// Decodes are running.
    pub fn busy(&self) -> bool {
        self.asked.len() > self.done.len()
    }

    fn poll(&mut self) {
        let Some(rx) = &self.results else { return };
        while let Ok(d) = rx.try_recv() {
            self.done.insert((d.path, d.thumb), d.picture);
        }
    }

    fn sender(&mut self) -> &mpsc::Sender<(PathBuf, bool)> {
        self.sender.get_or_insert_with(|| {
            let (ask, asks) = mpsc::channel::<(PathBuf, bool)>();
            let (tell, told) = mpsc::channel();
            self.results = Some(told);
            std::thread::Builder::new()
                .name("films-decode".into())
                .spawn(move || {
                    while let Ok((path, thumb)) = asks.recv() {
                        let picture = decode(&path, thumb);
                        if tell.send(Decoded { path, thumb, picture }).is_err() {
                            break;
                        }
                    }
                })
                .expect("films decode thread");
            ask
        })
    }
}

/// The document.
#[derive(Default)]
pub struct Films {
    pub roots: Vec<PathBuf>,
    pub films: Vec<FilmRow>,
    pub shots: Vec<ShotRow>,
    /// Every root's saved clips (Theater's lists), their films resolved.
    pub clips: Vec<ClipRow>,
    /// A root's clip list that could not be read, and why.
    pub clip_problems: Vec<(PathBuf, String)>,
    /// The clip to play once its film opens (kept through the "Stop the
    /// running game?" question).
    pub(crate) pending_clip: Option<ClipPlay>,
    /// A scan has finished at least once.
    pub scanned: bool,
    scanning: Option<mpsc::Receiver<Scan>>,
    pub search: String,
    pub kind: Kind,
    pub sort: Sort,
    pub only: Only,
    /// What is picked, and the last one picked, which the page is about.
    picked: std::collections::BTreeSet<Key>,
    lead: Option<Key>,
    /// The edits of clips that can be taken back.
    steps: gallery::Steps,
    /// The game the owner is being asked to stop for this film.
    pub(crate) confirm_watch: Option<(PathBuf, Stamp)>,
    /// The session actually launched for a film. Its own replay needs no prompt.
    pub(crate) film_session: Option<Stamp>,
    pub player: Player,
    /// "Open level here": the camera to place once the map is open.
    pub pending_camera: Option<(String, Pose)>,
    /// The latest thing done or refused, in the editor's words.
    pub notice: Option<String>,
    pub pictures: Pictures,
}

impl Films {
    /// Read every root again, on a thread; the rows change when it is done.
    pub fn rescan(&mut self, active: &Path) {
        let roots = data_roots(active);
        let (tx, rx) = mpsc::channel();
        self.scanning = Some(rx);
        std::thread::Builder::new()
            .name("films-scan".into())
            .spawn(move || {
                let _ = tx.send(scan(&roots));
            })
            .ok();
    }

    /// Read every root now (the agent API's lists).
    pub fn rescan_now(&mut self, active: &Path) {
        self.scanning = None;
        self.take(scan(&data_roots(active)));
    }

    /// Whether a scan is running.
    pub fn scanning(&self) -> bool {
        self.scanning.is_some()
    }

    /// Take a finished scan, if one is.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.scanning else { return false };
        match rx.try_recv() {
            Ok(scan) => {
                self.scanning = None;
                self.take(scan);
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scanning = None;
                false
            }
        }
    }

    /// Set the rows (a scan's, or a test's).
    pub fn take(&mut self, scan: Scan) {
        self.roots = scan.roots;
        self.films = scan.films;
        self.shots = scan.shots;
        self.clips = scan.clips;
        self.clip_problems = scan.clip_problems;
        self.scanned = true;
        self.settle_picked();
    }

    pub fn film(&self, path: &Path) -> Option<&FilmRow> {
        self.films.iter().find(|f| f.path == path)
    }

    pub fn shot(&self, path: &Path) -> Option<&ShotRow> {
        self.shots.iter().find(|s| s.path == path)
    }

    /// The rows the page shows: the kind, the search, what it is narrowed
    /// to, then the order.
    pub fn items(&self) -> Vec<Item<'_>> {
        self.rows(true)
    }

    /// The same, narrowed or not.
    fn rows(&self, narrowed: bool) -> Vec<Item<'_>> {
        let mut items: Vec<Item<'_>> = Vec::new();
        match self.kind {
            Kind::All => {
                items.extend(self.films.iter().map(Item::Film));
                items.extend(self.shots.iter().map(Item::Shot));
            }
            Kind::Films => items.extend(self.films.iter().map(Item::Film)),
            Kind::Shots => items.extend(self.shots.iter().map(Item::Shot)),
            Kind::Clips => items.extend(self.clips.iter().map(|c| Item::Clip(c, c.film_path.as_ref().and_then(|p| self.film(p))))),
        }
        if narrowed {
            items.retain(|i| self.only.keeps(i));
        }
        let terms: Vec<String> = self.search.split_whitespace().map(str::to_lowercase).collect();
        if !terms.is_empty() {
            items.retain(|i| {
                let mut words = i.words();
                // A film is found by its clips' titles too.
                if let Item::Film(f) = i {
                    for c in self.clips_of(f) {
                        words.push(' ');
                        words.push_str(&c.title().to_lowercase());
                    }
                }
                terms.iter().all(|t| words.contains(t.as_str()))
            });
        }
        sort_items(&mut items, self.sort);
        items
    }

    /// The screenshots in the browser's order, for the viewer's previous
    /// and next.
    pub fn shot_neighbours(&self, path: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
        let items: Vec<PathBuf> = self
            .items()
            .into_iter()
            .filter_map(|i| match i {
                Item::Shot(s) => Some(s.path.clone()),
                Item::Film(_) | Item::Clip(..) => None,
            })
            .collect();
        let Some(at) = items.iter().position(|p| p == path) else { return (None, None) };
        (at.checked_sub(1).map(|i| items[i].clone()), items.get(at + 1).cloned())
    }

    /// Delete a listed film or screenshot.
    pub fn delete(&mut self, path: &Path) -> Result<(), String> {
        if !listed(self, path) {
            return Err(format!("{} is not a listed film or screenshot", path.display()));
        }
        if self.film(path).is_some() {
            if self.player.film.as_ref().is_some_and(|f| f.path == path) && self.player.phase != Phase::Idle {
                return Err("This film is playing: close the player first".into());
            }
            delete_film(path)?;
            self.films.retain(|f| f.path != path);
        } else {
            std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            self.shots.retain(|s| s.path != path);
        }
        self.pictures.forget(path);
        self.settle_picked();
        Ok(())
    }

    /// Counts per kind, for the browser's segments.
    pub fn counts(&self) -> [usize; 3] {
        [self.films.len() + self.shots.len(), self.films.len(), self.shots.len()]
    }

    /// The clips of `film`, in order.
    pub fn clips_of(&self, film: &FilmRow) -> Vec<&ClipRow> {
        self.clips.iter().filter(|c| c.root == film.root && c.clip.film == film.id).collect()
    }

    /// The clip of `clip`'s film and range in `root`'s list.
    pub fn clip(&self, root: &Path, clip: &Clip) -> Option<&ClipRow> {
        self.clips.iter().find(|c| c.is(root, clip))
    }

    /// The listed clips matching `search` (title, map, film id), all when
    /// it is empty.
    pub fn find_clips(&self, search: &str) -> Vec<&ClipRow> {
        let terms: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
        self.clips
            .iter()
            .filter(|c| {
                let words = format!("{} {} {} {}", c.title(), c.map, title_words(&c.map), c.clip.film).to_lowercase();
                terms.iter().all(|t| words.contains(t.as_str()))
            })
            .collect()
    }

    /// Read `root`'s clip list again, after an edit.
    pub fn reload_clips(&mut self, root: &Path) {
        self.clips.retain(|c| c.root != root);
        self.clip_problems.retain(|(p, _)| *p != clips_file(root));
        match boot::theater_ui::adapter::load_clips(&clips_file(root)) {
            Ok(clips) => {
                let rows = resolve_clips(root, clips, &self.films);
                self.clips.extend(rows);
            }
            Err(why) => self.clip_problems.push((clips_file(root), why)),
        }
        sort_clips(&mut self.clips, &self.films);
    }

    /// Save a clip of the film at `path`; the list is read again.
    pub fn add_clip(&mut self, path: &Path, from: u64, to: u64, title: Option<&str>) -> Result<ClipRow, String> {
        let film = match self.film(path) {
            Some(f) => f.clone(),
            None => {
                let root = path.parent().and_then(Path::parent).unwrap_or(Path::new("")).to_owned();
                read_film(path, &root)
            }
        };
        let clip = self.clip_edit(&film.root, "save a clip", || add_clip(&film, from, to, title))?;
        self.clip(&film.root, &clip)
            .cloned()
            .or_else(|| resolve_clips(&film.root, vec![clip], std::slice::from_ref(&film)).pop())
            .ok_or_else(|| "The clip was saved but not listed".into())
    }

    /// Rename a listed clip.
    pub fn rename_clip(&mut self, root: &Path, clip: &Clip, title: &str) -> Result<ClipRow, String> {
        let renamed = self.clip_edit(root, "rename a clip", || rename_clip(root, clip, title))?;
        if let Some(play) = self.player.clip.as_mut().filter(|p| p.root == root && p.clip.same_range(clip)) {
            play.title = renamed.title.clone();
            play.clip.title = renamed.title.clone();
        }
        self.clip(root, &renamed).cloned().ok_or_else(|| no_clip(root, clip))
    }

    /// Delete a listed clip; its film stays. The player stops treating it
    /// as a clip.
    pub fn delete_clip(&mut self, root: &Path, clip: &Clip) -> Result<(), String> {
        self.clip_edit(root, "delete a clip", || delete_clip(root, clip))?;
        if self.player.clip.as_ref().is_some_and(|p| p.root == root && p.clip.same_range(clip)) {
            self.player.clip = None;
        }
        self.settle_picked();
        Ok(())
    }
}

fn sort_items(items: &mut [Item<'_>], sort: Sort) {
    match sort {
        Sort::Newest => items.sort_by_key(|i| std::cmp::Reverse(i.time_ms())),
        Sort::Oldest => items.sort_by_key(|i| i.time_ms()),
        Sort::Largest => items.sort_by_key(|i| std::cmp::Reverse(i.bytes())),
        Sort::Longest => items.sort_by(|a, b| b.seconds().total_cmp(&a.seconds()).then(b.time_ms().cmp(&a.time_ms()))),
        Sort::Map => items.sort_by(|a, b| a.map().cmp(b.map()).then(b.time_ms().cmp(&a.time_ms()))),
    }
}

/// The editor camera that looks as the game's camera `pose` did: the eye
/// at its position, looking along its yaw and pitch.
pub fn editor_camera(pose: &Pose, mut camera: scenario_edit::geometry::Camera) -> scenario_edit::geometry::Camera {
    // The game looks along (cos yaw cos pitch, sin yaw cos pitch, sin
    // pitch); the editor's orbit looks along (-cos yaw cos pitch,
    // -sin yaw cos pitch, -sin pitch) at its target.
    let distance = 4.0;
    let (sy, cy) = pose.yaw.sin_cos();
    let (sp, cp) = pose.pitch.sin_cos();
    let forward = [cy * cp, sy * cp, sp];
    camera.exact = None;
    camera.ortho = None;
    camera.yaw = pose.yaw + std::f32::consts::PI;
    camera.pitch = (-pose.pitch).clamp(-1.55, 1.55);
    camera.distance = distance;
    camera.target = [
        pose.position[0] + forward[0] * distance,
        pose.position[1] + forward[1] * distance,
        pose.position[2] + forward[2] * distance,
    ];
    camera
}

/// What opening `path` from the Finder or the command line does: a film
/// plays, a screenshot (a PNG in a data root's screenshots folder) shows in
/// the viewer; anything else is not Films & Screenshots'.
pub fn opens(path: &Path) -> Option<crate::app::Action> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !path.is_file() {
        return None;
    }
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    match ext.as_str() {
        "h2film" => Some(crate::app::Action::OpenFilm(path)),
        "png" if path.parent().and_then(Path::file_name).is_some_and(|n| n == "screenshots") => {
            Some(crate::app::Action::OpenShot(path))
        }
        _ => None,
    }
}

impl crate::app::App {
    /// The browser's address in front, after a scan.
    pub fn open_films(&mut self) {
        self.frame.peek = None;
        if !self.films.scanned && !self.films.scanning() {
            let root = self.data_root();
            self.films.rescan(&root);
        }
        self.frame.chain.open(crate::app::frame::Link {
            address: crate::app::graph::Address::Other { kind: LIBRARY.into(), rest: LIBRARY_REST.into() },
            lens: "primary".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
    }

    /// Replaying a film does not replace an editing session.
    pub(crate) fn film_replacement(&self) -> Result<Option<Stamp>, &'static str> {
        let resolver = &self.pairing.resolver;
        let Some(stamp) = resolver.stamp() else { return Ok(None) };
        resolver.may_stop()?;
        Ok((self.films.film_session != Some(stamp)).then_some(stamp))
    }

    /// The film's page, with nothing started: **Play** there starts it. A
    /// film that plays goes on.
    pub fn show_film(&mut self, path: &Path) {
        self.frame.peek = None;
        self.leave_home();
        self.films.pick(Some(path.to_owned().into()));
        self.frame.chain.open(crate::app::frame::Link {
            address: crate::app::graph::Address::Other { kind: FILM.into(), rest: path.display().to_string() },
            lens: "primary".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
    }

    pub fn open_film(&mut self, path: &Path) {
        self.films.pending_clip = None;
        self.request_film(path, None);
    }

    /// Play a clip: its film opens in the player (asking first, as a film
    /// does, before it stops a running game), seeks to the clip's in and
    /// pauses at its out. A clip whose film is playing seeks at once.
    pub fn open_clip(&mut self, row: &ClipRow) -> Result<(), String> {
        self.request_clip(row, None)
    }

    /// [`Self::open_clip`] with the API's approval to replace `approved`.
    pub(crate) fn request_clip(&mut self, row: &ClipRow, approved: Option<Stamp>) -> Result<(), String> {
        if let Some(why) = &row.problem {
            return Err(why.clone());
        }
        let path = row.film_path.clone().ok_or_else(|| format!("Its film ({}) is not listed", row.clip.film))?;
        let player = &mut self.films.player;
        let same_film = player.film.as_ref().is_some_and(|f| f.path == path);
        if same_film && player.phase == Phase::Playing {
            player.clip = Some(ClipPlay::of(row));
            for op in player.replay_clip() {
                self.film_op(op);
            }
            return Ok(());
        }
        self.films.pending_clip = Some(ClipPlay::of(row));
        self.request_film(&path, approved);
        Ok(())
    }

    /// A click, a double-click and a file opened from Finder all enter here.
    /// The API checks for explicit replacement before calling this method.
    pub(crate) fn request_film(&mut self, path: &Path, approved: Option<Stamp>) {
        self.films.confirm_watch = None;
        self.frame.peek = None;
        self.leave_home();
        let root = path.parent().and_then(Path::parent).unwrap_or(Path::new("")).to_owned();
        let row = self.films.film(path).cloned().unwrap_or_else(|| read_film(path, &root));
        self.films.pick(Some(path.to_owned().into()));
        // A film this machine's game cannot replay is not started (a
        // double-click, a dropped file, the command line): the browser
        // shows it selected, with the reason.
        if let Some(why) = row.retired.as_ref().or(row.problem.as_ref()) {
            self.open_films();
            self.films.pick(Some(path.to_owned().into()));
            self.films.notice = Some(why.clone());
            return;
        }
        match self.film_replacement() {
            Err(why) => {
                self.films.notice = Some(why.to_owned());
                self.open_films();
                return;
            }
            Ok(Some(stamp)) if approved != Some(stamp) => {
                self.films.confirm_watch = Some((path.to_owned(), stamp));
                // A file opened from outside the library needs a host for
                // the dialog. Keep a screenshot or player already in front.
                if !self.frame.chain.current().is_some_and(|link| matches!(
                    &link.address, crate::app::graph::Address::Other { kind, .. }
                        if matches!(kind.as_str(), LIBRARY | SHOT | FILM)
                )) {
                    self.open_films();
                }
                return;
            }
            _ => {}
        }
        let clip = self.films.pending_clip.take().filter(|c| c.clip.film == row.id && c.root == row.root);
        let player = &mut self.films.player;
        *player = Player { view_size: player.view_size, clip, ..Player::default() };
        player.film = Some(row);
        player.phase = Phase::Starting;
        let session = self.pairing.resolver.stamp();
        self.pairing.requests.push(crate::play::pair::Request::Film(FilmOp::Open(path.to_owned(), session)));
        self.frame.chain.open(crate::app::frame::Link {
            address: crate::app::graph::Address::Other { kind: FILM.into(), rest: path.display().to_string() },
            lens: "primary".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
    }

    /// The viewer on the screenshot `path`.
    pub fn open_shot(&mut self, path: &Path) {
        self.frame.peek = None;
        self.leave_home();
        if self.films.shot(path).is_none() {
            let root = path.parent().and_then(Path::parent).unwrap_or(Path::new("")).to_owned();
            if let Some(row) = read_shot(path, &root) {
                self.films.shots.push(row);
            }
        }
        self.films.pick(Some(path.to_owned().into()));
        self.frame.chain.open(crate::app::frame::Link {
            address: crate::app::graph::Address::Other { kind: SHOT.into(), rest: path.display().to_string() },
            lens: "primary".into(),
            selection: None,
            scope: crate::app::frame::Scope::Everywhere,
        });
    }

    /// A film op for the session.
    pub fn film_op(&mut self, op: FilmOp) {
        self.pairing.requests.push(crate::play::pair::Request::Film(op));
    }

    /// "Open level here": open the screenshot's map and, once it is open,
    /// stand the camera where the picture was taken.
    pub fn open_level_at(&mut self, map: &str, pose: Pose) {
        self.films.pending_camera = Some((map.to_owned(), pose));
        self.dispatch(crate::app::Action::SelectMap(map.to_owned()));
        self.place_film_camera();
    }

    /// Once a frame: a finished scan, and a camera waiting for its map.
    pub fn films_tick(&mut self) {
        self.films.poll();
        self.place_film_camera();
    }

    fn place_film_camera(&mut self) {
        let Some((map, pose)) = self.films.pending_camera.clone() else { return };
        if self.loaded_map() != Some(map.as_str()) {
            return;
        }
        self.films.pending_camera = None;
        let camera = editor_camera(&pose, *self.session.camera());
        *self.session.camera_mut() = camera;
        self.keep_level_camera();
        self.films.notice = Some(format!("The camera stands where the picture was taken on {map}"));
    }
}
