//! The Extract tool (docs/apps/studio/extract.md): tags of the map in
//! front written out as standard files, from the user's own disc and maps.
//!
//! ```text
//! pick tags ──► Options ──► App::extract_plan ──► Planned (what would be written)
//!                                │
//!                                └──► App::extract_start ──► one tag a frame (App::extract_tick),
//!                                                              │          a structure on a thread
//!                                                              └──► Written rows, the footer's activity
//! ```
//!
//! | Kind | Groups | Files |
//! |---|---|---|
//! | Sound | `snd!` | a WAV per pitch range and permutation, FLAC optional, a JSON sidecar |
//! | Model | `mode`, `hlmt` and the objects (`bipd`, `vehi`, `weap`, `scen`, ...) | a glb, OBJ optional, a JSON of the shaders |
//! | Bitmap | `bitm` | a PNG per bitmap, sequence and frame; cube maps as six faces or a cross; DDS optional |
//! | Structure | `sbsp` | a glb of the level's geometry, OBJ optional |
//! | Strings | `unic` | JSON or CSV |
//! | Scenario | `scnr` | the placements as JSON |
//!
//! Every kind reads through the readers Studio already has (the audition's
//! decoder, the model view's geometry, the bitmap preview's pixels, the
//! tag document), so what Extract writes is what Studio shows. The window
//! and `extract.plan` / `extract.run` (`api/extract.rs`) are one path.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

use content::disc_mark::Way;
use map::TagId;
use serde_json::{Value, json};

use super::App;

mod bitmap;
mod data;
pub(crate) mod model;
mod sound;
mod structure;
pub mod wav;

/// What a tag is extracted as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Sound,
    Model,
    Bitmap,
    Structure,
    Strings,
    Scenario,
}

/// Why nothing of what was picked can be taken out.
pub const NOTHING_TO_WRITE: &str = "None of these can be taken out. Pick a model, a sound, a picture, a structure, text or a level. An animation is written with its model";

impl Kind {
    pub const ALL: [Kind; 6] =
        [Kind::Sound, Kind::Model, Kind::Bitmap, Kind::Structure, Kind::Strings, Kind::Scenario];

    /// The kind a tag group extracts as, if any.
    pub fn of_group(group: &str) -> Option<Kind> {
        Some(match group {
            "snd!" => Kind::Sound,
            "mode" | "hlmt" | "bipd" | "vehi" | "weap" | "scen" | "bloc" | "eqip" | "mach" | "ctrl" | "garb" | "ssce" => {
                Kind::Model
            }
            "bitm" => Kind::Bitmap,
            "sbsp" => Kind::Structure,
            "unic" => Kind::Strings,
            "scnr" => Kind::Scenario,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Kind::Sound => "sound",
            Kind::Model => "model",
            Kind::Bitmap => "bitmap",
            Kind::Structure => "structure",
            Kind::Strings => "strings",
            Kind::Scenario => "scenario",
        }
    }

    pub fn parse(id: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Whether its files hold a map's geometry.
    fn is_geometry(self) -> bool {
        matches!(self, Kind::Structure | Kind::Model)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Sound => "Sounds",
            Kind::Model => "Models",
            Kind::Bitmap => "Bitmaps",
            Kind::Structure => "Structures",
            Kind::Strings => "Strings",
            Kind::Scenario => "Levels",
        }
    }
}

/// Which way is up in a written model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Up {
    /// glTF's own frame: Y up, -Z forward (the game's Z up turned).
    #[default]
    Y,
    /// The game's frame: Z up, kept as the tag has it.
    Z,
}

/// The length unit of a written model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    /// Metres: a world unit is 10 feet, 3.048 m.
    #[default]
    Metres,
    /// The game's world units, as the tag has them.
    World,
}

/// How a cube map is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cube {
    /// Six PNGs, `+x -x +y -y +z -z`.
    #[default]
    Faces,
    /// One PNG, the faces in a horizontal cross (4 by 3).
    Cross,
}

/// How a model's variants are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VariantFiles {
    /// One glb, each variant a node of its own.
    #[default]
    Nodes,
    /// One glb per variant.
    Separate,
}

/// How strings are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StringsFormat {
    #[default]
    Json,
    Csv,
}

/// Everything Extract can be asked for. `None` in a pick means all.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    // Sounds.
    pub flac: bool,
    pub sound_json: bool,
    // Models; `obj`, `materials`, `collision`, `up` and `units` are a
    // structure's too.
    pub obj: bool,
    /// The variants (by name) to write; `None` is all.
    pub variants: Option<Vec<String>>,
    pub variant_files: VariantFiles,
    /// The regions and permutations (by name) to keep; `None` is all.
    pub regions: Option<Vec<String>>,
    pub permutations: Option<Vec<String>>,
    /// Every level of detail, or the finest alone.
    pub all_lods: bool,
    pub materials: bool,
    pub skeleton: bool,
    pub markers: bool,
    /// The jmad clips (by name) to write as glTF animations: `None` none,
    /// `Some([])` all.
    pub animations: Option<Vec<String>>,
    pub collision: bool,
    pub physics: bool,
    pub up: Up,
    pub units: Units,
    // Bitmaps.
    pub cube: Cube,
    pub dds: bool,
    // Strings.
    pub strings: StringsFormat,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            flac: false,
            sound_json: true,
            obj: false,
            variants: None,
            variant_files: VariantFiles::Nodes,
            regions: None,
            permutations: None,
            all_lods: false,
            materials: true,
            skeleton: true,
            markers: true,
            animations: None,
            collision: false,
            physics: false,
            up: Up::Y,
            units: Units::Metres,
            cube: Cube::Faces,
            dds: false,
            strings: StringsFormat::Json,
        }
    }
}

/// A world unit in metres (10 feet).
pub const WORLD_UNIT_M: f32 = 3.048;

impl Options {
    /// The scale from world units to the written unit.
    pub fn scale(&self) -> f32 {
        match self.units {
            Units::Metres => WORLD_UNIT_M,
            Units::World => 1.0,
        }
    }

    /// A point of the game's frame (Z up) in the written frame, scaled.
    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let s = self.scale();
        self.axes([p[0] * s, p[1] * s, p[2] * s])
    }

    /// A direction of the game's frame in the written frame.
    pub fn axes(&self, v: [f32; 3]) -> [f32; 3] {
        match self.up {
            // Z up to Y up: (x, y, z) -> (x, z, -y).
            Up::Y => [v[0], v[2], -v[1]],
            Up::Z => v,
        }
    }

    /// A quaternion (x, y, z, w) of the game's frame in the written frame.
    pub fn rotation(&self, q: [f32; 4]) -> [f32; 4] {
        let [x, y, z] = self.axes([q[0], q[1], q[2]]);
        [x, y, z, q[3]]
    }

    pub fn json(&self) -> Value {
        json!({
            "flac": self.flac,
            "sound_json": self.sound_json,
            "obj": self.obj,
            "variants": self.variants,
            "variant_files": match self.variant_files { VariantFiles::Nodes => "nodes", VariantFiles::Separate => "separate" },
            "regions": self.regions,
            "permutations": self.permutations,
            "lods": if self.all_lods { "all" } else { "finest" },
            "materials": self.materials,
            "skeleton": self.skeleton,
            "markers": self.markers,
            "animations": self.animations,
            "collision": self.collision,
            "physics": self.physics,
            "up": match self.up { Up::Y => "y", Up::Z => "z" },
            "units": match self.units { Units::Metres => "metres", Units::World => "world" },
            "cube": match self.cube { Cube::Faces => "faces", Cube::Cross => "cross" },
            "dds": self.dds,
            "strings": match self.strings { StringsFormat::Json => "json", StringsFormat::Csv => "csv" },
        })
    }

    /// Options from `extract.plan`'s and `extract.run`'s `options`: every
    /// key optional, defaults kept; an unknown key or value names the
    /// ones it takes.
    pub fn from_json(v: &Value) -> Result<Options, String> {
        let mut o = Options::default();
        let Some(map) = v.as_object() else {
            return if v.is_null() { Ok(o) } else { Err("options: an object".into()) };
        };
        let flag = |key: &str, v: &Value| v.as_bool().ok_or_else(|| format!("options.{key}: true or false"));
        let names = |key: &str, v: &Value| -> Result<Option<Vec<String>>, String> {
            match v {
                Value::Null => Ok(None),
                Value::String(s) if s == "all" => Ok(None),
                Value::Array(a) => a
                    .iter()
                    .map(|n| n.as_str().map(str::to_owned).ok_or_else(|| format!("options.{key}: names")))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Some),
                _ => Err(format!("options.{key}: \"all\" or a list of names")),
            }
        };
        let word = |key: &str, v: &Value, words: &[&str]| -> Result<String, String> {
            v.as_str()
                .filter(|s| words.contains(s))
                .map(str::to_owned)
                .ok_or_else(|| format!("options.{key}: one of {}", words.join(", ")))
        };
        for (key, v) in map {
            match key.as_str() {
                "flac" => o.flac = flag(key, v)?,
                "sound_json" => o.sound_json = flag(key, v)?,
                "obj" => o.obj = flag(key, v)?,
                "variants" => o.variants = names(key, v)?,
                "variant_files" => {
                    o.variant_files = match word(key, v, &["nodes", "separate"])?.as_str() {
                        "separate" => VariantFiles::Separate,
                        _ => VariantFiles::Nodes,
                    }
                }
                "regions" => o.regions = names(key, v)?,
                // "variant" (or null): the variant's picks; "each": a set
                // per permutation (`Some([])`); names: the first a region has.
                "permutations" => {
                    o.permutations = match v {
                        Value::String(s) if s == "variant" => None,
                        Value::String(s) if s == "each" => Some(Vec::new()),
                        Value::String(_) => return Err("options.permutations: \"variant\", \"each\" or a list of names".into()),
                        _ => names(key, v)?,
                    }
                }
                "lods" => o.all_lods = word(key, v, &["all", "finest"])? == "all",
                "materials" => o.materials = flag(key, v)?,
                "skeleton" => o.skeleton = flag(key, v)?,
                "markers" => o.markers = flag(key, v)?,
                "animations" => {
                    o.animations = match v {
                        Value::Bool(false) | Value::Null => None,
                        Value::Bool(true) => Some(Vec::new()),
                        Value::String(s) if s == "all" => Some(Vec::new()),
                        _ => Some(names(key, v)?.unwrap_or_default()),
                    }
                }
                "collision" => o.collision = flag(key, v)?,
                "physics" => o.physics = flag(key, v)?,
                "up" => o.up = if word(key, v, &["y", "z"])? == "z" { Up::Z } else { Up::Y },
                "units" => o.units = if word(key, v, &["metres", "world"])? == "world" { Units::World } else { Units::Metres },
                "cube" => o.cube = if word(key, v, &["faces", "cross"])? == "cross" { Cube::Cross } else { Cube::Faces },
                "dds" => o.dds = flag(key, v)?,
                "strings" => o.strings = if word(key, v, &["json", "csv"])? == "csv" { StringsFormat::Csv } else { StringsFormat::Json },
                other => {
                    let known = Options::default().json();
                    let keys: Vec<&str> = known.as_object().map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default();
                    return Err(format!("options: unknown key {other:?}; the keys are {}", keys.join(", ")));
                }
            }
        }
        Ok(o)
    }
}

/// One tag to extract.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub tag: TagId,
    /// `group:path`, as the Tags tool writes it.
    pub id: String,
    pub name: String,
    pub group: String,
    pub kind: Kind,
}

/// What one tag would write.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub item: Item,
    pub files: Vec<PathBuf>,
    /// What it leaves out or cannot write, in words.
    pub notes: Vec<String>,
}

/// What one tag wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub id: String,
    pub kind: Kind,
    pub files: Vec<PathBuf>,
    pub notes: Vec<String>,
    pub error: Option<String>,
}

impl Written {
    pub fn json(&self) -> Value {
        json!({
            "tag": self.id,
            "kind": self.kind.id(),
            "files": self.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
            "notes": self.notes,
            "error": self.error,
        })
    }
}

/// A run under way: its queue, one tag a frame ([`App::extract_tick`]).
#[derive(Debug)]
pub struct Job {
    pub out: PathBuf,
    pub options: Options,
    pub queue: Vec<Item>,
    pub next: usize,
    pub results: Vec<Written>,
    pub started: Instant,
    /// The tag a thread is writing, until its row is in.
    away: Option<mpsc::Receiver<Result<Vec<Out>, String>>>,
}

/// The page's and the run's state.
#[derive(Debug, Default)]
pub struct Extract {
    /// The tags picked to extract, in the order picked.
    pub picked: Vec<TagId>,
    pub options: Options,
    /// The output folder typed or chosen; empty is the default
    /// ([`App::extract_default_out`]).
    pub out: String,
    /// The list's filter: words of the path (a folder is its words).
    pub query: String,
    /// The kinds the list shows; empty is every kind.
    pub kinds: Vec<Kind>,
    pub job: Option<Job>,
    /// The last run's rows, kept until the next starts.
    pub last: Vec<Written>,
    /// The output folder for the rows in `last`.
    last_root: Option<PathBuf>,
    /// An API run asked to open Written after the tag list changes maps.
    pub show_written: Option<Vec<TagId>>,
    pub selected_output: Option<PathBuf>,
    /// The page's name lists as typed (comma-separated; empty is all):
    /// variants, regions, permutations and clips, parsed into
    /// [`Options`] by [`names`].
    pub lists: [String; 4],
    /// Why the last start was refused.
    pub note: Option<String>,
}

impl Extract {
    pub(crate) fn remember_run(&mut self, out: PathBuf, rows: Vec<Written>) {
        self.selected_output = None;
        self.last_root = Some(out);
        self.last = rows;
    }

    /// Has the options as the typed name lists say. The clips count only
    /// while animations are written.
    pub fn read_lists(&mut self) {
        let [variants, regions, permutations, clips] = &self.lists;
        let o = &mut self.options;
        o.variants = names(variants);
        o.regions = names(regions);
        o.permutations = if permutations.trim() == "*" { Some(Vec::new()) } else { names(permutations) };
        if o.animations.is_some() {
            o.animations = Some(names(clips).unwrap_or_default());
        }
    }
}

/// The items whose path holds every word of `query` (a folder is its
/// words), of `kinds` (every kind when empty).
pub fn filter(items: Vec<Item>, query: &str, kinds: &[Kind]) -> Vec<Item> {
    let words: Vec<String> = query.split([' ', '\\', '/']).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    items
        .into_iter()
        .filter(|i| kinds.is_empty() || kinds.contains(&i.kind))
        .filter(|i| {
            let name = i.name.to_lowercase();
            words.iter().all(|w| name.contains(w.as_str()))
        })
        .collect()
}

/// A file name of `name` with the characters a file system refuses taken out.
pub fn file_safe(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let s = s.trim().trim_matches('.').to_owned();
    if s.is_empty() { "_".into() } else { s }
}

/// Where a tag's files go under `out`: its path as folders, the last part
/// the files' stem. `objects\weapons\rifle\rifle` is
/// `<out>/objects/weapons/rifle/rifle`.
pub fn base_path(out: &Path, name: &str) -> PathBuf {
    let mut p = out.to_path_buf();
    for part in name.split(['\\', '/']).filter(|s| !s.is_empty() && *s != "." && *s != "..") {
        p.push(file_safe(part));
    }
    p
}

/// `base` with `suffix` added to its file name (`rifle` + `.glb`).
pub fn with_suffix(base: &Path, suffix: &str) -> PathBuf {
    let mut s = base.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Stage a complete file beside its destination so an interruption cannot
/// truncate a file from an earlier extraction.
fn stage_file(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let stage = || -> std::io::Result<_> {
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(bytes)?;
        Ok(file)
    };
    stage().map_err(|e| format!("{}: {e}", path.display()))
}

impl App {
    /// The tags of the map in front that Extract can write, each with its
    /// kind, in the map's order.
    pub fn extract_candidates(&self) -> Vec<Item> {
        self.shown_tags()
            .tags()
            .iter()
            .filter_map(|t| {
                let group = tags::defs::fourcc_text(t.group);
                let kind = Kind::of_group(&group)?;
                Some(Item { tag: t.id, id: format!("{group}:{}", t.name), name: t.name.clone(), group, kind })
            })
            .collect()
    }

    /// The items of `tags`: those Extract cannot write are named with why.
    pub fn extract_items(&self, tags: &[TagId]) -> (Vec<Item>, Vec<(String, String)>) {
        let mut items = Vec::new();
        let mut skipped = Vec::new();
        for &id in tags {
            let Some(t) = self.shown_tags().tag(id) else {
                skipped.push((format!("{:#010x}", id.0), "no such tag in the map in front".to_owned()));
                continue;
            };
            let group = tags::defs::fourcc_text(t.group);
            match Kind::of_group(&group) {
                Some(kind) => items.push(Item { tag: id, id: format!("{group}:{}", t.name), name: t.name.clone(), group, kind }),
                None => skipped.push((format!("{group}:{}", t.name), format!("Extract does not write {group} tags"))),
            }
        }
        (items, skipped)
    }

    /// The folder a run writes to when none is chosen:
    /// `<data>/extract/<map>`.
    pub fn extract_default_out(&self) -> PathBuf {
        let map = self.shown_map_name().unwrap_or("map");
        self.data_root().join("extract").join(file_safe(map))
    }

    /// The page's output folder: the one typed or chosen, else the default.
    pub fn extract_out(&self) -> PathBuf {
        let typed = self.extract.out.trim();
        if typed.is_empty() {
            return self.extract_default_out();
        }
        let path = Path::new(typed);
        if let Ok(tail) = path.strip_prefix("~")
            && let Some(home) = std::env::home_dir()
        {
            return home.join(tail);
        }
        path.to_owned()
    }

    /// The output folder of the running job or the most recent run.
    pub fn extract_result_root(&self) -> Option<&Path> {
        self.extract.job.as_ref().map(|job| job.out.as_path()).or(self.extract.last_root.as_deref())
    }

    /// What `item` would write under `out` with `options`, read from the
    /// tag (its permutations, variants, bitmaps), writing nothing.
    pub fn extract_plan_item(&mut self, item: &Item, out: &Path, options: &Options) -> Planned {
        let base = base_path(out, &item.name);
        let planned = match item.kind {
            Kind::Sound => sound::plan(self, item, &base, options),
            Kind::Model => model::plan(self, item, &base, options),
            Kind::Bitmap => bitmap::plan(self, item, &base, options),
            Kind::Structure => structure::plan(&base, options),
            Kind::Strings => data::plan_strings(&base, options),
            Kind::Scenario => data::plan_scenario(&base),
        };
        match planned {
            Ok((files, notes)) => Planned { item: item.clone(), files, notes },
            Err(why) => Planned { item: item.clone(), files: Vec::new(), notes: vec![why] },
        }
    }

    /// Write `item` under `out`: the files written, or why not.
    pub fn extract_item(&mut self, item: &Item, out: &Path, options: &Options) -> Written {
        let base = base_path(out, &item.name);
        let of_the_disc = self.is_of_the_disc(item);
        let made = match item.kind {
            Kind::Sound => sound::write(self, item, &base, options),
            Kind::Model => model::write(self, item, &base, options),
            Kind::Bitmap => bitmap::write(self, item, &base, options),
            Kind::Structure => structure::Work::new(self, item, &base, options).and_then(structure::Work::run),
            Kind::Strings => data::write_strings(self, item, &base, options),
            Kind::Scenario => data::write_scenario(self, item, &base),
        };
        write_out(item, made.and_then(|files| marked(files, of_the_disc)))
    }

    /// `item` written on a thread: `None` until its row is in. The first
    /// call starts it, and the frame loop is woken when it ends.
    fn extract_away(&mut self, item: &Item, out: &Path, options: &Options) -> Option<Written> {
        let failed = |why: &str| Some(write_out(item, Err(why.to_owned())));
        if let Some(rx) = self.extract.job.as_ref().and_then(|j| j.away.as_ref()) {
            let got = match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => failed("the thread writing it stopped"),
                Ok(made) => Some(write_out(item, made)),
            };
            if let Some(job) = self.extract.job.as_mut() {
                job.away = None;
            }
            return got;
        }
        let work = match structure::Work::new(self, item, &base_path(out, &item.name), options) {
            Ok(work) => work,
            Err(why) => return failed(&why),
        };
        let of_the_disc = self.is_of_the_disc(item);
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("studio-extract".into()).spawn(move || {
            let made = work.run().and_then(|files| marked(files, of_the_disc));
            let _ = tx.send(made);
            crate::api::server::wake();
        });
        if let Err(e) = spawned {
            return failed(&format!("no thread to write it on: {e}"));
        }
        if let Some(job) = self.extract.job.as_mut() {
            job.away = Some(rx);
        }
        None
    }

    /// Start a run of `tags` into `out`; one tag is written a frame
    /// ([`Self::extract_tick`]). Refused while a run is under way or with
    /// nothing Extract can write.
    pub fn extract_start(&mut self, tags: &[TagId], out: PathBuf, options: Options) -> Result<usize, String> {
        if self.extract.job.is_some() {
            return Err("an extraction is running: wait for it to finish".into());
        }
        let (queue, _) = self.extract_items(tags);
        if queue.is_empty() {
            return Err(NOTHING_TO_WRITE.into());
        }
        if let Some(why) = self.extract_stays(&queue) {
            return Err(why);
        }
        let n = queue.len();
        self.extract.selected_output = None;
        self.extract.last.clear();
        self.extract.last_root = None;
        self.extract.note = None;
        self.extract.job =
            Some(Job { out, options, queue, next: 0, results: Vec::new(), started: Instant::now(), away: None });
        Ok(n)
    }

    /// Keep tags already written, and drop the queue and any prepared structure.
    /// The structure worker only produces bytes. It never writes to the destination.
    pub(crate) fn cancel_extract(&mut self) {
        if let Some(job) = self.extract.job.take() {
            self.extract.remember_run(job.out, job.results);
            self.info("Extraction cancelled. Finished tags are kept");
        }
    }

    /// Write the next tag of the running job, or look whether the
    /// structure a thread is writing is done; at its end the rows move to
    /// [`Extract::last`] and the log says how it went.
    pub fn extract_tick(&mut self) {
        let Some(job) = self.extract.job.as_ref() else {
            return;
        };
        let Some(item) = job.queue.get(job.next).cloned() else {
            let job = self.extract.job.take().expect("a job");
            let failed = job.results.iter().filter(|r| r.error.is_some()).count();
            let files: usize = job.results.iter().map(|r| r.files.len()).sum();
            self.info(format!(
                "Extract: {} tags, {files} files into {}{}",
                job.results.len(),
                job.out.display(),
                if failed > 0 { format!(", {failed} failed") } else { String::new() }
            ));
            self.extract.remember_run(job.out, job.results);
            return;
        };
        let (out, options) = (job.out.clone(), job.options.clone());
        let written = if item.kind == Kind::Structure {
            match self.extract_away(&item, &out, &options) {
                Some(row) => row,
                None => return,
            }
        } else {
            self.extract_item(&item, &out, &options)
        };
        if let Some(job) = self.extract.job.as_mut() {
            job.results.push(written);
            job.next += 1;
        }
    }

    /// Run `items` into `out` at once (`extract.run`). Keep the rows and
    /// their output folder, and return the rows written.
    pub fn extract_now(&mut self, items: &[Item], out: &Path, options: &Options) -> Vec<Written> {
        let stays = self.extract_stays(items);
        let written: Vec<_> = items
            .iter()
            .map(|i| match &stays {
                Some(why) if i.kind.is_geometry() => write_out(i, Err(why.clone())),
                _ => self.extract_item(i, out, options),
            })
            .collect();
        if !written.is_empty() {
            self.extract.remember_run(out.to_path_buf(), written.clone());
        }
        written
    }

    /// Why the geometry in `items` is not written, when it has any: the map
    /// in front was built from the player's disc ([`super::disc_mark`]).
    fn extract_stays(&self, items: &[Item]) -> Option<String> {
        items.iter().any(|i| i.kind.is_geometry()).then(|| self.shown_map_stays(Way::Export)).flatten()
    }

    /// The running job as the footer's activity shows it: done, of, and
    /// the tag being written.
    pub fn extract_progress(&self) -> Option<(usize, usize, String)> {
        let job = self.extract.job.as_ref()?;
        let at = job.queue.get(job.next).map_or_else(String::new, |i| i.name.clone());
        Some((job.next, job.queue.len(), at))
    }

    /// The Extract page in front, opened in the strip the first time.
    pub fn extract_show(&mut self) {
        self.open_link_page(super::shell::LinkPage::Extract);
    }
}

/// `files` with the mark in each glb and OBJ when its geometry is the disc's
/// ([`super::disc_mark`]).
fn marked(files: Vec<Out>, of_the_disc: bool) -> Result<Vec<Out>, String> {
    let mark = |f: Out| -> Result<Out, String> {
        match f {
            Out::File(path, glb) if of_the_disc && path.extension().is_some_and(|e| e == "glb") => {
                Ok(Out::File(path, super::disc_mark::marked_glb(&glb)?))
            }
            Out::File(path, obj) if of_the_disc && path.extension().is_some_and(|e| e == "obj") => {
                Ok(Out::File(path, ::content::disc_mark::seal_obj(&obj)))
            }
            other => Ok(other),
        }
    };
    files.into_iter().map(mark).collect()
}

/// Write the files `made` holds: the tag's row, or why it has none.
fn write_out(item: &Item, made: Result<Vec<Out>, String>) -> Written {
    let made = made.and_then(|files| {
        let mut staged = Vec::new();
        let mut notes = Vec::new();
        for f in files {
            match f {
                Out::File(path, bytes) => {
                    let file = stage_file(&path, &bytes)?;
                    staged.push((path, file));
                }
                Out::Note(n) => notes.push(n),
            }
        }
        let mut paths = Vec::new();
        for (path, file) in staged {
            file.persist(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            paths.push(path);
        }
        Ok((paths, notes))
    });
    match made {
        Ok((files, notes)) => Written { id: item.id.clone(), kind: item.kind, files, notes, error: None },
        Err(e) => {
            Written { id: item.id.clone(), kind: item.kind, files: Vec::new(), notes: Vec::new(), error: Some(e) }
        }
    }
}

/// A part of what a kind writes: a file and its bytes, or a note.
#[derive(Debug)]
pub(crate) enum Out {
    File(PathBuf, Vec<u8>),
    Note(String),
}

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;

/// A typed list of names: `None` when empty (all), else each
/// comma-separated name, trimmed.
pub fn names(text: &str) -> Option<Vec<String>> {
    let v: Vec<String> = text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    (!v.is_empty()).then_some(v)
}
