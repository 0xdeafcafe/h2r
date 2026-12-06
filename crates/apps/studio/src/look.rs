//! Chosen concept to look, the "Material look" slice
//! (docs/apps/studio/concepts.md, "Flow 3"): the rules that do not need the
//! App. The App's side (the accepted key read from the package, drafts,
//! proposals, the owner's confirmations and Accept) is `app::look`; the
//! socket's is `api::look`.
//!
//! - [`region`]: one `(brush ID, role)` region of a registered painting,
//!   qualified by the local alignment check, and the manual swatch.
//! - [`colour`]: Oklab histograms and the swatch distance.
//! - [`patch`]: the typed patch over `blockout.yaml`, hand edits kept.
//! - Here: measuring a key painting ([`measure`]), ranking the curated picks
//!   ([`rank`]), pooling by role and the deterministic draft ([`suggest`]),
//!   and what a staged look may say ([`LookDoc::parse`], [`check`]).
//!
//! One key concept sets the level's default materials (Decision 2). Overrides
//! from other views, mood and lighting, bitmaps and props are refused with
//! their reason: they are later slices.

pub mod colour;
pub mod patch;
pub mod region;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{BTreeMap, BTreeSet};

use blockout_build::{Built, Document, Starter};
use serde_json::{Map, Value, json};

use crate::concepts::adherence::{self, Score};
use crate::concepts::passes::{self, Eye, Passes, ROLES};
use colour::{Histogram, Swatches, round3};
use region::{Compared, Local};

/// The look file's version.
pub const VERSION: &str = "look/1";
/// The staged look Accept writes, under `sources/<map>/`.
pub const FILE: &str = "look.yaml";
/// The per-address receipt Accept writes beside it.
pub const RECEIPT: &str = "look.receipt.json";
/// The ranked picks a role's default may come from without a reason.
pub const SHORTLIST: usize = 5;
/// The longest reason a change outside the shortlist may give.
pub const REASON_MAX: usize = 200;

/// The owner's pairing of a polygon drawn on the painting with a slot
/// picked on the clay (painting pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct ManualSpec {
    pub brush: String,
    pub role: String,
    pub polygon: Vec<[f32; 2]>,
}

impl ManualSpec {
    pub fn slot(&self) -> String {
        format!("{}/{}", self.brush, self.role)
    }

    pub fn json(&self) -> Value {
        json!({"brush": self.brush, "role": self.role, "polygon": self.polygon, "manual": true})
    }

    /// `{brush, role, polygon: [[x, y], ...]}`.
    pub fn parse(v: &Value) -> Result<ManualSpec, String> {
        let o = v.as_object().ok_or("a swatch is {brush, role, polygon}")?;
        if let Some(k) = o.keys().find(|k| !["brush", "role", "polygon", "manual"].contains(&k.as_str())) {
            return Err(format!("a swatch has no field {k} (brush, role, polygon)"));
        }
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned).ok_or(format!("a swatch's {k} is a string"));
        let polygon = o
            .get("polygon")
            .and_then(Value::as_array)
            .ok_or("a swatch's polygon is [[x, y], ...] in painting pixels")?
            .iter()
            .map(|p| {
                let a = p.as_array().filter(|a| a.len() == 2).ok_or("a corner is [x, y]")?;
                let n = |v: &Value| v.as_f64().map(|f| f as f32).ok_or("a corner is two numbers");
                Ok([n(&a[0])?, n(&a[1])?])
            })
            .collect::<Result<Vec<_>, &str>>()?;
        Ok(ManualSpec { brush: text("brush")?, role: text("role")?, polygon })
    }
}

/// One region of the key view: what it is, how much of it shows, and its
/// local check.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionReport {
    pub id: u32,
    pub brush: String,
    pub role: &'static str,
    /// Full-resolution pixels in view, and what its faces cover drawn alone.
    pub pixels: u64,
    pub unoccluded: u64,
    /// The face ordinals it shows.
    pub faces: Vec<usize>,
    pub local: Option<Local>,
    pub skip: Option<String>,
    /// A manual swatch stands for it.
    pub manual: bool,
}

impl RegionReport {
    pub fn slot(&self) -> String {
        format!("{}/{}", self.brush, self.role)
    }

    pub fn qualified(&self) -> bool {
        self.skip.is_none() && self.local.is_some()
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "brush": self.brush,
            "role": self.role,
            "pixels": self.pixels,
            "unoccluded": self.unoccluded,
            "faces": self.faces,
            "qualified": self.qualified(),
            "skip": self.skip,
            "local": self.local.as_ref().map(Local::json),
            "colour": self.local.as_ref().filter(|_| self.qualified()).map(|l| region::colour_json(&l.hist)),
            "manual_swatch": self.manual,
        })
    }
}

/// A manual swatch measured.
#[derive(Clone, Debug, PartialEq)]
pub struct ManualReport {
    pub spec: ManualSpec,
    pub hist: Option<Histogram>,
    pub error: Option<String>,
}

impl ManualReport {
    pub fn json(&self) -> Value {
        json!({
            "brush": self.spec.brush,
            "role": self.spec.role,
            "polygon": self.spec.polygon,
            "manual": true,
            "error": self.error,
            "colour": self.hist.as_ref().map(region::colour_json),
        })
    }
}

/// What one key painting measured to.
pub struct Measured {
    pub frame: Score,
    pub regions: Vec<RegionReport>,
    pub manual: Vec<ManualReport>,
    /// The comparison raster, when the painting registered.
    pub compared: Option<Compared>,
}

impl Measured {
    pub fn registered(&self) -> bool {
        self.frame.registered
    }

    /// Every region and swatch, for a report.
    pub fn json(&self) -> Value {
        json!({
            "registered": self.frame.registered,
            "why": self.frame.why,
            "frame": self.frame.json(),
            "regions": self.regions.iter().map(RegionReport::json).collect::<Vec<_>>(),
            "swatches": self.manual.iter().map(ManualReport::json).collect::<Vec<_>>(),
            "local_version": region::VERSION,
        })
    }

    pub fn region(&self, slot: &str) -> Option<&RegionReport> {
        self.regions.iter().find(|r| r.slot() == slot)
    }
}

/// What a key view is measured from.
pub struct Inputs<'a> {
    pub doc: &'a Document,
    pub built: &'a Built,
    pub eye: &'a Eye,
    /// The passes drawn from the pinned camera (equal to the stored ones).
    pub passes: &'a Passes,
    pub painting: &'a [u8],
    pub pw: u32,
    pub ph: u32,
}

/// Measures every region the key view shows, and the manual swatches.
pub fn measure(inp: &Inputs<'_>, manual: &[ManualSpec]) -> Measured {
    let p = inp.passes;
    let frame = adherence::score(&p.clay, &p.ids, p.width, p.height, inp.painting, inp.pw, inp.ph);
    let compared = frame
        .registered
        .then(|| Compared::new(&p.clay, &p.ids, p.width, p.height, inp.painting, inp.pw, inp.ph));
    let mut faces: BTreeMap<u32, BTreeSet<usize>> = BTreeMap::new();
    for (&id, &f) in p.ids.iter().zip(&p.faces) {
        if id != passes::BACKGROUND && f > 0 {
            faces.entry(id).or_default().insert(f as usize - 1);
        }
    }
    let manual_slots: BTreeSet<String> = manual.iter().map(ManualSpec::slot).collect();
    let regions = p
        .legend
        .iter()
        .map(|l| {
            let unoccluded = passes::unoccluded(inp.built, inp.eye, &|i| {
                let o = inp.built.owners[i];
                passes::id_of(o.brush, o.role) == l.id
            });
            let (local, skip) = match &compared {
                None => (None, Some(frame.why.clone().unwrap_or_else(|| "not registered".into()))),
                Some(c) => {
                    let local = region::measure(c, l.id);
                    let skip = region::verdict(&local, l.pixels, unoccluded);
                    (Some(local), skip)
                }
            };
            let slot = format!("{}/{}", l.brush, l.role);
            RegionReport {
                id: l.id,
                brush: l.brush.clone(),
                role: l.role,
                pixels: l.pixels,
                unoccluded,
                faces: faces.get(&l.id).map(|s| s.iter().copied().collect()).unwrap_or_default(),
                local,
                skip,
                manual: manual_slots.contains(&slot),
            }
        })
        .collect();
    let manual = manual
        .iter()
        .map(|spec| {
            let r = manual_check(inp, spec).and_then(|()| region::swatch_of(inp.painting, inp.pw, inp.ph, &spec.polygon));
            match r {
                Ok(h) => ManualReport { spec: spec.clone(), hist: Some(h), error: None },
                Err(e) => ManualReport { spec: spec.clone(), hist: None, error: Some(e) },
            }
        })
        .collect();
    Measured { frame, regions, manual, compared }
}

/// A manual swatch's slot must be a brush and role the key view shows.
fn manual_check(inp: &Inputs<'_>, spec: &ManualSpec) -> Result<(), String> {
    if !ROLES.contains(&spec.role.as_str()) {
        return Err(format!("swatch {}: role is one of {}", spec.slot(), ROLES.join(", ")));
    }
    let index = inp
        .doc
        .brushes
        .iter()
        .position(|b| b.id == spec.brush)
        .ok_or_else(|| format!("swatch {}: no brush {:?} in the block-out", spec.slot(), spec.brush))?;
    let id = passes::id_of(index, &spec.role);
    if !inp.passes.legend.iter().any(|l| l.id == id) {
        return Err(format!(
            "swatch {}: the key view shows none of it (fully occluded or out of view), so it is unavailable",
            spec.slot()
        ));
    }
    Ok(())
}

/// One ranked pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub material: String,
    pub distance: f32,
}

impl Ranked {
    pub fn json(&self) -> Value {
        json!({"material": self.material, "distance": round3(self.distance)})
    }
}

/// The picks that fit `role` and resolve, nearest `hist` first (material
/// name the tie-break), and those with no swatch.
pub fn rank(hist: &Histogram, role: &str, starter: &Starter, swatches: &Swatches) -> (Vec<Ranked>, Vec<String>) {
    let mut ranked = Vec::new();
    let mut missing = Vec::new();
    for material in starter.fitting(role) {
        if starter.resolve(&material).is_err() {
            continue;
        }
        match swatches.get(&material).and_then(|s| colour::distance(hist, &s.hist)) {
            Some(d) => ranked.push(Ranked { material, distance: d }),
            None => missing.push(material),
        }
    }
    ranked.sort_by(|a, b| a.distance.total_cmp(&b.distance).then_with(|| a.material.cmp(&b.material)));
    (ranked, missing)
}

/// One region's samples pooled into a role.
#[derive(Clone, Debug, PartialEq)]
pub struct Contribution {
    pub brush: String,
    pub pixels: u64,
    pub manual: bool,
}

/// A role's pooled evidence from the key view.
#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub role: &'static str,
    pub from: Vec<Contribution>,
    pub hist: Histogram,
    pub ranked: Vec<Ranked>,
    pub missing: Vec<String>,
}

impl Evidence {
    pub fn shortlist(&self) -> &[Ranked] {
        &self.ranked[..self.ranked.len().min(SHORTLIST)]
    }

    pub fn json(&self) -> Value {
        json!({
            "role": self.role,
            "from": self.from.iter().map(|c| json!({"brush": c.brush, "pixels": c.pixels, "manual": c.manual, "view": crate::concepts::VIEW})).collect::<Vec<_>>(),
            "colour": region::colour_json(&self.hist),
            "ranked": self.ranked.iter().map(Ranked::json).collect::<Vec<_>>(),
            "missing_swatches": self.missing,
        })
    }
}

/// The qualified key-view samples pooled by role, each ranked. A manual
/// swatch stands for its slot's automatic samples.
pub fn pool(m: &Measured, starter: &Starter, swatches: &Swatches) -> Vec<Evidence> {
    let mut by: BTreeMap<&'static str, (Vec<Contribution>, Vec<&Histogram>)> = BTreeMap::new();
    for r in &m.regions {
        if r.manual || !r.qualified() {
            continue;
        }
        let Some(l) = &r.local else { continue };
        let e = by.entry(r.role).or_default();
        e.0.push(Contribution { brush: r.brush.clone(), pixels: l.hist.total, manual: false });
        e.1.push(&l.hist);
    }
    for s in &m.manual {
        let Some(h) = &s.hist else { continue };
        let Some(&role) = ROLES.iter().find(|r| **r == s.spec.role) else { continue };
        let e = by.entry(role).or_default();
        e.0.push(Contribution { brush: s.spec.brush.clone(), pixels: h.total, manual: true });
        e.1.push(h);
    }
    by.into_iter()
        .map(|(role, (from, hists))| {
            let hist = Histogram::pool(hists);
            let (ranked, missing) = rank(&hist, role, starter, swatches);
            Evidence { role, from, hist, ranked, missing }
        })
        .collect()
}

/// One default of a staged look.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub material: String,
    /// Why, for a pick outside the role's shortlist.
    pub reason: Option<String>,
    /// The region cited for it, `brush/role`.
    pub region: Option<String>,
}

/// A staged look: the level's defaults by role, and the manual swatches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookDoc {
    pub defaults: BTreeMap<String, Pick>,
    pub swatches: Vec<ManualSpec>,
}

/// One row of a staged look, checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub row: String,
    pub ok: bool,
    pub why: Option<String>,
}

impl Row {
    fn bad(row: impl Into<String>, why: impl Into<String>) -> Row {
        Row { row: row.into(), ok: false, why: Some(why.into()) }
    }

    pub fn json(&self) -> Value {
        json!({"row": self.row, "ok": self.ok, "why": self.why})
    }
}

/// Fields a later slice owns, refused with their reason.
const LATER: &[(&str, &str)] = &[
    ("mood", "mood and lighting are not built: they wait for the Lighting slice"),
    ("sun", "sun and fill are not built: they wait for the Lighting slice"),
    ("fill", "sun and fill are not built: they wait for the Lighting slice"),
    ("lights", "lighting is not built: it waits for the Lighting slice"),
    ("sky", "sky and fog stay suggestions until a built map is shown to keep them"),
    ("fog", "sky and fog stay suggestions until a built map is shown to keep them"),
    ("bitmaps", "bitmap jobs are not built here: they need a spend decision and a review of their own"),
    ("props", "props are suggestions of a later slice: a look places no content"),
    ("suggestions", "suggestions (props, bitmaps) are a later slice: a look places no content"),
    ("overrides", "overrides come from secondary views, which this slice does not build (Decision 2: the key sets the defaults)"),
];

impl LookDoc {
    /// A staged look from its JSON: `{defaults: {role: material |
    /// {material, reason?, region?}}, swatches?: [...]}`. `version`, `set`,
    /// `key` and `evidence` are read back and ignored; a later slice's field
    /// is refused by row unless it is empty.
    pub fn parse(v: &Value) -> Result<LookDoc, Vec<Row>> {
        let Some(o) = v.as_object() else {
            return Err(vec![Row::bad("look", "a look is {defaults, swatches?}")]);
        };
        let mut rows = Vec::new();
        let mut doc = LookDoc::default();
        for (k, val) in o {
            match k.as_str() {
                "version" | "set" | "key" | "evidence" | "painting" => {}
                "defaults" => match val.as_object() {
                    Some(d) => {
                        for (role, pick) in d {
                            match pick_of(pick) {
                                Ok(p) => {
                                    doc.defaults.insert(role.clone(), p);
                                }
                                Err(e) => rows.push(Row::bad(format!("defaults.{role}"), e)),
                            }
                        }
                    }
                    None => rows.push(Row::bad("defaults", "defaults is {role: material}")),
                },
                "swatches" => match val.as_array() {
                    Some(a) => {
                        for (i, s) in a.iter().enumerate() {
                            match ManualSpec::parse(s) {
                                Ok(s) => doc.swatches.push(s),
                                Err(e) => rows.push(Row::bad(format!("swatches.{i}"), e)),
                            }
                        }
                    }
                    None => rows.push(Row::bad("swatches", "swatches is [{brush, role, polygon}]")),
                },
                other => match LATER.iter().find(|(f, _)| *f == other) {
                    Some(_) if empty(val) => {}
                    Some((_, why)) => rows.push(Row::bad(other, *why)),
                    None => rows.push(Row::bad(other, format!("a look has no field {other} (defaults, swatches)"))),
                },
            }
        }
        if rows.is_empty() { Ok(doc) } else { Err(rows) }
    }

    /// The defaults as the patch takes them.
    pub fn materials(&self) -> BTreeMap<String, String> {
        self.defaults.iter().map(|(r, p)| (r.clone(), p.material.clone())).collect()
    }
}

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

fn pick_of(v: &Value) -> Result<Pick, String> {
    if let Some(m) = v.as_str() {
        return Ok(Pick { material: m.to_owned(), reason: None, region: None });
    }
    let o = v.as_object().ok_or("a default is a material name or {material, reason?, region?}")?;
    if let Some(k) = o.keys().find(|k| !["material", "reason", "region", "evidence"].contains(&k.as_str())) {
        return Err(format!("a default has no field {k} (material, reason, region)"));
    }
    let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
    Ok(Pick {
        material: text("material").ok_or("a default's material is a string")?,
        reason: text("reason").filter(|s| !s.trim().is_empty()),
        region: text("region").filter(|s| !s.trim().is_empty()),
    })
}

/// Checks each row of `look` against the measured key view: a known role,
/// a starter material that resolves, evidence for the role, and a reason
/// citing a measured region for a pick outside the shortlist.
pub fn check(look: &LookDoc, m: &Measured, evidence: &[Evidence], starter: &Starter) -> Vec<Row> {
    let mut rows = Vec::new();
    for (role, pick) in &look.defaults {
        let row = format!("defaults.{role}");
        if !ROLES.contains(&role.as_str()) {
            rows.push(Row::bad(row, format!("{role} is not a role ({})", ROLES.join(", "))));
            continue;
        }
        if !pick.material.starts_with("starter/") {
            rows.push(Row::bad(row, format!("{}: a look picks starter materials (starter/<name>)", pick.material)));
            continue;
        }
        if let Err(e) = starter.resolve(&pick.material) {
            rows.push(Row::bad(row, format!("{}: {e}", pick.material)));
            continue;
        }
        let Some(ev) = evidence.iter().find(|e| e.role == role.as_str()) else {
            rows.push(Row::bad(
                row,
                format!("no qualified region of the key view shows a {role}: nothing measured supports a default; leave it unassigned"),
            ));
            continue;
        };
        if ev.shortlist().iter().any(|r| r.material == pick.material) {
            rows.push(Row { row, ok: true, why: None });
            continue;
        }
        let cited = pick.region.as_deref().is_some_and(|slot| {
            m.region(slot).is_some_and(|r| r.qualified() && r.role == role.as_str())
                || m.manual.iter().any(|s| s.hist.is_some() && s.spec.slot() == slot)
        });
        match (&pick.reason, cited) {
            (Some(r), true) if r.chars().count() <= REASON_MAX => rows.push(Row { row, ok: true, why: None }),
            (Some(_), true) => rows.push(Row::bad(row, format!("a reason is at most {REASON_MAX} characters"))),
            _ => rows.push(Row::bad(
                row,
                format!(
                    "{} is outside the {role} shortlist: give a reason and the region (brush/{role}, a qualified region of the key view) it rests on",
                    pick.material
                ),
            )),
        }
    }
    for s in &m.manual {
        if let Some(e) = &s.error {
            rows.push(Row::bad(format!("swatches.{}", s.spec.slot()), e.clone()));
        }
    }
    rows
}

/// The deterministic draft: each role's nearest ranked pick from the
/// pooled key-view evidence. A role with no evidence or no ranked pick is
/// left unassigned.
pub fn suggest(evidence: &[Evidence], swatches: &[ManualSpec]) -> LookDoc {
    let defaults = evidence
        .iter()
        .filter_map(|e| {
            let first = e.ranked.first()?;
            Some((e.role.to_owned(), Pick { material: first.material.clone(), reason: None, region: None }))
        })
        .collect();
    LookDoc { defaults, swatches: swatches.to_vec() }
}

/// The look file: the reviewed look with its evidence, as JSON text that
/// reads as YAML.
pub fn file_json(look: &LookDoc, evidence: &[Evidence], set: &str, key: &str, painting: &str, clay: &str) -> Value {
    let mut defaults = Map::new();
    for (role, pick) in &look.defaults {
        let ev = evidence.iter().find(|e| e.role == role.as_str());
        defaults.insert(
            role.clone(),
            json!({
                "material": pick.material,
                "reason": pick.reason,
                "region": pick.region,
                "evidence": ev.map(|e| json!({
                    "from": e.from.iter().map(|c| json!({"brush": c.brush, "pixels": c.pixels, "manual": c.manual})).collect::<Vec<_>>(),
                    "shortlist": e.shortlist().iter().map(Ranked::json).collect::<Vec<_>>(),
                })),
            }),
        );
    }
    json!({
        "version": VERSION,
        "set": set,
        "key": key,
        "painting": painting,
        "local_version": region::VERSION,
        "adherence_version": adherence::VERSION,
        "swatch_recipe": colour::SWATCH_RECIPE,
        "defaults": defaults,
        "swatches": look.swatches.iter().map(|s| {
            let mut v = s.json();
            v["painting_sha256"] = json!(painting);
            v["clay_sha256"] = json!(clay);
            v
        }).collect::<Vec<_>>(),
        "overrides": [],
        "suggestions": [],
    })
}

/// The look as `look.draft` takes it back: defaults and swatches.
pub fn draft_json(look: &LookDoc) -> Value {
    let mut defaults = Map::new();
    for (role, p) in &look.defaults {
        let v = if p.reason.is_none() && p.region.is_none() {
            json!(p.material)
        } else {
            json!({"material": p.material, "reason": p.reason, "region": p.region})
        };
        defaults.insert(role.clone(), v);
    }
    json!({"defaults": defaults, "swatches": look.swatches.iter().map(ManualSpec::json).collect::<Vec<_>>()})
}

/// A flat preview of the key view under a document's materials: each
/// pixel the mean colour of its face's material's swatch (a neutral grey
/// without one), shaded by the clay. RGBA8 at the passes' size.
pub fn preview(doc: &Document, built: &Built, p: &Passes, swatches: &Swatches) -> Vec<u8> {
    let names: Vec<String> = built
        .owners
        .iter()
        .map(|o| blockout_build::material_name(doc, &doc.brushes[o.brush], o.role))
        .collect();
    let mean: BTreeMap<&str, [u8; 3]> = names
        .iter()
        .map(|n| {
            let c = swatches.get(n).map_or([150, 150, 150], |s| colour::srgb(s.hist.mean()));
            (n.as_str(), c)
        })
        .collect();
    let mut out = Vec::with_capacity(p.clay.len());
    for (i, &f) in p.faces.iter().enumerate() {
        let clay = &p.clay[i * 4..i * 4 + 3];
        if f == 0 {
            out.extend_from_slice(&[clay[0], clay[1], clay[2], 255]);
            continue;
        }
        let c = mean.get(names[f as usize - 1].as_str()).copied().unwrap_or([150, 150, 150]);
        let shade = (adherence::luma(clay) / 200.0).clamp(0.2, 1.2);
        out.extend(c.iter().map(|v| (f32::from(*v) * shade).round().clamp(0.0, 255.0) as u8));
        out.push(255);
    }
    out
}
