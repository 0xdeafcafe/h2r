//! The 3D sky's presets (docs/engine/native-render/notes/2026-12-07-3d-sky.md,
//! "Presets"): one YAML document a `sky-preset` item of the `content/sky`
//! package gives the maps it names (`tags/<name>.skyp.yaml`, `sky\preset`
//! in the package's words).
//!
//! A preset holds the four things a sky is made of:
//!
//! | Key | Holds |
//! |---|---|
//! | `bodies` | at most the ring, one planet and one moon: its art (a retail sky part's shader and bitmap tag path), its [`Phase`], and where it stands ([`Place`]) |
//! | `layers` | the backdrop, the stars, the horizon cards and the cloud layer (the name of a `clds` item) |
//! | `atmosphere` | the sky-light look (`rayleigh`, `mie`, `albedo`, `scale`) and where the eye stands ([`Eye`]) |
//! | `world` | the name of a `wrld` item (the sun's path, the tilt, the axis, the ring's shadow) |
//! | `far` | painted parts that become the real retail models or geometry, far out ([`far`](crate::far)) |
//!
//! [`SkyPreset::resolve`] turns the bodies into what the renderer takes
//! (`sky_bodies::set_bodies`'s [`Body`] list). A body placed by `survey`
//! is read from the loaded sky's parts exactly as the survey reads them
//! ([`sky3d::bodies_from_survey`]), so a retail map on its own preset draws
//! what the survey drew; a body placed `fixed` carries its numbers.
//! [`SkyPreset::from_survey`] is the seeder: it writes a preset from a sky's
//! parts, every body fixed.
//!
//! A preset's art is a retail sky's. The package ships the names and never
//! the pictures; Studio copies the parts a custom map needs from the user's
//! own installed maps.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::SkyLight;
use crate::far::{self, Far, FarItem};
use crate::sky3d::{self, Body, BodyKind, SurveyPart};

/// The first and only preset format.
pub const FORMAT: u32 = 1;

/// A preset source's file-name ending.
pub const SUFFIX: &str = ".skyp.yaml";

/// One retail sky part: its shader tag name and the bitmap tag its picture
/// stage reads. Either may be left out (a preset read from a sky whose
/// part names are not listed takes the part the survey finds for the kind).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Art {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitmap: Option<String>,
    /// The art is retail's flat card or matte (a city skyline, the orbit's
    /// Earth), kept as drawn until 3D art exists for it
    /// (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Presets").
    #[serde(skip_serializing_if = "is_false")]
    pub flat: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Whether a body's art is painted with a phase (a moon's lit side).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// The art's own terminator is kept and made whole.
    #[default]
    Painted,
    /// The body is a full disc lit live.
    None,
}

/// How a body is placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// Where the loaded sky paints the part ([`sky3d::bodies_from_survey`]).
    #[default]
    Survey,
    /// The numbers written here.
    Fixed,
}

/// One body of a preset. The numbers left out are the survey's (placed by
/// `survey`) or the kind's usual body's (`fixed`); numbers given over a
/// `survey` body are the preset's own dials.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetBody {
    /// `ring`, `planet` or `moon`.
    pub kind: String,
    #[serde(default)]
    pub art: Art,
    #[serde(default)]
    pub phase: Phase,
    #[serde(default)]
    pub place: Place,
    /// Sphere: the centre's yaw. Ring: the spin axis's yaw. Degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f32>,
    /// Sphere: angular radius. Ring: the band's width overhead. Degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f32>,
    /// A ring's or a sphere's true radius, km.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_km: Option<f32>,
    /// A sphere's distance, km (when `radius_km` is not given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_km: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[f32; 3]>,
}

impl PresetBody {
    /// A survey-placed body of `kind` wearing `shader`.
    pub fn surveyed(kind: BodyKind, shader: Option<&str>) -> Self {
        Self {
            kind: kind.name().to_owned(),
            art: Art { shader: shader.map(str::to_owned), ..Art::default() },
            phase: Phase::Painted,
            place: Place::Survey,
            yaw: None,
            pitch: None,
            size: None,
            tilt: None,
            radius_km: None,
            distance_km: None,
            colour: None,
        }
    }

    /// The body's numbers given here, as `Body::edit` takes them.
    fn fields(&self) -> Value {
        let mut m = Map::new();
        for (k, v) in [("yaw", self.yaw), ("pitch", self.pitch), ("size", self.size), ("tilt", self.tilt), ("radius_km", self.radius_km), ("distance_km", self.distance_km)] {
            if let Some(v) = v {
                m.insert(k.into(), json!(v));
            }
        }
        if let Some(c) = self.colour {
            m.insert("colour".into(), json!(c));
        }
        Value::Object(m)
    }

    fn body_kind(&self) -> Result<BodyKind, String> {
        BodyKind::parse(&self.kind).ok_or_else(|| format!("a body's kind is ring, planet or moon, not {:?}", self.kind))
    }
}

/// Where the eye stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Eye {
    /// On the ground, in the air.
    #[default]
    Ground,
    /// Above the air (orbit).
    Above,
}

/// The sky-light look the preset sets: a dial left out is the map's own
/// (`sky-light` item, else the renderer's default).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Atmosphere {
    pub eye: Eye,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rayleigh: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mie: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub albedo: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f32>,
}

/// The layers round the bodies: the backdrop and the stars, the horizon
/// cards (mountains, a skyline, storm walls) and the cloud layer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layers {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<Art>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stars: Option<Art>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub horizon: Vec<Art>,
    /// The `clds` item's name (`tags/<name>.clds.yaml`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloud: Option<String>,
}

/// The group a preset sits in in Studio's picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Family {
    Halo1,
    Halo2,
    Halo3,
    Earth,
    Space,
    /// A preset no family key or name places.
    Other,
}

impl Family {
    /// The picker's groups in order.
    pub const ALL: [Family; 6] = [Self::Halo1, Self::Halo2, Self::Halo3, Self::Earth, Self::Space, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Halo1 => "Halo 1",
            Self::Halo2 => "Halo 2",
            Self::Halo3 => "Halo 3",
            Self::Earth => "Earth",
            Self::Space => "Space",
            Self::Other => "Other",
        }
    }

    /// A `family` key's value: `halo1`, `halo 2`, `Halo-3`, `earth`, `space`.
    pub fn parse(text: &str) -> Option<Self> {
        let t: String = text.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        Self::ALL.into_iter().find(|f| f.label().chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase() == t)
    }
}

/// One preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkyPreset {
    pub format: u32,
    /// The picker's group (`halo1`, `halo2`, `halo3`, `earth`, `space`);
    /// left out, [`SkyPreset::family`] reads it from the name and the seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The name the picker shows.
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// The retail sky tag the preset was seeded from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<String>,
    #[serde(default)]
    pub bodies: Vec<PresetBody>,
    #[serde(default)]
    pub layers: Layers,
    #[serde(default)]
    pub atmosphere: Atmosphere,
    /// The `wrld` item's name (`tags/<name>.wrld.yaml`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    /// Painted elements of the sky that become the real retail models or
    /// geometry, far out ([`far`](crate::far)).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub far: Vec<Far>,
}

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

impl SkyPreset {
    /// A preset from its YAML, checked.
    pub fn parse(text: &str) -> Result<Self, String> {
        let p: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        p.check()?;
        Ok(p)
    }

    /// The document as a source's YAML.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// The format, a label, at most one body of each kind, each body's
    /// numbers in range, the atmosphere dials in the `sky-light` ranges.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        if self.label.trim().is_empty() {
            return Err("a preset has a label".into());
        }
        if let Some(f) = &self.family
            && Family::parse(f).is_none_or(|f| f == Family::Other)
        {
            return Err(format!("family is halo1, halo2, halo3, earth or space, not {f:?}"));
        }
        let mut bodies = Vec::new();
        for b in &self.bodies {
            let kind = b.body_kind()?;
            let mut body = Body::of(kind);
            body.edit(&b.fields())?;
            bodies.push(body);
        }
        sky3d::check(&bodies)?;
        far::check(&self.far)?;
        let a = &self.atmosphere;
        for (key, v) in [("rayleigh", a.rayleigh), ("mie", a.mie), ("albedo", a.albedo), ("scale", a.scale)] {
            let Some(v) = v else { continue };
            let f = crate::FIELDS.iter().find(|f| f.key == key).ok_or("an atmosphere dial")?;
            if !(v.is_finite() && (f.min..=f.max).contains(&v)) {
                return Err(format!("atmosphere.{key} must be a number from {} to {}, not {v}", f.min, f.max));
            }
        }
        Ok(())
    }

    /// The look the preset sets over `base` (the map's `sky-light` item or
    /// the defaults): each dial it gives.
    pub fn look_over(&self, base: SkyLight) -> SkyLight {
        let a = &self.atmosphere;
        SkyLight {
            rayleigh: a.rayleigh.unwrap_or(base.rayleigh),
            mie: a.mie.unwrap_or(base.mie),
            albedo: a.albedo.unwrap_or(base.albedo),
            scale: a.scale.unwrap_or(base.scale),
            ..base
        }
    }

    /// The picker's group for the preset whose file is `name`: its `family`
    /// key, else read from the name and the seed sky's path (a name with
    /// `orbit` or `space` is Space; `h1`, `halo1` or `alpha` Halo 1; `h3`,
    /// `halo3` or `guardian` Halo 3; `earth`, a Mombasa, Cairo or Zanzibar
    /// Earth; `delta`, `h2`, `gasgiant` or `threshold` Halo 2), else
    /// [`Family::Other`]. `alpha` counts in the name only.
    pub fn family(&self, name: &str) -> Family {
        if let Some(f) = self.family.as_deref().and_then(Family::parse) {
            return f;
        }
        let text = format!("{name} {}", self.seed.as_deref().unwrap_or("")).to_ascii_lowercase();
        let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
        if has(&["orbit", "space"]) {
            Family::Space
        } else if has(&["h1_", "halo1"]) || name.starts_with("h1") || name.contains("alpha") {
            Family::Halo1
        } else if has(&["h3_", "halo3", "guardian"]) || name.starts_with("h3") {
            Family::Halo3
        } else if has(&["earth", "mombasa", "cairo", "zanzibar"]) {
            Family::Earth
        } else if has(&["delta", "h2_", "halo2", "gasgiant", "threshold"]) || name.starts_with("h2") {
            Family::Halo2
        } else {
            Family::Other
        }
    }

    /// The layers the preset holds, named for the picker: `backdrop`,
    /// `stars`, `horizon` and `clouds`.
    pub fn layer_names(&self) -> Vec<&'static str> {
        let l = &self.layers;
        let mut out = Vec::new();
        if l.backdrop.is_some() {
            out.push("backdrop");
        }
        if l.stars.is_some() {
            out.push("stars");
        }
        if !l.horizon.is_empty() {
            out.push("horizon");
        }
        if l.cloud.is_some() {
            out.push("clouds");
        }
        out
    }

    /// Every art the preset names: the bodies', then the layers'.
    pub fn arts(&self) -> impl Iterator<Item = &Art> {
        let l = &self.layers;
        self.bodies.iter().map(|b| &b.art).chain(l.backdrop.iter()).chain(l.stars.iter()).chain(l.horizon.iter())
    }

    /// Whether any art is a flat card or matte (`Art::flat`): the preset
    /// stands for a sky whose 3D art does not exist yet.
    pub fn is_flat(&self) -> bool {
        self.arts().any(|a| a.flat)
    }

    /// Whether any body is placed from the loaded sky's parts.
    pub fn needs_survey(&self) -> bool {
        self.bodies.iter().any(|b| b.place == Place::Survey)
    }

    /// The bodies the renderer takes, and what was said of each. `parts` is
    /// the loaded sky's survey. A survey-placed body is the survey's body
    /// of its kind whose source is its art's shader (by the shader's last
    /// path segment); with no art named, or none that matches, `own` (the
    /// map is one the preset names: its sky is the preset's own sky) takes
    /// the survey's body of that kind, and a map that is not draws no body
    /// for it, because the sky holds none of the preset's art. The result is
    /// what [`sky3d::bodies_from_survey`] gives for a sky of the preset's own
    /// parts, so a retail map on its own preset renders as the survey.
    pub fn resolve(&self, parts: &[SurveyPart], own: bool) -> (Vec<Body>, Vec<String>) {
        let mut said = Vec::new();
        let (surveyed, _) = if self.needs_survey() { sky3d::bodies_from_survey(parts) } else { (Vec::new(), Vec::new()) };
        let mut out: Vec<Body> = Vec::new();
        for pb in &self.bodies {
            let Ok(kind) = pb.body_kind() else { continue };
            let shader = pb.art.shader.as_deref();
            let mut body = match pb.place {
                Place::Fixed => {
                    let mut b = Body::of(kind);
                    b.source = shader.map(str::to_owned);
                    b
                }
                Place::Survey => {
                    let of_kind = surveyed.iter().filter(|b| b.kind == kind);
                    let exact = shader.and_then(|s| {
                        let want = leaf(s);
                        of_kind.clone().find(|b| b.source.as_deref().is_some_and(|src| leaf(src) == want))
                    });
                    match exact.or_else(|| if own { of_kind.clone().next() } else { None }) {
                        Some(b) => b.clone(),
                        None => {
                            said.push(format!("{}: the loaded sky has no part {}", kind.name(), shader.unwrap_or("of that kind")));
                            continue;
                        }
                    }
                }
            };
            if let Err(why) = body.edit(&pb.fields()) {
                said.push(format!("{}: {why}", kind.name()));
                continue;
            }
            said.push(format!("{} from {}", kind.name(), body.source.as_deref().map_or_else(|| "the preset".to_owned(), leaf)));
            out.push(body);
        }
        if let Err(why) = sky3d::check(&out) {
            said.push(why);
            return (Vec::new(), said);
        }
        (out, said)
    }

    /// Whether any far item is placed from the loaded sky's parts.
    pub fn far_needs_survey(&self) -> bool {
        far::needs_survey(&self.far)
    }

    /// The far items the renderer takes ([`far::resolve`]) for the loaded
    /// sky's survey `parts`, and what was said of each.
    pub fn resolve_far(&self, parts: &[SurveyPart]) -> (Vec<FarItem>, Vec<String>) {
        far::resolve(&self.far, parts)
    }

    /// The seeder: a preset from a sky's parts, each body fixed at the
    /// numbers [`sky3d::bodies_from_survey`] read, so the preset puts them
    /// on any map whose sky wears the same art. `seed` is the sky's tag
    /// name. What the survey said comes back beside it.
    pub fn from_survey(label: &str, seed: Option<&str>, parts: &[SurveyPart]) -> (Self, Vec<String>) {
        let (bodies, said) = sky3d::bodies_from_survey(parts);
        let bodies = bodies
            .iter()
            .map(|b| PresetBody {
                kind: b.kind.name().to_owned(),
                art: Art { shader: b.source.clone(), ..Art::default() },
                phase: Phase::Painted,
                place: Place::Fixed,
                yaw: Some(b.yaw),
                pitch: Some(b.pitch),
                size: Some(b.size),
                tilt: Some(b.tilt),
                radius_km: Some(b.radius_km),
                distance_km: None,
                colour: Some(b.colour),
            })
            .collect();
        let preset = Self {
            format: FORMAT,
            family: None,
            label: label.to_owned(),
            about: None,
            seed: seed.map(str::to_owned),
            bodies,
            layers: Layers::default(),
            atmosphere: Atmosphere::default(),
            world: None,
            far: Vec::new(),
        };
        (preset, said)
    }
}

/// A preset's source name from its file: `delta_halo` for
/// `tags/delta_halo.skyp.yaml`; `None` for a file that is not one.
pub fn name_of(source: &str) -> Option<String> {
    let file = source.rsplit(['/', '\\']).next()?;
    file.strip_suffix(SUFFIX).filter(|n| !n.is_empty()).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    fn quad(shader: &str, yaw: f32, pitch: f32, h: f32, colour: [f32; 3]) -> SurveyPart {
        let directions = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(a, b)| dir(yaw + a / pitch.to_radians().cos(), pitch + b)).to_vec();
        SurveyPart { shader: shader.into(), directions, colour, coverage: 0.785, drawn: Vec::new() }
    }

    fn arch(shader: &str, yaw: f32, w: f32) -> SurveyPart {
        let a = dir(yaw, 0.0);
        let side = dir(yaw + 90.0, 0.0);
        let mut directions = Vec::new();
        for i in 0..=36 {
            let e = (i as f32 * 5.0).to_radians();
            let in_plane = [side[0] * e.cos(), side[1] * e.cos(), e.sin()];
            for s in [-1.0, 1.0] {
                let off = (s * w / 2.0).to_radians();
                let v: [f32; 3] = [0, 1, 2].map(|k| in_plane[k] * off.cos() + a[k] * off.sin());
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                directions.push(v.map(|c| c / l));
            }
        }
        SurveyPart { shader: shader.into(), directions, colour: [0.7, 0.75, 0.8], coverage: 0.9, drawn: Vec::new() }
    }

    const COAG: &str = r"scenarios\skies\multi\halo\coagulation\shaders\";

    /// Coagulation's sky parts as the survey sees them (a fixture: the ring,
    /// its planet, its moon and the cards the survey leaves).
    fn coagulation() -> Vec<SurveyPart> {
        vec![
            arch(&format!("{COAG}coag_ring"), 30.0, 1.8),
            quad(&format!("{COAG}coag_moon"), 200.0, 15.0, 10.0, [0.5, 0.55, 0.7]),
            quad(&format!("{COAG}coag_moon2"), 150.0, 40.0, 2.0, [0.8; 3]),
            quad(&format!("{COAG}coag_moon3"), 100.0, 40.0, 1.0, [0.8; 3]),
            quad(&format!("{COAG}coag_cloudcover"), 0.0, 30.0, 40.0, [1.0; 3]),
        ]
    }

    fn delta() -> SkyPreset {
        SkyPreset::parse(
            "format: 1\nlabel: Delta Halo\nbodies:\n  - kind: ring\n    art: {shader: 'scenarios\\skies\\multi\\halo\\coagulation\\shaders\\coag_ring'}\n  - kind: planet\n    art: {shader: 'scenarios\\skies\\multi\\halo\\coagulation\\shaders\\coag_moon'}\n  - kind: moon\n    art: {shader: 'scenarios\\skies\\multi\\halo\\coagulation\\shaders\\coag_moon2'}\natmosphere: {rayleigh: 1.5}\nworld: delta\n",
        )
        .unwrap()
    }

    #[test]
    fn a_preset_round_trips_through_its_yaml() {
        let p = delta();
        assert_eq!(p.bodies.len(), 3);
        assert_eq!((p.bodies[0].place, p.bodies[0].phase), (Place::Survey, Phase::Painted));
        assert_eq!(p.atmosphere.eye, Eye::Ground);
        assert_eq!(SkyPreset::parse(&p.to_yaml()), Ok(p.clone()));
        let full = SkyPreset {
            about: Some("a ring".into()),
            seed: Some(r"scenarios\skies\multi\halo\coagulation".into()),
            bodies: vec![PresetBody { place: Place::Fixed, phase: Phase::None, yaw: Some(40.0), size: Some(3.0), colour: Some([0.1, 0.2, 0.3]), ..PresetBody::surveyed(BodyKind::Moon, Some("moon")) }],
            layers: Layers { backdrop: Some(Art { shader: Some("a".into()), bitmap: Some("b".into()), flat: true }), stars: None, horizon: vec![Art::default()], cloud: Some("zanzibar".into()) },
            atmosphere: Atmosphere { eye: Eye::Above, mie: Some(0.5), ..Atmosphere::default() },
            ..p
        };
        assert!(full.is_flat() && !delta().is_flat());
        assert_eq!(SkyPreset::parse(&full.to_yaml()), Ok(full));
    }

    /// The picker's group: the `family` key, else the name and the seed.
    #[test]
    fn a_preset_sits_in_a_family() {
        let p = |name: &str, seed: Option<&str>| (SkyPreset { seed: seed.map(str::to_owned), ..delta() }, name.to_owned());
        for (name, seed, want) in [
            ("delta_halo", Some(r"scenarios\skies\multi\halo\coagulation"), Family::Halo2),
            ("alpha_halo", None, Family::Halo1),
            ("earth_coast", Some(r"scenarios\skies\multi\zanzibar"), Family::Earth),
            ("earth_orbit", None, Family::Space),
            ("threshold_clouds", Some(r"scenarios\skies\solo\alphagasgiant"), Family::Halo2),
            ("h3_guardian", None, Family::Halo3),
            ("storm", None, Family::Other),
        ] {
            let (preset, name) = p(name, seed);
            assert_eq!(preset.family(&name), want, "{name}");
        }
        let keyed = SkyPreset { family: Some("Halo 3".into()), ..delta() };
        assert_eq!(keyed.family("delta_halo"), Family::Halo3, "the key wins");
        assert!(SkyPreset::parse("format: 1\nlabel: x\nfamily: halo9\n").is_err());
        assert_eq!(SkyPreset::parse("format: 1\nlabel: x\nfamily: space\n").unwrap().family("x"), Family::Space);
        let with_cloud = SkyPreset { layers: Layers { cloud: Some("c".into()), stars: Some(Art::default()), ..Layers::default() }, ..delta() };
        assert_eq!(with_cloud.layer_names(), ["stars", "clouds"]);
    }

    #[test]
    fn a_bad_preset_is_refused() {
        for bad in [
            "format: 2\nlabel: x\n",
            "format: 1\nlabel: ' '\n",
            "format: 1\nlabel: x\nbodies: [{kind: comet}]\n",
            "format: 1\nlabel: x\nbodies: [{kind: moon}, {kind: moon}]\n",
            "format: 1\nlabel: x\nbodies: [{kind: ring, size: 99}]\n",
            "format: 1\nlabel: x\natmosphere: {rayleigh: 9}\n",
            "format: 1\nlabel: x\nhaze: 1\n",
            "format: 1\nlabel: x\nbodies: [{kind: moon, glow: 1}]\n",
        ] {
            assert!(SkyPreset::parse(bad).is_err(), "{bad}");
        }
    }

    /// The preset's resolver gives the survey's bodies for Coagulation's
    /// parts, exactly: a retail map on its own preset draws what it drew.
    #[test]
    fn the_resolver_equals_the_survey_for_coagulations_parts() {
        let parts = coagulation();
        let (want, _) = sky3d::bodies_from_survey(&parts);
        assert_eq!(want.len(), 3);
        let (got, said) = delta().resolve(&parts, true);
        assert_eq!(got, want, "{said:?}");
        // Another retail map of the preset takes its own sky's parts by kind.
        let other: Vec<SurveyPart> = parts.iter().map(|p| SurveyPart { shader: p.shader.replace("coag_", "delta_"), ..p.clone() }).collect();
        let (own, _) = delta().resolve(&other, true);
        assert_eq!(own, sky3d::bodies_from_survey(&other).0);
        // A map that is not the preset's, whose sky has none of its art: no bodies.
        let (none, said) = delta().resolve(&other, false);
        assert!(none.is_empty() && said.len() == 3, "{said:?}");
    }

    /// The presets the `content/sky` package ships read, hold the bodies of
    /// their skies, and the shipped Delta Halo resolves to the survey's
    /// bodies for Coagulation's parts.
    #[test]
    fn the_shipped_presets_read() {
        let delta = SkyPreset::parse(include_str!("../../../../content/sky/tags/delta_halo.skyp.yaml")).unwrap();
        let alpha = SkyPreset::parse(include_str!("../../../../content/sky/tags/alpha_halo.skyp.yaml")).unwrap();
        let earth = SkyPreset::parse(include_str!("../../../../content/sky/tags/earth_coast.skyp.yaml")).unwrap();
        let kinds = |p: &SkyPreset| p.bodies.iter().map(|b| b.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(&delta), ["ring", "planet", "moon"]);
        assert_eq!(kinds(&alpha), ["ring", "planet", "moon"]);
        assert_eq!(kinds(&earth), ["moon"]);
        let parts = coagulation();
        assert_eq!(delta.resolve(&parts, true).0, sky3d::bodies_from_survey(&parts).0);
        // Zanzibar's sky: one moon part, wearing the preset's art.
        let moon = quad(r"scenarios\skies\multi\zanzibar\shaders\moon", 40.0, 30.0, 3.0, [0.8; 3]);
        assert_eq!(earth.resolve(&[moon.clone()], true).0, sky3d::bodies_from_survey(&[moon]).0);
    }

    #[test]
    fn the_seeder_writes_a_preset_that_resolves_to_the_same_bodies_on_any_map() {
        let parts = coagulation();
        let (seeded, said) = SkyPreset::from_survey("Delta Halo", Some("coagulation"), &parts);
        assert!(said.iter().any(|s| s.contains("ring from coag_ring")), "{said:?}");
        let again = SkyPreset::parse(&seeded.to_yaml()).unwrap();
        assert_eq!(again, seeded);
        let (got, _) = again.resolve(&[], false);
        assert_eq!(got, sky3d::bodies_from_survey(&parts).0, "fixed bodies need no sky");
    }

    #[test]
    fn numbers_over_a_survey_body_are_the_presets_dials() {
        let mut p = delta();
        p.bodies[1].size = Some(6.0);
        let (got, _) = p.resolve(&coagulation(), true);
        assert_eq!(got[1].size, 6.0);
        assert_eq!(got[1].source.as_deref(), Some(format!("{COAG}coag_moon").as_str()));
    }

    #[test]
    fn the_atmosphere_sets_only_the_dials_it_gives() {
        let look = delta().look_over(SkyLight { mie: 2.0, ..SkyLight::default() });
        assert_eq!((look.rayleigh, look.mie), (1.5, 2.0));
    }

    #[test]
    fn a_source_names_its_preset() {
        assert_eq!(name_of("tags/delta_halo.skyp.yaml"), Some("delta_halo".into()));
        assert_eq!(name_of("tags/delta.wrld.yaml"), None);
    }
}
