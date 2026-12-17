//! Place templates: whole places in local coordinates, a bank the Director
//! reads for ideas (`content/incursion/templates/*.json`, compiled in) and
//! the owner checks and stamps (`director.templates`, `director.template`;
//! docs/apps/studio/director.md, "Templates").
//!
//! A template holds a [`terrain::Spec`] (no cells) and [`site::Spec`]s in
//! local world units, origin at the place's south-west corner. Materials
//! may be roles (`role:ground.grass`); [`instantiate`] resolves them for a
//! map and moves everything to a lattice cell and a height.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

use super::terrain::{self, Feature};
use super::site;

/// The `format` the bank's files carry.
const FORMAT: &str = "incursion-templates/1";
/// The role a material names after this prefix.
const ROLE: &str = "role:";
/// Slack, in wu, for a point on the footprint's edge.
const EDGE: f32 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Region,
    Join,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Region => "region",
            Kind::Join => "join",
        }
    }
}

/// The ground a template covers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Footprint {
    /// Width and height in lattice cells of 32 wu.
    pub cells: [u32; 2],
    pub relief_wu: f32,
}

/// A structure: a [`site::Spec`] with a name for the place's own use.
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateSite {
    pub id: String,
    pub note: String,
    pub spec: site::Spec,
}

impl<'de> Deserialize<'de> for TemplateSite {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut v = Value::deserialize(d)?;
        let obj = v.as_object_mut().ok_or_else(|| D::Error::custom("a site is an object"))?;
        let mut text = |k: &str| match obj.remove(k) {
            Some(Value::String(s)) => Ok(s),
            _ => Err(D::Error::custom(format!("a site's `{k}` is a string"))),
        };
        let (id, note) = (text("id")?, text("note")?);
        let spec = serde_json::from_value(v)
            .map_err(|e| D::Error::custom(format!("site {id}: {e}")))?;
        Ok(TemplateSite { id, note, spec })
    }
}

impl Serialize for TemplateSite {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut v = serde_json::to_value(&self.spec).map_err(serde::ser::Error::custom)?;
        v["id"] = json!(self.id);
        v["note"] = json!(self.note);
        v.serialize(s)
    }
}

/// Where a place meets a neighbour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Join {
    /// `n`, `e`, `s` or `w`.
    pub edge: String,
    pub at: [f32; 2],
    pub z: f32,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    #[serde(default)]
    pub inspired_by: Vec<String>,
    #[serde(default)]
    pub pitch: String,
    #[serde(default)]
    pub faction: String,
    pub footprint: Footprint,
    #[serde(default)]
    pub sketch: Vec<String>,
    pub terrain: terrain::Spec,
    #[serde(default)]
    pub sites: Vec<TemplateSite>,
    #[serde(default)]
    pub joins: Vec<Join>,
    #[serde(default)]
    pub lines: Value,
    #[serde(default)]
    pub order: Value,
    #[serde(default)]
    pub encounters: Value,
    #[serde(default)]
    pub knobs: Value,
    #[serde(default)]
    pub checks: Value,
}

impl Template {
    /// The order's `text`, or empty.
    pub fn order_text(&self) -> &str {
        self.order.get("text").and_then(Value::as_str).unwrap_or("")
    }

    /// Footprint cells across, then up.
    pub fn size(&self) -> (u32, u32) {
        (self.footprint.cells[0], self.footprint.cells[1])
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    theme: String,
    templates: Vec<Template>,
}

/// A file's theme and templates.
pub fn parse(text: &str) -> Result<(String, Vec<Template>), String> {
    let file: File = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if file.format != FORMAT {
        return Err(format!("format {:?}, not {FORMAT:?}", file.format));
    }
    Ok((file.theme, file.templates))
}

const FILES: [&str; 5] = [
    include_str!("../../../../../content/incursion/templates/highlands.json"),
    include_str!("../../../../../content/incursion/templates/coasts.json"),
    include_str!("../../../../../content/incursion/templates/unsc.json"),
    include_str!("../../../../../content/incursion/templates/relics.json"),
    include_str!("../../../../../content/incursion/templates/links.json"),
];

/// Every template of the bank, with its theme, in file order.
pub fn load() -> Vec<(String, Template)> {
    FILES
        .iter()
        .flat_map(|t| {
            let (theme, list) = parse(t)
                .unwrap_or_else(|e| panic!("a built-in template file does not parse: {e}"));
            list.into_iter().map(move |t| (theme.clone(), t))
        })
        .collect()
}

/// A template of the bank by id, with its theme.
pub fn find(id: &str) -> Option<(String, Template)> {
    load().into_iter().find(|(_, t)| t.id == id)
}

/// The map's role table over the default one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roles(pub BTreeMap<String, String>);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleFile {
    map: String,
    roles: BTreeMap<String, String>,
}

const DEFAULT_ROLES: &str = include_str!("../../assets/director/roles/default.json");
const MAP_ROLES: [&str; 1] = [include_str!("../../assets/director/roles/coagulation.json")];

fn role_file(text: &str) -> RoleFile {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("a built-in role table does not parse: {e}"))
}

/// The roles of a map, by name, case-insensitive; the name may be a path
/// (`scenarios\...\coagulation`): its last part counts. An unknown map
/// gets the default table.
pub fn roles_for(map: &str) -> Roles {
    let last = map.rsplit(['\\', '/']).next().unwrap_or(map);
    let last = last.strip_suffix(".map").unwrap_or(last).trim();
    let mut table = role_file(DEFAULT_ROLES).roles;
    if let Some(file) = MAP_ROLES
        .iter()
        .map(|t| role_file(t))
        .find(|f| f.map.eq_ignore_ascii_case(last))
    {
        table.extend(file.roles);
    }
    // A built starter map reports its own name through edit.map. Use the
    // same shader paths the builder keeps, even when its base differs.
    if starter_map::TEMPLATES.iter().any(|(name, _)| name.eq_ignore_ascii_case(last)) {
        let template = starter_map::Template::named(last).expect("valid built-in map template");
        for (role, path) in template.multiplayer.roles {
            table.insert(role, format!("shad:{path}"));
        }
    }
    if last.eq_ignore_ascii_case("incursion") {
        // This live material comes from the installed Zanzibar map.
        table.insert("ground.sand".into(), agent_proto::hot::BEACH_SAND.into());
    }
    Roles(table)
}

impl Roles {
    /// `material` itself, or for `role:<name>` the name's material.
    pub fn resolve(&self, material: &str) -> Result<String, String> {
        let Some(name) = material.strip_prefix(ROLE) else {
            return Ok(material.to_owned());
        };
        self.0.get(name).cloned().ok_or_else(|| {
            let known: Vec<&str> = self.0.keys().map(String::as_str).collect();
            format!("unknown role `{name}` (the table has {})", known.join(", "))
        })
    }
}

/// A template placed: specs ready for `terrain::run` and `site::run`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    pub terrain: terrain::Spec,
    /// `(site id, spec)`.
    pub sites: Vec<(String, site::Spec)>,
}

/// Moves a feature by `(dx, dy)` and its absolute heights by `dz`. A hill's
/// or ridge's height and a basin's depth are relative and stay.
fn shift(f: &mut Feature, dx: f32, dy: f32, dz: f32) {
    let mv = |p: &mut [f32; 2]| {
        p[0] += dx;
        p[1] += dy;
    };
    match f {
        Feature::Hill { at, .. } | Feature::Hole { at, .. } | Feature::Basin { at, .. } => mv(at),
        Feature::Pad { at, z, .. } | Feature::Terrace { at, z, .. } => {
            mv(at);
            *z += dz;
        }
        Feature::Ramp { from, to, .. } => {
            for p in [from, to] {
                p[0] += dx;
                p[1] += dy;
                p[2] += dz;
            }
        }
        Feature::Road { points, z, .. } => {
            points.iter_mut().for_each(mv);
            if let Some(z) = z {
                z[0] += dz;
                z[1] += dz;
            }
        }
        Feature::Ridge { from, to, .. } => {
            mv(from);
            mv(to);
        }
    }
}

/// The xy points a feature names.
fn points(f: &Feature) -> Vec<[f32; 2]> {
    match f {
        Feature::Hill { at, .. }
        | Feature::Pad { at, .. }
        | Feature::Hole { at, .. }
        | Feature::Basin { at, .. }
        | Feature::Terrace { at, .. } => vec![*at],
        Feature::Ramp { from, to, .. } => vec![[from[0], from[1]], [to[0], to[1]]],
        Feature::Road { points, .. } => points.clone(),
        Feature::Ridge { from, to, .. } => vec![*from, *to],
    }
}

/// The template on lattice cell `cell` (its south-west corner), `z` wu up,
/// its roles resolved.
pub fn instantiate(t: &Template, cell: [i32; 2], z: f32, roles: &Roles) -> Result<Stamp, String> {
    let (w, h) = t.size();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > terrain::MAX_CELLS as u64 {
        return Err(format!(
            "{}: a footprint of {w} x {h} cells is not 1 to {} cells",
            t.id,
            terrain::MAX_CELLS
        ));
    }
    if cell[0].checked_add(w as i32 - 1).is_none() || cell[1].checked_add(h as i32 - 1).is_none() {
        return Err(format!("{}: footprint at {cell:?} exceeds the lattice", t.id));
    }
    let (dx, dy) = (terrain::SIZE * cell[0] as f32, terrain::SIZE * cell[1] as f32);
    let role = |what: String, material: &str| {
        roles.resolve(material).map_err(|e| format!("{}: {what}: {e}", t.id))
    };

    let mut ground = t.terrain.clone();
    ground.noise_origin = [dx, dy];
    ground.cells = (0..w as i32)
        .flat_map(|i| (0..h as i32).map(move |j| [cell[0] + i, cell[1] + j]))
        .collect();
    ground.base += z;
    ground.features.iter_mut().for_each(|f| shift(f, dx, dy, z));
    let m = &mut ground.materials;
    m.flat = role("terrain.materials.flat".to_owned(), &m.flat)?;
    m.steep = role("terrain.materials.steep".to_owned(), &m.steep)?;
    if let Some(road) = &m.road {
        m.road = Some(role("terrain.materials.road".to_owned(), road)?);
    }
    if let Some(peak) = &m.peak {
        m.peak = Some(role("terrain.materials.peak".to_owned(), peak)?);
    }
    if let Some(pz) = &mut m.peak_z {
        *pz += z;
    }

    let mut sites = Vec::with_capacity(t.sites.len());
    for s in &t.sites {
        let mut spec = s.spec.clone();
        spec.at = [spec.at[0] + dx, spec.at[1] + dy];
        let m = &mut spec.materials;
        for (name, slot) in [
            ("wall", &mut m.wall),
            ("floor", &mut m.floor),
            ("trim", &mut m.trim),
            ("rock", &mut m.rock),
        ] {
            *slot = role(format!("sites.{}.materials.{name}", s.id), slot)?;
        }
        sites.push((s.id.clone(), spec));
    }
    Ok(Stamp { terrain: ground, sites })
}

/// What [`check`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub id: String,
    pub errors: Vec<String>,
    pub terrain: Option<terrain::Report>,
    pub sites: Vec<(String, site::Report)>,
}

impl Check {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }

    /// `{id, ok, errors, terrain, sites: [{id, report}]}`.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "ok": self.ok(),
            "errors": self.errors,
            "terrain": self.terrain,
            "sites": self.sites.iter().map(|(id, r)| json!({"id": id, "report": r})).collect::<Vec<_>>(),
        })
    }
}

/// Whether `(x, y)` is on the footprint of `w` x `h` cells.
fn inside(p: [f32; 2], w: u32, h: u32) -> bool {
    let (mx, my) = (w as f32 * terrain::SIZE, h as f32 * terrain::SIZE);
    p[0].is_finite()
        && p[1].is_finite()
        && p[0] >= -EDGE
        && p[1] >= -EDGE
        && p[0] <= mx + EDGE
        && p[1] <= my + EDGE
}

/// Everything wrong with a template, every error named: the footprint, every
/// point inside it, the joins on their edges, then the builders at cell
/// `[0, 0]`, height 0, and every road drivable. Never panics.
pub fn check(t: &Template, roles: &Roles) -> Check {
    let mut out = Check { id: t.id.clone(), errors: Vec::new(), terrain: None, sites: Vec::new() };
    let (w, h) = t.size();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > terrain::MAX_CELLS as u64 {
        out.errors.push(format!(
            "footprint: {w} x {h} cells is not 1 to {} cells",
            terrain::MAX_CELLS
        ));
    }
    for (n, f) in t.terrain.features.iter().enumerate() {
        for p in points(f) {
            if !inside(p, w, h) {
                out.errors.push(format!(
                    "terrain.features[{n}]: [{}, {}] is outside the footprint of {w} x {h} cells",
                    p[0], p[1]
                ));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for s in &t.sites {
        if !seen.insert(s.id.as_str()) {
            out.errors.push(format!("sites: the id {} is used twice", s.id));
        }
        if !inside(s.spec.at, w, h) {
            out.errors.push(format!(
                "sites.{}: at [{}, {}] is outside the footprint of {w} x {h} cells",
                s.id, s.spec.at[0], s.spec.at[1]
            ));
        }
    }
    let (mx, my) = (w as f32 * terrain::SIZE, h as f32 * terrain::SIZE);
    for (n, j) in t.joins.iter().enumerate() {
        if !inside(j.at, w, h) {
            out.errors.push(format!(
                "joins[{n}]: at [{}, {}] is outside the footprint of {w} x {h} cells",
                j.at[0], j.at[1]
            ));
        }
        let on = match j.edge.as_str() {
            "n" => (j.at[1] - my).abs() <= EDGE,
            "s" => j.at[1].abs() <= EDGE,
            "e" => (j.at[0] - mx).abs() <= EDGE,
            "w" => j.at[0].abs() <= EDGE,
            other => {
                out.errors.push(format!("joins[{n}]: the edge {other:?} is not n, e, s or w"));
                continue;
            }
        };
        if !on {
            out.errors.push(format!(
                "joins[{n}]: at [{}, {}] is not on the {} edge",
                j.at[0], j.at[1], j.edge
            ));
        }
    }

    let stamp = match instantiate(t, [0, 0], 0.0, roles) {
        Ok(s) => s,
        Err(e) => {
            out.errors.push(e);
            return out;
        }
    };
    match terrain::build(&stamp.terrain, "check", None) {
        Ok(built) => {
            if !built.report.drivable {
                let worst = built
                    .report
                    .roads
                    .iter()
                    .map(|r| r.max_grade_deg)
                    .fold(0.0f32, f32::max);
                out.errors.push(format!(
                    "terrain: a road is not drivable (steepest {worst:.1} degrees)"
                ));
            }
            if let Some(wall) = &built.wall
                && !stamp.terrain.allow_walls
            {
                out.errors.push(format!("terrain: the build has walls: {wall}"));
            }
            out.terrain = Some(built.report);
        }
        Err(e) => out.errors.push(format!("terrain: {e}")),
    }
    for (id, spec) in &stamp.sites {
        match site::build(spec, "check", None) {
            Ok(built) => out.sites.push((id.clone(), built.report)),
            Err(e) => out.errors.push(format!("sites.{id}: {e}")),
        }
    }
    out
}

/// The line the Director's first message carries.
pub fn first_message_line() -> String {
    format!(
        "templates: {} in the bank (director.templates lists them, {{id}} gives one whole): ideas for a place of your own, built with director.terrain and director.site",
        load().len()
    )
}

#[cfg(test)]
mod tests;
