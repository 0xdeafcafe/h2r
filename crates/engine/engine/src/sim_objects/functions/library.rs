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

use crate::function_eval::constant::{
    BYTE, ONE, SHAPE_BIAS, SHAPE_SCALE, SHAPES, WAVE_SCALE, WAVES, WRAP_HIGH, WRAP_LOW, ZERO,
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

/// The object array global (`[4e0300]`); its data at `+44`.
const OBJECTS: u32 = points::OBJECTS.base;
/// The tag entries global (`[4e3b44]`); 16-byte entries, data at `+8`.
const TAGS: u32 = points::TAG_ENTRIES.base;
/// The type table: 13 descriptor pointers.
const TYPES: u32 = 0x0046_8630;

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
    let names = base_names(&w)?;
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


/// What `bab40` answers for an object's emblem names with no guest: the
/// base level's names and the component callout's constants (`bc970`,
/// `bcfa2`), read from the executable image. A host draws an object's
/// shaders' emblem properties from it (game-render `HostObjects`), as the
/// lighting callback `0x000be8b0` hands them the evaluator's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostEmblem {
    names: BaseNames,
    one: u32,
    emblem: Emblem,
}

/// An object's emblem as its body holds it: the foreground index (`+24`),
/// the background index (`+25`) and the flags (`+26`). A new profile's is
/// all zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BodyEmblem {
    pub foreground: u8,
    pub background: u8,
    pub flags: u8,
}

impl HostEmblem {
    /// The names and constants of the image `read` gives (a virtual
    /// address to its `u32`); `None` where one does not read.
    pub fn read(read: impl Fn(u32) -> Option<u32>) -> Option<Self> {
        Some(Self {
            names: base_names(&read)?,
            one: read(ONE)?,
            emblem: Emblem {
                foreground_scale: read(EMBLEM_FOREGROUND_SCALE)?,
                background_scale: read(EMBLEM_BACKGROUND_SCALE)?,
                clear: read(EMBLEM_CLEAR)?,
            },
        })
    }

    /// The value the lighting callback hands a property reading `name` of
    /// an object whose body holds `emblem`, when `name` is one of the base
    /// level's component names (`classify`'s `Component`); `None` for any
    /// other name. `multiplayer` is the scenario's type (`[scenario +
    /// 0x10]` non-zero): in a solo scenario the callout answers nothing
    /// unless the body's flag bit 3 is set, and the callback reads 0. A
    /// component name the callout does not know answers 0; every value is
    /// clamped to 0..1 (`bcfc0`).
    pub fn answer(&self, name: u32, emblem: BodyEmblem, multiplayer: bool) -> Option<f32> {
        use ::sim_objects::functions::evaluator::{Base, classify};
        if classify(name, &self.names) != Base::Component {
            return None;
        }
        if emblem.flags & 8 == 0 && !multiplayer {
            return Some(0.0);
        }
        let n = &self.names;
        let one = f32::from_bits(self.one);
        let foreground = n.component_lo.wrapping_add(1);
        let flag_one = n.component_lo_b.wrapping_add(1);
        let bit = |bits: u8, set: f32, clear: f32| if emblem.flags & bits != 0 { set } else { clear };
        let clear = f32::from_bits(self.emblem.clear);
        let value = if name == n.component_b {
            bit(1, 0.0, one)
        } else if name == n.component {
            one
        } else if name == foreground {
            f32::from(emblem.foreground) * f32::from_bits(self.emblem.foreground_scale)
        } else if name == foreground.wrapping_add(1) {
            f32::from(emblem.background) * f32::from_bits(self.emblem.background_scale)
        } else if name == flag_one {
            bit(2, one, clear)
        } else if name == flag_one.wrapping_add(1) {
            bit(4, one, clear)
        } else {
            0.0
        };
        Some(if value < 0.0 { 0.0 } else if value > one { one } else { value })
    }
}

/// The base level's names (`bcc20`'s compare tree), from the immediates
/// of the image `w` reads.
fn base_names(w: &impl Fn(u32) -> Option<u32>) -> Option<BaseNames> {
    Some(BaseNames {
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
    })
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


// The globals and the instruction immediates (string IDs, hash
// parameters, f32 constants) each ancestry level's import handler reads,
// by the handler and the instruction that carries them.

mod base {
    /// The `cmp eax, imm32` immediates of the dispatch, by instruction.
    /// `bcc47`: the random name.
    pub(super) const NAME_RANDOM: u32 = 0x000b_cc48;
    /// `bcc66`: the name answered by `bcad0`.
    pub(super) const NAME_BCAD0: u32 = 0x000b_cc67;
    /// `bcc77`: the facing angle.
    pub(super) const NAME_FACING: u32 = 0x000b_cc78;
    /// `bcc84`: a name answering 1.
    pub(super) const NAME_ONE: u32 = 0x000b_cc85;
    /// `bcc8f`: a name answering 0.
    pub(super) const NAME_ZERO: u32 = 0x000b_cc90;
    /// `bcc9a`: body `+10a` bit 2 clear.
    pub(super) const NAME_FLAG: u32 = 0x000b_cc9b;
    /// `bcd12`: the model variant fraction.
    pub(super) const NAME_VARIANT: u32 = 0x000b_cd13;
    /// `bcd19`: the name answered by `bcbb0`.
    pub(super) const NAME_BCBB0: u32 = 0x000b_cd1a;
    /// `bcd20`: the name answered by `bca70`.
    pub(super) const NAME_BCA70: u32 = 0x000b_cd21;
    /// `bcdb2`: body `+ec`.
    pub(super) const NAME_BODY_EC: u32 = 0x000b_cdb3;
    /// `bcdbb` (`sub eax, imm32`): a second name answering 1.
    pub(super) const NAME_ONE_B: u32 = 0x000b_cdbc;
    /// `bcdc6` (`sub eax, imm32`): the delta to the `bcb10` name; one more is
    /// the `bcb60` name.
    pub(super) const DELTA_BCB10: u32 = 0x000b_cdc7;
    /// `bcdfb`: a component name.
    pub(super) const NAME_COMPONENT: u32 = 0x000b_cdfc;
    /// `bce06`: body `+f0`.
    pub(super) const NAME_BODY_F0: u32 = 0x000b_ce07;
    /// `bce54`: body `+f0` minus 1.
    pub(super) const NAME_F0_LESS_ONE: u32 = 0x000b_ce55;
    /// `bce65`: the name answered by `c18e0`.
    pub(super) const NAME_C18E0: u32 = 0x000b_ce66;
    /// `bce76`: the `1588b0` / body `+f0` test.
    pub(super) const NAME_SHIELD_TEST: u32 = 0x000b_ce77;
    /// `bce7d`: a third name answering 1.
    pub(super) const NAME_ONE_C: u32 = 0x000b_ce7e;
    /// `bce84`: body `+f8`.
    pub(super) const NAME_BODY_F8: u32 = 0x000b_ce85;
    /// `bcf03`: body `+f4`.
    pub(super) const NAME_BODY_F4: u32 = 0x000b_cf04;
    /// `bcf0a`, `bcf11`: a component range `(lo, hi]`.
    pub(super) const COMPONENT_LO: u32 = 0x000b_cf0b;
    pub(super) const COMPONENT_HI: u32 = 0x000b_cf12;
    /// `bcf45`: world `+78`.
    pub(super) const NAME_WORLD_78: u32 = 0x000b_cf46;
    /// `bcf50` (`sub edx, imm32`): a component name.
    pub(super) const NAME_COMPONENT_B: u32 = 0x000b_cf52;
    /// `bcf58` (`sub edx, imm32`): the delta to world `+70`; one more is
    /// world `+74`.
    pub(super) const DELTA_WORLD_70: u32 = 0x000b_cf5a;
    /// `bcf89`: world `+7c`.
    pub(super) const NAME_WORLD_7C: u32 = 0x000b_cf8a;
    /// `bcf90`, `bcf97`: a second component range `(lo, hi]`.
    pub(super) const COMPONENT_LO_B: u32 = 0x000b_cf91;
    pub(super) const COMPONENT_HI_B: u32 = 0x000b_cf98;
    /// `bce1e` (`imul ecx, ecx, imm32`) and `bce24` (`add ecx, imm32`): the
    /// random hash.
    pub(super) const HASH_MUL: u32 = 0x000b_ce20;
    pub(super) const HASH_ADD: u32 = 0x000b_ce26;
    /// The world globals pointer.
    pub(super) const WORLD: u32 = 0x004d_e2f4;
    /// The game globals pointer (`+8` the mode).
    pub(super) const GAME: u32 = 0x004e_6948;
    pub(super) const RANDOM_SCALE: u32 = 0x0045_dc50;
}

mod biped {
    pub(super) const ENTRY: u32 = 0x000d_e3b0;
    /// The imm32 of each `cmp esi, imm32` (the instruction address + 2).
    pub(super) const NAME_DE3EF: u32 = 0x000d_e3f1;
    pub(super) const NAME_DE3FA: u32 = 0x000d_e3fc;
    pub(super) const NAME_DE402: u32 = 0x000d_e404;
}

mod device {
    pub(super) const ENTRY: u32 = 0x0010_6d70;
    /// The device groups' array global; data at `+44`, `0xc` bytes each.
    pub(super) const GROUPS: u32 = 0x004e_0328;
    /// Two f32 constants in the image: the compare at `106e1c` and the
    /// small-magnitude floor at `106f1f`/`106f4f`.
    pub(super) const THRESHOLD: u32 = 0x0045_dc84;
    pub(super) const EPSILON: u32 = 0x0045_dbdc;
    /// The imm32 of each `cmp eax, imm32` (the instruction address + 1).
    pub(super) const NAME_106DAC: u32 = 0x0010_6dad;
    pub(super) const NAME_106DC3: u32 = 0x0010_6dc4;
    pub(super) const NAME_106DCA: u32 = 0x0010_6dcb;
    pub(super) const NAME_106DD1: u32 = 0x0010_6dd2;
    pub(super) const NAME_106EC8: u32 = 0x0010_6ec9;
    pub(super) const NAME_106ED3: u32 = 0x0010_6ed4;
    pub(super) const NAME_106EDE: u32 = 0x0010_6edf;
}

mod machine {
    pub(super) const ENTRY: u32 = 0x0011_bd60;
    /// The component array global; data at `+44`, `a0` bytes each.
    pub(super) const COMPONENTS: u32 = 0x0051_e9b8;
    /// The component's import: `(record: esi, name: ecx, value: edx, active:
    /// stack 0) -> al`, `ret 4`.
    pub(super) const COMPONENT_IMPORT: u32 = 0x001d_3550;
}

mod projectile {
    pub(super) const ENTRY: u32 = 0x000f_be70;
    /// The imm32 of each `cmp eax, imm32` (the instruction address + 1).
    pub(super) const NAME_FBEA4: u32 = 0x000f_bea5;
    pub(super) const NAME_FBEB0: u32 = 0x000f_beb1;
    pub(super) const NAME_FBEB7: u32 = 0x000f_beb8;
    pub(super) const NAME_FBF04: u32 = 0x000f_bf05;
    pub(super) const NAME_FBF0B: u32 = 0x000f_bf0c;
}

mod unit {
    pub(super) const ENTRY: u32 = 0x000c_6b90;
    /// `c6b90`'s name compares: the imm32 of each `cmp ecx, imm32` (at the
    /// instruction address + 2), in address order.
    pub(super) const NAME_C6BB0: u32 = 0x000c_6bb2;
    pub(super) const NAME_C6BC5: u32 = 0x000c_6bc7;
    pub(super) const NAME_C6BCF: u32 = 0x000c_6bd1;
    pub(super) const NAME_C6BD7: u32 = 0x000c_6bd9;
    pub(super) const NAME_C6BDF: u32 = 0x000c_6be1;
    pub(super) const NAME_C6C2F: u32 = 0x000c_6c31;
    pub(super) const NAME_C6C37: u32 = 0x000c_6c39;
    pub(super) const NAME_C6C3F: u32 = 0x000c_6c41;
    pub(super) const NAME_C6CC6: u32 = 0x000c_6cc8;
    pub(super) const NAME_C6D27: u32 = 0x000c_6d29;
    pub(super) const NAME_C6D2F: u32 = 0x000c_6d31;
    pub(super) const NAME_C6D37: u32 = 0x000c_6d39;
    pub(super) const NAME_C6D41: u32 = 0x000c_6d43;
    pub(super) const NAME_C6D4A: u32 = 0x000c_6d4c;
    /// The imm32 of `sub eax, imm32` at `c6cd2` and `c6cd9` (the address + 1).
    pub(super) const SUB_C6CD2: u32 = 0x000c_6cd3;
    pub(super) const SUB_C6CD9: u32 = 0x000c_6cda;
    /// The imm32 of `mov esi, imm32` at `c6d52` and `c6d9a` (the address + 1):
    /// the weapon's import names.
    pub(super) const WEAPON_NAME_C6D52: u32 = 0x000c_6d53;
    pub(super) const WEAPON_NAME_C6D9A: u32 = 0x000c_6d9b;
    /// `d1410`'s compares: the imm32 of `cmp eax, imm32` at `d1444` and
    /// `d145f` (the address + 1).
    pub(super) const KIND_D1444: u32 = 0x000d_1445;
    pub(super) const KIND_D145F: u32 = 0x000d_1460;
}

mod value {
    /// Game time: `+4` seconds per tick (f32), `+8` the tick (i32).
    pub(super) const GAME_TIME: u32 = 0x0051_0c54;
    /// The handle hash's scale (f32).
    pub(super) const HASH_SCALE: u32 = 0x0045_dc50;
    /// The imm32 of `cmp edi, imm` for the built-in "one" and "zero" names.
    pub(super) const NAME_ONE: u32 = 0x000b_abab;
    pub(super) const NAME_ZERO: u32 = 0x000b_abb7;
    /// The imm32s of `imul eax, eax, imm` and `add eax, imm`: the handle hash.
    pub(super) const HASH_MUL: u32 = 0x000b_a9e9;
    pub(super) const HASH_ADD: u32 = 0x000b_a9ee;
}

mod vehicle {
    pub(super) const ENTRY: u32 = 0x000f_6d10;
    /// f32 constants in the image's `.rdata`.
    pub(super) const K_45DBBC: u32 = 0x0045_dbbc;
    pub(super) const K_45DC54: u32 = 0x0045_dc54;
    pub(super) const K_45DC5C: u32 = 0x0045_dc5c;
    pub(super) const K_45DC70: u32 = 0x0045_dc70;
    pub(super) const K_4407B8: u32 = 0x0044_07b8;
    /// The imm32 of `push imm` at `f75fb` and `f77ae` (f32 arguments of
    /// `f78b0`).
    pub(super) const PUSH_F75FB: u32 = 0x000f_75fc;
    pub(super) const PUSH_F77AE: u32 = 0x000f_77af;
    pub(super) const NAME_F6D4F: u32 = 0x000f_6d51;
    pub(super) const NAME_F6D64: u32 = 0x000f_6d66;
    pub(super) const NAME_F6D76: u32 = 0x000f_6d78;
    pub(super) const NAME_F6D88: u32 = 0x000f_6d8a;
    pub(super) const NAME_F6D92: u32 = 0x000f_6d94;
    pub(super) const NAME_F6D9A: u32 = 0x000f_6d9c;
    pub(super) const NAME_F6E01: u32 = 0x000f_6e03;
    pub(super) const NAME_F6E09: u32 = 0x000f_6e0b;
    pub(super) const NAME_F6E56: u32 = 0x000f_6e58;
    /// `sub edi, imm32`.
    pub(super) const NAME_F6E64: u32 = 0x000f_6e66;
    /// `sub edi, imm8`.
    pub(super) const STEP_F6E6C: u32 = 0x000f_6e6e;
    pub(super) const NAME_F6EEA: u32 = 0x000f_6eec;
    pub(super) const NAME_F6F57: u32 = 0x000f_6f59;
    pub(super) const NAME_F6F69: u32 = 0x000f_6f6b;
    pub(super) const NAME_F6F7B: u32 = 0x000f_6f7d;
    pub(super) const NAME_F6F87: u32 = 0x000f_6f89;
    pub(super) const NAME_F708F: u32 = 0x000f_7091;
    pub(super) const NAME_F721A: u32 = 0x000f_721c;
    /// `sub edi, imm32`.
    pub(super) const NAME_F722C: u32 = 0x000f_722e;
    /// `sub edi, imm8`.
    pub(super) const STEP_F7234: u32 = 0x000f_7236;
    pub(super) const NAME_F731E: u32 = 0x000f_7320;
    pub(super) const NAME_F73E8: u32 = 0x000f_73ea;
    pub(super) const NAME_F73FA: u32 = 0x000f_73fc;
    pub(super) const NAME_F740C: u32 = 0x000f_740e;
    /// `sub edi, imm32`.
    pub(super) const NAME_F741E: u32 = 0x000f_7420;
    /// `sub edi, imm8`.
    pub(super) const STEP_F7426: u32 = 0x000f_7428;
    pub(super) const NAME_F756A: u32 = 0x000f_756c;
    pub(super) const NAME_F761F: u32 = 0x000f_7621;
    /// `sub edi, imm32`.
    pub(super) const NAME_F7631: u32 = 0x000f_7633;
    /// `sub edi, imm8`.
    pub(super) const STEP_F7639: u32 = 0x000f_763b;
    pub(super) const NAME_F7732: u32 = 0x000f_7734;
    pub(super) const NAME_F776B: u32 = 0x000f_776d;
    pub(super) const NAME_F7779: u32 = 0x000f_777b;
    pub(super) const NAME_F7787: u32 = 0x000f_7789;
    pub(super) const NAME_F778F: u32 = 0x000f_7791;
    pub(super) const NAME_F77F6: u32 = 0x000f_77f8;
    pub(super) const NAME_F780A: u32 = 0x000f_780c;
    /// `sub edi, imm32`.
    pub(super) const NAME_F7814: u32 = 0x000f_7816;
    /// `sub edi, imm8`.
    pub(super) const STEP_F781C: u32 = 0x000f_781e;
    pub(super) const NAME_F7821: u32 = 0x000f_7823;
}

mod weapon {
    pub(super) const ENTRY: u32 = 0x000f_f5f0;
    pub(super) const NAME_FF632: u32 = 0x000f_f632; // cmp esi at ff630, jle ff7aa
    pub(super) const NAME_FF649: u32 = 0x000f_f649; // cmp esi at ff647, jle ffa0f
    pub(super) const NAME_FF655: u32 = 0x000f_f655; // cmp esi at ff653, jle ffb2e
    pub(super) const NAME_FF661: u32 = 0x000f_f661; // cmp esi at ff65f, je ffbf5
    pub(super) const NAME_FF66D: u32 = 0x000f_f66d; // cmp esi at ff66b, jne ff900
    pub(super) const NAME_FF7B2: u32 = 0x000f_f7b2; // cmp esi at ff7b0
    pub(super) const NAME_FF7C4: u32 = 0x000f_f7c4; // cmp esi at ff7c2
    pub(super) const NAME_FF7CE: u32 = 0x000f_f7ce; // cmp esi at ff7cc
    pub(super) const NAME_FF7D6: u32 = 0x000f_f7d6; // cmp esi at ff7d4
    pub(super) const NAME_FF7DE: u32 = 0x000f_f7de; // cmp esi at ff7dc
    pub(super) const NAME_FF82D: u32 = 0x000f_f82d; // cmp esi at ff82b
    pub(super) const NAME_FF835: u32 = 0x000f_f835; // cmp esi at ff833
    pub(super) const NAME_FF8D8: u32 = 0x000f_f8d8; // cmp esi at ff8d6
    pub(super) const NAME_FF8E2: u32 = 0x000f_f8e2; // cmp esi at ff8e0
    pub(super) const NAME_FF8EE: u32 = 0x000f_f8ee; // cmp esi at ff8ec
    pub(super) const NAME_FF8F6: u32 = 0x000f_f8f6; // cmp esi at ff8f4
    pub(super) const NAME_FF90C: u32 = 0x000f_f90c; // cmp esi at ff90a
    pub(super) const NAME_FF918: u32 = 0x000f_f918; // cmp esi at ff916
    pub(super) const NAME_FF9D2: u32 = 0x000f_f9d2; // cmp esi at ff9d0 (setne)
    pub(super) const NAME_FFA17: u32 = 0x000f_fa17; // cmp esi at ffa15
    pub(super) const NAME_FFA29: u32 = 0x000f_fa29; // cmp esi at ffa27
    pub(super) const NAME_FFA31: u32 = 0x000f_fa31; // cmp esi at ffa2f
    pub(super) const NAME_FFA39: u32 = 0x000f_fa39; // cmp esi at ffa37
    pub(super) const NAME_FFA8A: u32 = 0x000f_fa8a; // cmp esi at ffa88 (setne)
    pub(super) const NAME_FFAB3: u32 = 0x000f_fab3; // cmp esi at ffab1 (setne)
    pub(super) const NAME_FFAFE: u32 = 0x000f_fafe; // sub eax at ffafd
    pub(super) const NAME_FFB37: u32 = 0x000f_fb37; // sub eax at ffb36
    pub(super) const NAME_FFB43: u32 = 0x000f_fb43; // sub eax at ffb42 (a difference)
    pub(super) const NAME_FFBA4: u32 = 0x000f_fba4; // cmp esi at ffba2 (setne)
    pub(super) const NAME_FFBFF: u32 = 0x000f_fbff; // cmp esi at ffbfd (setne)
    /// The imm8 of `sub eax, imm8` at `ffb08` and `ffb3d` (differences
    /// between string IDs, sign-extended).
    pub(super) const STEP_FFB0A: u32 = 0x000f_fb0a;
    pub(super) const STEP_FFB3F: u32 = 0x000f_fb3f;
}
