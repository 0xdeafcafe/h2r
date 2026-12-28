//! Developer-only overrides for the kit. The worker owns the file; the
//! window and agent API only exchange commands and snapshots with it.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};

use super::tokens::{self as kit, size, space};
use crate::theme;

const FILE: &str = "look-values.txt";
const POLL: Duration = Duration::from_millis(200);
const MAX_BYTES: u64 = 64 * 1024;
const EDIT_QUEUE: usize = 64;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Value {
    Colour([f32; 4]),
    Number(f32),
}

pub(crate) struct Token {
    pub name: &'static str,
    pub built: Value,
    pub ends: Option<[f32; 2]>,
}

impl Token {
    pub fn check(&self, value: Value) -> Result<Value, String> {
        match (value, self.ends) {
            (Value::Colour(c), None) if c.iter().all(|n| (0.0..=1.0).contains(n)) => Ok(value),
            (Value::Number(n), Some([min, max])) if (min..=max).contains(&n) => Ok(value),
            (_, Some([min, max])) => Err(format!("{} needs a number from {min} to {max}", self.name)),
            _ => Err(format!("{} needs four RGBA numbers from 0 to 1", self.name)),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self.built {
            Value::Colour(_) => "colour",
            Value::Number(_) if self.name.starts_with("space.") => "space",
            Value::Number(_) => "size",
        }
    }
}

macro_rules! colour {
    ($module:ident.$name:ident) => {
        Token {
            name: concat!(stringify!($module), ".", stringify!($name)),
            built: Value::Colour($module::$name),
            ends: None,
        }
    };
}

macro_rules! number {
    ($module:ident.$name:ident, $min:literal, $max:literal) => {
        Token {
            name: concat!(stringify!($module), ".", stringify!($name)),
            built: Value::Number($module::$name),
            ends: Some([$min, $max]),
        }
    };
}

// One name per built swatch at the shared paint boundary. For example
// WELL_HOVER and RULE are the same swatch, and both follow theme.RULE.
pub(crate) const TOKENS: &[Token] = &[
    colour!(theme.CHROME),
    colour!(theme.PANE),
    colour!(theme.CANVAS),
    colour!(theme.INPUT),
    colour!(theme.WELL),
    colour!(theme.RULE),
    colour!(theme.RAISED),
    colour!(theme.RULE_STRONG),
    colour!(theme.CONTROL_BORDER),
    colour!(theme.CONTROL_BORDER_HOVER),
    colour!(theme.RAISED_HOVER),
    colour!(theme.POPUP_HOVER),
    colour!(theme.MENU_HOVER),
    colour!(theme.ACCENT),
    colour!(theme.ACCENT_BRIGHT),
    colour!(theme.PRIMARY_HOVER),
    colour!(theme.PRIMARY_PRESS),
    colour!(theme.SELECT),
    colour!(theme.SELECT_NOTE),
    colour!(theme.TEXT),
    colour!(theme.DIM),
    colour!(theme.DISABLED),
    colour!(theme.ERROR),
    colour!(theme.OK),
    colour!(theme.WARN),
    colour!(theme.INFO),
    colour!(kit.POSE_BG),
    colour!(kit.POSE_BONE),
    colour!(kit.POSE_JOINT),
    colour!(kit.STAGE_GOLD),
    colour!(kit.STAGE_LINK),
    colour!(kit.DIALOG_LINE),
    colour!(kit.DIALOG_FOOT),
    colour!(kit.DIALOG_RULE),
    colour!(kit.DIALOG_WELL),
    colour!(kit.DIALOG_PICK),
    colour!(kit.DIALOG_LABEL),
    colour!(kit.DIALOG_DANGER),
    colour!(kit.DIALOG_LOSS),
    colour!(kit.DIALOG_ERROR),
    number!(size.DIALOG_TITLE, 28.0, 56.0),
    number!(size.DIALOG_FOOT, 40.0, 68.0),
    number!(size.DIALOG_WIDTH, 360.0, 660.0),
    number!(size.DIALOG_REPORT, 480.0, 760.0),
    number!(size.DIALOG_CREATION, 560.0, 900.0),
    number!(size.DIALOG_WIDE, 600.0, 1080.0),
    number!(size.DIALOG_PREVIEW, 180.0, 360.0),
    number!(size.DIALOG_ROW, 22.0, 44.0),
    number!(size.DIALOG_CONTROL, 20.0, 36.0),
    number!(size.DIALOG_MIN_BUTTON, 72.0, 120.0),
    number!(size.DIALOG_LABEL, 80.0, 168.0),
    number!(size.DIALOG_INSET, 8.0, 24.0),
    number!(size.DIALOG_LINE_H, 16.0, 30.0),
    number!(size.DIALOG_CAP, 140.0, 504.0),
    number!(size.DIALOG_CLOSE, 18.0, 28.0),
    number!(size.DIALOG_COLUMN, 4.0, 24.0),
    number!(size.DIALOG_PAD, 6.0, 20.0),
    number!(size.DIALOG_BORDER, 1.0, 2.0),
    colour!(kit.LABEL),
    colour!(kit.ROW_LIT),
    colour!(kit.LIST),
    colour!(kit.VALUE),
    colour!(kit.PICKED),
    colour!(kit.TAB_INK),
    colour!(kit.TIP),
    colour!(kit.TIP_EDGE),
    colour!(kit.PLAYING),
    colour!(kit.NOTHING_OPEN),
    number!(size.BUTTON, 16.0, 40.0),
    number!(size.FORM_ROW, 16.0, 56.0),
    number!(size.FIELD, 16.0, 24.0),
    number!(size.TOOLBAR, 24.0, 56.0),
    number!(size.ROW, 16.0, 40.0),
    number!(size.FORM_LABEL_W, 96.0, 360.0),
    number!(space.WORD, 0.0, 24.0),
    number!(space.EDGE, 0.0, 24.0),
    number!(space.ICON, 0.0, 10.0),
    number!(space.TAB, 0.0, 24.0),
    number!(theme.TIGHT, 0.0, 24.0),
    number!(theme.GAP, 0.0, 32.0),
    number!(theme.EDGE, 0.0, 32.0),
    number!(theme.GROUP_GAP, 0.0, 40.0),
    number!(theme.SCROLLBAR_W, 8.0, 32.0),
];

pub(crate) fn token(name: &str) -> Result<&'static Token, String> {
    TOKENS.iter().find(|t| t.name == name).ok_or_else(|| format!("unknown live value {name:?}"))
}

type Values = BTreeMap<&'static str, Value>;

fn parse(text: &str) -> (Values, Vec<String>) {
    let mut values = Values::new();
    let mut problems = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let read = || {
            let (name, value) = line.split_once('=').ok_or_else(|| "expected name = value".to_owned())?;
            let token = token(name.trim())?;
            let value = serde_json::from_str(value.trim()).map_err(|why| format!("{}: {why}", token.name))?;
            Ok::<_, String>((token.name, token.check(value)?))
        };
        match read() {
            Ok((name, value)) => { values.insert(name, value); }
            Err(why) => problems.push(format!("line {}: {why}", i + 1)),
        }
    }
    (values, problems)
}

#[derive(Clone, Copy)]
pub(crate) enum Edit {
    Set(&'static str, Value),
    Reset(Option<&'static str>),
}

fn edit(file: &Path, change: Edit) -> io::Result<()> {
    let (name, value) = match change {
        Edit::Set(name, value) => (name, Some(value)),
        Edit::Reset(Some(name)) => (name, None),
        Edit::Reset(None) => return match fs::remove_file(file) {
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        },
    };
    let before = read(file)?;
    let mut after = String::new();
    for line in before.lines() {
        if line.split_once('=').is_some_and(|(key, _)| key.trim() == name) {
            continue;
        }
        after.push_str(line);
        after.push('\n');
    }
    if let Some(value) = value {
        let value = serde_json::to_string(&value).map_err(io::Error::other)?;
        after.push_str(&format!("{name} = {value}\n"));
    }
    if after == before {
        return Ok(());
    }
    if after.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("live values file is larger than 64 KiB"));
    }
    let dir = file.parent().expect("live values file has a parent");
    fs::create_dir_all(dir)?;
    let mut next = tempfile::NamedTempFile::new_in(dir)?;
    next.write_all(after.as_bytes())?;
    next.persist(file).map_err(|e| e.error)?;
    Ok(())
}

fn read(file: &Path) -> io::Result<String> {
    let file = match File::open(file) {
        Ok(file) => file,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(why) => return Err(why),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("live values file is larger than 64 KiB"));
    }
    String::from_utf8(bytes).map_err(io::Error::other)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Snapshot {
    pub values: Values,
    pub problems: Vec<String>,
    pub ready: bool,
    pub last_write: Option<(u64, Result<(), String>)>,
}

impl Snapshot {
    pub fn value(&self, t: &Token) -> Value {
        self.values.get(t.name).copied().unwrap_or(t.built)
    }

    fn load(&mut self, file: &Path) {
        let old_problems = std::mem::take(&mut self.problems);
        match read(file) {
            Ok(text) => (self.values, self.problems) = parse(&text),
            Err(why) => self.problems.push(why.to_string()),
        }
        self.ready = true;
        if self.problems != old_problems {
            for why in &self.problems {
                eprintln!("{}: {why}", file.display());
            }
        }
    }
}

fn stamp(file: &Path) -> io::Result<Option<(SystemTime, u64)>> {
    match fs::metadata(file) {
        Ok(m) => Ok(Some((m.modified()?, m.len()))),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}

fn worker(file: PathBuf, edits: Receiver<(u64, Edit)>, snapshots: Sender<Snapshot>, wake: impl Fn()) {
    let mut seen = None;
    let mut state = Snapshot::default();
    let mut next_poll = Instant::now();
    loop {
        if Instant::now() >= next_poll {
            next_poll = Instant::now() + POLL;
            let found = stamp(&file).ok();
            if !state.ready || found.is_none() || seen != found {
                seen = found;
                let before = state.clone();
                state.load(&file);
                if before != state {
                    if snapshots.send(state.clone()).is_err() {
                        return;
                    }
                    wake();
                }
            }
        }
        match edits.recv_timeout(next_poll.saturating_duration_since(Instant::now())) {
            Ok((id, change)) => {
                let result = edit(&file, change).map_err(|why| format!("{}: {why}", file.display()));
                if let Err(why) = &result {
                    eprintln!("{why}");
                } else {
                    state.load(&file);
                }
                state.last_write = Some((id, result));
                if snapshots.send(state.clone()).is_err() {
                    return;
                }
                wake();
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

struct Service {
    file: PathBuf,
    edits: SyncSender<(u64, Edit)>,
    incoming: Receiver<Snapshot>,
    shown: Snapshot,
    colours: HashMap<[u32; 4], [f32; 4]>,
    next_id: u64,
    style_dirty: bool,
}

impl Service {
    fn start(file: PathBuf, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (edits, requests) = mpsc::sync_channel(EDIT_QUEUE);
        let (snapshots, incoming) = mpsc::channel();
        let path = file.clone();
        std::thread::Builder::new().name("studio-look".into()).spawn(move || worker(path, requests, snapshots, wake))?;
        Ok(Self {
            file,
            edits,
            incoming,
            shown: Snapshot::default(),
            colours: HashMap::new(),
            next_id: 0,
            style_dirty: true,
        })
    }

    fn poll(&mut self) -> bool {
        let Some(new) = self.incoming.try_iter().take(EDIT_QUEUE).last() else { return false };
        if new.values != self.shown.values {
            self.colours.clear();
            for token in TOKENS {
                if let (Value::Colour(built), Some(Value::Colour(value))) = (token.built, new.values.get(token.name)) {
                    self.colours.insert(built.map(f32::to_bits), *value);
                }
            }
            self.style_dirty = true;
        }
        self.shown = new;
        true
    }
}

thread_local! {
    static SERVICE: RefCell<Option<Service>> = const { RefCell::new(None) };
}

pub(crate) fn start(root: &Path, wake: impl Fn() + Send + 'static) -> io::Result<()> {
    let file = root.join("studio").join(FILE);
    SERVICE.with_borrow_mut(|service| {
        if service.as_ref().is_none_or(|s| s.file != file) {
            *service = Some(Service::start(file, wake)?);
        }
        Ok(())
    })
}

pub(crate) fn poll() -> bool {
    SERVICE.with_borrow_mut(|service| service.as_mut().is_some_and(Service::poll))
}

pub(crate) fn take_style_change() -> bool {
    SERVICE.with_borrow_mut(|service| service.as_mut().is_some_and(|s| std::mem::take(&mut s.style_dirty)))
}

pub(crate) fn snapshot() -> Option<(PathBuf, Snapshot)> {
    SERVICE.with_borrow(|service| service.as_ref().map(|s| (s.file.clone(), s.shown.clone())))
}

pub(crate) fn send(change: Edit) -> Result<u64, String> {
    SERVICE.with_borrow_mut(|service| {
        let s = service.as_mut().ok_or("Live values worker is unavailable")?;
        let id = s.next_id + 1;
        s.edits.try_send((id, change)).map_err(|why| format!("Live values: {why}"))?;
        s.next_id = id;
        Ok(id)
    })
}

pub(crate) fn override_colour(built: [f32; 4]) -> Option<[f32; 4]> {
    SERVICE.with_borrow(|service| {
        service.as_ref().and_then(|s| s.colours.get(&built.map(f32::to_bits))).copied()
    })
}

pub(crate) fn number(name: &str, built: f32) -> f32 {
    SERVICE.with_borrow(|service| match service.as_ref().and_then(|s| s.shown.values.get(name)) {
        Some(Value::Number(value)) => *value,
        _ => built,
    })
}

pub(crate) fn as_code(snapshot: &Snapshot) -> String {
    use std::fmt::Write as _;
    let mut code = String::new();
    for t in TOKENS {
        let Some(value) = snapshot.values.get(t.name).filter(|value| **value != t.built) else { continue };
        let (module, name) = t.name.split_once('.').expect("qualified token name");
        let (file, scope) = match module {
            "theme" => ("theme.rs", ""),
            "kit" => ("ui/kit/tokens.rs", ""),
            _ => ("ui/kit/tokens.rs", module),
        };
        let _ = if scope.is_empty() { writeln!(code, "// {file}") } else { writeln!(code, "// {file}, mod {scope}") };
        let vis = if module == "theme" && name != "SCROLLBAR_W" { "pub" } else { "pub(crate)" };
        let _ = match value {
            Value::Colour(c) => writeln!(code, "{vis} const {name}: [f32; 4] = {c:?};"),
            Value::Number(n) => writeln!(code, "{vis} const {name}: f32 = {n:?};"),
        };
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_named_colours_sizes_and_spaces() {
        let (values, problems) = parse(
            "# trial\n\ntheme.ACCENT = [1, 0.5, 0, 0.75]\nsize.BUTTON = 24\nspace.WORD = 6 # points\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(values["theme.ACCENT"], Value::Colour([1.0, 0.5, 0.0, 0.75]));
        assert_eq!(values["size.BUTTON"], Value::Number(24.0));
        assert_eq!(values["space.WORD"], Value::Number(6.0));
    }

    #[test]
    fn names_bad_lines_and_keeps_good_values() {
        let (values, problems) = parse(
            "size.BUTTON = 24\ntheme.ACCENT = [1, 0, 0]\nwrong line\nname.UNKNOWN = 5\nsize.BUTTON = -1\nspace.WORD = 6\n",
        );
        assert_eq!(values.len(), 2);
        assert_eq!(values["size.BUTTON"], Value::Number(24.0));
        assert_eq!(values["space.WORD"], Value::Number(6.0));
        assert_eq!(problems.len(), 4);
        for (i, problem) in problems.iter().enumerate() {
            assert!(problem.starts_with(&format!("line {}: ", i + 2)));
        }
        assert!(problems[0].contains("theme.ACCENT"));
        assert!(problems[2].contains("name.UNKNOWN"));
    }

    #[test]
    fn edits_keep_other_lines_and_removing_the_file_restores_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, "# keep this\nbad line\nsize.BUTTON = 25\nspace.WORD = 10\n").unwrap();
        let mut state = Snapshot::default();
        state.load(&file);
        let button = token("size.BUTTON").unwrap();
        assert_eq!(state.value(button), Value::Number(25.0));
        assert_eq!(state.problems.len(), 1);
        edit(&file, Edit::Set(button.name, Value::Number(28.0))).unwrap();
        assert_eq!(read(&file).unwrap(), "# keep this\nbad line\nspace.WORD = 10\nsize.BUTTON = 28.0\n");
        state.load(&file);
        assert!(as_code(&state).contains("pub(crate) const BUTTON: f32 = 28.0;"));

        edit(&file, Edit::Reset(Some(button.name))).unwrap();
        state.load(&file);
        assert_eq!(state.value(button), button.built);
        assert_eq!(state.values["space.WORD"], Value::Number(10.0));

        fs::remove_file(&file).unwrap();
        state.load(&file);
        assert_eq!(state.value(button), button.built);
        assert!(state.values.is_empty());
        assert!(state.problems.is_empty());
        assert!(as_code(&state).is_empty());
    }

    #[test]
    fn worker_observes_an_external_save_and_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let service = Service::start(file.clone(), || {}).unwrap();
        let receive = || service.incoming.recv_timeout(Duration::from_secs(2)).unwrap();

        let initial = receive();
        assert!(initial.ready);
        assert!(initial.values.is_empty());

        fs::write(&file, "size.BUTTON = 26\n").unwrap();
        assert_eq!(receive().values["size.BUTTON"], Value::Number(26.0));

        fs::remove_file(&file).unwrap();
        assert!(receive().values.is_empty());
    }

    #[test]
    fn loaded_values_reach_form_geometry_density_and_spacing() {
        let dir = tempfile::tempdir().unwrap();
        let studio = dir.path().join("studio");
        fs::create_dir(&studio).unwrap();
        fs::write(studio.join(FILE), concat!(
            "size.FORM_ROW = 30\n",
            "size.FIELD = 22\n",
            "size.ROW = 24\n",
            "size.TOOLBAR = 36\n",
            "size.FORM_LABEL_W = 240\n",
            "space.EDGE = 10\n",
            "space.ICON = 6\n",
            "space.TAB = 12\n",
        )).unwrap();
        let (wake, ready) = mpsc::channel();
        start(dir.path(), move || { let _ = wake.send(()); }).unwrap();
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(poll());

        assert_eq!(size::form_row(), 30.0);
        assert_eq!(size::form_field(), 4.0);
        assert_eq!(crate::ui::kit::tokens::density::control_h(), 22.0);
        assert_eq!(crate::ui::kit::tokens::density::row_h(), 24.0);
        assert_eq!(size::toolbar(), 36.0);
        assert_eq!(theme::strip_inset_y(), 7.0);
        assert_eq!([space::edge(), space::icon(), space::tab()], [10.0, 6.0, 12.0]);
        let grid = crate::ui::kit::form::sheet::Grid::inset(700.0, 20.0);
        assert_eq!((grid.label_w, grid.control_x), (210.0, 220.0));

        send(Edit::Set("size.FORM_ROW", Value::Number(18.0))).unwrap();
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(poll());
        assert_eq!(size::form_row(), 22.0);
        assert_eq!(size::form_field(), 0.0);

        SERVICE.with_borrow_mut(|service| { *service = None; });
    }

    #[test]
    fn registry_names_and_painted_swatches_are_unique() {
        let mut names = std::collections::BTreeSet::new();
        let mut swatches = std::collections::BTreeSet::new();
        for t in TOKENS {
            assert!(names.insert(t.name), "{}", t.name);
            if let Value::Colour(c) = t.built {
                assert!(swatches.insert(c.map(f32::to_bits)), "{}", t.name);
            }
            assert!(t.check(t.built).is_ok(), "{}", t.name);
        }
    }
}
