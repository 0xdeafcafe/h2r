//! `reference.*`: the visual bible's cards (docs/apps/studio/visual-bible.md)
//! as the agent API: `reference.list`, `.read` and `.check` over the
//! committed cards (`content/reference/`, read by `reference_kit`), and
//! `reference.capture`, which runs a card's capture recipes through
//! `view.snapshot` and `shader.preview` and writes the PNGs and the receipt
//! under `<data>/reference/<disc digest>/<id>/`, outside the checkout.
//!
//! The disc digest is a fingerprint of the open source (`disc_digest`), so
//! a card's measures and captures are those of the disc they were made on.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use editor_core::MapSource;
use reference_kit::card::{CaptureRow, Receipt, Row, parse_rows};
use reference_kit::check::{self, Context, Report, Resolver};
use reference_kit::index::{Index, Loaded, load};
use reference_kit::join::join;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use studio_proto::{code, method as m};

use super::view::{self, Gpu, RENDERER};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub(crate) mod page;

const LIST: MethodDef = def(
    m::REFERENCE_LIST,
    "The visual bible's reference cards (content/reference/<faction>/<id>.card.json), filtered, with this machine's view of each: `stale` (its captures were made on another disc or renderer, or its state says so) and `missing` (measured keys with no row, and captures with no picture, under <data>/reference/<disc digest>/<id>/). Rebuilds the index and writes it to <data>/reference/index.json; `index_revision` is SHA-256 over the card files in path order, which a brief pins. A file under the cards' directory that does not read as a card is listed under `unreadable`",
    r#"{"faction?":"human|covenant|forerunner|shared","kind?":"palette|material|assembly|space|application","state?":"draft|captured|measured|proposed|approved|stale|retired","use?":"string (a plan tip the card may be retrieved for)","dir?":"string (the cards' directory, default the checkout's content/reference)"}"#,
    r#"{"cards":"[{id,path,kind,faction,state,stale,missing}]","index_revision":"string","index":"string (the index.json written)","disc":"string|null (this machine's disc digest)","unreadable":"[{path,error}]"}"#,
    r#"{"dir":"$OUT/cards"}"#,
);

const READ: MethodDef = def(
    m::REFERENCE_READ,
    "One card, resolved against this machine: the card as committed, each value with its number put in (a measured or estimated value from this machine's measures.json by its key), each rule printed with its numbers (an absent measure prints its key in angle brackets, an estimate prints with `~`), and what is absent: `missing.measures` (keys with no row) and `missing.captures` (recipes with no picture). A card whose measures are not here still reads",
    r#"{"id":"string","dir?":"string (the cards' directory, default the checkout's content/reference)"}"#,
    r#"{"card":"object (as committed)","path":"string","values":"{key: {source, unit, value, key}}","rules":"[string]","missing":"{measures:[string], captures:[string]}","measures":"boolean (measures.json is here)","receipt":"boolean","stale":"boolean","disc":"string|null","data":"string|null (the card's directory under <data>/reference)","index_revision":"string"}"#,
    r#"{"id":"steel-gate","dir":"$OUT/cards"}"#,
);

const CHECK: MethodDef = def(
    m::REFERENCE_CHECK,
    "The checks over one card or all (source, measured, rules, bindings, evidence, repo, names, stale: docs/apps/studio/visual-bible.md, \"Rules and limits\"). `problems` fail the card. `skipped` is what this machine could not resolve (a tag of a map that is not open, no disc): left out of the verdict, never guessed. With no `id` it also checks the set: an id is its file's stem and unique, and no PNG, measures.json or receipt.json lies under the cards' directory",
    r#"{"id?":"string","dir?":"string (the cards' directory, default the checkout's content/reference)"}"#,
    r#"{"ok":"boolean","checked":"integer","problems":"[{card,check,text}]","skipped":"[{card,check,text}]"}"#,
    r#"{"dir":"$OUT/cards"}"#,
);

const CAPTURE: MethodDef = def(
    m::REFERENCE_CAPTURE,
    "Run a card's capture recipes (view.snapshot and shader.preview, each with its exact params; the recipe's `lighting` is set for the picture and put back) and write the pictures to <data>/reference/<disc digest>/<id>/captures/<capture id>.png and the receipt (disc digest, renderer revision, each capture's params, camera and SHA-256) beside them. The card's local-evidence map must be the open map. A recipe the method cannot run is a `refusal`, not an error; with no renderer the call is NO_GPU. Nothing is written inside a Git checkout",
    r#"{"id":"string","only?":"[string] (capture ids, default all)","dir?":"string (the cards' directory, default the checkout's content/reference)"}"#,
    r#"{"captures":"[{id, png:string|null, sha256:string|null, refusal:string|null}]","receipt":"string","disc":"string","renderer":"string"}"#,
    r#"{"id":"steel-gate","dir":"$OUT/cards"}"#,
);

/// The cards' directory in the checkout the binary was built from.
fn default_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/reference")
}

fn cards(p: &P) -> Result<(PathBuf, Loaded), RpcError> {
    let dir = p.opt_str("dir")?.map_or_else(default_dir, PathBuf::from);
    let loaded = load(&dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    Ok((dir, loaded))
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A fingerprint of the open source, so a card's pictures and numbers say
/// which disc they came from: a disc image is its length with its first and
/// last mebibyte; a folder or loose map is each map's name, length and first
/// two kibibytes (the cache header holds the build). `None` with no source.
pub(super) fn disc_digest(app: &App) -> Option<String> {
    let source = app.source()?;
    let mut h = Sha256::new();
    match source {
        MapSource::Disc(d) => {
            let mut f = std::fs::File::open(d.path()).ok()?;
            let len = f.metadata().ok()?.len();
            h.update(len.to_le_bytes());
            let mut buf = vec![0u8; 1 << 20];
            let head = f.read(&mut buf).ok()?;
            h.update(&buf[..head]);
            f.seek(SeekFrom::Start(len.saturating_sub(1 << 20))).ok()?;
            let tail = f.read(&mut buf).ok()?;
            h.update(&buf[..tail]);
        }
        MapSource::Loose(path) => map_head(&mut h, path)?,
        MapSource::Folder(dir) => {
            let mut maps: Vec<PathBuf> = std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
                .collect();
            maps.sort();
            for map in maps {
                map_head(&mut h, &map)?;
            }
        }
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn map_head(h: &mut Sha256, path: &Path) -> Option<()> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    h.update(path.file_name()?.as_encoded_bytes());
    h.update(len.to_le_bytes());
    let mut buf = vec![0u8; 2048];
    let n = f.read(&mut buf).ok()?;
    h.update(&buf[..n]);
    Some(())
}

/// What this machine holds of one card: `<data>/reference/<disc>/<id>/`.
struct Local {
    dir: Option<PathBuf>,
    rows: Option<Vec<Row>>,
    receipt: Option<Receipt>,
}

fn local(app: &App, disc: Option<&str>, id: &str) -> Result<Local, RpcError> {
    let dir = disc.map(|d| app.data_root().join("reference").join(d).join(id));
    let read = |name: &str| -> Result<Option<String>, RpcError> {
        let Some(dir) = &dir else { return Ok(None) };
        match std::fs::read_to_string(dir.join(name)) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(err(code::FAILED, format!("{}: {e}", dir.join(name).display()))),
        }
    };
    let bad = |name: &str, e: String| {
        err(code::FAILED, format!("{}: {e}", dir.as_deref().unwrap_or(Path::new("")).join(name).display()))
    };
    let rows = read("measures.json")?
        .map(|t| parse_rows(&t).map_err(|e| bad("measures.json", e)))
        .transpose()?;
    let receipt = read("receipt.json")?
        .map(|t| serde_json::from_str::<Receipt>(&t).map_err(|e| bad("receipt.json", e.to_string())))
        .transpose()?;
    Ok(Local { dir, rows, receipt })
}

impl Local {
    /// Capture ids with no picture here.
    fn missing_captures(&self, card: &reference_kit::Card) -> Vec<String> {
        card.captures
            .iter()
            .filter(|c| {
                let has_row = self.receipt.as_ref().is_some_and(|r| r.captures.iter().any(|row| row.id == c.id));
                let has_png = self.dir.as_ref().is_some_and(|d| d.join("captures").join(format!("{}.png", c.id)).is_file());
                !(has_row && has_png)
            })
            .map(|c| c.id.clone())
            .collect()
    }

    fn stale(&self, card: &reference_kit::Card, disc: Option<&str>) -> bool {
        card.state == reference_kit::card::State::Stale
            || self.receipt.as_ref().is_some_and(|r| {
                disc.is_some_and(|d| r.disc != d)
                    || r.renderer != RENDERER
                    || r.captures.iter().any(|c| c.renderer != RENDERER)
            })
    }
}

/// Whether `got` is the `want` filter's value, or there is no filter; a
/// filter that names none of `ids` is INVALID_PARAMS.
fn want(field: &str, want: Option<&str>, ids: &[&str], got: &str) -> Result<bool, RpcError> {
    let Some(w) = want else { return Ok(true) };
    if !ids.contains(&w) {
        return Err(err(code::INVALID_PARAMS, format!("{field}: {}, not {w:?}", ids.join(", "))));
    }
    Ok(got == w)
}

fn list(app: &mut App, p: &P) -> Reply {
    let (_, loaded) = cards(p)?;
    let disc = disc_digest(app);
    let index = Index::build(&loaded);
    let (faction, kind, state, uses) = (p.opt_str("faction")?, p.opt_str("kind")?, p.opt_str("state")?, p.opt_str("use")?);
    let mut rows = Vec::new();
    for lc in &loaded.cards {
        let c = &lc.card;
        let keep = want("faction", faction, &["human", "covenant", "forerunner", "shared"], c.faction.id())?
            && want("kind", kind, &["palette", "material", "assembly", "space", "application"], c.kind.id())?
            && want("state", state, &["draft", "captured", "measured", "proposed", "approved", "stale", "retired"], c.state.id())?
            && uses.is_none_or(|u| c.applies_to.uses.iter().any(|x| x == u));
        if !keep {
            continue;
        }
        let here = local(app, disc.as_deref(), &c.id)?;
        let resolved = join(c, here.rows.as_deref());
        rows.push(json!({
            "id": c.id,
            "path": lc.path,
            "kind": c.kind.id(),
            "faction": c.faction.id(),
            "state": c.state.id(),
            "stale": here.stale(c, disc.as_deref()),
            "missing": resolved.missing.len() + here.missing_captures(c).len(),
        }));
    }
    let written = app.data_root().join("reference").join("index.json");
    if let Some(parent) = written.parent() {
        std::fs::create_dir_all(parent).map_err(|e| err(code::FAILED, format!("{}: {e}", parent.display())))?;
    }
    std::fs::write(&written, index.to_json()).map_err(|e| err(code::FAILED, format!("{}: {e}", written.display())))?;
    Ok(json!({
        "cards": rows,
        "index_revision": index.revision,
        "index": written.display().to_string(),
        "disc": disc,
        "unreadable": index.unreadable,
    }))
}

fn card_of<'a>(loaded: &'a Loaded, p: &P) -> Result<&'a reference_kit::index::LoadedCard, RpcError> {
    let id = p.str("id")?;
    loaded.card(id).ok_or_else(|| {
        let ids: Vec<&str> = loaded.cards.iter().map(|c| c.card.id.as_str()).collect();
        err(code::INVALID_PARAMS, format!("id: no card {id:?} (cards: {})", ids.join(", ")))
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let (_, loaded) = cards(p)?;
    let lc = card_of(&loaded, p)?;
    let c = &lc.card;
    let disc = disc_digest(app);
    let here = local(app, disc.as_deref(), &c.id)?;
    let resolved = join(c, here.rows.as_deref());
    Ok(json!({
        "card": serde_json::to_value(c).map_err(|e| err(code::FAILED, e.to_string()))?,
        "path": lc.path,
        "values": resolved.values,
        "rules": resolved.rules,
        "missing": {"measures": resolved.missing, "captures": here.missing_captures(c)},
        "measures": here.rows.is_some(),
        "receipt": here.receipt.is_some(),
        "stale": here.stale(c, disc.as_deref()),
        "disc": disc,
        "data": here.dir.map(|d| d.display().to_string()),
        "index_revision": loaded.revision(),
    }))
}

/// What resolves on the open map, and the starter materials.
struct OnThisMachine<'a> {
    app: &'a App,
    starters: Vec<String>,
}

impl OnThisMachine<'_> {
    /// Whether the open map is `map` and its tags have read.
    fn has(&self, map: &str, name: &str) -> Option<bool> {
        if self.app.shown_map_name() != Some(map) {
            return None;
        }
        let doc = self.app.shown_tags();
        if doc.tags().is_empty() {
            return None;
        }
        Some(crate::app::tag_api::find_tag(doc, name).is_some())
    }
}

impl Resolver for OnThisMachine<'_> {
    fn starter(&self, name: &str) -> bool {
        self.starters.iter().any(|s| s == name)
    }
    fn shad(&self, map: &str, path: &str) -> Option<bool> {
        self.has(map, &format!("shad:{path}"))
    }
    fn tag(&self, map: &str, tag: &str) -> Option<bool> {
        self.has(map, tag)
    }
}

fn check(app: &mut App, p: &P) -> Reply {
    let (dir, loaded) = cards(p)?;
    let only = p.opt_str("id")?;
    if let Some(id) = only
        && loaded.card(id).is_none()
    {
        return Err(err(code::INVALID_PARAMS, format!("id: no card {id:?}")));
    }
    let starters: Vec<String> = blockout_build::Starter::builtin()
        .map_err(|e| err(code::FAILED, format!("content/blockout/materials.yaml: {e}")))?
        .picks
        .into_keys()
        .collect();
    let disc = disc_digest(app);
    let resolver = OnThisMachine { app, starters };
    let mut report = Report::default();
    let mut checked = 0;
    for lc in loaded.cards.iter().filter(|c| only.is_none_or(|id| c.card.id == id)) {
        let here = local(app, disc.as_deref(), &lc.card.id)?;
        let ctx = Context {
            resolver: &resolver,
            measures: here.rows.as_deref(),
            receipt: here.receipt.as_ref(),
            disc: disc.as_deref(),
            renderer: Some(RENDERER),
        };
        let one = check::check_card(&lc.card, &ctx);
        report.problems.extend(one.problems);
        report.skipped.extend(one.skipped);
        checked += 1;
    }
    if only.is_none() {
        report.problems.extend(check::check_set(&loaded, &dir).problems);
    }
    Ok(json!({
        "ok": report.ok(),
        "checked": checked,
        "problems": report.problems,
        "skipped": report.skipped,
    }))
}

/// The provider: a GPU for the pictures, and the Shader provider whose
/// `shader.preview` a swatch recipe runs.
#[derive(Default)]
pub struct Reference {
    gpu: Option<Result<Gpu, String>>,
    shader: super::shader::Shader,
}

impl Reference {
    fn capture(&mut self, app: &mut App, p: &P) -> Reply {
        let (_, loaded) = cards(p)?;
        let lc = card_of(&loaded, p)?;
        let card = &lc.card;
        let only: Option<Vec<String>> = match p.get("only") {
            None => None,
            Some(v) => Some(
                v.as_array()
                    .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_owned)).collect())
                    .ok_or_else(|| err(code::INVALID_PARAMS, "only: a list of capture ids"))?,
            ),
        };
        if let Some(only) = &only
            && let Some(bad) = only.iter().find(|id| card.capture(id).is_none())
        {
            return Err(err(code::INVALID_PARAMS, format!("only: the card has no capture {bad:?}")));
        }
        let map = card
            .map()
            .ok_or_else(|| err(code::REFUSED, "the card's evidence names no local map to capture"))?;
        super::scenario::open(app)?;
        if app.loaded_map() != Some(map) {
            return Err(err(
                code::NO_DOCUMENT,
                format!("the card is captured on {map}: open it first (doc.open), the open map is {:?}", app.loaded_map()),
            ));
        }
        let disc = disc_digest(app).ok_or_else(|| err(code::NO_DOCUMENT, "no source is open, so there is no disc to digest"))?;
        let root = app.data_root().join("reference").join(&disc).join(&card.id);
        let pictures = root.join("captures");
        super::docs::outside_git(&pictures.join("x.png"))?;
        let Reference { gpu, shader } = self;
        let gpu = match gpu.get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}"))) {
            Ok(g) => g,
            Err(e) => return Err(err(code::NO_GPU, format!("no renderer here: {e}"))),
        };
        // Keep the rows of captures this call does not redo, when they were
        // made on this disc and renderer.
        let receipt_path = root.join("receipt.json");
        let mut rows: Vec<CaptureRow> = std::fs::read_to_string(&receipt_path)
            .ok()
            .and_then(|t| serde_json::from_str::<Receipt>(&t).ok())
            .filter(|r| r.disc == disc && r.renderer == RENDERER)
            .map(|r| r.captures)
            .unwrap_or_default();
        let before = app.lighting.id().to_owned();
        let mut results = Vec::new();
        for cap in card.captures.iter().filter(|c| only.as_ref().is_none_or(|o| o.contains(&c.id))) {
            let png = pictures.join(format!("{}.png", cap.id));
            let mut params = if cap.params.is_object() { cap.params.clone() } else { json!({}) };
            params["out"] = json!(png.display().to_string());
            let lit = match cap.lighting.as_deref() {
                Some(mode) => view::lighting(app, &P(&json!({"mode": mode}))).map(|_| ()),
                None => Ok(()),
            };
            let done = lit.and_then(|()| match cap.method.as_str() {
                m::VIEW_SNAPSHOT => view::snapshot(gpu, app, &P(&params)),
                m::SHADER_PREVIEW => shader
                    .call(app, m::SHADER_PREVIEW, &params)
                    .unwrap_or_else(|| Err(err(code::FAILED, "shader.preview is not answered"))),
                other => Err(err(code::REFUSED, format!("{other} is not a capture method of the reference tool (view.snapshot, shader.preview)"))),
            });
            if cap.lighting.is_some() {
                let _ = view::lighting(app, &P(&json!({"mode": before})));
            }
            rows.retain(|r| r.id != cap.id);
            match done {
                Ok(reply) if reply["path"].as_str().or(reply["png"].as_str()).is_some() => {
                    let path = reply["path"].as_str().or(reply["png"].as_str()).unwrap_or_default();
                    let bytes = std::fs::read(path).map_err(|e| err(code::FAILED, format!("{path}: {e}")))?;
                    let sha = hex(&bytes);
                    let mut recipe = cap.params.clone();
                    if let Some(o) = recipe.as_object_mut() {
                        o.remove("out");
                    }
                    rows.push(CaptureRow {
                        id: cap.id.clone(),
                        method: cap.method.clone(),
                        params: recipe,
                        lighting: cap.lighting.clone(),
                        camera: reply.get("camera").cloned().unwrap_or(Value::Null),
                        renderer: RENDERER.into(),
                        png: format!("captures/{}.png", cap.id),
                        sha256: sha.clone(),
                    });
                    results.push(json!({"id": cap.id, "png": path, "sha256": sha, "refusal": null}));
                }
                Ok(_) => results.push(json!({"id": cap.id, "png": null, "sha256": null, "refusal": "the method drew no picture"})),
                Err(e) => results.push(json!({"id": cap.id, "png": null, "sha256": null, "refusal": e.message})),
            }
        }
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        let receipt = Receipt { disc: disc.clone(), renderer: RENDERER.into(), captures: rows };
        std::fs::create_dir_all(&root).map_err(|e| err(code::FAILED, format!("{}: {e}", root.display())))?;
        let text = serde_json::to_string_pretty(&receipt).map_err(|e| err(code::FAILED, e.to_string()))?;
        std::fs::write(&receipt_path, text + "\n")
            .map_err(|e| err(code::FAILED, format!("{}: {e}", receipt_path.display())))?;
        Ok(json!({
            "captures": results,
            "receipt": receipt_path.display().to_string(),
            "disc": disc,
            "renderer": RENDERER,
        }))
    }
}

impl Provider for Reference {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, READ, CHECK, CAPTURE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::REFERENCE_LIST => list(app, &p),
            m::REFERENCE_READ => read(app, &p),
            m::REFERENCE_CHECK => check(app, &p),
            m::REFERENCE_CAPTURE => self.capture(app, &p),
            _ => return None,
        })
    }
}
