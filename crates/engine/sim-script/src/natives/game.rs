//! The game's own state: mode and difficulty, the save and revert
//! requests, the flashlight rule, the objectives block (builtins at
//! `0x2a8d30`..`0x2ac3a0`). Each body is checked against its evaluator's
//! disassembly (`h2 disasm`); the address is in its doc.
use super::{Body, Host, HostResult, Spec, VOID, answer};
use hs::vm::Cell;

/// The campaign's game mode (game globals `+8`).
pub const MODE_CAMPAIGN: u32 = 1;

/// Game state the script builtins read and write. Offsets are the guest
/// adapter's business; each method names the retail field it stands for.
pub trait GameHost {
    /// The game globals' mode word (`+8`).
    fn game_mode(&mut self) -> HostResult<u32>;
    /// The difficulty short (`+0x132`), as stored.
    fn difficulty(&mut self) -> HostResult<u16>;
    /// The co-op byte (`+0x134`), as stored.
    fn cooperative(&mut self) -> HostResult<u8>;
    /// The playtest byte (`+0x130`), as stored.
    fn playtest(&mut self) -> HostResult<u8>;
    /// The structure BSP index word (`0x004686c4`).
    fn bsp_index(&mut self) -> HostResult<u16>;
    /// The game globals' state byte (`+0xc`), as stored.
    fn game_state_byte(&mut self) -> HostResult<u8>;
    /// The tick rate short, `game_time + 2`.
    fn ticks_per_second(&mut self) -> HostResult<i16>;
    /// The tick count, `game_time + 8`.
    fn game_time(&mut self) -> HostResult<i32>;
    /// Whether game globals exist and their `+0x1120` byte is set (the
    /// gate the flashlight rule stamps its tick by).
    fn time_gate(&mut self) -> HostResult<bool>;
    /// Ask for a revert: the three request bytes at `0x00547f6f`, `75`, `74`.
    fn request_revert(&mut self) -> HostResult<()>;
    /// The flashlight-allowed byte (`[[0x005107e8]]`), as stored.
    fn flashlights_allowed(&mut self) -> HostResult<u8>;
    /// Store it.
    fn set_flashlights_allowed(&mut self, allowed: u8) -> HostResult<()>;
    /// The tick the flag changed (`[[0x005107e8] + 4]`).
    fn set_flashlight_stamp(&mut self, tick: i32) -> HostResult<()>;
    /// The save level word (`0x004701ec`): 0 none, 1 save, 2 no timeout,
    /// 3 immediate, 4 cinematic skip.
    fn save_level(&mut self) -> HostResult<i32>;
    /// Start a save: the level, the progress word (`0x004701f0`) and the
    /// sub-state short (`0x004701f8`) cleared, the start tick (`0x004701f4`).
    fn start_save(&mut self, level: i32, tick: i32) -> HostResult<()>;
    /// Drop the request: the level word 0.
    fn cancel_save(&mut self) -> HostResult<()>;
    /// The save-in-flight byte (`0x00547f70`), as stored.
    fn saving_byte(&mut self) -> HostResult<u8>;
    /// The tick of the last revert (`0x004e6090`).
    fn reverted_tick(&mut self) -> HostResult<i32>;
    /// Zero the objectives block's five states (`[0x00502248]`).
    fn clear_objectives(&mut self) -> HostResult<()>;
    /// Set the block's first `count` states to 2, finished.
    fn finish_objectives(&mut self, count: usize) -> HostResult<()>;
    /// A byte of the scene block (`[0x004de2f4]`).
    fn set_scene_byte(&mut self, at: u32, value: u8) -> HostResult<()>;
    /// The flashlight record's mode byte (`[[0x005107e8] + 8]`).
    fn set_flashlight_mode(&mut self, value: u8) -> HostResult<()>;
    /// The scenario's structure BSP count (`[[0x004e0350] + 0x210]`).
    fn bsp_count(&mut self) -> HostResult<i32>;
    /// The pending-switch byte (`0x00547f73`), as stored.
    fn bsp_switch_pending(&mut self) -> HostResult<u8>;
    /// The requested BSP (`0x00547f78`) then the pending byte (`0x00547f73`).
    fn set_bsp_switch(&mut self, bsp: u16, pending: u8) -> HostResult<()>;
    /// Free the scripted message slots for every local user.
    fn clear_scripted_hud_messages(&mut self) -> HostResult<()>;
    /// What `0x0012b850` does in the campaign after it records a request:
    /// the player notice (`0x0024cdaf`, `0x001a0180`, `0x0024cbee`).
    fn bsp_switch_notice(&mut self, bsp: u16, pending: u8) -> HostResult<()>;

}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_2060, "scene_flags_01", scene_flags_01),
    Spec::new(0x002a_2080, "scene_flags_11", scene_flags_11),
    Spec::new(0x002a_37f0, "scene_byte_80", scene_byte_80),
    Spec::new(0x002a_3840, "scene_byte_81", scene_byte_81),
    Spec::new(0x002a_4660, "scene_byte_82_not", scene_byte_82),
    Spec::new(0x002a_2ea0, "flashlight_mode_set", flashlight_mode),
    Spec::new(0x002a_8d30, "game_difficulty_get", difficulty_get as Body),
    Spec::new(0x002a_8d70, "game_difficulty_get_real", difficulty_get_real),
    Spec::new(0x002a_95c0, "structure_bsp_index", structure_bsp_index),
    Spec::new(0x002a_9580, "switch_bsp_by_name", switch_bsp),
    Spec::new(0x002a_9a30, "game_is_cooperative", is_cooperative),
    Spec::new(0x002a_9a70, "game_is_playtest", is_playtest),
    Spec::new(0x002a_9a10, "game_revert", revert),
    Spec::new(0x002a_9aa0, "game_can_use_flashlights", can_use_flashlights),
    Spec::new(0x002a_9c30, "game_save", save),
    Spec::new(0x002a_9c70, "game_save_cancel", save_cancel),
    Spec::new(0x002a_9c90, "game_save_no_timeout", save_no_timeout),
    Spec::new(0x002a_9cd0, "game_save_immediate", save_immediate),
    Spec::new(0x002a_c3a0, "game_save_cinematic_skip", save_cinematic_skip),
    Spec::new(0x002a_9d10, "game_saving", saving),
    Spec::new(0x002a_9d40, "game_reverted", reverted),
    Spec::new(0x002a_b7a0, "objectives_clear", objectives_clear),
    Spec::new(0x002a_b810, "objectives_finish_up_to", objectives_finish_up_to),
];

/// `0x002a8d30` (`game_difficulty_get`): the stored difficulty when the
/// mode is the campaign's and it is above 1 (signed), else 1.
fn difficulty_get(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let mut value = 1;
    if h.game_mode()? == MODE_CAMPAIGN {
        let held = h.difficulty()?;
        if held as i16 > 1 {
            value = held;
        }
    }
    Ok(Cell(u32::from(value)))
}

/// `0x002a8d70` (`game_difficulty_get_real`): the stored difficulty as it
/// is, in the campaign; else 1.
fn difficulty_get_real(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let value = if h.game_mode()? == MODE_CAMPAIGN { h.difficulty()? } else { 1 };
    Ok(Cell(u32::from(value)))
}

/// `0x002a95c0` (`structure_bsp_index`).
fn structure_bsp_index(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(u32::from(h.bsp_index()?)))
}

/// `0x002a9580` (`switch_bsp_by_name`, `0x0012b850` on the short): a
/// negative index or one at the scenario's BSP count is dropped. The
/// current BSP is a cancel: nothing unless a switch is pending, and then
/// the request is stored with the pending byte 0. Any other BSP is stored
/// with the pending byte 1. In the campaign the notice follows either.
fn switch_bsp(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let bsp = args[0].0 as u16;
    if (bsp as i16) < 0 || i32::from(bsp as i16) >= h.bsp_count()? {
        return Ok(VOID);
    }
    let pending = if bsp == h.bsp_index()? {
        if h.bsp_switch_pending()? == 0 {
            return Ok(VOID);
        }
        0
    } else {
        1
    };
    h.set_bsp_switch(bsp, pending)?;
    if h.game_mode()? == MODE_CAMPAIGN {
        h.bsp_switch_notice(bsp, pending)?;
    }
    Ok(VOID)
}

/// `0x002a9a30` (`game_is_cooperative`): the campaign with its co-op byte
/// set.
fn is_cooperative(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    Ok(answer(h.game_mode()? == MODE_CAMPAIGN && h.cooperative()? != 0))
}

/// `0x002a9a70` (`game_is_playtest`): the playtest byte, as stored.
fn is_playtest(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(u32::from(h.playtest()?)))
}

/// `0x002a9a10` (`game_revert`).
fn revert(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.request_revert()?;
    Ok(VOID)
}

/// `0x002a9aa0` (`game_can_use_flashlights`): a changed byte is stored and
/// stamped with this tick, or with 0 when the game globals are absent or
/// their gate byte is clear. An unchanged byte touches nothing.
fn can_use_flashlights(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let allowed = args[0].0 as u8;
    if h.flashlights_allowed()? != allowed {
        h.set_flashlights_allowed(allowed)?;
        let stamp = if h.time_gate()? { h.game_time()? } else { 0 };
        h.set_flashlight_stamp(stamp)?;
    }
    Ok(VOID)
}

/// A save request of `level`: taken only when the level word is below it
/// (signed), so a stronger request in flight stays.
fn request_save(h: &mut dyn Host, level: i32) -> HostResult<Cell> {
    if h.save_level()? < level {
        let tick = h.game_time()?;
        h.start_save(level, tick)?;
    }
    Ok(VOID)
}

/// `0x002a9c30` (`game_save`).
fn save(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    request_save(h, 1)
}

/// `0x002a9c90` (`game_save_no_timeout`).
fn save_no_timeout(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    request_save(h, 2)
}

/// `0x002a9cd0` (`game_save_immediate`).
fn save_immediate(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    request_save(h, 3)
}

/// `0x002ac3a0` (`game_save_cinematic_skip`).
fn save_cinematic_skip(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    request_save(h, 4)
}

/// `0x002a9c70` (`game_save_cancel`).
fn save_cancel(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.cancel_save()?;
    Ok(VOID)
}

/// `0x002a9d10` (`game_saving`): the in-flight byte or a level in force.
fn saving(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    Ok(answer(h.saving_byte()? != 0 || h.save_level()? != 0))
}

/// `0x002a9d40` (`game_reverted`): the last revert was this tick.
fn reverted(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    Ok(answer(h.reverted_tick()? == h.game_time()?))
}

/// `0x002ab7a0` (`objectives_clear`).
fn objectives_clear(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.clear_objectives()?;
    Ok(VOID)
}

/// `0x002ab810` (`objectives_finish_up_to`): objectives 0 through `n`
/// finished, for `n` in 0..=4; any other `n` changes nothing.
fn objectives_finish_up_to(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let n = args[0].long();
    if (0..=4).contains(&n) {
        h.finish_objectives(n as usize + 1)?;
    }
    Ok(VOID)
}

/// `0x002a2060`: scene bytes `+1` set and `+2` clear.
fn scene_flags_01(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(1, 1)?;
    h.set_scene_byte(2, 0)?;
    Ok(VOID)
}

/// `0x002a2080`: scene bytes `+1` and `+2` set.
fn scene_flags_11(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(1, 1)?;
    h.set_scene_byte(2, 1)?;
    Ok(VOID)
}

/// `0x002a37f0`: scene byte `+0x80`, the argument byte as it is.
fn scene_byte_80(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(0x80, args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002a3840`: scene byte `+0x81`, as it is.
fn scene_byte_81(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(0x81, args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002a4660`: scene byte `+0x82`, set when the argument byte is 0.
fn scene_byte_82(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(0x82, u8::from(args[0].0 as u8 == 0))?;
    Ok(VOID)
}

/// `0x002a2ea0`: the flashlight mode byte takes the argument byte, which is
/// the answer.
fn flashlight_mode(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let value = args[0].0 as u8;
    h.set_flashlight_mode(value)?;
    Ok(Cell(u32::from(value)))
}
