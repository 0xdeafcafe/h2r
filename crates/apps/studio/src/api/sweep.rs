//! `check.sweep`: one content check over many items, run as a job, with
//! a picture or a named failure per item and a contact sheet of them all
//! (docs/apps/studio/agent-api/agent-api-sweep.md).
//!
//! A kind is a row of [`KINDS`]: what its subject is, what it sweeps
//! over by default, its views and the failures it names, and two
//! functions: [`Kind::items`] lists the items (and checks the subject),
//! [`Kind::draw`] draws one item in one view through the API's own
//! methods (`model.render`, ...), so a sweep's picture is the one a single
//! call gives. Adding a kind is one row and its two functions.
//!
//! The runner lives on the [`Api`]: Studio draws on its own thread with
//! its one renderer, so a sweep advances `workers` items each turn of the
//! window's or `--serve`'s loop ([`Api::step_sweeps`]) and while a
//! `check.sweep.result` call waits. Pictures and the sheet go under the
//! cache directory's `studio/sweep/` (or `out`), never into a Git checkout.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agent_proto::RpcError;
use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};

use super::{Api, P, Reply, err};
use crate::App;

mod held_weapons;

#[cfg(test)]
pub(crate) mod tests;

/// The tiers a sweep runs at. `draft`: Studio's own renderer, no game.
pub const TIERS: &[&str] = &["draft"];

/// The longest `check.sweep.result` waits, in milliseconds.
const MAX_WAIT_MS: u64 = 600_000;
/// The most items a turn of the loop draws.
const MAX_WORKERS: usize = 16;
/// Sweeps kept; the oldest finished ones are dropped past this.
const KEEP: usize = 32;
/// Contact sheet columns.
const COLUMNS: usize = 6;

/// What a sweep goes over, as its kind's [`Kind::items`] gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// What the row says (a tag's name).
    pub name: String,
    /// What the kind's method is called with (a `0x...` tag id).
    pub tag: String,
    /// The tag's group, when known.
    pub group: Option<String>,
}

/// One sweep's request, as its kind's functions read it.
pub struct Plan {
    /// As the call gave it.
    pub subject: String,
    /// The subject resolved by [`Kind::items`] (a `0x...` tag id).
    pub subject_tag: Option<String>,
    /// `over`, as given.
    pub over: Option<Value>,
    /// `map` and `pogo`, passed to every method that reads a map.
    pub map: Map<String, Value>,
    /// `size`, passed to every render.
    pub size: Option<Value>,
}

impl Plan {
    /// `params` with the plan's `map` and `pogo`.
    pub fn with_map(&self, mut params: Value) -> Value {
        for (k, v) in &self.map {
            params[k] = v.clone();
        }
        params
    }
}

/// One drawn view of an item.
pub struct Drawn {
    pub path: PathBuf,
    pub notes: Vec<String>,
}

/// Why a view of an item was not drawn: a failure name the kind lists,
/// and the message.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub failure: String,
    pub why: String,
}

impl Failed {
    pub fn new(failure: &str, why: impl Into<String>) -> Self {
        Failed {
            failure: failure.to_owned(),
            why: why.into(),
        }
    }

    /// A method's refusal as a failure: its `data.reason`, else a name
    /// for its code (`no_gpu`, `failed`).
    pub fn of(e: RpcError) -> Self {
        let reason = e
            .data
            .as_ref()
            .and_then(|d| d.get("reason"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let failure = reason.unwrap_or_else(|| {
            match e.code {
                code::NO_GPU => "no_gpu",
                code::INVALID_PARAMS => "invalid",
                _ => "failed",
            }
            .to_owned()
        });
        let why = match e.data.as_ref().and_then(|d| d.get("label")).and_then(Value::as_str) {
            Some(label) if !e.message.contains(label) => format!("{} ({label})", e.message),
            _ => e.message,
        };
        Failed { failure, why }
    }
}

/// Lists a sweep's items, checking its subject (an error refuses the
/// call; no job starts).
pub type ItemsFn = fn(&mut Api, &mut App, &mut Plan) -> Result<Vec<Item>, RpcError>;
/// Draws `item` in `view` to the PNG `out`.
pub type DrawFn = fn(&mut Api, &mut App, &Plan, &Item, &str, &Path) -> Result<Drawn, Failed>;

/// One kind of sweep.
pub struct Kind {
    pub name: &'static str,
    pub summary: &'static str,
    /// What `subject` names.
    pub subject: &'static str,
    /// What the sweep goes over when `over` is left out, and what `over`
    /// may be.
    pub over: &'static str,
    pub views: &'static [&'static str],
    pub default_views: &'static [&'static str],
    /// The failure names a row can carry, besides the runner's own
    /// (`no_gpu`, `failed`, `invalid`).
    pub failures: &'static [&'static str],
    pub items: ItemsFn,
    pub draw: DrawFn,
}

/// Every kind. One row each.
pub const KINDS: &[Kind] = &[held_weapons::KIND];

/// The failures any kind's row can carry.
pub const RUNNER_FAILURES: &[&str] = &["no_gpu", "failed", "invalid"];

/// The API's sweeps, oldest first.
#[derive(Default)]
pub struct Sweeps {
    next: u64,
    jobs: Vec<Sweep>,
}

struct Sweep {
    id: u64,
    kind: &'static Kind,
    plan: Plan,
    items: Vec<Item>,
    views: Vec<String>,
    workers: usize,
    dir: PathBuf,
    rows: Vec<Value>,
    started: Instant,
    took: Option<Duration>,
    sheet: Option<Result<PathBuf, String>>,
}

impl Sweep {
    fn done(&self) -> bool {
        self.rows.len() == self.items.len()
    }

    fn result(&self) -> Value {
        let ok = self.rows.iter().filter(|r| r["ok"] == true).count();
        let took = self.took.unwrap_or_else(|| self.started.elapsed());
        let mut v = json!({
            "id": self.id,
            "kind": self.kind.name,
            "subject": self.plan.subject,
            "done": self.done(),
            "total": self.items.len(),
            "drawn": self.rows.len(),
            "ok": ok,
            "failed": self.rows.len() - ok,
            "views": self.views,
            "dir": self.dir.display().to_string(),
            "rows": self.rows,
            "sheet": Value::Null,
            "took_ms": took.as_millis() as u64,
        });
        match &self.sheet {
            Some(Ok(p)) => v["sheet"] = json!(p.display().to_string()),
            Some(Err(why)) => v["sheet_error"] = json!(why),
            None => {}
        }
        v
    }
}

/// `check.sweep`, `check.sweep.result` and `check.sweep.kinds`.
pub fn call(api: &mut Api, app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::CHECK_SWEEP => start(api, app, p),
        m::CHECK_SWEEP_RESULT => result(api, app, p),
        m::CHECK_SWEEP_KINDS => Ok(kinds()),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn kinds() -> Value {
    json!({
        "tiers": TIERS,
        "runner_failures": RUNNER_FAILURES,
        "kinds": KINDS.iter().map(|k| json!({
            "kind": k.name,
            "summary": k.summary,
            "subject": k.subject,
            "over": k.over,
            "views": k.views,
            "default_views": k.default_views,
            "failures": k.failures,
        })).collect::<Vec<_>>(),
    })
}

fn kind(name: &str) -> Result<&'static Kind, RpcError> {
    KINDS.iter().find(|k| k.name == name).ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            format!(
                "kind: {} (check.sweep.kinds), not {name:?}",
                KINDS.iter().map(|k| k.name).collect::<Vec<_>>().join(", ")
            ),
        )
    })
}

/// The last part of a tag name, safe in a file name.
pub fn stem(name: &str) -> String {
    let last = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let s: String = last
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if s.is_empty() { "item".to_owned() } else { s }
}

fn start(api: &mut Api, app: &mut App, p: &P) -> Reply {
    let kind = kind(p.str("kind")?)?;
    let tier = p.str("tier")?;
    if !TIERS.contains(&tier) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("tier: {} (the game tier is planned), not {tier:?}", TIERS.join(", ")),
        ));
    }
    let views: Vec<String> = match p.get("views") {
        None => kind.default_views.iter().map(|v| (*v).to_owned()).collect(),
        Some(v) => {
            let list: Option<Vec<String>> = v.as_array().and_then(|a| {
                a.iter()
                    .map(|x| x.as_str().map(str::to_owned))
                    .collect::<Option<Vec<String>>>()
            });
            match list {
                Some(l) if !l.is_empty() && l.iter().all(|x| kind.views.contains(&x.as_str())) => l,
                _ => {
                    return Err(err(
                        code::INVALID_PARAMS,
                        format!("views: a list of {} for {}, not {v}", kind.views.join(", "), kind.name),
                    ));
                }
            }
        }
    };
    let workers = p.opt_usize("workers")?.unwrap_or(1);
    if !(1..=MAX_WORKERS).contains(&workers) {
        return Err(err(code::INVALID_PARAMS, format!("workers: 1 to {MAX_WORKERS}")));
    }
    if let Some(over) = p.get("over")
        && !(over.is_string() || over.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
    {
        return Err(err(code::INVALID_PARAMS, format!("over: a group or a list of tags, not {over}")));
    }
    if p.has("size") {
        super::models::size(p)?;
    }
    let mut map = Map::new();
    for key in ["map", "pogo"] {
        if let Some(v) = p.get(key) {
            map.insert(key.to_owned(), v.clone());
        }
    }
    let subject = p.str("subject")?.to_owned();
    let mut plan = Plan {
        subject: subject.clone(),
        subject_tag: None,
        over: p.get("over").cloned(),
        map,
        size: p.get("size").cloned(),
    };
    let id = api.sweeps.next + 1;
    let dir = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            studio_proto::output_dir()
                .join("sweep")
                .join(format!("{}-{}-{secs}-{id}", kind.name, stem(&subject)))
        }
    };
    super::docs::outside_git(&dir.join("sheet.png"))?;
    let items = (kind.items)(api, app, &mut plan)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    api.sweeps.next = id;
    let total = items.len();
    let mut sweep = Sweep {
        id,
        kind,
        plan,
        items,
        views,
        workers,
        dir: dir.clone(),
        rows: Vec::new(),
        started: Instant::now(),
        took: None,
        sheet: None,
    };
    if total == 0 {
        finish(&mut sweep);
    }
    let jobs = &mut api.sweeps.jobs;
    jobs.push(sweep);
    while jobs.len() > KEEP {
        match jobs.iter().position(Sweep::done) {
            Some(i) => {
                jobs.remove(i);
            }
            None => break,
        }
    }
    Ok(json!({"id": id, "total": total, "dir": dir.display().to_string()}))
}

fn result(api: &mut Api, app: &mut App, p: &P) -> Reply {
    let id = p.u64("id")?;
    let wait = p.opt_u64("wait_ms")?.unwrap_or(0).min(MAX_WAIT_MS);
    let deadline = Instant::now() + Duration::from_millis(wait);
    let at = |api: &Api| api.sweeps.jobs.iter().position(|s| s.id == id);
    let Some(mut i) = at(api) else {
        return Err(err(code::REFUSED, format!("no sweep {id} in this Studio session")));
    };
    while !api.sweeps.jobs[i].done() && Instant::now() < deadline {
        let mut sweep = api.sweeps.jobs.remove(i);
        step(api, app, &mut sweep, 1);
        api.sweeps.jobs.insert(i, sweep);
        i = at(api).expect("put back");
    }
    Ok(api.sweeps.jobs[i].result())
}

/// Draws up to `n` items of `sweep`, and its sheet once the last is in.
fn step(api: &mut Api, app: &mut App, sweep: &mut Sweep, n: usize) {
    for _ in 0..n {
        let Some(item) = sweep.items.get(sweep.rows.len()).cloned() else {
            break;
        };
        let index = sweep.rows.len();
        let mut images = Vec::new();
        let mut notes = Vec::new();
        let mut failure: Option<Failed> = None;
        for view in &sweep.views {
            let out = sweep
                .dir
                .join(format!("{index:03}_{}_{view}.png", stem(&item.name)));
            match (sweep.kind.draw)(api, app, &sweep.plan, &item, view, &out) {
                Ok(d) => {
                    images.push(json!({"view": view, "path": d.path.display().to_string()}));
                    notes.extend(d.notes);
                }
                Err(f) => {
                    failure.get_or_insert(f);
                }
            }
        }
        let mut row = json!({
            "item": item.name,
            "tag": item.tag,
            "ok": failure.is_none(),
            "images": images,
            "notes": notes,
        });
        if let Some(f) = failure {
            row["failure"] = json!(f.failure);
            row["why"] = json!(f.why);
        }
        sweep.rows.push(row);
    }
    if sweep.done() && sweep.took.is_none() {
        finish(sweep);
    }
}

/// The time taken and the contact sheet.
fn finish(sweep: &mut Sweep) {
    sweep.took = Some(sweep.started.elapsed());
    if sweep.rows.is_empty() {
        return;
    }
    let out = sweep.dir.join("sheet.png");
    sweep.sheet = Some(sheet(sweep, &out).map(|()| out));
}

/// One cell per item and view: the picture, or a dark red box with the
/// failure's name.
fn sheet(sweep: &Sweep, out: &Path) -> Result<(), String> {
    use crate::app::ui_screens::gallery::{Cell, THUMB, contact_sheet, shrink};
    use boot::ui_kit::preview::Canvas;

    let mut canvases: Vec<(String, Canvas)> = Vec::new();
    for row in &sweep.rows {
        let name = stem(row["item"].as_str().unwrap_or("item"));
        for view in &sweep.views {
            let label = if sweep.views.len() > 1 {
                format!("{name} {view}")
            } else {
                name.clone()
            };
            let path = row["images"]
                .as_array()
                .and_then(|a| a.iter().find(|i| i["view"] == view.as_str()))
                .and_then(|i| i["path"].as_str());
            let picture = path.map(|p| super::stage_checks::Picture::read(Path::new(p)));
            let canvas = match picture {
                Some(Ok(pic)) => shrink(Canvas {
                    width: pic.w,
                    height: pic.h,
                    rgba: pic.rgba,
                }),
                other => {
                    let failure = match other {
                        Some(Err(_)) => "unreadable",
                        _ => row["failure"].as_str().unwrap_or("not drawn"),
                    };
                    let mut c = Canvas::new(THUMB[0], THUMB[1], [70, 30, 30, 255]);
                    c.label(failure, 8, THUMB[1] / 2 - 4, [255, 170, 160]);
                    c
                }
            };
            canvases.push((label, canvas));
        }
    }
    let cells: Vec<Cell> = canvases
        .iter()
        .map(|(label, canvas)| Cell {
            label: label.clone(),
            findings: 0,
            canvas: Some(canvas),
        })
        .collect();
    let (canvas, _) = contact_sheet(&cells, COLUMNS);
    canvas.write_png(out).map_err(|e| format!("{}: {e}", out.display()))
}

impl Api {
    /// A sweep has items left to draw: the window draws at full rate
    /// until it is done.
    pub fn sweeping(&self) -> bool {
        self.sweeps.jobs.iter().any(|s| !s.done())
    }

    /// Advances the oldest running sweep by its `workers` items: run
    /// between frames by the window and each turn by `--serve`
    /// ([`Api::settle_waits`]).
    pub fn step_sweeps(&mut self, app: &mut App) {
        let Some(i) = self.sweeps.jobs.iter().position(|s| !s.done()) else {
            return;
        };
        let mut sweep = self.sweeps.jobs.remove(i);
        let n = sweep.workers;
        step(self, app, &mut sweep, n);
        self.sweeps.jobs.insert(i, sweep);
    }
}
