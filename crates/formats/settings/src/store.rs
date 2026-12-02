//! [`Store`]: every setting's running and saved value, the handles, the
//! one writer.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::def::{Apply, Def, Value};
use crate::file;

/// Where a setting's value in effect came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Default,
    File,
    /// The environment variable named.
    Env(&'static str),
    /// A command-line flag: the setting's own (`--fps`) or `--set`.
    Flag(&'static str),
    /// The run decided, for the reason given (`audio is off`).
    Forced(String),
}

impl Source {
    /// A row cannot change a value from here.
    pub fn locks(&self) -> bool {
        !matches!(self, Source::Default | Source::File)
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Default => f.write_str("default"),
            Source::File => f.write_str("settings file"),
            Source::Env(v) => f.write_str(v),
            Source::Flag(v) => f.write_str(v),
            Source::Forced(why) => f.write_str(why),
        }
    }
}

/// A value given on the command line: `key` is a setting key, `value` its
/// text, `flag` how it was given (`--fps`, `--set`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flag {
    pub key: String,
    pub value: String,
    pub flag: &'static str,
}

impl Flag {
    /// `key=value` from `--set`.
    pub fn parse_set(text: &str) -> Result<Flag, String> {
        let (k, v) = text
            .split_once('=')
            .ok_or_else(|| format!("--set {text:?}: expected key=value"))?;
        Ok(Flag {
            key: k.trim().into(),
            value: v.trim().into(),
            flag: "--set",
        })
    }
}

/// A bad value somewhere, reported once; the next source was used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub key: Option<&'static str>,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A setting as a row, the CLI and the log see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// What the run uses now (the handles' value).
    pub value: Value,
    /// What the file holds, or would hold: the user's choice.
    pub saved: Value,
    /// What a row shows: `value` when locked, else `saved`.
    pub shown: Value,
    pub source: Source,
    pub locked: bool,
    /// `shown` takes effect only after a restart (or the next map).
    pub pending: bool,
}

/// What a [`Store::set`] or [`Store::step`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The setting afterwards.
    pub state: State,
    /// The saved value changed.
    pub changed: bool,
    /// Why the file was not written, when it was not.
    pub not_saved: Option<String>,
    /// The value given was not one the setting knows, so it was reset to
    /// the default: the log line, naming the setting.
    pub reset: Option<String>,
}

impl Outcome {
    /// What the log says after a row press: `graphics.fps: 60 from the
    /// next launch`, `graphics.fov: set by H2_FOV; row locked`.
    pub fn describe(&self, def: &Def) -> String {
        let name = def.key;
        let s = &self.state;
        if let Some(reset) = &self.reset {
            return reset.clone();
        }
        match (s.locked, s.pending) {
            (true, _) => format!("{name}: set by {}; row locked", s.source),
            (false, true) => format!("{name}: {} from the next launch", def.name(s.shown)),
            (false, false) => format!("{name}: {}", def.name(s.shown)),
        }
    }
}

/// Why a [`Store::set`] was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    Unknown(String),
    Invalid(String),
}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetError::Unknown(k) => write!(f, "no setting {k:?}"),
            SetError::Invalid(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for SetError {}

/// A type a [`Setting`] handle reads as.
pub trait SettingType: Copy {
    fn from_bits(bits: i64) -> Self;
}

impl SettingType for bool {
    fn from_bits(bits: i64) -> Self {
        bits != 0
    }
}

impl SettingType for i64 {
    fn from_bits(bits: i64) -> Self {
        bits
    }
}

impl SettingType for u32 {
    fn from_bits(bits: i64) -> Self {
        u32::try_from(bits).unwrap_or(0)
    }
}

/// A setting's value in effect, read with one atomic load. Safe to read
/// with guest memory held: it takes no lock.
pub struct Setting<T> {
    cell: Arc<AtomicI64>,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for Setting<T> {
    fn clone(&self) -> Self {
        Setting {
            cell: Arc::clone(&self.cell),
            _t: PhantomData,
        }
    }
}

impl<T: SettingType> Setting<T> {
    pub fn get(&self) -> T {
        T::from_bits(self.cell.load(Ordering::Acquire))
    }
}

struct Entry {
    def: &'static Def,
    live: Arc<AtomicI64>,
    running: Value,
    saved: Value,
    source: Source,
    /// The file holds a value this build does not know (another build's,
    /// or a device not plugged in): `saved` is the default, and the file
    /// keeps its entry until a set writes one, even a set of the default.
    kept: bool,
}

impl Entry {
    fn state(&self) -> State {
        let locked = self.source.locks();
        let shown = if locked { self.running } else { self.saved };
        State {
            value: self.running,
            saved: self.saved,
            shown,
            source: self.source.clone(),
            locked,
            pending: shown != self.running,
        }
    }

    fn run_with(&mut self, v: Value) -> bool {
        let changed = self.running != v;
        self.running = v;
        self.live.store(v.bits(), Ordering::Release);
        changed
    }
}

type Callback = Arc<dyn Fn(&Value) + Send + Sync>;

struct Inner {
    entries: Vec<Entry>,
    callbacks: Vec<(usize, Callback)>,
    /// Per-profile values (`[profiles."<name>".<table>] key = v`): what a
    /// player profile has, by profile name, then key. A key a profile has
    /// no value for is absent, not the default.
    profiles: BTreeMap<String, BTreeMap<&'static str, Value>>,
    /// Per-profile text set this run, by profile then key: read before the
    /// file, so a store with no file keeps what was set.
    texts: BTreeMap<String, BTreeMap<String, String>>,
    /// The settings file held as text in memory, for a host with no files
    /// ([`Store::load_text`]): every save edits it as it would the file.
    doc: Option<toml::Table>,
    /// Saves to `doc` so far ([`Store::revision`]).
    revision: u64,
}

/// Every setting of a run.
pub struct Store {
    file: Option<PathBuf>,
    inner: Mutex<Inner>,
}

impl Store {
    /// Loads `defs` from `file` (read once; written on each change), the
    /// environment (`env` answers a variable's text) and `flags`. Returns
    /// the store and every problem met, each reported once.
    pub fn load(
        defs: &[&'static Def],
        file: Option<&Path>,
        env: &dyn Fn(&str) -> Option<String>,
        flags: &[Flag],
    ) -> (Store, Vec<Problem>) {
        Store::build(defs, file.map(file::read_table), file, false, env, flags)
    }

    /// Loads `defs` from `text`, the settings file's TOML held in memory
    /// (empty for none), as [`Store::load`] loads them from the file, for a
    /// host with no files (the browser, which keeps the text in the page).
    /// Each save edits the text instead of a file: [`Store::text`] gives it
    /// and [`Store::revision`] counts the saves. Text that is not TOML is
    /// reported and replaced by the first save.
    pub fn load_text(
        defs: &[&'static Def],
        text: &str,
        env: &dyn Fn(&str) -> Option<String>,
        flags: &[Flag],
    ) -> (Store, Vec<Problem>) {
        let table = if text.trim().is_empty() {
            Ok(None)
        } else {
            text.parse::<toml::Table>()
                .map(Some)
                .map_err(|e| format!("{}: {e}", file::TEXT))
        };
        Store::build(defs, Some(table), None, true, env, flags)
    }

    fn build(
        defs: &[&'static Def],
        read: Option<Result<Option<toml::Table>, String>>,
        file: Option<&Path>,
        in_memory: bool,
        env: &dyn Fn(&str) -> Option<String>,
        flags: &[Flag],
    ) -> (Store, Vec<Problem>) {
        let mut problems = Vec::new();
        let table = match read {
            Some(Ok(t)) => t,
            Some(Err(e)) => {
                problems.push(Problem {
                    key: None,
                    message: format!("{e}; settings file ignored"),
                });
                None
            }
            None => None,
        };
        let mut keys = std::collections::HashSet::new();
        for d in defs {
            if !keys.insert(d.key) {
                problems.push(Problem {
                    key: Some(d.key),
                    message: format!("{}: defined twice", d.key),
                });
            }
        }
        for f in flags
            .iter()
            .filter(|f| !defs.iter().any(|d| d.accepts_key(&f.key)))
        {
            problems.push(Problem {
                key: None,
                message: format!("{} {}: no such setting; ignored", f.flag, f.key),
            });
        }
        let mut entries = Vec::new();
        for &def in defs {
            let mut report = |message: String| {
                problems.push(Problem {
                    key: Some(def.key),
                    message,
                })
            };
            // A value the game does not know (a file's, the environment's)
            // is not used: the setting resets to its default.
            let reset_to = format!("reset to the default, {}", def.name(def.default));
            let mut kept = false;
            let from_file = table.as_ref().and_then(|t| match file::lookup(t, def) {
                Ok(v) => v,
                Err(e) => {
                    let path = match file {
                        Some(p) => p.display().to_string(),
                        None if in_memory => file::TEXT.to_owned(),
                        None => String::new(),
                    };
                    // A value this build does not know runs and shows as
                    // the default, and the file keeps it: another build
                    // (newer, older, another worktree's) may know it, and
                    // a device that is not plugged in may be back next
                    // run. Only the player's next set replaces it.
                    let what = if def.host_listed() { "shown as the default" } else { "runs as the default" };
                    report(format!("{path}: {e}; {what}, {}; kept in the file", def.name(def.default)));
                    kept = true;
                    Some(def.default)
                }
            });
            let from_env = def.env.and_then(|name| {
                let text = env(name)?;
                let text = text.trim();
                if text.is_empty() {
                    return None;
                }
                match def.parse_env_text(text) {
                    Ok(v) => Some((v, Source::Env(name))),
                    Err(e) => {
                        report(format!("{name}={text:?}: {e}; {reset_to}"));
                        Some((def.default, Source::Default))
                    }
                }
            });
            let from_env = from_env.or_else(|| {
                let scale = def.legacy_scale()?;
                let text = env(scale.env)?;
                if text.trim().is_empty() {
                    return None;
                }
                scale
                    .parse(&text)
                    .map_err(|e| report(format!("{}={text:?}: {e}; ignored", scale.env)))
                    .ok()
                    .map(|r| (r.value(), Source::Env(scale.env)))
            });
            let from_flag = flags
                .iter()
                .rev()
                .find(|f| def.accepts_key(&f.key) && !f.value.trim().is_empty())
                .and_then(|f| {
                    def.parse_key(&f.key, &f.value)
                        .map_err(|e| report(format!("{} {}: {e}; ignored", f.flag, f.key)))
                        .ok()
                        .map(|v| (v, Source::Flag(f.flag)))
                });
            let saved = from_file.unwrap_or(def.default);
            let (running, source) = from_flag.or(from_env).unwrap_or(match from_file {
                Some(v) => (v, Source::File),
                None => (def.default, Source::Default),
            });
            entries.push(Entry {
                def,
                live: Arc::new(AtomicI64::new(running.bits())),
                running,
                saved,
                source,
                kept,
            });
        }
        let profiles = table
            .as_ref()
            .map(|t| {
                file::profile_values(t, defs, &mut |message| {
                    problems.push(Problem { key: None, message })
                })
            })
            .unwrap_or_default();
        let doc = in_memory.then(|| table.clone().unwrap_or_default());
        let revision = 0;
        let store = Store {
            file: file.map(Path::to_path_buf),
            inner: Mutex::new(Inner {
                entries,
                callbacks: Vec::new(),
                profiles,
                texts: BTreeMap::new(),
                doc,
                revision,
            }),
        };
        (store, problems)
    }

    /// A store of `defs` at their defaults, with no file: for tests and
    /// headless runs.
    pub fn defaults(defs: &[&'static Def]) -> Store {
        Store::load(defs, None, &|_| None, &[]).0
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn index(inner: &Inner, key: &str) -> Option<usize> {
        inner.entries.iter().position(|e| e.def.key == key)
    }

    /// The settings file, if the store writes one.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The settings file's TOML as a [`Store::load_text`] store holds it,
    /// with every save so far; `None` for a store with a file or none.
    /// Loading it again gives the same saved values and profiles.
    pub fn text(&self) -> Option<String> {
        let g = self.lock();
        g.doc.as_ref().map(|t| toml::to_string(t).unwrap_or_default())
    }

    /// Saves to a [`Store::load_text`] store's text so far: a host keeps
    /// [`Store::text`] again when this moves.
    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// Writes a save: to the file, or to the text held in memory.
    fn save(&self, g: &mut Inner, write: impl FnOnce(&Path) -> Result<(), String>, edit: impl FnOnce(&mut toml::Table) -> Result<(), String>) -> Option<String> {
        if let Some(path) = self.file.as_deref() {
            return write(path).err();
        }
        let doc = g.doc.as_mut()?;
        match edit(doc) {
            Ok(()) => {
                g.revision += 1;
                None
            }
            Err(e) => Some(format!("{}: {e}", file::TEXT)),
        }
    }

    /// Every setting, in definition order.
    pub fn defs(&self) -> Vec<&'static Def> {
        self.lock().entries.iter().map(|e| e.def).collect()
    }

    pub fn def(&self, key: &str) -> Option<&'static Def> {
        let g = self.lock();
        Self::index(&g, key).map(|i| g.entries[i].def)
    }

    /// The handle of `key`. Panics if no such setting was loaded: keys
    /// are static and a test covers every one used.
    pub fn handle<T: SettingType>(&self, key: &str) -> Setting<T> {
        let g = self.lock();
        let i = Self::index(&g, key).unwrap_or_else(|| panic!("no setting {key:?}"));
        Setting {
            cell: Arc::clone(&g.entries[i].live),
            _t: PhantomData,
        }
    }

    pub fn state(&self, key: &str) -> Option<State> {
        let g = self.lock();
        Self::index(&g, key).map(|i| g.entries[i].state())
    }

    /// The value in effect.
    pub fn get(&self, key: &str) -> Option<Value> {
        self.state(key).map(|s| s.value)
    }

    /// The run decides `key` (`reason` says why): it runs with `v`, locked,
    /// whatever the flags, the environment and the file said. The file is
    /// not written.
    pub fn force(&self, key: &str, v: Value, reason: &str) -> Result<(), SetError> {
        let fire = {
            let mut g = self.lock();
            let i = Self::index(&g, key).ok_or_else(|| SetError::Unknown(key.into()))?;
            let v = g.entries[i].def.check(v).map_err(SetError::Invalid)?;
            let e = &mut g.entries[i];
            e.source = Source::Forced(reason.into());
            e.run_with(v).then(|| callbacks(&g, i))
        };
        fire_all(fire, v);
        Ok(())
    }

    /// The run uses `v` for `key` for a while, whatever set it before
    /// (a flag, the environment, the file or the run itself), and nothing
    /// is written: the saved value and the source stay as they were.
    /// Returns the value the run was using; giving it back to `run_as`
    /// puts the setting as it was. A film plays under the settings it was
    /// recorded with and hands the viewer's back afterwards
    /// (docs/live/theater-state/theater-design.md, "Starting a film in the running game").
    pub fn run_as(&self, key: &str, v: Value) -> Result<Value, SetError> {
        let (before, fire) = {
            let mut g = self.lock();
            let i = Self::index(&g, key).ok_or_else(|| SetError::Unknown(key.into()))?;
            let v = g.entries[i].def.check(v).map_err(SetError::Invalid)?;
            let e = &mut g.entries[i];
            let before = e.running;
            (before, e.run_with(v).then(|| callbacks(&g, i)))
        };
        fire_all(fire, v);
        Ok(before)
    }

    /// Sets the user's choice of `key` and saves it. A `Live` setting
    /// changes the handles at once and runs the `on_change` callbacks
    /// (after the store's lock is released); the others keep running with
    /// what they started with. Locked, nothing changes and nothing is
    /// written.
    pub fn set(&self, key: &str, v: Value) -> Result<Outcome, SetError> {
        let (outcome, fire) = {
            let mut g = self.lock();
            let i = Self::index(&g, key).ok_or_else(|| SetError::Unknown(key.into()))?;
            let def = g.entries[i].def;
            // A value the setting does not know resets it to the default.
            let (v, reset) = match def.check(v) {
                Ok(v) => (v, None),
                Err(e) => (
                    def.default,
                    Some(format!(
                        "{}: {e}; reset to the default, {}",
                        def.key,
                        def.name(def.default)
                    )),
                ),
            };
            let e = &mut g.entries[i];
            if e.source.locks() || (e.saved == v && !e.kept) {
                let state = e.state();
                return Ok(Outcome {
                    state,
                    changed: false,
                    not_saved: None,
                    reset,
                });
            }
            // A kept file value is replaced by the player's choice, even
            // the default this build already runs.
            e.saved = v;
            let ran = def.apply == Apply::Live && e.run_with(v);
            let not_saved = self.save(&mut g, |p| file::write_value(p, def, v), |doc| file::set_value(doc, def, v));
            if not_saved.is_none() {
                g.entries[i].kept = false;
            }
            let state = g.entries[i].state();
            let fire = ran.then(|| callbacks(&g, i));
            let outcome = Outcome {
                state,
                changed: true,
                not_saved,
                reset,
            };
            (outcome, fire)
        };
        fire_all(fire, outcome.state.value);
        Ok(outcome)
    }

    /// A row press: the value after the one shown ([`Def::next`]), set.
    pub fn step(&self, key: &str) -> Result<Outcome, SetError> {
        let (def, shown) = {
            let g = self.lock();
            let i = Self::index(&g, key).ok_or_else(|| SetError::Unknown(key.into()))?;
            (g.entries[i].def, g.entries[i].state().shown)
        };
        self.set(key, def.next(shown))
    }

    /// `f` runs with the new value each time `key`'s value in effect
    /// changes, after the store's lock is released.
    pub fn on_change(&self, key: &str, f: impl Fn(&Value) + Send + Sync + 'static) {
        let mut g = self.lock();
        let i = Self::index(&g, key).unwrap_or_else(|| panic!("no setting {key:?}"));
        g.callbacks.push((i, Arc::new(f)));
    }
}

/// Per-profile values: settings a player profile carries, kept apart from
/// the run's own value of the same key (which the handles read). Nothing
/// here locks or runs callbacks; the file is written on each change.
impl Store {
    /// `profile`'s value of `key`: `None` when the profile has none (an
    /// unknown profile has none of any key).
    pub fn profile_get(&self, profile: &str, key: &str) -> Option<Value> {
        self.lock().profiles.get(profile)?.get(key).copied()
    }

    /// Every value `profile` has, in key order.
    pub fn profile_values(&self, profile: &str) -> Vec<(&'static str, Value)> {
        self.lock()
            .profiles
            .get(profile)
            .map(|m| m.iter().map(|(k, v)| (*k, *v)).collect())
            .unwrap_or_default()
    }

    /// Every profile with a value.
    pub fn profiles(&self) -> Vec<String> {
        self.lock().profiles.keys().cloned().collect()
    }

    /// Sets `profile`'s value of `key` and saves it. `Ok(Some(why))` when
    /// the value changed for this run but the file was not written (a file
    /// that is not TOML is never overwritten).
    pub fn profile_set(
        &self,
        profile: &str,
        key: &str,
        v: Value,
    ) -> Result<Option<String>, SetError> {
        if profile.is_empty() {
            return Err(SetError::Invalid("a profile needs a name".into()));
        }
        let mut g = self.lock();
        let i = Self::index(&g, key).ok_or_else(|| SetError::Unknown(key.into()))?;
        let def = g.entries[i].def;
        let v = def.check(v).map_err(SetError::Invalid)?;
        let old = g
            .profiles
            .entry(profile.to_owned())
            .or_default()
            .insert(def.key, v);
        if old == Some(v) {
            return Ok(None);
        }
        let (t, k) = def.table_key();
        Ok(self.save(
            &mut g,
            |p| file::write_profile_value(p, profile, def, v),
            |doc| file::set_profile_toml(doc, profile, t, k, def.to_toml(v)),
        ))
    }

    /// `profile`'s text value of `table.key`, for the few per-profile
    /// values that are names (a [`Def`] holds a bool or a whole number).
    /// What this run set, else the file's. `Ok(None)` when there is none;
    /// an error when the file holds something that is not text. Nothing is
    /// registered: any `table.key` may be asked for, and a file's other
    /// keys are never touched.
    pub fn profile_text(&self, profile: &str, key: &str) -> Result<Option<String>, String> {
        file::split_key(key)?;
        if let Some(t) = self
            .lock()
            .texts
            .get(profile)
            .and_then(|m| m.get(key))
            .cloned()
        {
            return Ok(Some(t));
        }
        if let Some(doc) = self.lock().doc.as_ref() {
            return file::profile_text(doc, profile, key);
        }
        let Some(path) = self.file.as_deref() else {
            return Ok(None);
        };
        match file::read_table(path)? {
            Some(table) => file::profile_text(&table, profile, key),
            None => Ok(None),
        }
    }

    /// Sets `profile`'s text value of `table.key` and saves it, as
    /// [`Store::profile_set`] does: `Ok(Some(why))` when the value holds
    /// for this run but the file was not written.
    pub fn profile_text_set(
        &self,
        profile: &str,
        key: &str,
        text: &str,
    ) -> Result<Option<String>, SetError> {
        if profile.is_empty() {
            return Err(SetError::Invalid("a profile needs a name".into()));
        }
        let (t, k) = file::split_key(key).map_err(SetError::Invalid)?;
        let mut g = self.lock();
        g.texts
            .entry(profile.to_owned())
            .or_default()
            .insert(key.to_owned(), text.to_owned());
        Ok(self.save(
            &mut g,
            |p| file::write_profile_text(p, profile, key, text),
            |doc| file::set_profile_toml(doc, profile, t, k, toml::Value::String(text.into())),
        ))
    }
}

fn callbacks(g: &Inner, i: usize) -> Vec<Callback> {
    g.callbacks
        .iter()
        .filter(|(at, _)| *at == i)
        .map(|(_, f)| Arc::clone(f))
        .collect()
}

fn fire_all(fire: Option<Vec<Callback>>, v: Value) {
    for f in fire.into_iter().flatten() {
        f(&v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::tests::{FOV, FPS, SPEAKER};
    use std::sync::atomic::AtomicUsize;

    const ALL: &[&Def] = &[&FOV, &FPS, &SPEAKER];

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join(crate::SETTINGS_FILE)
    }

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    fn load(
        path: &Path,
        e: &'static [(&'static str, &'static str)],
        flags: &[Flag],
    ) -> (Store, Vec<Problem>) {
        Store::load(ALL, Some(path), &env(e), flags)
    }

    /// A store over the settings file held as text (the browser's): each
    /// save moves the revision and lands in the text, which loads back to
    /// the same saved values, profiles and text values; an unknown value in
    /// the text runs as the default and is kept there, as in a file.
    #[test]
    fn a_text_store_saves_into_its_text_and_loads_back() {
        let (store, problems) = Store::load_text(ALL, "", &|_| None, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(store.revision(), 0);
        assert_eq!(store.text().as_deref(), Some(""));
        store.set(FOV.key, Value::Int(90)).unwrap();
        store.profile_set("Alex", SPEAKER.key, Value::Bool(false)).unwrap();
        assert_eq!(store.profile_text_set("Alex", "forge.monitor_model", "spark").unwrap(), None);
        assert_eq!(store.revision(), 3);
        // The same value again is no save.
        store.set(FOV.key, Value::Int(90)).unwrap();
        assert_eq!(store.revision(), 3);
        let text = store.text().unwrap();

        let (back, problems) = Store::load_text(ALL, &text, &|_| None, &[]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(back.get(FOV.key), Some(Value::Int(90)));
        assert_eq!(back.state(FOV.key).unwrap().source, Source::File);
        assert_eq!(back.profile_get("Alex", SPEAKER.key), Some(Value::Bool(false)));
        assert_eq!(back.profile_text("Alex", "forge.monitor_model").unwrap().as_deref(), Some("spark"));
        assert_eq!(back.text().unwrap(), text);

        let (bad, problems) = Store::load_text(ALL, "[graphics]\nfov = 9999\n", &|_| None, &[]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].message.starts_with("the settings text:"), "{problems:?}");
        assert_eq!(bad.get(FOV.key), Some(Value::Int(70)));
        assert_eq!(bad.revision(), 0, "loading saves nothing");
        assert!(bad.text().unwrap().contains("fov = 9999"), "the text keeps it for a build that knows it");
        bad.set(FOV.key, Value::Int(70)).unwrap();
        assert_eq!(bad.revision(), 1, "the player's choice of the default replaces it");
        assert!(bad.text().unwrap().contains("fov = 70"));

        let (broken, problems) = Store::load_text(ALL, "not = [toml", &|_| None, &[]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(broken.get(FOV.key), Some(Value::Int(70)));
        broken.set(FOV.key, Value::Int(80)).unwrap();
        assert!(broken.text().unwrap().contains("fov = 80"));
    }

    #[test]
    fn a_file_store_or_a_default_one_holds_no_text() {
        assert_eq!(Store::defaults(ALL).text(), None);
        let path = tmp("no-text");
        let (store, _) = load(&path, &[], &[]);
        store.set(FOV.key, Value::Int(90)).unwrap();
        assert_eq!(store.text(), None);
        assert_eq!(store.revision(), 0);
    }

    fn fps_flag(v: &str) -> Flag {
        Flag {
            key: "graphics.fps".into(),
            value: v.into(),
            flag: "--fps",
        }
    }

    #[test]
    fn precedence_is_flag_env_file_default() {
        let path = tmp("precedence");
        std::fs::write(&path, "[graphics]\nfps = 120\nfov = 90\n").unwrap();
        let (s, p) = load(&path, &[("H2_FPS", "60")], &[fps_flag("uncapped")]);
        assert!(p.is_empty(), "{p:?}");
        let fps = s.state("graphics.fps").unwrap();
        assert_eq!(
            (fps.value, fps.source.clone(), fps.locked),
            (Value::Int(0), Source::Flag("--fps"), true)
        );
        assert_eq!(fps.saved, Value::Int(120));
        let (s, _) = load(&path, &[("H2_FPS", "60")], &[]);
        assert_eq!(
            s.state("graphics.fps").unwrap().source,
            Source::Env("H2_FPS")
        );
        assert_eq!(s.get("graphics.fps"), Some(Value::Int(60)));
        let (s, _) = load(&path, &[], &[]);
        let fov = s.state("graphics.fov").unwrap();
        assert_eq!(
            (fov.value, fov.source, fov.locked),
            (Value::Int(90), Source::File, false)
        );
        assert_eq!(
            s.state("pad_speaker.enabled").unwrap().source,
            Source::Default
        );
        assert!(s.handle::<bool>("pad_speaker.enabled").get());
        // An empty variable is unset.
        let (s, p) = load(&path, &[("H2_FOV", " ")], &[]);
        assert!(p.is_empty());
        assert_eq!(s.get("graphics.fov"), Some(Value::Int(90)));
    }

    #[test]
    fn a_borrowed_value_runs_and_the_viewers_comes_back_without_a_write() {
        let path = tmp("borrow");
        std::fs::write(&path, "[graphics]\nfov = 90\n").unwrap();
        let (s, _) = load(&path, &[("H2_FPS", "60")], &[]);
        let fov = s.handle::<i64>("graphics.fov");
        let file = std::fs::read_to_string(&path).unwrap();
        // A file value and an environment one (locked) are both borrowed.
        let was_fov = s.run_as("graphics.fov", Value::Int(100)).unwrap();
        let was_fps = s.run_as("graphics.fps", Value::Int(120)).unwrap();
        assert_eq!((was_fov, was_fps), (Value::Int(90), Value::Int(60)));
        assert_eq!(fov.get(), 100);
        assert_eq!(s.get("graphics.fps"), Some(Value::Int(120)));
        s.run_as("graphics.fov", was_fov).unwrap();
        s.run_as("graphics.fps", was_fps).unwrap();
        assert_eq!(fov.get(), 90);
        let fps = s.state("graphics.fps").unwrap();
        assert_eq!((fps.value, fps.source, fps.saved), (Value::Int(60), Source::Env("H2_FPS"), Value::Int(30)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), file, "nothing was written");
        assert!(matches!(s.run_as("no.such", Value::Int(1)), Err(SetError::Unknown(_))));
        assert!(matches!(s.run_as("graphics.fov", Value::Int(1)), Err(SetError::Invalid(_))));
    }

    #[test]
    fn an_unknown_file_value_runs_as_the_default_and_the_file_keeps_it() {
        let path = tmp("reset-file");
        let text = "[graphics]\nfps = 45\nfov = 95\n";
        std::fs::write(&path, text).unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert_eq!(s.get("graphics.fps"), Some(Value::Int(30)));
        assert_eq!(s.state("graphics.fps").unwrap().saved, Value::Int(30));
        assert_eq!(s.get("graphics.fov"), Some(Value::Int(95)), "a known value stays");
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].message.contains("runs as the default, 30; kept in the file"), "{}", p[0]);
        // Another build may know the value: loading never writes over it.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // A set of another value replaces it.
        s.set("graphics.fps", Value::Int(60)).unwrap();
        let table: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(table["graphics"]["fps"].as_integer(), Some(60));
        assert_eq!(table["graphics"]["fov"].as_integer(), Some(95));
        // So does a set of the default this build already runs: the
        // player chose it.
        std::fs::write(&path, text).unwrap();
        let (s, _) = load(&path, &[], &[]);
        let out = s.set("graphics.fps", Value::Int(30)).unwrap();
        assert!(out.changed && out.not_saved.is_none(), "{out:?}");
        let table: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(table["graphics"]["fps"].as_integer(), Some(30));
        let (_, p) = load(&path, &[], &[]);
        assert!(p.is_empty(), "the file the player wrote is clean: {p:?}");
        // Once written, a set of the same value writes nothing more.
        assert!(!s.set("graphics.fps", Value::Int(30)).unwrap().changed);
    }

    #[test]
    fn an_unknown_env_value_resets_to_the_default() {
        let path = tmp("reset-env");
        std::fs::write(&path, "[graphics]\nfov = 95\n").unwrap();
        let (s, p) = load(&path, &[("H2_FOV", "999")], &[]);
        let st = s.state("graphics.fov").unwrap();
        assert_eq!((st.value, st.source, st.locked), (Value::Int(70), Source::Default, false));
        assert_eq!(p.len(), 1);
        assert!(p[0].message.contains("H2_FOV") && p[0].message.contains("reset to the default"));
    }

    #[test]
    fn bad_values_are_problems_and_the_next_source_is_used() {
        let path = tmp("bad");
        std::fs::write(
            &path,
            "[graphics]\nfps = 45\nfov = 95\n\n[pad_speaker]\nenabled = \"yes\"\n",
        )
        .unwrap();
        let (s, p) = load(&path, &[("H2_FOV", "wide")], &[fps_flag("fast")]);
        let keys: Vec<_> = p.iter().map(|p| p.key).collect();
        assert_eq!(
            keys,
            [
                Some("graphics.fov"),
                Some("graphics.fps"),
                Some("graphics.fps"),
                Some("pad_speaker.enabled")
            ]
        );
        assert!(p[0].message.contains("H2_FOV=\"wide\""), "{}", p[0]);
        assert!(
            p[1].message.contains("fps must be 30, 60, 120 or uncapped"),
            "{}",
            p[1]
        );
        assert!(p[2].message.contains("--fps graphics.fps"), "{}", p[2]);
        // A value the game does not know resets the setting to its
        // default, from the environment or the file alike.
        assert_eq!(s.get("graphics.fov"), Some(Value::Int(70)));
        assert_eq!(s.get("graphics.fps"), Some(Value::Int(30)));
        assert_eq!(s.get("pad_speaker.enabled"), Some(Value::Bool(true)));
        // A file that is not TOML: one problem, every setting at its default.
        std::fs::write(&path, "not toml [").unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert_eq!(p.len(), 1);
        assert!(p[0].message.ends_with("settings file ignored"));
        assert_eq!(s.get("graphics.fov"), Some(Value::Int(70)));
        // ... and is never overwritten.
        let o = s.set("graphics.fov", Value::Int(90)).unwrap();
        assert!(o.not_saved.unwrap().contains("not overwritten"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not toml [");
        std::fs::write(&path, "graphics = 3").unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert!(
            p.iter()
                .any(|p| p.message.contains("graphics must be a table"))
        );
        assert!(
            s.set("graphics.fov", Value::Int(90))
                .unwrap()
                .not_saved
                .is_some()
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "graphics = 3");
        // Unknown flag keys and set values out of range.
        let flag = Flag::parse_set("graphics.nope=1").unwrap();
        let (_, p) = load(&tmp("unknown"), &[], &[flag]);
        assert!(p[0].message.contains("no such setting"));
        assert!(Flag::parse_set("graphics.fov").is_err());
        let s = Store::defaults(ALL);
        let out = s.set("graphics.fov", Value::Int(200)).unwrap();
        assert_eq!(s.get("graphics.fov"), Some(Value::Int(70)));
        assert!(out.reset.is_some_and(|m| m.contains("graphics.fov") && m.contains("reset to the default")));
        assert!(matches!(
            s.set("graphics.nope", Value::Int(1)),
            Err(SetError::Unknown(_))
        ));
    }

    #[test]
    fn changes_persist_across_runs_and_keep_other_keys() {
        let path = tmp("persist");
        std::fs::write(
            &path,
            "[display]\nvsync = false\n\n[pad_speaker]\nenabled = true\nnote = \"x\"\n",
        )
        .unwrap();
        let (s, _) = load(&path, &[], &[]);
        s.set("graphics.fov", Value::Int(95)).unwrap();
        s.set("pad_speaker.enabled", Value::Bool(false)).unwrap();
        s.step("graphics.fps").unwrap();
        s.step("graphics.fps").unwrap();
        s.step("graphics.fps").unwrap();
        let t: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(t["display"]["vsync"].as_bool(), Some(false));
        assert_eq!(t["pad_speaker"]["note"].as_str(), Some("x"));
        assert_eq!(t["pad_speaker"]["enabled"].as_bool(), Some(false));
        assert_eq!(t["graphics"]["fov"].as_integer(), Some(95));
        assert_eq!(t["graphics"]["fps"].as_str(), Some("uncapped"));
        assert!(!path.with_extension("toml.tmp").exists());
        let (next, p) = load(&path, &[], &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(next.get("graphics.fov"), Some(Value::Int(95)));
        assert_eq!(next.get("graphics.fps"), Some(Value::Int(0)));
        assert_eq!(next.get("pad_speaker.enabled"), Some(Value::Bool(false)));
    }

    #[test]
    fn todays_settings_file_loads() {
        // As the three writers before this crate left it.
        let path = tmp("today");
        std::fs::write(
            &path,
            "[pad_speaker]\nenabled = false\n\n[graphics]\nfov = 0\nfps = \"uncapped\"\nrender_scale = 2\n",
        )
        .unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.get("graphics.fov"), Some(Value::Int(70)), "0 is retail");
        assert_eq!(s.get("graphics.fps"), Some(Value::Int(0)));
        assert_eq!(s.get("pad_speaker.enabled"), Some(Value::Bool(false)));
    }

    #[test]
    fn live_settings_apply_at_once_and_call_back_without_the_lock() {
        let s = Arc::new(Store::defaults(ALL));
        let fov = s.handle::<u32>("graphics.fov");
        let calls = Arc::new(AtomicUsize::new(0));
        let (c, inner) = (Arc::clone(&calls), Arc::clone(&s));
        s.on_change("graphics.fov", move |v| {
            // The store's lock is free here.
            assert_eq!(inner.get("graphics.fov"), Some(*v));
            c.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(fov.get(), 70);
        let o = s.step("graphics.fov").unwrap();
        assert_eq!(
            (o.state.value, o.state.pending, o.changed),
            (Value::Int(75), false, true)
        );
        assert_eq!(fov.get(), 75);
        assert_eq!(o.describe(&FOV), "graphics.fov: 75");
        s.set("graphics.fov", Value::Int(75)).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1, "no change, no call");
    }

    #[test]
    fn restart_settings_keep_running_and_saved_apart() {
        let path = tmp("restart");
        let (s, _) = load(&path, &[], &[]);
        let fps = s.handle::<u32>("graphics.fps");
        let o = s.step("graphics.fps").unwrap();
        assert_eq!(fps.get(), 30, "this run keeps its rate");
        assert_eq!(
            (o.state.value, o.state.saved, o.state.shown),
            (Value::Int(30), Value::Int(60), Value::Int(60))
        );
        assert!(o.state.pending);
        assert_eq!(o.describe(&FPS), "graphics.fps: 60 from the next launch");
        // Stepping back round to the running value clears the pending mark.
        for _ in 0..3 {
            s.step("graphics.fps").unwrap();
        }
        let st = s.state("graphics.fps").unwrap();
        assert_eq!((st.shown, st.pending), (Value::Int(30), false));
        // The next launch runs with what was saved.
        s.step("graphics.fps").unwrap();
        let (next, _) = load(&path, &[], &[]);
        assert_eq!(next.handle::<u32>("graphics.fps").get(), 60);
    }

    #[test]
    fn locked_settings_do_not_move_or_write() {
        let path = tmp("locked");
        std::fs::write(&path, "[graphics]\nfov = 100\n").unwrap();
        let (s, _) = load(&path, &[("H2_FOV", "0")], &[]);
        let st = s.state("graphics.fov").unwrap();
        assert_eq!(
            (st.value, st.shown, st.locked),
            (Value::Int(70), Value::Int(70), true)
        );
        let o = s.step("graphics.fov").unwrap();
        assert!(!o.changed);
        assert_eq!(o.state.shown, Value::Int(70));
        assert_eq!(o.describe(&FOV), "graphics.fov: set by H2_FOV; row locked");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[graphics]\nfov = 100\n"
        );
        // The run can force a value too.
        s.force("pad_speaker.enabled", Value::Bool(false), "audio is off")
            .unwrap();
        assert!(!s.handle::<bool>("pad_speaker.enabled").get());
        let o = s.step("pad_speaker.enabled").unwrap();
        assert!(!o.changed && o.state.locked);
        assert_eq!(o.state.source.to_string(), "audio is off");
    }

    #[test]
    fn parse_env_reads_a_richer_variable() {
        static RICH: Def = Def {
            parse_env: Some(|t| Ok(Value::Bool(t != "0" && !t.ends_with("off.toml")))),
            ..SPEAKER_CLONE
        };
        const SPEAKER_CLONE: Def = Def {
            key: "pad_speaker.enabled",
            label: "",
            help: "",
            kind: crate::Kind::Bool,
            default: Value::Bool(true),
            env: Some("H2_PAD_SPEAKER"),
            flag: None,
            aliases: &[],
            parse_env: None,
            apply: Apply::Live,
            scope: crate::Scope::Host,
            tier: crate::Tier::User,
            menu: None,
        };
        let (s, p) = Store::load(
            &[&RICH],
            None,
            &env(&[("H2_PAD_SPEAKER", "/x/off.toml")]),
            &[],
        );
        assert!(p.is_empty());
        assert_eq!(s.get("pad_speaker.enabled"), Some(Value::Bool(false)));
        assert!(s.state("pad_speaker.enabled").unwrap().locked);
    }

    #[test]
    fn profile_values_round_trip_and_keep_other_keys() {
        let path = tmp("profiles");
        std::fs::write(&path, "[graphics]\nfov = 90\n").unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(
            s.profile_set("Chief", "pad_speaker.enabled", Value::Bool(false)),
            Ok(None)
        );
        assert_eq!(
            s.profile_set("Arbiter \"2\"", "graphics.fov", Value::Int(100)),
            Ok(None)
        );
        assert_eq!(
            s.profile_get("Chief", "pad_speaker.enabled"),
            Some(Value::Bool(false))
        );
        // The run's own value is not the profile's.
        assert_eq!(s.get("pad_speaker.enabled"), Some(Value::Bool(true)));
        let (again, p) = load(&path, &[], &[]);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(
            again.profile_get("Chief", "pad_speaker.enabled"),
            Some(Value::Bool(false))
        );
        assert_eq!(
            again.profile_get("Arbiter \"2\"", "graphics.fov"),
            Some(Value::Int(100))
        );
        assert_eq!(
            again.get("graphics.fov"),
            Some(Value::Int(90)),
            "other keys kept"
        );
        assert_eq!(again.profiles(), ["Arbiter \"2\"", "Chief"]);
        assert_eq!(
            again.profile_values("Chief"),
            [("pad_speaker.enabled", Value::Bool(false))]
        );
    }

    #[test]
    fn an_unknown_profile_has_nothing() {
        let path = tmp("unknown-profile");
        let (s, _) = load(&path, &[], &[]);
        assert_eq!(s.profile_get("Nobody", "graphics.fov"), None);
        assert!(s.profile_values("Nobody").is_empty());
        assert!(matches!(
            s.profile_set("", "graphics.fov", Value::Int(90)),
            Err(SetError::Invalid(_))
        ));
        assert!(matches!(
            s.profile_set("Chief", "no.such", Value::Int(1)),
            Err(SetError::Unknown(_))
        ));
        assert!(matches!(
            s.profile_set("Chief", "graphics.fov", Value::Int(9999)),
            Err(SetError::Invalid(_))
        ));
        assert!(!path.exists(), "nothing valid was set, nothing written");
    }

    #[test]
    fn a_corrupt_file_is_reported_and_never_overwritten() {
        let path = tmp("corrupt-profiles");
        std::fs::write(&path, "this is [not toml").unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert!(
            p.iter()
                .any(|p| p.message.contains("settings file ignored")),
            "{p:?}"
        );
        let not_saved = s
            .profile_set("Chief", "pad_speaker.enabled", Value::Bool(true))
            .unwrap();
        assert!(not_saved.unwrap().contains("not overwritten"));
        assert_eq!(
            s.profile_get("Chief", "pad_speaker.enabled"),
            Some(Value::Bool(true)),
            "kept for the run"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "this is [not toml");

        // A bad value inside one profile is reported and the rest is read.
        std::fs::write(
            &path,
            "[profiles.Chief.graphics]\nfov = \"wide\"\n[profiles.Chief.pad_speaker]\nenabled = true\n[profiles]\nOdd = 3\n",
        )
        .unwrap();
        let (s, p) = load(&path, &[], &[]);
        assert_eq!(p.len(), 2, "{p:?}");
        assert_eq!(s.profile_get("Chief", "graphics.fov"), None);
        assert_eq!(
            s.profile_get("Chief", "pad_speaker.enabled"),
            Some(Value::Bool(true))
        );
        assert_eq!(s.profiles(), ["Chief"]);
    }

    #[test]
    fn profile_text_is_kept_beside_the_numbers_and_never_clobbers_the_file() {
        let path = tmp("profile-text");
        std::fs::write(
            &path,
            "[profiles.Chief.forge]\nmonitor_model = \"invented\"\nother = 3\n",
        )
        .unwrap();
        let (s, _) = load(&path, &[], &[]);
        assert_eq!(
            s.profile_text("Chief", "forge.monitor_model"),
            Ok(Some("invented".into()))
        );
        assert_eq!(s.profile_text("Chief", "forge.monitor_variant"), Ok(None));
        assert_eq!(s.profile_text("Nobody", "forge.monitor_model"), Ok(None));
        assert!(s.profile_text("Chief", "forge.other").is_err());
        assert!(s.profile_text("Chief", "nodot").is_err());
        assert_eq!(
            s.profile_text_set("Chief", "forge.monitor_variant", "red"),
            Ok(None)
        );
        assert_eq!(
            s.profile_text("Chief", "forge.monitor_variant"),
            Ok(Some("red".into()))
        );
        let again = std::fs::read_to_string(&path).unwrap();
        assert!(again.contains("monitor_model = \"invented\""), "{again}");
        assert!(again.contains("other = 3"), "{again}");
        assert!(again.contains("monitor_variant = \"red\""), "{again}");
        assert!(matches!(
            s.profile_text_set("", "forge.monitor_model", "x"),
            Err(SetError::Invalid(_))
        ));
        // With no file the value still holds for the run.
        let none = Store::defaults(&[]);
        none.profile_text_set("Chief", "forge.monitor_model", "x")
            .unwrap();
        assert_eq!(
            none.profile_text("Chief", "forge.monitor_model"),
            Ok(Some("x".into()))
        );
    }
}
