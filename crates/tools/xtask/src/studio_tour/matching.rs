//! Compare the tour's painted frames with the browser's layout in points.
//! See docs/apps/studio/editor/headless-screenshots.md, "Studio match".

mod compare;
mod report;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Options, Record, Step, capture_all, manifest, run_dir, select};

const USAGE: &str = "cargo xtask studio-match --studio PATH --disc PATH --drawings DIR
                        [--only PATTERN] [--theme dark|light|both] [--out DIR]

  --studio PATH   built h2studio (with level-view beside it for World)
  --disc PATH     local Halo 2 disc image
  --drawings DIR  source HTML drawings and their assets
  --only PATTERN  tour step ID or glob; bare text matches substrings
  --theme THEME   dark, light or both (default both)
  --out DIR       parent for a fresh match report, outside Git checkouts
";

type Rect = [f64; 4];
type Colour = [u8; 4];

#[derive(Debug, Deserialize)]
struct Frame {
    size: [f64; 2],
    text: Vec<Text>,
    boxes: Vec<BoxPaint>,
    structures: Vec<Structure>,
}

#[derive(Debug, Deserialize)]
struct Text {
    text: String,
    rect: Rect,
    family: String,
    size: f64,
    weight: Option<f64>,
    ink: Colour,
    background: Option<Colour>,
    role: String,
}

#[derive(Debug, Deserialize)]
struct BoxPaint {
    rect: Rect,
    role: String,
    fill: Option<Colour>,
    fill_end: Option<Colour>,
    line: Option<Colour>,
    gradient: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Structure {
    role: String,
    rect: Rect,
    label: Option<String>,
    group: Option<String>,
    metrics: BTreeMap<String, f64>,
}

#[derive(Debug, Serialize)]
struct Difference {
    key: String,
    role: String,
    what: String,
    drawn: String,
    built: String,
    delta: String,
    severity: f64,
    drawn_rect: Option<Rect>,
    built_rect: Option<Rect>,
    accepted: Option<String>,
}

impl Difference {
    fn fails(&self) -> bool {
        self.severity > 1.0 && self.accepted.is_none()
    }
}

#[derive(Serialize)]
struct Page {
    id: String,
    theme: String,
    size: [u32; 2],
    drawing: Option<PathBuf>,
    built: Option<PathBuf>,
    geometry_only: bool,
    differences: Vec<Difference>,
    notes: Vec<String>,
}

impl Page {
    fn new(record: &Record<'_>) -> Self {
        Self {
            id: record.id.to_owned(),
            theme: record.theme.to_owned(),
            size: record.size,
            drawing: None,
            built: record.file.clone(),
            geometry_only: false,
            differences: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn problem(&mut self, key: &str, what: &str, drawn: &str, built: &str) {
        self.differences.push(Difference {
            key: key.into(),
            role: "coverage".into(),
            what: what.into(),
            drawn: drawn.into(),
            built: built.into(),
            delta: "unmeasured".into(),
            severity: compare::MISSING,
            drawn_rect: None,
            built_rect: None,
            accepted: None,
        });
    }
}

/// The observed values are part of an acceptance. A moved or recoloured
/// control has to be judged again even if its measurement name is unchanged.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Acceptance {
    step: String,
    theme: String,
    role: String,
    metric: String,
    what: String,
    drawn: String,
    built: String,
    reason: String,
}

fn accepted_differences() -> Result<Vec<Acceptance>> {
    let list: Vec<Acceptance> = serde_json::from_str(include_str!("matching/accepted.json"))?;
    let mut keys = BTreeSet::new();
    for a in &list {
        ensure!(
            !a.reason.trim().is_empty() && matches!(a.theme.as_str(), "dark" | "light"),
            "invalid Studio match acceptance for {} / {}",
            a.step,
            a.what
        );
        ensure!(
            keys.insert((
                &a.step, &a.theme, &a.role, &a.metric, &a.what, &a.drawn, &a.built
            )),
            "duplicate Studio match acceptance for {} / {}",
            a.step,
            a.what
        );
    }
    Ok(list)
}

fn apply_acceptances(page: &mut Page, list: &[Acceptance]) {
    for d in page.differences.iter_mut().filter(|d| d.fails()) {
        if let Some(a) = list.iter().find(|a| {
            a.step == page.id
                && a.theme == page.theme
                && a.role == d.role
                && a.metric == d.key
                && a.what == d.what
                && a.drawn == d.drawn
                && a.built == d.built
        }) {
            d.accepted = Some(a.reason.clone());
        }
    }
}

#[derive(Serialize)]
struct BrowserJob {
    drawing: PathBuf,
    png: PathBuf,
    measure: PathBuf,
    size: [u32; 2],
    theme: &'static str,
}

#[derive(Clone, Copy)]
struct Reference {
    job: usize,
    /// The drawing provides the geometry but lacks the requested palette.
    geometry_only: bool,
}

fn drawing_for(dir: &Path, record: &Record<'_>) -> Option<(PathBuf, &'static str)> {
    let folders = [dir.join(record.area), dir.to_path_buf()];
    for stem in record.drawing_stems() {
        let slug = Path::new(&stem);
        if slug.file_name() != Some(slug.as_os_str()) {
            continue;
        }
        let themed = format!("{stem}-{}.html", record.theme);
        let dark = format!("{stem}-dark.html");
        let base = format!("{stem}.html");
        for (name, theme) in [(&themed, record.theme), (&dark, "dark"), (&base, "dark")] {
            for folder in &folders {
                let path = folder.join(name);
                if path.is_file() {
                    return Some((path, theme));
                }
            }
        }
    }
    None
}

fn browser_jobs(
    options: &Options,
    dir: &Path,
    out: &Path,
    steps: &[&Step],
) -> (Vec<BrowserJob>, Vec<Option<Reference>>) {
    let mut jobs = Vec::new();
    let mut references = Vec::new();
    let mut known = BTreeMap::new();
    for step in steps {
        for &theme in options.themes {
            let record = Record::new(step, theme, &options.level, 0);
            let reference = drawing_for(dir, &record).map(|(drawing, source_theme)| {
                let job = *known
                    .entry((drawing.clone(), record.size, source_theme))
                    .or_insert_with(|| {
                        let job = jobs.len();
                        jobs.push(BrowserJob {
                            drawing,
                            png: out.join("drawings").join(format!("{job}.png")),
                            measure: out.join("drawings").join(format!("{job}.json")),
                            size: record.size,
                            theme: source_theme,
                        });
                        job
                    });
                Reference {
                    job,
                    geometry_only: theme != source_theme,
                }
            });
            references.push(reference);
        }
    }
    (jobs, references)
}

fn measure_drawings(out: &Path, jobs: &[BrowserJob]) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    fs::create_dir(out.join("drawings"))?;
    let scratch = tempfile::Builder::new().prefix("studio-match-").tempdir()?;
    let entry = scratch.path().join("browser.mjs");
    fs::write(&entry, include_str!("matching/browser.mjs"))?;
    let requests = scratch.path().join("requests.json");
    serde_json::to_writer(fs::File::create(&requests)?, jobs)?;
    let log = fs::File::create(out.join("browser.log"))?;
    let status = Command::new("node")
        .arg(entry)
        .arg(requests)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .status()
        .context("starting the drawing browser helper (Node.js on PATH)")?;
    ensure!(
        status.success(),
        "drawing browser exited with {status} (see browser.log)"
    );
    Ok(())
}

fn read_frame(value: Value, size: [u32; 2]) -> Result<Frame> {
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        anyhow::bail!("{error}");
    }
    let frame: Frame = serde_json::from_value(value).context("decoding the paint measurements")?;
    ensure!(
        frame.size == size.map(f64::from),
        "measured viewport {:?}, expected {size:?}",
        frame.size
    );
    ensure!(
        !frame.text.is_empty() || !frame.boxes.is_empty(),
        "the frame has no measured paint"
    );
    Ok(frame)
}

fn read_drawing(job: &BrowserJob) -> Result<Frame> {
    let value = serde_json::from_reader(
        fs::File::open(&job.measure)
            .with_context(|| format!("reading {}", job.measure.display()))?,
    )?;
    let frame = read_frame(value, job.size)?;
    let dimensions = image::image_dimensions(&job.png)?;
    ensure!(
        dimensions == (2 * job.size[0], 2 * job.size[1]),
        "drawing PNG is {}×{}, expected {}×{}",
        dimensions.0,
        dimensions.1,
        2 * job.size[0],
        2 * job.size[1]
    );
    Ok(frame)
}

pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-h" | "--help"))
    {
        print!("{USAGE}");
        return Ok(0);
    }
    let options = Options::parse(root, args, true)?;
    let accepted = accepted_differences()?;
    let dir = options
        .drawings
        .as_ref()
        .context("missing drawings directory")?
        .canonicalize()?;
    let steps = manifest()?;
    let selected = select(&options, &steps)?;
    let out = run_dir(&options, "match-")?;
    let (jobs, references) = browser_jobs(&options, &dir, &out, &selected);

    let (browser, records) = std::thread::scope(|scope| {
        let drawings = scope.spawn(|| measure_drawings(&out, &jobs));
        let records = capture_all(&options, &out, &selected);
        (
            drawings.join().expect("drawing browser worker panicked"),
            records,
        )
    });
    let measured: Vec<_> = jobs.iter().map(read_drawing).collect();
    fs::create_dir(out.join("measurements"))?;

    let mut pages = Vec::with_capacity(records.len());
    for (mut record, reference) in records.into_iter().zip(references) {
        let mut page = Page::new(&record);
        for error in &record.errors {
            page.problem(
                "studio-capture",
                "Studio capture",
                "Settled frame",
                &error.to_string(),
            );
        }
        for item in &record.pending {
            page.notes
                .push(format!("Studio was still waiting for {item}"));
        }
        let built = record.paint.take().map(|value| {
            let name = format!("{}-{}.json", record.id, record.theme);
            serde_json::to_writer(
                fs::File::create(out.join("measurements").join(name))?,
                &value,
            )?;
            read_frame(value, record.size)
        });
        let built = match built {
            Some(Ok(frame)) => Some(frame),
            Some(Err(error)) => {
                page.problem(
                    "studio-paint",
                    "Studio paint",
                    "Measurements",
                    &format!("{error:#}"),
                );
                None
            }
            None => {
                page.problem(
                    "studio-paint",
                    "Studio paint",
                    "Measurements",
                    "No paint returned",
                );
                None
            }
        };
        match reference {
            None => page.problem(
                "drawing",
                "HTML drawing",
                "No matching HTML",
                "Studio step selected",
            ),
            Some(reference) => {
                let job = &jobs[reference.job];
                page.geometry_only = reference.geometry_only;
                if job.png.is_file() {
                    page.drawing = Some(job.png.strip_prefix(&out)?.to_owned());
                }
                page.notes.push(format!(
                    "Source: {}",
                    job.drawing
                        .strip_prefix(&dir)
                        .unwrap_or(&job.drawing)
                        .display()
                ));
                if reference.geometry_only {
                    page.notes.push(
                        "Light palette unavailable. Geometry and type use the dark drawing.".into(),
                    );
                }
                match &measured[reference.job] {
                    Ok(drawn) => {
                        if let Some(built) = &built {
                            compare::compare(&mut page, drawn, built, !reference.geometry_only);
                        }
                    }
                    Err(error) => {
                        page.problem(
                            "browser-paint",
                            "Browser paint",
                            "Measurements",
                            &format!("{error:#}"),
                        );
                        if let Err(browser_error) = &browser {
                            page.notes.push(format!("{browser_error:#}"));
                        }
                    }
                }
            }
        }
        apply_acceptances(&mut page, &accepted);
        page.differences.sort_by(|a, b| {
            b.severity
                .total_cmp(&a.severity)
                .then_with(|| a.what.cmp(&b.what))
                .then_with(|| a.key.cmp(&b.key))
        });
        pages.push(page);
    }
    report::write(&out, &pages)?;
    serde_json::to_writer(fs::File::create(out.join("results.json"))?, &pages)?;
    let failed = pages
        .iter()
        .filter(|p| p.differences.iter().any(Difference::fails))
        .count();
    println!(
        "{failed}/{} pages failed. {}",
        pages.len(),
        out.join("index.html").display()
    );
    Ok(i32::from(failed > 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_match_resolves_themed_and_state_drawings() {
        let dir = tempfile::tempdir().unwrap();
        let step: Step = serde_json::from_value(serde_json::json!({
            "id": "pane-open", "area": "shell", "page": "pane", "drawing": "opened"
        }))
        .unwrap();
        fs::write(dir.path().join("pane-light.html"), "").unwrap();
        fs::write(dir.path().join("opened.html"), "").unwrap();
        let r = Record::new(&step, "light", "unused", 0);
        let base = drawing_for(dir.path(), &r).unwrap();
        assert_eq!(base, (dir.path().join("opened.html"), "dark"));
        fs::write(dir.path().join("opened-light.html"), "").unwrap();
        assert_eq!(
            drawing_for(dir.path(), &r),
            Some((dir.path().join("opened-light.html"), "light"))
        );
    }

    #[test]
    fn studio_match_acceptance_expires_when_the_observed_value_changes() {
        let step: Step =
            serde_json::from_value(serde_json::json!({"id": "a", "area": "b"})).unwrap();
        let mut page = Page::new(&Record::new(&step, "light", "", 0));
        page.problem("drawing", "Drawing", "Expected", "Missing");
        let acceptance = Acceptance {
            step: "a".into(),
            theme: "light".into(),
            role: "coverage".into(),
            metric: "drawing".into(),
            what: "Drawing".into(),
            drawn: "Expected".into(),
            built: "Different".into(),
            reason: "Owner-approved exception".into(),
        };
        apply_acceptances(&mut page, &[acceptance]);
        assert!(page.differences[0].fails());
        let acceptance = Acceptance {
            step: "a".into(),
            theme: "light".into(),
            role: "coverage".into(),
            metric: "drawing".into(),
            what: "Drawing".into(),
            drawn: "Expected".into(),
            built: "Missing".into(),
            reason: "Owner-approved exception".into(),
        };
        apply_acceptances(&mut page, &[acceptance]);
        assert!(!page.differences[0].fails());
        assert_eq!(
            page.differences[0].accepted.as_deref(),
            Some("Owner-approved exception")
        );
    }
}
