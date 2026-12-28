//! `vehicle.drive`'s writer (docs/dev/cross-game-data.md, "`vehicle.drive`"):
//! a vehicle whose drive is not at home under the physics axis's model
//! climbs the ladder (`facets.yaml`: bound, `refit`) to a donor of its
//! type: the physics sandbox's vehicle of its role or alias (one of
//! another type is skipped: a Mongoose aliased to a Ghost takes no hover
//! drive), else that sandbox's donor of its type
//! (`donors: { vehicle.type1: vehicle.warthog }`). Games register a reader
//! of their vehicles' own drive and a maker of their own drive record
//! ([`tags::facets::Drives`]), each by movement model word, so the build
//! names no game. For a vehicle of own model `O` under the physics of `T`:
//!
//! | Registered | The build writes, at level build |
//! |---|---|
//! | a reader for `O` (refit: a converted vehicle under Halo 2's drive) | the vehicle (`vehi`): the donor's whole drive, one span from one donor ([`DRIVE_SPAN`], gears included, [`GROUND_SPAN`]), its strengths ([`STRENGTHS`], [`GEAR_STRENGTHS`]) scaled by own mass over the donor's, the type's ground points from the vehicle's own points ([`wheeled`]), the phantom for them ([`phantom`]: a wheel sphere per friction point, the lift box) and the donor's powered seats (a boat, plane, hover vehicle or flier whose donor has none is an error); its render model (`mode`): a marker on node 0 per own point, rotated from the point's forward and up; its physics model (`phmo`): the vehicle's own mass (bodies and inertia scaled alike). That is the whole Halo 2 body `sim_objects::vehicle_body` asks for, so Halo 2's update drives it |
//! | else a maker for `T` (make: a vehicle with Halo 2's drive under another model's step) | the maker's record, from the vehicle's own ground points (its friction points at their markers, placed through its render model's nodes, radius, powered bit) and its physics model's mass, the tuning the donor's; the vehicle marked as naming it ([`Make`]) |
//! | neither | a build error naming both missing |
//!
//! The reader's source (Halo 1's `h1mv` entry) is never changed. Every
//! vehicle the fill has a step for ends one of four ways
//! ([`SandboxSource::drive_outcome`]): refit, made, left by a named claim
//! (a turret has no drive, [`TURRET`]; the reader finds no own drive,
//! [`NO_OWN_DRIVE`]; the physics sandbox says it has no donor of its type,
//! [`NO_TYPE_DONOR`]), or a build error naming it (no donor of its type:
//! the missing `donors.vehicle.type<N>` row; an unknown type word; no
//! reader or maker).

use std::collections::HashMap;

use tags::defs::{Kind, Record, Str, StructDef, Val, default_record};
use tags::facets::{DriveKind, DriveMaker, DrivePoint, DriveReader, DriveSuspension, OwnDrive};
use tags::repo::{LooseTag, Result, TagKey, TagSource};

use super::{FourCC, SandboxSource, def_of, sheets};
use crate::facets::{self, Rung, Step};
use crate::sandbox::Row;

mod lift;
mod phantom;
mod tread;
mod wheeled;

/// The facet.
pub(super) const FACET: &str = "vehicle.drive";

/// The type and drive block of the `vehi` root, `+0x1f0..+0x284`, less
/// what is not drive (the flip prompt, training type, size, fixed weapon,
/// crouch, seat accelerations, blur): copied whole from one donor, so no
/// field of it (the control word) is left at the definition's default.
pub const DRIVE_SPAN: &[&str] = &[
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
pub const GROUND_SPAN: &[&str] = &[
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

/// `obje +0x34`: the model (`hlmt`); `hlmt +0x0` its render model, `+0x10`
/// its animation graph and `+0x20` its physics model.
const OBJECT_MODEL: usize = 0x34;
const RENDER_MODEL: usize = 0x0;
const ANIMATION_GRAPH: usize = 0x10;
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

/// A made fill: the physics's own maker, run on the vehicle when it is
/// read (it marks the vehicle as naming the record) with the vehicle's
/// own ground points and its donor.
#[derive(Clone)]
pub(super) struct Make {
    pub maker: &'static dyn DriveMaker,
    pub own: OwnDrive,
    pub donor: LooseTag,
}

/// One vehicle's fill: the step it records, and the root fields it sets
/// (a refit) or the record it is made to name (a make).
pub(super) struct Plan {
    pub step: Step,
    pub fields: Vec<(String, Val)>,
    pub make: Option<Make>,
}

/// Every vehicle's fill, the model tags they change and the tags made for
/// them, planned when the source opens.
#[derive(Default)]
pub(super) struct Plans {
    pub vehicles: HashMap<TagKey, Plan>,
    pub parts: HashMap<TagKey, (TagKey, Part)>,
    pub made: HashMap<TagKey, LooseTag>,
    /// Vehicles the fill leaves as they are, and why ([`TURRET`],
    /// [`NO_OWN_DRIVE`], [`NO_TYPE_DONOR`]): a claim, never a quiet skip.
    pub settled: HashMap<TagKey, &'static str>,
    pub overrides: HashMap<TagKey, String>,
}

/// A turret (type 6) has no drive: Halo 1's turret runs no type control
/// and no powered mass point, Halo 2's holds no wheels, treads, hover
/// points or engine. There is nothing to refit or make, under any
/// physics, so it is neither a gap nor an error.
pub(super) const TURRET: &str = "a turret: no drive to refit or make";

/// A vehicle its own model's reader finds no drive for (no movement
/// entry: Halo 1 runs no physics for it).
pub(super) const NO_OWN_DRIVE: &str = "no own drive (no movement record)";

/// A vehicle of a type the physics sandbox says it has no donor for
/// (`donors.vehicle.type<N>: none`, [`crate::sandbox::NO_DONOR`]): there
/// is no tuning to refit or make its drive from, so it keeps its own
/// record and update. A gap, named, not a build error.
pub(super) const NO_TYPE_DONOR: &str = "a gap: the physics sandbox has no donor of its type (donors.vehicle.type<N>: none)";

/// The vehi field of the wheels' circumference.
const WHEEL_CIRCUMFERENCE: &str = "wheel_circumference";

/// Where the render model's marker `name` sits in the object (its group's
/// first marker, placed through its node); `None` when the model has no
/// such marker.
fn marker_place(groups: &[Record], nodes: &[Record], name: &str) -> std::result::Result<Option<[f32; 3]>, String> {
    let Some(marker) = groups
        .iter()
        .find(|g| text(g.get("name")).as_deref() == Some(name))
        .and_then(|g| elements(g.get("markers")).into_iter().next())
    else {
        return Ok(None);
    };
    let t = floats(marker.get("translation")).filter(|v| v.len() == 3).map_or([0.0; 3], |v| [v[0], v[1], v[2]]);
    let node = int(marker.get("node")).unwrap_or(0);
    let (nt, nq) = node_pose(nodes, node)?;
    let r = rotate(&nq, t);
    Ok(Some([nt[0] + r[0], nt[1] + r[1], nt[2] + r[2]]))
}

/// The point nearest `at`, of those powered or lifting when there are
/// any (a point a made entry's mass point rides a powered point for).
fn nearest(points: &[DrivePoint], at: [f32; 3]) -> Option<usize> {
    let gap = |p: &DrivePoint| (0..3).map(|a| (p.position[a] - at[a]).powi(2)).sum::<f32>();
    let driven: Vec<usize> = (0..points.len()).filter(|&i| points[i].powered || points[i].lifts).collect();
    let from: Vec<usize> = if driven.is_empty() { (0..points.len()).collect() } else { driven };
    from.into_iter().min_by(|&a, &b| gap(&points[a]).total_cmp(&gap(&points[b])))
}

/// A text string field's value.
fn text(v: Option<&Val>) -> Option<String> {
    match v {
        Some(Val::String(Str::Text(s))) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// An integer field's value.
fn int(v: Option<&Val>) -> Option<i64> {
    match v {
        Some(Val::Int(i)) => Some(*i),
        Some(Val::Enum(i)) => Some(i64::from(*i)),
        _ => None,
    }
}

/// A block field's elements (none for an empty or absent block).
fn elements(v: Option<&Val>) -> Vec<Record> {
    match v {
        Some(Val::Block(b)) => b.clone(),
        _ => Vec::new(),
    }
}

/// A Halo 2-form vehicle's type (`vehicle_type`, `vehi +0x1f0`).
fn vehicle_kind(rec: &Record) -> Option<DriveKind> {
    int(rec.get("vehicle_type")).and_then(|w| u16::try_from(w).ok()).and_then(DriveKind::from_word)
}

/// What a type's writer gives: the root fields of its ground points, the
/// markers they name, and the shapes the vehicle's phantom holds for them
/// ([`phantom`]).
pub(super) struct Points {
    pub fields: Vec<(String, Val)>,
    pub markers: Vec<Marker>,
    /// One wheel phantom sphere per written friction point, in their
    /// order: centre in the object, radius.
    pub spheres: Vec<[f32; 4]>,
    /// Each written anti-gravity point's place in the object and the
    /// longest ray it casts ([`phantom::lift_reach`]).
    pub lifts: Vec<([f32; 3], f32)>,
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
    /// What the `vehicle.drive` fill does to `vehicle`, planned when the
    /// source opened: `refit from <donor>`, `made from <donor>`, or why it
    /// is left as it is (a turret, no own drive, no donor of its type); `None` for a vehicle the
    /// fill has no step for (its drive at home under the physics).
    pub fn drive_outcome(&self, vehicle: &TagKey) -> Option<String> {
        if let Some(plan) = self.drives.vehicles.get(vehicle) {
            let how = if plan.make.is_some() { "made" } else { "refit" };
            let donor = plan.step.donor.as_ref().map(ToString::to_string).unwrap_or_default();
            return Some(format!("{how} from {donor}"));
        }
        self.drives.overrides.get(vehicle).cloned().or_else(|| self.drives.settled.get(vehicle).map(|why| (*why).to_owned()))
    }

    /// Plans each `vehicle.drive` fill of the ladder's steps (module docs):
    /// a step with a donor, or one whose role the physics sandbox has no
    /// object for (the type's donor then). A vehicle whose own model has
    /// no reader and whose physics has no maker fails the build,
    /// naming the reader missing.
    /// The vehicles with no step follow ([`Self::plan_unlisted`]).
    pub(super) fn plan_drives(&mut self) -> Result<()> {
        let steps: Vec<Step> = self
            .steps
            .iter()
            .filter(|s| s.facet == FACET && (s.rung.fills() || s.rung == Rung::Absent))
            .cloned()
            .collect();
        for step in steps {
            let Some(tag) = self.inner.read(&step.object)? else { continue };
            if tag.tree().is_none() {
                continue;
            }
            let (own_model, target) = self.drive_models(&step.object, &step.sandbox);
            if let Some(reader) = self.drive_set.reader(&own_model) {
                let Some(own) = self.own_drive(reader, &tag)? else {
                    self.drives.settled.insert(tag.key.clone(), NO_OWN_DRIVE);
                    continue;
                };
                if own.kind == DriveKind::Turret {
                    self.drives.settled.insert(tag.key.clone(), TURRET);
                    continue;
                }
                let Some(step) = self.drive_donor(step, own.kind)? else {
                    self.drives.settled.insert(tag.key.clone(), NO_TYPE_DONOR);
                    continue;
                };
                self.refit_as(&tag, &own, step)?;
            } else if let Some(maker) = self.drive_set.maker(&target) {
                let rec = self.rec_of(&tag)?;
                let kind = vehicle_kind(&rec).ok_or_else(|| {
                    self.fail(&tag.key, format!("{FACET}: its vehicle_type {:?} is no type of drive", rec.get("vehicle_type")))
                })?;
                if kind == DriveKind::Turret {
                    self.drives.settled.insert(tag.key.clone(), TURRET);
                    continue;
                }
                // A model prepared on every read sees the final edited tag,
                // including objects without a sandbox role.
                if maker.prepare_for_override() {
                    continue;
                }
                // The donor first: a type no sandbox has a donor for (a boat)
                // fails naming its row before its points are read.
                let Some(step) = self.drive_donor(step, kind)? else {
                    self.drives.settled.insert(tag.key.clone(), NO_TYPE_DONOR);
                    continue;
                };
                let own = self.ground_points(&tag, &rec, kind)?;
                let plan = self.plan_make(&tag, maker, own, step)?;
                self.drives.vehicles.insert(tag.key.clone(), plan);
            } else {
                return Err(self.fail(
                    &step.object,
                    format!(
                        "{FACET}: no drive reader is registered for its own model {own_model:?}, nor a drive maker for the physics's {target:?} (`tags::facets`, registered at start by the game's crate)"
                    ),
                ));
            }
        }
        self.plan_unlisted()
    }

    /// The vehicles no role names (a script's own, a second variant) run the
    /// match's physics as every other does, so each whose own model has a
    /// reader is refit from the donor of its type. One that cannot be is a
    /// gap named in the log and in [`Self::drive_outcome`], never a vehicle
    /// left on its own game's physics.
    fn plan_unlisted(&mut self) -> Result<()> {
        let Some(target) = self.resolved.get(&self.target) else { return Ok(()) };
        let axis = facets::axis_sandbox(&self.resolved, target, "physics").id.clone();
        let mut vehicles = self.inner.keys();
        vehicles.retain(|k| {
            k.group == FourCC(*b"vehi") && !self.steps.iter().any(|s| s.facet == FACET && s.object == *k)
        });
        vehicles.sort();
        vehicles.dedup();
        for key in vehicles {
            let (own_model, physics) = self.drive_models(&key, &axis);
            if own_model == physics {
                continue;
            }
            let Some(reader) = self.drive_set.reader(&own_model) else { continue };
            let Some(tag) = self.inner.read(&key)? else { continue };
            if tag.tree().is_none() {
                continue;
            }
            let step = Step {
                facet: FACET.into(),
                object: key.clone(),
                role: String::new(),
                axis: "physics".into(),
                sandbox: axis.clone(),
                rung: Rung::Absent,
                donor: None,
                home: physics,
            };
            match self.plan_unlisted_one(&tag, reader, step.clone()) {
                Ok(true) => self.steps.push(step),
                Ok(false) => {}
                Err(why) => {
                    logging::log_once!(warn, target: "vehicle", "{key}: a gap: {why}");
                    self.drives.overrides.insert(key, format!("a gap: {why}"));
                }
            }
        }
        Ok(())
    }

    /// Plans the refit of one vehicle of no role; false for one with nothing
    /// to refit, whose reason is settled.
    fn plan_unlisted_one(&mut self, tag: &LooseTag, reader: &'static dyn DriveReader, step: Step) -> Result<bool> {
        let Some(own) = self.own_drive(reader, tag)? else {
            self.drives.settled.insert(tag.key.clone(), NO_OWN_DRIVE);
            return Ok(false);
        };
        if own.kind == DriveKind::Turret {
            self.drives.settled.insert(tag.key.clone(), TURRET);
            return Ok(false);
        }
        let Some(step) = self.drive_donor(step, own.kind)? else {
            logging::log_once!(warn, target: "vehicle", "{}: {NO_TYPE_DONOR}", tag.key);
            self.drives.settled.insert(tag.key.clone(), NO_TYPE_DONOR);
            return Ok(false);
        };
        self.refit_as(tag, &own, step)?;
        Ok(true)
    }

    /// Finish the unit after every other writer. Only reachable units
    /// enter the level. This also covers a scripted placement outside the
    /// role list and a Studio definition with no role at all.
    pub(super) fn prepare_movement(&mut self, unit: &mut LooseTag) -> Result<()> {
        let player = unit.key.group == FourCC(*b"bipd");
        if (!player && unit.key.group != FourCC(*b"vehi")) || unit.tree().is_none() {
            return Ok(());
        }
        for maker in self.drive_set.makers.clone() {
            if !maker.prepare_for_override() { continue; }
            let Some(source) = self.resolved.sources().find(|s| s.movement.word() == maker.model()) else {
                // A store without this game's import cannot offer its sandbox.
                continue;
            };
            let axis = source.id.clone();
            let campaign = self.resolved.uses_row(source, "player.campaign");
            let players = if campaign {
                [source.player_campaign.clone(), source.player_multiplayer.clone()]
            } else {
                [source.player_multiplayer.clone(), source.player_campaign.clone()]
            };
            let ready = maker.ready(unit, &mut |k| self.inner.read(k))
                .map_err(|why| self.fail(&unit.key, why))?;
            if ready { continue; }
            if player {
                let mut found = false;
                for key in players {
                    let Some(donor) = self.inner.read(&key)? else { continue };
                    if !maker.ready(&donor, &mut |k| self.inner.read(k)).map_err(|why| self.fail(&key, why))? {
                        continue;
                    }
                    maker.share(unit, &donor, &mut |k| self.inner.read(k)).map_err(|why| self.fail(&unit.key, why))?;
                    found = true;
                    break;
                }
                if !found {
                    return Err(self.fail(&unit.key, format!("{axis}: no player movement record in the import")));
                }
                continue;
            }
            let rec = self.rec_of(unit)?;
            let kind = vehicle_kind(&rec).ok_or_else(|| self.fail(&unit.key, "unknown vehicle_type"))?;
            if kind == DriveKind::Turret {
                self.drives.settled.insert(unit.key.clone(), TURRET);
                continue;
            }
            let role = self.resolved.role_of(&unit.key).map(|r| r.role).unwrap_or_default().to_owned();
            let source = self.resolved.provider(&axis).expect("native provider");
            let same_role = match source.role_row(&role) {
                Some(Row::Tag(p)) if p.key != unit.key => Some(p.key.clone()),
                _ => None,
            };
            let row = |k: DriveKind| source.donors.get(&format!("vehicle.type{}", k.word()))
                .and_then(|role| source.role_row(role))
                .and_then(|r| if let Row::Tag(p) = r { Some(p.key.clone()) } else { None });
            let tuning = maker.tuning(kind);
            let choices = [(same_role, tuning, None), (row(kind), tuning, Some(kind))]
                .into_iter().chain(maker.alternative(kind).map(|k| (row(k), k, Some(k))))
                .collect::<Vec<_>>();
            let mut selected = None;
            for (key, expected, by_type) in choices {
                let Some(key) = key else { continue };
                if key != unit.key && self.donor_kind(&key, &axis)? == Some(expected) {
                    selected = Some((key, expected, by_type));
                    break;
                }
            }
            let (key, used, by_type) = selected.ok_or_else(|| self.fail(&unit.key,
                format!("{FACET}: {axis} needs donors.vehicle.type{} with a usable drive", kind.word())))?;
            let donor = self.inner.read(&key)?.ok_or_else(|| self.fail(&unit.key, format!("missing {key}")))?;
            if used != kind {
                logging::log_once!(warn, target: "vehicle", "{}: {axis} uses {key} ({used:?}) for {kind:?}", unit.key);
            }
            let how = match self.ground_points(unit, &rec, kind) {
                Ok(own) => {
                    let made = maker.make(unit, &own, &donor, &mut |k| self.inner.read(k))
                        .map_err(|why| self.fail(&unit.key, why))?;
                    for tag in made {
                        if self.drives.made.get(&tag.key).is_some_and(|other| other != &tag) {
                            return Err(self.fail(&unit.key, format!("{} names two movement records", tag.key)));
                        }
                        self.drives.made.insert(tag.key.clone(), tag);
                    }
                    "made"
                }
                Err(why) => {
                    // A scripted prop can have neither contact points nor
                    // a physics model. Keep the entire tuned chassis.
                    logging::log_once!(warn, target: "vehicle", "{why}. Using the complete drive of {key}");
                    maker.share(unit, &donor, &mut |k| self.inner.read(k)).map_err(|why| self.fail(&unit.key, why))?;
                    "shared"
                }
            };
            let via = by_type.map(|k| format!(" via donors.vehicle.type{}", k.word())).unwrap_or_default();
            self.drives.overrides.insert(unit.key.clone(), format!("{how} from {key}{via}"));
            self.applied.fills.push(Step {
                facet: FACET.into(), object: unit.key.clone(), role, axis: "physics".into(),
                sandbox: axis, rung: if by_type.is_some() { Rung::Donor } else { Rung::Role },
                donor: Some(key), home: maker.model().into(),
            });
        }
        Ok(())
    }

    /// Plan the refit of `tag`, whose own drive is `own`, from the step's
    /// donor.
    pub(super) fn refit_as(&mut self, tag: &LooseTag, own: &OwnDrive, step: Step) -> Result<()> {
        let write: fn(&Record, &OwnDrive, &[f32; 3], &[f32; 4]) -> std::result::Result<Points, String> = match own.kind {
            DriveKind::Wheeled => wheeled::points,
            DriveKind::Tread => tread::points,
            DriveKind::Boat | DriveKind::Plane | DriveKind::Hover | DriveKind::Flying => lift::points,
            DriveKind::Turret => return Err(self.fail(&tag.key, TURRET)),
        };
        let plan = self.plan_drive(tag, own, step, write)?;
        self.drives.vehicles.insert(tag.key.clone(), plan);
        Ok(())
    }

    /// The type of drive the Halo 2 vehicle `vehicle` says it has.
    pub(super) fn vehicle_type(&mut self, vehicle: &TagKey) -> Result<Option<DriveKind>> {
        let Some(tag) = self.inner.read(vehicle)? else { return Ok(None) };
        Ok(vehicle_kind(&self.rec_of(&tag)?))
    }

    /// The movement model words of `object`'s own sandbox and of the
    /// physics axis's sandbox `axis` (empty when it has none).
    fn drive_models(&self, object: &TagKey, axis: &str) -> (String, String) {
        let Some(x) = self.resolved.provider(axis).or_else(|| self.resolved.get(axis)) else {
            return (String::new(), String::new());
        };
        let own = facets::owner(&self.resolved, object, x);
        let word = |s: &crate::sandbox::Sandbox| facets::model(s, "physics").map(|g| g.word().to_owned()).unwrap_or_default();
        (word(own), word(x))
    }

    pub(super) fn own_drive(&mut self, reader: &'static dyn DriveReader, tag: &LooseTag) -> Result<Option<OwnDrive>> {
        let inner = &mut self.inner;
        let own = reader.read(tag, &mut |k| inner.read(k));
        own.map_err(|e| self.fail(&tag.key, format!("{FACET}: {e}")))
    }

    /// A donor's type: its own model's reader's, else its `vehicle_type`.
    fn donor_kind(&mut self, donor: &TagKey, axis: &str) -> Result<Option<DriveKind>> {
        let Some(tag) = self.inner.read(donor)? else { return Ok(None) };
        let (model, _) = self.drive_models(donor, axis);
        if let Some(reader) = self.drive_set.reader(&model) {
            return Ok(self.own_drive(reader, &tag)?.map(|o| o.kind));
        }
        Ok(vehicle_kind(&self.rec_of(&tag)?))
    }

    /// The step with its donor: the ladder's when it is of the vehicle's
    /// type (a role or alias of another type is skipped: a Mongoose aliased
    /// to a Ghost takes no hover drive), else the physics sandbox's donor
    /// of the vehicle's type (`donors.vehicle.type<N>`); `None` when that row
    /// is `none` ([`NO_TYPE_DONOR`]). No row is an error naming the vehicle,
    /// as is a type donor of another type.
    fn drive_donor(&mut self, mut step: Step, kind: DriveKind) -> Result<Option<Step>> {
        if let Some(d) = step.donor.clone() {
            if self.donor_kind(&d, &step.sandbox)? == Some(kind) {
                return Ok(Some(step));
            }
            step.donor = None;
        }
        let row = format!("vehicle.type{}", kind.word());
        let x = self.resolved.provider(&step.sandbox).or_else(|| self.resolved.get(&step.sandbox));
        if x.and_then(|x| x.donors.get(&row)).is_some_and(|r| r == crate::sandbox::NO_DONOR) {
            return Ok(None);
        }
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
                    "{FACET} ({}): no donor: sandbox {} has no vehicle of its type for the role or its alias, and no donors.{row}",
                    step.role, step.sandbox
                ),
            ));
        };
        let got = self.donor_kind(&donor, &step.sandbox)?;
        if got != Some(kind) {
            return Err(self.fail(
                &step.object,
                format!(
                    "{FACET} ({}): donors.{row} of sandbox {} is {donor}, of type {:?}",
                    step.role,
                    step.sandbox,
                    got.map(DriveKind::word)
                ),
            ));
        }
        step.rung = Rung::Donor;
        step.donor = Some(donor);
        Ok(Some(step))
    }

    /// A Halo 2-form vehicle's own contact points: each friction point and
    /// anti-gravity point at its marker, placed in the object through its
    /// render model's nodes, its radius; a friction point powered when its
    /// powered bit is set (ground friction) and steering when a turning bit
    /// is, an anti-gravity point lifting; its physics model's mass; its
    /// render model's node 0. A point whose marker the render model lacks
    /// is an error naming it.
    fn ground_points(&mut self, tag: &LooseTag, rec: &Record, kind: DriveKind) -> Result<OwnDrive> {
        let key = tag.key.clone();
        let fail = |s: &Self, why: String| s.fail(&key, format!("{FACET}: {why}"));
        // Its contact points: the friction points (ground), then the
        // anti-gravity points (lift).
        let contacts: Vec<(&str, Record)> = elements(rec.get(wheeled::FRICTION_POINTS))
            .into_iter()
            .map(|r| ("friction point", r))
            .chain(elements(rec.get(lift::ANTI_GRAVITY_POINTS)).into_iter().map(|r| ("anti-gravity point", r)))
            .collect();
        let (mode, phmo) = self.model_tags(tag)?;
        let mode = mode.ok_or_else(|| fail(self, "it has no render model for its contact points' markers".into()))?;
        let phmo = phmo.ok_or_else(|| fail(self, "it has no physics model".into()))?;
        let mass = self.model_mass(&phmo)?.ok_or_else(|| fail(self, format!("its physics model {phmo} has no mass")))?;
        let mode_tag =
            self.inner.read(&mode)?.ok_or_else(|| fail(self, format!("its render model {mode} is not in the store")))?;
        let mode_rec = self.rec_of(&mode_tag)?;
        let nodes = elements(mode_rec.get("nodes"));
        let groups = elements(mode_rec.get("marker_groups"));
        if contacts.is_empty() {
            // A flier with no contact points of its own (Halo 2's Banshee):
            // its physics bodies are its points, each lifting.
            if !matches!(kind, DriveKind::Flying | DriveKind::Plane | DriveKind::Boat) {
                return Err(fail(self, "it has no friction or anti-gravity points".into()));
            }
            let points = self.body_points(&phmo, &nodes).map_err(|e| fail(self, e))?;
            let root_node = nodes.first().and_then(|n| text(n.get("name"))).unwrap_or_default();
            let wheel_circumference = float(rec.get(WHEEL_CIRCUMFERENCE)).filter(|c| *c > 0.0).unwrap_or(0.0);
            return Ok(OwnDrive { kind, mass, points, root_node, suspension: Vec::new(), wheel_circumference, bodies: true });
        }
        let mut points = Vec::with_capacity(contacts.len());
        for (i, (what, p)) in contacts.iter().enumerate() {
            let lifts = *what != "friction point";
            let name = text(p.get("marker_name")).ok_or_else(|| fail(self, format!("{what} {i} names no marker")))?;
            let position = marker_place(&groups, &nodes, &name)
                .map_err(|e| fail(self, format!("{what} {i} ({name}): {mode}: {e}")))?
                .ok_or_else(|| fail(self, format!("{what} {i}: its render model {mode} has no marker {name}")))?;
            let flags = match p.get("flags") {
                Some(Val::Flags(f)) if !lifts => *f,
                _ => 0,
            };
            points.push(DrivePoint {
                name,
                position,
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                radius: float(p.get("radius")).unwrap_or(0.0),
                powered: flags & wheeled::POWERED != 0,
                steers: flags & (wheeled::FRONT_TURNING | wheeled::REAR_TURNING) != 0,
                lifts,
            });
        }
        let root_node = nodes.first().and_then(|n| text(n.get("name"))).unwrap_or_default();
        let suspension = self.graph_suspension(tag, &points, &groups, &nodes).map_err(|e| fail(self, e))?;
        let wheel_circumference = float(rec.get(WHEEL_CIRCUMFERENCE)).filter(|c| *c > 0.0).unwrap_or(0.0);
        Ok(OwnDrive { kind, mass, points, root_node, suspension, wheel_circumference, bodies: false })
    }

    /// A vehicle's own graph's suspension animations (its model's `jmad`,
    /// `vehicle_suspension`), in the graph's order: each on the contact
    /// point of its marker's name, else the contact point (powered or
    /// lifting first) nearest its marker, its depths moved from the marker
    /// to that point's height. None for a vehicle with no graph; a marker
    /// the render model lacks is an error naming it (Halo 2's `f6670`
    /// drives no animation without its marker).
    fn graph_suspension(
        &mut self,
        tag: &LooseTag,
        points: &[DrivePoint],
        groups: &[Record],
        nodes: &[Record],
    ) -> std::result::Result<Vec<DriveSuspension>, String> {
        let Some(graph) = self.model_graph(tag).map_err(|e| e.to_string())? else { return Ok(Vec::new()) };
        let jmad = self
            .inner
            .read(&graph)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("its animation graph {graph} is not in the store"))?;
        let rec = self.rec_of(&jmad).map_err(|e| e.to_string())?;
        elements(rec.get("vehicle_suspension"))
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let name = text(s.get("marker_name")).unwrap_or_default();
                let at = marker_place(groups, nodes, &name)
                    .map_err(|e| format!("{graph} suspension {i} ({name}): {e}"))?
                    .ok_or_else(|| format!("{graph} suspension {i}: the render model has no marker {name}"))?;
                let point = points
                    .iter()
                    .position(|p| p.name == name)
                    .or_else(|| nearest(points, at))
                    .ok_or_else(|| format!("{graph} suspension {i} ({name}): no contact point"))?;
                let rise = at[2] - points[point].position[2];
                let depth = |field: &str| float(s.get(field)).unwrap_or(0.0) - rise;
                Ok(DriveSuspension {
                    point,
                    extension: depth("full_extension_ground_depth"),
                    compression: depth("full_compression_ground_depth"),
                })
            })
            .collect()
    }

    /// A physics model's bodies as lifting points: each at its bounding
    /// sphere's centre, placed through its node, of the sphere's radius.
    /// None is an error.
    fn body_points(&mut self, phmo: &TagKey, nodes: &[Record]) -> std::result::Result<Vec<DrivePoint>, String> {
        let tag = self.inner.read(phmo).map_err(|e| e.to_string())?.ok_or(format!("its physics model {phmo} is not in the store"))?;
        let rec = self.rec_of(&tag).map_err(|e| e.to_string())?;
        let bodies = elements(rec.get("rigid_bodies"));
        if bodies.is_empty() {
            return Err(format!("it has no friction or anti-gravity points, and its physics model {phmo} no bodies"));
        }
        bodies
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let at = floats(b.get("bounding_sphere_offset")).filter(|v| v.len() == 3).map_or([0.0; 3], |v| [v[0], v[1], v[2]]);
                let node = int(b.get("node")).unwrap_or(0).max(0);
                let (nt, nq) = node_pose(nodes, node).map_err(|e| format!("body {i}: {e}"))?;
                let r = rotate(&nq, at);
                Ok(DrivePoint {
                    name: format!("body {i}"),
                    position: [nt[0] + r[0], nt[1] + r[1], nt[2] + r[2]],
                    forward: [1.0, 0.0, 0.0],
                    up: [0.0, 0.0, 1.0],
                    radius: float(b.get("bounding_sphere_radius")).unwrap_or(0.0),
                    powered: false,
                    steers: false,
                    lifts: true,
                })
            })
            .collect()
    }

    /// A made fill: the maker run once now, for its errors and the tags it
    /// adds (served by the source); again on the vehicle when it is read.
    fn plan_make(&mut self, tag: &LooseTag, maker: &'static dyn DriveMaker, own: OwnDrive, step: Step) -> Result<Plan> {
        let donor_key = step.donor.clone().expect("drive_donor gives a donor");
        let donor = self
            .inner
            .read(&donor_key)?
            .ok_or_else(|| self.fail(&tag.key, format!("{FACET} from {donor_key}: the donor is not in the store")))?;
        let mut probe = tag.clone();
        let inner = &mut self.inner;
        let made = maker.make(&mut probe, &own, &donor, &mut |k| inner.read(k));
        let made = made.map_err(|e| self.fail(&tag.key, format!("{FACET} from {donor_key}: {e}")))?;
        for t in made {
            if let Some(other) = self.drives.made.get(&t.key)
                && *other != t
            {
                return Err(self.fail(&tag.key, format!("{FACET}: {} is made for another vehicle too", t.key)));
            }
            self.drives.made.insert(t.key.clone(), t);
        }
        Ok(Plan { step, fields: Vec::new(), make: Some(Make { maker, own, donor }) })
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

    /// A vehicle's model's animation graph (`hlmt +0x10`, a `jmad`).
    fn model_graph(&mut self, vehicle: &LooseTag) -> Result<Option<TagKey>> {
        let hlmt = vehicle
            .tree()
            .and_then(|t| t.nodes.first())
            .and_then(|root| sheets::ref_at(root, OBJECT_MODEL))
            .filter(|k| k.group == FourCC(*b"hlmt"));
        let Some(hlmt) = hlmt else { return Ok(None) };
        let Some(model) = self.inner.read(&hlmt)? else { return Ok(None) };
        let root = model.tree().and_then(|t| t.nodes.first());
        Ok(root.and_then(|r| sheets::ref_at(r, ANIMATION_GRAPH)).filter(|k| k.group == FourCC(*b"jmad")))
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
        let shapes = phantom::block(&donor, &points.spheres, &points.lifts).map_err(|e| fail(self, e))?;
        // A boat's, plane's, hover vehicle's and flier's thrust and lift
        // scale by the driver's power, which needs a powered seat
        // (`sim_objects::vehicle_body`): the donor's.
        let seats = donor.at(phantom::POWERED_SEATS).cloned().unwrap_or(Val::Block(Vec::new()));
        let lifted = matches!(own.kind, DriveKind::Boat | DriveKind::Plane | DriveKind::Hover | DriveKind::Flying);
        if lifted && !matches!(&seats, Val::Block(b) if !b.is_empty()) {
            return Err(fail(self, "the donor has no powered seat, which its type's thrust and lift scale by".into()));
        }
        fields.extend(points.fields);
        fields.push((phantom::PHANTOM_SHAPES.to_owned(), shapes));
        fields.push((phantom::POWERED_SEATS.to_owned(), seats));
        self.plan_part(&key, mode, Part::Markers(points.markers))?;
        self.plan_part(&key, phmo, Part::Mass(own.mass))?;
        Ok(Plan { step, fields, make: None })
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
        let (step, fields, make) = (plan.step.clone(), plan.fields.clone(), plan.make.clone());
        let key = tag.key.clone();
        if let Some(m) = make {
            // The maker marks the vehicle as naming its record; the record
            // itself was made when planned (`Plans::made`).
            let mut tag = tag;
            let inner = &mut self.inner;
            let made = m.maker.make(&mut tag, &m.own, &m.donor, &mut |k| inner.read(k));
            made.map_err(|e| self.fail(&key, format!("{FACET}: {e}")))?;
            return Ok((tag, Some(step)));
        }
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

/// The product of two unit quaternions (`i, j, k, w`): `b` then `a`.
fn quat_mul(a: &[f32; 4], b: &[f32; 4]) -> [f32; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Node `i`'s default place in the object: its translation and rotation
/// through its parents (`parent_index`, `translation`, `orientation`; an
/// all-zero orientation is the identity). A node out of range or a loop is
/// an error.
pub(super) fn node_pose(nodes: &[Record], i: i64) -> std::result::Result<([f32; 3], [f32; 4]), String> {
    let (mut t, mut q) = ([0.0f32; 3], [0.0f32, 0.0, 0.0, 1.0]);
    let mut at = i;
    let mut seen = 0;
    while at >= 0 {
        let n = usize::try_from(at).ok().and_then(|a| nodes.get(a)).ok_or_else(|| format!("no node {at}"))?;
        seen += 1;
        if seen > nodes.len() {
            return Err(format!("node {i}'s parents loop"));
        }
        let nt = floats(n.get("translation")).filter(|v| v.len() == 3).map_or([0.0; 3], |v| [v[0], v[1], v[2]]);
        let nq = floats(n.get("orientation"))
            .filter(|v| v.len() == 4 && v.iter().any(|x| *x != 0.0))
            .map_or([0.0, 0.0, 0.0, 1.0], |v| [v[0], v[1], v[2], v[3]]);
        let r = rotate(&nq, t);
        t = [nt[0] + r[0], nt[1] + r[1], nt[2] + r[2]];
        q = quat_mul(&nq, &q);
        at = int(n.get("parent_index")).unwrap_or(-1);
    }
    Ok((t, q))
}
