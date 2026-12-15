//! The map's object-function library: the Rust evaluator
//! `sim_objects::functions::evaluator` over Rust-owned data (decoded
//! definitions, copied tables, image constants), built at its first use
//! after a map load and cleared at the next ([`reset`]).
//!
//! `bab40` itself is a typed entry (`sim_bridge::sim_function_values`, the
//! kernel `sim_objects::functions::values::value`). The library answers
//! what has no guest call to make:
//!
//! - [`native_export`]: an export a registered game evaluates
//!   (`sim_objects::functions::native`, flag bit 31), which the typed
//!   `bab40` hands here in place of `ba8c0`;
//! - [`tick`]: the objects whose native exports step every tick, at the
//!   tick's close;
//! - [`function_value`] and [`function_answer`]: the native render's reads,
//!   which have no guest memory to call into.

use super::{OBJECTS, ONE, TAGS, TYPES, ZERO, base, biped, device, machine, projectile, unit, value, vehicle, weapon};
use crate::function_eval::constant::{
    BYTE, SHAPE_BIAS, SHAPE_SCALE, SHAPES, WAVE_SCALE, WAVES, WRAP_HIGH, WRAP_LOW,
};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use ::sim_objects::functions::curve::Image;
use ::sim_objects::functions::evaluator::levels::{ComponentNames, WeaponNames};
use ::sim_objects::functions::evaluator::types::{LevelNames, UnitNames, VehicleConstants};
use ::sim_objects::functions::evaluator::{
    BaseNames, Constants, Decline, Emblem, Env, Globals, Hash, Library, Memory, Tables,
};
use std::sync::Mutex;

/// The scenario pointer `bc970` reads (`[scenario + 0x10]`), and the f32s
/// it scales the emblem's indices by and answers a clear flag with.
const SCENARIO: u32 = 0x004e_0350;
const EMBLEM_FOREGROUND_SCALE: u32 = 0x0045_de4c;
const EMBLEM_BACKGROUND_SCALE: u32 = 0x0045_de50;
const EMBLEM_CLEAR: u32 = 0x0045_dbcc;

/// The map's Rust-owned data: built at the first call after a map load.
/// `None` inside: not built yet. `Some(None)`: the image would not read.
static LIBRARY: Mutex<Option<Option<Library>>> = Mutex::new(None);

/// Forget the map: the decoded definitions, the native exports' states and
/// the objects that step every tick. Called at map load.
pub fn reset() {
    *LIBRARY.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// What the lighting callback `0x000be8b0` hands a shader's animated
/// property: `bab40(handle, name)`'s value, or 0 when it answers false
/// (`0x000be8c4`..`0x000be8cb`). `None` where the evaluator declines or the
/// map's library does not load. `m` reads the guest image and the object
/// tables; `env` is the float state the caller runs under.
pub fn function_value(m: &impl Memory, env: Env, handle: u32, name: u32) -> Option<f32> {
    function_answer(m, env, handle, name).ok()
}

/// [`function_value`] with the reason it declines: [`Decline::name`], or
/// `library` when the map's constants do not load.
pub fn function_answer(m: &impl Memory, env: Env, handle: u32, name: u32) -> Result<f32, &'static str> {
    let mut library = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    let library = library.get_or_insert_with(|| load(m)).as_mut().ok_or("library")?;
    // The scripted override too (`bab40` asks `0x0010aac0` first): the
    // native draws read the value the script variable table gives.
    let answer = library.value_scripted(m, env, handle, name).map_err(Decline::name)?;
    Ok(if answer.al != 0 { f32::from_bits(answer.value) } else { 0.0 })
}

/// The float state the game's code runs under, as the tick's close and
/// the typed `bab40` evaluate in it.
const GAME_ENV: Env = Env { mxcsr: 0x1fa0, x87_control: 0x027f, x87_ready: true };

/// Guest memory as the evaluator reads it.
struct Read<'a>(&'a dyn GuestMemory);

impl Memory for Read<'_> {
    fn u32(&self, at: u32) -> Option<u32> {
        self.0.u32(at).ok()
    }
    fn u16(&self, at: u32) -> Option<u16> {
        self.0.u16(at).ok()
    }
    fn u8(&self, at: u32) -> Option<u8> {
        self.0.u8(at).ok()
    }
}

/// Export `index` of the definition at `definition`, evaluated on `handle`
/// (body `body`) by the registered game that claimed it
/// (`Library::native_export`): `bab40`'s value and `al` for it.
/// `Ok(None)` when no game claimed it (or none is registered): `ba8c0`
/// answers it. `Err` names why the library declined: [`Decline::name`],
/// or `library` when the map's constants do not load.
pub fn native_export(
    m: &dyn GuestMemory,
    handle: u32,
    body: u32,
    definition: u32,
    index: u32,
) -> Result<Option<(u32, u8)>, &'static str> {
    if ::sim_objects::functions::native::registered().is_empty() {
        return Ok(None);
    }
    let m = Read(m);
    let mut library = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    let library = library.get_or_insert_with(|| load(&m)).as_mut().ok_or("library")?;
    library.native_export(&m, GAME_ENV, handle, body, definition, index).map_err(Decline::name)
}

/// Once a tick, at the tick's close (`sim_bridge::tick::WorldSeam`): the
/// objects whose native exports step every tick (`Library::tick`, Halo 1's
/// accumulators). Nothing before the map's first function value builds the
/// library, and nothing when no object asks. Returns the objects evaluated.
pub fn tick(m: &dyn GuestMemory) -> usize {
    let mut library = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    match library.as_mut() {
        Some(Some(library)) => library.tick(&Read(m), GAME_ENV),
        _ => 0,
    }
}

/// The map's library: the image constants (string IDs and hash
/// parameters from the instructions that carry them) and the tables.
fn load(m: &impl Memory) -> Option<Library> {
    let w = |at: u32| m.u32(at);
    let names = BaseNames {
        random: w(base::NAME_RANDOM)?,
        bcad0: w(base::NAME_BCAD0)?,
        facing: w(base::NAME_FACING)?,
        one: w(base::NAME_ONE)?,
        zero: w(base::NAME_ZERO)?,
        flag: w(base::NAME_FLAG)?,
        variant: w(base::NAME_VARIANT)?,
        bcbb0: w(base::NAME_BCBB0)?,
        bca70: w(base::NAME_BCA70)?,
        body_ec: w(base::NAME_BODY_EC)?,
        one_b: w(base::NAME_ONE_B)?,
        bcb10_delta: w(base::DELTA_BCB10)?,
        component: w(base::NAME_COMPONENT)?,
        body_f0: w(base::NAME_BODY_F0)?,
        f0_less_one: w(base::NAME_F0_LESS_ONE)?,
        c18e0: w(base::NAME_C18E0)?,
        shield_test: w(base::NAME_SHIELD_TEST)?,
        one_c: w(base::NAME_ONE_C)?,
        body_f8: w(base::NAME_BODY_F8)?,
        body_f4: w(base::NAME_BODY_F4)?,
        component_lo: w(base::COMPONENT_LO)?,
        component_hi: w(base::COMPONENT_HI)?,
        world_78: w(base::NAME_WORLD_78)?,
        component_b: w(base::NAME_COMPONENT_B)?,
        world_70_delta: w(base::DELTA_WORLD_70)?,
        world_7c: w(base::NAME_WORLD_7C)?,
        component_lo_b: w(base::COMPONENT_LO_B)?,
        component_hi_b: w(base::COMPONENT_HI_B)?,
    };
    let constants = Constants {
        globals: Globals {
            objects: OBJECTS,
            tags: TAGS,
            types: TYPES,
            world: base::WORLD,
            game: base::GAME,
            game_time: value::GAME_TIME,
            base_import: points::BASE_OBJECT_IMPORT.base,
            weapon_import: weapon::ENTRY,
            machine_import: machine::ENTRY,
            components: machine::COMPONENTS,
            unit_import: unit::ENTRY,
            biped_import: biped::ENTRY,
            vehicle_import: vehicle::ENTRY,
            projectile_import: projectile::ENTRY,
            device_import: device::ENTRY,
            scenario: SCENARIO,
        },
        one: w(ONE)?,
        zero: w(ZERO)?,
        name_one: w(value::NAME_ONE)?,
        name_zero: w(value::NAME_ZERO)?,
        time_hash: Hash {
            mul: w(value::HASH_MUL)?,
            add: w(value::HASH_ADD)?,
        },
        time_scale: w(value::HASH_SCALE)?,
        random_hash: Hash {
            mul: w(base::HASH_MUL)?,
            add: w(base::HASH_ADD)?,
        },
        random_scale: w(base::RANDOM_SCALE)?,
        base: names,
        weapon: weapon_names(m)?,
        levels: level_names(m)?,
        emblem: Emblem {
            foreground_scale: w(EMBLEM_FOREGROUND_SCALE)?,
            background_scale: w(EMBLEM_BACKGROUND_SCALE)?,
            clear: w(EMBLEM_CLEAR)?,
        },
        component: ComponentNames {
            flag: w(machine::COMPONENT_IMPORT + 2)?,
            step: w(machine::COMPONENT_IMPORT + 0x0f)?,
        },
        curve: Image {
            one: w(ONE)?,
            shape_scale: w(SHAPE_SCALE)?,
            shape_bias: w(SHAPE_BIAS)?,
            wave_scale: w(WAVE_SCALE)?,
            byte: w(BYTE)?,
            wrap_high: w(WRAP_HIGH)?,
            wrap_low: w(WRAP_LOW)?,
            shapes: SHAPES,
            waves: WAVES,
        },
    };
    Some(Library::new(constants, Tables::read(m, SHAPES, WAVES)?))
}

/// The unit, biped, vehicle, projectile and device levels' string IDs and
/// image constants, from the immediates their handlers read them at.
fn level_names(m: &impl Memory) -> Option<LevelNames> {
    let w = |at: u32| m.u32(at);
    let step = |at: u32| m.u8(at).map(|b| b as i8 as i32 as u32);
    let ids = |at: [u32; 5]| -> Option<[u32; 5]> {
        Some([w(at[0])?, w(at[1])?, w(at[2])?, w(at[3])?, w(at[4])?])
    };
    let unit = UnitNames {
        c6bb0: w(unit::NAME_C6BB0)?,
        c6bc5: w(unit::NAME_C6BC5)?,
        c6bcf: w(unit::NAME_C6BCF)?,
        c6bd7: w(unit::NAME_C6BD7)?,
        c6bdf: w(unit::NAME_C6BDF)?,
        c6c2f: w(unit::NAME_C6C2F)?,
        c6c37: w(unit::NAME_C6C37)?,
        c6c3f: w(unit::NAME_C6C3F)?,
        c6cc6: w(unit::NAME_C6CC6)?,
        c6d27: w(unit::NAME_C6D27)?,
        c6d2f: w(unit::NAME_C6D2F)?,
        c6d37: w(unit::NAME_C6D37)?,
        c6d41: w(unit::NAME_C6D41)?,
        c6d4a: w(unit::NAME_C6D4A)?,
        sub_c6cd2: w(unit::SUB_C6CD2)?,
        sub_c6cd9: w(unit::SUB_C6CD9)?,
        weapon_c6d52: w(unit::WEAPON_NAME_C6D52)?,
        weapon_c6d9a: w(unit::WEAPON_NAME_C6D9A)?,
        kind_d1444: w(unit::KIND_D1444)?,
        kind_d145f: w(unit::KIND_D145F)?,
    };
    use vehicle::*;
    let vehicle_names = [
        NAME_F6D4F, NAME_F6D64, NAME_F6D76, NAME_F6D88, NAME_F6D92, NAME_F6D9A, NAME_F6E01,
        NAME_F6E09, NAME_F6E56, NAME_F6EEA, NAME_F6F57, NAME_F6F69, NAME_F708F, NAME_F6F7B,
        NAME_F6F87, NAME_F721A, NAME_F731E, NAME_F73E8, NAME_F73FA, NAME_F740C, NAME_F756A,
        NAME_F761F, NAME_F7732, NAME_F776B, NAME_F780A, NAME_F7821, NAME_F7779, NAME_F77F6,
        NAME_F7787, NAME_F778F,
    ];
    let mut vehicle = [0u32; 30];
    for (out, at) in vehicle.iter_mut().zip(vehicle_names) {
        *out = w(at)?;
    }
    let chain = |first: u32, by: u32| Some([w(first)?, step(by)?]);
    Some(LevelNames {
        unit,
        biped: [w(biped::NAME_DE3EF)?, w(biped::NAME_DE3FA)?, w(biped::NAME_DE402)?],
        projectile: ids([
            projectile::NAME_FBEA4,
            projectile::NAME_FBEB0,
            projectile::NAME_FBEB7,
            projectile::NAME_FBF04,
            projectile::NAME_FBF0B,
        ])?,
        device: [
            w(device::NAME_106DAC)?,
            w(device::NAME_106DC3)?,
            w(device::NAME_106DCA)?,
            w(device::NAME_106DD1)?,
            w(device::NAME_106EC8)?,
            w(device::NAME_106ED3)?,
            w(device::NAME_106EDE)?,
        ],
        device_threshold: w(device::THRESHOLD)?,
        device_epsilon: w(device::EPSILON)?,
        device_groups: device::GROUPS,
        vehicle,
        vehicle_chain: [
            chain(NAME_F6E64, STEP_F6E6C)?,
            chain(NAME_F722C, STEP_F7234)?,
            chain(NAME_F741E, STEP_F7426)?,
            chain(NAME_F7631, STEP_F7639)?,
            chain(NAME_F7814, STEP_F781C)?,
        ],
        vehicle_k: VehicleConstants {
            half: w(K_45DBBC)?,
            speed_scale: w(K_45DC54)?,
            blend_scale: w(K_45DC5C)?,
            floor: w(K_45DC70)?,
            offset: w(K_4407B8)?,
            side_limit: w(PUSH_F75FB)?,
            forward_limit: w(PUSH_F77AE)?,
        },
    })
}

/// `ff5f0`'s string IDs, from the immediates `weapon` reads them at.
fn weapon_names(m: &impl Memory) -> Option<WeaponNames> {
    use weapon::*;
    let w = |at: u32| m.u32(at);
    let step = |at: u32| m.u8(at).map(|b| b as i8 as i32 as u32);
    Some(WeaponNames {
        ff632: w(NAME_FF632)?,
        ff649: w(NAME_FF649)?,
        ff655: w(NAME_FF655)?,
        ff661: w(NAME_FF661)?,
        ff66d: w(NAME_FF66D)?,
        ff7b2: w(NAME_FF7B2)?,
        ff7c4: w(NAME_FF7C4)?,
        ff7ce: w(NAME_FF7CE)?,
        ff7d6: w(NAME_FF7D6)?,
        ff7de: w(NAME_FF7DE)?,
        ff82d: w(NAME_FF82D)?,
        ff835: w(NAME_FF835)?,
        ff8d8: w(NAME_FF8D8)?,
        ff8e2: w(NAME_FF8E2)?,
        ff8ee: w(NAME_FF8EE)?,
        ff8f6: w(NAME_FF8F6)?,
        ff90c: w(NAME_FF90C)?,
        ff918: w(NAME_FF918)?,
        ff9d2: w(NAME_FF9D2)?,
        ffa17: w(NAME_FFA17)?,
        ffa29: w(NAME_FFA29)?,
        ffa31: w(NAME_FFA31)?,
        ffa39: w(NAME_FFA39)?,
        ffa8a: w(NAME_FFA8A)?,
        ffab3: w(NAME_FFAB3)?,
        ffafe: w(NAME_FFAFE)?,
        ffb37: w(NAME_FFB37)?,
        ffb43: w(NAME_FFB43)?,
        ffba4: w(NAME_FFBA4)?,
        ffbff: w(NAME_FFBFF)?,
        step_ffb0a: step(STEP_FFB0A)?,
        step_ffb3f: step(STEP_FFB3F)?,
    })
}

