//! Compare the tour's painted frames with the browser's layout in points.
//! See docs/apps/studio/editor/headless-screenshots.md, "Studio match".

mod compare;
mod crop;
mod report;
mod state;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{DrawingCrop, DrawingOmission, Options, Record, Step, capture_all, manifest, run_dir};

const USAGE: &str = "cargo xtask studio-match --studio PATH --disc PATH --drawings DIR
                        [--only PATTERN] [--theme dark|light|both] [--jobs N] [--out DIR]

  --studio PATH   built h2studio (with level-view beside it for World)
  --disc PATH     local Halo 2 disc image
  --drawings DIR  source HTML drawings and their assets
  --only PATTERN  tour step ID or glob; bare text matches substrings
  --theme THEME   dark, light or both (default both)
  --jobs N        Studios to run side by side (default 4)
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
    #[serde(default)]
    state: Option<state::State>,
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
    took_ms: Option<u128>,
    differences: Vec<Difference>,
    notes: Vec<String>,
    not_comparable: Vec<String>,
    #[serde(skip)]
    drawing_outline: Vec<Rect>,
}

impl Page {
    fn new(record: &Record<'_>) -> Self {
        Self {
            id: record.id.to_owned(),
            theme: record.theme.to_owned(),
            size: record.size,
            drawing: None,
            built: None,
            took_ms: (record.took_ms > 0).then_some(record.took_ms),
            differences: Vec::new(),
            notes: Vec::new(),
            not_comparable: Vec::new(),
            drawing_outline: Vec::new(),
        }
    }

    #[cfg(test)]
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
struct BrowserJob<'a> {
    drawing: PathBuf,
    png: PathBuf,
    measure: PathBuf,
    size: [u32; 2],
    theme: &'static str,
    crop: Option<&'a DrawingCrop>,
    omissions: &'a [DrawingOmission],
}

#[derive(Clone, Copy)]
struct Reference {
    job: usize,
}

fn browser_jobs<'a>(
    options: &Options,
    dir: &Path,
    out: &Path,
    steps: &[&'a Step],
) -> (
    Vec<BrowserJob<'a>>,
    BTreeMap<(&'a str, &'static str), Reference>,
) {
    let mut jobs = Vec::new();
    let mut references = BTreeMap::new();
    for &step in steps {
        for &theme in options.themes {
            if !step.runs_in(theme, true) || !step.captures_match() {
                continue;
            }
            let drawing = dir.join(format!("{}.html", step.reference_stem()));
            if !drawing.is_file() {
                continue;
            }
            let job = jobs.len();
            jobs.push(BrowserJob {
                drawing,
                png: out
                    .join("drawings")
                    .join(format!("{}-{theme}.png", step.id)),
                measure: out
                    .join("drawings")
                    .join(format!("{}-{theme}.json", step.id)),
                size: step.size(),
                theme,
                crop: step
                    .reference
                    .as_ref()
                    .and_then(|state| state.crop.as_ref()),
                omissions: step
                    .reference
                    .as_ref()
                    .map_or(&[], |state| &state.omissions),
            });
            references.insert((step.id.as_str(), theme), Reference { job });
        }
    }
    (jobs, references)
}

fn measure_drawings(out: &Path, jobs: &[BrowserJob<'_>]) -> Result<()> {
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

fn read_drawing(job: &BrowserJob<'_>) -> Result<Frame> {
    let value: Value = serde_json::from_reader(
        fs::File::open(&job.measure)
            .with_context(|| format!("reading {}", job.measure.display()))?,
    )?;
    let size = if job.crop.is_some() && value.get("error").is_none() {
        let [w, h]: [u32; 2] = serde_json::from_value(value["size"].clone())
            .context("reading the drawing crop size")?;
        ensure!(
            w > 0 && h > 0 && w <= 4096 && h <= 4096,
            "invalid drawing crop size"
        );
        [w, h]
    } else {
        job.size
    };
    let frame = read_frame(value, size)?;
    let dimensions = image::image_dimensions(&job.png)?;
    ensure!(
        dimensions == (2 * size[0], 2 * size[1]),
        "drawing PNG is {}×{}, expected {}×{}",
        dimensions.0,
        dimensions.1,
        2 * size[0],
        2 * size[1]
    );
    Ok(frame)
}

fn keep_pictures(
    out: &Path,
    staging: &Path,
    job: Option<&BrowserJob<'_>>,
    shot: Option<&Path>,
    region: Option<[u32; 4]>,
    page: &mut Page,
) -> Result<()> {
    let drawing = job.filter(|job| job.png.is_file());
    let studio = shot.filter(|shot| staging.join(shot).is_file());
    let cropped = job.is_some_and(|job| job.crop.is_some());
    if cropped {
        let size = |path: &Path| -> Result<[u32; 2]> {
            let (w, h) = image::image_dimensions(path)?;
            Ok([w.div_ceil(2), h.div_ceil(2)])
        };
        let drawn_size = drawing
            .map(|job| size(&job.png))
            .transpose()?
            .unwrap_or([0; 2]);
        let built_size = match (studio, region) {
            (Some(_), Some([l, t, r, b])) => [r - l, b - t],
            (Some(shot), None) => size(&staging.join(shot))?,
            (None, _) => [0; 2],
        };
        if drawing.is_some() || studio.is_some() {
            page.size = std::array::from_fn(|i| drawn_size[i].max(built_size[i]));
        }
    }
    if let Some(job) = drawing {
        let relative = Path::new("drawings").join(job.png.file_name().unwrap());
        if cropped {
            crop::keep_picture(&job.png, &out.join(&relative), None, page.size)?;
        } else {
            move_output(&job.png, &out.join(&relative))?;
        }
        page.drawing = Some(relative);
    }
    if let Some(relative) = studio {
        let source = staging.join(relative);
        let target = out.join(relative);
        if cropped {
            crop::keep_picture(&source, &target, region, page.size)?;
        } else {
            move_output(&source, &target)?;
        }
        page.built = Some(relative.to_path_buf());
    }
    Ok(())
}

fn system_icon(id: &str) -> bool {
    id.starts_with("system-icon-")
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
    let selected: Vec<_> = steps
        .iter()
        .filter(|step| {
            !system_icon(&step.id)
                && (options.only.is_match(&step.id) || options.only.is_match(step.reference_stem()))
                && options.themes.iter().any(|theme| step.runs_in(theme, true))
        })
        .collect();
    let mut unregistered = Vec::new();
    for file in fs::read_dir(&dir)? {
        let path = file?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("html") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let theme = if stem.ends_with("-light") {
            "light"
        } else {
            "dark"
        };
        if !system_icon(stem)
            && options.only.is_match(stem)
            && options.themes.contains(&theme)
            && !steps
                .iter()
                .any(|step| step.reference_stem() == stem && step.reference.is_some())
        {
            unregistered.push(Page {
                id: stem.into(),
                theme: theme.into(),
                size: [1440, 900],
                drawing: None,
                built: None,
                took_ms: None,
                differences: vec![],
                notes: vec![],
                not_comparable: vec![
                    "The HTML drawing has no state recipe in studio-tour.json.".into(),
                ],
                drawing_outline: vec![],
            });
        }
    }
    ensure!(
        !selected.is_empty() || !unregistered.is_empty(),
        "--only and --theme matched no drawing states"
    );
    let out = run_dir(&options, "match-")?;
    let staging = tempfile::Builder::new()
        .prefix("replay-")
        .tempdir_in(&out)?;
    let (jobs, references) = browser_jobs(&options, &dir, staging.path(), &selected);
    let (browser, records) = std::thread::scope(|scope| {
        let drawings = scope.spawn(|| measure_drawings(staging.path(), &jobs));
        let records = capture_all(&options, staging.path(), &selected);
        (
            drawings.join().expect("drawing browser worker panicked"),
            records,
        )
    });

    let mut pages = Vec::with_capacity(records.len() + unregistered.len());
    unregistered.sort_by(|a, b| a.id.cmp(&b.id));
    pages.extend(unregistered);
    for mut record in records {
        let mut page = Page::new(&record);
        let reference = record
            .reference
            .expect("a matched step has a drawing state");
        page.not_comparable.extend(reference.gaps.iter().cloned());
        page.notes.extend(
            reference
                .omissions
                .iter()
                .map(|omission| format!("Omitted transient state · {}", omission.reason)),
        );
        page.notes.extend(record.notes.iter().map(|note| {
            format!(
                "Example {} · {}",
                note["stage"].as_str().unwrap_or("setup"),
                note["message"]
                    .as_str()
                    .unwrap_or("An optional example edit was unavailable")
            )
        }));
        page.not_comparable
            .extend(record.errors.iter().map(|error| {
                let phase = error["phase"].as_str().unwrap_or("Studio");
                let method = error["method"].as_str().unwrap_or_default();
                let message = error["message"].as_str().unwrap_or("Capture failed");
                format!("{} · {message}", format!("{phase} {method}").trim_end())
            }));
        page.not_comparable
            .extend(record.pending.iter().map(|item| {
                let name = item
                    .as_str()
                    .map_or_else(|| item.to_string(), str::to_owned);
                format!("Studio was still waiting for {name}")
            }));

        let job = references
            .get(&(record.id, record.theme))
            .map(|reference| &jobs[reference.job]);
        let region = job
            .and_then(|job| job.crop)
            .and_then(DrawingCrop::studio_window)
            .or(reference.studio_window.as_deref())
            .filter(|_| record.file.is_some())
            .and_then(
                |anchor| match crop::window(&record.windows, anchor, record.size) {
                    Ok(region) => Some(region),
                    Err(error) => {
                        page.not_comparable.push(format!("{error:#}"));
                        None
                    }
                },
            );
        if let Some(job) = job {
            page.notes.push(format!(
                "Source · {}",
                job.drawing.file_name().unwrap().to_string_lossy()
            ));
            if page.not_comparable.is_empty() {
                let frames = (|| -> Result<_> {
                    let drawn = read_drawing(job).context("Drawing capture")?;
                    let mut raw = record
                        .paint
                        .take()
                        .context("Studio returned no paint measurements")?;
                    raw.as_object_mut()
                        .context("Studio paint is not an object")?
                        .insert(
                            "state".into(),
                            record.capture_state.take().unwrap_or(Value::Null),
                        );
                    let size = region.map_or(record.size, |region| crop::scope(&mut raw, region));
                    let built = read_frame(raw.clone(), size)?;
                    Ok((drawn, built, raw))
                })();
                match frames {
                    Ok((drawn, built, raw)) => {
                        page.not_comparable
                            .extend(state::mismatches(&drawn, &built));
                        page.not_comparable.extend(state::replay_mismatches(
                            &built,
                            record.expected_level.as_deref(),
                            record.expected_tool.as_deref(),
                        ));
                        if page.not_comparable.is_empty()
                            && record
                                .file
                                .as_ref()
                                .is_none_or(|file| !staging.path().join(file).is_file())
                        {
                            page.not_comparable.push("Studio returned no PNG.".into());
                        }
                        if page.not_comparable.is_empty() {
                            let drawing =
                                Path::new("drawings").join(job.measure.file_name().unwrap());
                            move_output(&job.measure, &out.join(drawing))?;
                            let measurements = out.join("measurements");
                            fs::create_dir_all(&measurements)?;
                            let name = format!("{}-{}.json", record.id, record.theme);
                            serde_json::to_writer(
                                fs::File::create(measurements.join(name))?,
                                &raw,
                            )?;
                            page.drawing_outline
                                .extend(drawn.boxes.iter().map(|b| b.rect));
                            page.drawing_outline
                                .extend(drawn.text.iter().map(|t| t.rect));
                            compare::compare(&mut page, &drawn, &built, true);
                        }
                    }
                    Err(error) => {
                        page.not_comparable.push(format!("{error:#}"));
                        if let Err(browser_error) = &browser {
                            page.not_comparable.push(format!("{browser_error:#}"));
                        }
                    }
                }
            }
        } else if page.not_comparable.is_empty() {
            page.not_comparable.push(format!(
                "Missing {}.html in the drawings directory.",
                record.id
            ));
        }
        keep_pictures(
            &out,
            staging.path(),
            job,
            record.file.as_deref(),
            region,
            &mut page,
        )?;
        apply_acceptances(&mut page, &accepted);
        page.differences.sort_by(|a, b| {
            b.severity
                .total_cmp(&a.severity)
                .then_with(|| a.what.cmp(&b.what))
                .then_with(|| a.key.cmp(&b.key))
        });
        pages.push(page);
    }
    if staging.path().join("browser.log").is_file() {
        move_output(
            &staging.path().join("browser.log"),
            &out.join("browser.log"),
        )?;
    }
    report::write(&out, &pages)?;
    serde_json::to_writer(fs::File::create(out.join("results.json"))?, &pages)?;
    let unpaired = pages
        .iter()
        .filter(|p| !p.not_comparable.is_empty())
        .count();
    let failed = pages
        .iter()
        .filter(|p| p.differences.iter().any(Difference::fails))
        .count();
    println!(
        "{unpaired} not comparable, {failed} over tolerance, {} drawings. {}",
        pages.len(),
        out.join("index.html").display()
    );
    Ok(i32::from(unpaired > 0 || failed > 0))
}

fn move_output(source: &Path, destination: &Path) -> Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(source, destination).with_context(|| format!("keeping {}", destination.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_match_keeps_unscored_crop_pictures_at_their_common_scale() {
        let out = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir_in(out.path()).unwrap();
        let clip = DrawingCrop::Element(super::super::DrawingElement {
            selector: ".dialog".into(),
            index: 0,
            viewport: None,
            studio_window: Some("Dialog".into()),
        });
        let job = BrowserJob {
            drawing: "dialog.html".into(),
            png: staging.path().join("drawing.png"),
            measure: staging.path().join("drawing.json"),
            size: [10, 10],
            theme: "dark",
            crop: Some(&clip),
            omissions: &[],
        };
        let shot = Path::new("built.png");
        image::RgbaImage::new(8, 6).save(&job.png).unwrap();
        image::RgbaImage::new(20, 20)
            .save(staging.path().join(shot))
            .unwrap();
        let step: Step = serde_json::from_value(serde_json::json!({"id":"a","area":"b"})).unwrap();
        let mut page = Page::new(&Record::new(&step, "dark", "", 1));
        page.not_comparable.push("Missing field".into());
        keep_pictures(
            out.path(),
            staging.path(),
            Some(&job),
            Some(shot),
            Some([2, 2, 5, 6]),
            &mut page,
        )
        .unwrap();
        assert_eq!(page.size, [4, 4]);
        for path in [page.drawing.unwrap(), page.built.unwrap()] {
            assert_eq!(
                image::image_dimensions(out.path().join(path)).unwrap(),
                (8, 8)
            );
        }
        assert!(page.differences.is_empty());
    }

    #[test]
    fn studio_match_excludes_system_icon_recipes_and_keeps_other_system_parts() {
        assert!(system_icon("system-icon-settings"));
        assert!(!system_icon("system"));
        assert!(!system_icon("system-typography"));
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
