//! Units, and the players that drive them: seats, the player input and
//! action-test block, the training HUD flags (builtins at `0x2a3ce0`,
//! `0x2a8ee0`..`0x2a9550`, `0x2aa7a0`, `0x2aa840`). Each body is checked
//! against its evaluator's disassembly (`h2 disasm`).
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
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_3ce0, "unit_in_vehicle", unit_in_vehicle as Body),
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
];

/// `0x002a3ce0` (`unit_in_vehicle`): the seat word is not 0xffff; 0 for none.
fn unit_in_vehicle(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let unit = handle(args, 0);
    if unit == NONE {
        return Ok(Cell(0));
    }
    Ok(answer(h.unit_seat(unit)? != 0xffff))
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
