//! Halo 1 object functions as Halo 2 ones, so what Halo 1 scales by an
//! object's A to D output (an engine's looping sound, a headlight) is
//! scaled the same way in Halo 2.
//!
//! Halo 2 (E): an attachment's primary scale (`obje +0x94` element
//! `+0x10`) is a name that `0x000bab40` evaluates on the object: an empty
//! name is 1, `one` 1 and `zero` 0; then the object's type handlers
//! (`0x00108d90`, through the type's chain at `0x00468630`, each handler
//! at `+0x4c`: object `0x000bcc20`, unit `0x000c6b90`, vehicle
//! `0x000f6d10`) evaluate their import names; then the object's
//! functions (`obje +0x64`, `0x20` each) by their export name at `+8`.
//! A name none of them knows gives 0, which the looping sound takes as
//! off (`0x0018a826`). A function (`0x000ba8c0`) evaluates its import
//! name (`+4`) through the same handlers, inverts it when flag bit 0 is
//! set, and maps it through its data (`+0x14`, `0x0013bb90`: the
//! function blob of `tags::effects::function`, its result mapped onto
//! the header's range; empty data is 0).
//!
//! Halo 1: each function is "one" or a periodic wave, scaled by an input
//! (A to D in, [`crate::h1::FunctionInputs`]), then bounded; the
//! attachment's primary scale names its output by index
//! ([`crate::h1::Attachment`]). Every Halo 1 vehicle's function is "one"
//! of that shape (`tests/object_functions_disc.rs`); emitters, flares and
//! ambient sounds use the waves ([`periodic`]).
//!
//! What Halo 2's shapes cannot express (a sawtooth of an input, a sum of
//! two values, steps of a wave times an input, a wobble, an accumulator) is
//! carried: the output's export holds Halo 1's records and `h1_sim::functions`
//! evaluates them with Halo 1's formulas ([`carry`], `h1_contract::functions`).
//! So is every function that reads a vehicle source: it reads Halo 1's own
//! value through a vehicle input export ([`vehicle_input`]).

use h1_contract::functions::{EXPORT_FLAG, Input, Program, Record, Source};
use tags::effects::function::{Function, FunctionType};

use crate::h1;

/// The export name a converted function's output takes, by Halo 1 output
/// index (A to D). Not an import name of any object type, so the lookup
/// reaches the functions block (the handlers come first).
pub const OUTPUT_NAMES: [&str; 4] = ["a_out", "b_out", "c_out", "d_out"];

/// The export a carried function reads Halo 1's input A to D through
/// ([`carry`]): its import (`+4`) is the input's Halo 2 name. Not an import
/// name of any object type, as [`OUTPUT_NAMES`] are not.
pub const INPUT_NAMES: [&str; 4] = ["a_in", "b_in", "c_in", "d_in"];

/// Halo 1's periodic kinds a Halo 2 periodic blob carries ([`periodic`]):
/// the waves whose Halo 1 table (built at boot, `0x00174350`) is close to
/// Halo 2's (`0x00468d48`). Waves 3, 5, 7, 9 and 11 differ throughout and
/// are carried for Halo 1's evaluator ([`carry`];
/// docs/games/h1/objects/notes/2026-12-07-h1-function-evaluator.md).
pub const HALO2_WAVES: [u16; 5] = [2, 4, 6, 8, 10];

/// Halo 1's wave phase rate over Halo 2's: Halo 1 reads 25.6 table entries
/// a unit of phase (`0x00173f20`, `0x001f0c88`), Halo 2 1024 / 28
/// (`tags::effects::function`, `WAVE_SCALE`), so a Halo 2 blob runs at
/// `0.7 / period` to read Halo 1's wave at Halo 1's rate.
pub const PHASE_RATE: f64 = 25.6 * 28.0 / 1024.0;

/// A Halo 2 periodic blob's frequency for Halo 1's period ([`PHASE_RATE`]).
pub fn frequency(period: f32) -> f32 {
    (PHASE_RATE / f64::from(period)) as f32
}

/// Halo 2's import name for Halo 1's `obje` input source (`+0x108`), or
/// `None` where Halo 2 has none. Halo 1's enum: 0 none, 1 body vitality,
/// 2 shield vitality, 3 recent body damage, 4 recent shield damage, 5
/// random constant, 6 to 9 the umbrella shield's, 10 to 17 region
/// damage, 18 alive, 19 compass. The Halo 2 names are the object
/// handler's (`0x000bcc20`; `tests/object_functions_disc.rs`).
pub fn object_import(source: u16) -> Option<&'static str> {
    Some(match source {
        1 => "body_vitality",
        2 => "shield_vitality",
        3 => "current_body_damage",
        4 => "current_shield_damage",
        5 => "random_constant",
        18 => "alive",
        19 => "compass",
        _ => return None,
    })
}

/// Halo 2's import name for Halo 1's unit input source (`unit +0x198`):
/// 1 driver seat power, 2 gunner seat power, 3 aiming change, 4 mouth
/// aperture, 5 integrated light power, 6 can blink, 7 shield sapping.
/// The Halo 2 names are the unit handler's (`0x000c6b90`), and
/// `driver_seat_power`, which retail vehicles import (the warthog's
/// headlights) though no handler compares it outright; `gunner_seat_power`
/// is neither, so it isn't written.
pub fn unit_import(source: u16) -> Option<&'static str> {
    Some(match source {
        1 => "driver_seat_power",
        3 => "aiming_change",
        4 => "mouth_aperture",
        5 => "integrated_light_power",
        6 => "can_blink",
        _ => return None,
    })
}

/// Halo 2's import name for Halo 1's vehicle input source (`vehi
/// +0x31c`). Halo 1's enum, in order from 1: speed absolute, forward,
/// backward; slide absolute, left, right; speed slide maximum; turn
/// absolute, left, right; crouch, jump, walk; velocity air, water,
/// ground, forward, left, up; left and right tread position and
/// velocity; each tyre's (front left, front right, back left, back
/// right) position and velocity; wingtip contrail, hover, thrust, engine
/// hack, wingtip contrail new. V: Halo 2 keeps these names (`jump`,
/// `hover`, `thrust`, `engine_hack` among the vehicle handler's,
/// `0x000f6d10`), and the retail warthog's taillights scale by `jump`
/// where Halo 1's by its source 12. A name the handler doesn't compare
/// outright (it searches its names as a tree) is left out, empty here:
/// a name nothing evaluates would turn its attachments off. The names
/// compute Halo 2's numbers, not Halo 1's: a converted function that reads
/// a vehicle source is carried and reads Halo 1's value ([`reads_vehicle`]).
pub fn vehicle_import(source: u16) -> Option<&'static str> {
    const NAMES: [&str; 36] = [
        "speed_absolute",
        "speed_forward",
        "speed_backward",
        "slide_absolute",
        "", // slide_left: not proven
        "slide_right",
        "speed_slide_maximum",
        "turn_absolute",
        "turn_left",
        "turn_right",
        "crouch",
        "jump",
        "", // walk: not proven
        "velocity_air",
        "", // velocity_water: not proven
        "velocity_ground",
        "velocity_forward",
        "", // velocity_left: not proven
        "velocity_up",
        "", // left_tread_position: not proven
        "right_tread_position",
        "left_tread_velocity",
        "right_tread_velocity",
        "front_left_tire_position",
        "front_left_tire_velocity",
        "front_right_tire_position",
        "front_right_tire_velocity",
        "back_left_tire_position",
        "back_left_tire_velocity",
        "back_right_tire_position",
        "", // back_right_tire_velocity: not proven
        "wingtip_contrail",
        "hover",
        "thrust",
        "engine_hack",
        "wingtip_contrail_new",
    ];
    NAMES
        .get(usize::from(source).checked_sub(1)?)
        .copied()
        .filter(|n| !n.is_empty())
}

/// Halo 1's weapon input table (E 0x000beca7) and names recognised
/// by Halo 2's weapon handler (E 0x000ff5f0).
///
/// Source 6 (Halo 1's "ready"): the table entry (`0x000becae`) loads the
/// constant 1.0 (`0x001f0a78`) whatever the weapon's state, so it is
/// Halo 2's `one`, not Halo 2's `ready` (`0x000ff7e8`, a flag test of
/// `0x0010cf50`). Sources 15 and 16 (primary and secondary firing,
/// entry `0x000bee8a`, barrel `source - 15`): the barrel's value
/// (`+0x220 + 0x24 * barrel`, the one sources 4 and 5 read) when the
/// weapon's last-fired tick (`+0x278`, stored from the game tick at
/// `0x000c0747`) is at most one tick old, else 0. Halo 2's
/// `primary_firing` and `secondary_firing` (`0x000ff9c8`, barrel 0 or 1)
/// do the same on the barrel's value (`+0x1b4 + 0x34 * barrel`, the one
/// `primary_rate_of_fire` reads, `0x000ffbb2`) and the last-fired tick
/// (`+0x248`, stored from the game tick at `0x00103537`); Halo 2 then
/// bounds the value to 0..1 (`0x000ffc16`). Source 9 (overheated) is
/// not proven, so it stays unconverted.
///
/// Sources 17 and 18 ("primary firing on", "secondary firing on") are
/// Halo PC's; the Xbox table ends at 16. Halo PC's `haloce.exe` (not at
/// hand) answers the trigger's rate of fire while its magazine has rounds
/// and the weapon is neither overheated nor reloading, else 0 (its export
/// switch at `0x004c5577`, as a public Halo CE reimplementation describes
/// it). Halo 2's handler has no name with that gate: its
/// `primary_rate_of_fire` and `secondary_rate_of_fire` (the barrel value
/// at `+0x1b4 + 0x34 * barrel`, `0x000ffafd`, `0x000ffb36`) are the
/// ungated value, held while the trigger fires; `primary_firing` drops to
/// 0 on every tick without a shot (the flamethrower fires 12 rounds a
/// second, so one tick in five), which turns a looping sound off; and
/// `primary_trigger_down` (body `+0x16e` bit 1, from the unit's controls
/// at `0x00100472`) is the held button. Sources 17 and 18 import the rate
/// of fire: the flamethrower's stream and `fire_ft` loop run while it
/// fires and stop when it stops (its rate of fire has no acceleration or
/// deceleration time). The out-of-rounds, overheat and reload gate is not
/// carried (docs/games/h1/objects/notes/2026-12-05-objects-build-reference.md,
/// "Functions and what they scale").
fn weapon_import(source: u16) -> Option<&'static str> {
    Some(match source {
        1 => "heat",
        2 => "primary_ammunition",
        3 => "secondary_ammunition",
        4 => "primary_rate_of_fire",
        5 => "secondary_rate_of_fire",
        6 => "one",
        7 => "primary_ejection_port",
        8 => "secondary_ejection_port",
        10 => "primary_charged",
        11 => "secondary_charged",
        12 => "illumination",
        13 => "age",
        14 => "integrated_light_power",
        15 => "primary_firing",
        16 => "secondary_firing",
        17 => "primary_rate_of_fire",
        18 => "secondary_rate_of_fire",
        _ => return None,
    })
}

/// Halo 1's device input table (E 0x00117c83) and names recognised
/// by Halo 2's device handler (E 0x00106d70).
fn device_import(source: u16) -> Option<&'static str> {
    Some(match source {
        1 => "power",
        2 => "change_in_power",
        3 => "position",
        4 => "change_in_position",
        5 => "locked",
        6 => "delay",
        _ => return None,
    })
}

/// The object type and source number Halo 1 reads input `slot` (A to D)
/// from: a type-specific source takes precedence over the object's base
/// source in the same slot.
pub fn input_source(inputs: &h1::FunctionInputs, slot: usize) -> (&'static str, u16) {
    [
        ("vehicle", inputs.vehicle[slot]),
        ("unit", inputs.unit[slot]),
        ("weapon", inputs.weapon[slot]),
        ("device", inputs.device[slot]),
    ]
    .into_iter()
    .find(|(_, n)| *n != 0)
    .unwrap_or(("object", inputs.object[slot]))
}

/// Halo 2's import name for Halo 1's input `slot`, or `None` where Halo 2
/// has none ([`input_source`] names the source).
pub fn input_import(inputs: &h1::FunctionInputs, slot: usize) -> Option<&'static str> {
    match input_source(inputs, slot) {
        ("vehicle", n) => vehicle_import(n),
        ("unit", n) => unit_import(n),
        ("weapon", n) => weapon_import(n),
        ("device", n) => device_import(n),
        // No evaluator writes a source-0 input: Halo 1 skips it (object
        // `0x0008b680`, weapon `0x000bec8a`), and the slot (`obje +0xd4`
        // plus four per input) is zero from the datum's creation
        // (`0x0008b8df`), so it reads 0 for the object's life. Halo 2's
        // `zero` is 0 (`0x000babb5`).
        ("object", 0) => Some("zero"),
        (_, n) => object_import(n),
    }
}

/// Whether Halo 1 reads input `slot` from the vehicle's function export
/// (`0x35a70`, a vehicle source at `vehi +0x31c`). A function that reads one
/// is carried ([`carry`]) and reads Halo 1's own value through a vehicle
/// input export ([`vehicle_input`]): Halo 2's names for the sources
/// ([`vehicle_import`]) compute other numbers, and an export's import
/// (`+4`) reaches only the type handlers (`0x00108d90`, from `0x000ba8c0`),
/// never another export.
pub fn reads_vehicle(inputs: &h1::FunctionInputs, slot: usize) -> bool {
    input_source(inputs, slot).0 == "vehicle"
}

/// The export ([`INPUT_NAMES`] `slot`) a carried function reads Halo 1's
/// vehicle input `slot` through: marked [`EXPORT_FLAG`], its data
/// `h1_contract::functions::Input`, its value the vehicle step's published
/// input (`h1_sim::functions::VehicleInput`). Its import is `zero`, which a
/// path that does not know the mark reads.
pub fn vehicle_input(slot: usize) -> FunctionSpec {
    FunctionSpec {
        flags: EXPORT_FLAG,
        import: "zero".into(),
        export: INPUT_NAMES[slot].into(),
        data: Input { slot: slot as u8 }.encode(),
        ..Default::default()
    }
}

/// One converted function: the `obje +0x64` element's fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FunctionSpec {
    /// `+0`: Halo 1's invert (bit 0) and always active (bit 2), which
    /// Halo 2 reads at the same bits (E `0x000ba966` inverts on bit 0;
    /// V: every retail vehicle's engine function holds 4, as Halo 1's
    /// engine functions do).
    pub flags: u32,
    /// `+4`, the input.
    pub import: String,
    /// `+8`, [`OUTPUT_NAMES`], or a step link's name ([`step_link_name`]).
    pub export: String,
    /// `+0xc`, the export of the function that turns it off, or empty.
    pub turn_off_with: String,
    /// `+0x14`, the function blob.
    pub data: Vec<u8>,
    /// `+0x1c`, the export whose value this one's is multiplied by
    /// (`0x000baa37`: `0xbab40` on the name, then `0x000baa4a`), or empty.
    pub scale_by: String,
    /// The exports this one's `scale_by` chain names, outermost first
    /// ([`stepped_wave`]), or the input exports a carried function reads
    /// ([`carry`]); written after it ([`records`]).
    pub links: Vec<FunctionSpec>,
    /// A function Halo 2's shapes cannot express, carried for Halo 1's
    /// evaluator ([`carry`]); [`records`] writes it as `data`.
    pub carried: Option<Carried>,
}

/// A carried function's data before [`records`] gives its names their
/// `obje +0x64` indices (`h1_contract::functions::Program`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carried {
    /// The function the export answers (0 to 3).
    pub index: u8,
    /// Inputs A to D: the [`INPUT_NAMES`] export that reads it, or `None`
    /// (an input Halo 1 never writes: 0).
    pub inputs: [Option<String>; 4],
    /// Bit `k`: input `k`'s export is a vehicle input ([`vehicle_input`]),
    /// read as its own value (`Program::native_inputs`).
    pub native_inputs: u8,
    /// The object's functions: carried, the export that converts it, or none.
    pub functions: Vec<CarriedSource>,
}

/// One of the object's functions as a carried function's data names it.
#[derive(Clone, Debug, PartialEq)]
pub enum CarriedSource {
    Carried(Record),
    Export(String),
    None,
}

/// The name of link `i` (1 on) of output `export`'s step chain
/// ([`stepped_wave`]). Not an import name of any object type, as
/// [`OUTPUT_NAMES`] are not.
pub fn step_link_name(export: &str, i: usize) -> String {
    format!("{export}_step_{i}")
}

/// The `obje +0x64` elements of `converted`: each converted output, then
/// the links of its step chain or the input exports of a carried function
/// ([`FunctionSpec::links`], each name once); a carried function's data
/// names the others by their index here ([`Program::encode`]).
pub fn records(converted: impl IntoIterator<Item = Result<FunctionSpec, String>>) -> Vec<FunctionSpec> {
    let mut out: Vec<FunctionSpec> = Vec::new();
    for mut s in converted.into_iter().flatten() {
        let links = std::mem::take(&mut s.links);
        out.push(s);
        for l in links {
            if !out.iter().any(|o| o.export == l.export) {
                out.push(l);
            }
        }
    }
    let at = |out: &[FunctionSpec], name: &str| out.iter().position(|o| o.export == name).map(|i| i as u16);
    for i in 0..out.len() {
        let Some(c) = out[i].carried.clone() else { continue };
        let program = Program {
            index: c.index,
            inputs: c.inputs.map(|n| n.and_then(|n| at(&out, &n))),
            native_inputs: c.native_inputs,
            functions: c
                .functions
                .iter()
                .map(|f| match f {
                    CarriedSource::Carried(r) => Source::Carried(*r),
                    CarriedSource::Export(n) => at(&out, n).map_or(Source::None, Source::Export),
                    CarriedSource::None => Source::None,
                })
                .collect(),
        };
        out[i].data = program.encode();
    }
    out
}

/// Halo 1's functions as Halo 2's, by output index. One Halo 2's shapes
/// cannot express is carried for Halo 1's own evaluator ([`carry`]); `Err`
/// is the reason for one neither can run (an input with no Halo 2 import,
/// also in `notes`). A consumer naming such an output (an attachment's
/// scale, [`primary_scale`]; a device change colour) fails the conversion
/// with that reason.
pub fn convert(
    functions: &[h1::Function],
    inputs: &h1::FunctionInputs,
    notes: &mut Vec<String>,
) -> Vec<Result<FunctionSpec, String>> {
    let mut out: Vec<Result<FunctionSpec, String>> = functions
        .iter()
        .take(4)
        .enumerate()
        .map(|(k, f)| {
            // H1 0x8c06d..0x8c088: the additive flag adds the output's
            // previous value and wraps the sum by one (0x180ada), an
            // accumulator Halo 2's function blobs cannot hold.
            let s = one(f, inputs).and_then(|s| {
                if f.flags & 2 != 0 {
                    Err("additive accumulation, H1 0x8c06d".to_string())
                } else {
                    Ok(s)
                }
            });
            s.map(|mut s| {
                s.export = OUTPUT_NAMES[k].into();
                name_links(&mut s);
                s
            })
        })
        .collect();
    // An output Halo 2's blobs can't carry, whose value no input or clock
    // moves, is a constant: written as one ([`folded`]).
    let mut values: Vec<Option<f32>> = Vec::new();
    for (k, f) in functions.iter().take(4).enumerate() {
        let value = folded(f, inputs, &values);
        if out[k].is_err()
            && let Ok(v) = value
        {
            out[k] = Ok(constant(f, v, k));
        }
        values.push(value.ok());
    }
    for (slot, f) in out.iter_mut().zip(functions) {
        let Ok(i) = usize::try_from(f.turn_off_with) else { continue };
        let Ok(s) = slot else { continue };
        match turn_off_import(functions, i, inputs) {
            Ok(name) => s.turn_off_with = name,
            Err(why) => *slot = Err(format!("turns off with function {i}: {why}")),
        }
    }
    carry(functions, inputs, &mut out, notes);
    for (k, s) in out.iter().enumerate() {
        if let Err(why) = s {
            notes.push(format!("function {}: not converted ({why})", OUTPUT_NAMES[k]));
        }
    }
    out
}

/// Why Halo 1's evaluator (`h1_sim::functions`, `0x0008bd50`) can't run
/// `f` here: a function or map kind it has no table for, a slot past 8,
/// or an input with no Halo 2 import.
fn carriable(f: &h1::Function, inputs: &h1::FunctionInputs) -> Result<(), String> {
    if f.function > 11 {
        return Err(format!("function {} is no Halo 1 function kind", f.function));
    }
    if f.wobble && f.record.wobble_magnitude != 0.0 && f.record.wobble_function > 11 {
        return Err(format!("wobble function {} is no Halo 1 function kind", f.record.wobble_function));
    }
    if f.map_to > 5 {
        return Err(format!("map-to {} is no Halo 1 table", f.map_to));
    }
    for slot in [f.scale_period_by, f.scale_function_by, f.add, f.scale_result_by] {
        match slot {
            0 | 5..=8 => {}
            1..=4 => {
                let i = usize::from(slot - 1);
                if !reads_vehicle(inputs, i) && input_import(inputs, i).is_none() {
                    let (kind, source) = input_source(inputs, i);
                    return Err(format!("input {slot} ({kind} source {source}) has no Halo 2 import"));
                }
            }
            s => return Err(format!("reads slot {s}, past the outputs")),
        }
    }
    Ok(())
}

/// The outputs Halo 2's shapes cannot express, carried for Halo 1's
/// evaluator: each becomes the export of its [`OUTPUT_NAMES`] with flag
/// [`EXPORT_FLAG`] and data Halo 1's records (`h1_contract::functions`).
/// One that reads an output that is neither converted nor carried, or
/// turns off with one, keeps its reason.
fn carry(
    functions: &[h1::Function],
    inputs: &h1::FunctionInputs,
    out: &mut [Result<FunctionSpec, String>],
    notes: &mut Vec<String>,
) {
    let n = out.len();
    let mut carried: Vec<bool> = (0..n)
        .map(|k| out[k].is_err() && carriable(&functions[k], inputs).is_ok())
        .collect();
    loop {
        let known = |j: usize, carried: &[bool]| j >= n || carried[j] || out[j].is_ok();
        let mut changed = false;
        for k in 0..n {
            if !carried[k] {
                continue;
            }
            let f = &functions[k];
            let mut reads = [f.scale_period_by, f.scale_function_by, f.add, f.scale_result_by]
                .into_iter()
                .filter(|s| (5..=8).contains(s))
                .map(|s| usize::from(s - 5))
                .chain(usize::try_from(f.turn_off_with).ok().filter(|&i| i < 8));
            if !reads.all(|j| known(j, &carried)) {
                carried[k] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if !carried.contains(&true) {
        return;
    }
    let read = |slot: u16| (1..=4).contains(&slot).then(|| usize::from(slot - 1));
    let mut used = [false; 4];
    for (k, f) in functions.iter().take(n).enumerate() {
        if carried[k] {
            for i in [f.scale_period_by, f.scale_function_by, f.add, f.scale_result_by]
                .into_iter()
                .filter_map(read)
            {
                used[i] = true;
            }
        }
    }
    // An input Halo 1 never writes reads 0 with no export (`input_import`'s
    // `zero`); a vehicle input reads Halo 1's own value ([`vehicle_input`]).
    let mut links = Vec::new();
    let mut native_inputs = 0u8;
    let names: [Option<String>; 4] = std::array::from_fn(|i| {
        if used[i] && reads_vehicle(inputs, i) {
            links.push(vehicle_input(i));
            native_inputs |= 1 << i;
            return Some(INPUT_NAMES[i].to_string());
        }
        let import = input_import(inputs, i).filter(|&name| used[i] && name != "zero")?;
        links.push(FunctionSpec {
            import: import.into(),
            export: INPUT_NAMES[i].into(),
            data: Function {
                kind: FunctionType::Identity,
                flags: 0,
                sub_types: [0; 2],
                range: [0.0, 1.0],
                unknown_0c: [0; 8],
                payload: Vec::new(),
            }
            .to_bytes(),
            ..Default::default()
        });
        Some(INPUT_NAMES[i].to_string())
    });
    let sources: Vec<CarriedSource> = (0..n)
        .map(|j| {
            if carried[j] {
                CarriedSource::Carried(functions[j].record)
            } else if out[j].is_ok() {
                CarriedSource::Export(OUTPUT_NAMES[j].into())
            } else {
                CarriedSource::None
            }
        })
        .collect();
    for k in 0..n {
        if !carried[k] {
            continue;
        }
        if let Err(why) = &out[k] {
            notes.push(format!("function {}: carried for Halo 1's evaluator ({why})", OUTPUT_NAMES[k]));
        }
        out[k] = Ok(FunctionSpec {
            flags: EXPORT_FLAG,
            import: "zero".into(),
            export: OUTPUT_NAMES[k].into(),
            links: links.clone(),
            carried: Some(Carried {
                index: k as u8,
                inputs: names.clone(),
                native_inputs,
                functions: sources.clone(),
            }),
            ..Default::default()
        });
    }
}

/// Halo 2's turn-off name (`obje +0x64` element `+0xc`) for a Halo 1
/// function that turns off with function `i`: empty when function `i` is
/// always active, else the import whose active flag is function `i`'s.
///
/// Halo 1 (0x0008c050..0x0008c06b): the function's active bit is cleared
/// unless function `i`'s (object `+0xd3`, bit `i`) is set. Function
/// `i`'s bit is set from the start (0x0008bddf) and, when its value is at
/// or below its lower bound plus 1e-4 (0x0008c001..0x0008c021), is its
/// always-active flag (bit 2); its own turn-off can clear it. Attachments
/// read the bit (0x0008aeb0) and are on only while it is set
/// (0x001102d5).
///
/// Halo 2 (0x000baaa4..0x000baaf9): a function with a turn-off name, once
/// active, evaluates the name through the object's type handlers alone
/// (0x00108d90), not its functions block, and is 0 and inactive unless the
/// handler answers it active. An export name such as `a_out` no handler
/// knows, so a function that turns off with one is always 0: the Ghost's
/// and the Warthog's engine loops never played.
///
/// So function `i` must be one whose active bit a handler's active flag
/// is: "one" scaled by a unit or weapon input (the unit handler
/// 0x000c6b90 answers every name it knows active when its value, clamped
/// to 0 to 1, is above 0, at 0x000c6c80; the weapon handler 0x000ff5f0
/// likewise at 0x000ffc28), with nothing past the bounds, a lower bound
/// of 0, and no turn-off of its own. Halo 1's bit is then the input above
/// 1e-4, Halo 2's the input above 0: they differ only for an input in
/// (0, 1e-4].
/// Anything else is `Err` with the reason.
pub fn turn_off_import(
    functions: &[h1::Function],
    i: usize,
    inputs: &h1::FunctionInputs,
) -> Result<String, String> {
    let g = functions.get(i).filter(|_| i < 4).ok_or_else(|| "Halo 1 holds no such output".to_string())?;
    if g.turn_off_with != -1 {
        return Err(format!("which itself turns off with function {}", g.turn_off_with));
    }
    if g.flags & 4 != 0 {
        // Always active: the switch never turns anything off.
        return Ok(String::new());
    }
    let plain = g.function == 0
        && !g.wobble
        && g.flags & 3 == 0
        && g.square_threshold == 0.0
        && g.step_count <= 1
        && g.sawtooth_count <= 1
        && g.add == 0
        && g.scale_result_by == 0
        && g.map_to == 0
        && (g.result_scale <= 0.0 || g.result_scale == 1.0)
        && matches!(g.bounds_mode, 0 | 1)
        && g.bounds[0] == 0.0
        && g.bounds[1] > 0.0;
    if !plain {
        return Err("its active bit is not its input's: only \"one\" scaled by an input, bounded from 0, is carried".into());
    }
    let slot = match g.scale_function_by {
        k @ 1..=4 => usize::from(k - 1),
        k => return Err(format!("it is scaled by {k}, not an input")),
    };
    // `one` is no handler's name (0x000baba9 answers it before the
    // handlers), so as a turn-off it would always be off.
    let name = match input_source(inputs, slot) {
        ("unit", n) => unit_import(n),
        ("weapon", n) => weapon_import(n).filter(|&name| name != "one"),
        (kind, n) => {
            return Err(format!(
                "its input is {kind} source {n}: only the unit and weapon handlers' active flags are proven to be their values above 0"
            ));
        }
    };
    name.map(str::to_string).ok_or_else(|| {
        let (kind, n) = input_source(inputs, slot);
        format!("{kind} source {n} has no Halo 2 handler name")
    })
}

/// What of Halo 1's function is past what a blob of one import holds, named
/// with the evaluator's addresses (`0x0008bd9..0x0008c06b`): an added input
/// or output, a scale by one, a sawtooth wrap, or more steps than a wave's
/// two on anything but a wave of time alone (that one is a step chain,
/// [`stepped_wave`]). Scaled by an input, the steps floor the wave times
/// the input, so their edges move with the input; Halo 2 scales by the
/// import after the blob (`0x000baa27`).
fn shape_past_a_wave(f: &h1::Function) -> Option<String> {
    if f.add != 0 {
        Some(format!("adds input or output {} (H1 0x8bf29)", f.add))
    } else if f.scale_result_by != 0 {
        Some(format!("scales its result by input or output {} (H1 0x8bf6b)", f.scale_result_by))
    } else if f.sawtooth_count > 1 {
        Some(format!(
            "a sawtooth of {} wraps the value by 1 / {} (H1 0x8bf03, 0x180ada), which no Halo 2 blob does",
            f.sawtooth_count,
            f.sawtooth_count - 1
        ))
    } else if f.step_count > 2 && !(f.scale_function_by == 0 && (2..=11).contains(&f.function)) {
        Some(format!(
            "{} steps floor the value to multiples of {} (H1 0x8bed2), which no Halo 2 blob does",
            f.step_count, f.step_scale
        ))
    } else {
        None
    }
}

/// The value Halo 1's function `f` holds every tick, when nothing varies
/// it: the evaluator (`0x0008bdb9..0x0008c06b`) run on constants. `prior`
/// is the value of each earlier output that is one. A function of time
/// (any wave), of an input Halo 2 reads for real, or of an output that
/// isn't constant is `Err` with which. The sawtooth wrap and the map-to
/// tables are folded at 0 and 1 only (a wrap of 0 is 0, and a table maps 0
/// to 0 and 1 to 1, `0x00173c10`); any other value is named.
fn folded(f: &h1::Function, inputs: &h1::FunctionInputs, prior: &[Option<f32>]) -> Result<f32, String> {
    let slot = |s: u16| -> Result<f32, String> {
        match s {
            1..=4 => match input_import(inputs, usize::from(s - 1)) {
                Some("zero") => Ok(0.0),
                _ => Err(format!("input {s} is read for real")),
            },
            5..=8 => prior
                .get(usize::from(s - 5))
                .copied()
                .flatten()
                .ok_or_else(|| format!("output {} is not constant", s - 4)),
            _ => Err(format!("input or output {s} is no Halo 1 one")),
        }
    };
    if f.function != 0 {
        return Err(format!("function {} varies", f.function));
    }
    if f.wobble || f.turn_off_with != -1 || f.flags & 2 != 0 {
        return Err("a wobble, a switch or an accumulator".into());
    }
    let mut x = 1.0f32;
    if f.scale_function_by != 0 {
        x *= slot(f.scale_function_by)?;
    }
    if f.flags & 1 != 0 {
        x = 1.0 - x;
    }
    if f.square_threshold != 0.0 {
        x = if x > f.square_threshold { 1.0 } else { 0.0 };
    }
    if f.step_count > 1 {
        x = (f64::from(f.step_count) * f64::from(x)).floor() as f32 * f.step_scale;
    }
    if f.sawtooth_count > 1 && x != 0.0 {
        return Err(format!("a sawtooth wrap of {x}"));
    }
    if f.add != 0 {
        x += slot(f.add)?;
        if x > 1.0 {
            x = 1.0;
        }
    }
    if f.scale_result_by != 0 {
        x *= slot(f.scale_result_by)?;
    }
    // 0x00173e10: the value is clipped to 0 to 1, then mapped.
    x = x.clamp(0.0, 1.0);
    if f.map_to != 0 && x != 0.0 && x != 1.0 {
        return Err(format!("map-to {} of {x}", f.map_to));
    }
    if f.result_scale > 0.0 {
        x *= f.result_scale;
    }
    let [lo, hi] = f.bounds;
    if ![lo, hi, x, f.step_scale].into_iter().all(f32::is_finite) {
        return Err("non-finite function bounds, scale or value".into());
    }
    // 0x0008bfc8..0x0008c04c: 0x1f0b08 is 1e-4 as an f32.
    // Bit-exact with the retail f32 the comment names.
    #[allow(clippy::excessive_precision)]
    const EDGE: f32 = 9.999_999_7e-5;
    match f.bounds_mode {
        2 => Ok(((f64::from(hi) - f64::from(lo)) * f64::from(x) + f64::from(lo)) as f32),
        mode @ (0 | 1) => {
            if !(lo + EDGE < x) {
                x = lo;
            }
            if !(x <= hi) {
                x = hi;
            }
            if mode == 1 {
                if hi <= lo {
                    return Err(format!("bounds {lo} to {hi}"));
                }
                x = (x - lo) * (1.0 / (hi - lo));
            }
            Ok(x)
        }
        mode => Err(format!("bounds mode {mode}")),
    }
}

/// A function that holds `value` every tick, as Halo 2's: the identity of
/// `zero` (0), mapped onto a range that is the one value.
fn constant(f: &h1::Function, value: f32, k: usize) -> FunctionSpec {
    FunctionSpec {
        flags: f.flags & 0b100,
        import: "zero".into(),
        export: OUTPUT_NAMES[k].into(),
        turn_off_with: String::new(),
        data: Function {
            kind: FunctionType::Identity,
            flags: 0,
            sub_types: [0; 2],
            range: [value, value],
            unknown_0c: [0; 8],
            payload: Vec::new(),
        }
        .to_bytes(),
        ..Default::default()
    }
}

/// Halo 1's function as a Halo 2 one, its export still empty.
fn one(f: &h1::Function, inputs: &h1::FunctionInputs) -> Result<FunctionSpec, String> {
    if let Some(shape) = shape_past_a_wave(f) {
        return Err(format!("a shape past a wave scaled by an input: {shape}"));
    }
    if let k @ 1..=4 = f.scale_function_by
        && reads_vehicle(inputs, usize::from(k - 1))
    {
        let (_, source) = input_source(inputs, usize::from(k - 1));
        return Err(format!(
            "input {k} is vehicle source {source}, Halo 1's own number (H1 0x35a70), which no Halo 2 import computes"
        ));
    }
    let import = match f.scale_function_by {
        0 => "one",
        k @ 1..=4 => {
            let slot = usize::from(k - 1);
            input_import(inputs, slot).ok_or_else(|| {
                let (kind, source) = input_source(inputs, slot);
                format!("input {k} ({kind} source {source}) has no Halo 2 import")
            })?
        }
        k => return Err(format!("scaled by output {}", k - 4)),
    };
    if f.step_count > 1 && !(2..=11).contains(&f.function) {
        return Err(format!("{} steps on function {}: only a wave's two steps are converted", f.step_count, f.function));
    }
    if f.step_count > 2 {
        // `shape_past_a_wave` let only a wave of time alone through.
        return stepped_wave(f);
    }
    let data = match (f.function, f.map_to) {
        (0, 0) => bounded(f)?,
        // The Sentinel's shield glow source: H1 0x8bf9e selects table
        // 2 (0x173c65, pow(x, 0.25)); H2 transition 2 uses the same curve.
        (0, 2)
            if f.bounds_mode == 0
                && f.bounds == [0.0, 1.0]
                && f.square_threshold == 0.0
                && (f.result_scale <= 0.0 || f.result_scale == 1.0) => Function {
            kind: FunctionType::Transition,
            flags: 0,
            sub_types: [2; 2],
            range: [0.0, 1.0],
            unknown_0c: [0; 8],
            payload: [0.0f32, 1.0, 0.0, 1.0].into_iter().flat_map(f32::to_le_bytes).collect(),
        }.to_bytes(),
        (0, mode) => return Err(format!("unsupported map-to {mode} with bounds {:?}", f.bounds)),
        (1, _) => return Err("function 1 (zero) is not converted".into()),
        (2..=11, _) => periodic(f, import != "one")?,
        (k, _) => return Err(format!("function {k} is no Halo 1 function kind")),
    };
    Ok(FunctionSpec {
        flags: f.flags & 0b101,
        import: import.into(),
        export: String::new(),
        turn_off_with: String::new(),
        data,
        ..Default::default()
    })
}

/// Names `s`'s step links after its export and chains each one's
/// `scale_by` to the next ([`stepped_wave`]).
fn name_links(s: &mut FunctionSpec) {
    let names: Vec<String> = (1..=s.links.len()).map(|i| step_link_name(&s.export, i)).collect();
    if let Some(first) = names.first() {
        s.scale_by = first.clone();
    }
    for (i, link) in s.links.iter_mut().enumerate() {
        link.export = names[i].clone();
        link.scale_by = names.get(i + 1).cloned().unwrap_or_default();
    }
}

/// The most exports one step chain holds, the output's own included.
/// Each link is one nested `0xbab40` call (`0x000baa37`); the native
/// evaluator declines past 16 (`MAX_DEPTH`, crates/engine/sim-objects/src/functions/evaluator.rs), and
/// an attachment or colour asking for the output is one more.
pub const MAX_STEP_CHAIN: usize = 12;

/// Halo 1's wave of time of three or more steps, not scaled by an input
/// (a10's command display: a slide of period 2 s in eleven steps of 0.1),
/// as a chain of Halo 2 exports whose product is Halo 1's value.
///
/// Halo 1 (`0x8bed2..0x8beff`): `x = floor(steps * w) * step_scale` of
/// the wave `w` (the floor on the x87, exact for an f32 `w`), then
/// clipped by the bounds. So the output is a staircase of `w`: level
/// `V_j` from the first `w` with `steps * w >= j`. Halo 2 (`0x000ba8c0`):
/// a periodic export's value is its blob on game time, times its import,
/// times the value of the export its `scale_by` (`+0x1c`) names, clamped
/// to 0..1. One blob holds one step: a periodic set whose ramp rises
/// from at most 0 to at least 1 between `w`'s two neighbouring floats
/// at the edge ([`step_set`]), mapped onto `[a, 1]`. Link `r`, at the
/// `r`-th level change, is `a_r` below its edge and 1 from it; the chain
/// multiplies them innermost first, so below the `r`-th edge and from
/// the `(r-1)`-th it reads `a_r * a_(r+1) * ...`, each `a` picked so the
/// f32 products are Halo 1's levels exactly ([`chain_factors`]).
///
/// Only clip to 0 to 1 with no result scale is converted, and the top
/// level must be 1 (a link's high end); anything else is a named refusal.
pub fn stepped_wave(f: &h1::Function) -> Result<FunctionSpec, String> {
    let n = f.step_count;
    let gain = if f.result_scale > 0.0 { f.result_scale } else { 1.0 };
    if f.bounds_mode != 0 || f.bounds != [0.0, 1.0] || gain != 1.0 {
        return Err(format!(
            "{n} steps with bounds mode {} {:?} and scale {gain}: only clip to 0 to 1 is converted",
            f.bounds_mode, f.bounds
        ));
    }
    if !(f.step_scale.is_finite() && f.step_scale > 0.0) {
        return Err(format!("{n} steps with step scale {}", f.step_scale));
    }
    // The levels, clipped as `0x0008bfc8..0x0008c04c` clips to 0 to 1.
    // Bit-exact with the retail f32 the comment names.
    #[allow(clippy::excessive_precision)]
    const EDGE: f32 = 9.999_999_7e-5;
    let level = |j: i16| {
        let x = f32::from(j) * f.step_scale;
        if !(EDGE < x) {
            0.0
        } else if !(x <= 1.0) {
            1.0
        } else {
            x
        }
    };
    // Each level change: the first wave value reaching it, and the level.
    let mut edges = Vec::new();
    let mut levels = vec![level(0)];
    for j in 1..=n {
        let v = level(j);
        if v != *levels.last().expect("level 0") {
            edges.push(step_edge(n, j));
            levels.push(v);
        }
    }
    if levels.windows(2).any(|w| w[1] < w[0]) {
        return Err(format!("{n} steps of {} fall", f.step_scale));
    }
    if levels.last() != Some(&1.0) {
        return Err(format!("{n} steps of {} top out at {:?}, not 1", f.step_scale, levels.last()));
    }
    if edges.is_empty() {
        return Err(format!("{n} steps of {} never change the value", f.step_scale));
    }
    if edges.len() > MAX_STEP_CHAIN {
        return Err(format!(
            "{n} steps need a chain of {} exports, past {MAX_STEP_CHAIN}",
            edges.len()
        ));
    }
    let factors = chain_factors(&levels)?;
    // The wave as `periodic` writes it, unstepped; each link swaps its set.
    let plain = h1::Function { step_count: 0, step_scale: 0.0, ..f.clone() };
    let base = Function::parse(&periodic(&plain, false)?).map_err(|e| e.to_string())?;
    let mut specs = edges
        .iter()
        .zip(&factors)
        .map(|(&edge, &a)| -> Result<FunctionSpec, String> {
            let (min, max) = step_set(edge)?;
            let set = [frequency(f.period), 0.0, min, max];
            Ok(FunctionSpec {
                flags: f.flags & 0b100,
                import: "one".into(),
                data: Function {
                    range: [a, 1.0],
                    payload: set.into_iter().chain(set).flat_map(f32::to_le_bytes).collect(),
                    ..base.clone()
                }
                .to_bytes(),
                ..Default::default()
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut outer = specs.remove(0);
    outer.flags = f.flags & 0b101;
    outer.links = specs;
    Ok(outer)
}

/// The first f32 wave value `w` with `steps * w >= j`, as Halo 1's floor
/// compares it (the product exact in f64).
pub(crate) fn step_edge(steps: i16, j: i16) -> f32 {
    let reaches = |w: f32| f64::from(steps) * f64::from(w) >= f64::from(j);
    let mut w = (f64::from(j) / f64::from(steps)) as f32;
    while !reaches(w) {
        w = w.next_up();
    }
    while reaches(w.next_down()) {
        w = w.next_down();
    }
    w
}

/// A periodic set's minimum and maximum whose value,
/// `(max - min) * w + min` in f32 (`tags::effects::function`, the
/// periodic arm), is at most 0 for every `w` below `edge` and at least 1
/// from `edge` up, so the blob's 0..1 clamp reads 0 or 1. `max - min`
/// is a power of two `d`, so `d * w` is exact; `min` is `-d` times the
/// float below `edge`.
pub fn step_set(edge: f32) -> Result<(f32, f32), String> {
    let below = edge.next_down();
    for s in 0..=100 {
        let d = 2f32.powi(s);
        let min = -(d * below);
        let max = min + d;
        if max - min == d && d * below + min <= 0.0 && d * edge + min >= 1.0 {
            return Ok((min, max));
        }
    }
    Err(format!("no periodic set steps at a wave value of {edge}"))
}

/// The low end `a_r` of each link's range, outermost first, so the chain's
/// products, `a_r * (a_(r+1) * (... * a_m))` in f32 innermost first, are
/// `levels[r-1]` exactly (`levels` rising, the last 1).
pub(crate) fn chain_factors(levels: &[f32]) -> Result<Vec<f32>, String> {
    let m = levels.len() - 1;
    let mut factors = vec![0.0f32; m];
    // The product of the links inside link r, below all their edges.
    let mut inner = 1.0f32;
    for r in (0..m).rev() {
        let want = levels[r];
        let mut a = want / inner;
        for _ in 0..64 {
            let got = a * inner;
            if got == want {
                break;
            }
            a = if got < want { a.next_up() } else { a.next_down() };
        }
        if a * inner != want || !(0.0..=1.0).contains(&a) {
            return Err(format!("no factor makes the level {want} from {inner}"));
        }
        // Halo 2 maps the blob's 1 onto the range as `(1 - a) * 1 + a`
        // (`0x0013bb90`): 1 exactly, or the link would not pass the rest.
        if (1.0 - a) + a != 1.0 {
            return Err(format!("the range from {a} to 1 does not map 1 to 1"));
        }
        factors[r] = a;
        inner = want;
    }
    Ok(factors)
}

/// Halo 1's periodic functions of the kinds whose tables Halo 2 shares
/// ([`HALO2_WAVES`]: cosine, diagonal wave, slide, noise, wander) as a
/// Halo 2 periodic blob, wave `kind` in both sets
/// (`tags::effects::function::Tables`, `0x00468d48`). The variable period
/// forms and spark differ and are carried ([`carry`]).
///
/// Halo 2's export evaluator (`0x000ba8c0`) feeds a periodic blob
/// elapsed game seconds as its argument (`0x000ba9cb`) and 1.0 as its
/// range input, then multiplies the result, mapped onto the header's
/// range, by the import (`0x000baa27`). So set 0 is the wave at
/// [`frequency`] (`0.7 / period`, Halo 1's phase rate) with Halo 1's
/// scale and bounds, and the import carries
/// Halo 1's scale by an input. Halo 1 bounds the product, Halo 2 scales
/// after the bounds: the two agree when the bounds start at 0 and the
/// scaled wave never clips, and anything else is refused by name.
fn periodic(f: &h1::Function, scaled: bool) -> Result<Vec<u8>, String> {
    let kind = f.function;
    if !HALO2_WAVES.contains(&kind) {
        return Err(format!(
            "function {kind}: Halo 1's wave {kind} (0x00174090) is not Halo 2's (0x00468d48)"
        ));
    }
    if !(f.period.is_finite() && f.period > 0.0) {
        return Err(format!("function {kind} with period {}", f.period));
    }
    if f.scale_period_by != 0 {
        return Err(format!(
            "function {kind} with its period scaled by source {}: Halo 2's time input has no period scale (0xba9cb)",
            f.scale_period_by
        ));
    }
    if f.wobble {
        return Err(format!("function {kind} with a wobble (H1 +0xe..+0x18): no Halo 2 periodic field holds it"));
    }
    if f.flags & 1 != 0 {
        return Err(format!("inverted function {kind}: Halo 2's time path skips the invert (0xba95e)"));
    }
    if f.map_to != 0 || f.square_threshold != 0.0 {
        return Err(format!(
            "function {kind} with map-to {} and threshold {}",
            f.map_to, f.square_threshold
        ));
    }
    let mode = f.bounds_mode;
    let [lo, hi] = f.bounds;
    let gain = if f.result_scale > 0.0 { f.result_scale } else { 1.0 };
    if ![lo, hi, f.result_scale].into_iter().all(f32::is_finite) {
        return Err("non-finite function bounds or scale".into());
    }
    if hi <= lo {
        return Err(format!("bounds {lo} to {hi}"));
    }
    if scaled && !(lo == 0.0 && (mode == 2 || gain <= hi)) {
        return Err(format!(
            "function {kind} scaled by an input with bounds mode {mode} {lo} to {hi} and scale {gain}: \
             Halo 2 scales by the import after the bounds (0xbaa27)"
        ));
    }
    // The blob's set is clamped to [0, 1] and then mapped onto the range
    // ([`Function::evaluate`]): clip to [lo, hi], clip and normalise, or
    // scale to fit, of the wave times Halo 1's scale.
    let (min, max, range) = match mode {
        0 => (-lo / (hi - lo), (gain - lo) / (hi - lo), [lo, hi]),
        1 => (-lo / (hi - lo), (gain - lo) / (hi - lo), [0.0, 1.0]),
        2 => (0.0, 1.0, [lo, lo + (hi - lo) * gain]),
        m => return Err(format!("bounds mode {m}")),
    };
    let (min, max) = if f.step_count > 1 { two_steps(f, scaled)? } else { (min, max) };
    let set = [frequency(f.period), 0.0, min, max];
    Ok(Function {
        kind: FunctionType::Periodic,
        flags: 0,
        sub_types: [kind as u8; 2],
        range,
        unknown_0c: [0; 8],
        payload: set.into_iter().chain(set).flat_map(f32::to_le_bytes).collect(),
    }
    .to_bytes())
}

/// The wave set (`min`, `max`) of a periodic blob whose result is Halo
/// 1's two-step wave: the output is `floor(2 * wave) * step_scale`, then
/// scaled and bounded (H1 `0x8bed2..0x8beff`; `0x00019e7b` is a floor,
/// its x87 control word `0x173f` rounding down). With the retail
/// function's step scale of 1 and bounds 0 to 1 (mode 0, no result
/// scale), that is 0 below a wave value of one half and 1 from one half
/// up (the peak's 2 clips to 1). Halo 2's periodic maps the wave `w`
/// to `(max - min) * w + min` and clamps to 0 to 1, a ramp; this one
/// rises by 2 over one ulp of `w` below 0.5 (`2^-25`), so it reads 0
/// there, and is 1 from 0.5 up. `min` and `max` are exact in f32; their
/// difference, 2^26 + 2, rounds to 2^26.
///
/// Two steps scaled by an input (the threshold would move with it), any
/// other step scale, or other bounds are named refusals.
fn two_steps(f: &h1::Function, scaled: bool) -> Result<(f32, f32), String> {
    let gain = if f.result_scale > 0.0 { f.result_scale } else { 1.0 };
    if f.step_count != 2 {
        return Err(format!("{} steps on a wave: only two are converted", f.step_count));
    }
    if scaled {
        return Err("two steps on a wave scaled by an input: the threshold moves with the input (H1 0x8bdf3)".into());
    }
    if f.step_scale != 1.0 {
        return Err(format!("two steps with step scale {}", f.step_scale));
    }
    if f.bounds_mode != 0 || f.bounds != [0.0, 1.0] || gain != 1.0 {
        return Err(format!(
            "two steps with bounds mode {} {:?} and scale {gain}: only clip to 0 to 1 is converted",
            f.bounds_mode, f.bounds
        ));
    }
    const TWO_POW_25: f32 = 33_554_432.0;
    Ok((-TWO_POW_25 + 2.0, TWO_POW_25 + 4.0))
}

/// Halo 1's bounds as a function blob whose result, mapped onto its
/// range, is Halo 1's: clip to `[lo, hi]`, clip and normalise to `[0,
/// 1]`, or scale `[0, 1]` to fit `[lo, hi]`. The blob's result is
/// clamped to `[0, 1]` before the range ([`Function::evaluate`]).
fn bounded(source: &h1::Function) -> Result<Vec<u8>, String> {
    let mode = source.bounds_mode;
    let [lo, hi] = source.bounds;
    let gain = if source.result_scale > 0.0 { source.result_scale } else { 1.0 };
    if ![lo, hi, source.square_threshold, source.result_scale]
        .into_iter()
        .all(f32::is_finite)
    {
        return Err("non-finite function bounds, threshold or scale".into());
    }
    if hi <= lo {
        return Err(format!("bounds {lo} to {hi}"));
    }
    let identity = |range| Function {
        kind: FunctionType::Identity,
        flags: 0,
        sub_types: [0; 2],
        range,
        unknown_0c: [0; 8],
        payload: Vec::new(),
    };
    // H1 0x8bea4: a nonzero threshold is a strict greater-than comparison.
    // 0x8bfad then applies a positive scale before bounds. One input ULP
    // spans the step exactly for the f32 power value evaluated by H2.
    let threshold = source.square_threshold;
    if threshold != 0.0 {
        let bounded_value = |x: f32| match mode {
            0 => Ok(x.clamp(lo, hi)),
            1 => Ok(((x - lo) / (hi - lo)).clamp(0.0, 1.0)),
            2 => Ok(lo + (hi - lo) * x),
            _ => Err(format!("bounds mode {mode}")),
        };
        let mut keys = [0.0f32; 40];
        keys[9] = threshold;
        keys[13] = (threshold.next_up() - threshold).recip();
        keys[17] = 1.0;
        return Ok(Function {
            kind: FunctionType::LinearKey,
            payload: keys.into_iter().flat_map(f32::to_le_bytes).collect(),
            ..identity([bounded_value(0.0)?, bounded_value(gain)?])
        }.to_bytes());
    }
    let linear = |range, a: f32, b: f32| {
        let mut payload = vec![0u8; 8 * 6];
        payload[16..20].copy_from_slice(&a.to_le_bytes());
        payload[20..24].copy_from_slice(&b.to_le_bytes());
        Function {
            kind: FunctionType::Linear,
            payload,
            ..identity(range)
        }
    };
    let f = match mode {
        0 if lo == 0.0 && hi == 1.0 && gain == 1.0 => identity([0.0, 1.0]),
        0 => linear([lo, hi], gain / (hi - lo), -lo / (hi - lo)),
        1 => linear([0.0, 1.0], gain / (hi - lo), -lo / (hi - lo)),
        2 => identity([lo, lo + (hi - lo) * gain]),
        m => return Err(format!("bounds mode {m}")),
    };
    Ok(f.to_bytes())
}

/// An attachment's scale: empty for index 0 (none), else the export of
/// Halo 1's output `index` (1 to 4). An output with no converted function
/// is an error with the function's reason: Halo 1 scales the attachment by
/// that output, while an empty Halo 2 scale leaves it at one.
pub fn primary_scale(index: u16, converted: &[Result<FunctionSpec, String>]) -> Result<String, String> {
    let Some(k) = usize::from(index).checked_sub(1) else {
        return Ok(String::new());
    };
    match converted.get(k) {
        Some(Ok(s)) => Ok(s.export.clone()),
        Some(Err(why)) => Err(format!("output {index}'s function did not convert: {why}")),
        None => Err(format!("output {index} has no function")),
    }
}
