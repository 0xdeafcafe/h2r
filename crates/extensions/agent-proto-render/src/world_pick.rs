//! `world.pick` (docs/extensions/agent/agent-api-render-checks.md,
//! "world.pick"): the one thing under a point of a view, and what is
//! behind it, each as a pick record with its pick ID.
//!
//! A pick ID is two `u32` words, the texel an `Rg32Uint` pick target holds:
//!
//! | Word | Bits | Holds |
//! |---|---|---|
//! | 0 | 24..32 | the kind's code ([`PickKind::code`]); 0 is nothing |
//! | 0 | 16..24 | the BSP's index in the scenario |
//! | 0 | 0..16 | the part: a structure part, a flare's view, a decal's cluster |
//! | 1 | all | the owner: a cluster, an instanced-geometry placement, an object or light handle, a flare entry, a decal record |
//!
//! Water's owner is a cluster or a placement: [`WATER_INSTANCE_BIT`] marks a
//! placement. The record names the source the ID stands for (the shader,
//! the definition tag, the placement or marker that spawned it), so a
//! client opens it without asking again.

use serde::{Deserialize, Serialize};

use crate::{PickHit, PickTransparent, pick_kind};

/// The kinds of thing `world.pick` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickKind {
    /// A part of a BSP cluster.
    Cluster,
    /// A part of a placement of instanced geometry.
    Instance,
    /// A structure part the water renderer draws (a water template's shader).
    Water,
    /// An object (scenery, a machine, a weapon, a unit), by its bounding sphere.
    Object,
    /// A dynamic light, at its origin.
    Light,
    /// A lens flare, at the point it was registered at.
    Flare,
    /// A decal quad.
    Decal,
    /// Nothing drawn in front of the sky.
    Sky,
}

impl PickKind {
    pub const ALL: [PickKind; 8] = [
        PickKind::Cluster,
        PickKind::Instance,
        PickKind::Water,
        PickKind::Object,
        PickKind::Light,
        PickKind::Flare,
        PickKind::Decal,
        PickKind::Sky,
    ];

    /// The ID's kind byte; 0 stays nothing.
    pub const fn code(self) -> u8 {
        match self {
            PickKind::Cluster => 1,
            PickKind::Instance => 2,
            PickKind::Water => 3,
            PickKind::Object => 4,
            PickKind::Light => 5,
            PickKind::Flare => 6,
            PickKind::Decal => 7,
            PickKind::Sky => 8,
        }
    }

    pub fn from_code(code: u8) -> Option<PickKind> {
        PickKind::ALL.into_iter().find(|k| k.code() == code)
    }

    /// The wire name, as serde writes it.
    pub const fn name(self) -> &'static str {
        match self {
            PickKind::Cluster => "cluster",
            PickKind::Instance => "instance",
            PickKind::Water => "water",
            PickKind::Object => "object",
            PickKind::Light => "light",
            PickKind::Flare => "flare",
            PickKind::Decal => "decal",
            PickKind::Sky => "sky",
        }
    }

    pub fn from_name(name: &str) -> Option<PickKind> {
        PickKind::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The word a label leads with.
    pub const fn noun(self) -> &'static str {
        match self {
            PickKind::Cluster => "Cluster",
            PickKind::Instance => "Instance",
            PickKind::Water => "Water",
            PickKind::Object => "Object",
            PickKind::Light => "Light",
            PickKind::Flare => "Lens flare",
            PickKind::Decal => "Decal",
            PickKind::Sky => "Sky",
        }
    }

    /// A small target aimed at on purpose: it comes before a surface it
    /// is not hidden behind.
    pub const fn point_like(self) -> bool {
        matches!(self, PickKind::Light | PickKind::Flare)
    }
}

/// Water's owner word: set for a placement of instanced geometry, clear
/// for a cluster.
pub const WATER_INSTANCE_BIT: u32 = 0x8000_0000;

/// One pickable thing as the two words of a pick target's texel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PickId {
    pub kind: PickKind,
    pub bsp: u8,
    pub part: u16,
    pub owner: u32,
}

impl PickId {
    /// The texel of a pixel nothing pickable drew.
    pub const NONE: [u32; 2] = [0, 0];

    pub const fn new(kind: PickKind, bsp: u8, part: u16, owner: u32) -> PickId {
        PickId { kind, bsp, part, owner }
    }

    pub const fn encode(self) -> [u32; 2] {
        [((self.kind.code() as u32) << 24) | ((self.bsp as u32) << 16) | self.part as u32, self.owner]
    }

    /// `None` for [`PickId::NONE`] and for a kind byte no kind has.
    pub fn decode(words: [u32; 2]) -> Option<PickId> {
        let kind = PickKind::from_code((words[0] >> 24) as u8)?;
        Some(PickId { kind, bsp: (words[0] >> 16) as u8, part: words[0] as u16, owner: words[1] })
    }

    /// `cluster:00010002:0000000e`: the kind and the two words in hex.
    pub fn text(self) -> String {
        let [a, b] = self.encode();
        format!("{}:{a:08x}:{b:08x}", self.kind.name())
    }

    /// [`PickId::text`] read back; the name must agree with the kind byte.
    pub fn parse(s: &str) -> Option<PickId> {
        let mut it = s.split(':');
        let (name, a, b) = (it.next()?, it.next()?, it.next()?);
        if it.next().is_some() || a.len() != 8 || b.len() != 8 {
            return None;
        }
        let id = PickId::decode([u32::from_str_radix(a, 16).ok()?, u32::from_str_radix(b, 16).ok()?])?;
        (id.kind.name() == name).then_some(id)
    }

    /// A water ID's owner: the cluster, or the placement.
    pub fn water_owner(self) -> Option<WaterOwner> {
        (self.kind == PickKind::Water).then_some({
            if self.owner & WATER_INSTANCE_BIT != 0 {
                WaterOwner::Instance((self.owner & !WATER_INSTANCE_BIT) as u16)
            } else {
                WaterOwner::Cluster(self.owner as u16)
            }
        })
    }
}

/// Which side of a BSP a water part is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterOwner {
    Cluster(u16),
    Instance(u16),
}

/// `world.pick`'s params: a point of a view, as `render.pick` takes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldPickParams {
    pub x: f32,
    pub y: f32,
    /// `pixels` or `fraction`; without it both at most 1 are fractions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// A view key; without it the main player view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// How near, in window pixels, the point must be to a light's origin
    /// or a flare's point to pick it; [`PICK_RADIUS`] without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
}

/// Window pixels round a light or a flare that pick it.
pub const PICK_RADIUS: f32 = 12.0;

/// One thing under the point.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickRecord {
    /// The pick ID's two words ([`PickId::encode`]).
    pub id: [u32; 2],
    /// The same as text ([`PickId::text`]).
    pub key: String,
    /// One of [`PickKind`]'s names.
    pub kind: String,
    /// `Cluster 14 · bsp 0 · levels\a30\shaders\wall`.
    pub label: String,
    /// Along the ray from the camera, world units: the hit, or the point
    /// of a light or flare.
    pub distance: f32,
    pub point: [f32; 3],
    /// A picked decal's rendered quads, in world space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quads: Vec<[[f32; 3]; 4]>,
    /// Farther than the nearest opaque structure hit: listed, not seen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bsp: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<u16>,
    /// An instanced-geometry placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangle: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<u16>,
    /// A structure part's shader tag name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    /// A non-opaque structure part.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transparent: bool,
    /// The `render.toggle` name that hides a structure part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toggle: Option<String>,
    /// An object's or a light's handle, `0xe3d00161`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    /// The tag behind it: an object's definition, a light's `ligh`, a
    /// flare's lens, a decal's bitmap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// What made a light: `placed`, `object` or `effect` (`sim.lights`' `source`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// A placed light's scenario placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<i32>,
    /// The object a light is on, or a flare's owner field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The marker a light hangs from on its parent object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<u32>,
    /// What it was tested against: `triangles`, `bounding_sphere`,
    /// `point`, `quad` or `miss`.
    pub tested: String,
}

impl PickRecord {
    fn of(id: PickId, distance: f32, point: [f32; 3], tested: &str) -> PickRecord {
        PickRecord {
            id: id.encode(),
            key: id.text(),
            kind: id.kind.name().to_owned(),
            distance,
            point,
            tested: tested.to_owned(),
            ..PickRecord::default()
        }
    }

    pub fn pick_id(&self) -> Option<PickId> {
        PickId::decode(self.id)
    }

    pub fn pick_kind(&self) -> Option<PickKind> {
        PickKind::from_name(&self.kind)
    }

    /// A `render.pick` hit as a record: a structure hit is a cluster, a
    /// placement or, when `water` says its part is the water renderer's,
    /// water; an object is an object. Another kind is none.
    pub fn from_hit(hit: &PickHit, water: bool) -> Option<PickRecord> {
        let bsp = hit.bsp.unwrap_or(0);
        let part = hit.part.unwrap_or(0);
        let mut r = match hit.kind.as_str() {
            pick_kind::STRUCTURE => {
                let id = structure_id(bsp, hit.cluster, hit.instance, part, water)?;
                let mut r = PickRecord::of(id, hit.distance, hit.point, &hit.tested);
                r.bsp = Some(bsp);
                r.cluster = hit.cluster;
                r.instance = hit.instance;
                r.part = hit.part;
                r.triangle = hit.triangle;
                r.material = hit.material;
                r.shader = hit.shader.clone();
                r.toggle = hit.parts.first().map(|p| p.toggle.clone());
                r
            }
            pick_kind::OBJECT => {
                let handle = hit.handle.as_deref().and_then(parse_pick_handle)?;
                let mut r = PickRecord::of(PickId::new(PickKind::Object, 0, 0, handle), hit.distance, hit.point, &hit.tested);
                r.handle = hit.handle.clone();
                r.definition = hit.definition.clone();
                r.cluster = hit.cluster;
                r
            }
            _ => return None,
        };
        r.label = pick_label(&r);
        Some(r)
    }

    /// A non-opaque structure part the ray crossed (`render.pick`'s
    /// `transparents`), in the active BSP `bsp`.
    pub fn from_transparent(t: &PickTransparent, bsp: u16, water: bool) -> Option<PickRecord> {
        let id = structure_id(bsp, t.cluster, t.instance, t.part, water)?;
        let mut r = PickRecord::of(id, t.distance, t.point, "triangles");
        r.bsp = Some(bsp);
        r.cluster = t.cluster;
        r.instance = t.instance;
        r.part = Some(t.part);
        r.shader = t.shader.clone();
        r.transparent = true;
        r.hidden = t.behind_opaque;
        r.toggle = Some(t.toggle.clone());
        r.label = pick_label(&r);
        Some(r)
    }

    /// A light at `position`, `distance` along the ray.
    pub fn light(light: &PickedLight, distance: f32) -> PickRecord {
        let mut r = PickRecord::of(PickId::new(PickKind::Light, 0, 0, light.handle), distance, light.position, "point");
        r.handle = Some(format!("{:#010x}", light.handle));
        r.definition = light.definition.clone();
        r.source = Some(light.source.to_owned());
        r.placement = light.placement;
        r.owner = light.owner.map(|h| format!("{h:#010x}"));
        r.marker = light.marker;
        r.label = pick_label(&r);
        r
    }

    /// A lens flare entry at `position`.
    pub fn flare(index: u32, view: u32, lens: Option<String>, position: [f32; 3], distance: f32) -> PickRecord {
        let mut r = PickRecord::of(PickId::new(PickKind::Flare, 0, view as u16, index), distance, position, "point");
        r.definition = lens;
        r.label = pick_label(&r);
        r
    }

    /// A decal record's quad.
    pub fn decal(record: u16, cluster: u16, bitmap: Option<String>, point: [f32; 3], distance: f32) -> PickRecord {
        let mut r = PickRecord::of(PickId::new(PickKind::Decal, 0, cluster, u32::from(record)), distance, point, "quad");
        r.cluster = Some(cluster);
        r.definition = bitmap;
        r.label = pick_label(&r);
        r
    }

    /// Open sky along the ray, in BSP `bsp`.
    pub fn sky(bsp: u16) -> PickRecord {
        let mut r = PickRecord::of(PickId::new(PickKind::Sky, bsp as u8, 0, 0), 0.0, [0.0; 3], "miss");
        r.bsp = Some(bsp);
        r.label = pick_label(&r);
        r
    }
}

/// A light as `world.pick` names it, read from the guest's lights array.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PickedLight {
    pub handle: u32,
    pub position: [f32; 3],
    /// The `ligh` tag's name.
    pub definition: Option<String>,
    /// `placed`, `object` or `effect`.
    pub source: &'static str,
    pub placement: Option<i32>,
    pub owner: Option<u32>,
    pub marker: Option<u32>,
}

/// A structure part's ID: its cluster or placement, or water.
fn structure_id(bsp: u16, cluster: Option<u16>, instance: Option<u16>, part: u32, water: bool) -> Option<PickId> {
    let (bsp, part) = (bsp.min(u16::from(u8::MAX)) as u8, part.min(u32::from(u16::MAX)) as u16);
    Some(match (cluster, instance) {
        (Some(c), _) if water => PickId::new(PickKind::Water, bsp, part, u32::from(c)),
        (None, Some(i)) if water => PickId::new(PickKind::Water, bsp, part, u32::from(i) | WATER_INSTANCE_BIT),
        (Some(c), _) => PickId::new(PickKind::Cluster, bsp, part, u32::from(c)),
        (None, Some(i)) => PickId::new(PickKind::Instance, bsp, part, u32::from(i)),
        (None, None) => return None,
    })
}

/// `0xe3d00161` as a number.
pub fn parse_pick_handle(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()
}

/// The last part of a tag path: `wall` of `levels\a30\shaders\wall`.
pub fn short_tag_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The record's one-line label, from what the game knows. A client with
/// the level open says more (an instance's definition, a BSP's name).
pub fn pick_label(r: &PickRecord) -> String {
    let Some(kind) = r.pick_kind() else {
        return r.kind.clone();
    };
    let named = |s: &Option<String>| s.as_deref().map(short_tag_name).map(str::to_owned);
    match kind {
        PickKind::Cluster | PickKind::Instance | PickKind::Water => {
            let area = match (r.cluster, r.instance) {
                (Some(c), _) => format!("cluster {c}"),
                (None, Some(i)) => format!("instance {i}"),
                (None, None) => String::new(),
            };
            let head = match kind {
                PickKind::Cluster => format!("Cluster {}", r.cluster.unwrap_or(0)),
                PickKind::Instance => format!("Instance {}", r.instance.unwrap_or(0)),
                _ => format!("Water · {area}"),
            };
            let shader = named(&r.shader).map(|s| format!(" · {s} shader")).unwrap_or_default();
            format!("{head} · bsp {}{shader}", r.bsp.unwrap_or(0))
        }
        PickKind::Object => format!("Object · {}", named(&r.definition).unwrap_or_else(|| r.handle.clone().unwrap_or_default())),
        PickKind::Light => {
            let name = named(&r.definition).unwrap_or_else(|| "light".into());
            let from = match (r.source.as_deref(), r.placement) {
                (Some("placed"), Some(p)) => format!("placed light {p}"),
                (Some("object"), _) => "on an object".into(),
                (Some("effect"), _) => "from an effect".into(),
                (Some(other), _) => other.to_owned(),
                (None, _) => "light".into(),
            };
            format!("Light · {name} ({from})")
        }
        PickKind::Flare => format!("Lens flare · {}", named(&r.definition).unwrap_or_else(|| "lens".into())),
        PickKind::Decal => format!("Decal · {}", named(&r.definition).unwrap_or_else(|| "decal".into())),
        PickKind::Sky => "Sky".into(),
    }
}

/// The distance along the unit ray at which `point` lies within `angle`
/// (radians) of it, in front of `origin`.
pub fn near_pick_ray(origin: [f32; 3], dir: [f32; 3], point: [f32; 3], angle: f32) -> Option<f32> {
    let v = [point[0] - origin[0], point[1] - origin[1], point[2] - origin[2]];
    let along = v[0] * dir[0] + v[1] * dir[1] + v[2] * dir[2];
    if along <= 1e-3 {
        return None;
    }
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let off = (along / len).clamp(-1.0, 1.0).acos();
    (off <= angle).then_some(len)
}

/// How far behind the nearest opaque structure hit a point thing may sit
/// and still count as seen, in world units: a lamp's light sits in its
/// glass.
pub const PICK_SURFACE_SLACK: f32 = 0.25;

/// The records nearest first, then split into the thing seen and the rest.
/// A record farther than the nearest opaque structure hit is `hidden` (a
/// light or flare may sit [`PICK_SURFACE_SLACK`] behind it). A seen light or
/// flare comes before everything else; a hidden record after every seen
/// one. With nothing at all the sky is seen.
pub fn compose_picks(mut records: Vec<PickRecord>, bsp: u16) -> (Option<PickRecord>, Vec<PickRecord>) {
    let opaque = records
        .iter()
        .filter(|r| matches!(r.pick_kind(), Some(PickKind::Cluster | PickKind::Instance | PickKind::Water)) && !r.transparent)
        .map(|r| r.distance)
        .min_by(f32::total_cmp);
    for r in &mut records {
        let point = r.pick_kind().is_some_and(PickKind::point_like);
        let slack = if point { PICK_SURFACE_SLACK } else { 1e-3 };
        if opaque.is_some_and(|o| r.distance > o + slack) {
            r.hidden = true;
        }
    }
    records.sort_by(|a, b| {
        let rank = |r: &PickRecord| (r.hidden, r.hidden || !r.pick_kind().is_some_and(PickKind::point_like));
        rank(a).cmp(&rank(b)).then(a.distance.total_cmp(&b.distance))
    });
    if records.iter().all(|r| r.hidden) {
        records.push(PickRecord::sky(bsp));
        records.sort_by_key(|r| r.hidden);
    }
    let mut it = records.into_iter();
    (it.next(), it.collect())
}

/// `world.pick`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldPick {
    /// The sealed frame the answer is for.
    pub frame: u64,
    pub view: String,
    pub window: [u32; 2],
    pub origin: [f32; 3],
    pub direction: [f32; 3],
    /// The thing seen at the point: a light or flare there first, else the
    /// nearest, else the sky.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit: Option<PickRecord>,
    /// The rest under the point, seen ones nearest first, then the hidden.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under: Vec<PickRecord>,
    /// What could not be tested, as sentences.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PickPart;

    #[test]
    fn every_kind_round_trips_its_id_and_nothing_decodes_to_none() {
        for (n, kind) in PickKind::ALL.into_iter().enumerate() {
            let id = PickId::new(kind, 3, 0xbeef, 0xe3d0_0161 ^ n as u32);
            assert_eq!(PickId::decode(id.encode()), Some(id), "{kind:?}");
            assert_eq!(PickId::parse(&id.text()), Some(id), "{}", id.text());
            assert_eq!(PickKind::from_name(kind.name()), Some(kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.name());
        }
        assert_eq!(PickId::decode(PickId::NONE), None);
        assert_eq!(PickId::decode([0x4200_0000, 1]), None, "no kind has byte 0x42");
        // The words' layout is the pick target's: kind, bsp, part | owner.
        assert_eq!(PickId::new(PickKind::Instance, 1, 7, 12).encode(), [0x0201_0007, 12]);
        assert_eq!(PickId::new(PickKind::Cluster, 0, 2, 14).text(), "cluster:01000002:0000000e");
        // A name that disagrees with its byte, and malformed text.
        for bad in ["water:01000002:0000000e", "cluster:1000002:0000000e", "cluster:01000002", "x"] {
            assert_eq!(PickId::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn water_keeps_whether_its_owner_is_a_cluster_or_a_placement() {
        let hit = |cluster, instance| PickHit {
            kind: pick_kind::STRUCTURE.into(),
            distance: 2.0,
            cluster,
            instance,
            bsp: Some(1),
            part: Some(4),
            shader: Some(r"levels\a\shaders\lake".into()),
            tested: "triangles".into(),
            ..PickHit::default()
        };
        let lake = PickRecord::from_hit(&hit(Some(9), None), true).unwrap();
        assert_eq!(lake.pick_id().unwrap().water_owner(), Some(WaterOwner::Cluster(9)));
        assert_eq!(lake.label, "Water · cluster 9 · bsp 1 · lake shader");
        let pool = PickRecord::from_hit(&hit(None, Some(3)), true).unwrap();
        assert_eq!(pool.pick_id().unwrap().water_owner(), Some(WaterOwner::Instance(3)));
        let wall = PickRecord::from_hit(&hit(None, Some(3)), false).unwrap();
        assert_eq!(wall.pick_kind(), Some(PickKind::Instance));
        assert_eq!(wall.pick_id().unwrap(), PickId::new(PickKind::Instance, 1, 4, 3));
        assert_eq!(wall.pick_id().unwrap().water_owner(), None);
    }

    #[test]
    fn a_render_pick_row_maps_to_its_source() {
        let wall = PickHit {
            kind: pick_kind::STRUCTURE.into(),
            distance: 12.4,
            cluster: Some(7),
            bsp: Some(0),
            material: Some(5),
            part: Some(2),
            triangle: Some(418),
            shader: Some(r"levels\a30\shaders\wall".into()),
            parts: vec![PickPart { layer: 3, part: 2, toggle: "structure.cluster7.part2".into() }],
            tested: "triangles".into(),
            ..PickHit::default()
        };
        let r = PickRecord::from_hit(&wall, false).unwrap();
        assert_eq!((r.kind.as_str(), r.cluster, r.part, r.triangle), ("cluster", Some(7), Some(2), Some(418)));
        assert_eq!(r.shader.as_deref(), Some(r"levels\a30\shaders\wall"));
        assert_eq!(r.toggle.as_deref(), Some("structure.cluster7.part2"));
        assert_eq!(r.label, "Cluster 7 · bsp 0 · wall shader");

        let object = PickHit {
            kind: pick_kind::OBJECT.into(),
            distance: 4.0,
            handle: Some("0xe3d00161".into()),
            definition: Some(r"scenarios\objects\temple\column".into()),
            tested: "bounding_sphere".into(),
            ..PickHit::default()
        };
        let r = PickRecord::from_hit(&object, false).unwrap();
        assert_eq!(r.pick_id().unwrap(), PickId::new(PickKind::Object, 0, 0, 0xe3d0_0161));
        assert_eq!(r.label, "Object · column");

        let light = PickedLight {
            handle: 0xe980_0005,
            position: [1.0, 2.0, 3.0],
            definition: Some(r"levels\a30\lights\temple_beam".into()),
            source: "placed",
            placement: Some(3),
            ..PickedLight::default()
        };
        let r = PickRecord::light(&light, 6.0);
        assert_eq!(r.label, "Light · temple_beam (placed light 3)");
        assert_eq!((r.handle.as_deref(), r.placement), (Some("0xe9800005"), Some(3)));

        let beam = PickTransparent {
            cluster: Some(4),
            part: 9,
            layer: 15,
            shader: Some(r"levels\a30\shaders\volume_light".into()),
            distance: 7.1,
            toggle: "structure.cluster4.part9".into(),
            ..PickTransparent::default()
        };
        let r = PickRecord::from_transparent(&beam, 0, false).unwrap();
        assert!(r.transparent && !r.hidden);
        assert_eq!(r.label, "Cluster 4 · bsp 0 · volume_light shader");
        assert_eq!(PickRecord::flare(2, 0, Some(r"effects\lens\sun".into()), [0.0; 3], 9.0).label, "Lens flare · sun");
        assert_eq!(PickRecord::sky(0).label, "Sky");
        assert_eq!(PickRecord::from_hit(&PickHit { kind: "other".into(), ..PickHit::default() }, false), None);
    }

    #[test]
    fn a_seen_light_comes_first_and_what_a_wall_hides_comes_last() {
        let id = |kind, owner| PickId::new(kind, 0, 0, owner);
        let at = |kind, owner, distance: f32| PickRecord::of(id(kind, owner), distance, [0.0; 3], "x");
        let wall = at(PickKind::Cluster, 1, 10.0);
        let crate_ = at(PickKind::Object, 2, 6.0);
        let lamp = at(PickKind::Light, 3, 10.1);
        let far = at(PickKind::Light, 4, 30.0);
        let behind = at(PickKind::Object, 5, 12.0);
        let (hit, under) = compose_picks(vec![wall.clone(), behind, far, crate_, lamp], 0);
        assert_eq!(hit.unwrap().id, id(PickKind::Light, 3).encode(), "in the wall's slack, so seen");
        let order: Vec<(u32, bool)> = under.iter().map(|r| (r.id[1], r.hidden)).collect();
        assert_eq!(order, [(2, false), (1, false), (5, true), (4, true)]);

        // Nothing but hidden things: the sky is seen.
        let mut hidden = wall;
        hidden.transparent = true;
        hidden.hidden = true;
        let (hit, under) = compose_picks(vec![hidden], 2);
        assert_eq!(hit.unwrap().pick_kind(), Some(PickKind::Sky));
        assert_eq!(under.len(), 1);
        let (hit, under) = compose_picks(Vec::new(), 0);
        assert_eq!((hit.unwrap().kind.as_str(), under.len()), ("sky", 0));
    }

    #[test]
    fn a_point_is_near_the_ray_within_the_angle_and_in_front() {
        let o = [0.0; 3];
        let d = [1.0, 0.0, 0.0];
        assert_eq!(near_pick_ray(o, d, [10.0, 0.0, 0.0], 0.01), Some(10.0));
        assert!(near_pick_ray(o, d, [10.0, 0.05, 0.0], 0.01).is_some());
        assert_eq!(near_pick_ray(o, d, [10.0, 0.5, 0.0], 0.01), None);
        assert_eq!(near_pick_ray(o, d, [-10.0, 0.0, 0.0], 0.5), None, "behind the eye");
    }

    #[test]
    fn the_params_take_render_picks_point_and_refuse_other_fields() {
        let p: WorldPickParams = serde_json::from_value(serde_json::json!({"x": 0.5, "y": 0.25, "radius": 20})).unwrap();
        assert_eq!((p.x, p.y, p.radius), (0.5, 0.25, Some(20.0)));
        assert!(serde_json::from_value::<WorldPickParams>(serde_json::json!({"x": 0, "y": 0, "lights": true})).is_err());
    }
}
