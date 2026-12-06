//! The plan (docs/apps/studio/blockout.md, "The sketch and the plan"):
//! `sources/<map>/plan.yaml`, a top-down frame in world units and the marks
//! drawn on it. Reading a plan takes any field; [`Plan::frame`] and
//! [`Mark::geometry`] refuse what no generation can stand on, naming the
//! mark and the field.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Refusal, Result};

/// The tips a region, a path and a point take (the page's "The tip
/// vocabulary"). A tip in another list is in the wrong section; a tip in
/// none is unread.
pub const REGIONS: [&str; 7] = ["high-ground", "low-ground", "lake", "base", "cover", "open", "spawn"];
pub const PATHS: [&str; 9] = ["cliff", "river", "warthog-loop", "road", "footpath", "bridge", "tunnel", "cave", "boundary"];
pub const POINTS: [&str; 5] = ["sniper-perch", "choke", "power-weapon", "vehicle", "teleporter"];
/// The tips the generator makes brushes of.
pub const SUPPORTED: [&str; 3] = ["cover", "high-ground", "footpath"];

/// A map's plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The map; the block-out it generates into names the same.
    pub map: String,
    /// The frame's lowest corner, world units; default `[0, 0]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f64; 2]>,
    /// The frame's extent, world units.
    pub size: [f64; 2],
    /// `none`; the turned and mirrored halves are not generated yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symmetry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<Mark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<Mark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Mark>,
    /// The reference cards the plan was written from
    /// (docs/apps/studio/visual-bible.md, "For the block-out generator").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references: Option<References>,
}

/// A plan's `references` block: the index revision of the cards a brief
/// was cut from, the cards, and which marks each steers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct References {
    /// The index revision the brief pinned.
    pub index: String,
    pub cards: Vec<String>,
    /// Mark id to the cards (of `cards`) that steer it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_mark: BTreeMap<String, Vec<String>>,
}

/// One mark: a region's outline, a path's points or a point, with its tip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: String,
    pub tip: String,
    /// The owner's words, kept as they were written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// A region's corners, world units, in perimeter order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<[f64; 2]>>,
    /// A path's points, world units, from its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f64; 2]>>,
    /// A point's place, world units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// The top of what the mark makes above `bottom`, world units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// The foot of what the mark makes, world units; default 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f64>,
    /// A path's width, world units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// The brush the mark makes. A brush the block-out already has is
    /// replaced only when it is named here (or the mark made it last time
    /// and nobody has edited it since).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The brush's own materials by role (`floor`, `wall`, `ceiling`, `trim`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub faces: BTreeMap<String, String>,
    /// Every other field, kept: a supported tip refuses them, an unsupported
    /// or unread mark carries them into the receipt.
    #[serde(flatten)]
    pub rest: BTreeMap<String, Value>,
}

/// The three lists a mark is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Regions,
    Paths,
    Points,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Regions, Section::Paths, Section::Points];

    pub fn name(self) -> &'static str {
        match self {
            Section::Regions => "regions",
            Section::Paths => "paths",
            Section::Points => "points",
        }
    }

    /// The field that holds the mark's geometry.
    pub fn field(self) -> &'static str {
        match self {
            Section::Regions => "outline",
            Section::Paths => "points",
            Section::Points => "at",
        }
    }

    /// The tips of the vocabulary this list takes.
    pub fn vocabulary(self) -> &'static [&'static str] {
        match self {
            Section::Regions => &REGIONS,
            Section::Paths => &PATHS,
            Section::Points => &POINTS,
        }
    }

    fn least(self) -> usize {
        match self {
            Section::Regions => 3,
            Section::Paths => 2,
            Section::Points => 1,
        }
    }
}

/// Whether `tip` is in the vocabulary at all.
pub fn known(tip: &str) -> bool {
    Section::ALL.iter().any(|s| s.vocabulary().contains(&tip))
}

impl Plan {
    /// A plan from its YAML text.
    pub fn parse(yaml: &str) -> Result<Plan> {
        serde_yaml_ng::from_str(yaml).map_err(|e| Refusal::new("plan", e.to_string()))
    }

    /// A plan from the socket's JSON: an object, or its YAML text.
    pub fn from_json(v: &Value) -> Result<Plan> {
        match v {
            Value::String(text) => Plan::parse(text),
            other => serde_json::from_value(other.clone()).map_err(|e| Refusal::new("plan", e.to_string())),
        }
    }

    /// The plan as YAML: the same plan gives the same text.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// The marks with their lists, in the plan's order (regions, then
    /// paths, then points).
    pub fn marks(&self) -> impl Iterator<Item = (Section, &Mark)> {
        Section::ALL.into_iter().flat_map(move |s| self.section(s).iter().map(move |m| (s, m)))
    }

    pub fn section(&self, s: Section) -> &[Mark] {
        match s {
            Section::Regions => &self.regions,
            Section::Paths => &self.paths,
            Section::Points => &self.points,
        }
    }

    pub fn section_mut(&mut self, s: Section) -> &mut Vec<Mark> {
        match s {
            Section::Regions => &mut self.regions,
            Section::Paths => &mut self.paths,
            Section::Points => &mut self.points,
        }
    }

    pub fn mark(&self, id: &str) -> Option<(Section, &Mark)> {
        self.marks().find(|(_, m)| m.id == id)
    }

    /// The `references` block, checked: an index revision of 64 hex
    /// digits, at least one card, none twice, and `by_mark` naming marks of
    /// the plan and cards of `cards`.
    pub fn check_references(&self) -> Result<()> {
        let Some(r) = &self.references else { return Ok(()) };
        if r.index.len() != 64 || !r.index.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Refusal::new("references.index", "the index revision a brief pinned: 64 hex digits"));
        }
        if r.cards.is_empty() {
            return Err(Refusal::new("references.cards", "name the cards the brief held"));
        }
        for (i, c) in r.cards.iter().enumerate() {
            if r.cards[..i].contains(c) {
                return Err(Refusal::new("references.cards", format!("{c} is listed twice")));
            }
        }
        for (mark, cards) in &r.by_mark {
            if self.mark(mark).is_none() {
                return Err(Refusal::new(format!("references.by_mark.{mark}"), "no mark of the plan has this id"));
            }
            if let Some(c) = cards.iter().find(|c| !r.cards.contains(c)) {
                return Err(Refusal::new(format!("references.by_mark.{mark}"), format!("{c} is not in references.cards")));
            }
        }
        Ok(())
    }

    /// The frame in hundredths: `[min x, min y, max x, max y]`.
    pub fn frame(&self) -> Result<[i32; 4]> {
        if self.map.trim().is_empty() {
            return Err(Refusal::new("map", "name the map the plan is for"));
        }
        if let Some(s) = self.symmetry.as_deref().filter(|s| *s != "none") {
            return Err(Refusal::new(
                "symmetry",
                format!("{s} is not generated yet; draw every mark and give none"),
            ));
        }
        let origin = xy(self.origin.unwrap_or([0.0, 0.0]), "origin")?;
        let size = xy(self.size, "size")?;
        if size.iter().any(|s| *s <= 0) {
            return Err(Refusal::new("size", "both sides must be positive"));
        }
        Ok([origin[0], origin[1], origin[0] + size[0], origin[1] + size[1]])
    }
}

/// A lowercase identifier of 1 to 31 characters, as brush ids are.
pub fn word<'a>(v: &'a str, at: &str) -> Result<&'a str> {
    let mut chars = v.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if first && rest && v.len() <= 31 {
        Ok(v)
    } else {
        Err(Refusal::new(at, format!("{v:?}: a lowercase identifier of at most 31 characters")))
    }
}

/// A length in world units as whole hundredths. A value off the hundredths
/// is refused, not rounded onto a place the owner did not mark.
pub fn hundredths(v: f64, at: &str) -> Result<i32> {
    if !(v.is_finite() && v.abs() < 10_000.0) {
        return Err(Refusal::new(at, "a finite number in world units"));
    }
    let scaled = v * 100.0;
    if (scaled - scaled.round()).abs() >= 1e-6 {
        return Err(Refusal::new(at, format!("{v}: use steps of 0.01 world units")));
    }
    Ok(scaled.round() as i32)
}

pub fn xy(v: [f64; 2], at: &str) -> Result<[i32; 2]> {
    Ok([hundredths(v[0], at)?, hundredths(v[1], at)?])
}

impl Mark {
    /// The mark's points in hundredths, checked: enough of them, none
    /// repeated, all inside the frame, and a region with an area.
    pub fn geometry(&self, section: Section, frame: [i32; 4]) -> Result<Vec<[i32; 2]>> {
        let field = section.field();
        let at = format!("{}.{field}", self.id);
        let raw: Vec<[f64; 2]> = match section {
            Section::Regions => self.outline.clone().unwrap_or_default(),
            Section::Paths => self.points.clone().unwrap_or_default(),
            Section::Points => self.at.into_iter().collect(),
        };
        if raw.len() < section.least() {
            return Err(Refusal::new(at, format!("at least {} point(s)", section.least())));
        }
        let points = raw.iter().map(|p| xy(*p, &at)).collect::<Result<Vec<_>>>()?;
        for (i, p) in points.iter().enumerate() {
            if points[..i].contains(p) {
                return Err(Refusal::new(at, "a point is repeated"));
            }
            if !(frame[0]..=frame[2]).contains(&p[0]) || !(frame[1]..=frame[3]).contains(&p[1]) {
                return Err(Refusal::new(at, format!("{:?} is outside the plan", raw[i])));
            }
        }
        if section == Section::Regions {
            let area: i64 = points
                .iter()
                .zip(points.iter().cycle().skip(1))
                .map(|(a, b)| i64::from(a[0]) * i64::from(b[1]) - i64::from(a[1]) * i64::from(b[0]))
                .sum();
            if area == 0 {
                return Err(Refusal::new(at, "the region has no area"));
            }
        }
        Ok(points)
    }

    /// The fields this mark has, by name, past `id` and `tip`.
    pub fn fields(&self) -> Vec<&str> {
        let named = [
            ("note", self.note.is_some()),
            ("outline", self.outline.is_some()),
            ("points", self.points.is_some()),
            ("at", self.at.is_some()),
            ("height", self.height.is_some()),
            ("bottom", self.bottom.is_some()),
            ("width", self.width.is_some()),
            ("brush", self.brush.is_some()),
            ("group", self.group.is_some()),
            ("faces", !self.faces.is_empty()),
        ];
        named
            .into_iter()
            .filter(|(_, has)| *has)
            .map(|(k, _)| k)
            .chain(self.rest.keys().map(String::as_str))
            .collect()
    }
}
