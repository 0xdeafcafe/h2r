//! The gauges (docs/apps/studio/blockout.md, "Gauges"): sizes judged against
//! the player and the vehicles, read from the base map's own tags when the
//! level opens, so no figure of the game is in the repository.
//!
//! What the tags give: the multiplayer biped's standing and crouching
//! heights, radius, jump velocity, slope limit and top speed
//! (`tag-defs-data/defs/unit.txt`), each vehicle's bounding radius, and for
//! one on wheels or tracks the slope its grip is gone at. What they do not:
//! gravity, the step limit, a vehicle's width, height and turn circle, and
//! what one that hovers climbs. Those are **measured** in a running game (a
//! recorded jump, a Warthog between two walls) and given to
//! [`Gauges::measured`]; until they are, each gauge that needs one says so
//! ([`Gauge::needs`]) and no verdict is invented from it.
//!
//! Every length here is in block-out units, a hundredth of a world unit,
//! as the document's sizes are; [`Gauge::metres`] is the same in metres.

use std::collections::BTreeMap;

use forge_shapes::Shape;
use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::repo::{Body, TagKey, TagSource};

use crate::{Error, Result};

const BIPD: FourCC = FourCC(*b"bipd");
const VEHI: FourCC = FourCC(*b"vehi");

/// `bipd` offsets (`tag-defs-data/defs/unit.txt`).
const JUMP_VELOCITY: usize = 0x1f8;
const HEIGHT_STANDING: usize = 0x268;
const HEIGHT_CROUCHING: usize = 0x26c;
const RADIUS: usize = 0x270;
/// The steepest slope a biped stands on, in radians.
const SLOPE_RADIANS: usize = 0x29c;
/// The cosine of the same, which the game compares a surface's normal with.
const SLOPE_COSINE: usize = 0x2b8;
const MAXIMUM_VELOCITY: usize = 0x2dc;
/// `vehi` offsets: how level a surface's normal is (its z) where a wheel
/// starts to lose its grip and where it has none, and how many points touch
/// the ground (`sim-objects`, `vehicle_physics/forces/friction.rs`).
const GRIP_WHOLE: usize = 0x2c0;
const GRIP_NONE: usize = 0x2c4;
const FRICTION_POINTS: usize = 0x2f0;
/// `obje +0x4`: the bounding sphere's radius (`tag-defs-data/defs/obje.txt`).
const BOUNDING_RADIUS: usize = 0x4;

/// A world unit is 3.048 metres.
const METRES: f32 = 3.048;

/// The vehicles that are gauges by default (Decisions 7): a name and the
/// tag the base holds.
pub const VEHICLES: [(&str, &str); 3] = [
    ("warthog", "objects\\vehicles\\warthog\\warthog"),
    ("ghost", "objects\\vehicles\\ghost\\ghost"),
    ("scorpion", "objects\\vehicles\\scorpion\\scorpion"),
];

/// What a game measured (`blockout.gauges`' `measured`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measured {
    /// World units a second squared, from a recorded jump's apex and air
    /// time.
    #[serde(default)]
    pub gravity: Option<f32>,
    /// World units: the step the player climbs without jumping.
    #[serde(default)]
    pub step: Option<f32>,
    /// Per vehicle name.
    #[serde(default)]
    pub vehicles: BTreeMap<String, VehicleMeasure>,
    /// Per vehicle name, degrees: the steepest slope it drove up from
    /// standing.
    #[serde(default)]
    pub climb: BTreeMap<String, f32>,
}

/// A vehicle measured in a game, world units.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleMeasure {
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    /// The turn circle's diameter.
    #[serde(default)]
    pub turn: Option<f32>,
}

/// A vehicle's gauge: what its tag gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Vehicle {
    pub name: String,
    pub tag: String,
    /// World units: the bounding sphere's radius, an upper bound of any
    /// half-extent.
    pub bound_radius: f32,
    /// Degrees: the slope its wheels or tracks have no grip on, which it
    /// cannot climb however strong its engine is. `None` for one that hovers.
    pub grip_degrees: Option<f32>,
    pub measure: VehicleMeasure,
}

/// The gauges of one base map.
#[derive(Clone, Debug, PartialEq)]
pub struct Gauges {
    /// The tag the biped was read from.
    pub biped: String,
    /// World units, as the tag has them.
    pub stand: f32,
    pub crouch: f32,
    pub radius: f32,
    pub jump_velocity: f32,
    pub slope_degrees: f32,
    pub run_speed: f32,
    pub vehicles: Vec<Vehicle>,
    pub measured: Measured,
}

/// One gauge as the bench and the API show it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Gauge {
    pub name: String,
    /// Block-out units, or degrees for a slope, or units a second for
    /// the speeds; `None` when it is not known.
    pub value: Option<f32>,
    pub unit: &'static str,
    /// The same in metres, for a length.
    pub metres: Option<f32>,
    /// Where it was read, or how it will be measured.
    pub source: String,
    /// What is missing, when `value` is `None`.
    pub needs: Option<String>,
}

fn length(name: &str, wu: Option<f32>, source: impl Into<String>, needs: &str) -> Gauge {
    Gauge {
        name: name.to_owned(),
        value: wu.map(|v| v * 100.0),
        unit: "u",
        metres: wu.map(|v| v * METRES),
        source: source.into(),
        needs: wu.is_none().then(|| needs.to_owned()),
    }
}

fn f32_at(bytes: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn root(src: &mut dyn TagSource, key: &TagKey) -> Result<Option<Vec<u8>>> {
    let Some(tag) = src.read(key).map_err(|e| Error::Base(format!("{key}: {e}")))? else { return Ok(None) };
    match tag.body {
        Body::Tree(t) => t
            .nodes
            .first()
            .map(|n| Some(n.bytes.clone()))
            .ok_or_else(|| Error::Base(format!("{key} has no root"))),
        Body::Alias { owner, .. } => Err(Error::Base(format!(
            "{key} is an alias of {owner}, not a tag of its own"
        ))),
    }
}

/// A field of `root`, which must be a finite size when `positive`.
fn field(root: &[u8], at: usize, what: &str, key: &TagKey, positive: bool) -> Result<f32> {
    let v = f32_at(root, at)
        .ok_or_else(|| Error::Base(format!("{key}: the root is too short for {what}")))?;
    if !v.is_finite() || (positive && v <= 0.0) {
        return Err(Error::Base(format!("{key}: {what} is {v}")));
    }
    Ok(v)
}

/// The steepest slope a biped stands on, in degrees. The game goes by the
/// cosine, so that is taken; the angle where a tag leaves it out.
fn stands_on(root: &[u8], key: &TagKey) -> Result<f32> {
    let cosine = f32_at(root, SLOPE_COSINE).filter(|c| *c > 0.0 && *c < 1.0);
    match cosine {
        Some(c) => Ok(c.acos().to_degrees()),
        None => Ok(field(root, SLOPE_RADIANS, "maximum slope angle", key, true)?.to_degrees()),
    }
}

/// The slope, in degrees, on which nothing of a vehicle grips. `None` when
/// it touches the ground at no point, or its tag does not say.
fn grips_to(root: &[u8]) -> Option<f32> {
    let points = root.get(FRICTION_POINTS..FRICTION_POINTS + 4)?;
    let points = i32::from_le_bytes(points.try_into().ok()?);
    let (whole, none) = (f32_at(root, GRIP_WHOLE)?, f32_at(root, GRIP_NONE)?);
    (points > 0 && none > 0.0 && none < whole && whole <= 1.0).then(|| none.acos().to_degrees())
}

impl Gauges {
    /// Reads the gauges from `src`: the biped at `biped`, and each of
    /// `vehicles` (name, tag path) the base holds. A vehicle the base does
    /// not hold is left out; the biped missing is an error.
    pub fn read(
        src: &mut dyn TagSource,
        biped: &str,
        vehicles: &[(&str, &str)],
    ) -> Result<Gauges> {
        Self::read_by(&mut |key| root(src, key), biped, vehicles)
    }

    /// [`Self::read`] by `root`: the bytes a tag starts with, or `None` of one
    /// that is not there.
    pub fn read_by(
        root: &mut dyn FnMut(&TagKey) -> Result<Option<Vec<u8>>>,
        biped: &str,
        vehicles: &[(&str, &str)],
    ) -> Result<Gauges> {
        let key = TagKey::new(BIPD, biped);
        let b = root(&key)?.ok_or_else(|| Error::Base(format!("the base has no {key}")))?;
        let stand = field(&b, HEIGHT_STANDING, "standing height", &key, true)?;
        let crouch = field(&b, HEIGHT_CROUCHING, "crouching height", &key, true)?;
        let radius = field(&b, RADIUS, "radius", &key, true)?;
        let jump_velocity = field(&b, JUMP_VELOCITY, "jump velocity", &key, false)?;
        let slope_degrees = stands_on(&b, &key)?;
        let run_speed = field(&b, MAXIMUM_VELOCITY, "maximum velocity", &key, false)?;
        let mut found = Vec::new();
        for (name, path) in vehicles {
            let key = TagKey::new(VEHI, *path);
            let Some(v) = root(&key)? else { continue };
            found.push(Vehicle {
                name: (*name).to_owned(),
                tag: (*path).to_owned(),
                bound_radius: field(&v, BOUNDING_RADIUS, "bounding radius", &key, true)?,
                grip_degrees: grips_to(&v),
                measure: VehicleMeasure::default(),
            });
        }
        Ok(Gauges {
            biped: biped.to_owned(),
            stand,
            crouch,
            radius,
            jump_velocity,
            slope_degrees,
            run_speed,
            vehicles: found,
            measured: Measured::default(),
        })
    }

    /// These gauges with what a game measured.
    pub fn measured(mut self, m: Measured) -> Gauges {
        for v in &mut self.vehicles {
            if let Some(x) = m.vehicles.get(&v.name) {
                v.measure = x.clone();
            }
        }
        self.measured = m;
        self
    }

    /// Jump height, world units: `v^2 / 2g`; `None` until gravity is measured.
    pub fn jump_up(&self) -> Option<f32> {
        let g = self.measured.gravity.filter(|g| *g > 0.0)?;
        Some(self.jump_velocity * self.jump_velocity / (2.0 * g))
    }

    /// Jump reach on the level, world units: the run speed times the air
    /// time `2v / g`.
    pub fn jump_across(&self) -> Option<f32> {
        let g = self.measured.gravity.filter(|g| *g > 0.0)?;
        Some(self.run_speed * 2.0 * self.jump_velocity / g)
    }

    /// The player, then each vehicle, as the ground's brush judges them
    /// (`ground_edit::Ground::climb`). A vehicle's width and height are its
    /// bounding sphere's until they are measured, which is never too small.
    /// Its slope is
    /// the one it was seen to climb, or else the one its grip is gone at; one
    /// that hovers has none until it is measured, and the brush says so.
    pub fn climbers(&self) -> Vec<ground_edit::Climber> {
        let player = ground_edit::Climber {
            name: "player".into(),
            width: self.radius * 2.0,
            tall: Some(self.stand),
            slope: Some(self.slope_degrees),
            step: self.measured.step,
        };
        let vehicles = self.vehicles.iter().map(|v| ground_edit::Climber {
            name: v.name.clone(),
            width: v.measure.width.unwrap_or(v.bound_radius * 2.0),
            tall: Some(v.measure.height.unwrap_or(v.bound_radius * 2.0)),
            slope: self.measured.climb.get(&v.name).copied().or(v.grip_degrees),
            step: None,
        });
        std::iter::once(player).chain(vehicles).collect()
    }

    /// Every gauge, in the order the bench lists them.
    pub fn rows(&self) -> Vec<Gauge> {
        let bipd = format!("{} (bipd)", self.biped);
        let gravity = "gravity, measured from a recorded jump";
        let mut out = vec![
            length("stand", Some(self.stand), &bipd, ""),
            length("crouch", Some(self.crouch), &bipd, ""),
            length("width", Some(self.radius * 2.0), format!("{bipd}, twice the radius"), ""),
            length(
                "step",
                self.measured.step,
                "measured: the step the player climbs without a jump",
                "a measured step; the biped has no step field mapped",
            ),
            length(
                "jump up",
                self.jump_up(),
                format!("{bipd} jump velocity, squared over twice gravity"),
                gravity,
            ),
            length(
                "jump across",
                self.jump_across(),
                format!("{bipd} top speed times the air time"),
                gravity,
            ),
        ];
        out.push(Gauge {
            name: "slope".into(),
            value: Some(self.slope_degrees),
            unit: "degrees",
            metres: None,
            source: bipd,
            needs: None,
        });
        for v in &self.vehicles {
            let tag = format!("{} (vehi)", v.tag);
            out.push(length(
                &format!("{} width", v.name),
                v.measure.width,
                "measured: the vehicle between two walls",
                "a measured width; the tag gives only its bounding sphere",
            ));
            out.push(length(
                &format!("{} height", v.name),
                v.measure.height,
                "measured: the vehicle under a ceiling",
                "a measured height; the tag gives only its bounding sphere",
            ));
            out.push(length(
                &format!("{} turn", v.name),
                v.measure.turn,
                "measured: the circle the vehicle turns in at full lock",
                "a measured turn circle",
            ));
            let climbed = self.measured.climb.get(&v.name).copied();
            out.push(Gauge {
                name: format!("{} climb", v.name),
                value: climbed.or(v.grip_degrees),
                unit: "degrees",
                metres: None,
                source: match (climbed, v.grip_degrees) {
                    (None, Some(_)) => format!("{tag}, the slope its grip is gone at (an upper bound)"),
                    _ => "measured: the steepest slope it drove up from standing".into(),
                },
                needs: (climbed.or(v.grip_degrees).is_none())
                    .then(|| "a measured climb; it hovers, and its tag has no slope for that".into()),
            });
            out.push(length(
                &format!("{} bound", v.name),
                Some(v.bound_radius * 2.0),
                format!("{tag}, bounding sphere diameter (an upper bound)"),
                "",
            ));
        }
        out
    }
}

/// One row of THIS BRUSH: a sentence, and its answer where there is one.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Verdict {
    pub row: String,
    /// `None` when the gauge it needs is not known.
    pub ok: Option<bool>,
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// What a brush of `shape` and `size` (units) is, as the player and the
/// vehicles meet it.
pub fn verdicts(g: &Gauges, shape: Shape, size: [u16; 3]) -> Vec<Verdict> {
    let (x, y, z) = (f32::from(size[0]), f32::from(size[1]), f32::from(size[2]));
    let (stand, crouch) = (g.stand * 100.0, g.crouch * 100.0);
    let mut out = Vec::new();
    let class = if z <= crouch {
        "cover for a crouch"
    } else if z <= stand {
        "cover for a stand"
    } else {
        "taller than the player"
    };
    out.push(Verdict {
        row: format!("top {z} u: {class}"),
        ok: None,
    });
    match g.jump_up() {
        Some(j) => out.push(Verdict {
            row: format!("jump {} (up {:.0} u)", yes(z <= j * 100.0), j * 100.0),
            ok: Some(z <= j * 100.0),
        }),
        None => out.push(Verdict {
            row: "jump: not known, gravity is not measured".into(),
            ok: None,
        }),
    }
    let width = x.min(y);
    let chief = g.radius * 200.0;
    out.push(Verdict {
        row: format!("wide {width} u: Chief {}", yes(width >= chief)),
        ok: Some(width >= chief),
    });
    if matches!(shape, Shape::Ramp | Shape::Stairs) && x > 0.0 {
        let slope = (z / x).atan().to_degrees();
        out.push(Verdict {
            row: format!(
                "slope {slope:.0} degrees: walk {} (limit {:.0})",
                yes(slope <= g.slope_degrees),
                g.slope_degrees
            ),
            ok: Some(slope <= g.slope_degrees),
        });
    }
    for v in &g.vehicles {
        match v.measure.width {
            Some(w) => out.push(Verdict {
                row: format!("wide {width} u: {} {}", v.name, yes(width >= w * 100.0)),
                ok: Some(width >= w * 100.0),
            }),
            None => out.push(Verdict {
                row: format!(
                    "wide {width} u: {} not known, width is not measured (bound {:.0} u)",
                    v.name,
                    v.bound_radius * 200.0
                ),
                ok: None,
            }),
        }
    }
    out
}

/// A figure stood at the cursor: a box, world units.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Figure {
    pub name: String,
    pub size: [f32; 3],
    pub at: [f32; 3],
}

/// A ring on the ground, world units.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ring {
    pub name: String,
    pub radius: f32,
    pub at: [f32; 3],
}

/// What the World draws for the gauges at `at` (the cursor on the
/// ground): the player standing and crouched, each measured vehicle's
/// box, and the ring of the jump's reach.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Overlay {
    pub figures: Vec<Figure>,
    pub rings: Vec<Ring>,
}

pub fn overlay(g: &Gauges, at: [f32; 3]) -> Overlay {
    let d = g.radius * 2.0;
    let mut figures = vec![
        Figure {
            name: "stand".into(),
            size: [d, d, g.stand],
            at,
        },
        Figure {
            name: "crouch".into(),
            size: [d, d, g.crouch],
            at: [at[0] + d * 1.5, at[1], at[2]],
        },
    ];
    for (i, v) in g.vehicles.iter().enumerate() {
        if let (Some(w), Some(h)) = (v.measure.width, v.measure.height) {
            figures.push(Figure {
                name: v.name.clone(),
                size: [w, w, h],
                at: [at[0] + d * 3.0 * (i as f32 + 1.0), at[1], at[2]],
            });
        }
    }
    let mut rings = Vec::new();
    if let Some(r) = g.jump_across() {
        rings.push(Ring {
            name: "jump across".into(),
            radius: r,
            at,
        });
    }
    Overlay { figures, rings }
}
