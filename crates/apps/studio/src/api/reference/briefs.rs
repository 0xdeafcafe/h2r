//! Slice 5 of docs/apps/studio/visual-bible.md, briefs: `reference.brief`
//! cuts one (`reference_kit::brief`) and keeps it under
//! `<data>/reference/briefs/<sha256>.brief.json`; [`find_brief`] gives
//! `image.generate` and `ai.generate` the brief a `brief` param names.
//! `reference.sources` searches `content/reference/sources.md`.

use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use reference_kit::brief::{self, Ask, Brief, For};
use reference_kit::card::Faction;
use serde_json::{Value, json};
use studio_proto::code;

use super::measure::invalid;
use super::{cards, default_dir, disc_digest, local};
use crate::App;
use crate::api::{P, Reply, err};

/// Where cut briefs are kept on this machine.
fn briefs_dir(app: &App) -> PathBuf {
    app.data_root().join("reference").join("briefs")
}

fn strings(v: &Value, at: &str) -> Result<Vec<String>, RpcError> {
    v.as_array()
        .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_owned)).collect())
        .ok_or_else(|| invalid(format!("{at}: a list of strings")))
}

fn write(path: &Path, text: &str) -> Result<(), RpcError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(path, text).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))
}

pub(super) fn cut_brief(app: &mut App, p: &P) -> Reply {
    let (dir, loaded) = cards(p)?;
    let revision = loaded.revision();
    let what = p.str("for")?;
    let for_ = For::parse(what).ok_or_else(|| invalid(format!("for: plan, image, material or model, not {what:?}")))?;
    let mut ask = Ask::new(for_);
    if let Some(v) = p.get("cards") {
        ask.cards = Some(strings(v, "cards")?);
    }
    if let Some(f) = p.opt_str("faction")? {
        ask.faction = Some(
            serde_json::from_value::<Faction>(json!(f))
                .map_err(|_| invalid(format!("faction: human, covenant, forerunner or shared, not {f:?}")))?,
        );
    }
    if let Some(b) = p.opt_usize("budget")? {
        if !(1..=brief::BUDGET_MAX).contains(&b) {
            return Err(invalid(format!("budget: 1 to {} characters, not {b}", brief::BUDGET_MAX)));
        }
        ask.budget = b;
    }
    ask.allow_proposed = p.bool("allow_proposed")?;
    if let Some(v) = p.get("articles") {
        ask.articles = super::encyclopedia::looks(&dir, &strings(v, "articles")?);
    }
    if let Some(v) = p.get("plan") {
        let plan = plan_gen::Plan::from_json(v).map_err(|e| invalid(e.to_string()))?;
        plan.check_references().map_err(|e| invalid(e.to_string()))?;
        let mut uses: Vec<String> = plan.marks().map(|(_, mk)| mk.tip.clone()).collect();
        uses.sort();
        uses.dedup();
        ask.uses = uses;
        if let Some(r) = &plan.references {
            if r.index != revision {
                return Err(err(
                    code::REFUSED,
                    format!("the plan pins index {} but the cards are at {revision}: cut the brief again and set the plan", r.index),
                ));
            }
            if ask.cards.is_none() {
                ask.cards = Some(r.cards.clone());
            }
        }
    }
    if let Some(pin) = p.opt_str("index")?
        && pin != revision
    {
        return Err(err(code::REFUSED, format!("index {pin} is pinned but the cards are at {revision}")));
    }
    let freeze = match p.opt_str("freeze")? {
        None => None,
        Some(name) => {
            let ok = !name.is_empty()
                && name.len() <= 64
                && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !ok {
                return Err(invalid(format!("freeze: a lowercase name of letters, digits and dashes, not {name:?}")));
            }
            Some(dir.join("briefs").join(format!("{name}.brief.json")))
        }
    };
    let disc = disc_digest(app);
    let here: &App = app;
    let rows = |id: &str| local(here, disc.as_deref(), id).ok().and_then(|l| l.rows);
    let cut = brief::cut(&loaded, &rows, &ask);
    let text = cut.to_json();
    let kept = briefs_dir(app).join(format!("{}.brief.json", cut.sha256));
    write(&kept, &text)?;
    if let Some(path) = &freeze {
        write(path, &text)?;
    }
    let mut out = serde_json::to_value(&cut).map_err(|e| err(code::FAILED, e.to_string()))?;
    out["path"] = json!(kept.display().to_string());
    out["frozen"] = json!(freeze.map(|p| p.display().to_string()));
    Ok(out)
}

/// The brief `sha256` names: one `reference.brief` cut on this machine
/// (`<data>/reference/briefs/`), or a frozen one of the checkout
/// (`content/reference/briefs/`). INVALID_PARAMS when there is none, or
/// its file no longer matches its digest.
pub(crate) fn find_brief(app: &App, sha256: &str) -> Result<Brief, RpcError> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid(format!("brief: the sha256 reference.brief answered, not {sha256:?}")));
    }
    let own = briefs_dir(app).join(format!("{sha256}.brief.json"));
    if let Ok(text) = std::fs::read_to_string(&own) {
        return Brief::parse(&text)
            .ok()
            .filter(|b| b.sha256 == sha256)
            .ok_or_else(|| invalid(format!("brief {sha256}: {} does not match its digest", own.display())));
    }
    let mut frozen: Vec<PathBuf> = std::fs::read_dir(default_dir().join("briefs"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".brief.json")))
        .collect();
    frozen.sort();
    frozen
        .iter()
        .filter_map(|f| Brief::parse(&std::fs::read_to_string(f).ok()?).ok())
        .find(|b| b.sha256 == sha256)
        .ok_or_else(|| invalid(format!("brief: no brief {sha256} here; reference.brief cuts one")))
}

/// The briefs a picture is steered by (`image` and `material`), cut on this
/// machine or frozen in the checkout, newest cut first, each once.
pub(crate) fn picture_briefs(app: &App) -> Vec<Brief> {
    let read = |dir: PathBuf| -> Vec<(std::time::SystemTime, Brief)> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|n| n.ends_with(".brief.json")))
            .filter_map(|e| {
                let at = e.metadata().ok()?.modified().ok()?;
                Some((at, Brief::parse(&std::fs::read_to_string(e.path()).ok()?).ok()?))
            })
            .collect()
    };
    let mut all = read(briefs_dir(app));
    all.extend(read(default_dir().join("briefs")));
    all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut out: Vec<Brief> = Vec::new();
    for (_, b) in all {
        if matches!(b.for_, For::Image | For::Material) && !out.iter().any(|o| o.sha256 == b.sha256) {
            out.push(b);
        }
    }
    out
}

/// Whether `path` lies under this machine's reference data, where the
/// retail captures are.
pub(crate) fn is_reference_data(app: &App, path: &Path) -> bool {
    let root = app.data_root().join("reference");
    let abs = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    path.starts_with(&root) || abs(path).starts_with(abs(&root))
}

pub(super) fn sources(p: &P) -> Reply {
    let file = p.opt_str("file")?.map_or_else(|| default_dir().join("sources.md"), PathBuf::from);
    let text = std::fs::read_to_string(&file).map_err(|e| err(code::FAILED, format!("{}: {e}", file.display())))?;
    let found = reference_kit::sources::search(&text, p.opt_str("query")?.unwrap_or(""));
    Ok(json!({
        "file": file.display().to_string(),
        "total": found.len(),
        "sources": found,
    }))
}
