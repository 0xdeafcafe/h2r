//! Campaign builtins over the player controls, the flock pool and the seats
//! of a vehicle: `player_training_activate_flashlight` (`0x2aa890`) and
//! `_stealth` (`0x2aa8d0`), `player0_looking_up` (`0x2a9400`) and `_down`
//! (`0x2a9430`), `flock_start` (`0x2a6200`) and `flock_stop` (`0x2a6270`),
//! `custom_animation_relative` (`0x2a3600`) and `_loop` (`0x2a3670`),
//! `custom_animation_list` (`0x2a36e0`),
//! `unit_is_playing_custom_animation` (`0x2a37a0`) and
//! `vehicle_test_seat` (`0x2a3db0`). Each body is read against its
//! evaluator's disassembly (`h2 disasm`).
//!
//! Not here, because the retail body is not one engine call this layer can
//! reach: `game_won`, `game_safe_to_save`,
//! `ai_erase_all`, `ai_scene`, `ai_trigger_test`,
//! and `play_credits` reach guest code
//! with no port yet (docs/formats/hs/hs_vm.md, "Builtins in Rust").
use super::{Body, Host, HostResult, NONE, Spec, VOID, answer, handle};
use hs::vm::Cell;

/// The training flag bits of a profile's byte (`+0x194`): the flashlight's
/// (`0x1e7800`, `or dl,1`) and the stealth's (`0x1e7960`, `or dl,4`).
pub const TRAINING_FLASHLIGHT: u8 = 1;
pub const TRAINING_STEALTH: u8 = 4;

/// The blocks these builtins read and write.
pub trait CampaignHost {
    /// Start one non-looping animation on the units in chain order (0x11a9a0).
    fn animate_list(&mut self, objects: Vec<u32>, graph: u32, name: u32, boolean: u8) -> HostResult<bool>;
    /// The four local player slots of the controls block
    /// (`[[0x004e8c20] + 0xc + 4 * user]`), a player handle or -1 each.
    fn local_players(&mut self) -> HostResult<[u32; 4]>;
    /// The profile index of a player: the signed word `+0x28` of its record
    /// in the players array (`[[0x004e8c24] + 0x44]`, `0x21c` bytes a
    /// record, the index the handle's low word, no salt check); -1 none.
    fn player_profile(&mut self, player: u32) -> HostResult<i16>;
    /// Or `bits` into the byte `+0x194` of a profile (`[0x0051e9c0]`,
    /// `0x1b0` bytes a record).
    fn profile_training_or(&mut self, profile: i16, bits: u8) -> HostResult<()>;
    /// `0x00187f30`: the first local player's look pitch, bits: the unit
    /// body's vector `+0x18c` (`x`, `y`, `z`) as `atan2(z, sqrt(x*x + y*y))`
    /// on the x87, narrowed to a single; zero with no local player or no
    /// unit.
    fn player0_look_pitch(&mut self) -> HostResult<u32>;
    /// The look threshold (`[0x0054e880]`), bits: a global the game writes.
    fn look_threshold(&mut self) -> HostResult<u32>;
    /// `0x002958a0(name)`: the first live flock (`[0x0051ecb4]`) whose
    /// definition's name (`+0x80` of `0x84` bytes, from the table at
    /// `[[0x004e0350] + 0x354]`, indexed by the flock's word `+2`) is
    /// `name`; none when the byte `[[0x004f55d0] + 1]` is clear or nothing
    /// matches.
    fn find_flock(&mut self, name: u32) -> HostResult<u32>;
    /// The flock's running byte (`+0xe` of its `0x28`-byte record).
    fn set_flock_running(&mut self, flock: u32, on: bool) -> HostResult<()>;
    /// `0x0011b930` checks the current animation channel and state of a unit.
    fn custom_animation_playing(&mut self, unit: u32) -> HostResult<bool>;
    /// `0x0011ab60(unit: eax, vehicle: ecx, name: stack)`: whether `unit`
    /// sits in a seat of `vehicle` (named `name` at its definition's `+4`,
    /// or any for -1).
    fn unit_in_vehicle_seat(&mut self, name: u32, unit: u32, vehicle: u32) -> HostResult<bool>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_3600, "custom_animation_relative", custom_animation_relative as Body),
    Spec::new(0x002a_3670, "custom_animation_relative_loop", custom_animation_relative_loop),
    Spec::new(0x002a_36e0, "custom_animation_list", custom_animation_list),
    Spec::new(0x002a_37a0, "unit_is_playing_custom_animation", unit_is_playing_custom_animation),
    Spec::new(0x002a_3db0, "vehicle_test_seat", vehicle_test_seat),
    Spec::new(0x002a_6200, "flock_start", flock_start),
    Spec::new(0x002a_6270, "flock_stop", flock_stop),
    Spec::new(0x002a_9400, "player0_looking_up", player0_looking_up),
    Spec::new(0x002a_9430, "player0_looking_down", player0_looking_down),
    Spec::new(0x002a_a890, "player_training_activate_flashlight", training_flashlight),
    Spec::new(0x002a_a8d0, "player_training_activate_stealth", training_stealth),
];

/// 0x2a36e0 passes the list, graph, name and low byte to 0x11a9a0.
/// A null list is already complete and has no head to dereference.
fn custom_animation_list(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    if args[0].0 == NONE {
        return Ok(answer(true));
    }
    let objects = h.list_objects(args[0].0)?;
    Ok(answer(h.animate_list(objects, args[1].0, args[2].0, args[3].0 as u8)?))
}

/// The relative object of `custom_animation_relative` is the leaf's `all`
/// argument (`0x0011b520`'s third stack word, which stores it at `+0x28` of
/// the unit's animation record); the plain builtins pass -1 there.
fn start_relative(h: &mut dyn Host, args: &[Cell], looped: u32) -> HostResult<Cell> {
    // The cells: unit, graph, name, boolean, relative object.
    Ok(Cell(h.leaf_unit_start_user_animation_private(args[2].0, args[3].0 as u8, args[4].0, looped, args[0].0, args[1].0)?))
}

/// `0x002a3600` (`custom_animation_relative`): `0x0011b520` with the loop
/// word 0 and the relative object.
fn custom_animation_relative(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    start_relative(h, args, 0)
}

/// `0x002a3670` (`custom_animation_relative_loop`): the same with the loop
/// word 1.
fn custom_animation_relative_loop(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    start_relative(h, args, 1)
}

/// The evaluator zeroes its result word before storing the predicate byte.
fn unit_is_playing_custom_animation(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(answer(h.custom_animation_playing(handle(args, 0))?))
}

/// `0x002a3db0` (`vehicle_test_seat`): `0x0011ab60` over the cells
/// (vehicle, seat name, unit).
fn vehicle_test_seat(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(answer(h.unit_in_vehicle_seat(args[1].0, args[2].0, args[0].0)?))
}

/// `0x002a6200` (`flock_start`): the flock named is set running; answers
/// whether one was found.
fn flock_start(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    flock_run(h, handle(args, 0), true)
}

/// `0x002a6270` (`flock_stop`): the flock named is set not running; answers
/// whether one was found.
fn flock_stop(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    flock_run(h, handle(args, 0), false)
}

fn flock_run(h: &mut dyn Host, name: u32, on: bool) -> HostResult<Cell> {
    let flock = h.find_flock(name)?;
    if flock == NONE {
        return Ok(answer(false));
    }
    h.set_flock_running(flock, on)?;
    Ok(answer(true))
}

/// `0x002a9400` (`player0_looking_up`): the look pitch is at least the
/// threshold (`comiss`, `jae`: a NaN on either side is false).
fn player0_looking_up(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let pitch = f32::from_bits(h.player0_look_pitch()?);
    let threshold = f32::from_bits(h.look_threshold()?);
    Ok(answer(pitch >= threshold))
}

/// `0x002a9430` (`player0_looking_down`): zero minus the pitch (`subss`) is
/// at least the threshold.
fn player0_looking_down(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let pitch = f32::from_bits(h.player0_look_pitch()?);
    let threshold = f32::from_bits(h.look_threshold()?);
    Ok(answer(0.0f32 - pitch >= threshold))
}

/// `0x001e7800` and `0x001e7960`: every local player slot that holds a
/// player, in slot order, whose profile index is not -1 gets `bits` or-ed
/// into its profile's training byte.
fn training(h: &mut dyn Host, bits: u8) -> HostResult<Cell> {
    for player in h.local_players()? {
        if player == NONE {
            continue;
        }
        let profile = h.player_profile(player)?;
        if profile != -1 {
            h.profile_training_or(profile, bits)?;
        }
    }
    Ok(VOID)
}

/// `0x002aa890` (`player_training_activate_flashlight`).
fn training_flashlight(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    training(h, TRAINING_FLASHLIGHT)
}

/// `0x002aa8d0` (`player_training_activate_stealth`).
fn training_stealth(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    training(h, TRAINING_STEALTH)
}
