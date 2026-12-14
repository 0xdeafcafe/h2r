//! `vehicle.drive`'s writer: a donor's Halo 2 drive refitted onto a
//! converted vehicle's own body (docs/dev/cross-game-data.md, "Catalogue").
//!
//! A vehicle whose drive is not at home under the gameplay axis's model
//! climbs the ladder (`facets.yaml`: bound, `refit`) to a donor: the
//! gameplay sandbox's vehicle of its role or alias, else that sandbox's
//! donor of its type (`donors: { vehicle.type1: vehicle.warthog }`). A
//! game registers a reader of its vehicles' own drive
//! ([`tags::facets::DriveReader`], claimed by the tag's format); a vehicle
//! no reader claims (a Halo 2 or Halo 3 tag) is left alone. For one a
//! reader claims, the build writes, at level build:
//!
//! | Tag | What |
//! |---|---|
//! | the vehicle (`vehi`) | the donor's whole drive, one span from one donor ([`DRIVE_SPAN`], gears included, [`GROUND_SPAN`]), its strengths ([`STRENGTHS`], [`GEAR_STRENGTHS`]) scaled by own mass over the donor's; the type's ground points from the vehicle's own points ([`wheeled`]) |
//! | its render model (`mode`) | a marker on node 0 per own point, rotated from the point's forward and up |
//! | its physics model (`phmo`) | its own bodies, the mass the vehicle's own (bodies and inertia scaled alike) |
//!
//! The reader's source (Halo 1's `h1mv` entry) is never changed. A vehicle
//! of a type with a writer and no donor is a build error naming it; a type
//! with no writer yet (tread, hover, flying, turret) is left alone.

use std::collections::HashMap;

use tags::defs::{Kind, Record, Str, StructDef, Val, default_record};
use tags::facets::{DriveKind, DriveReader, OwnDrive};
use tags::repo::{LooseTag, Result, TagKey, TagSource};

use super::{FourCC, SandboxSource, def_of, sheets};
use crate::facets::{Rung, Step};
use crate::sandbox::Row;

mod wheeled;

/// The facet.
pub(super) const FACET: &str = "vehicle.drive";

/// The type and drive block of the `vehi` root, `+0x1f0..+0x284`, less
/// what is not drive (the flip prompt, training type, size, fixed weapon,
/// crouch, seat accelerations, blur): copied whole from one donor, so no
/// field of it (the control word) is left at the definition's default.
pub(super) const DRIVE_SPAN: &[&str] = &[
    "vehicle_type",
    "control",
    "maximum_forward_speed",
    "maximum_reverse_speed",
    "speed_acceleration",
    "speed_deceleration",
    "maximum_left_turn",
    "maximum_right_turn",
    "wheel_circumference",
    "turn_rate",
    "specific_type",
    "steering_scale",
    "steering_penalty_exponent",
    "steering_penalty",
    "maximum_left_slide",
    "maximum_right_slide",
    "slide_acceleration",
    "slide_deceleration",
    "minimum_flipping_angular_velocity",
    "maximum_flipping_angular_velocity",
    "damping_cusp_angle",
    "damping_exponent",
    "engine_moment",
    "engine_maximum_angular_velocity",
    GEARS,
    "flight_torque_scale",
    "air_drag_deceleration",
    "thrust_multiplier",
];

/// The ground laws, `vehi +0x2ac..+0x2e8` (docs/games/h3/vehicles.md,
/// `GROUND_FIELDS`).
pub(super) const GROUND_SPAN: &[&str] = &[
    "vehicle_physics_flags",
    "ground_friction",
    "ground_depth",
    "ground_damp_factor",
    "ground_moving_friction",
    "ground_maximum_slope_0",
    "ground_maximum_slope_1",
    "anti_gravity_bank_lift",
    "steering_bank_reaction_scale",
    "gravity_scale",
    "vehicle_physics_radius",
];

/// The gears block (`vehi +0x268`).
pub(super) const GEARS: &str = "gears";

/// Root fields of the span that are strengths: scaled by own mass over
/// the donor's, so the vehicle accelerates as the donor does.
pub(super) const STRENGTHS: &[&str] = &["engine_moment"];

/// A gear's strengths: its torques (docs/games/h3/vehicles.md,
/// `GEAR_FIELDS`); the shape, shift and ratio fields are not scaled.
pub(super) const GEAR_STRENGTHS: &[&str] = &[
    "drive_at_rest",
    "drive_at_peak",
    "drive_at_limit",
    "drive_at_double_limit",
    "coast_at_rest",
    "coast_at_peak",
    "coast_at_limit",
    "coast_at_double_limit",
];

/// `obje +0x34`: the model (`hlmt`); `hlmt +0x0` its render model and
/// `+0x20` its physics model.
const OBJECT_MODEL: usize = 0x34;
const RENDER_MODEL: usize = 0x0;
const PHYSICS_MODEL: usize = 0x20;

/// A marker the build adds to a render model: on node 0, in node 0's space.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Marker {
    pub name: String,
    pub translation: [f32; 3],
    /// A unit quaternion, `i, j, k, w`.
    pub rotation: [f32; 4],
}

/// What the build changes in a vehicle's model tags.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    /// Marker groups added to (or replacing those of the same name in) a
    /// render model.
    Markers(Vec<Marker>),
    /// A physics model's mass.
    Mass(f32),
}

/// One vehicle's fill: the step it records and the root fields it sets.
pub(super) struct Plan {
    pub step: Step,
    pub fields: Vec<(String, Val)>,
}

/// Every vehicle's fill and the model tags they change, planned when the
/// source opens.
#[derive(Default)]
pub(super) struct Plans {
    pub vehicles: HashMap<TagKey, Plan>,
    pub parts: HashMap<TagKey, (TagKey, Part)>,
}

/// What a type's writer gives: the root fields of its ground points and
/// the markers they name.
pub(super) struct Points {
    pub fields: Vec<(String, Val)>,
    pub markers: Vec<Marker>,
}

/// A float field's value.
pub(super) fn float(v: Option<&Val>) -> Option<f32> {
    match v {
        Some(Val::Float(f)) => Some(*f),
        _ => None,
    }
}

/// A float list's values.
pub(super) fn floats(v: Option<&Val>) -> Option<Vec<f32>> {
    match v {
        Some(Val::List(l)) => l.iter().map(|x| float(Some(x))).collect(),
        _ => None,
    }
}

/// The element definition of block `name` of `def`.
pub(super) fn block_def<'a>(def: &'a StructDef, name: &str) -> Option<&'a StructDef> {
    def.fields.iter().find(|f| f.name == name).and_then(|f| match &f.kind {
        Kind::Block(b) => Some(&**b),
        _ => None,
    })
}

fn scale(rec: &mut Record, names: &[&str], by: f32) {
    for name in names {
        if let Some(Val::Float(f)) = rec.get_mut(name) {
            *f *= by;
        }
    }
}

/// The donor's span, its strengths scaled by `by`.
fn donor_span(donor: &Record, by: f32) -> std::result::Result<Vec<(String, Val)>, String> {
    let mut out = Vec::new();
    for name in DRIVE_SPAN.iter().chain(GROUND_SPAN) {
        let mut v = donor.get(name).cloned().ok_or_else(|| format!("the donor has no {name}"))?;
        if *name == GEARS {
            if let Val::Block(gears) = &mut v {
                for g in gears.iter_mut() {
                    scale(g, GEAR_STRENGTHS, by);
                }
            }
        } else if STRENGTHS.contains(name)
            && let Val::Float(f) = &mut v
        {
            *f *= by;
        }
        out.push(((*name).to_owned(), v));
    }
    Ok(out)
}

impl<S: TagSource> SandboxSource<S> {
    /// Plans each `vehicle.drive` fill of the ladder's steps (module docs):
    /// a step with a donor, or one whose role the gameplay sandbox has no
    /// object for (the type's donor then).
    pub(super) fn plan_drives(&mut self) -> Result<()> {
        if self.drive_readers.is_empty() {
            return Ok(());
        }
        let steps: Vec<Step> = self
            .steps
            .iter()
            .filter(|s| s.facet == FACET && (s.rung.fills() || s.rung == Rung::Absent))
            .cloned()
            .collect();
        for step in steps {
            let Some(tag) = self.inner.read(&step.object)? else { continue };
            let Some(format) = tag.tree().map(|t| t.format) else { continue };
            let Some(reader) = self.drive_readers.iter().copied().find(|r| r.claims(format)) else {
                continue;
            };
            let own = self.own_drive(reader, &tag)?;
            let Some(own) = own else { continue };
            // One writer per type; the others are later slices.
            let write: fn(&Record, &OwnDrive, &[f32; 3], &[f32; 4]) -> std::result::Result<Points, String> =
                match own.kind {
                    DriveKind::Wheeled => wheeled::points,
                    _ => continue,
                };
            let step = self.drive_donor(step, own.kind)?;
            let plan = self.plan_drive(&tag, &own, step, write)?;
            self.drives.vehicles.insert(tag.key.clone(), plan);
        }
        Ok(())
    }

    fn own_drive(&mut self, reader: &'static dyn DriveReader, tag: &LooseTag) -> Result<Option<OwnDrive>> {
        let inner = &mut self.inner;
        let own = reader.read(tag, &mut |k| inner.read(k));
        own.map_err(|e| self.fail(&tag.key, format!("{FACET}: {e}")))
    }

    /// The step with its donor: the ladder's, else the gameplay sandbox's
    /// donor of the vehicle's type (`donors.vehicle.type<N>`). None is an
    /// error naming the vehicle.
    fn drive_donor(&self, mut step: Step, kind: DriveKind) -> Result<Step> {
        if step.donor.is_some() {
            return Ok(step);
        }
        let row = format!("vehicle.type{}", kind.word());
        let x = self.resolved.provider(&step.sandbox).or_else(|| self.resolved.get(&step.sandbox));
        let donor = x
            .and_then(|x| x.donors.get(&row))
            .and_then(|role| match x.and_then(|x| x.roles.get(role)) {
                Some(Row::Tag(p)) => Some(p.key.clone()),
                _ => None,
            })
            .filter(|k| *k != step.object);
        let Some(donor) = donor else {
            return Err(self.fail(
                &step.object,
                format!(
                    "{FACET} ({}): no donor: sandbox {} has no vehicle for the role or its alias, and no donors.{row}",
                    step.role, step.sandbox
                ),
            ));
        };
        step.rung = Rung::Donor;
        step.donor = Some(donor);
        Ok(step)
    }

    /// A vehicle's model tags: its render model and physics model.
    fn model_tags(&mut self, vehicle: &LooseTag) -> Result<(Option<TagKey>, Option<TagKey>)> {
        let hlmt = vehicle
            .tree()
            .and_then(|t| t.nodes.first())
            .and_then(|root| sheets::ref_at(root, OBJECT_MODEL))
            .filter(|k| k.group == FourCC(*b"hlmt"));
        let Some(hlmt) = hlmt else { return Ok((None, None)) };
        let Some(model) = self.inner.read(&hlmt)? else { return Ok((None, None)) };
        let root = model.tree().and_then(|t| t.nodes.first());
        let at = |o: usize, g: &[u8; 4]| root.and_then(|r| sheets::ref_at(r, o)).filter(|k| k.group == FourCC(*g));
        Ok((at(RENDER_MODEL, b"mode"), at(PHYSICS_MODEL, b"phmo")))
    }

    /// A physics model's mass: its root's, else its bodies' sum.
    fn model_mass(&mut self, key: &TagKey) -> Result<Option<f32>> {
        let Some(tag) = self.inner.read(key)? else { return Ok(None) };
        let rec = self.rec_of(&tag)?;
        let root = float(rec.get("mass")).filter(|m| *m > 0.0);
        let bodies: f32 = match rec.get("rigid_bodies") {
            Some(Val::Block(b)) => b.iter().filter_map(|r| float(r.get("mass"))).sum(),
            _ => 0.0,
        };
        Ok(root.or((bodies > 0.0).then_some(bodies)))
    }

    /// Node 0's default place in the object: its translation and rotation.
    fn node_zero(&mut self, mode: &TagKey) -> Result<([f32; 3], [f32; 4])> {
        let tag = self.inner.read(mode)?.ok_or_else(|| self.fail(mode, format!("{FACET}: the render model is not in the store")))?;
        let rec = self.rec_of(&tag)?;
        let node = match rec.get("nodes") {
            Some(Val::Block(n)) => n.first().cloned(),
            _ => None,
        };
        let t = node.as_ref().and_then(|n| floats(n.get("translation"))).filter(|v| v.len() == 3);
        let q = node.as_ref().and_then(|n| floats(n.get("orientation"))).filter(|v| v.len() == 4);
        Ok((
            t.map_or([0.0; 3], |v| [v[0], v[1], v[2]]),
            q.filter(|q| q.iter().any(|x| *x != 0.0)).map_or([0.0, 0.0, 0.0, 1.0], |v| [v[0], v[1], v[2], v[3]]),
        ))
    }

    fn plan_drive(
        &mut self,
        tag: &LooseTag,
        own: &OwnDrive,
        step: Step,
        write: fn(&Record, &OwnDrive, &[f32; 3], &[f32; 4]) -> std::result::Result<Points, String>,
    ) -> Result<Plan> {
        let key = tag.key.clone();
        let donor_key = step.donor.clone().expect("drive_donor gives a donor");
        let fail = |s: &Self, why: String| s.fail(&key, format!("{FACET} from {donor_key}: {why}"));
        let donor_tag = self.inner.read(&donor_key)?.ok_or_else(|| fail(self, "the donor is not in the store".into()))?;
        let donor = self.rec_of(&donor_tag)?;
        let (_, donor_phmo) = self.model_tags(&donor_tag)?;
        let donor_mass = match donor_phmo {
            Some(p) => self.model_mass(&p)?,
            None => None,
        };
        let donor_mass = donor_mass.ok_or_else(|| fail(self, "the donor's physics model has no mass".into()))?;
        if !(own.mass > 0.0) {
            return Err(fail(self, format!("its own mass is {}", own.mass)));
        }
        let (mode, phmo) = self.model_tags(tag)?;
        let mode = mode.ok_or_else(|| fail(self, "it has no render model for its ground point markers".into()))?;
        let phmo = phmo.ok_or_else(|| fail(self, "it has no physics model".into()))?;
        let (t0, q0) = self.node_zero(&mode)?;
        let mut fields = donor_span(&donor, own.mass / donor_mass).map_err(|e| fail(self, e))?;
        let points = write(&donor, own, &t0, &q0).map_err(|e| fail(self, e))?;
        fields.extend(points.fields);
        self.plan_part(&key, mode, Part::Markers(points.markers))?;
        self.plan_part(&key, phmo, Part::Mass(own.mass))?;
        Ok(Plan { step, fields })
    }

    /// Records a model tag's change; two vehicles sharing the tag must ask
    /// for the same one.
    fn plan_part(&mut self, vehicle: &TagKey, key: TagKey, part: Part) -> Result<()> {
        if let Some((other, have)) = self.drives.parts.get(&key)
            && *have != part
        {
            return Err(self.fail(vehicle, format!("{FACET}: {key} is also {other}'s, which needs it otherwise")));
        }
        self.drives.parts.insert(key, (vehicle.clone(), part));
        Ok(())
    }

    /// The planned fill of `tag`: the step it records, when it changed the
    /// tag.
    pub(super) fn vehicle_drive(&mut self, tag: LooseTag) -> Result<(LooseTag, Option<Step>)> {
        let Some(plan) = self.drives.vehicles.get(&tag.key) else { return Ok((tag, None)) };
        let (step, fields) = (plan.step.clone(), plan.fields.clone());
        let key = tag.key.clone();
        let mut rec = self.rec_of(&tag)?;
        let mut changed = false;
        for (name, v) in fields {
            if rec.at(&name) != Some(&v) {
                rec.set(&name, v).map_err(|e| self.fail(&key, format!("{FACET}: {name}: {e}")))?;
                changed = true;
            }
        }
        if !changed {
            return Ok((tag, None));
        }
        Ok((self.tag_of(&key, &tag, &rec)?, Some(step)))
    }

    /// A model tag a planned fill changes, changed.
    pub(super) fn drive_part(&mut self, tag: LooseTag) -> Result<LooseTag> {
        let Some((_, part)) = self.drives.parts.get(&tag.key).cloned() else { return Ok(tag) };
        let key = tag.key.clone();
        let mut rec = self.rec_of(&tag)?;
        let err = |s: &Self, e: String| s.fail(&key, format!("{FACET}: {e}"));
        match part {
            Part::Markers(markers) => add_markers(&mut rec, &markers).map_err(|e| err(self, e))?,
            Part::Mass(mass) => set_mass(&mut rec, mass),
        }
        self.tag_of(&key, &tag, &rec)
    }
}

/// Adds a marker group per marker to a render model, replacing a group of
/// the same name.
fn add_markers(rec: &mut Record, markers: &[Marker]) -> std::result::Result<(), String> {
    let def = def_of(FourCC(*b"mode"))?;
    let group_def = block_def(def, "marker_groups").ok_or("mode has no marker_groups")?;
    let marker_def = block_def(group_def, "markers").ok_or("marker_groups has no markers")?;
    let mut groups = match rec.get("marker_groups") {
        Some(Val::Block(b)) => b.clone(),
        _ => Vec::new(),
    };
    for m in markers {
        let name = Val::String(Str::Text(m.name.clone()));
        groups.retain(|g| g.get("name") != Some(&name));
        let mut marker = default_record(marker_def);
        let set = |r: &mut Record, field: &str, v: Val| r.set(field, v).map_err(|e| format!("marker {}: {e}", m.name));
        set(&mut marker, "region", Val::Int(-1))?;
        set(&mut marker, "permutation", Val::Int(-1))?;
        set(&mut marker, "node", Val::Int(0))?;
        set(&mut marker, "translation", Val::floats(&m.translation))?;
        set(&mut marker, "rotation", Val::floats(&m.rotation))?;
        let mut group = default_record(group_def);
        set(&mut group, "name", name)?;
        set(&mut group, "markers", Val::Block(vec![marker]))?;
        groups.push(group);
    }
    rec.set("marker_groups", Val::Block(groups)).map_err(|e| e.to_string())
}

/// A physics model's mass `mass`: the root's, and each body's and its
/// inertia scaled alike, so the bodies keep their share and shape.
fn set_mass(rec: &mut Record, mass: f32) {
    let bodies: f32 = match rec.get("rigid_bodies") {
        Some(Val::Block(b)) => b.iter().filter_map(|r| float(r.get("mass"))).sum(),
        _ => 0.0,
    };
    let before = if bodies > 0.0 { bodies } else { float(rec.get("mass")).unwrap_or(0.0) };
    if let Some(Val::Float(m)) = rec.get_mut("mass") {
        *m = mass;
    }
    if before <= 0.0 {
        return;
    }
    let by = mass / before;
    if let Some(Val::Block(b)) = rec.get_mut("rigid_bodies") {
        for body in b.iter_mut() {
            scale(body, &["mass"], by);
            for row in ["inertia_tensor_x", "inertia_tensor_y", "inertia_tensor_z"] {
                if let Some(Val::List(l)) = body.get_mut(row) {
                    for x in l.iter_mut() {
                        if let Val::Float(f) = x {
                            *f *= by;
                        }
                    }
                }
            }
        }
    }
}

/// The rotation taking node 0's frame (`q0`) to the frame of `forward`
/// and `up` in the object, as a quaternion `i, j, k, w`; the identity
/// frame where the two are degenerate.
pub(super) fn marker_rotation(forward: [f32; 3], up: [f32; 3], q0: &[f32; 4]) -> [f32; 4] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let unit = |a: [f32; 3]| {
        let l = dot(a, a).sqrt();
        (l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
    };
    let frame = unit(forward).and_then(|x| {
        let u = [up[0] - x[0] * dot(up, x), up[1] - x[1] * dot(up, x), up[2] - x[2] * dot(up, x)];
        unit(u).map(|z| (x, [z[1] * x[2] - z[2] * x[1], z[2] * x[0] - z[0] * x[2], z[0] * x[1] - z[1] * x[0]], z))
    });
    let (x, y, z) = frame.unwrap_or(([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
    // The frame in node 0's space: each axis rotated by node 0's inverse.
    let inv = [-q0[0], -q0[1], -q0[2], q0[3]];
    let (x, y, z) = (rotate(&inv, x), rotate(&inv, y), rotate(&inv, z));
    // Columns x, y, z to a quaternion.
    let (m00, m11, m22) = (x[0], y[1], z[2]);
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(y[2] - z[1]) / s, (z[0] - x[2]) / s, (x[1] - y[0]) / s, 0.25 * s]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [0.25 * s, (y[0] + x[1]) / s, (z[0] + x[2]) / s, (y[2] - z[1]) / s]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [(y[0] + x[1]) / s, 0.25 * s, (z[1] + y[2]) / s, (z[0] - x[2]) / s]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [(z[0] + x[2]) / s, (z[1] + y[2]) / s, 0.25 * s, (x[1] - y[0]) / s]
    };
    let l = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if l > 1e-6 { [q[0] / l, q[1] / l, q[2] / l, q[3] / l] } else { [0.0, 0.0, 0.0, 1.0] }
}

/// `v` rotated by the unit quaternion `q` (`i, j, k, w`).
pub(super) fn rotate(q: &[f32; 4], v: [f32; 3]) -> [f32; 3] {
    let (qx, qy, qz, w) = (q[0], q[1], q[2], q[3]);
    // t = 2 (q × v); v' = v + w t + q × t.
    let t = [2.0 * (qy * v[2] - qz * v[1]), 2.0 * (qz * v[0] - qx * v[2]), 2.0 * (qx * v[1] - qy * v[0])];
    [
        v[0] + w * t[0] + (qy * t[2] - qz * t[1]),
        v[1] + w * t[1] + (qz * t[0] - qx * t[2]),
        v[2] + w * t[2] + (qx * t[1] - qy * t[0]),
    ]
}

/// `p` in node 0's space: node 0 at `t0` rotated by `q0` in the object.
pub(super) fn in_node_zero(p: [f32; 3], t0: &[f32; 3], q0: &[f32; 4]) -> [f32; 3] {
    let inv = [-q0[0], -q0[1], -q0[2], q0[3]];
    rotate(&inv, [p[0] - t0[0], p[1] - t0[1], p[2] - t0[2]])
}
