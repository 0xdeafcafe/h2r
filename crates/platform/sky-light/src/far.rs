//! Far models and far geometry of a 3D sky preset
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Far models and
//! geometry"): a painted element of a retail sky (a carrier, a skyline, a
//! bridge, a fleet) becomes the real retail model or structure it was
//! painted from, standing far out in the sky.
//!
//! A preset's `far` list holds one [`Far`] per element:
//!
//! ```yaml
//! far:
//!   - source: {model: 'scenarios\objects\covenant\military\capital_ship\capital_ship'}
//!     from_map: 05a_deltaapproach
//!     replaces: ['scenarios\skies\solo\deltatemple\shaders\capital_ship']
//!     place: survey
//!   - source: {structure: {map: 03b_newmombasa, bsp: 'scenarios\solo\03b_newmombasa\earthcity_4'}}
//!     replaces: ['scenarios\skies\solo\earthcity\shaders\nm_bridge']
//!     place: {yaw: 200, pitch: 2, distance_km: 6, scale: 1}
//!     lod: 2
//! ```
//!
//! | Key | Holds |
//! |---|---|
//! | `source` | `model`: an object tag path (a `scen`, `vehi` ...) of `from_map`; or `structure`: a BSP of a map (`map`, `bsp` as a tag path or its last segment, `clusters` to draw, else all) |
//! | `from_map` | the installed map the model is read from (a structure names its own `map`) |
//! | `replaces` | painted sky part shaders hidden while the far item is loaded |
//! | `place` | `survey` (the painted parts it replaces say where and how big) or `{yaw, pitch, distance_km, scale, roll}` |
//! | `lod` | detail dropped, 0 (full) to 4 (least); models default 0, structures 2 |
//!
//! [`resolve`] turns the list into [`FarItem`]s the renderer takes. The
//! preset ships names and numbers, never a model: the source is read from
//! the user's own installed maps.

use serde::{Deserialize, Serialize};

use crate::sky3d::{self, SurveyPart};

mod fit;
pub use fit::{Anchors, Silhouette};

/// Most far items in a preset.
pub const MAX_FAR: usize = 8;

/// The most detail levels dropped.
pub const LOD_MAX: u8 = 4;

/// Most clusters a structure source names.
pub const MAX_CLUSTERS: usize = 4096;

/// A structure source: a BSP of an installed map, whole or by clusters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StructureSource {
    /// The map the BSP is read from.
    pub map: String,
    /// The structure BSP tag, by its path or its last segment.
    pub bsp: String,
    /// The clusters to draw; none given draws every cluster in view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clusters: Option<Vec<u16>>,
}

/// Where a far item's art comes from: exactly one of the two keys.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FarSource {
    /// An object tag path of `from_map`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structure: Option<StructureSource>,
}

/// The `survey` word of `place`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurveyWord {
    Survey,
}

/// Numbers that place a far item.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stand {
    /// Degrees: the direction the item stands in.
    pub yaw: f32,
    pub pitch: f32,
    /// Where it stands, km from the eye.
    pub distance_km: f32,
    /// The source's size as it is authored (1: its own).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale: f32,
    /// Degrees about the line of sight.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub roll: f32,
}

fn one() -> f32 {
    1.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// How a far item is placed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FarPlace {
    /// Where the loaded sky paints the parts it replaces, as big as they.
    Survey(SurveyWord),
    Fixed(Stand),
}

impl Default for FarPlace {
    fn default() -> Self {
        Self::Survey(SurveyWord::Survey)
    }
}

/// One far item of a preset.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Far {
    pub source: FarSource,
    /// The installed map a model is read from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_map: Option<String>,
    /// Painted sky part shaders (tag paths) this item stands in for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
    pub place: FarPlace,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lod: Option<u8>,
}

fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// A tag path's last segment, lower case.
pub fn leaf(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase()
}

fn in_range(what: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if v.is_finite() && (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("{what} must be a number from {lo} to {hi}, not {v}")) }
}

impl Far {
    /// The kind of source this item names, or why it names none.
    pub fn kind(&self) -> Result<FarKind, String> {
        match (&self.source.model, &self.source.structure) {
            (Some(path), None) => {
                if blank(path) {
                    return Err("source.model names a tag path".into());
                }
                let map = self.from_map.as_deref().filter(|m| !blank(m)).ok_or("a far model names the map it is read from (from_map)")?;
                Ok(FarKind::Model { path: path.trim().to_owned(), map: map.trim().to_owned() })
            }
            (None, Some(s)) => {
                if blank(&s.map) || blank(&s.bsp) {
                    return Err("source.structure names a map and a bsp".into());
                }
                if let Some(c) = &s.clusters {
                    if c.is_empty() || c.len() > MAX_CLUSTERS {
                        return Err(format!("source.structure.clusters lists 1 to {MAX_CLUSTERS} clusters"));
                    }
                }
                Ok(FarKind::Structure { map: s.map.trim().to_owned(), bsp: s.bsp.trim().to_owned(), clusters: s.clusters.clone() })
            }
            _ => Err("a far item's source is exactly one of model and structure".into()),
        }
    }

    /// The item's source, numbers and names in range.
    pub fn check(&self) -> Result<(), String> {
        let kind = self.kind()?;
        if let Some(lod) = self.lod {
            if lod > LOD_MAX {
                return Err(format!("lod must be 0 to {LOD_MAX}, not {lod}"));
            }
        }
        if self.replaces.len() > 16 || self.replaces.iter().any(|r| blank(r)) {
            return Err("replaces lists at most 16 painted part shaders, none blank".into());
        }
        if let FarPlace::Fixed(s) = self.place {
            in_range("place.yaw", s.yaw, -360.0, 360.0)?;
            in_range("place.pitch", s.pitch, -90.0, 90.0)?;
            in_range("place.distance_km", s.distance_km, 0.05, 1_000_000.0)?;
            in_range("place.scale", s.scale, 0.0001, 10_000.0)?;
            in_range("place.roll", s.roll, -180.0, 180.0)?;
        } else if self.replaces.is_empty() {
            return Err(format!("a {} placed by survey replaces a painted part to survey", kind.name()));
        }
        Ok(())
    }

    /// The detail dropped, the kind's usual when none is given.
    pub fn lod_or_default(&self, kind: &FarKind) -> u8 {
        self.lod.unwrap_or(match kind {
            FarKind::Model { .. } => 0,
            FarKind::Structure { .. } => 2,
        })
    }
}

/// What a far item draws.
#[derive(Clone, Debug, PartialEq)]
pub enum FarKind {
    Model { path: String, map: String },
    Structure { map: String, bsp: String, clusters: Option<Vec<u16>> },
}

impl FarKind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Model { .. } => "model",
            Self::Structure { .. } => "structure",
        }
    }

    /// The map the art is read from.
    pub fn map(&self) -> &str {
        match self {
            Self::Model { map, .. } | Self::Structure { map, .. } => map,
        }
    }

    /// A key that names the art alone (the cache's): the same source placed
    /// twice shares one load.
    pub fn key(&self) -> String {
        match self {
            Self::Model { path, map } => format!("model:{}:{}", map.to_ascii_lowercase(), path.to_ascii_lowercase()),
            Self::Structure { map, bsp, clusters } => {
                let mut c = clusters.clone().unwrap_or_default();
                c.sort_unstable();
                format!("structure:{}:{}:{c:?}", map.to_ascii_lowercase(), bsp.to_ascii_lowercase())
            }
        }
    }
}

/// How far a resolved item stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FarDistance {
    /// Km from the eye, as written.
    Km(f32),
    /// Far enough that the source's bounding sphere subtends this angular
    /// radius (radians): the size of the painted parts it replaces.
    Subtends(f32),
}

/// A far item as the renderer takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct FarItem {
    /// Its place in the preset's list.
    pub index: usize,
    pub kind: FarKind,
    /// The painted part shaders hidden while it is loaded.
    pub replaces: Vec<String>,
    /// Degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub distance: FarDistance,
    /// A fixed item's scale; 1 for a surveyed one.
    pub scale: f32,
    pub lod: u8,
    /// The painted silhouette a survey-placed item is fitted to (`None`: a
    /// fixed item, or a painted part whose drawn texels are not known).
    pub anchors: Option<Anchors>,
}

impl FarItem {
    /// The unit direction the item stands in.
    pub fn direction(&self) -> [f32; 3] {
        let (y, p) = (self.yaw.to_radians(), self.pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    /// This item turned to fit the painted silhouette it replaces
    /// ([`Anchors::fit`]) for a model that shows `model` broadside: its roll
    /// is the fit. An item with no anchors is as it is; an unstable fit is
    /// the refusal, by name.
    pub fn fitted(&self, model: Silhouette) -> Result<Self, String> {
        let Some(anchors) = self.anchors else { return Ok(self.clone()) };
        let roll = anchors.fit(model).map_err(|why| format!("far {}: {why}", name_of(&self.kind)))?;
        Ok(Self { roll: roll.to_degrees(), ..self.clone() })
    }

    /// Whether the painted part with shader `shader` is one it replaces.
    pub fn replaces_part(&self, shader: &str) -> bool {
        self.replaces.iter().any(|r| same_part(r, shader))
    }
}

/// Whether two shader names are one painted part: by the whole tag path
/// (any case and slash) when both have one, else by the last segment (a
/// name written without its path, as an old save or a short preset has it).
/// Skies share last segments (`moon`, `capital_ship`) for different art.
pub fn same_part(a: &str, b: &str) -> bool {
    let whole = |s: &str| s.to_ascii_lowercase().replace('/', "\\");
    let (a, b) = (whole(a), whole(b));
    if a.contains('\\') && b.contains('\\') { a == b } else { leaf(&a) == leaf(&b) }
}

/// The far list checked: its length, each item, and that no painted part is
/// replaced by two.
pub fn check(far: &[Far]) -> Result<(), String> {
    if far.len() > MAX_FAR {
        return Err(format!("a preset has at most {MAX_FAR} far items"));
    }
    let mut seen: Vec<String> = Vec::new();
    for (i, f) in far.iter().enumerate() {
        f.check().map_err(|e| format!("far[{i}]: {e}"))?;
        for r in &f.replaces {
            let l = leaf(r);
            if seen.contains(&l) {
                return Err(format!("far[{i}]: {l} is replaced by an earlier far item"));
            }
            seen.push(l);
        }
    }
    Ok(())
}

/// Studio's check of a preset's far list against the level's sky survey
/// `parts` at pick: each survey-placed item whose painted parts are in the
/// sky must have a stable silhouette to fit ([`Anchors::of`]). The first
/// that has not is the refusal, by name, so the pick fails in Studio and no
/// map holds a model the game cannot turn to fit. An item whose parts the
/// sky does not paint, or whose silhouette is not known, is not refused
/// here.
pub fn check_anchors(far: &[Far], parts: &[SurveyPart]) -> Result<(), String> {
    for (i, f) in far.iter().enumerate() {
        if !matches!(f.place, FarPlace::Survey(_)) {
            continue;
        }
        let held: Vec<&SurveyPart> = parts.iter().filter(|p| f.replaces.iter().any(|r| same_part(r, &p.shader))).collect();
        if held.is_empty() {
            continue;
        }
        Anchors::of(&held).map_err(|why| format!("far[{i}]: the painted part {}: {why}", f.replaces.join(", ")))?;
    }
    Ok(())
}

/// Whether any far item is placed by survey.
pub fn needs_survey(far: &[Far]) -> bool {
    far.iter().any(|f| matches!(f.place, FarPlace::Survey(_)))
}

/// The far items the renderer takes, and what was said of each. `parts` is
/// the loaded sky's survey. A fixed item stands where it is told, whether
/// the sky paints its parts or not. A survey-placed item stands where the
/// parts it replaces are painted (their drawn directions' centre) as big as
/// they; if the loaded sky holds none of them, the item is left out (the
/// sky is not the preset's art) and said.
pub fn resolve(far: &[Far], parts: &[SurveyPart]) -> (Vec<FarItem>, Vec<String>) {
    let mut said = Vec::new();
    let mut out = Vec::new();
    for (index, f) in far.iter().enumerate() {
        let kind = match f.kind() {
            Ok(k) => k,
            Err(why) => {
                said.push(format!("far[{index}]: {why}"));
                continue;
            }
        };
        let lod = f.lod_or_default(&kind);
        let mut anchors = None;
        let (yaw, pitch, roll, distance, scale) = match f.place {
            FarPlace::Fixed(s) => (s.yaw, s.pitch, s.roll, FarDistance::Km(s.distance_km), s.scale),
            FarPlace::Survey(_) => {
                let held: Vec<&SurveyPart> =
                    parts.iter().filter(|p| !p.directions.is_empty() && f.replaces.iter().any(|r| same_part(r, &p.shader))).collect();
                if held.is_empty() {
                    said.push(format!("far {} {}: the loaded sky paints none of the parts it replaces", kind.name(), name_of(&kind)));
                    continue;
                }
                anchors = match Anchors::of(&held) {
                    Ok(a) => a,
                    Err(why) => {
                        said.push(format!("far {} {}: {why}", kind.name(), name_of(&kind)));
                        continue;
                    }
                };
                let merged = SurveyPart {
                    shader: String::new(),
                    directions: held.iter().flat_map(|p| p.directions.iter().copied()).collect(),
                    colour: [0.0; 3],
                    coverage: held.iter().map(|p| p.coverage).fold(0.0, f32::max),
                    drawn: held.iter().flat_map(|p| p.drawn.iter().copied()).collect(),
                    bitmap: None,
                };
                let (c, r) = sky3d::disc_of(&merged);
                let yaw = c[1].atan2(c[0]).to_degrees();
                let pitch = c[2].clamp(-1.0, 1.0).asin().to_degrees();
                (yaw, pitch, 0.0, FarDistance::Subtends(r.clamp(0.05f32.to_radians(), 60.0f32.to_radians())), 1.0)
            }
        };
        said.push(format!("far {} {}", kind.name(), name_of(&kind)));
        out.push(FarItem { index, kind, replaces: f.replaces.clone(), yaw, pitch, roll, distance, scale, lod, anchors });
    }
    (out, said)
}

fn name_of(kind: &FarKind) -> String {
    match kind {
        FarKind::Model { path, .. } => leaf(path),
        FarKind::Structure { bsp, .. } => leaf(bsp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::SkyPreset;

    const CARRIER: &str = r"scenarios\skies\solo\deltatemple\shaders\capital_ship";
    const SHIP: &str = r"scenarios\objects\covenant\military\capital_ship\capital_ship";

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    /// A painted quad `h` degrees half-size at (`yaw`, `pitch`).
    fn quad(shader: &str, yaw: f32, pitch: f32, h: f32) -> SurveyPart {
        let directions = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(a, b)| dir(yaw + a / pitch.to_radians().cos(), pitch + b)).to_vec();
        SurveyPart { shader: shader.into(), directions, colour: [0.5; 3], coverage: 0.8, drawn: Vec::new(), bitmap: None }
    }

    fn ship() -> Far {
        Far {
            source: FarSource { model: Some(SHIP.into()), structure: None },
            from_map: Some("05a_deltaapproach".into()),
            replaces: vec![CARRIER.into()],
            place: FarPlace::default(),
            lod: None,
        }
    }

    fn city() -> Far {
        Far {
            source: FarSource {
                model: None,
                structure: Some(StructureSource { map: "03b_newmombasa".into(), bsp: r"scenarios\solo\03b_newmombasa\earthcity_4".into(), clusters: None }),
            },
            from_map: None,
            replaces: vec![r"scenarios\skies\solo\earthcity\shaders\nm_bridge".into()],
            place: FarPlace::Fixed(Stand { yaw: 200.0, pitch: 2.0, distance_km: 6.0, scale: 1.0, roll: 0.0 }),
            lod: None,
        }
    }

    fn preset_with(far: &str) -> Result<SkyPreset, String> {
        SkyPreset::parse(&format!("format: 1\nlabel: x\nfar:\n{far}"))
    }

    #[test]
    fn a_far_list_round_trips_through_the_presets_yaml() {
        let text = format!(
            "  - source: {{model: '{SHIP}'}}\n    from_map: 05a_deltaapproach\n    replaces: ['{CARRIER}']\n    place: survey\n  - source: {{structure: {{map: 03b_newmombasa, bsp: earthcity_4, clusters: [3, 1]}}}}\n    replaces: [nm_bridge]\n    place: {{yaw: 200, pitch: 2, distance_km: 6}}\n    lod: 3\n"
        );
        let p = preset_with(&text).unwrap();
        assert_eq!(p.far.len(), 2);
        assert_eq!(p.far[0], ship());
        assert_eq!(p.far[1].place, FarPlace::Fixed(Stand { yaw: 200.0, pitch: 2.0, distance_km: 6.0, scale: 1.0, roll: 0.0 }));
        assert_eq!(p.far[1].lod, Some(3));
        assert_eq!(SkyPreset::parse(&p.to_yaml()), Ok(p.clone()));
        // A preset with no far list writes none.
        assert!(!SkyPreset::parse("format: 1\nlabel: x\n").unwrap().to_yaml().contains("far"));
    }

    #[test]
    fn a_bad_far_item_is_refused() {
        let ok = format!("  - source: {{model: '{SHIP}'}}\n    from_map: m\n    replaces: [a]\n");
        assert!(preset_with(&ok).is_ok());
        for bad in [
            // No source, two sources, a blank one.
            "  - replaces: [a]\n".to_owned(),
            "  - source: {model: x, structure: {map: m, bsp: b}}\n    from_map: m\n    replaces: [a]\n".to_owned(),
            "  - source: {model: ' '}\n    from_map: m\n    replaces: [a]\n".to_owned(),
            // A model with no map; a structure with no bsp; empty clusters.
            "  - source: {model: x}\n    replaces: [a]\n".to_owned(),
            "  - source: {structure: {map: m}}\n    replaces: [a]\n".to_owned(),
            "  - source: {structure: {map: m, bsp: b, clusters: []}}\n    place: {yaw: 0, pitch: 0, distance_km: 5}\n".to_owned(),
            // Survey with nothing to survey; numbers out of range; unknown keys.
            "  - source: {model: x}\n    from_map: m\n".to_owned(),
            "  - source: {model: x}\n    from_map: m\n    place: {yaw: 0, pitch: 95, distance_km: 5}\n".to_owned(),
            "  - source: {model: x}\n    from_map: m\n    place: {yaw: 0, pitch: 0, distance_km: 0}\n".to_owned(),
            "  - source: {model: x}\n    from_map: m\n    place: {yaw: 0, pitch: 0, distance_km: 5, scale: 0}\n".to_owned(),
            "  - source: {model: x}\n    from_map: m\n    replaces: [a]\n    lod: 9\n".to_owned(),
            "  - source: {model: x}\n    from_map: m\n    replaces: [a]\n    glow: 1\n".to_owned(),
            "  - source: {model: x}\n    from_map: m\n    replaces: [a]\n    place: sideways\n".to_owned(),
            // Two items replacing one painted part.
            "  - source: {model: x}\n    from_map: m\n    replaces: [a]\n  - source: {model: y}\n    from_map: m\n    replaces: ['q\\A']\n".to_owned(),
        ] {
            assert!(preset_with(&bad).is_err(), "{bad}");
        }
        let many: String = (0..=MAX_FAR).map(|i| format!("  - source: {{model: x}}\n    from_map: m\n    replaces: [p{i}]\n")).collect();
        assert!(preset_with(&many).is_err());
    }

    /// A survey-placed item stands where its replaced part is painted and
    /// subtends its size; a fixed one stands where it is told.
    #[test]
    fn a_survey_item_stands_where_its_painted_part_is() {
        let parts = vec![quad(CARRIER, 120.0, 25.0, 4.0), quad("other", 10.0, 10.0, 30.0)];
        let (items, said) = resolve(&[ship()], &parts);
        assert_eq!(items.len(), 1, "{said:?}");
        let it = &items[0];
        assert!((it.yaw - 120.0).abs() < 0.5 && (it.pitch - 25.0).abs() < 0.5, "{it:?}");
        let FarDistance::Subtends(r) = it.distance else { panic!("survey subtends") };
        assert!(r > 2.0f32.to_radians() && r < 8.0f32.to_radians(), "{r}");
        assert_eq!((it.index, it.lod, it.scale), (0, 0, 1.0));
        // By the whole name (any case or slash); a bare name by its last segment.
        assert!(it.replaces_part(CARRIER) && it.replaces_part(&CARRIER.to_ascii_uppercase().replace('\\', "/")) && it.replaces_part("CAPITAL_SHIP") && !it.replaces_part("other"));
        assert!(!it.replaces_part("Other\\Shaders\\CAPITAL_SHIP"), "another sky's part with the same last segment is another part");
        let (fixed, _) = resolve(&[city()], &[]);
        assert_eq!(fixed[0].distance, FarDistance::Km(6.0));
        assert_eq!(fixed[0].lod, 2, "a structure drops detail unless told");
        let d = fixed[0].direction();
        assert!((d[2] - 2.0f32.to_radians().sin()).abs() < 1e-5);
    }

    /// A painted part whose drawn texels are known gives its item anchors,
    /// which turn the item to the painted ship's angle; an unstable one is
    /// left out and said, and Studio refuses the pick by name.
    #[test]
    fn a_survey_item_is_fitted_to_its_painted_silhouette() {
        let mut part = quad(CARRIER, 120.0, 25.0, 4.0);
        // A ship 6 degrees long and 2 wide, level with the horizon.
        for i in -6..=6 {
            for j in -2..=2 {
                part.drawn.push(dir(120.0 + i as f32 / 25.0f32.to_radians().cos(), 25.0 + j as f32));
            }
        }
        let (items, said) = resolve(&[ship()], std::slice::from_ref(&part));
        assert_eq!(items.len(), 1, "{said:?}");
        let anchors = items[0].anchors.expect("a known silhouette has anchors");
        assert!(anchors.angle.abs() < 0.1 && anchors.aspect() > 2.0, "{anchors:?}");
        let fitted = items[0].fitted(Silhouette { forward: 30.0, up: 8.0 }).unwrap();
        assert!(fitted.roll.abs() < 6.0, "{}", fitted.roll);
        // A model of another shape is refused by name.
        assert!(items[0].fitted(Silhouette { forward: 10.0, up: 10.0 }).unwrap_err().contains("capital_ship"));
        check_anchors(&[ship()], std::slice::from_ref(&part)).unwrap();
        // A line of texels is refused at pick and left out at resolve.
        let mut line = quad(CARRIER, 120.0, 25.0, 4.0);
        line.drawn = (0..40).map(|i| dir(120.0 + i as f32 * 0.1, 0.0)).collect();
        let why = check_anchors(&[ship()], std::slice::from_ref(&line)).unwrap_err();
        assert!(why.contains("far[0]") && why.contains("line"), "{why}");
        assert!(resolve(&[ship()], &[line]).0.is_empty());
        // A fixed item has none to fit.
        assert!(resolve(&[city()], &[]).0[0].anchors.is_none());
    }

    /// A sky that paints none of the replaced parts is not the preset's:
    /// a survey item is left out and said, a fixed one stands.
    #[test]
    fn a_survey_item_needs_its_painted_part() {
        let (items, said) = resolve(&[ship()], &[quad("moon", 0.0, 30.0, 5.0)]);
        assert!(items.is_empty());
        assert!(said[0].contains("paints none"), "{said:?}");
        assert!(needs_survey(&[ship()]) && !needs_survey(&[city()]));
    }

    /// The far entries the `content/sky` package ships read: the temple
    /// storm's carrier (05a, 05b) is the real capital ship where the sky
    /// paints it and nowhere else; Earth city's skyline is a structure.
    #[test]
    fn the_shipped_far_entries_read() {
        let delta = SkyPreset::parse(include_str!("../../../../content/sky/tags/temple_storm.skyp.yaml")).unwrap();
        assert_eq!(delta.far.len(), 1);
        let FarKind::Model { path, map } = delta.far[0].kind().unwrap() else { panic!("a model") };
        assert_eq!((path.as_str(), map.as_str()), (SHIP, "05a_deltaapproach"));
        assert_eq!(delta.far[0].replaces, [CARRIER]);
        let (on_05a, _) = delta.resolve_far(&[quad(CARRIER, 60.0, 10.0, 6.0)]);
        assert_eq!(on_05a.len(), 1);
        let (on_coagulation, said) = delta.resolve_far(&[quad(r"scenarios\skies\multi\halo\coagulation\shaders\coag_moon", 60.0, 10.0, 6.0)]);
        assert!(on_coagulation.is_empty(), "a sky with no carrier draws none: {said:?}");
        let city = SkyPreset::parse(include_str!("../../../../content/sky/tags/earth_city.skyp.yaml")).unwrap();
        assert!(city.bodies.is_empty() && city.far.len() == 1);
        let FarKind::Structure { map, bsp, clusters } = city.far[0].kind().unwrap() else { panic!("a structure") };
        assert_eq!((map.as_str(), clusters), ("03b_newmombasa", None));
        assert!(bsp.ends_with("earthcity_4"));
        let bridge = quad(r"scenarios\skies\solo\earthcity\shaders\nm_bridge", 200.0, 3.0, 12.0);
        let (items, _) = city.resolve_far(&[bridge]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].lod, 2);
        // A sky whose parts are the dome alone leaves the item out.
        assert!(city.resolve_far(&[quad(r"scenarios\skies\solo\earthcity\shaders\nm_sky_dome", 0.0, 40.0, 60.0)]).0.is_empty());
    }

    #[test]
    fn the_same_source_has_one_key() {
        let a = ship().kind().unwrap();
        let mut b = ship();
        b.replaces = vec!["x".into()];
        assert_eq!(a.key(), b.kind().unwrap().key());
        let s = |c: Option<Vec<u16>>| FarKind::Structure { map: "m".into(), bsp: "b".into(), clusters: c };
        assert_eq!(s(Some(vec![2, 1])).key(), s(Some(vec![1, 2])).key());
        assert_ne!(s(None).key(), s(Some(vec![1])).key());
        assert_ne!(a.key(), city().kind().unwrap().key());
    }
}
