//! What a number of a tag is measured in, how far a slider over it runs
//! and how much one step of a drag changes it ([`guide`];
//! docs/apps/studio/tag-fields.md, "Units, sliders and drags").
//!
//! The definition is asked first (`unit=`, `min=`, `max=`, `step=`). It
//! gives a range only where a value outside is wrong, so most fields have
//! none, and a slider over those needs a sensible one: [`TABLE`] has the
//! fields people change most, by their place in their group, and a unit
//! has a span of its own for the rest. None of this limits a value: only
//! the definition's range does ([`super::field_range`]).
//!
//! Everything is in the unit the field is shown in: degrees for an angle,
//! which is stored in radians.
use map::FourCC;
use serde_json::{Value, json};
use tags::defs::Unit;
use tags::registry::{Field, Hint, Kind, Layout, Registry};

use super::index_links::place;
use crate::fields::row;

/// Where a guide's unit or range is from, the surest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The tag definition, which has evidence for it.
    Definition,
    /// A row of [`TABLE`].
    Table,
    /// The field's name (`fire_recovery_time`): a guess, and shown as one.
    Name,
    /// The unit's own span: only where a drag starts from, not a range the
    /// field is known to have.
    Unit,
}

impl From {
    pub fn id(self) -> &'static str {
        match self {
            Self::Definition => "definition",
            Self::Table => "table",
            Self::Name => "name",
            Self::Unit => "unit",
        }
    }
}

/// How to show and drag a number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub unit: Option<(Unit, From)>,
    /// The slider's ends; none for a position, a colour or a number whose
    /// size nothing tells.
    pub span: Option<(f64, f64, From)>,
    /// What one step of a drag, or of the arrow keys, changes.
    pub step: f64,
}

impl Guide {
    /// The unit as a number's box writes it.
    pub fn word(&self) -> Option<&'static str> {
        self.unit.map(|(u, _)| word(u))
    }

    /// What to multiply the value by to show it in [`Self::word`]: a
    /// fraction of 0.35 is 35 percent.
    pub fn scale(&self) -> f64 {
        match self.unit {
            Some((Unit::Fraction, _)) => 100.0,
            _ => 1.0,
        }
    }

    /// Whether the range is the field's, so its box fills as it rises.
    pub fn fills(&self) -> bool {
        self.span.is_some_and(|(.., from)| from != From::Unit)
    }

    /// The slider's ends, moved out to hold `values`: a value past the
    /// sensible range is as good as any.
    pub fn span_over(&self, values: &[f64]) -> Option<(f64, f64)> {
        let (lo, hi, _) = self.span?;
        let finite = || values.iter().copied().filter(|x| x.is_finite());
        Some((finite().fold(lo, f64::min), finite().fold(hi, f64::max)))
    }

    pub fn json(&self) -> Value {
        json!({
            "unit": self.unit.map(|(u, _)| u.word()),
            "word": self.word(),
            "from": self.unit.map(|(_, f)| f.id()),
            "scale": self.scale(),
            "min": self.span.map(|(lo, ..)| lo),
            "max": self.span.map(|(_, hi, _)| hi),
            "range_from": self.span.map(|(.., f)| f.id()),
            "fills": self.fills(),
            "step": self.step,
        })
    }
}

/// A unit as a number's box writes it.
pub fn word(u: Unit) -> &'static str {
    match u {
        Unit::Degrees => "\u{b0}",
        Unit::DegreesPerSecond => "\u{b0} a second",
        Unit::WorldUnits => "world units",
        Unit::WorldUnitsPerSecond => "units a second",
        Unit::Seconds => "seconds",
        Unit::Ticks => "ticks",
        Unit::Fraction | Unit::Percent => "percent",
        Unit::Pixels => "pixels",
        Unit::Count | Unit::Index => "",
    }
}

/// A field's unit and sensible range, by its place in its group.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub groups: &'static [[u8; 4]],
    /// The field, by the lists it is under and its name.
    pub field: &'static str,
    /// None where it is a plain number, or the definition says.
    pub unit: Option<Unit>,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// An angle the file holds in degrees, where most are in radians: it is
    /// shown as it stands.
    pub in_degrees: bool,
}

const fn entry(groups: &'static [[u8; 4]], field: &'static str, unit: Unit, min: f64, max: f64, step: f64) -> Entry {
    Entry { groups, field, unit: Some(unit), min, max, step, in_degrees: false }
}

const fn in_degrees(groups: &'static [[u8; 4]], field: &'static str, unit: Unit, min: f64, max: f64, step: f64) -> Entry {
    Entry { groups, field, unit: Some(unit), min, max, step, in_degrees: true }
}

const fn plain(groups: &'static [[u8; 4]], field: &'static str, min: f64, max: f64, step: f64) -> Entry {
    Entry { groups, field, unit: None, min, max, step, in_degrees: false }
}

const WEAP: &[[u8; 4]] = &[*b"weap"];
const PROJ: &[[u8; 4]] = &[*b"proj"];
const BIPD: &[[u8; 4]] = &[*b"bipd"];
const VEHI: &[[u8; 4]] = &[*b"vehi"];
const UNITS: &[[u8; 4]] = &[*b"bipd", *b"vehi"];
const HLMT: &[[u8; 4]] = &[*b"hlmt"];
const JPT: &[[u8; 4]] = &[*b"jpt!"];
const CHAR: &[[u8; 4]] = &[*b"char"];

use Unit::{Degrees, DegreesPerSecond, Fraction, Seconds, WorldUnits, WorldUnitsPerSecond};

/// The fields people change most. Each is read from what the field does;
/// a range is a sensible one to slide over, not one the game enforces.
pub const TABLE: &[Entry] = &[
    entry(WEAP, "ready_time", Seconds, 0.0, 3.0, 0.05),
    entry(WEAP, "autoaim_angle", Degrees, 0.0, 15.0, 0.1),
    entry(WEAP, "autoaim_range", WorldUnits, 0.0, 100.0, 0.5),
    entry(WEAP, "aim_magnetism_angle", Degrees, 0.0, 20.0, 0.1),
    entry(WEAP, "aim_magnetism_range", WorldUnits, 0.0, 100.0, 0.5),
    entry(WEAP, "deviation_angle", Degrees, 0.0, 20.0, 0.1),
    entry(WEAP, "magazines.reload_time", Seconds, 0.0, 6.0, 0.05),
    entry(WEAP, "magazines.chamber_time", Seconds, 0.0, 3.0, 0.05),
    entry(WEAP, "triggers.autofire_time", Seconds, 0.0, 3.0, 0.05),
    entry(WEAP, "triggers.charging_time", Seconds, 0.0, 5.0, 0.05),
    entry(WEAP, "triggers.charged_time", Seconds, 0.0, 10.0, 0.05),
    entry(WEAP, "triggers.spew_time", Seconds, 0.0, 5.0, 0.05),
    plain(WEAP, "barrels.rounds_per_second", 0.0, 30.0, 0.1),
    entry(WEAP, "barrels.acceleration_time", Seconds, 0.0, 5.0, 0.05),
    entry(WEAP, "barrels.deceleration_time", Seconds, 0.0, 5.0, 0.05),
    entry(WEAP, "barrels.fire_recovery_time", Seconds, 0.0, 3.0, 0.01),
    entry(WEAP, "barrels.error_acceleration_time", Seconds, 0.0, 5.0, 0.05),
    entry(WEAP, "barrels.error_deceleration_time", Seconds, 0.0, 5.0, 0.05),
    entry(WEAP, "barrels.minimum_error", Degrees, 0.0, 10.0, 0.05),
    entry(WEAP, "barrels.error_angle", Degrees, 0.0, 20.0, 0.05),
    entry(WEAP, "barrels.distribution_angle", Degrees, 0.0, 45.0, 0.1),
    entry(WEAP, "barrels.overload_time", Seconds, 0.0, 5.0, 0.05),
    plain(WEAP, "barrels.heat_generated_per_round", 0.0, 1.0, 0.005),
    plain(WEAP, "barrels.age_generated_per_round", 0.0, 1.0, 0.001),
    entry(PROJ, "collision_radius", WorldUnits, 0.0, 2.0, 0.01),
    entry(PROJ, "arming_time", Seconds, 0.0, 5.0, 0.05),
    entry(PROJ, "danger_radius", WorldUnits, 0.0, 10.0, 0.05),
    entry(PROJ, "timer", Seconds, 0.0, 10.0, 0.05),
    entry(PROJ, "maximum_range", WorldUnits, 0.0, 500.0, 1.0),
    entry(PROJ, "initial_velocity", WorldUnitsPerSecond, 0.0, 400.0, 1.0),
    entry(PROJ, "final_velocity", WorldUnitsPerSecond, 0.0, 400.0, 1.0),
    entry(PROJ, "guided_angular_velocity_lower", DegreesPerSecond, 0.0, 360.0, 1.0),
    entry(PROJ, "guided_angular_velocity_upper", DegreesPerSecond, 0.0, 360.0, 1.0),
    entry(PROJ, "air_damage_range", WorldUnits, 0.0, 200.0, 0.5),
    entry(PROJ, "water_damage_range", WorldUnits, 0.0, 200.0, 0.5),
    plain(PROJ, "air_gravity_scale", -1.0, 2.0, 0.01),
    plain(PROJ, "water_gravity_scale", -1.0, 2.0, 0.01),
    entry(UNITS, "pitch_auto_level", Degrees, -90.0, 90.0, 0.5),
    entry(UNITS, "pitch_range", Degrees, -90.0, 90.0, 0.5),
    entry(UNITS, "seats.pitch_range", Degrees, -90.0, 90.0, 0.5),
    entry(UNITS, "seats.yaw", Degrees, -180.0, 180.0, 0.5),
    entry(UNITS, "seats.entry_radius", WorldUnits, 0.0, 5.0, 0.05),
    entry(UNITS, "seats.entry_marker_cone_angle", Degrees, 0.0, 180.0, 1.0),
    entry(UNITS, "seats.entry_marker_facing_angle", Degrees, 0.0, 180.0, 1.0),
    entry(BIPD, "jump_velocity", WorldUnitsPerSecond, 0.0, 10.0, 0.05),
    entry(BIPD, "standing_camera_height", WorldUnits, 0.0, 2.0, 0.01),
    entry(BIPD, "crouching_camera_height", WorldUnits, 0.0, 2.0, 0.01),
    entry(BIPD, "crouch_transition_time", Seconds, 0.0, 2.0, 0.01),
    entry(BIPD, "height_standing", WorldUnits, 0.0, 2.0, 0.01),
    entry(BIPD, "height_crouching", WorldUnits, 0.0, 2.0, 0.01),
    entry(BIPD, "radius", WorldUnits, 0.0, 2.0, 0.01),
    entry(VEHI, "maximum_forward_speed", WorldUnitsPerSecond, 0.0, 50.0, 0.1),
    entry(VEHI, "maximum_reverse_speed", WorldUnitsPerSecond, 0.0, 50.0, 0.1),
    // The turn is made radians as it is read, by the same code as Halo 1's
    // (`h1_sim::vehicle`, the turn).
    in_degrees(VEHI, "maximum_left_turn", Degrees, -90.0, 90.0, 0.5),
    in_degrees(VEHI, "maximum_right_turn", Degrees, -90.0, 90.0, 0.5),
    in_degrees(VEHI, "turn_rate", DegreesPerSecond, 0.0, 720.0, 1.0),
    entry(VEHI, "wheel_circumference", WorldUnits, 0.0, 10.0, 0.05),
    entry(VEHI, "blur_speed", WorldUnitsPerSecond, 0.0, 50.0, 0.1),
    entry(VEHI, "maximum_left_slide", WorldUnitsPerSecond, 0.0, 50.0, 0.1),
    entry(VEHI, "maximum_right_slide", WorldUnitsPerSecond, 0.0, 50.0, 0.1),
    entry(VEHI, "crouch_transition_time", Seconds, 0.0, 2.0, 0.01),
    plain(VEHI, "gravity_scale", -1.0, 2.0, 0.01),
    entry(HLMT, "disappear_distance", WorldUnits, 0.0, 300.0, 1.0),
    entry(HLMT, "begin_fade_distance", WorldUnits, 0.0, 300.0, 1.0),
    plain(HLMT, "new_damage_info.maximum_vitality", 0.0, 1000.0, 1.0),
    plain(HLMT, "new_damage_info.maximum_shield_vitality", 0.0, 1000.0, 1.0),
    entry(HLMT, "new_damage_info.stun_time", Seconds, 0.0, 15.0, 0.1),
    entry(HLMT, "new_damage_info.recharge_time", Seconds, 0.0, 15.0, 0.1),
    entry(HLMT, "new_damage_info.shield_stun_time", Seconds, 0.0, 15.0, 0.1),
    entry(HLMT, "new_damage_info.shield_recharge_time", Seconds, 0.0, 15.0, 0.1),
    entry(HLMT, "new_damage_info.damage_sections.stun_time", Seconds, 0.0, 15.0, 0.1),
    entry(HLMT, "new_damage_info.damage_sections.recharge_time", Seconds, 0.0, 15.0, 0.1),
    entry(HLMT, "new_damage_info.damage_sections.instant_responses.response_delay", Seconds, 0.0, 10.0, 0.05),
    entry(HLMT, "targets.lock_on_distance", WorldUnits, 0.0, 200.0, 0.5),
    entry(JPT, "radius", WorldUnits, 0.0, 10.0, 0.05),
    plain(JPT, "damage_lower_bound", 0.0, 500.0, 1.0),
    plain(JPT, "damage_upper_bound", 0.0, 500.0, 1.0),
    entry(JPT, "stun_time", Seconds, 0.0, 5.0, 0.05),
    entry(JPT, "shake_radius", WorldUnits, 0.0, 30.0, 0.1),
    entry(JPT, "emp_radius", WorldUnits, 0.0, 30.0, 0.1),
    plain(CHAR, "vitality.body", 0.0, 1000.0, 1.0),
    plain(CHAR, "vitality.shield", 0.0, 1000.0, 1.0),
    entry(CHAR, "vitality.body_recharge_time", Seconds, 0.0, 15.0, 0.1),
    entry(CHAR, "vitality.shield_recharge_time", Seconds, 0.0, 15.0, 0.1),
    entry(CHAR, "perception.sight", WorldUnits, 0.0, 100.0, 0.5),
    entry(CHAR, "perception.central_angle", Degrees, 0.0, 180.0, 1.0),
    entry(CHAR, "perception.peripheral_angle", Degrees, 0.0, 180.0, 1.0),
    entry(CHAR, "perception.peripheral_distance", WorldUnits, 0.0, 100.0, 0.5),
    entry(CHAR, "placement.few_upgrade_chance_easy", Fraction, 0.0, 1.0, 0.01),
    entry(CHAR, "placement.few_upgrade_chance_normal", Fraction, 0.0, 1.0, 0.01),
    entry(CHAR, "placement.few_upgrade_chance_heroic", Fraction, 0.0, 1.0, 0.01),
    entry(CHAR, "placement.few_upgrade_chance_legendary", Fraction, 0.0, 1.0, 0.01),
];

fn table(group: FourCC, path: &str, f: &Field) -> Option<&'static Entry> {
    let mut named = TABLE
        .iter()
        .filter(|e| e.field.rsplit('.').next() == Some(f.name.as_str()) && e.groups.contains(&group.0))
        .peekable();
    named.peek()?;
    let place = place(path);
    named.find(|e| e.field == place)
}

/// The unit a name tells, where it can only mean one: a time in seconds, a
/// distance in world units, a chance from 0 to 1. A speed tells none, for
/// it may be a turn or a move.
fn named_unit(name: &str) -> Option<Unit> {
    if name.starts_with("runtime_") {
        return None;
    }
    let ends = |words: &[&str]| {
        words.iter().any(|w| name.strip_suffix(w).is_some_and(|rest| rest.is_empty() || rest.ends_with('_')))
    };
    if ends(&["time", "duration", "delay"]) {
        Some(Seconds)
    } else if ends(&["radius", "distance"]) {
        Some(WorldUnits)
    } else if ends(&["chance", "probability", "fraction"]) {
        Some(Fraction)
    } else {
        None
    }
}

/// The span of a unit nothing else gives a range for, and its step.
fn unit_span(u: Unit) -> (Option<(f64, f64)>, f64) {
    match u {
        Degrees => (Some((-180.0, 180.0)), 0.5),
        DegreesPerSecond => (Some((-720.0, 720.0)), 1.0),
        WorldUnits => (Some((0.0, 50.0)), 0.05),
        WorldUnitsPerSecond => (Some((0.0, 100.0)), 0.1),
        Seconds => (Some((0.0, 10.0)), 0.05),
        Fraction => (Some((0.0, 1.0)), 0.01),
        Unit::Percent => (Some((0.0, 100.0)), 1.0),
        Unit::Ticks => (Some((0.0, 300.0)), 1.0),
        Unit::Pixels | Unit::Count | Unit::Index => (None, 1.0),
    }
}

/// How to show and drag `f`, the field at `path` (its `tag.set` path, entry
/// numbers and all) of a tag of `group`; none when it is not a number.
pub fn guide(group: FourCC, path: &str, f: &Field) -> Option<Guide> {
    let (float, hint, count) = match f.kind {
        Kind::Float { count, hint } => (true, hint, count),
        Kind::Int { count, .. } => (false, Hint::Plain, count),
        _ => return None,
    };
    let row = table(group, path, f);
    let unit = match (f.unit, row.and_then(|r| r.unit)) {
        // The table can say an angle is one a second: both are stored in
        // radians.
        (Some(Degrees), Some(DegreesPerSecond)) => Some((DegreesPerSecond, From::Table)),
        (Some(u), _) => Some((u, From::Definition)),
        (None, Some(u)) => Some((u, From::Table)),
        (None, None) if hint == Hint::Angle => Some((Degrees, From::Definition)),
        (None, None) if float && count <= 2 && matches!(hint, Hint::Plain | Hint::Bounds) => {
            named_unit(&f.name).map(|u| (u, From::Name))
        }
        (None, None) => None,
    };
    let (natural, natural_step) = match unit {
        Some((u, _)) => unit_span(u),
        None => (None, if float { 0.01 } else { 1.0 }),
    };
    // A position's parts and a direction's have no size of their own.
    let natural = natural.filter(|_| count <= 2);
    let hard = f.range;
    let (lo, hi) = hard.map_or((None, None), |r| (r.min, r.max));
    let span = match (lo, hi, row) {
        (Some(a), Some(b), _) => Some((a, b, From::Definition)),
        (_, _, Some(r)) => Some((r.min, r.max, From::Table)),
        _ => natural.map(|(a, b)| (a, b, From::Unit)),
    }
    // A bound the definition does give holds: the slider starts at it.
    .map(|(a, b, from)| (lo.unwrap_or(a), hi.unwrap_or(b), from))
    .filter(|(a, b, _)| a < b);
    let step = hard.and_then(|r| r.step).or(row.map(|r| r.step)).unwrap_or(natural_step);
    Some(Guide { unit, span, step })
}

/// A number field of a group, by its place.
#[derive(Clone, Debug)]
pub struct Listed {
    pub place: String,
    pub label: String,
    pub guide: Guide,
}

/// Every number field of `group` with its guide, in the definition's order,
/// each list's under it.
pub fn list(registry: &Registry, group: FourCC) -> Vec<Listed> {
    fn walk(group: FourCC, layout: &Layout, prefix: &str, depth: u32, out: &mut Vec<Listed>) {
        if depth > 16 {
            return;
        }
        for f in layout.fields.iter().filter(|f| f.named && !f.reserved) {
            let place = format!("{prefix}{}", super::tag_api::step_name(layout, f));
            if let Kind::Block(child) = &f.kind {
                walk(group, child, &format!("{place}."), depth + 1, out);
            } else if let Some(guide) = guide(group, &place, f) {
                out.push(Listed { place, label: row::label(f), guide });
            }
        }
    }
    let mut out = Vec::new();
    if let Some(layout) = registry.group(group) {
        walk(group, layout, "", 0, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(group: &[u8; 4], path: &str) -> Field {
        let mut layout: Layout = Registry::builtin().group(FourCC(*group)).unwrap().as_ref().clone();
        let what = format!("{} {path}", String::from_utf8_lossy(group));
        let (lists, name) = path.rsplit_once('.').map_or((None, path), |(l, n)| (Some(l), n));
        for step in lists.into_iter().flat_map(|l| l.split('.')) {
            let f = layout.fields.iter().find(|f| f.name == step).unwrap_or_else(|| panic!("{what}: no {step}"));
            let Kind::Block(child) = &f.kind else { panic!("{what}: {step} is not a list") };
            layout = child.as_ref().clone();
        }
        layout.fields.iter().find(|f| f.name == name).cloned().unwrap_or_else(|| panic!("{what}: no such field"))
    }

    fn of(group: &[u8; 4], path: &str) -> Guide {
        guide(FourCC(*group), path, &field(group, path)).unwrap()
    }

    /// Every row is a float of its groups; it says what the definition
    /// says, or what the definition leaves out, and an angle where the
    /// field is stored as one.
    #[test]
    fn every_row_agrees_with_its_definition() {
        for e in TABLE {
            assert!(e.min < e.max && e.step > 0.0 && e.step < e.max - e.min, "{}", e.field);
            for group in e.groups {
                let what = format!("{} {}", String::from_utf8_lossy(group), e.field);
                let f = field(group, e.field);
                assert!(matches!(f.kind, Kind::Float { .. }), "{what}: {:?}", f.kind);
                match (f.unit, e.unit) {
                    (Some(d), Some(t)) => assert!(d == t || (d, t) == (Degrees, DegreesPerSecond), "{what}: {d:?}, {t:?}"),
                    (Some(d), None) => panic!("{what}: the definition has {d:?}"),
                    (None, t) => assert_eq!(t.is_some_and(Unit::is_angle), row::is_angle(&f) != e.in_degrees, "{what}"),
                }
                if let Some(r) = f.range {
                    assert!(!r.outside(e.min) && !r.outside(e.max), "{what}: past the definition's range");
                }
                assert_eq!(table(FourCC(*group), e.field, &f).map(|t| t.field), Some(e.field), "{what}");
            }
        }
    }

    #[test]
    fn a_guide_takes_the_definition_then_the_table_then_the_name() {
        // The definition's unit, the table's range, by an entry's path.
        let speed = of(b"proj", "initial_velocity");
        assert_eq!(speed.unit, Some((WorldUnitsPerSecond, From::Definition)));
        assert_eq!(speed.word(), Some("units a second"));
        assert_eq!(speed.span, Some((0.0, 400.0, From::Table)));
        let f = field(b"weap", "barrels.fire_recovery_time");
        let recovery = guide(FourCC(*b"weap"), "barrels[1].fire_recovery_time", &f).unwrap();
        assert_eq!(recovery.unit, Some((Seconds, From::Table)));
        assert!(recovery.fills());
        // The definition's whole range is the slider's.
        let chance = of(b"weap", "age_misfire_chance");
        assert_eq!(chance.unit, Some((Fraction, From::Name)));
        assert_eq!((chance.word(), chance.scale()), (Some("percent"), 100.0));
        assert_eq!(chance.span, Some((0.0, 1.0, From::Definition)));
        // An angle the file holds in degrees.
        let turn = of(b"vehi", "turn_rate");
        assert_eq!((turn.unit, turn.word()), (Some((DegreesPerSecond, From::Table)), Some("\u{b0} a second")));
        assert!(!row::is_angle(&field(b"vehi", "turn_rate")));
        // A name tells the unit, and the span is only the unit's.
        let power = of(b"weap", "weapon_power_on_time");
        assert_eq!(power.unit, Some((Seconds, From::Name)));
        assert!(!power.fills());
        // A plain number has no range, and a reference no guide.
        assert_eq!(of(b"weap", "ai_scariness"), Guide { unit: None, span: None, step: 0.01 });
        let reference = field(b"hlmt", "variants.objects");
        assert_eq!(guide(FourCC(*b"hlmt"), "variants.objects", &reference), None);
    }

    #[test]
    fn a_slider_moves_out_to_hold_the_value() {
        let speed = of(b"proj", "initial_velocity");
        assert_eq!(speed.span_over(&[12.0]), Some((0.0, 400.0)));
        assert_eq!(speed.span_over(&[-5.0, 900.0]), Some((-5.0, 900.0)));
        assert_eq!(speed.span_over(&[f64::NAN]), Some((0.0, 400.0)));
    }

    #[test]
    fn a_name_tells_a_unit_only_when_it_can_mean_one() {
        assert_eq!(named_unit("fire_recovery_time"), Some(Seconds));
        assert_eq!(named_unit("radius"), Some(WorldUnits));
        assert_eq!(named_unit("airborne_reaction_time_scale"), None);
        assert_eq!(named_unit("maximum_turning_velocity"), None);
        assert_eq!(named_unit("runtime_stun_time"), None);
        assert_eq!(named_unit("lifetime"), None);
    }
}
