//! Draws a level, a model, a menu or a HUD as it was before and after an
//! edit. A Studio with no window of its own opens the level with the package
//! as it was each time, so what is drawn is what the game would have got. It
//! is started when the first picture is wanted and ends when none was for a
//! while. The pictures are kept on disk by the hash of what they were drawn
//! of, under a size, the ones not seen for longest going first.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use ::workspace::journal::back::State;
use ::workspace::journal::pages::last_id;
use ::workspace::{journal, patches};
use content::package::MANIFEST_FILE;
use content_hash::Sha256;
use scenario_edit::geometry::Camera;
use serde_json::{Value as Json, json};
use studio_proto::method as m;
use studio_proto::own::Own;

use super::kept::Kept;
use super::level::{Place, Spot};
use super::{Art, Moved, detail};
use crate::app::package_doc;
use crate::app::package_journal::dir_of;
use crate::camera::{DEFAULT_FOV, vertical_of};

/// Counts up as another picture is drawn of the same.
const VERSION: u32 = 1;
/// How large a picture is.
const SIZE: [u32; 2] = [1280, 720];
/// The most the pictures take on disk.
pub(super) const LIMIT: u64 = 512 * 1024 * 1024;
/// A folder that a Studio which did not end well left behind goes after so
/// long.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);
/// How far from one thing the camera stands, in world units.
const NEAR: f32 = 7.0;
/// Half as wide as the mark round a thing that moved, in world units.
const MARK: f32 = 0.6;
/// How long a call may say nothing.
const QUIET: Duration = Duration::from_secs(120);

/// What is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    /// The level, from where these can be seen; from where it opens with
    /// none.
    Level(Vec<Place>),
    /// The model of a tag, by its key.
    Model(String),
    /// A menu, by its path.
    Screen(String),
    /// A HUD, by its path.
    Hud(String),
}

/// A thing to draw before and after.
#[derive(Clone, Debug)]
pub(super) struct Shot {
    /// The data root its package is in.
    pub data: PathBuf,
    pub package: String,
    /// The package's changes, back to those of `back` at least.
    pub kept: Kept,
    /// For before and after: this change and all since are taken back.
    pub back: [Option<String>; 2],
    /// Before is the game with nothing of the package in it, whatever its
    /// journal says.
    pub whole: bool,
    pub map: String,
    pub what: What,
    /// What changed cannot be seen on it: it is drawn once.
    pub one: bool,
    /// The player's own disc, or the folder of its maps.
    pub source: PathBuf,
}

/// A thing before and after.
#[derive(Clone, Debug, Default)]
pub(super) struct Pair {
    pub before: Option<Art>,
    pub after: Option<Art>,
    pub moved: Vec<Moved>,
}

/// What draws: a Studio of its own, and an invented one in the tests.
pub(super) trait Hand: Send {
    /// Opens `map` with the packages of data root `data`.
    fn open(&mut self, source: &Path, data: &Path, map: &str) -> Result<(), String>;
    /// Where row `index` of the open level's `list` stands.
    fn stands(&mut self, list: &str, index: usize) -> Option<[f32; 3]>;
    /// Draws `what` into `out` from `camera`, and says from where it did. A
    /// tag the level does not have leaves no file.
    fn draw(&mut self, what: &What, camera: Option<&Json>, out: &Path) -> Result<Option<Json>, String>;
    /// Nothing is wanted for now.
    fn rest(&mut self);
}

impl Shot {
    /// The package before and after, the later one last. One of them where
    /// it is drawn once.
    fn states(&self, dir: &Path) -> Result<Vec<State>, String> {
        let words = |e: package_doc::Refusal| e.to_string();
        let manifest = package_doc::manifest_of(&self.data, &self.package).map_err(words)?;
        let now = State::new(package_doc::read_patches(&self.data, &self.package).map_err(words)?, manifest);
        if self.whole {
            let mut without = State::new(Vec::new(), now.manifest.clone());
            without.manifest.items.clear();
            let mut files = Vec::new();
            list(dir, dir, &mut files).map_err(|e| format!("{}: {e}", dir.display()))?;
            without.files = files.into_iter().map(|(file, _)| (file, None)).collect();
            return Ok([without, now].into_iter().skip(usize::from(self.one)).collect());
        }
        // The package and its journal were read at two times.
        if last_id(dir)?.as_ref() != self.kept.changes().next_back().map(|c| &c.id) {
            return Err("It changed while it was to be drawn".into());
        }
        let at = |back: &Option<String>| {
            let mut state = now.clone();
            let Some(first) = back else { return state };
            for change in self.kept.changes().rev() {
                for row in change.rows.iter().rev() {
                    // What cannot go back stays, as it does when a person
                    // goes back.
                    let _ = state.put_back(row);
                }
                if change.id == *first {
                    break;
                }
            }
            state
        };
        Ok(self.back[usize::from(self.one)..].iter().map(at).collect())
    }

    /// What its pictures are kept by: all that is drawn from.
    fn mark(&self, dir: &Path, states: &[State]) -> Result<String, String> {
        let disc = std::fs::metadata(&self.source).map(|about| about.len()).unwrap_or(0);
        let mut of = format!("{VERSION}\n{}\n{disc}\n{}\n{:?}\n", self.source.display(), self.map, self.what);
        let mut files = Vec::new();
        list(dir, dir, &mut files).map_err(|e| format!("{}: {e}", dir.display()))?;
        files.sort();
        for state in states {
            of += &patches::text(&state.patches)?;
            of += &state.manifest.to_toml();
            of += &format!("{:?}\n", state.files);
            for (file, size) in files.iter().filter(|(file, _)| !state.files.contains_key(file)) {
                of += &format!("{file} {size}\n");
            }
        }
        Ok(Sha256::of(of.as_bytes()).to_string())
    }

    /// Writes the package as `state` has it, alone, into data root `root`.
    fn lay(&self, dir: &Path, state: &State, root: &Path) -> Result<(), String> {
        let said = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
        let packages = root.join(::workspace::PACKAGES_DIR);
        match std::fs::remove_dir_all(&packages) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(&packages, e)),
            _ => {}
        }
        let to = packages.join(&self.package);
        let mut files = Vec::new();
        list(dir, dir, &mut files).map_err(|e| said(dir, e))?;
        let write = |file: &str, bytes: Option<&[u8]>| -> Result<(), String> {
            let inside = Path::new(file).components().all(|part| matches!(part, Component::Normal(_)));
            if !inside {
                return Err(format!("{file:?} is not a path inside the package"));
            }
            let path = to.join(file);
            std::fs::create_dir_all(path.parent().unwrap_or(&to)).map_err(|e| said(&path, e))?;
            match bytes {
                Some(bytes) => std::fs::write(&path, bytes),
                None => std::fs::copy(dir.join(file), &path).map(drop),
            }
            .map_err(|e| said(&path, e))
        };
        for (file, _) in files.iter().filter(|(file, _)| !state.files.contains_key(file) && file != patches::FILE) {
            write(file, None)?;
        }
        for (file, sha) in &state.files {
            if let Some(sha) = sha {
                write(file, Some(&journal::blob(dir, sha)?))?;
            }
        }
        // It is drawn alone, so it needs nobody else.
        let mut manifest = state.manifest.clone();
        manifest.package.requires.clear();
        manifest.package.after.clear();
        write(MANIFEST_FILE, Some(manifest.to_toml().as_bytes()))?;
        let text = patches::text(&state.patches)?;
        if !text.is_empty() {
            write(patches::FILE, Some(text.as_bytes()))?;
        }
        package_doc::relock(&to).map_err(|e| e.to_string())
    }
}

/// The files under `dir` by their paths from `top`, with their sizes: those a
/// package is made of, and not what is kept of its past.
fn list(top: &Path, dir: &Path, out: &mut Vec<(String, u64)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = path.strip_prefix(top).unwrap_or(&path).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        if name.starts_with("journal.") || name.starts_with(".git") {
            continue;
        }
        let about = std::fs::metadata(&path)?;
        if about.is_dir() {
            list(top, &path, out)?;
        } else {
            out.push((name, about.len()));
        }
    }
    Ok(())
}

/// The folder this program lays packages out in.
fn desk(keep: &Path) -> PathBuf {
    keep.join("work").join(std::process::id().to_string())
}

/// Lets go of what is laid out, and of what others left behind.
pub(super) fn tidy(keep: &Path) {
    let _ = std::fs::remove_dir_all(desk(keep));
    for entry in std::fs::read_dir(keep.join("work")).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|about| about.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > OLD));
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// `shot` before and after: from `keep` where it was drawn already, else
/// drawn by `hand` and kept there.
pub(super) fn pair(shot: &Shot, hand: &mut dyn Hand, keep: &Path) -> Result<Pair, String> {
    let dir = dir_of(&shot.data, &shot.package)?.ok_or("Its package is gone")?;
    let states = shot.states(&dir)?;
    let mark = shot.mark(&dir, &states)?;
    if let Some(pair) = kept(keep, &mark) {
        return Ok(pair);
    }
    let desk = desk(keep);
    let root = desk.join("data");
    let outs = [desk.join("before.png"), desk.join("after.png")];
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let places: &[Place] = match &shot.what {
        What::Level(places) => places,
        _ => &[],
    };
    let mut stood: Vec<[Option<[f32; 3]>; 2]> = places.iter().map(|p| p.spots.map(|s| if let Spot::At(at) = s { Some(at) } else { None })).collect();
    // The first picture is drawn from where all that is known can be seen.
    // Where a thing turns out to stand out of its sight, both are drawn
    // again.
    let mut from = aim(&stood);
    let mut again = false;
    for out in &outs {
        let _ = std::fs::remove_file(out);
    }
    loop {
        let mut out_of_sight = false;
        for (n, state) in states.iter().enumerate() {
            let side = n + usize::from(shot.one);
            shot.lay(&dir, state, &root)?;
            hand.open(&shot.source, &root, &shot.map)?;
            for (place, stood) in places.iter().zip(&mut stood) {
                if let Spot::Row(index) = place.spots[side] {
                    stood[side] = hand.stands(&place.list, index);
                }
            }
            from = from.or_else(|| aim(&stood));
            let drawn = hand.draw(&shot.what, from.as_ref(), &outs[side])?;
            // A level with nothing to look at is seen from where it opens.
            if from.is_some() || matches!(shot.what, What::Model(_)) {
                from = drawn.or(from);
            }
            let camera = from.as_ref().and_then(camera);
            out_of_sight |= !again && camera.is_some_and(|c| stood.iter().filter_map(|s| s[side]).any(|p| !in_sight(&c, p)));
        }
        if !out_of_sight {
            break;
        }
        again = true;
        from = aim(&stood);
    }
    if !outs.iter().any(|out| out.is_file()) {
        return Err("The level it is drawn in does not have it".into());
    }
    let moved = from.as_ref().and_then(camera).map_or_else(Vec::new, |c| moved(&c, places, &stood));
    store(keep, &mark, &outs, &moved)?;
    prune(keep, LIMIT);
    kept(keep, &mark).ok_or_else(|| "The pictures could not be read back".to_owned())
}

/// A camera that sees every place, from above and to one side.
fn aim(stood: &[[Option<[f32; 3]>; 2]]) -> Option<Json> {
    let all: Vec<[f32; 3]> = stood.iter().flatten().flatten().copied().collect();
    let first = *all.first()?;
    let (mut low, mut high) = (first, first);
    for at in &all {
        for axis in 0..3 {
            low[axis] = low[axis].min(at[axis]);
            high[axis] = high[axis].max(at[axis]);
        }
    }
    let middle: [f32; 3] = std::array::from_fn(|axis| (low[axis] + high[axis]) * 0.5);
    let across = (0..3).map(|axis| (high[axis] - low[axis]).powi(2)).sum::<f32>().sqrt();
    let still = Camera::default();
    Some(json!({"target": middle, "distance": NEAR + across * 1.1, "yaw": still.yaw.to_degrees(), "pitch": still.pitch.to_degrees(), "clear": true}))
}

/// The camera an answer names.
fn camera(from: &Json) -> Option<Camera> {
    let number = |key: &str| Some(from[key].as_f64()? as f32);
    let target = from["target"].as_array()?;
    let mut at = [0.0; 3];
    for (axis, value) in at.iter_mut().zip(target) {
        *axis = value.as_f64()? as f32;
    }
    Some(Camera { target: at, yaw: number("yaw")?.to_radians(), pitch: number("pitch")?.to_radians(), distance: number("distance")?, fov_y: vertical_of(DEFAULT_FOV), exact: None, ortho: None })
}

fn aspect() -> f32 {
    SIZE[0] as f32 / SIZE[1] as f32
}

fn in_sight(camera: &Camera, at: [f32; 3]) -> bool {
    camera.project(at, aspect()).is_some_and(|p| p.iter().all(|v| (0.03..=0.97).contains(v)))
}

/// Those of `places` that stand elsewhere, by the box round each in the
/// pictures from `camera`.
fn moved(camera: &Camera, places: &[Place], stood: &[[Option<[f32; 3]>; 2]]) -> Vec<Moved> {
    let right = camera.basis()[1];
    let round = |at: [f32; 3]| {
        let [x, y] = camera.project(at, aspect())?;
        let side: [f32; 3] = std::array::from_fn(|axis| at[axis] + right[axis] * MARK);
        let wide = (camera.project(side, aspect())?[0] - x).abs();
        let tall = wide * aspect();
        let all = [x - wide, y - tall, x + wide, y + tall];
        (x > 0.0 && x < 1.0 && y > 0.0 && y < 1.0).then(|| all.map(|v| v.clamp(0.0, 1.0)))
    };
    let one = |(place, stood): (&Place, &[Option<[f32; 3]>; 2])| {
        let [Some(was), Some(is)] = *stood else { return None };
        let far = was.iter().zip(&is).any(|(a, b)| (a - b).abs() > 0.02);
        Some(Moved { name: place.name.clone(), was: round(was)?, is: round(is)? }).filter(|_| far)
    };
    places.iter().zip(stood).filter_map(one).collect()
}

/// The files of what is kept as `mark`: what it says, and each side.
fn files(keep: &Path, mark: &str) -> [PathBuf; 3] {
    ["json", "0.png", "1.png"].map(|end| keep.join(format!("{mark}.{end}")))
}

/// Keeps those of the two pictures `outs` that were drawn.
fn store(keep: &Path, mark: &str, outs: &[PathBuf; 2], moved: &[Moved]) -> Result<(), String> {
    let [about, sides @ ..] = files(keep, mark);
    let there = outs.each_ref().map(|out| out.is_file());
    for ((out, to), _) in outs.iter().zip(&sides).zip(there).filter(|(_, there)| *there) {
        std::fs::rename(out, to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let rows: Vec<Json> = moved.iter().map(|m| json!({"name": m.name, "was": m.was, "is": m.is})).collect();
    // Written last: with it there the pictures are.
    std::fs::write(&about, json!({"sides": there, "moved": rows}).to_string()).map_err(|e| format!("{}: {e}", about.display()))
}

fn kept(keep: &Path, mark: &str) -> Option<Pair> {
    let all = files(keep, mark);
    let about: Json = serde_json::from_slice(&std::fs::read(&all[0]).ok()?).ok()?;
    // None where a picture that was drawn does not read.
    let side = |n: usize| -> Option<Option<Art>> {
        if about["sides"][n] != true {
            return Some(None);
        }
        Some(Some(detail::art(&std::fs::read(&all[n + 1]).ok()?)?))
    };
    let pair = Pair { before: side(0)?, after: side(1)?, moved: about["moved"].as_array()?.iter().filter_map(read_moved).collect() };
    // Seen now, it goes last.
    for file in &all {
        if let Ok(file) = std::fs::File::options().append(true).open(file) {
            let _ = file.set_modified(SystemTime::now());
        }
    }
    Some(pair)
}

fn read_moved(row: &Json) -> Option<Moved> {
    let four = |key: &str| -> Option<[f32; 4]> {
        let all: Vec<f32> = row[key].as_array()?.iter().filter_map(|v| Some(v.as_f64()? as f32)).collect();
        all.try_into().ok()
    };
    Some(Moved { name: row["name"].as_str()?.to_owned(), was: four("was")?, is: four("is")? })
}

/// Lets go of the pictures not seen for longest until they take `limit`
/// bytes at most.
fn prune(keep: &Path, limit: u64) {
    let mut all: std::collections::BTreeMap<String, (SystemTime, u64)> = Default::default();
    for entry in std::fs::read_dir(keep).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((mark, _)) = name.split_once('.') else { continue };
        let Some(about) = entry.metadata().ok().filter(|about| about.is_file()) else { continue };
        let of = all.entry(mark.to_owned()).or_insert((SystemTime::UNIX_EPOCH, 0));
        *of = (of.0.max(about.modified().unwrap_or(SystemTime::UNIX_EPOCH)), of.1 + about.len());
    }
    let mut size: u64 = all.values().map(|(_, size)| size).sum();
    let mut old: Vec<_> = all.into_iter().collect();
    old.sort_by_key(|(_, (seen, _))| *seen);
    for (mark, (_, of)) in old {
        if size <= limit {
            return;
        }
        for file in files(keep, &mark) {
            let _ = std::fs::remove_file(file);
        }
        size -= of;
    }
}

/// A Studio with no window that draws.
#[derive(Default)]
pub(super) struct Studio(Option<(Own, PathBuf)>);

impl Studio {
    fn call(&mut self, method: &str, params: Json) -> Result<Json, String> {
        let (own, _) = self.0.as_ref().ok_or("It is not started")?;
        let mut client = own.connect().map_err(|e| format!("What draws it does not answer: {e}"))?;
        client.set_timeout(Some(QUIET)).map_err(|e| e.to_string())?;
        client.call(method, params).map_err(|e| e.to_string())
    }
}

impl Hand for Studio {
    fn open(&mut self, source: &Path, data: &Path, map: &str) -> Result<(), String> {
        let runs = self.0.as_mut().is_some_and(|(own, of)| of == source && own.ended().is_none());
        if !runs {
            self.0 = None;
            let args: [OsString; 4] = ["--data".into(), data.into(), "--disc".into(), source.into()];
            let mut own = Own::start(&args)?;
            own.first()?;
            self.0 = Some((own, source.to_owned()));
        }
        // Closed first, or a level that is open already stays as it is.
        let _ = self.call(m::DOC_CLOSE, json!({"doc": "map", "discard": true}));
        self.call(m::DOC_OPEN, json!({"map": map, "discard": true}))?;
        self.call(m::VIEW_CAMERA, json!({"fov": DEFAULT_FOV})).map(drop)
    }

    fn stands(&mut self, list: &str, index: usize) -> Option<[f32; 3]> {
        let row = self.call(m::SCENARIO_GET, json!({"block": list, "index": index})).ok()?;
        let all: Vec<f32> = row["position"].as_array()?.iter().filter_map(|v| Some(v.as_f64()? as f32)).collect();
        all.try_into().ok()
    }

    fn draw(&mut self, what: &What, from: Option<&Json>, out: &Path) -> Result<Option<Json>, String> {
        let mut params = json!({"out": out, "size": SIZE});
        if let Some(from) = from {
            params["camera"] = from.clone();
        }
        let drawn = match what {
            What::Level(_) => self.call(m::VIEW_SNAPSHOT, params)?,
            What::Model(tag) => {
                params["tag"] = json!(tag);
                match self.call(m::MODEL_RENDER, params) {
                    // It was not made yet, or is gone.
                    Err(why) if why.contains("tag: no tag") => return Ok(None),
                    drawn => drawn?,
                }
            }
            What::Screen(path) => {
                self.call(m::UI_PICK, json!({"retail": path}))?;
                self.call(m::UI_RENDER, json!({"out": out}))?
            }
            What::Hud(path) => {
                self.call(m::HUD_LIST, json!({}))?;
                self.call(m::HUD_RENDER, json!({"hud": path, "out": out}))?
            }
        };
        let camera = &drawn["camera"];
        Ok(camera.is_object().then(|| json!({"target": camera["target"], "distance": camera["distance"], "yaw": camera["yaw"], "pitch": camera["pitch"]})))
    }

    fn rest(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use super::super::kept::{Of, Reader};
    use super::*;

    /// What draws the letters of a level's file, and counts.
    #[derive(Default)]
    pub struct Invented {
        root: PathBuf,
        pub opened: usize,
        /// Where the one crate stands each time the level is opened.
        pub crate_at: Vec<[f32; 3]>,
        pub from: Vec<Json>,
    }

    impl Hand for Invented {
        fn open(&mut self, _: &Path, data: &Path, _: &str) -> Result<(), String> {
            self.root = data.to_owned();
            self.opened += 1;
            Ok(())
        }

        fn stands(&mut self, _: &str, _: usize) -> Option<[f32; 3]> {
            self.crate_at.get((self.opened - 1) % self.crate_at.len().max(1)).copied()
        }

        fn draw(&mut self, _: &What, camera: Option<&Json>, out: &Path) -> Result<Option<Json>, String> {
            let sky = std::fs::read(self.root.join("packages/br/sources/coast/sky.json")).map_or(0, |b| b[0]);
            crate::headless::write_png(out, &[sky, 0, 0, 255], 1, 1).map_err(|e| e.to_string())?;
            self.from.push(camera.cloned().unwrap_or(Json::Null));
            Ok(camera.cloned())
        }

        fn rest(&mut self) {}
    }

    /// A package whose sky was made and then changed, in a data root.
    pub fn package(data: &Path) -> Kept {
        package_doc::new(data, "br", "BR").unwrap();
        let dir = dir_of(data, "br").unwrap().unwrap();
        let mut had: Option<Vec<u8>> = None;
        for (n, sky) in [b"a", b"b"].into_iter().enumerate() {
            let row = journal::file_row(&dir, "sources/coast/sky.json", None, had.as_deref(), Some(&sky[..])).unwrap().unwrap();
            journal::record(&dir, "owner", &format!("2026-12-2{n}T10:00:00Z"), Default::default(), vec![row]).unwrap();
            had = Some(sky.to_vec());
        }
        let sky = dir.join("sources/coast/sky.json");
        std::fs::create_dir_all(sky.parent().unwrap()).unwrap();
        std::fs::write(&sky, b"b").unwrap();
        let of = Of { package: "br".into(), name: "BR".into(), dir: Some(dir), stamp: None, turn: 1, known: Default::default() };
        Reader::new(of).step(usize::MAX).unwrap()
    }

    fn shot(data: &Path, places: Vec<Place>) -> Shot {
        Shot {
            data: data.to_owned(),
            package: "br".into(),
            kept: package(data),
            back: [Some("c-0002".into()), None],
            whole: false,
            map: "coast".into(),
            what: What::Level(places),
            one: false,
            source: data.join("no.iso"),
        }
    }

    #[test]
    fn it_is_drawn_of_the_package_as_it_was_each_time_and_once_only() {
        let temp = crate::app::graph::tests::Temp::new("past-shoot");
        let (data, keep) = (temp.path("data"), temp.path("keep"));
        std::fs::create_dir_all(&data).unwrap();
        let mut hand = Invented::default();
        let shot = shot(&data, Vec::new());
        let red = |art: &Option<Art>| art.as_ref().map(|a: &Arc<_>| a.rgba[0]);
        let made = pair(&shot, &mut hand, &keep).unwrap();
        assert_eq!((red(&made.before), red(&made.after), hand.opened), (Some(b'a'), Some(b'b'), 2));
        assert_eq!(hand.from, [Json::Null, Json::Null], "with nothing to look at, from where the level opens");
        let again = pair(&shot, &mut hand, &keep).unwrap();
        assert_eq!((red(&again.before), hand.opened), (Some(b'a'), 2), "it is kept");
        // Before the first change there was no sky.
        let first = Shot { back: [Some("c-0001".into()), Some("c-0002".into())], ..shot.clone() };
        let first = pair(&first, &mut hand, &keep).unwrap();
        assert_eq!((red(&first.before), red(&first.after)), (Some(0), Some(b'a')));
        // Of the whole package, before is the game with none of its files.
        let whole = Shot { whole: true, back: [None, None], ..shot.clone() };
        let bare = temp.path("bare");
        let dir = dir_of(&data, "br").unwrap().unwrap();
        let states = whole.states(&dir).unwrap();
        whole.lay(&dir, &states[0], &bare).unwrap();
        assert!(!bare.join("packages/br/sources/coast/sky.json").exists() && bare.join("packages/br").join(MANIFEST_FILE).is_file());
        whole.lay(&dir, &states[1], &bare).unwrap();
        assert_eq!(std::fs::read(bare.join("packages/br/sources/coast/sky.json")).unwrap(), b"b");
        let once = pair(&Shot { one: true, ..shot }, &mut hand, &keep).unwrap();
        assert!(once.before.is_none() && once.after.is_some());
        assert_eq!(hand.opened, 5);

        prune(&keep, 0);
        assert!(!std::fs::read_dir(&keep).unwrap().flatten().any(|e| e.path().is_file()), "all of it goes");
        tidy(&keep);
        assert!(!desk(&keep).exists());
    }

    #[test]
    fn both_are_drawn_from_one_place_that_sees_where_a_thing_stood_and_stands() {
        let temp = crate::app::graph::tests::Temp::new("past-aim");
        let (data, keep) = (temp.path("data"), temp.path("keep"));
        std::fs::create_dir_all(&data).unwrap();
        let place = Place { list: "crates".into(), name: "Crate 1".into(), spots: [Spot::Row(1), Spot::Row(1)] };
        // It went so far that the first picture does not show where to.
        let mut hand = Invented { crate_at: vec![[0.0; 3], [60.0, 0.0, 0.0]], ..Invented::default() };
        let made = pair(&shot(&data, vec![place]), &mut hand, &keep).unwrap();
        assert_eq!(hand.opened, 4, "drawn again from farther away");
        assert_eq!(hand.from[2], hand.from[3]);
        assert_eq!(hand.from[2]["target"][0], json!(30.0));
        let [one] = &made.moved[..] else { panic!("{:?}", made.moved) };
        assert_eq!(one.name, "Crate 1");
        assert!(one.was != one.is && one.was.iter().chain(&one.is).all(|v| (0.0..=1.0).contains(v)), "{one:?}");
    }
}
