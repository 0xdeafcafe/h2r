//! The object-function evaluator's shadow arm (docs/engine/sim-rewrite.md,
//! "Objects and units update (phase 3)"; the pattern of [`super::parity`]):
//! at every entry of `bab40` OBJECT_FUNCTION_VALUE that the object
//! driver runs, the Rust evaluator
//! `sim_objects::functions::evaluator` answers from Rust-owned data
//! (decoded definitions, copied tables, image constants) and the guest
//! state the call reads.
//!
//! **Proof, then take-over.** Until [`PROVEN_AFTER`] answers have matched
//! the slice 3 body's with no mismatch, that Rust body answers every call
//! (`value::value`, a register-level port of retail's) and the
//! prediction made at the entry is compared at the return
//! ([`returned`]). After that the evaluator answers, and one answerable
//! call in [`AUDIT_EVERY`] still goes to the body and is compared. A
//! mismatch stops the take-over until the next map: from then on the
//! body answers every call. A declined call is the body's, counted by
//! reason. Both answers are Rust; neither is a guest call. The counters are process-wide; the audit slot is
//! the count of answerable calls, so it depends on no thread.
//!
//! **What an answer leaves.** The value stored through the out pointer;
//! `al`; `ecx` with its top byte the frame's result byte, as retail pops
//! it; `xmm0`'s low lane where retail leaves the value there; the three
//! arguments and the return address popped (`ret 0c`); the arithmetic
//! flags undefined. `eax` above `al`, `edx`, the upper lanes of `xmm0`,
//! `xmm1`, `xmm2` and `xmm4`, and the x87 status and last-instruction
//! pointers keep their values: no caller reads them after the call (the
//! register liveness in docs/engine/sim-objects/object-update.md, and the curve arm's
//! x87 rule). The audit compares what an answer writes.
//!
//! **Native exports.** A call whose answer reads an export a registered
//! game evaluates (`sim_objects::functions::native`, flag bit 31) is always
//! the evaluator's and never audited: the body knows only the export's
//! Halo 2 header, which answers 0.
//!
//! **Pending audits.** A compared call's prediction waits on a per-thread
//! stack until a `bab40` body segment returns with `esp` at the
//! prediction's end. An entry the stack passes over (its return was taken
//! by the original, or the frame was unwound) is dropped, counted.

use super::{OBJECTS, ONE, TAGS, TYPES, ZERO, base, biped, device, machine, projectile, unit, value, vehicle, weapon};
use crate::function_eval::constant::{
    BYTE, SHAPE_BIAS, SHAPE_SCALE, SHAPES, WAVE_SCALE, WAVES, WRAP_HIGH, WRAP_LOW,
};
use guest_layout::points;
use crate::sim_physics::ARITH;
use ::sim_objects::functions::curve::Image;
use ::sim_objects::functions::evaluator::levels::{ComponentNames, WeaponNames};
use ::sim_objects::functions::evaluator::types::{LevelNames, UnitNames, VehicleConstants};
use ::sim_objects::functions::evaluator::{
    Answer, BaseNames, Constants, Decline, Emblem, Env, Globals, Hash, Library, Memory, Tables,
};
use runtime::{CpuAbi, Guest};
use sim_core::det;
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// The three stack words `bab40`'s `ret 0c` pops, besides the return.
pub const ARGS: u32 = 0x0c;

/// The scenario pointer `bc970` reads (`[scenario + 0x10]`), and the f32s
/// it scales the emblem's indices by and answers a clear flag with.
const SCENARIO: u32 = 0x004e_0350;
const EMBLEM_FOREGROUND_SCALE: u32 = 0x0045_de4c;
const EMBLEM_BACKGROUND_SCALE: u32 = 0x0045_de50;
const EMBLEM_CLEAR: u32 = 0x0045_dbcc;

/// Matched calls, with no mismatch, before the evaluator answers.
pub const PROVEN_AFTER: u64 = 4096;

/// After that, one answerable call in this many is compared.
pub const AUDIT_EVERY: u64 = 64;

/// Compared calls waiting for their return, at most.
const PENDING_MAX: usize = 64;

/// The arm's counters since the map loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Calls the guest answered and the arm compared at the return.
    pub checked: u64,
    pub matched: u64,
    pub mismatched: u64,
    /// Calls the evaluator answered in the guest's place.
    pub answered: u64,
    /// Calls left to the guest, by [`Decline::index`].
    pub declined: [u64; Decline::ALL.len()],
    /// Compared calls whose return was never seen.
    pub dropped: u64,
}

impl Status {
    pub fn declined_total(&self) -> u64 {
        self.declined.iter().sum()
    }
}

static CHECKED: AtomicU64 = AtomicU64::new(0);
static MATCHED: AtomicU64 = AtomicU64::new(0);
static MISMATCHED: AtomicU64 = AtomicU64::new(0);
static ANSWERED: AtomicU64 = AtomicU64::new(0);
static ANSWERABLE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static DECLINED: [AtomicU64; Decline::ALL.len()] =
    [const { AtomicU64::new(0) }; Decline::ALL.len()];

/// The map's Rust-owned data: built at the first call after a map load.
/// `None` inside: not built yet. `Some(None)`: the image would not read.
static LIBRARY: Mutex<Option<Option<Library>>> = Mutex::new(None);

thread_local! {
    static PENDING: RefCell<Vec<Prediction>> = const { RefCell::new(Vec::new()) };
}

pub fn status() -> Status {
    let read = |c: &AtomicU64| c.load(Ordering::Relaxed);
    Status {
        checked: read(&CHECKED),
        matched: read(&MATCHED),
        mismatched: read(&MISMATCHED),
        answered: read(&ANSWERED),
        declined: std::array::from_fn(|i| read(&DECLINED[i])),
        dropped: read(&DROPPED),
    }
}

/// Forget the map: the counters, the proof, the Rust-owned data and this
/// thread's pending audits. Called at map load.
pub fn reset() {
    for c in [
        &CHECKED,
        &MATCHED,
        &MISMATCHED,
        &ANSWERED,
        &ANSWERABLE,
        &DROPPED,
    ] {
        c.store(0, Ordering::Relaxed);
    }
    for c in &DECLINED {
        c.store(0, Ordering::Relaxed);
    }
    *LIBRARY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    PENDING.with(|p| p.borrow_mut().clear());
}

fn proven() -> bool {
    MISMATCHED.load(Ordering::Relaxed) == 0 && MATCHED.load(Ordering::Relaxed) >= PROVEN_AFTER
}

/// One call's prediction: what its return must leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prediction {
    out: u32,
    answer: Answer,
    ecx: u32,
    end_sp: u32,
    /// The answer read a native export (`sim_objects::functions::native`):
    /// the body would answer it from the Halo 2 header alone, so the
    /// evaluator answers it whether or not the take-over is proven, and it
    /// is never audited.
    native: bool,
}

/// What [`enter`] did with a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The evaluator answered: `cpu` and guest memory hold the result and
    /// the popped frame; the caller returns to `target`.
    Answered { target: u32 },
    /// The guest answers; its return is compared ([`returned`]).
    Audit,
    /// The guest answers alone: declined, counted.
    Guest,
}

/// Guest memory as the evaluator reads it.
struct Mem<'a>(&'a Guest);

impl Memory for Mem<'_> {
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

/// At `bab40`'s entry, before anything runs: evaluate and decide who
/// answers.
pub fn enter(cpu: &mut CpuAbi, guest: &mut Guest) -> Step {
    let prediction = match predict(cpu, guest) {
        Ok(p) => p,
        Err(why) => {
            DECLINED[why.index()].fetch_add(1, Ordering::Relaxed);
            return Step::Guest;
        }
    };
    let slot = ANSWERABLE.fetch_add(1, Ordering::Relaxed);
    if !prediction.native && (!proven() || slot % AUDIT_EVERY == 0) {
        PENDING.with(|p| {
            let mut p = p.borrow_mut();
            if p.len() == PENDING_MAX {
                p.remove(0);
                DROPPED.fetch_add(1, Ordering::Relaxed);
            }
            p.push(prediction);
        });
        return Step::Audit;
    }
    let Ok(target) = guest.u32(cpu.esp) else {
        DECLINED[Decline::Fault.index()].fetch_add(1, Ordering::Relaxed);
        return Step::Guest;
    };
    if guest
        .set_u32(prediction.out, prediction.answer.value)
        .is_err()
    {
        DECLINED[Decline::Fault.index()].fetch_add(1, Ordering::Relaxed);
        return Step::Guest;
    }
    let a = prediction.answer;
    cpu.eax = (cpu.eax & !0xff) | u32::from(a.al);
    cpu.ecx = prediction.ecx;
    if let Some(v) = a.xmm0 {
        cpu.xmm[0][..4].copy_from_slice(&v.to_le_bytes());
    }
    cpu.esp = prediction.end_sp;
    cpu.eflags_defined &= !ARITH;
    ANSWERED.fetch_add(1, Ordering::Relaxed);
    Step::Answered { target }
}

/// After a `bab40` body segment returned: compare the prediction whose
/// frame this return pops, and drop the ones it passed over.
pub fn returned(cpu: &CpuAbi, guest: &Guest) {
    let p = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        while p.last().is_some_and(|q| q.end_sp < cpu.esp) {
            p.pop();
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
        if p.last().is_some_and(|q| q.end_sp == cpu.esp) {
            p.pop()
        } else {
            None
        }
    });
    if let Some(p) = p {
        compare(p, cpu, guest);
    }
}

/// The guest's return against the prediction. The guest's answer stands.
fn compare(p: Prediction, cpu: &CpuAbi, guest: &Guest) {
    CHECKED.fetch_add(1, Ordering::Relaxed);
    let value = guest.u32(p.out).ok();
    let xmm0 = u32::from_le_bytes(cpu.xmm[0][..4].try_into().expect("four bytes"));
    let a = p.answer;
    let same = value == Some(a.value)
        && cpu.eax as u8 == a.al
        && cpu.ecx == p.ecx
        && a.xmm0.is_none_or(|v| v == xmm0);
    if same {
        MATCHED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if MISMATCHED.fetch_add(1, Ordering::Relaxed) == 0 {
        eprintln!(
            "sim: objects function arm: the guest's bab40 differs from the evaluator \
             (value {value:x?} want {:#010x}, al {:#04x} want {:#04x}, ecx {:#010x} want {:#010x}, \
             xmm0 {xmm0:#010x} want {:x?}); the guest answers every call until the next map",
            a.value, cpu.eax as u8, a.al, cpu.ecx, p.ecx, a.xmm0
        );
    }
}

/// What the lighting callback `0x000be8b0` hands a shader's animated
/// property: `bab40(handle, name)`'s value, or 0 when it answers false
/// (`0x000be8c4`..`0x000be8cb`). `None` where the evaluator declines (the
/// guest answers) or the map's library does not load. `m` reads the guest
/// image and the object tables; `env` is the float state the caller runs
/// under.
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

/// The float state the game's code runs under, as the tick's close
/// evaluates in it ([`tick`]).
const TICK_ENV: Env = Env { mxcsr: 0x1fa0, x87_control: 0x027f, x87_ready: true };

/// Guest memory behind the tick driver's seam, as the evaluator reads it.
struct Read<'a>(&'a dyn guest_layout::memory::GuestMemory);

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

/// Once a tick, at the tick's close (`sim_bridge::tick::WorldSeam`): the
/// objects whose native exports step every tick (`Library::tick`, Halo 1's
/// accumulators). Nothing before the map's first function value builds the
/// library, and nothing when no object asks. Returns the objects evaluated.
pub fn tick(m: &dyn guest_layout::memory::GuestMemory) -> usize {
    let mut library = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    match library.as_mut() {
        Some(Some(library)) => library.tick(&Read(m), TICK_ENV),
        _ => 0,
    }
}

/// The evaluator's answer to the call `cpu` is entering.
fn predict(cpu: &CpuAbi, guest: &Guest) -> Result<Prediction, Decline> {
    let word = |at: u32| guest.u32(at).map_err(|_| Decline::Fault);
    let handle = word(cpu.esp.wrapping_add(4))?;
    let name = word(cpu.esp.wrapping_add(8))?;
    let out = word(cpu.esp.wrapping_add(0xc))?;
    let x = &cpu.x87;
    let env = Env {
        mxcsr: cpu.mxcsr,
        x87_control: x.control,
        x87_ready: det::x87_env(x.control, x.status, x.tag, 1),
    };
    let mem = Mem(guest);
    let mut library = LIBRARY.lock().unwrap_or_else(|e| e.into_inner());
    let library = library
        .get_or_insert_with(|| load(&mem))
        .as_mut()
        .ok_or(Decline::Fault)?;
    let answer = library.value(&mem, env, handle, name)?;
    Ok(Prediction {
        out,
        answer,
        ecx: (cpu.ecx & 0x00ff_ffff) | (u32::from(answer.active) << 24),
        end_sp: cpu.esp.wrapping_add(4 + ARGS),
        native: library.native_answered(),
    })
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

#[cfg(test)]
mod tests;
