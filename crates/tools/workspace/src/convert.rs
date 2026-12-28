//! `convert` items (docs/apps/studio/studio-redesign.md, "Contents"; "How the
//! game consumes packages", Prepare; "Conversions"): a recipe that names a
//! converter and its settings. The input is the user's own disc, found at
//! prepare time; the outputs stay under the data root. The converters are
//! Rust above this crate (the Halo 1 import, the Map Pack install), handed
//! to [`convert`] as [`Converter`]s; this module decides what runs.
//!
//! - A converter splits its input into [`Unit`]s (a map, a level). Each
//!   unit's key covers the converter's version, the input's identity, the
//!   recipe's settings and the unit's own key ([`unit_key`]).
//! - The stamp, `<data>/packages/stamps/<package>.toml` ([`Stamp`]),
//!   records the key each unit was converted with, or why it failed. It is
//!   written after every unit, so an interrupted run resumes with the units
//!   it had not reached, and a unit whose key changed (a stale stamp) or
//!   whose output is gone is converted again on its own. This includes a
//!   partial output that disappeared after an error. A failure that made
//!   nothing waits for a changed key or a forced run.
//! - A converter may leave a unit that is to convert for a later run
//!   ([`Converter::defers`]: the Halo 3 import before boot leaves its stale
//!   maps whose entry is in place, docs/games/h3/import.md, "Prepare"). The unit is
//!   listed in [`Converted::deferred`] and its stamp line is not touched.
//! - With no input (no disc) and nothing converted before, the package is
//!   off with the converter's reason: the stamp's `off` line, which
//!   [`crate::GameSet::read`] reads ([`inputs_off`]). Outputs converted
//!   before (by a run, or by the converter's own command:
//!   [`Converter::kept`]) keep the package on when the disc is taken away.
//!
//! A `convert` item changes no map: [`crate::builders`] checks its recipe
//! and its `apply` does nothing.
use hostfs::PathExt;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content_hash::Sha256;
use content::package::Kind;
use serde::{Deserialize, Serialize};

use crate::build::{Failure, Loaded};
use crate::builders::Job;
use crate::game::PACKAGES_DIR;

/// The folder under `<data>/packages/` the stamps are kept in; not a
/// package.
pub const STAMPS_DIR: &str = "stamps";

/// The converters a recipe may name: the closed list, as the builders are.
pub const CONVERTERS: [&str; 4] = ["halo1", "halo2-vista", "halo3", "map-pack"];

/// A `convert` item's source, `<name>.convert.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConvertSpec {
    /// One of [`CONVERTERS`].
    pub converter: String,
    /// The converter's own settings (which maps, which sandbox); it refuses
    /// a key it does not know.
    #[serde(default)]
    pub settings: toml::Table,
}

impl ConvertSpec {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "the recipe is not UTF-8".to_owned())?;
        let spec: Self = toml::from_str(text).map_err(|e| format!("the recipe: {e}"))?;
        if spec.converter.is_empty() {
            return Err("the recipe names no converter".into());
        }
        Ok(spec)
    }

    /// The settings as text, for the unit keys.
    fn settings_text(&self) -> String {
        toml::to_string(&self.settings).unwrap_or_default()
    }
}

/// `convert` builder: nothing changes in the map it runs on.
pub(crate) fn apply(_: &mut crate::Cx<'_>, _: &Job<'_>) -> Result<(), Failure> {
    Ok(())
}

pub(crate) fn check(job: &Job<'_>) -> Result<(), Failure> {
    let spec = ConvertSpec::parse(job.source)?;
    if !CONVERTERS.contains(&spec.converter.as_str()) {
        return Err(format!(
            "no converter named {:?} (this build has {})",
            spec.converter,
            CONVERTERS.join(", ")
        )
        .into());
    }
    Ok(())
}

/// What a converter reads: the user's disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub path: PathBuf,
    /// What the lines call it.
    pub label: String,
    /// Changes when the input does (its size and modification time, or
    /// its hash): part of every unit's key.
    pub identity: String,
}

/// One piece of a conversion, done or not as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Its name in the stamp (`a10`, `bloodgulch/h2`).
    pub name: String,
    /// What, beyond the input and the converter, its output depends on.
    pub key: String,
    /// The file or folder it writes: a unit whose output is gone is
    /// converted again.
    pub output: Option<PathBuf>,
}

/// Who is told as a converter starts each level: how many it has done, of
/// how many, and the one it starts. Called from the thread that converts.
#[derive(Clone, Default)]
pub struct Told {
    notify: Option<Arc<dyn Fn(usize, usize, &str) + Send + Sync>>,
    cancel: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl Told {
    pub fn new(told: impl Fn(usize, usize, &str) + Send + Sync + 'static) -> Self {
        Self { notify: Some(Arc::new(told)), cancel: None }
    }

    /// Stop beginning new units when this returns true. A unit that started
    /// keeps writing until it is complete.
    pub fn until(mut self, cancelled: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.cancel = Some(Arc::new(cancelled));
        self
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|cancelled| cancelled())
    }

    pub fn starts(&self, done: usize, total: usize, name: &str) {
        if let Some(told) = &self.notify {
            told(done, total, name);
        }
    }
}

/// A converter: the code a recipe names. It finds its input, lists the
/// units, and converts those it is given in any order and on any threads,
/// saying each as it finishes.
pub trait Converter {
    /// The recipe's `converter` (one of [`CONVERTERS`]).
    fn name(&self) -> &str;
    /// Changes whenever the same input would convert to other output.
    fn version(&self) -> String;
    /// The input for `spec`, or why there is none (no disc): the package is
    /// then off with that reason.
    fn input(&self, spec: &ConvertSpec) -> Result<Input, String>;
    /// Whether output this converter made before the stamps did (by its
    /// own command) is in place: with no input it keeps the package on.
    fn kept(&self, _spec: &ConvertSpec) -> bool {
        false
    }
    /// Whether the unit's declared output and any shared files it needs
    /// are still present. Called both when recording a failure and on reuse.
    fn output_exists(&self, output: &Path) -> bool {
        output.fs_exists()
    }
    /// The units `input` gives under `spec`'s settings, in order. A setting
    /// it does not know is an error.
    fn units(&self, input: &Input, spec: &ConvertSpec) -> Result<Vec<Unit>, String>;
    /// Whether this run leaves `unit`, which is to convert, for a later run
    /// ([`Converted::deferred`]): it is not converted and its stamp line is
    /// left as it was, so it is still to convert next time. None by default.
    fn defers(&self, _unit: &Unit) -> bool {
        false
    }
    /// Whether a forced run forgets the stamp line of `unit`. A run asked
    /// for a few levels forgets theirs alone, so the rest stay as they are.
    fn again(&self, _unit: &str) -> bool {
        true
    }
    /// Whether the stamp line of `unit`, which this run's input does not
    /// give, stays: what it was made from is not in every run's reach.
    fn keeps(&self, _unit: &str) -> bool {
        false
    }
    /// Convert `todo`, calling `done` with each unit's name and outcome as
    /// it finishes. A unit it never calls `done` for is left for the next
    /// run. Every line the converter has for the person goes through `say`
    /// (one line per call, no newline), never to stdout or stderr: the
    /// caller may own the terminal (`h2 import`'s screen).
    fn convert(
        &self,
        input: &Input,
        spec: &ConvertSpec,
        todo: &[Unit],
        say: &mut dyn FnMut(String),
        done: &mut dyn FnMut(&str, Result<(), String>),
    );
}

/// A failed unit and whether it left a usable output to track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitFailed {
    pub key: String,
    pub why: String,
    /// If this output goes missing, retry even with the same key.
    #[serde(default)]
    pub had_output: bool,
}

/// One `convert` item's record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemStamp {
    /// The item's index in the manifest.
    pub index: usize,
    pub converter: String,
    /// The input last converted from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Why the package is off: no input, and nothing converted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off: Option<String>,
    /// Unit name to the key it was converted with.
    #[serde(default)]
    pub done: BTreeMap<String, String>,
    #[serde(default)]
    pub failed: BTreeMap<String, UnitFailed>,
}

/// `<data>/packages/stamps/<package>.toml`: what a package's `convert`
/// items made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stamp {
    #[serde(default, rename = "item")]
    pub items: Vec<ItemStamp>,
}

const STAMP_HEAD: &str = "# What this package's convert items made (docs/apps/studio/studio-redesign.md,\n\
     # \"Conversions\"). Delete it, or run `h2 package prepare --force`, to convert again.\n";

impl Stamp {
    /// The stamp at `path`; none when it is missing or does not read (then
    /// everything converts again).
    pub fn read(path: &Path) -> Option<Self> {
        toml::from_str(&hostfs::read_to_string(path).ok()?).ok()
    }

    /// Write it whole, through a temporary file, so a stopped run leaves
    /// the last complete stamp.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        let dir = path.parent().ok_or("the stamp has no folder")?;
        hostfs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("stamp");
        let tmp = dir.join(format!(".{name}.tmp-{}", timeline::process_id()));
        hostfs::write(&tmp, format!("{STAMP_HEAD}{text}"))
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        hostfs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The slot of item `index`; a fresh one when it is new or was another
    /// converter's.
    fn slot(&mut self, index: usize, converter: &str) -> usize {
        match self.items.iter().position(|i| i.index == index) {
            Some(at) => {
                if self.items[at].converter != converter {
                    self.items[at] = ItemStamp {
                        index,
                        converter: converter.to_owned(),
                        ..ItemStamp::default()
                    };
                }
                at
            }
            None => {
                self.items.push(ItemStamp {
                    index,
                    converter: converter.to_owned(),
                    ..ItemStamp::default()
                });
                self.items.len() - 1
            }
        }
    }
}

/// Where package `package`'s stamp is kept.
pub fn stamp_path(data_root: &Path, package: &str) -> PathBuf {
    data_root
        .join(PACKAGES_DIR)
        .join(STAMPS_DIR)
        .join(format!("{package}.toml"))
}

/// The packages the stamps under `data_root` leave off for want of input,
/// with the reason.
pub fn inputs_off(data_root: &Path) -> BTreeMap<String, String> {
    let dir = data_root.join(PACKAGES_DIR).join(STAMPS_DIR);
    let mut out = BTreeMap::new();
    for e in hostfs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(stamp) = Stamp::read(&path) else {
            continue;
        };
        if let Some(why) = stamp.items.iter().find_map(|i| i.off.clone()) {
            out.insert(id.to_owned(), why);
        }
    }
    out
}

/// The key a unit is converted with: the converter, its version, the
/// input's identity, the recipe's settings and the unit's own key.
pub fn unit_key(
    converter: &str,
    version: &str,
    input: &Input,
    spec: &ConvertSpec,
    unit: &Unit,
) -> String {
    let text = format!(
        "{converter}\n{version}\n{}\n{}\n{}\n{}",
        input.identity,
        spec.settings_text(),
        unit.name,
        unit.key
    );
    Sha256::of(text.as_bytes()).to_string()
}

/// A unit converted in this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub package: String,
    pub item: usize,
    pub unit: String,
}

/// A package left off: its converter found no input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputOff {
    pub package: String,
    pub item: usize,
    pub why: String,
}

/// An item or a unit that did not convert in this run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertFailed {
    pub package: String,
    pub item: usize,
    /// `None`: the whole item (its recipe, its input's units).
    pub unit: Option<String>,
    pub why: String,
}

/// An item whose converter this run does not have (switched off for the
/// run): its stamp is left as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub package: String,
    pub item: usize,
    pub converter: String,
}

/// What [`convert`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Converted {
    pub ran: Vec<Ran>,
    /// Units whose stamp held their key: not converted again.
    pub held: usize,
    /// Failed units with the same key and no loss of output.
    pub not_retried: usize,
    /// Units a dry run ([`pending`]) found to convert, and did not.
    pub to_convert: usize,
    /// Of the units to convert (in `to_convert`, or converted), those
    /// converted before: a stamp line under another key, or their output
    /// in place. The rest are new: a stale package is told from a new one
    /// by this, not by the units it holds.
    pub again: usize,
    /// Units to convert that the converter left for a later run
    /// ([`Converter::defers`]): in neither `ran` nor `to_convert`.
    pub deferred: Vec<Ran>,
    pub off: Vec<InputOff>,
    pub failed: Vec<ConvertFailed>,
    pub skipped: Vec<Skipped>,
}

/// Run the `convert` items of `packages` with `converters`, under
/// `data_root`'s stamps. `force` forgets what the stamps of the items that
/// run say. Every unit is a line through `say`.
pub fn convert(
    data_root: &Path,
    packages: &[Loaded],
    converters: &[&dyn Converter],
    force: bool,
    say: &mut dyn FnMut(String),
) -> Converted {
    run(data_root, packages, converters, force, false, say)
}

/// What [`convert`] would convert, converting nothing: the same walk of
/// the stamps, ending at each item's list of units to do
/// ([`Converted::to_convert`]). A failed unit with the same key is pending
/// only if its recorded output disappeared. No stamp is written.
pub fn pending(
    data_root: &Path,
    packages: &[Loaded],
    converters: &[&dyn Converter],
    say: &mut dyn FnMut(String),
) -> Converted {
    run(data_root, packages, converters, false, true, say)
}

fn run(
    data_root: &Path,
    packages: &[Loaded],
    converters: &[&dyn Converter],
    force: bool,
    dry: bool,
    say: &mut dyn FnMut(String),
) -> Converted {
    let mut out = Converted::default();
    for p in packages {
        let id = p.package.manifest.package.id.clone();
        let items: Vec<usize> = p
            .package
            .manifest
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.kind == Kind::Convert)
            .map(|(n, _)| n)
            .collect();
        if items.is_empty() {
            continue;
        }
        let path = stamp_path(data_root, &id);
        let mut stamp = Stamp::read(&path).unwrap_or_default();
        stamp.items.retain(|s| items.contains(&s.index));
        for index in items {
            convert_item(
                p, &id, index, converters, force, dry, &path, &mut stamp, &mut out, say,
            );
        }
        if dry {
            continue;
        }
        if stamp.items.is_empty() && !path.fs_exists() {
            continue;
        }
        if let Err(e) = stamp.write(&path) {
            say(format!("{id}: could not write the stamp: {e}"));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn convert_item(
    p: &Loaded,
    id: &str,
    index: usize,
    converters: &[&dyn Converter],
    force: bool,
    dry: bool,
    path: &Path,
    stamp: &mut Stamp,
    out: &mut Converted,
    say: &mut dyn FnMut(String),
) {
    let item = &p.package.manifest.items[index];
    let fail = |out: &mut Converted, unit: Option<String>, why: String| {
        out.failed.push(ConvertFailed {
            package: id.to_owned(),
            item: index,
            unit,
            why,
        });
    };
    let spec = item
        .source
        .as_ref()
        .and_then(|s| p.files.get(s))
        .ok_or_else(|| "the item has no recipe".to_owned())
        .and_then(|b| ConvertSpec::parse(b));
    let spec = match spec {
        Ok(s) => s,
        Err(why) => return fail(out, None, why),
    };
    let Some(conv) = converters.iter().find(|c| c.name() == spec.converter) else {
        out.skipped.push(Skipped {
            package: id.to_owned(),
            item: index,
            converter: spec.converter.clone(),
        });
        return;
    };
    let at = stamp.slot(index, &spec.converter);
    if force {
        stamp.items[at].done.retain(|n, _| !conv.again(n));
        stamp.items[at].failed.retain(|n, _| !conv.again(n));
    }
    let input = match conv.input(&spec) {
        Ok(i) => i,
        Err(why) => {
            let kept = conv.kept(&spec);
            let st = &mut stamp.items[at];
            if st.done.is_empty() && !kept {
                st.off = Some(why.clone());
                out.off.push(InputOff {
                    package: id.to_owned(),
                    item: index,
                    why,
                });
            } else {
                // What was converted before stays, and so does the package.
                st.off = None;
                out.held += st.done.len();
            }
            return;
        }
    };
    {
        let st = &mut stamp.items[at];
        st.off = None;
        st.input = Some(input.label.clone());
    }
    let units = match conv.units(&input, &spec) {
        Ok(u) => u,
        Err(why) => return fail(out, None, why),
    };
    let version = conv.version();
    let keys: BTreeMap<String, String> = units
        .iter()
        .map(|u| {
            (
                u.name.clone(),
                unit_key(conv.name(), &version, &input, &spec, u),
            )
        })
        .collect();
    let mut todo = Vec::new();
    let mut again = 0;
    {
        let st = &mut stamp.items[at];
        st.done.retain(|n, _| keys.contains_key(n) || conv.keeps(n));
        st.failed.retain(|n, _| keys.contains_key(n) || conv.keeps(n));
        for u in &units {
            let key = &keys[&u.name];
            let made = u.output.as_deref().is_none_or(|o| conv.output_exists(o));
            if st.done.get(&u.name) == Some(key) && made {
                out.held += 1;
            } else if st.failed.get(&u.name).is_some_and(|f| f.key == *key && (!f.had_output || made)) {
                out.not_retried += 1;
            } else if conv.defers(u) {
                // Left for a later run: its stamp line stays as it is.
                out.deferred.push(Ran {
                    package: id.to_owned(),
                    item: index,
                    unit: u.name.clone(),
                });
            } else {
                let before = st.done.contains_key(&u.name)
                    || st.failed.contains_key(&u.name)
                    || u.output.as_deref().is_some_and(|o| conv.output_exists(o));
                again += usize::from(before);
                st.done.remove(&u.name);
                st.failed.remove(&u.name);
                todo.push(u.clone());
            }
        }
    }
    if todo.is_empty() {
        return;
    }
    out.again += again;
    if dry {
        out.to_convert += todo.len();
        return;
    }
    say(format!(
        "{id}: converting {} of {} from {}",
        todo.len(),
        units.len(),
        input.label
    ));
    let wanted: BTreeMap<_, _> = todo.iter().map(|u| (u.name.as_str(), u.output.as_deref())).collect();
    let mut told: BTreeSet<String> = BTreeSet::new();
    // The converter's own lines and the per-unit lines share `say`.
    let said = RefCell::new(&mut *say);
    let say = |line: String| (**said.borrow_mut())(line);
    conv.convert(&input, &spec, &todo, &mut |line| say(line), &mut |name, r| {
        let Some(&output) = wanted.get(name) else { return };
        if !told.insert(name.to_owned()) {
            return;
        }
        let key = keys[name].clone();
        let st = &mut stamp.items[at];
        match r {
            Ok(()) => {
                st.done.insert(name.to_owned(), key);
                out.ran.push(Ran {
                    package: id.to_owned(),
                    item: index,
                    unit: name.to_owned(),
                });
                say(format!("{id}: {name}: done"));
            }
            Err(why) => {
                st.failed.insert(
                    name.to_owned(),
                    UnitFailed {
                        key,
                        had_output: output.is_some_and(|o| conv.output_exists(o)),
                        why: why.clone(),
                    },
                );
                say(format!("{id}: {name}: failed: {why}"));
                out.failed.push(ConvertFailed {
                    package: id.to_owned(),
                    item: index,
                    unit: Some(name.to_owned()),
                    why,
                });
            }
        }
        if let Err(e) = stamp.write(path) {
            say(format!("{id}: could not write the stamp: {e}"));
        }
    });
    for u in todo.iter().filter(|u| !told.contains(&u.name)) {
        fail(
            out,
            Some(u.name.clone()),
            "the converter stopped before it; the next run converts it".into(),
        );
    }
}
