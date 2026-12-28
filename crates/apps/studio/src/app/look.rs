//! Chosen concept to look, the App's side of the "Material look" slice
//! (docs/apps/studio/concepts.md, "Flow 3", "Ownership and Accept"): the
//! accepted key read back from the package, the drafts and proposals the
//! socket's `look.*` stage and read (`api::look`), and the owner's outline
//! confirmations and Accept, which only the window gives ([`LookAction`], the
//! History's Accept on a `look_proposal` item).
//!
//! | Step | What it does | Writes |
//! |---|---|---|
//! | Key | Reads `concepts/chosen.yaml`, the set's `set.yaml`, its passes and the key painting, each against its digest; draws the passes again from the pinned camera and refuses when they differ from the stored ones (the geometry changed) | nothing |
//! | Measure, suggest | Qualifies each region (`look::region`), pools the qualified samples by role and ranks the fitting starter picks against their swatches; measures the key's sun and fill under the document's current lights (`look::light`) | nothing |
//! | Draft | Checks each row of a staged look against the measured key and keeps it | nothing |
//! | Generate | Plans the typed patch with the last receipt (hand edits kept): the materials, then the mood's sun and fill (`patch::with_mood`); build-checks the candidate, draws before and after previews, each under its own lights, and each region's outline overlay | the previews in the cache |
//! | Confirm | The owner confirms each measured outline | nothing |
//! | Accept | Rechecks the proposal's revision, every file's digest and the confirmations, then writes `look.yaml`, `look.receipt.json` and the patched `blockout.yaml` as one block-out undo step (`Blockout::commit_with`) | `sources/<map>/look.yaml`, `look.receipt.json`, `blockout.yaml` |
//!
//! Swatches come from the disc's shaders (`scenario_edit::scene::shader_looks`
//! on the base map, else each set's map), read once per base; a pick with
//! no shader there has no swatch and is skipped in ranking. Tests set them
//! with [`LookBench::set_swatches`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_proto::RpcError;
use blockout_build::{Built, Document, Starter};
use serde_json::{Value, json};
use studio_proto::code;

use super::App;
use crate::api::err;
use crate::concepts::passes::{self, Eye, Passes};
use crate::concepts::{self as c};
use crate::look::colour::{Swatch, Swatches};
use crate::look::patch::{self, Plan, Receipt};
use crate::look::light::LightReport;
use crate::look::{self, Evidence, Inputs, LookDoc, ManualSpec, Measured, Row};

/// Drafts and proposals kept in memory.
pub const KEEP: usize = 16;

/// The accepted key concept, read back from the package and checked.
pub struct Key {
    pub map: String,
    pub set: String,
    /// `eye/<sample>`.
    pub key: String,
    pub doc: Document,
    pub built: Built,
    pub eye: Eye,
    pub passes: Passes,
    pub painting: Vec<u8>,
    pub pw: u32,
    pub ph: u32,
    pub painting_path: PathBuf,
    /// The digests every row resolves against: the set file, the passes and
    /// the painting.
    pub pinned: BTreeMap<String, String>,
}

impl Key {
    pub fn inputs(&self) -> Inputs<'_> {
        Inputs {
            doc: &self.doc,
            built: &self.built,
            eye: &self.eye,
            passes: &self.passes,
            painting: &self.painting,
            pw: self.pw,
            ph: self.ph,
        }
    }

    fn json(&self) -> Value {
        json!({
            "map": self.map,
            "set": self.set,
            "key": self.key,
            "view": {"name": c::VIEW, "camera": self.eye.json(), "renderer": passes::RECIPE},
            "painting": {"path": self.painting_path.display().to_string(), "sha256": self.pinned["painting"], "size": [self.pw, self.ph]},
            "pinned": self.pinned,
        })
    }
}

/// A staged look.
#[derive(Clone, Debug)]
pub struct Draft {
    pub id: u64,
    pub map: String,
    pub set: String,
    pub look: LookDoc,
    pub digest: String,
    pinned: BTreeMap<String, String>,
}

/// A proposal: the exact patch over the pinned source, waiting for the
/// owner.
#[derive(Clone, Debug)]
pub struct Proposal {
    pub id: String,
    pub draft: u64,
    pub map: String,
    pub set: String,
    pub plan: Plan,
    /// The whole document's revision the patch was planned on.
    revision: String,
    pinned: BTreeMap<String, String>,
    /// Each file Accept writes beside the document, the digest it holds now
    /// (`None`: absent) and its bytes after.
    files: Vec<(PathBuf, Option<String>, Vec<u8>)>,
    blockout: (PathBuf, Option<String>),
    /// The regions whose outline the owner confirms before Accept.
    pub confirm: Vec<String>,
    pub confirmed: BTreeSet<String>,
    /// Each region's outline overlay, by slot.
    pub outlines: BTreeMap<String, PathBuf>,
    pub before: PathBuf,
    pub after: PathBuf,
    pub painting: PathBuf,
    report: Value,
    pub receipt: Option<Value>,
    pub discarded: bool,
}

impl Proposal {
    pub fn state(&self) -> &'static str {
        if self.receipt.is_some() {
            "accepted"
        } else if self.discarded {
            "discarded"
        } else {
            "ready"
        }
    }

    /// The slots still to confirm.
    pub fn unconfirmed(&self) -> Vec<&str> {
        self.confirm.iter().filter(|s| !self.confirmed.contains(*s)).map(String::as_str).collect()
    }

    pub fn json(&self) -> Value {
        let mut v = self.report.clone();
        v["state"] = json!(self.state());
        v["confirmed"] = json!(self.confirmed);
        v["unconfirmed"] = json!(self.unconfirmed());
        v["receipt"] = self.receipt.clone().unwrap_or(Value::Null);
        v
    }
}

/// The look bench's state.
#[derive(Default)]
pub struct LookBench {
    given: Option<Arc<Swatches>>,
    disc: Option<(String, Arc<Swatches>)>,
    drafts: Vec<Draft>,
    proposals: Vec<Proposal>,
    next: u64,
}

impl LookBench {
    /// Ranks against `swatches` instead of the disc's (tests, or an owner's
    /// measured set).
    pub fn set_swatches(&mut self, swatches: Swatches) {
        self.given = Some(Arc::new(swatches));
    }

    pub fn proposal(&self, id: &str) -> Option<&Proposal> {
        self.proposals.iter().find(|p| p.id == id)
    }

    fn proposal_mut(&mut self, id: &str) -> Option<&mut Proposal> {
        self.proposals.iter_mut().find(|p| p.id == id)
    }

    pub fn draft(&self, id: u64) -> Option<&Draft> {
        self.drafts.iter().find(|d| d.id == id)
    }
}

/// One owner command of the look bench: only the window gives these.
#[derive(Clone, Debug, PartialEq)]
pub enum LookAction {
    /// Confirm (or withdraw) a measured region's outline (`brush/role`).
    Confirm { proposal: String, slot: String, on: bool },
    /// Publish the proposal into the package.
    Accept { proposal: String },
    /// Drop the proposal.
    Discard { proposal: String },
}

fn refused(e: impl Into<String>) -> RpcError {
    err(code::REFUSED, e)
}

fn tagged(e: impl Into<String>, tag: &str) -> RpcError {
    let mut r = refused(e);
    r.data = Some(json!({"error": tag}));
    r
}

fn vec3(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array().filter(|a| a.len() == 3)?;
    Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32])
}

/// The pinned camera of a set's record.
fn eye_of(camera: &Value) -> Result<Eye, String> {
    let bad = || "set.yaml: view.camera is not a perspective eye view".to_owned();
    let eye = vec3(&camera["eye"]).ok_or_else(bad)?;
    let forward = vec3(&camera["forward"]).ok_or_else(bad)?;
    let fov = camera["fov"].as_f64().ok_or_else(bad)? as f32;
    let width = camera["width"].as_u64().ok_or_else(bad)? as u32;
    let height = camera["height"].as_u64().ok_or_else(bad)? as u32;
    // Checked as a view, then used exactly as written: the passes must draw
    // the same pixels they did.
    let mut e = Eye::new(eye, forward, fov, width, height)?;
    e.forward = forward;
    if let Some(n) = camera["near"].as_f64() {
        e.near = n as f32;
    }
    if let Some(f) = camera["far"].as_f64() {
        e.far = f as f32;
    }
    Ok(e)
}

fn sha_of(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| c::sha256_hex(&b))
}

fn png(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    bitmap_edit::encode_png(w, h, rgba).map_err(|e| e.to_string())
}

/// Swatches of the starter picks read from the disc: the base map's shader
/// first, else the one of the map the pick's set was made from.
fn disc_swatches(app: &App, base: &str, starter: &Starter) -> Swatches {
    let sources = crate::viewport::blockout_textured::Sources::of(app, base);
    let mut out = Swatches::new();
    for (set, names) in &starter.sets {
        let mut want: Vec<(String, String)> = names
            .iter()
            .filter_map(|n| Some((format!("starter/{n}"), starter.picks.get(n)?.clone()?)))
            .collect();
        let maps = [Some(base.to_owned()), starter.maps.get(set).cloned()];
        for map in maps.into_iter().flatten() {
            if want.is_empty() {
                break;
            }
            let Some((_, source)) = sources.maps.iter().find(|(n, _)| n.eq_ignore_ascii_case(&map)) else { continue };
            let paths: Vec<String> = want.iter().map(|(_, p)| p.clone()).collect();
            let Ok((scene, looks)) = scenario_edit::scene::shader_looks(source, &paths) else { continue };
            let mut left = Vec::new();
            for ((name, path), found) in want.into_iter().zip(looks) {
                match found.and_then(|(l, _)| l.texture).and_then(|t| scene.textures.get(t)) {
                    Some(img) => {
                        out.insert(name, Swatch::of_rgba(&img.rgba, format!("{map}:{path}")));
                    }
                    None => left.push((name, path)),
                }
            }
            want = left;
        }
    }
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `<pkg>/sources/<map>` of the followed block-out.
    fn look_sources(&self) -> Option<PathBuf> {
        self.blockout.path().and_then(Path::parent).map(Path::to_path_buf)
    }

    fn look_cache(&self) -> PathBuf {
        self.concepts.root().join("look")
    }

    /// The swatches ranking uses: those given, else the disc's for `base`.
    fn look_swatches(&mut self, base: &str) -> (Arc<Swatches>, &'static str) {
        if let Some(s) = &self.look.given {
            return (Arc::clone(s), "given");
        }
        if let Some((b, s)) = &self.look.disc
            && b == base
        {
            return (Arc::clone(s), "disc");
        }
        let s = Arc::new(Starter::builtin().map(|st| disc_swatches(self, base, &st)).unwrap_or_default());
        self.look.disc = Some((base.to_owned(), Arc::clone(&s)));
        (s, "disc")
    }

    /// The accepted key of `map`'s chosen set (`set`, when given, must be
    /// it), every file checked against its digest and the passes drawn
    /// again from the pinned camera.
    pub fn look_key(&mut self, map: Option<&str>, set: Option<&str>) -> Result<Key, RpcError> {
        self.blockout_follow(map)?;
        let doc = self.blockout.doc().cloned().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let map = self.blockout.map().unwrap_or_default().to_owned();
        let sources = self.look_sources().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let dir = sources.join(c::DIR);
        let read_json = |path: &Path| -> Result<(Value, String), RpcError> {
            let bytes = std::fs::read(path).map_err(|_| tagged(format!("{} is missing", path.display()), "look.no_key"))?;
            let v = serde_json::from_slice(&bytes).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
            Ok((v, c::sha256_hex(&bytes)))
        };
        let (chosen, _) = read_json(&dir.join(c::CHOSEN)).map_err(|_| {
            tagged(
                format!("{map} has no accepted key concept: a look starts from the key the owner chose and accepted (concepts/{})", c::CHOSEN),
                "look.no_key",
            )
        })?;
        let chosen_set = chosen["set"].as_str().unwrap_or_default().to_owned();
        let key = chosen["key"].as_str().unwrap_or_default().to_owned();
        if key.is_empty() || !c::request_id_ok(&chosen_set) {
            return Err(tagged(format!("{map}'s concepts/{} names no key: Accept a set with a key first", c::CHOSEN), "look.no_key"));
        }
        if let Some(s) = set
            && s != chosen_set
        {
            return Err(tagged(
                format!("set {s} is not the chosen set: a look starts from the accepted key ({chosen_set}, {key})"),
                "look.no_key",
            ));
        }
        let (view, sample) = key.split_once('/').unwrap_or_default();
        if view != c::VIEW {
            return Err(refused(format!("the key {key} is not of the eye view, the one view this slice measures")));
        }
        let set_dir = dir.join(&chosen_set);
        let (rec, set_sha) = read_json(&set_dir.join(c::SET_FILE))?;
        let file = |rel: &str, sha: &str| -> Result<(PathBuf, Vec<u8>), RpcError> {
            let path = set_dir.join(rel);
            let bytes = std::fs::read(&path).map_err(|_| refused(format!("{} is missing: the set's files are not all there", path.display())))?;
            if c::sha256_hex(&bytes) != sha {
                return Err(refused(format!("{} does not hold the digest set.yaml pins: it changed since Accept", path.display())));
            }
            Ok((path, bytes))
        };
        let pass = |k: &str| -> Result<(PathBuf, Vec<u8>), RpcError> {
            let p = &rec["view"]["passes"][k];
            file(p["path"].as_str().unwrap_or_default(), p["sha256"].as_str().unwrap_or_default())
        };
        let (_, clay_png) = pass("clay")?;
        let (_, id_png) = pass("id")?;
        let (_, legend) = pass("legend")?;
        let entry = rec["samples"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["sample"].as_str() == Some(sample))
            .ok_or_else(|| refused(format!("set {chosen_set} keeps no painting {sample}")))?;
        let (painting_path, painting_png) = file(entry["path"].as_str().unwrap_or_default(), entry["sha256"].as_str().unwrap_or_default())?;
        let eye = eye_of(&rec["view"]["camera"]).map_err(refused)?;
        let starter = Starter::builtin().map_err(|e| err(code::FAILED, e.to_string()))?;
        let built = blockout_build::build(&doc, &starter).map_err(|e| refused(format!("the block-out does not build: {e}")))?;
        let drawn = passes::render(&doc, &built, &eye);
        let decode = |b: &[u8]| bitmap_edit::decode_png(b).map_err(|e| err(code::FAILED, e.to_string()));
        let (_, _, id_rgba) = decode(&id_png)?;
        let (_, _, clay_rgba) = decode(&clay_png)?;
        let stale = passes::ids_of_rgba(&id_rgba) != drawn.ids
            || clay_rgba != drawn.clay
            || legend != c::yaml_text(&drawn.legend_json()).into_bytes();
        if stale {
            return Err(tagged(
                format!(
                    "the block-out's geometry changed since set {chosen_set} was painted: its passes no longer match; paint and accept a new set to measure it"
                ),
                "look.stale",
            ));
        }
        let (pw, ph, painting) = decode(&painting_png)?;
        let pinned: BTreeMap<String, String> = [
            ("set_file", set_sha),
            ("clay", c::sha256_hex(&clay_png)),
            ("id", c::sha256_hex(&id_png)),
            ("legend", c::sha256_hex(&legend)),
            ("painting", c::sha256_hex(&painting_png)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        Ok(Key { map, set: chosen_set, key, doc, built, eye, passes: drawn, painting, pw, ph, painting_path, pinned })
    }

    fn look_measured(&mut self, key: &Key, manual: &[ManualSpec]) -> Result<(Measured, Vec<Evidence>, Value), RpcError> {
        let (swatches, from) = self.look_swatches(&key.doc.base);
        let starter = Starter::builtin().map_err(|e| err(code::FAILED, e.to_string()))?;
        let m = look::measure(&key.inputs(), manual);
        let ev = look::pool(&m, &starter, &swatches);
        let info = json!({"from": from, "known": swatches.len(), "recipe": look::colour::SWATCH_RECIPE});
        Ok((m, ev, info))
    }

    /// The key's sun and fill, measured under the document's current
    /// lights (the template's with its mood over them).
    fn look_light(key: &Key, m: &Measured) -> Result<LightReport, RpcError> {
        let lights = crate::viewport::blockout_textured::lights(key.doc.mood.as_ref()).map_err(|e| err(code::FAILED, e))?;
        Ok(look::light::measure(&key.inputs(), m, &lights))
    }

    /// `look.measure`: every region of the key view qualified or skipped,
    /// each role's ranked picks, and the key's light.
    pub fn look_measure(&mut self, map: Option<&str>, set: Option<&str>, manual: &[ManualSpec]) -> Result<Value, RpcError> {
        let key = self.look_key(map, set)?;
        let (m, ev, swatches) = self.look_measured(&key, manual)?;
        let light = Self::look_light(&key, &m)?;
        let mut v = key.json();
        v["measured"] = m.json();
        v["roles"] = json!(ev.iter().map(Evidence::json).collect::<Vec<_>>());
        v["light"] = light.json();
        v["swatches"] = swatches;
        Ok(v)
    }

    /// `look.suggest`: the deterministic draft from the pooled evidence.
    pub fn look_suggest(&mut self, map: Option<&str>, set: Option<&str>, manual: &[ManualSpec]) -> Result<Value, RpcError> {
        let key = self.look_key(map, set)?;
        let (m, ev, swatches) = self.look_measured(&key, manual)?;
        let light = Self::look_light(&key, &m)?;
        let mut draft = look::suggest(&ev, manual);
        look::suggest_light(&mut draft, &light);
        let skipped: Vec<Value> = m
            .regions
            .iter()
            .filter(|r| !r.qualified())
            .map(|r| json!({"brush": r.brush, "role": r.role, "why": r.skip}))
            .collect();
        let unassigned: Vec<&str> = passes::ROLES
            .iter()
            .copied()
            .filter(|r| !draft.defaults.contains_key(*r))
            .collect();
        Ok(json!({
            "map": key.map,
            "set": key.set,
            "key": key.key,
            "look": look::draft_json(&draft),
            "roles": ev.iter().map(Evidence::json).collect::<Vec<_>>(),
            "light": light.json(),
            "unassigned": unassigned,
            "skipped": skipped,
            "swatches": swatches,
        }))
    }

    /// `look.draft`: a staged look checked row by row against the key.
    pub fn look_draft(&mut self, map: Option<&str>, set: Option<&str>, value: &Value) -> Result<Value, RpcError> {
        let key = self.look_key(map, set)?;
        let rows_err = |rows: Vec<Row>| {
            let mut e = refused(format!(
                "the look is refused by row: {}",
                rows.iter().filter(|r| !r.ok).map(|r| format!("{}: {}", r.row, r.why.as_deref().unwrap_or_default())).collect::<Vec<_>>().join("; ")
            ));
            e.data = Some(json!({"error": "look.rows", "rows": rows.iter().map(Row::json).collect::<Vec<_>>()}));
            e
        };
        let doc = LookDoc::parse(value).map_err(rows_err)?;
        if doc.defaults.is_empty() && doc.sun.is_none() && doc.fill.is_none() {
            return Err(refused("the look sets nothing: give defaults {role: material}, sun or fill"));
        }
        let (m, ev, _) = self.look_measured(&key, &doc.swatches)?;
        let light = Self::look_light(&key, &m)?;
        let starter = Starter::builtin().map_err(|e| err(code::FAILED, e.to_string()))?;
        let mut rows = look::check(&doc, &m, &ev, &starter);
        rows.extend(look::check_light(&doc, &light));
        if rows.iter().any(|r| !r.ok) {
            return Err(rows_err(rows));
        }
        let body = json!({"map": key.map, "set": key.set, "key": key.key, "pinned": key.pinned, "look": look::draft_json(&doc)});
        let digest = c::sha256_hex(body.to_string().as_bytes());
        let existing = self.look.drafts.iter().find(|d| d.digest == digest).map(|d| d.id);
        let id = match existing {
            Some(id) => id,
            None => {
                self.look.next += 1;
                let id = self.look.next;
                self.look.drafts.push(Draft {
                    id,
                    map: key.map.clone(),
                    set: key.set.clone(),
                    look: doc.clone(),
                    digest: digest.clone(),
                    pinned: key.pinned.clone(),
                });
                if self.look.drafts.len() > KEEP {
                    self.look.drafts.remove(0);
                }
                id
            }
        };
        Ok(json!({
            "draft": id,
            "digest": digest,
            "map": key.map,
            "set": key.set,
            "rows": rows.iter().map(Row::json).collect::<Vec<_>>(),
            "look": look::draft_json(&doc),
        }))
    }

    /// `look.generate`: the exact patch of a draft, its conflicts, impacts,
    /// files and previews. The same draft over the same source gives the
    /// same proposal.
    pub fn look_generate(&mut self, draft: u64) -> Result<Value, RpcError> {
        let d = self
            .look
            .draft(draft)
            .cloned()
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no look draft {draft} (look.draft answers one)")))?;
        let key = self.look_key(Some(&d.map), Some(&d.set))?;
        if key.pinned != d.pinned {
            return Err(tagged("the key's files changed since the draft: draft the look again", "look.stale"));
        }
        let (m, ev, _) = self.look_measured(&key, &d.look.swatches)?;
        let starter = Starter::builtin().map_err(|e| err(code::FAILED, e.to_string()))?;
        let sources = self.look_sources().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let receipt_path = sources.join(look::RECEIPT);
        let last: Option<Value> = std::fs::read(&receipt_path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let last_receipt: Option<Receipt> = last.as_ref().map(patch::receipt_of);
        let visible: BTreeSet<usize> = key.passes.faces.iter().filter(|&&f| f > 0).map(|&f| f as usize - 1).collect();
        let plan = patch::plan(&key.doc, &key.built, &visible, &d.look.materials(), last_receipt.as_ref(), &starter)
            .map_err(refused)?;
        let plan = patch::with_mood(
            plan,
            &key.doc,
            d.look.sun.as_ref().map(|l| &l.value),
            d.look.fill.as_ref().map(|l| &l.value),
            last_receipt.as_ref(),
        )
        .map_err(refused)?;
        if plan.changes.is_empty() && plan.conflicts.is_empty() {
            return Err(refused("the look changes nothing: every default, the sun and the fill are already the level's"));
        }
        let light = Self::look_light(&key, &m)?;
        let revision = plan_gen::revision(&key.doc);
        let blockout_path = self.blockout.path().map(Path::to_path_buf).ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
        let blockout_sha = sha_of(&blockout_path);
        let identity = json!({
            "draft": d.digest,
            "revision": revision,
            "blockout": blockout_sha,
            "receipt": sha_of(&receipt_path),
            "patch": plan.patch_json(),
            "conflicts": plan.conflicts.iter().map(patch::Conflict::json).collect::<Vec<_>>(),
        });
        let id = format!("look-{}", &c::sha256_hex(identity.to_string().as_bytes())[..12]);
        if let Some(p) = self.look.proposal(&id) {
            return Ok(p.json());
        }
        // The files Accept writes beside the document.
        let look_path = sources.join(look::FILE);
        let look_text = c::yaml_text(&look::with_light(
            look::file_json(&d.look, &ev, &key.set, &key.key, &key.pinned["painting"], &key.pinned["clay"]),
            &d.look,
            &light,
        ));
        let receipt = json!({
            "version": look::VERSION,
            "proposal": id,
            "set": key.set,
            "key": key.key,
            "painting": key.pinned["painting"],
            "revision_before": revision,
            "addresses": patch::receipt_after(last_receipt.as_ref(), &plan),
            "conflicts": plan.conflicts.iter().map(patch::Conflict::json).collect::<Vec<_>>(),
        });
        let receipt_text = c::yaml_text(&receipt);
        let files = vec![
            (look_path.clone(), sha_of(&look_path), look_text.clone().into_bytes()),
            (receipt_path.clone(), sha_of(&receipt_path), receipt_text.into_bytes()),
        ];
        let after_yaml = plan.candidate.to_yaml().map_err(|e| err(code::FAILED, e.to_string()))?;
        // Previews: before and after under the swatches, and each outline.
        let (swatches, _) = self.look_swatches(&key.doc.base);
        let dir = self.look_cache().join(&id);
        std::fs::create_dir_all(&dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
        let (w, h) = (key.passes.width, key.passes.height);
        let write = |name: &str, bytes: Vec<u8>| -> Result<PathBuf, RpcError> {
            let p = dir.join(name);
            std::fs::write(&p, bytes).map_err(|e| err(code::FAILED, format!("{}: {e}", p.display())))?;
            Ok(p)
        };
        let lights_of = |d: &Document| crate::viewport::blockout_textured::lights(d.mood.as_ref()).map_err(|e| err(code::FAILED, e));
        let (lights_before, lights_after) = (lights_of(&key.doc)?, lights_of(&plan.candidate)?);
        let before = write("before.png", png(w, h, &look::preview(&key.doc, &key.built, &key.passes, &swatches, &lights_before)).map_err(refused)?)?;
        let after = write("after.png", png(w, h, &look::preview(&plan.candidate, &key.built, &key.passes, &swatches, &lights_after)).map_err(refused)?)?;
        // Every region the patch's defaults rest on is confirmed by the owner.
        let mut confirm: Vec<String> = Vec::new();
        for e in &ev {
            if !d.look.defaults.contains_key(e.role) {
                continue;
            }
            for f in &e.from {
                confirm.push(format!("{}/{}", f.brush, e.role));
            }
        }
        // And those the sun and fill were measured from.
        if (d.look.sun.is_some() || d.look.fill.is_some())
            && let Some(l) = light.measured()
        {
            confirm.extend(l.from.iter().cloned());
        }
        confirm.sort();
        confirm.dedup();
        let mut outlines = BTreeMap::new();
        if let Some(cmp) = &m.compared {
            for slot in &confirm {
                let Some(r) = m.region(slot) else { continue };
                let Some(l) = &r.local else { continue };
                let name = format!("outline-{}.png", slot.replace('/', "-"));
                let bytes = png(cmp.w as u32, cmp.h as u32, &look::region::overlay(cmp, l)).map_err(refused)?;
                outlines.insert(slot.clone(), write(&name, bytes)?);
            }
        }
        let package = sources.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| sources.clone());
        let rel = |p: &Path| hostfs::slash_path(p.strip_prefix(&package).unwrap_or(p));
        let file_rows: Vec<Value> = std::iter::once(json!({
            "path": rel(&blockout_path),
            "before": blockout_sha,
            "after": c::sha256_hex(after_yaml.as_bytes()),
        }))
        .chain(files.iter().map(|(p, b, a)| json!({"path": rel(p), "before": b, "after": c::sha256_hex(a)})))
        .collect();
        let skipped: Vec<Value> = m
            .regions
            .iter()
            .filter(|r| !r.qualified())
            .map(|r| json!({"brush": r.brush, "role": r.role, "why": r.skip}))
            .collect();
        let report = json!({
            "id": id,
            "draft": d.id,
            "map": key.map,
            "set": key.set,
            "key": key.key,
            "revision": revision,
            "patch": plan.patch_json(),
            "conflicts": plan.conflicts.iter().map(patch::Conflict::json).collect::<Vec<_>>(),
            "impacts": plan.impacts.iter().map(patch::Impact::json).collect::<Vec<_>>(),
            "light": light.json(),
            "skipped": skipped,
            "confirm": confirm,
            "files": file_rows,
            "look": look_text,
            "renders": {
                "before": before.display().to_string(),
                "after": after.display().to_string(),
                "painting": key.painting_path.display().to_string(),
                "outlines": outlines.iter().map(|(k, v)| (k.clone(), json!(v.display().to_string()))).collect::<serde_json::Map<_, _>>(),
            },
            "review": {"kind": "look_proposal", "target": {"look_proposal": id}},
        });
        let p = Proposal {
            id: id.clone(),
            draft: d.id,
            map: key.map.clone(),
            set: key.set.clone(),
            plan,
            revision,
            pinned: key.pinned.clone(),
            files,
            blockout: (blockout_path, blockout_sha),
            confirm,
            confirmed: BTreeSet::new(),
            outlines,
            before,
            after,
            painting: key.painting_path.clone(),
            report,
            receipt: None,
            discarded: false,
        };
        let out = p.json();
        self.look.proposals.push(p);
        if self.look.proposals.len() > KEEP {
            self.look.proposals.remove(0);
        }
        Ok(out)
    }

    /// `look.result`.
    pub fn look_result(&self, id: &str) -> Result<Value, RpcError> {
        self.look
            .proposal(id)
            .map(Proposal::json)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("no look proposal {id:?} in this session (look.generate answers one)")))
    }

    /// `look.discard`: drops the proposal; nothing is written.
    pub fn look_discard(&mut self, id: &str) -> Result<Value, String> {
        let p = self.look.proposal_mut(id).ok_or_else(|| format!("no look proposal {id:?} in this session"))?;
        if p.receipt.is_some() {
            return Err(format!("{id} is accepted: undo it in the block-out instead"));
        }
        p.discarded = true;
        Ok(json!({"id": id, "state": "discarded", "written": []}))
    }

    /// A proposal that was discarded, taken up again.
    pub(super) fn look_again(&mut self, id: &str) -> Result<(), String> {
        let p = self.look.proposal_mut(id).ok_or("This look was made before ick was last closed. Ask for it again")?;
        p.discarded = false;
        Ok(())
    }

    /// The owner confirms (or withdraws) a region's outline.
    pub fn look_confirm(&mut self, id: &str, slot: &str, on: bool) -> Result<(), String> {
        let p = self.look.proposal_mut(id).ok_or_else(|| format!("no look proposal {id:?} in this session"))?;
        if !p.confirm.iter().any(|s| s == slot) {
            return Err(format!("{id} measures no region {slot}"));
        }
        if on {
            p.confirmed.insert(slot.to_owned());
        } else {
            p.confirmed.remove(slot);
        }
        Ok(())
    }

    /// The owner's Accept: rechecks the source and every file, then writes
    /// the look, the receipt and the patched block-out as one undo step.
    /// A repeated Accept answers the first one's receipt.
    pub fn look_accept(&mut self, id: &str) -> Result<Value, String> {
        let p = self.look.proposal(id).cloned().ok_or_else(|| format!("no look proposal {id:?} in this session: generate it again"))?;
        if let Some(r) = &p.receipt {
            return Ok(r.clone());
        }
        if p.discarded {
            return Err(format!("{id} was discarded: generate it again"));
        }
        let left = p.unconfirmed();
        if !left.is_empty() {
            return Err(format!("confirm the outline of {} first: each measured region is the owner's to confirm", left.join(", ")));
        }
        self.blockout_follow(Some(&p.map)).map_err(|e| e.message)?;
        if self.blockout.map() != Some(p.map.as_str()) {
            return Err(format!("{id} is of {}; the block-out open is another", p.map));
        }
        let now = self.blockout.doc().map(plan_gen::revision);
        if now.as_deref() != Some(p.revision.as_str()) {
            return Err(format!("the block-out changed since {id} was generated: generate it again"));
        }
        if sha_of(&p.blockout.0) != p.blockout.1 {
            return Err(format!("{} changed on disk since {id} was generated: generate it again", p.blockout.0.display()));
        }
        for (path, before, _) in &p.files {
            if sha_of(path) != *before {
                return Err(format!("{} changed since {id} was generated: generate it again", path.display()));
            }
        }
        let key = self.look_key(Some(&p.map), Some(&p.set)).map_err(|e| e.message)?;
        if key.pinned != p.pinned {
            return Err(format!("the key's files changed since {id} was generated: generate it again"));
        }
        let what = format!("accept look {id}");
        let files: Vec<(PathBuf, Vec<u8>)> = p.files.iter().map(|(path, _, bytes)| (path.clone(), bytes.clone())).collect();
        self.blockout.commit_with(&self.tool_store(), p.plan.candidate.clone(), what.clone(), files)?;
        let receipt = json!({
            "id": id,
            "map": p.map,
            "patch": p.plan.patch_json(),
            "conflicts": p.plan.conflicts.iter().map(patch::Conflict::json).collect::<Vec<_>>(),
            "written": std::iter::once(p.blockout.0.display().to_string())
                .chain(p.files.iter().map(|(path, _, _)| path.display().to_string()))
                .collect::<Vec<_>>(),
            "undo": what,
        });
        if let Some(q) = self.look.proposal_mut(id) {
            q.receipt = Some(receipt.clone());
        }
        self.info(format!("look {id} is in {}: {} change(s), {} kept", p.map, p.plan.changes.len(), p.plan.conflicts.len()));
        Ok(receipt)
    }

    pub(super) fn run_look(&mut self, action: LookAction) {
        let r = match action {
            LookAction::Confirm { proposal, slot, on } => self.look_confirm(&proposal, &slot, on),
            LookAction::Accept { proposal } => self.look_accept(&proposal).map(drop),
            LookAction::Discard { proposal } => self.look_discard(&proposal).map(drop),
        };
        if let Err(e) = r {
            self.error(format!("look: {e}"));
        }
    }
}
