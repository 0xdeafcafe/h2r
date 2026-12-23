//! The command script flags: the `cs_` builtins that store one field of the
//! running command script's record and wait for nothing (`0x2a7240`,
//! `0x2a7e80`, `0x2a83b0`..`0x2a8910`). Each body is checked against its
//! evaluator's disassembly (`h2 disasm`). The `cs_` builtins that store an
//! atom, call the AI's command-script entries or park their thread
//! (`cs_go_to`, `cs_fly_to`, `cs_set_behavior`, ...) are in
//! [`super::cs_commands`].
use super::{Body, Host, HostResult, Spec, VOID, answer};
use hs::vm::Cell;

/// The command script record's fields (`sim_ai::records::command_script`,
/// `0xd4` bytes): the crouch byte, the turn sharpness byte and its real,
/// the boost, ignore-obstacles and pathfinding failsafe bytes, the abort
/// bytes and word, and the enable bytes.
const CROUCH: u32 = 0x5c;
const TURN_SHARPNESS: u32 = 0x6c;
const TURN_SHARPNESS_VALUE: u32 = 0x70;
const VEHICLE_BOOST: u32 = 0x74;
const IGNORE_OBSTACLES: u32 = 0x75;
const PATHFINDING_FAILSAFE: u32 = 0x76;
const ABORT_ON_ALERT: u32 = 0x79;
const ABORT_ON_DAMAGE: u32 = 0x7a;
const ABORT_ON_COMBAT_STATUS: u32 = 0x7c;
const ENABLE_TARGETING: u32 = 0x7f;
const ENABLE_LOOKING: u32 = 0x80;
const ENABLE_MOVING: u32 = 0x81;
const ENABLE_DIALOGUE: u32 = 0x82;
const SUPPRESS_DIALOGUE_GLOBAL: u32 = 0x83;
const FORCE_COMBAT_STATUS: u32 = 0x84;
/// The crouch rate real (`cs_crouch2`), the style handle and its set byte.
const CROUCH_RATE: u32 = 0x60;
const STYLE_SET: u32 = 0x86;
const STYLE: u32 = 0x88;
/// The shortest crouch time `cs_crouch2` turns into a rate (`[0x0045dbdc]`).
const CROUCH_SECONDS_FLOOR: f32 = f32::from_bits(0x38d1_b717);
/// The combat statuses `cs_force_combat_status` takes: `0..5`.
const COMBAT_STATUSES: i16 = 5;

/// The running command script.
pub trait CommandScriptHost {
    /// Store `bytes` at `at` in the current command script's record (the
    /// index `[0x00502410]`, -1 none; the record `0xd4` bytes into the data
    /// of the array `[0x00502408]`). Nothing is stored when no script is
    /// current. Answers whether it stored.
    fn command_script_store(&mut self, at: u32, bytes: &[u8]) -> HostResult<bool>;
    /// `cs_moving`: a script is current (`[0x0050240c]` is not -1) and its
    /// actor (`[0x004f55f0]`, `0x888` bytes a record) has the byte `+0x50c`
    /// set and the word `+0x504` equal to 1.
    fn command_script_moving(&mut self) -> HostResult<bool>;
    /// The command script context words `[0x0050240c]` (the actor index) and
    /// `[0x00502410]` (the script index), -1 each when no script runs. The
    /// command script update `0x258880` sets both around the run of the
    /// script's thread (`0x209580`) and clears them after, so a `cs_` builtin
    /// that runs on that thread finds them set; one that runs on any other
    /// thread finds -1 and skips its stores.
    fn command_script_words(&mut self) -> HostResult<[u32; 2]>;
    /// The calling thread waits for its command: its wake word is set to -3
    /// once the builtin has answered, which stops the thread until the
    /// command script's advance releases it (`engine::hs_runtime::builtins`
    /// hands it to the VM, `hs::vm::Engine::thread_wake`).
    fn park_thread(&mut self) -> HostResult<()>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_7240, "cs_moving", moving as Body),
    Spec::new(0x002a_7e80, "cs_crouch", crouch),
    Spec::new(0x002a_83b0, "cs_ignore_obstacles", ignore_obstacles),
    Spec::new(0x002a_8410, "cs_turn_sharpness", turn_sharpness),
    Spec::new(0x002a_84c0, "cs_vehicle_boost", vehicle_boost),
    Spec::new(0x002a_8520, "cs_abort_on_alert", abort_on_alert),
    Spec::new(0x002a_8580, "cs_abort_on_damage", abort_on_damage),
    Spec::new(0x002a_85e0, "cs_abort_on_combat_status", abort_on_combat_status),
    Spec::new(0x002a_8640, "cs_enable_targeting", enable_targeting),
    Spec::new(0x002a_86b0, "cs_enable_looking", enable_looking),
    Spec::new(0x002a_8710, "cs_enable_moving", enable_moving),
    Spec::new(0x002a_8770, "cs_enable_dialogue", enable_dialogue),
    Spec::new(0x002a_87d0, "cs_suppress_dialogue_global", suppress_dialogue_global),
    Spec::new(0x002a_88a0, "cs_force_combat_status", force_combat_status),
    Spec::new(0x002a_8910, "cs_enable_pathfinding_failsafe", pathfinding_failsafe),
    Spec::new(0x002a_7ee0, "cs_crouch2", crouch_over),
    Spec::new(0x002a_8830, "cs_set_style", set_style),
];

/// A body that stores its first argument's byte in one field.
macro_rules! byte_field {
    ($(#[$doc:meta])* $name:ident, $at:expr) => {
        $(#[$doc])*
        fn $name(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
            h.command_script_store($at, &[args[0].0 as u8])?;
            Ok(VOID)
        }
    };
}

/// `0x002a7240` (`cs_moving`).
fn moving(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    Ok(answer(h.command_script_moving()?))
}

byte_field!(
    /// `0x002a7e80` (`cs_crouch`).
    crouch, CROUCH);
byte_field!(
    /// `0x002a83b0` (`cs_ignore_obstacles`).
    ignore_obstacles, IGNORE_OBSTACLES);
byte_field!(
    /// `0x002a84c0` (`cs_vehicle_boost`).
    vehicle_boost, VEHICLE_BOOST);
byte_field!(
    /// `0x002a8520` (`cs_abort_on_alert`).
    abort_on_alert, ABORT_ON_ALERT);
byte_field!(
    /// `0x002a8580` (`cs_abort_on_damage`).
    abort_on_damage, ABORT_ON_DAMAGE);
byte_field!(
    /// `0x002a86b0` (`cs_enable_looking`).
    enable_looking, ENABLE_LOOKING);
byte_field!(
    /// `0x002a8710` (`cs_enable_moving`).
    enable_moving, ENABLE_MOVING);
byte_field!(
    /// `0x002a8770` (`cs_enable_dialogue`).
    enable_dialogue, ENABLE_DIALOGUE);
byte_field!(
    /// `0x002a87d0` (`cs_suppress_dialogue_global`).
    suppress_dialogue_global, SUPPRESS_DIALOGUE_GLOBAL);
byte_field!(
    /// `0x002a8910` (`cs_enable_pathfinding_failsafe`).
    pathfinding_failsafe, PATHFINDING_FAILSAFE);

/// `0x002a8410` (`cs_turn_sharpness`): the byte, and the real when the byte
/// is not 0.
fn turn_sharpness(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let on = args[0].0 as u8;
    if h.command_script_store(TURN_SHARPNESS, &[on])? && on != 0 {
        h.command_script_store(TURN_SHARPNESS_VALUE, &args[1].0.to_le_bytes())?;
    }
    Ok(VOID)
}

/// `0x002a85e0` (`cs_abort_on_combat_status`): the short as given.
fn abort_on_combat_status(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.command_script_store(ABORT_ON_COMBAT_STATUS, &(args[0].0 as u16).to_le_bytes())?;
    Ok(VOID)
}

/// `0x002a8640` (`cs_enable_targeting`): the byte, and the looking byte too
/// when it is not 0.
fn enable_targeting(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let on = args[0].0 as u8;
    if h.command_script_store(ENABLE_TARGETING, &[on])? && on != 0 {
        h.command_script_store(ENABLE_LOOKING, &[on])?;
    }
    Ok(VOID)
}

/// `0x002a88a0` (`cs_force_combat_status`): a status outside `0..5` is
/// skipped (a signed compare).
fn force_combat_status(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let status = args[0].0 as u16 as i16;
    if (0..COMBAT_STATUSES).contains(&status) {
        h.command_script_store(FORCE_COMBAT_STATUS, &(status as u16).to_le_bytes())?;
    }
    Ok(VOID)
}

/// `0x2a7ee0` (`cs_crouch2`, boolean, real): the crouch byte as `cs_crouch`
/// stores it, then, for a real above `[0x0045dbdc]` (1e-4; `comiss`, `jbe`: a
/// NaN is not above), the crouch rate `+0x60` as one over the real (the
/// seconds the crouch takes).
fn crouch_over(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let seconds = args[1].real();
    if h.command_script_store(CROUCH, &[args[0].0 as u8])? && seconds > CROUCH_SECONDS_FLOOR {
        h.command_script_store(CROUCH_RATE, &(1.0 / seconds).to_bits().to_le_bytes())?;
    }
    Ok(VOID)
}

/// `0x2a8830` (`cs_set_style`, style): the style handle `+0x88`, then its
/// set byte `+0x86`.
fn set_style(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    if h.command_script_store(STYLE, &args[0].0.to_le_bytes())? {
        h.command_script_store(STYLE_SET, &[1])?;
    }
    Ok(VOID)
}
