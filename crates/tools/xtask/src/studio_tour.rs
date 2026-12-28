//! Photograph the built Studio through its agent API. See
//! docs/apps/studio/editor/headless-screenshots.md, "Studio tour".

mod matching;
mod sheets;
mod studio;

pub use matching::run as run_match;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const USAGE: &str = "\
cargo xtask studio-tour --studio PATH [--disc PATH] [--jobs N]
                       [--only PATTERN] [--theme dark|light|both]
                       [--level LEVEL] [--out DIR] [--drawings DIR]

  --studio PATH   built h2studio (with level-view beside it for World)
  --disc PATH     the local Halo 2 disc, else H2_DISC or disc/halo2.iso
  --jobs N        concurrent headless Studios (default 3)
  --only PATTERN  step ID or shell glob with * and ?; bare text matches substrings
  --theme THEME   dark, light or both (default both)
  --level LEVEL   default level for the steps that use it (default coagulation)
  --out DIR       parent for a new run directory, outside Git checkouts
  --drawings DIR  optional PNG/JPEG reference drawings, named after steps or pages
";

const SETTLE_TIMEOUT_MS: u64 = 45_000;

struct Options {
    studio: PathBuf,
    disc: PathBuf,
    jobs: usize,
    only: Regex,
    themes: &'static [&'static str],
    level: String,
    out: PathBuf,
    drawings: Option<PathBuf>,
    measure: bool,
}

impl Options {
    fn parse(root: &Path, args: &[String], measure: bool) -> Result<Self> {
        let mut studio = None;
        let mut disc = None;
        let mut jobs = if measure { 4 } else { 3 };
        let mut only = pattern("*")?;
        let mut themes: &[_] = &["dark", "light"];
        let mut level = "coagulation".to_owned();
        let mut out = None;
        let mut drawings = None;

        let mut args = args.iter();
        while let Some(flag) = args.next() {
            ensure!(
                matches!(flag.as_str(), "--studio" | "--disc" | "--only" | "--theme" | "--out" | "--drawings")
                    || flag == "--jobs" || (!measure && flag == "--level"),
                "unknown option {flag} (see --help)"
            );
            let value = args
                .next()
                .filter(|v| !v.starts_with("--") && !v.is_empty())
                .with_context(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--studio" => studio = Some(PathBuf::from(value)),
                "--disc" => disc = Some(PathBuf::from(value)),
                "--jobs" => {
                    jobs = value.parse().context("--jobs needs a positive integer")?;
                    ensure!(jobs > 0, "--jobs needs a positive integer");
                }
                "--only" => only = pattern(value)?,
                "--theme" => {
                    themes = match value.as_str() {
                        "dark" => &["dark"],
                        "light" => &["light"],
                        "both" => &["dark", "light"],
                        _ => bail!("--theme needs dark, light or both"),
                    }
                }
                "--level" => level.clone_from(value),
                "--out" => out = Some(PathBuf::from(value)),
                "--drawings" => drawings = Some(PathBuf::from(value)),
                _ => unreachable!(),
            }
        }

        // Preserve the supplied executable name after making it absolute.
        // Studio searches beside its executable for the level-view binary.
        let studio = env::current_dir()?.join(studio.context("--studio needs a built h2studio")?);
        ensure!(studio.is_file(), "no Studio binary at {}", studio.display());
        let disc = if measure {
            disc.context("--disc needs a Halo 2 disc image")?
        } else {
            disc.or_else(|| env::var_os("H2_DISC").filter(|p| !p.is_empty()).map(PathBuf::from))
                .unwrap_or_else(|| root.join("disc/halo2.iso"))
        };
        let disc = disc
            .canonicalize()
            .with_context(|| format!("opening disc {}", disc.display()))?;
        ensure!(disc.is_file(), "--disc needs a Halo 2 disc image");
        if measure {
            ensure!(drawings.is_some(), "--drawings needs a directory of HTML drawings");
        }
        if let Some(dir) = &drawings {
            ensure!(dir.is_dir(), "no drawings directory at {}", dir.display());
        }
        let out = out.unwrap_or_else(|| {
            env::var_os("RUSH_KEEP")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(host_dirs::cache)
                .unwrap_or_else(env::temp_dir)
                .join(if measure { "studio-match" } else { "studio-tour" })
        });
        let out = outside_git(&out)?;
        Ok(Self {
            studio,
            disc,
            jobs,
            only,
            themes,
            level,
            out,
            drawings,
            measure,
        })
    }
}

/// Expand the two shell wildcards, escaping everything else.
fn pattern(filter: &str) -> Result<Regex> {
    if !filter.contains(['*', '?']) {
        return Ok(Regex::new(&regex::escape(filter))?);
    }
    let mut glob = String::from("^");
    for ch in filter.chars() {
        match ch {
            '*' => glob.push_str(".*"),
            '?' => glob.push('.'),
            literal => glob.push_str(&regex::escape(&literal.to_string())),
        }
    }
    glob.push('$');
    Ok(Regex::new(&glob)?)
}

/// Resolve existing symlinks before evaluating the rest of the path, even
/// when the last components have yet to be made.
fn outside_git(path: &Path) -> Result<PathBuf> {
    let path = env::current_dir()?.join(path);
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                resolved.push(name);
                match fs::symlink_metadata(&resolved) {
                    Ok(meta) if meta.is_symlink() => resolved = resolved.canonicalize()?,
                    Ok(_) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        return Err(err)
                            .with_context(|| format!("checking {}", resolved.display()));
                    }
                }
            }
            part => resolved.push(part),
        }
    }
    ensure!(
        !resolved.ancestors().any(|dir| dir.join(".git").exists()),
        "tour output must be outside Git checkouts ({})",
        resolved.display()
    );
    Ok(resolved)
}

type Action = (String, Value);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    id: String,
    area: String,
    page: Option<String>,
    dialog: Option<String>,
    drawing: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    level: Option<String>,
    reference: Option<DrawingState>,
    #[serde(default)]
    capture: Map<String, Value>,
    #[serde(default)]
    calls: Vec<Action>,
    #[serde(default)]
    after: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawingState {
    theme: String,
    #[serde(default)]
    gaps: Vec<String>,
    #[serde(default)]
    no_disc: bool,
    #[serde(default)]
    skip_example: bool,
    crop: Option<DrawingCrop>,
    studio_window: Option<String>,
    #[serde(default)]
    omissions: Vec<DrawingOmission>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DrawingOmission {
    kind: OmissionKind,
    reason: String,
    selector: Option<String>,
    #[serde(default)]
    outline_only: bool,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum OmissionKind {
    Drag,
    Popup,
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum DrawingCrop {
    Points([u32; 4]),
    Element(DrawingElement),
}

impl DrawingCrop {
    fn valid(&self) -> bool {
        match self {
            Self::Points([x, y, w, h]) => {
                (1..=4096).contains(w) && (1..=4096).contains(h)
                    && x.checked_add(*w).is_some_and(|right| right <= 8192)
                    && y.checked_add(*h).is_some_and(|bottom| bottom <= 8192)
            }
            Self::Element(crop) => !crop.selector.trim().is_empty()
                && crop.viewport.is_none_or(|[width, height]| {
                    (320..=8192).contains(&width) && (240..=8192).contains(&height)
                }),
        }
    }

    fn studio_window(&self) -> Option<&str> {
        match self {
            Self::Points(_) => None,
            Self::Element(element) => element.studio_window.as_deref(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DrawingElement {
    selector: String,
    #[serde(default)]
    index: usize,
    viewport: Option<[u32; 2]>,
    studio_window: Option<String>,
}

#[cfg(test)]
#[test]
fn drawing_crop_points_are_serialized_as_drawing_coordinates() {
    let parse = |value| serde_json::from_value::<DrawingCrop>(value).unwrap();
    let points = serde_json::json!([40, 872, 760, 388]);
    let crop = parse(points.clone());
    assert!(crop.valid());
    assert_eq!(serde_json::to_value(crop).unwrap(), points);
    assert!(!parse(serde_json::json!([0, 0, 0, 388])).valid());
    assert!(!parse(serde_json::json!([u32::MAX, 0, 760, 388])).valid());
    assert!(parse(serde_json::json!({"selector":".frame"})).valid());
}

impl Step {
    fn size(&self) -> [u32; 2] {
        [self.width.unwrap_or(1440), self.height.unwrap_or(900)]
    }

    fn runs_in(&self, theme: &str, matching: bool) -> bool {
        self.reference.as_ref().map_or(!matching, |state| state.theme == theme)
    }

    fn captures_match(&self) -> bool {
        self.reference.as_ref().is_some_and(|state| state.crop.is_none() || state.gaps.is_empty())
    }

    fn reference_stem(&self) -> &str {
        if self.reference.as_ref().is_some_and(|state| state.crop.is_some()) {
            return self.drawing.as_deref().unwrap_or(&self.id);
        }
        &self.id
    }
}

fn manifest() -> Result<Vec<Step>> {
    let steps: Vec<Step> = serde_json::from_str(include_str!("studio-tour.json"))
        .context("reading the Studio tour steps")?;
    let slug = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    };
    let mut ids = BTreeSet::new();
    for step in &steps {
        ensure!(
            slug(&step.id) && slug(&step.area),
            "invalid Studio tour ID or area in {}",
            step.id
        );
        ensure!(
            ids.insert(&step.id),
            "duplicate Studio tour step {}",
            step.id
        );
        let [w, h] = step.size();
        ensure!(
            (320..=4096).contains(&w) && (240..=4096).contains(&h),
            "invalid window size in {}",
            step.id
        );
        if let Some(state) = &step.reference {
            ensure!(matches!(state.theme.as_str(), "dark" | "light"), "invalid drawing theme in {}", step.id);
            if let Some(crop) = &state.crop {
                ensure!(slug(step.reference_stem()) && crop.valid(), "invalid drawing crop in {}", step.id);
                ensure!(state.studio_window.as_ref().is_none_or(|name| !name.trim().is_empty()),
                    "empty Studio crop window in {}", step.id);
            } else {
                ensure!(step.size() == [1440, 900], "{} needs a 1440 × 900 drawing viewport", step.id);
            }
            ensure!(state.gaps.iter().all(|gap| !gap.trim().is_empty()), "{} has an empty state gap", step.id);
            for omission in &state.omissions {
                ensure!(!omission.reason.trim().is_empty()
                    && omission.selector.as_ref().is_none_or(|selector| !selector.trim().is_empty())
                    && (matches!(omission.kind, OmissionKind::Drag) || omission.selector.is_some())
                    && (!omission.outline_only || matches!(omission.kind, OmissionKind::Drag) && omission.selector.is_some()),
                    "{} has an invalid transient drawing omission", step.id);
            }
        }
        for (method, params) in step.calls.iter().chain(&step.after) {
            ensure!(
                !method.is_empty() && params.is_object(),
                "invalid call in {}: {method}",
                step.id
            );
        }
        for key in step.capture.keys() {
            ensure!(
                matches!(key.as_str(), "menu" | "components" | "pose"),
                "invalid capture key in {}: {key}",
                step.id
            );
        }
    }
    Ok(steps)
}

fn substitute(value: &Value, level: &str) -> Value {
    match value {
        Value::String(s) => json!(s.replace("$level", level)),
        Value::Array(values) => values.iter().map(|v| substitute(v, level)).collect(),
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(k, v)| (k.clone(), substitute(v, level)))
                .collect(),
        ),
        value => value.clone(),
    }
}

#[derive(Serialize)]
struct Record<'a> {
    id: &'a str,
    area: &'a str,
    theme: &'static str,
    page: Option<String>,
    dialog: Option<&'a str>,
    level: &'a str,
    size: [u32; 2],
    worker: usize,
    file: Option<PathBuf>,
    drawing: Option<PathBuf>,
    comparison: Option<PathBuf>,
    took_ms: u128,
    startup_ms: u128,
    replay_ms: u128,
    capture_ms: u128,
    settle_ms: Option<u64>,
    settled: Option<bool>,
    pending: Vec<Value>,
    #[serde(skip)]
    drawing_stem: Option<&'a str>,
    #[serde(skip)]
    paint: Option<Value>,
    #[serde(skip)]
    capture_state: Option<Value>,
    #[serde(skip)]
    windows: Vec<Value>,
    #[serde(skip)]
    expected_level: Option<String>,
    #[serde(skip)]
    expected_tool: Option<String>,
    #[serde(skip)]
    reference: Option<&'a DrawingState>,
    findings: Vec<Value>,
    errors: Vec<Value>,
    notes: Vec<Value>,
    failed: bool,
}

impl<'a> Record<'a> {
    fn new(step: &'a Step, theme: &'static str, level: &'a str, worker: usize) -> Self {
        let level = step.level.as_deref().unwrap_or(level);
        let last = |method: &str, field: &str| {
            step.calls.iter().rev().filter(|(name, _)| name == method)
                .find_map(|(_, params)| params[field].as_str().map(|value| value.replace("$level", level)))
        };
        Self {
            id: &step.id,
            area: &step.area,
            theme,
            page: step.page.as_ref().map(|page| page.replace("$level", level)),
            dialog: step.dialog.as_deref(),
            level,
            size: step.size(),
            worker,
            file: None,
            drawing: None,
            comparison: None,
            took_ms: 0,
            startup_ms: 0,
            replay_ms: 0,
            capture_ms: 0,
            settle_ms: None,
            settled: None,
            pending: Vec::new(),
            drawing_stem: step.drawing.as_deref(),
            paint: None,
            capture_state: None,
            windows: Vec::new(),
            expected_level: last("shell.open", "map"),
            expected_tool: last("world.tool", "tool"),
            reference: step.reference.as_ref(),
            findings: Vec::new(),
            errors: Vec::new(),
            notes: Vec::new(),
            failed: false,
        }
    }

    fn error(&mut self, phase: &str, error: impl std::fmt::Display) {
        self.errors
            .push(json!({"phase": phase, "message": error.to_string()}));
        self.failed = true;
    }

    fn call_error(&mut self, phase: &str, method: &str, error: studio::CallError) {
        self.errors.push(json!({
            "phase": phase, "method": method, "message": error.message, "rpc": error.rpc,
        }));
        self.failed = true;
    }

    fn target(&self, suffix: &str) -> PathBuf {
        Path::new(self.area).join(format!("{}-{}{suffix}.png", self.id, self.theme))
    }

    fn drawing_stems(&self) -> impl Iterator<Item = String> + '_ {
        [self.drawing_stem, Some(self.id), self.page.as_deref()]
            .into_iter()
            .flatten()
            .map(|stem| stem.replace(':', "-"))
    }
}

fn open_state(session: &studio::Studio, step: &Step, record: &mut Record<'_>, example: &Value) -> bool {
    for (method, params) in &step.calls {
        let mut params = substitute(params, record.level);
        let drive_frame = session.drive_frame();
        let empty = session.empty_disc_dir();
        if let Some(fields) = params.as_object_mut() {
            for value in fields.values_mut() {
                let path = match value.as_str() {
                    Some("$empty_disc_dir") => empty.to_str().context("the empty disc folder needs a UTF-8 path"),
                    Some("$tour_drive_frame") => drive_frame.to_str().context("the drive still needs a UTF-8 output path"),
                    Some("$disc_dir") => session.disc_dir().context("the disc has no UTF-8 parent folder"),
                    Some("$example_picture") => example["assets"]["picture_file"].as_str()
                        .context("the example did not save its painted picture"),
                    _ => continue,
                };
                match path {
                    Ok(path) => *value = json!(path),
                    Err(error) => {
                        record.error("open", format_args!("{method}: {error:#}"));
                        return true;
                    }
                }
            }
        }
        if example["package"] == params["id"] && example["package"].is_string() && method == "package.new" {
            // The common project has already created this package.
            continue;
        }
        if method == "tour.select_placement" {
            if let Err(error) = studio::select_placement(session, params) {
                record.error("open", format_args!("{method}: {error:#}"));
                return true;
            }
        } else if let Err(error) = session.call(method, params) {
            let usable = error.rpc.is_some();
            record.call_error("open", method, error);
            return usable;
        }
    }
    true
}

fn save_capture(
    session: &studio::Studio,
    out: &Path,
    step: &Step,
    record: &mut Record<'_>,
    measure: bool,
) -> bool {
    let relative = record.target("");
    let path = out.join(&relative);
    let Some(path_arg) = path.to_str() else {
        record.error("capture", "Studio needs a UTF-8 output path");
        return true;
    };
    let mut params = step.capture.clone();
    params.extend([
        ("out".into(), json!(path_arg)),
        ("size".into(), json!(record.size)),
        ("theme".into(), json!(record.theme)),
        ("scale".into(), json!(2)),
        ("items".into(), json!(false)),
        ("settle_timeout_ms".into(), json!(SETTLE_TIMEOUT_MS)),
    ]);
    if measure {
        params.insert("paint".into(), json!(true));
    }
    let mut answer = match session.call("shell.capture", Value::Object(params)) {
        Ok(answer) => answer,
        Err(error) => {
            let usable = error.rpc.is_some();
            record.call_error("capture", "shell.capture", error);
            return usable;
        }
    };
    match image::image_dimensions(&path) {
        Ok(size) => {
            record.file = Some(relative);
            let [width, height] = record.size;
            if size != (2 * width, 2 * height) {
                record.error(
                    "capture",
                    format_args!(
                        "PNG is {}x{}, expected {}x{}",
                        size.0,
                        size.1,
                        2 * width,
                        2 * height
                    ),
                );
            }
        }
        Err(error) => record.error("capture", format_args!("cannot read the PNG: {error}")),
    }
    record.settled = answer["settled"].as_bool();
    record.settle_ms = answer["settle_ms"].as_u64();
    record.pending = array(&answer["pending"]);
    record.findings = array(&answer["findings"]);
    if measure {
        record.paint = answer.get_mut("paint").map(Value::take);
        record.capture_state = answer.get_mut("state").map(Value::take);
        record.windows = array(&answer["windows"]);
    }
    for problem in array(&answer["pose"]["problems"]) {
        record.error("pose", problem.as_str().unwrap_or("Unresolved capture pose"));
    }
    if !answer["findings"].is_array() {
        record.error("audit", "Studio did not return layout findings");
    }
    for error in array(&answer["errors"]) {
        record.error(
            "draw",
            error.as_str().unwrap_or("Studio reported a drawing error"),
        );
    }
    match record.settled {
        Some(true) => {}
        Some(false) => {
            let pending = record.pending.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            record.error("settle", format_args!("the page did not settle before the deadline. Waiting for {pending}"));
        }
        None => record.error("settle", "this Studio did not return capture readiness"),
    }
    true
}

fn array(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

fn photograph(
    session: &studio::Studio,
    out: &Path,
    step: &Step,
    record: &mut Record<'_>,
    measure: bool,
    seed: Option<&studio::Seed>,
) -> bool {
    let example = if let Some(seed) = seed {
        let example = seed.example_for(session);
        record.notes.extend(array(&example["issues"]));
        example
    } else if !measure && step.reference.as_ref().is_some_and(|state| !state.no_disc && !state.skip_example) {
        match session.call("tour.example", json!({"profile": "workspace"})) {
            Ok(answer) => {
                record.notes.extend(array(&answer["issues"]));
                answer
            }
            Err(error) => {
                record.call_error("example", "tour.example", error);
                return false;
            }
        }
    } else {
        Value::Null
    };
    // The example reports optional failures as notes. Only log errors from
    // the drawing-specific replay or its capture affect comparability.
    let before = match session.call("session.log", json!({"last": 1})) {
        Ok(log) => log,
        Err(error) => {
            record.call_error("log", "session.log", error);
            return false;
        }
    };
    let previous = before[0]["at"].as_f64().unwrap_or(-1.0);

    let start = Instant::now();
    let mut usable = open_state(session, step, record, &example);
    record.replay_ms = start.elapsed().as_millis();
    if !record.failed || (measure && usable) {
        let start = Instant::now();
        usable = save_capture(session, out, step, record, measure);
        record.capture_ms = start.elapsed().as_millis();
    }
    if usable && !record.failed {
        for (method, params) in &step.after {
            if let Err(error) = session.call(method, substitute(params, record.level)) {
                record.call_error("cleanup", method, error);
                usable = false;
            }
        }
        match session.call("session.log", json!({"last": 256})) {
            Ok(log) => {
                for entry in array(&log).into_iter().filter(|entry| {
                    entry["at"].as_f64().is_some_and(|at| at > previous) && entry["error"] == true
                }) {
                    record.errors.push(entry);
                    record.failed = true;
                }
            }
            Err(error) => {
                record.call_error("log", "session.log", error);
                usable = false;
            }
        }
    }
    // A refused action can leave a partly opened state. Start with a new
    // session for the next shot if the state or its cleanup failed.
    usable && !record.failed
}

fn take_shots<'a>(
    options: &'a Options,
    out: &Path,
    steps: &[&'a Step],
    finished: &AtomicUsize,
    worker: usize,
    workers: usize,
    total: usize,
) -> Vec<(usize, Record<'a>)> {
    let mut result = Vec::new();
    // Both themes walk the same shard from a clean Studio, so the open
    // tabs and document history follow the same sequence in each.
    for (theme_index, &theme) in options.themes.iter().enumerate() {
        let mut session = None;
        for (index, &step) in steps.iter().enumerate().skip(worker - 1).step_by(workers) {
            if !step.runs_in(theme, options.measure) {
                continue;
            }
            let start = Instant::now();
            let mut record = Record::new(step, theme, &options.level, worker);
            // Drawing recipes start from empty tabs, focus and history.
            if step.reference.is_some() {
                session = None;
            }
            if session.is_none() {
                let no_disc = step.reference.as_ref().is_some_and(|state| state.no_disc);
                match studio::Studio::start(options, out, worker, theme, no_disc, None, None) {
                    Ok(new) => session = Some(new),
                    Err(error) => record.error("start", format_args!("{error:#}")),
                }
            }
            if let Some(current) = &session
                && !photograph(current, out, step, &mut record, false, None)
            {
                session = None;
            }
            record.took_ms = start.elapsed().as_millis();
            let completed = finished.fetch_add(1, Ordering::Relaxed) + 1;
            println!(
                "{:>3}/{} {} {} {} ms, {} findings{}",
                completed,
                total,
                record.id,
                record.theme,
                record.took_ms,
                record.findings.len(),
                if record.failed { " (failed)" } else { "" },
            );
            result.push((index * options.themes.len() + theme_index, record));
        }
    }
    result
}

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-h" | "--help"))
    {
        print!("{USAGE}");
        return Ok(0);
    }
    let options = Options::parse(root, args, false)?;
    let steps = manifest()?;
    let selected = select(&options, &steps)?;
    let out = run_dir(&options, "tour-")?;
    let start = Instant::now();
    let mut records = capture_all(&options, &out, &selected);
    let workers = options.jobs.min(selected.len());
    let (sheets, sheet_errors) = sheets::finish(&out, options.drawings.as_deref(), &mut records);
    let failed = records.iter().filter(|row| row.failed).count();
    let findings: usize = records.iter().map(|row| row.findings.len()).sum();
    let report = json!({
        "studio": options.studio, "disc": options.disc, "level": options.level,
        "workers": workers, "scale": 2, "took_ms": start.elapsed().as_millis(),
        "failed_steps": failed, "findings": findings,
        "steps": records, "contact_sheets": sheets, "sheet_errors": sheet_errors,
    });
    let mut file = fs::File::create(out.join("results.json"))?;
    serde_json::to_writer_pretty(&mut file, &report)?;
    writeln!(file)?;
    println!(
        "{failed} failed captures, {findings} findings. {}",
        out.join("results.json").display()
    );
    Ok(i32::from(
        failed > 0 || findings > 0 || !sheet_errors.is_empty(),
    ))
}

fn select<'a>(options: &Options, steps: &'a [Step]) -> Result<Vec<&'a Step>> {
    let selected: Vec<_> = steps.iter().filter(|s| options.only.is_match(&s.id)).collect();
    ensure!(!selected.is_empty(), "--only matched no Studio tour steps");
    Ok(selected)
}

fn run_dir(options: &Options, prefix: &str) -> Result<PathBuf> {
    fs::create_dir_all(&options.out)?;
    Ok(tempfile::Builder::new().prefix(prefix).tempdir_in(&options.out)?.keep())
}

/// Each drawing starts from a clone of the same saved Canyon night workspace.
/// Replay order is independent of finish order and workers take the next free
/// recipe, so a slow page cannot idle the rest of the shard.
fn capture_matches<'a>(options: &'a Options, out: &Path, selected: &[&'a Step]) -> Vec<Record<'a>> {
    let mut records = Vec::new();
    let mut queue = Vec::new();
    for &step in selected {
        for &theme in options.themes {
            if step.runs_in(theme, true) {
                let index = records.len();
                records.push(Record::new(step, theme, &options.level, 0));
                if step.captures_match() {
                    queue.push((index, step, theme));
                }
            }
        }
    }
    let total = queue.len();
    let workers = options.jobs.min(total);
    println!("{total} captures across {workers} Studios under {}", out.display());
    let needs_disc = |step: &Step| step.reference.as_ref().is_some_and(|state| !state.no_disc);
    let common = if queue.iter().any(|(_, step, _)| needs_disc(step)) {
        let warm_world = queue.iter().any(|(_, step, _)| {
            step.area == "world" || step.calls.iter().any(|(method, _)| method == "world.tool")
        });
        (|| -> Result<_> {
            let cache = tempfile::Builder::new().prefix("st-cache").tempdir()?;
            let seed = studio::Seed::build(options, out, cache.path(), warm_world)?;
            Ok(Some((cache, seed)))
        })()
    } else {
        Ok(None)
    };
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for worker in 1..=workers {
            let (queue, common, next, finished) = (&queue, &common, &next, &finished);
            threads.push(scope.spawn(move || {
                let mut completed = Vec::new();
                while let Some(&(index, step, theme)) = queue.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let start = Instant::now();
                    let mut record = Record::new(step, theme, &options.level, worker);
                    let no_disc = !needs_disc(step);
                    let paths = match common {
                        Ok(Some((cache, _))) if step.reference.as_ref().is_some_and(|state| state.skip_example) => {
                            Ok((None, Some(cache.path())))
                        }
                        Ok(Some((cache, seed))) if !no_disc => Ok((Some(seed), Some(cache.path()))),
                        Err(error) if !no_disc => Err(anyhow::anyhow!("preparing the shared example: {error:#}")),
                        _ => Ok((None, None)),
                    };
                    let session = paths.and_then(|(seed, cache)| {
                        studio::Studio::start(options, out, worker, theme, no_disc, seed, cache)
                            .map(|session| (session, seed))
                    });
                    record.startup_ms = start.elapsed().as_millis();
                    match session {
                        Ok((session, seed)) => {
                            photograph(&session, out, step, &mut record, true, seed);
                        }
                        Err(error) => record.error("start", format_args!("{error:#}")),
                    }
                    record.took_ms = start.elapsed().as_millis();
                    let done = finished.fetch_add(1, Ordering::Relaxed) + 1;
                    println!(
                        "{done:>3}/{total} {} {theme} {} ms (start {}, actions {}, capture {}){}",
                        step.id, record.took_ms, record.startup_ms, record.replay_ms, record.capture_ms,
                        if record.failed { " failed" } else { "" },
                    );
                    if !record.pending.is_empty() {
                        println!("    {} waiting for {}", step.id, json!(record.pending));
                    }
                    completed.push((index, record));
                }
                completed
            }));
        }
        for thread in threads {
            for (index, record) in thread.join().expect("Studio match worker panicked") {
                records[index] = record;
            }
        }
    });
    records
}

fn capture_all<'a>(options: &'a Options, out: &Path, selected: &[&'a Step]) -> Vec<Record<'a>> {
    if options.measure {
        return capture_matches(options, out, selected);
    }
    let workers = options.jobs.min(selected.len());
    let total: usize = selected.iter().map(|step| {
        options.themes.iter().filter(|theme| step.runs_in(theme, false)).count()
    }).sum();
    println!(
        "{} captures across {workers} Studios under {}",
        total,
        out.display()
    );
    let finished = AtomicUsize::new(0);
    let mut indexed: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (1..=workers)
            .map(|worker| {
                let finished = &finished;
                scope.spawn(move || take_shots(options, out, selected, finished, worker, workers, total))
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|worker| worker.join().expect("Studio tour worker panicked"))
            .collect()
    });
    indexed.sort_unstable_by_key(|(index, _)| *index);
    indexed.into_iter().map(|(_, record)| record).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_home_scans_an_empty_folder_before_opening() {
        let home = manifest().unwrap().into_iter().find(|step| step.id == "home-first").unwrap();
        assert!(home.reference.is_some_and(|state| state.no_disc));
        assert_eq!(home.calls[0].0, "content.sources");
        assert_eq!(home.calls[0].1, json!({"folder": "$empty_disc_dir", "wait": true}));
    }

    #[test]
    fn studio_tour_manifest_is_valid() {
        let steps = manifest().unwrap();
        assert!(!steps.is_empty());
        assert_eq!(
            substitute(&json!({"page": "scripts:$level"}), "waterworks"),
            json!({"page": "scripts:waterworks"})
        );
    }

    #[test]
    fn studio_match_uses_only_the_recipe_theme_and_excludes_photo_cases() {
        let drawing: Step = serde_json::from_value(json!({
            "id": "test-light", "area": "test", "reference": {"theme": "light"}
        })).unwrap();
        let photo: Step = serde_json::from_value(json!({"id": "test-photo", "area": "test"})).unwrap();
        assert!(drawing.runs_in("light", true));
        assert!(!drawing.runs_in("dark", true));
        assert!(!photo.runs_in("light", true));
        assert!(photo.runs_in("light", false));
    }

    #[test]
    fn studio_tour_filters_by_step_id() {
        assert!(pattern("picker").unwrap().is_match("bsp-picker"));
        assert!(pattern("world-??-*").unwrap().is_match("world-ai-wide"));
        assert!(!pattern("world-*").unwrap().is_match("page-world"));
        assert!(!pattern("page.world").unwrap().is_match("page-world"));
    }

    #[test]
    fn studio_tour_refuses_checkout_outputs_before_creating_them() {
        let root = tempfile::tempdir().unwrap();
        let checkout = root.path().join("checkout");
        fs::create_dir(&checkout).unwrap();
        fs::write(checkout.join(".git"), "gitdir: elsewhere").unwrap();
        let missing = checkout.join("missing");
        assert!(outside_git(&missing).is_err());
        assert!(!missing.exists());
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(&checkout, &alias).unwrap();
            assert!(outside_git(&alias.join("output")).is_err());
        }
        assert!(outside_git(&checkout.join("../elsewhere")).is_ok());
    }
}
