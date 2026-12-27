//! What an object's functions give while it stands: new, whole, with nobody
//! in it, held by nobody and asked for nothing
//! (docs/engine/native-render/objects/native-objects-host.md, "Functions at
//! rest"). A material's animated property reads one by its name, and the
//! game asks the object (`bab40`):
//!
//! ```text
//!  name ─> a level of its type has it? ── yes ─> its value          (Stands)
//!                 │ no
//!                 v
//!          its definition exports it? ─── yes ─> its curve over
//!                 │ no                           another name       (Export)
//!                 v
//!                 0
//! ```
//!
//! The values are those the level's handler computes over a new body: the
//! base's `bcc20`, the unit's `c6b90`, the vehicle's `f6d10`, the biped's
//! `de3b0`, the weapon's `ff5f0`, the device's `106d70`, the machine's and
//! the crate's `11bd60` (`sim_objects::functions::evaluator`). What only a
//! running game has (the clock on the wall, a script's say, a player's
//! emblem) is not known, and nothing stands in for it.

use tags::effects::function::{Function, FunctionType, Tables};

use super::*;

/// The game's hash of the handle 0 (`bce1e`): what `random_constant` gives
/// one object, the same one each time.
const RANDOM: f32 = 0x3c6e as f32 / 65535.0;
/// What a material gets for no name, the range input of a property that has
/// none: `bab40` takes it to `bac8e`, which gives the 1.0 at `[45dbc0]`, as it
/// does for `one`. The draw asks for it like any other (`1b272`).
pub(super) const NO_NAME: f32 = 1.0;
/// How deep one function may scale by another (`evaluator::MAX_DEPTH`).
const DEPTH: u32 = 16;

/// Flags of an export (`obje +0x64`, `+0`).
const INVERTS: u32 = 1;
/// Its curve is skipped while its input is off, and it is on as that is.
const RANGE: u32 = 2;
const ALWAYS_ON: u32 = 4;
/// Another game's own formula gives it (`sim_objects::functions::native`).
const NATIVE: u32 = 1 << 31;

/// The object types that have levels of their own (`obje +0`).
const BIPED: u8 = 0;
const VEHICLE: u8 = 1;
const WEAPON: u8 = 2;
const PROJECTILE: u8 = 5;
const MACHINE: u8 = 7;
const LIGHT_FIXTURE: u8 = 9;
const CRATE: u8 = 11;

/// Names that are 0 of a unit that stands with nobody in it. It has none of
/// the two its held weapon answers: it holds none.
const UNIT_STILL: &[&str] = &[
    "vertical_thrust", "crouch", "mouth_aperture", "active_camouflage", "driver_seat_power", "gunner_seat_power",
    "integrated_light_power", "aiming_change", "horizontal_aiming_change", "boost", "unit_closed", "driver_seat_occupied",
    "gunner_seat_occupied",
];
/// Names that are 0 of a vehicle that does not move: each is a speed, a turn
/// or a push over its limit.
const VEHICLE_STILL: &[&str] = &[
    "speed_absolute", "speed_forward", "speed_backward", "slide_absolute", "slide_left", "slide_right", "speed_slide_maximum",
    "turn_absolute", "turn_left", "turn_right", "jump", "velocity_air", "velocity_water", "velocity_ground", "velocity_forward",
    "velocity_left", "velocity_up", "left_tread_position", "right_tread_position", "left_tread_velocity", "right_tread_velocity",
    "front_left_tire_position", "front_right_tire_position", "back_left_tire_position", "back_right_tire_position",
    "front_left_tire_velocity", "front_right_tire_velocity", "back_left_tire_velocity", "back_right_tire_velocity",
    "wingtip_contrail", "wingtip_contrail_new", "thrust", "hover", "emitting", "engine_hack", "engine_rpm", "mean_antigrav",
    "tread_grind",
];
/// Names that are 0 of a weapon that is cold and does not fire.
const WEAPON_STILL: &[&str] = &[
    "heat", "overheated", "age", "ready", "illumination", "warthog_chaingun_illumination", "barrel_spin", "primary_firing",
    "secondary_firing", "primary_charged", "secondary_charged", "primary_rate_of_fire", "secondary_rate_of_fire",
    "primary_ejection_port", "secondary_ejection_port", "bomb_is_arming", "bomb_is_armed", "bomb_is_unarmed",
    "bomb_arming_amount",
];
/// Names that are 0 of a device that has its power and is where it started.
const DEVICE_STILL: &[&str] = &["locked", "delay", "position", "change_in_power", "change_in_position"];

/// What a level of an object's type answers for a name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Import {
    /// None has it: the definition's exports are asked, then it is 0.
    Missing,
    /// Its value, and whether that counts as on.
    Given(f32, bool),
    /// Only a running game has it.
    Running,
}

/// What an object is that stands: all its types' names hang on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stands {
    /// `obje +0`.
    pub object_type: u8,
    /// What `variant` gives ([`variant_value`]).
    pub variant: f32,
    /// Its model gives it health, and a shield (`d5c90`): both are full.
    pub health: bool,
    pub shield: bool,
    /// How many rounds a weapon's first two magazines hold, which are full.
    pub rounds: [u16; 2],
}

impl Stands {
    /// A model shown by itself, which no object has: a piece of scenery that
    /// nothing hurts ([`ShadowTags::ALONE`]).
    pub const ALONE: Self = Self { object_type: 6, variant: 0.0, health: false, shield: false, rounds: [0; 2] };

    pub fn read(o: &Opened, definition: TagId, variant: f32) -> Self {
        let word = |tag, offset| tag_word(o, tag, offset).unwrap_or(0);
        let block = |tag, offset| (word(tag, offset) as i32 > 0).then(|| word(tag, offset + 4));
        let at = |address: u32| o.ctx.meta.slice(address, 4).ok().map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let object_type = word(definition, 0) as u8;
        // The model's damage: its health at `+0x28`, its shield at `+0x8c`.
        let model = TagId(tag_word(o, definition, 0x38).unwrap_or(TagId::NULL.0));
        let damage = (model != TagId::NULL).then(|| block(model, 0x60)).flatten();
        let most = |offset| damage.is_some_and(|row| f32::from_bits(at(row.wrapping_add(offset))) > 0.0);
        // A magazine is 0x5c bytes, what it holds at `+0xa`.
        let magazines = if object_type == WEAPON { word(definition, 0x2c0) as i32 } else { 0 };
        let first = word(definition, 0x2c4);
        let rounds = std::array::from_fn(|i| {
            let holds = || (at(first.wrapping_add(i as u32 * 0x5c + 8)) >> 16) as u16;
            if (i as i32) < magazines { holds() } else { 0 }
        });
        Self { object_type, variant, health: most(0x28), shield: most(0x8c), rounds }
    }

    /// What the levels of its type answer for `name`.
    pub fn import(&self, name: &str) -> Import {
        let given = |value: f32| Import::Given(value, value > 0.0);
        let whether = |on: bool| given(f32::from(u8::from(on)));
        match name {
            "one" | "morse_code" | "electrical_power" | "alive" => return given(1.0),
            "zero" | "current_body_damage" | "current_shield_damage" | "object_overshield_amount" => return given(0.0),
            "scripted_object_function_a" | "scripted_object_function_b" | "scripted_object_function_c" | "scripted_object_function_d" => {
                return given(0.0);
            }
            // It looks the way the level calls north.
            "compass" => return given(0.5),
            "variant" => return given(self.variant),
            "body_vitality" => return whether(self.health),
            "shield_vitality" => return whether(self.shield),
            "shield_depleted" => return whether(!self.shield),
            "random_constant" => return given(RANDOM),
            "all_quiet" | "time_hours" | "time_minutes" | "time_seconds" | "holiday" | "flashlights_allowed" => return Import::Running,
            _ if name.starts_with("emblem_") => return Import::Running,
            _ => {}
        }
        match self.object_type {
            // At any speed: an export that ranges over it runs.
            VEHICLE if name == "engine_power" => Import::Given(0.0, true),
            VEHICLE if VEHICLE_STILL.contains(&name) => given(0.0),
            BIPED if matches!(name, "flight" | "flying_speed") => given(0.0),
            BIPED | VEHICLE if matches!(name, "unit_open" | "can_blink") => given(1.0),
            BIPED | VEHICLE if UNIT_STILL.contains(&name) => given(0.0),
            WEAPON => self.weapon(name),
            PROJECTILE if matches!(name, "range_remaining" | "time_remaining" | "tracer" | "projectile_attach" | "acceleration_range") => {
                Import::Running
            }
            MACHINE..=LIGHT_FIXTURE if matches!(name, "power" | "loop") => given(1.0),
            MACHINE..=LIGHT_FIXTURE if DEVICE_STILL.contains(&name) => given(0.0),
            MACHINE | CRATE if matches!(name, "phantom_on" | "phantom_power" | "phantom_speed") => given(0.0),
            _ => Import::Missing,
        }
    }

    fn weapon(&self, name: &str) -> Import {
        let given = |value: f32| Import::Given(value, value > 0.0);
        let full = |magazine: usize| given(f32::from(u8::from(self.rounds[magazine] > 0)));
        let digit = |rounds: u16| given(f32::from(rounds % 10) * 0.1);
        match name {
            "primary_ammunition" => full(0),
            "secondary_ammunition" => full(1),
            "primary_ammunition_ones" => digit(self.rounds[0]),
            "primary_ammunition_tens" => digit(self.rounds[0] / 10),
            // It is while its battery is not spent.
            "turned_on" => given(1.0),
            "power" => Import::Running,
            _ if WEAPON_STILL.contains(&name) => given(0.0),
            _ => Import::Missing,
        }
    }
}

/// One of a definition's functions (`obje +0x64`, 0x20 bytes).
#[derive(Clone, Debug)]
struct Export {
    flags: u32,
    /// What it runs over (`+4`), and the name it is asked by (`+8`).
    input: Import,
    name: u32,
    /// It is off while this is (`+0xc`).
    gate: Option<Import>,
    /// It is on only above this (`+0x10`).
    least: f32,
    /// Its curve; none when it does not read.
    function: Option<Function>,
    /// The name it is multiplied by (`+0x1c`), 0 for none.
    scale: u32,
}

/// What the materials of one definition read of it while it stands.
#[derive(Clone, Debug, Default)]
pub struct AtRest {
    /// The names its materials read ([`shader_function_names`]).
    read: Vec<u32>,
    /// What its type answers for each name that is asked.
    imports: HashMap<u32, Import>,
    exports: Vec<Export>,
}

impl AtRest {
    /// Of `definition`, whose materials read the names `read`. With
    /// `object` false it is a model alone, which exports nothing.
    pub(super) fn of(o: &Opened, definition: TagId, object: bool, stands: Stands, read: Vec<u32>) -> Self {
        let answer = |name: u32| {
            let text = tags::StringId(name).resolve(o.map.strings()).ok().flatten();
            text.map_or(Import::Missing, |text| stands.import(text))
        };
        let exports = if object { exports_of(o, definition, &answer) } else { Vec::new() };
        let asked = read.iter().copied().chain(exports.iter().map(|e| e.scale)).filter(|&name| name != 0);
        let imports = asked.map(|name| (name, answer(name))).collect();
        Self { read, imports, exports }
    }

    /// The names its materials read.
    pub fn names(&self) -> &[u32] {
        &self.read
    }

    /// What `name` gives with the clock at `seconds`. None when only a
    /// running game has it.
    pub fn value(&self, name: u32, seconds: Option<f64>) -> Option<f32> {
        if name == 0 {
            return Some(NO_NAME);
        }
        self.ask(name, seconds, 0).map(|(value, on)| if on { value } else { 0.0 })
    }

    fn ask(&self, name: u32, seconds: Option<f64>, depth: u32) -> Option<(f32, bool)> {
        if depth >= DEPTH {
            return None;
        }
        match self.imports.get(&name).copied().unwrap_or(Import::Missing) {
            Import::Given(value, on) => Some((value, on)),
            Import::Running => None,
            // The last of a name is the one that counts.
            Import::Missing => match self.exports.iter().rev().find(|e| e.name == name) {
                Some(export) => self.export(export, seconds, depth),
                None => Some((0.0, false)),
            },
        }
    }

    /// `ba8c0`: its value, and whether it is on.
    fn export(&self, export: &Export, seconds: Option<f64>, depth: u32) -> Option<(f32, bool)> {
        if export.flags & NATIVE != 0 {
            return None;
        }
        let function = export.function.as_ref()?;
        let (mut value, mut on) = match export.input {
            Import::Given(value, on) => (value, on),
            Import::Missing => (0.0, false),
            Import::Running => return None,
        };
        let range = export.flags & RANGE != 0;
        if function.kind == FunctionType::Periodic {
            // One that starts at a time of its own starts with the clock.
            value *= output(function, seconds? as f32)?;
        } else if on || !range {
            if export.flags & INVERTS != 0 {
                value = 1.0 - value;
            }
            value = output(function, value)?;
            if !range {
                on = value > 0.0;
            }
        }
        if export.scale != 0 {
            match self.ask(export.scale, seconds, depth + 1) {
                Some((scale, scales)) => {
                    value *= scale;
                    on &= scales;
                }
                // Nothing makes more of 0.
                None if value == 0.0 => {}
                None => return None,
            }
        }
        if on && export.least > 0.0 {
            on = value > export.least;
        }
        on |= export.flags & ALWAYS_ON != 0;
        if on && value > 0.0 {
            match export.gate {
                None => {}
                Some(Import::Given(_, open)) => on = open,
                Some(Import::Missing) => on = false,
                Some(Import::Running) => return None,
            }
        }
        Some(if on { (value.clamp(0.0, 1.0), true) } else { (0.0, false) })
    }
}

/// `13bb90`: the curve at `x` in its output range. None for a wave the
/// tables lack.
fn output(function: &Function, x: f32) -> Option<f32> {
    let tables = Tables::engine();
    if function.kind == FunctionType::Periodic {
        let waves = if function.is_ranged() { &function.sub_types[..] } else { &function.sub_types[..1] };
        if !waves.iter().all(|&wave| tables.has_wave(wave)) {
            return None;
        }
    }
    let raw = function.evaluate_with(x, 1.0, tables);
    if function.is_raw_output() {
        return Some(raw);
    }
    let [low, high] = function.range;
    Some((high - low) * raw.clamp(0.0, 1.0) + low)
}

/// The functions of `definition` (`obje +0x64`), each name they run over as
/// `answer` has it.
fn exports_of(o: &Opened, definition: TagId, answer: impl Fn(u32) -> Import) -> Vec<Export> {
    let (Ok(count), Ok(block)) = (tag_word(o, definition, 0x64), tag_word(o, definition, 0x68)) else { return Vec::new() };
    let read = |i: u32| -> Option<Export> {
        let row = o.ctx.meta.slice(block.wrapping_add(i * 0x20), 0x20).ok()?;
        let word = |at: usize| u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
        let gate = word(0xc);
        let curve = o.ctx.meta.slice(word(0x18), u64::from(word(0x14))).ok();
        Some(Export {
            flags: word(0),
            input: answer(word(4)),
            name: word(8),
            gate: (gate != 0).then(|| answer(gate)),
            least: f32::from_bits(word(0x10)),
            function: curve.and_then(|bytes| Function::parse(bytes).ok()),
            scale: word(0x1c),
        })
    };
    (0..(count as i32).clamp(0, 0x100) as u32).filter_map(read).filter(|export| export.name != 0).collect()
}

/// What the function name `variant` gives for an object whose model draws
/// variant `index` of `count`: its place among them, the last at 1; 0 with
/// no variant.
pub(super) fn variant_value(index: Option<usize>, count: usize) -> f32 {
    match index {
        Some(index) if count > 0 => ((index + 1) as f32 / count as f32).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOG: Stands = Stands { object_type: VEHICLE, variant: 1.0, health: true, shield: false, rounds: [0; 2] };

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    /// The identity over the output range `range`.
    fn ramp(range: [f32; 2]) -> Function {
        let mut bytes = [0u8; 0x14];
        bytes[4..8].copy_from_slice(&range[0].to_le_bytes());
        bytes[8..12].copy_from_slice(&range[1].to_le_bytes());
        Function::parse(&bytes).unwrap()
    }

    fn export(name: u32, input: Import) -> Export {
        Export { flags: 0, input, name, gate: None, least: 0.0, function: Some(ramp([0.0, 1.0])), scale: 0 }
    }

    fn at_rest(exports: Vec<Export>, imports: &[(u32, Import)]) -> AtRest {
        AtRest { read: Vec::new(), imports: imports.iter().copied().collect(), exports }
    }

    /// The dashboard of a Warthog that stands reads who is in it, how fast it
    /// goes and where it looks: all of it is known, so all of it is drawn.
    #[test]
    fn a_vehicle_that_stands_answers_all_its_dashboard_reads() {
        for (name, value) in [("driver_seat_occupied", 0.0), ("driver_seat_power", 0.0), ("speed_forward", 0.0), ("compass", 0.5)] {
            assert_eq!(HOG.import(name), Import::Given(value, value > 0.0), "{name}");
        }
        assert_eq!(HOG.import("engine_power"), Import::Given(0.0, true));
        assert_eq!(HOG.import("body_vitality"), Import::Given(1.0, true));
        assert_eq!((HOG.import("shield_vitality"), HOG.import("shield_depleted")), (Import::Given(0.0, false), Import::Given(1.0, true)));
        assert_eq!(HOG.import("blip1"), Import::Missing, "its own function gives that");
        // The same name of a piece of scenery is nobody's.
        assert_eq!(Stands::ALONE.import("driver_seat_power"), Import::Missing);
    }

    /// A weapon that lies there is full and cold: its counter shows what its
    /// magazine holds.
    #[test]
    fn a_weapon_that_lies_there_is_full_and_cold() {
        let rifle = Stands { object_type: WEAPON, rounds: [36, 0], ..Stands::ALONE };
        let value = |name| match rifle.import(name) {
            Import::Given(value, _) => value,
            other => panic!("{name}: {other:?}"),
        };
        assert!(near(value("primary_ammunition_tens"), 0.3) && near(value("primary_ammunition_ones"), 0.6));
        assert_eq!(["primary_ammunition", "secondary_ammunition", "heat", "turned_on"].map(value), [1.0, 0.0, 0.0, 1.0]);
    }

    /// A property with no range input blends by 1, whatever the object is: the
    /// far end of a ranged curve. A function of the object's own that runs
    /// over no name asks the levels alone, which have none (`108d90`).
    #[test]
    fn no_name_is_one_to_a_material_and_nothing_to_a_function() {
        for nobody in [AtRest::default(), at_rest(vec![export(7, Import::Missing)], &[(0, Import::Missing)])] {
            assert_eq!([None, Some(3.0)].map(|clock| nobody.value(0, clock)), [Some(1.0); 2]);
        }
        assert_eq!(at_rest(vec![export(7, Import::Missing)], &[]).value(7, None), Some(0.0));
    }

    /// What only a running game has is not made up.
    #[test]
    fn what_only_a_game_has_is_not_known() {
        for name in ["time_hours", "flashlights_allowed", "emblem_foreground_index"] {
            assert_eq!(HOG.import(name), Import::Running, "{name}");
        }
        let shell = Stands { object_type: PROJECTILE, ..Stands::ALONE };
        assert_eq!(shell.import("range_remaining"), Import::Running);
        assert_eq!(at_rest(vec![export(7, Import::Running)], &[]).value(7, Some(0.0)), None);
    }

    /// A name no level has is the definition's own function, and 0 when it
    /// has none of the name either, as the game's callback gives it.
    #[test]
    fn a_name_nobody_has_is_nothing() {
        let rest = at_rest(vec![export(7, Import::Given(0.5, true))], &[(9, Import::Given(0.25, true))]);
        assert_eq!([7, 8, 9].map(|name| rest.value(name, None)), [Some(0.5), Some(0.0), Some(0.25)]);
    }

    /// A model's variants share out the function input `variant`, and an
    /// object's function is off where its curve is 0 unless its flags keep
    /// it on.
    #[test]
    fn an_objects_own_functions_follow_its_variant() {
        assert_eq!([0, 1, 2].map(|i| variant_value(Some(i), 3)), [1.0 / 3.0, 2.0 / 3.0, 1.0]);
        assert_eq!((variant_value(None, 3), variant_value(Some(0), 0)), (0.0, 0.0));

        let value = |flags: u32, least: f32, input: f32| {
            let of = Export { flags, least, function: Some(ramp([0.2, 0.6])), ..export(7, Import::Given(input, input > 0.0)) };
            at_rest(vec![of], &[]).value(7, None).unwrap()
        };
        assert!(near(value(0, 0.0, 0.5), 0.4));
        assert!(near(value(INVERTS, 0.0, 0.25), 0.5), "bit 0 inverts the input");
        assert_eq!(value(0, 0.5, 0.5), 0.0, "below its least value it is off");
        assert!(near(value(ALWAYS_ON, 0.5, 0.5), 0.4), "bit 2 keeps it on");
        assert_eq!(value(RANGE, 0.0, 0.0), 0.0, "with bit 1 the input turns it off");
        assert!(near(value(0, 0.0, 0.0), 0.2));
    }

    /// A function is off while its gate is, and as much as its scale is. An
    /// unknown one matters only to a function that is not 0 anyway.
    #[test]
    fn a_function_is_gated_and_scaled_by_others() {
        let lit = Import::Given(1.0, true);
        let off = Import::Given(0.0, false);
        let gated = |input, gate| at_rest(vec![Export { gate: Some(gate), ..export(7, input) }], &[]).value(7, None);
        assert_eq!([lit, off, Import::Missing].map(|gate| gated(lit, gate)), [Some(1.0), Some(0.0), Some(0.0)]);
        assert_eq!((gated(lit, Import::Running), gated(off, Import::Running)), (None, Some(0.0)));

        let scaled = |input, scale| at_rest(vec![Export { scale: 9, ..export(7, input) }], &[(9, scale)]).value(7, None);
        assert_eq!(scaled(lit, Import::Given(0.25, true)), Some(0.25));
        assert_eq!((scaled(lit, Import::Running), scaled(off, Import::Running)), (None, Some(0.0)));
        // One that scales by itself ends.
        assert_eq!(at_rest(vec![Export { scale: 7, ..export(7, lit) }], &[]).value(7, None), None);
    }

    /// A blip runs by the materials' clock, and without one is not known.
    #[test]
    fn a_wave_runs_by_the_clock() {
        let mut bytes = vec![0u8; FunctionType::Periodic.blob_len().unwrap()];
        // The wave that is always 1, over the output range 0 to 1.
        bytes[0] = FunctionType::Periodic.to_byte();
        bytes[8..12].copy_from_slice(&1f32.to_le_bytes());
        let blip = Export { function: Some(Function::parse(&bytes).unwrap()), ..export(7, Import::Given(1.0, true)) };
        let rest = at_rest(vec![blip], &[]);
        assert!(rest.value(7, Some(0.5)).is_some());
        assert_eq!(rest.value(7, None), None);
    }
}
