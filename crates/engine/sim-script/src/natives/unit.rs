//! Units, and the players that drive them: seats, the player input and
//! action-test block, the training HUD flags (builtins at `0x2a3ce0`,
//! `0x2a41a0`, `0x2a8ee0`..`0x2a9550`, `0x2aa7a0`, `0x2aa840`). Each body is checked
//! against its evaluator's disassembly (`h2 disasm`).
use super::object::{Access, Width, set_bits, types};
use super::{Body, Host, HostResult, NONE, Spec, VOID, answer, handle};
use hs::vm::Cell;

/// One word of the action-test block (`[0x004ed284]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionWord {
    /// `+4`: the actions held now, one bit each.
    Held,
    /// `+8`: the actions a script has asked about.
    Asked,
    /// `+0xc`: the latched actions.
    Latched,
    /// `+0x10`: the player camera's control flags (bit 0 is off).
    Camera,
}

/// The held-action bits the tests read.
pub mod held {
    pub const ACCEPT: u32 = 1 << 2;
    pub const CANCEL: u32 = 1 << 3;
    pub const PRIMARY_TRIGGER: u32 = 1 << 4;
    pub const GRENADE_TRIGGER: u32 = 1 << 5;
    pub const MELEE: u32 = 1 << 6;
    pub const VISION_TRIGGER: u32 = 1 << 0x14;
    pub const LOOK_UP: u32 = 1 << 0x15;
    pub const LOOK_DOWN: u32 = 1 << 0x16;
    pub const LOOKSTICK_FORWARD: u32 = 1 << 0x17;
    /// The byte `+7` test of `player_action_test_lookstick_backward`.
    pub const LOOKSTICK_BACKWARD: u32 = 1 << 0x18;
}

/// The latched bits the look tests set and clear.
const LATCH_LOOK: u32 = 0x1000 | 0x2000;

/// Unit and player state the builtins reach.
pub trait UnitHost {
    /// The object list of seated unit children, or the none handle.
    fn unit_riders(&mut self, unit: u32) -> HostResult<u32>;
    /// Unchecked read: a unit body's seat word (`+0x1fc`), 0xffff out of a
    /// vehicle.
    fn unit_seat(&mut self, unit: u32) -> HostResult<u16>;
    /// A word of the action-test block.
    fn action_word(&mut self, word: ActionWord) -> HostResult<u32>;
    /// Store a word of the block.
    fn set_action_word(&mut self, word: ActionWord, value: u32) -> HostResult<()>;
    /// The player-control block's input-disabled byte (`[0x004e8c20] + 6`).
    fn set_input_disabled(&mut self, disabled: u8) -> HostResult<()>;
    /// Its movement-disabled byte (`+7`).
    fn set_movement_disabled(&mut self, disabled: u8) -> HostResult<()>;
    /// The training text shown byte (`[0x0051e9c0] + 0x6c4`).
    fn set_training_text_shown(&mut self, shown: u8) -> HostResult<()>;
    /// The training enabled byte (`+0x6c5`).
    fn set_training_enabled(&mut self, enabled: u8) -> HostResult<()>;
    /// The action block's four player slots: the bytes at `+0x9d`, `+0x131`,
    /// `+0x1c5` and `+0x259` cleared, the shorts at `+0x42`, `+0xd6`,
    /// `+0x16a` and `+0x1fe` set to -1.
    fn reset_action_slots(&mut self) -> HostResult<()>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_3ce0, "unit_in_vehicle", unit_in_vehicle as Body),
    Spec::new(0x002a_41a0, "unit_set_seat", unit_set_seat),
    Spec::new(0x002a_8ee0, "player_enable_input", player_enable_input),
    Spec::new(0x002a_8f30, "player_disable_movement", player_disable_movement),
    Spec::new(0x002a_8fc0, "player_camera_control", player_camera_control),
    Spec::new(0x002a_9020, "player_action_test_reset", action_test_reset),
    Spec::new(0x002a_9070, "player_action_test_primary_trigger", test_primary_trigger),
    Spec::new(0x002a_90a0, "player_action_test_grenade_trigger", test_grenade_trigger),
    Spec::new(0x002a_90d0, "player_action_test_vision_trigger", test_vision_trigger),
    Spec::new(0x002a_9190, "player_action_test_melee", test_melee),
    Spec::new(0x002a_9200, "player_action_test_accept", test_accept),
    Spec::new(0x002a_9240, "player_action_test_cancel", test_cancel),
    Spec::new(0x002a_9470, "player_action_test_look_up_begin", look_up_begin),
    Spec::new(0x002a_94b0, "player_action_test_look_down_begin", look_down_begin),
    Spec::new(0x002a_94f0, "player_action_test_look_pitch_end", look_pitch_end),
    Spec::new(0x002a_9520, "player_action_test_lookstick_forward", test_lookstick_forward),
    Spec::new(0x002a_9550, "player_action_test_lookstick_backward", test_lookstick_backward),
    Spec::new(0x002a_a7a0, "hud_show_training_text", hud_show_training_text),
    Spec::new(0x002a_a840, "hud_enable_training", hud_enable_training),
    Spec::new(0x002a_3970, "unit_flag_800", unit_flag_800),
    Spec::new(0x002a_39c0, "unit_flag_1000_clear_on_true", unit_flag_1000),
    Spec::new(0x002a_3a80, "unit_flag_80000000", unit_flag_80000000),
    Spec::new(0x002a_3e10, "unit_flag_20000", unit_flag_20000),
    Spec::new(0x002a_3890, "unit_flag_2", unit_flag_2),
    Spec::new(0x002a_9040, "player_action_held_bit_1", held_bit_1),
    Spec::new(0x002a_9100, "player_action_held_bit_9", held_bit_9),
    Spec::new(0x002a_9130, "player_action_held_bit_7", held_bit_7),
    Spec::new(0x002a_9160, "player_action_held_bit_8", held_bit_8),
    Spec::new(0x002a_9280, "player_action_held_bit_10", held_bit_10),
    Spec::new(0x002a_92b0, "player_action_held_bit_11", held_bit_11),
    Spec::new(0x002a_92e0, "player_action_held_bit_12", held_bit_12),
    Spec::new(0x002a_9310, "player_action_held_bit_13", held_bit_13),
    Spec::new(0x002a_93a0, "player_action_held_bit_18", held_bit_18),
    Spec::new(0x002a_93d0, "player_action_held_bit_19", held_bit_19),
    Spec::new(0x002a_91c0, "player_action_ask_bit_0", ask_bit_0),
    Spec::new(0x002a_8e90, "player_action_slots_reset", action_slots_reset),
    Spec::new(0x002a_8f80, "player_unit_float_264_is_one", any_player_264),
    Spec::new(0x002a_8fa0, "player_unit_float_2b0_is_one", any_player_2b0),
    Spec::new(0x002a_3910, "unit_read_138", unit_read_138),
    Spec::new(0x002a_4270, "unit_read_248", unit_read_248),
    Spec::new(0x002a_42c0, "unit_read_24c", unit_read_24c),
    Spec::new(0x002a_4380, "unit_holds_definition", unit_holds_definition),
    Spec::new(0x002a_43e0, "unit_holds_definition_in_hand", unit_holds_definition_in_hand),
    Spec::new(0x002a_3ca0, "unit_enable_eye_tracking", unit_enable_eye_tracking),
    Spec::new(0x002a_a4c0,"vehicle_count_bipeds_killed", vehicle_count_bipeds_killed),
];

/// The unit's two eye bone indices (bytes `+0x1f6` and `+0x1f7`, `0xff` for a
/// bone the model lacks), and the flags bit eye tracking sets.
const EYE_BONES: [u32; 2] = [0x1f6, 0x1f7];
const NO_BONE: u32 = 0xff;
const EYE_TRACKING: u32 = 0x100_0000;
/// The count of bipeds a vehicle has killed (body `+0x3ac`).
const BIPEDS_KILLED: u32 = 0x3ac;

/// `0x002a3ca0` (`unit_enable_eye_tracking`, callee `0x001130a0`): bit 24 of
/// the unit flags, set for a true byte and cleared for a false one. A unit
/// whose first or second eye bone is `0xff` cannot track: it is cleared
/// whatever the byte. There is no none test, as in the callee; the handle's
/// index alone reaches the body.
fn unit_enable_eye_tracking(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let unit = handle(args, 0);
    let mut on = args[1].0 as u8 != 0;
    for bone in EYE_BONES {
        if on && h.body_read(unit, Access::Unchecked, bone, Width::Byte)?.unwrap_or(0) == NO_BONE {
            on = false;
        }
    }
    set_bits(h, unit, Access::Unchecked, UNIT_FLAGS, EYE_TRACKING, on, Width::Long)?;
    Ok(VOID)
}

/// `0x002aa4c0` (`vehicle_count_bipeds_killed`): the long at `+0x3ac`, 0 for
/// none; an object that is not a vehicle is read the same way.
fn vehicle_count_bipeds_killed(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let vehicle = handle(args, 0);
    if vehicle == NONE {
        return Ok(Cell(0));
    }
    Ok(Cell(h.body_read(vehicle, Access::Unchecked, BIPEDS_KILLED, Width::Long)?.unwrap_or(0)))
}

/// The unit flags word of a body.
const UNIT_FLAGS: u32 = 0x134;

bit_setter!(
    /// `0x002a3970` (callee `0x0011b3e0`): bit 11.
    unit_flag_800, Access::Unchecked, UNIT_FLAGS, 0x800, false
);
bit_setter!(
    /// `0x002a39c0` (callee `0x0011b420`): bit 12, which a true argument
    /// clears (`jne` on the byte skips the set).
    unit_flag_1000, Access::Unchecked, UNIT_FLAGS, 0x1000, true
);
bit_setter!(
    /// `0x002a3a80` (callee `0x0011b460`): bit 31.
    unit_flag_80000000, Access::Unchecked, UNIT_FLAGS, 0x8000_0000, false
);
bit_setter!(
    /// `0x002a3890`: bit 1 of the unit flags.
    unit_flag_2, Access::Unchecked, UNIT_FLAGS, 0x2, false
);

bit_setter!(
    /// `0x002a3e10`: bit 17, on a checked unit (`0x000badc0(handle, 3)`).
    unit_flag_20000, Access::Checked(types::UNIT), UNIT_FLAGS, 0x2_0000, false
);

/// A checked unit read of `width` at `at`, `fallback` for no unit.
fn unit_read(h: &mut dyn Host, args: &[Cell], at: u32, width: Width, fallback: u32) -> HostResult<Cell> {
    let value = h.body_read(handle(args, 0), Access::Checked(types::UNIT), at, width)?;
    Ok(Cell(value.unwrap_or(fallback)))
}

/// `0x002a3910`: the short at `+0x138` of a checked unit, -1 for none.
fn unit_read_138(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    unit_read(h, args, 0x138, Width::Short, 0xffff)
}

/// `0x002a4270`: the long at `+0x248`, -1 for none.
fn unit_read_248(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    unit_read(h, args, 0x248, Width::Long, NONE)
}

/// `0x002a42c0`: the long at `+0x24c`, -1 for none.
fn unit_read_24c(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    unit_read(h, args, 0x24c, Width::Long, NONE)
}

/// The definition datum of the object `handle` names: the long at body `+0`.
fn definition_of(h: &mut dyn Host, handle: u32) -> HostResult<u32> {
    Ok(h.body_read(handle, Access::Unchecked, 0, Width::Long)?.unwrap_or(NONE))
}

/// `0x002a4380` (callee `0x000cd5c0`): whether any of the four words at
/// `+0x218` names an object of definition `args[1]`. Either argument none
/// answers false.
fn unit_holds_definition(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let (unit, definition) = (handle(args, 0), handle(args, 1));
    if unit == NONE || definition == NONE {
        return Ok(Cell(0));
    }
    for i in 0..4 {
        let held = h.body_read(unit, Access::Unchecked, 0x218 + i * 4, Width::Long)?.unwrap_or(NONE);
        if held != NONE && definition_of(h, held)? == definition {
            return Ok(Cell(1));
        }
    }
    Ok(Cell(0))
}

/// `0x002a43e0` (callee `0x0011a4d0`): whether the item in either of the two
/// hand slots (the signed bytes at `+0x212` and `+0x213` index the words at
/// `+0x218`, -1 for empty) is of definition `args[1]`.
fn unit_holds_definition_in_hand(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let (unit, definition) = (handle(args, 0), handle(args, 1));
    if unit == NONE || definition == NONE {
        return Ok(Cell(0));
    }
    let mut found = false;
    for slot in [0x212, 0x213] {
        let index = h.body_read(unit, Access::Unchecked, slot, Width::Byte)?.unwrap_or(0) as u8 as i8;
        if index == -1 {
            continue;
        }
        let at = 0x218u32.wrapping_add((i32::from(index) * 4) as u32);
        let held = h.body_read(unit, Access::Unchecked, at, Width::Long)?.unwrap_or(NONE);
        if held != NONE && definition_of(h, held)? == definition {
            found = true;
        }
    }
    Ok(answer(found))
}

/// `0x002a3ce0` (`unit_in_vehicle`): the seat word is not 0xffff; 0 for none.
fn unit_in_vehicle(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let unit = handle(args, 0);
    if unit == NONE {
        return Ok(Cell(0));
    }
    Ok(answer(h.unit_seat(unit)? != 0xffff))
}

/// The unit body's signed offset word (`+0x33e`) to the record whose `+0x2c`
/// long `unit_set_seat` stores.
const SEAT_RECORD: u32 = 0x33e;
const SEAT_MODE: u32 = 0x2c;

/// `0x002a41a0` (`unit_set_seat`): unless the unit is none, its unchecked
/// body's `movsx edx,word [ecx+0x33e]`, then `mov [edx+ecx+0x2c],eax` with
/// the string id cell. Answers void.
fn unit_set_seat(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let unit = handle(args, 0);
    if unit == NONE {
        return Ok(VOID);
    }
    let offset = h.body_read(unit, Access::Unchecked, SEAT_RECORD, Width::Short)?.unwrap_or(0);
    let at = (offset as u16 as i16 as i32 as u32).wrapping_add(SEAT_MODE);
    h.body_write(unit, Access::Unchecked, at, Width::Long, args[1].0)?;
    Ok(VOID)
}

/// `0x002a8ee0` (`player_enable_input`): the disabled byte is 1 when the
/// argument is 0.
fn player_enable_input(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_input_disabled(u8::from(args[0].0 as u8 == 0))?;
    Ok(VOID)
}

/// `0x002a8f30` (`player_disable_movement`): the argument byte as it is.
fn player_disable_movement(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_movement_disabled(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002a8fc0` (`player_camera_control`): bit 0 of the camera flags is
/// set for a false argument and cleared for a true one; answers the
/// argument byte.
fn player_camera_control(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let on = args[0].0 as u8;
    let flags = h.action_word(ActionWord::Camera)?;
    h.set_action_word(ActionWord::Camera, if on == 0 { flags | 1 } else { flags & !1 })?;
    Ok(Cell(u32::from(on)))
}

/// `0x002a9020` (`player_action_test_reset`): held and asked cleared.
fn action_test_reset(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_action_word(ActionWord::Held, 0)?;
    h.set_action_word(ActionWord::Asked, 0)?;
    Ok(VOID)
}

fn held_bit(h: &mut dyn Host, mask: u32) -> HostResult<Cell> {
    Ok(answer(h.action_word(ActionWord::Held)? & mask != 0))
}

/// `0x002a9070`.
fn test_primary_trigger(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    held_bit(h, held::PRIMARY_TRIGGER)
}

/// `0x002a90a0`.
fn test_grenade_trigger(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    held_bit(h, held::GRENADE_TRIGGER)
}

/// `0x002a90d0`.
fn test_vision_trigger(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    held_bit(h, held::VISION_TRIGGER)
}

/// `0x002a9190`.
fn test_melee(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    held_bit(h, held::MELEE)
}

/// `0x002a9520`.
fn test_lookstick_forward(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    held_bit(h, held::LOOKSTICK_FORWARD)
}

/// `0x002a9550`: bit 0 of the held word's top byte.
fn test_lookstick_backward(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    held_bit(h, held::LOOKSTICK_BACKWARD)
}

/// An action the script asks about: its bit is set in asked and latched,
/// and the answer is whether it is held.
fn ask(h: &mut dyn Host, bit: u32) -> HostResult<Cell> {
    for word in [ActionWord::Asked, ActionWord::Latched] {
        let value = h.action_word(word)?;
        h.set_action_word(word, value | bit)?;
    }
    held_bit(h, bit)
}

/// `0x002a9200` (`player_action_test_accept`).
fn test_accept(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    ask(h, held::ACCEPT)
}

/// `0x002a9240` (`player_action_test_cancel`).
fn test_cancel(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    ask(h, held::CANCEL)
}

/// A held-bit test: whether any bit of `mask` is held; the answer is a
/// boolean byte.
macro_rules! held_test {
    ($(#[$doc:meta])* $name:ident, $mask:expr) => {
        $(#[$doc])*
        fn $name(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
            held_bit(h, $mask)
        }
    };
}

held_test!(
    /// `0x002a9040`.
    held_bit_1, 1 << 1
);
held_test!(
    /// `0x002a9100`.
    held_bit_9, 1 << 9
);
held_test!(
    /// `0x002a9130`.
    held_bit_7, 1 << 7
);
held_test!(
    /// `0x002a9160`.
    held_bit_8, 1 << 8
);
held_test!(
    /// `0x002a9280`.
    held_bit_10, 1 << 10
);
held_test!(
    /// `0x002a92b0`.
    held_bit_11, 1 << 11
);
held_test!(
    /// `0x002a92e0`.
    held_bit_12, 1 << 12
);
held_test!(
    /// `0x002a9310`.
    held_bit_13, 1 << 13
);
held_test!(
    /// `0x002a93a0`.
    held_bit_18, 1 << 0x12
);
held_test!(
    /// `0x002a93d0`.
    held_bit_19, 1 << 0x13
);

/// `0x002a91c0`: bit 0 is asked and latched, and answers whether it is held.
fn ask_bit_0(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    ask(h, 1)
}

/// `0x002a8e90`: the block's four per-player slots reset (a byte cleared
/// and a short set to -1 in each).
fn action_slots_reset(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.reset_action_slots()?;
    Ok(VOID)
}

/// Whether any player's unit holds exactly 1.0 at body `+at` (an equal
/// compare: NaN is not equal).
fn any_player_float_is_one(h: &mut dyn Host, at: u32) -> HostResult<Cell> {
    for unit in h.player_units()? {
        let bits = h.body_read(unit, Access::Unchecked, at, Width::Long)?.unwrap_or(0);
        if f32::from_bits(bits) == 1.0 {
            return Ok(Cell(1));
        }
    }
    Ok(Cell(0))
}

/// `0x002a8f80` (callee `0x0014ed80`).
fn any_player_264(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    any_player_float_is_one(h, 0x264)
}

/// `0x002a8fa0` (callee `0x0014ece0`).
fn any_player_2b0(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    any_player_float_is_one(h, 0x2b0)
}

/// A look begin: the look latch bits set, and the held bit for the
/// direction.
fn look_begin(h: &mut dyn Host, direction: u32) -> HostResult<Cell> {
    let latched = h.action_word(ActionWord::Latched)?;
    h.set_action_word(ActionWord::Latched, latched | LATCH_LOOK)?;
    let held = h.action_word(ActionWord::Held)?;
    h.set_action_word(ActionWord::Held, held | direction)?;
    Ok(VOID)
}

/// `0x002a9470` (`player_action_test_look_up_begin`).
fn look_up_begin(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    look_begin(h, held::LOOK_UP)
}

/// `0x002a94b0` (`player_action_test_look_down_begin`).
fn look_down_begin(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    look_begin(h, held::LOOK_DOWN)
}

/// `0x002a94f0` (`player_action_test_look_pitch_end`): the look latch
/// bits cleared.
fn look_pitch_end(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let latched = h.action_word(ActionWord::Latched)?;
    h.set_action_word(ActionWord::Latched, latched & !LATCH_LOOK)?;
    Ok(VOID)
}

/// `0x002aa7a0` (`hud_show_training_text`).
fn hud_show_training_text(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_training_text_shown(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002aa840` (`hud_enable_training`).
fn hud_enable_training(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_training_enabled(args[0].0 as u8)?;
    Ok(VOID)
}
