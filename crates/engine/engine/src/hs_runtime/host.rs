//! The guest's side of `sim_script::natives`: the area host traits over
//! guest memory, with the retail offsets each body's evaluator uses
//! (docs/formats/hs/hs_vm.md, "Builtins in Rust"). A store that gets a typed
//! API takes its methods from here, one trait at a time; the bodies do not
//! change.
//!
//! Every method names the guest field it reads or writes in its comment.
//! A fault is kept whole and answered as `sim_script::natives::Fault`;
//! [`super::builtins::run`] hands the memory fault back to the segment.
mod bsp_notice;
mod campaign;
#[cfg(feature = "runtime-glue")]
pub mod eye;
mod function_variables;
mod generated;
mod hand_calls;
mod hud_timer;
mod leaves;
pub use leaves::try_set_object_function;
mod unit_actions;
mod unit_lists;

pub(super) use leaves::{DeviceStep, apply_device_step, device_trigger_kind};
pub(super) use unit_lists::record_prediction;

use super::{COUNT, FIRST, GAME_GLOBALS, GuestEngine, NODE_NEXT, NODE_OBJECT, NODES, OBJECTS, ai, builtins};
use crate::players_phases::{PLAYER_SIZE, PLAYERS, UNIT};
use guest_layout::datum::DatumArray;
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_script::natives::cinematic::BlurSide;
use sim_script::natives::{
    Fault, HostResult, NONE, ai::{AiHost, Counts}, camera::CameraHost, cinematic::CinematicHost, game::GameHost,
    object::{Access, ObjectHost, Vitality, Width}, player::PlayerHost, sound::SoundHost, unit::{ActionWord, UnitHost},
    volume::VolumeHost, cs::CommandScriptHost, world::WorldHost,
};

/// The time globals (`[[0x00510c54] + 8]` the tick, `+4` the tick length).
const TIME: u32 = 0x0051_0c54;
/// The cinematic block, the camera clock, the flashlight record.
const CINEMATIC: u32 = 0x0051_0c50;
/// The HUD fade block pointer (words `+0x1d8` from, `+0x1dc` to, `+0x1e0` step;
/// the shown byte `+0x1d2`).
const HUD_FADE: u32 = 0x0051_0c4c;
const HUD_SHOWN: u32 = 0x1d2;
/// The HUD flags block pointer (the help text's shown byte at `+1`).
const HUD_FLAGS: u32 = 0x0051_0c98;
const HELP_SHOWN: u32 = 1;
/// The shared HUD block pointer (`+0x1380` the start tick, `+0x1384` the
/// on byte), and the breakable surface block pointer: `0x1080` words and one
/// byte are set to -1 by its reset.
const HUD_GLOBALS: u32 = 0x0050_23f4;
const BREAKABLE_SURFACES: u32 = 0x004e_d280;
const BREAKABLE_RESET: usize = 0x1080 * 4 + 1;
/// The scenario pointer (`+0x210`: the structure BSP count), and the pending
/// structure BSP switch: the request word and the pending byte.
const SCENARIO: u32 = 0x004e_0350;
const BSP_REQUEST: u32 = 0x0054_7f78;
const BSP_PENDING: u32 = 0x0054_7f73;
const CAMERA_CLOCK: u32 = 0x0051_0c6c;
const FLASHLIGHT: u32 = 0x0051_07e8;
/// The scene block pointer.
const SCENE: u32 = 0x004d_e2f4;
/// The structure BSP index word.
const BSP_INDEX: u32 = 0x0046_86c4;
/// The save request words and revert stamp.
const SAVE_LEVEL: u32 = 0x0047_01ec;
const SAVE_PROGRESS: u32 = 0x0047_01f0;
const SAVE_TICK: u32 = 0x0047_01f4;
const SAVE_STATE: u32 = 0x0047_01f8;
const SAVING: u32 = 0x0054_7f70;
const REVERTED_TICK: u32 = 0x004e_6090;
/// The objectives block pointer.
const OBJECTIVES: u32 = 0x0050_2248;
/// The device-group pool.
const DEVICE_GROUPS: u32 = 0x004e_0328;
/// The player action-test block and the player-control block.
const ACTION_BLOCK: u32 = 0x004e_d284;
const PLAYER_CONTROL: u32 = 0x004e_8c20;
/// The HUD globals, the AI globals, the sound globals.
const HUD: u32 = 0x0051_e9c0;
const AI_GLOBALS: u32 = 0x004f_55d0;
const SOUND_GLOBALS: u32 = 0x004e_d288;
/// The texture camera's block and enable byte, the camera settings and the
/// bloom override pointers.
const TEXTURE_CAMERA: u32 = 0x004b_9970;
const TEXTURE_CAMERA_BYTES: usize = 0x30;
const TEXTURE_CAMERA_ENABLE: u32 = 0x0050_93fc;
const CAMERA_SETTINGS: u32 = 0x0050_93e0;
/// The crossfade's double (`fld qword`) and the real stored at `+0x174`.
const CROSSFADE_BASE: u32 = 0x0048_58a0;
const CROSSFADE_WINDOW: u32 = 0x0045_dbc0;
/// The render state record pointer (`[0x0050934c]`).
const RENDER_STATE: u32 = 0x0050_934c;
const BLOOM_OVERRIDE: u32 = 0x0050_93e4;

/// The effect blocks: the fade and player effect block pointer, the
/// player-control block's fade colour words, the rumble block pointer, the
/// physics globals pointer, the kill-volume bit set pointer and the
/// scenario pointer.
const EFFECT_BLOCK: u32 = 0x0051_0c5c;
const FADE_COLOUR: u32 = 0x004e_8c28;
const RUMBLE: u32 = 0x0050_2120;
const PHYSICS: u32 = 0x0051_e9c4;
const KILL_VOLUMES: u32 = 0x0051_e9c8;
/// The single bytes the render and sound flags live in.
const SCREEN_EFFECT_STOP_FLAG: u32 = 0x004b_5690;
const SCREEN_EFFECT_STOP_DONE: u32 = 0x004b_569d;
const LIGHTMAP_SHADOWS: u32 = 0x0050_9415;
const CACHE_BLOCK: u32 = 0x004e_a936;
const ICE_CREAM: u32 = 0x004f_55dc;
/// The command script array, the current script's index, the actor
/// array's index word and the actor array.
const COMMAND_SCRIPTS: u32 = 0x0050_2408;
const COMMAND_SCRIPT_CURRENT: u32 = 0x0050_2410;
const COMMAND_SCRIPT_ACTOR: u32 = 0x0050_240c;
const ACTORS: u32 = 0x004f_55f0;

/// Game globals fields.
const GAME_MODE: u32 = 8;
const GAME_DIFFICULTY: u32 = 0x132;
const GAME_COOPERATIVE: u32 = 0x134;
const GAME_PLAYTEST: u32 = 0x130;
const GAME_TIME_GATE: u32 = 0x1120;
const GAME_PVS_ENABLE: u32 = 0x11fa;
const GAME_PVS_OBJECT: u32 = 0x11fc;

/// Object body fields.
const BODY_PARENT: u32 = 0x14;
const BODY_FLAGS: u32 = 4;
const BODY_PHANTOM: u32 = 0xc1;
const BODY_SHIELD_MAX: u32 = 0xe8;
const BODY_HEALTH: u32 = 0xec;
const BODY_SHIELD: u32 = 0xf0;
const BODY_STUN: u32 = 0x104;
const BODY_DEPLETED: u32 = 0x10a;
const BODY_CANNOT_DIE: u32 = 0x10b;
const BODY_DEVICE_POSITION: u32 = 0x140;
const BODY_UNIT_SEAT: u32 = 0x1fc;
/// `flags` bit: deleted when deactivated.
const DELETED_WHEN_DEACTIVATED: u32 = 0x2_0000;

/// A chain longer than the list pool could hold is a cycle.
const CHAIN_LIMIT: usize = 1 << 16;

/// Guest memory as the host of the ported builtins.
pub struct GuestHost<'a> {
    m: &'a mut dyn GuestMemory,
    /// The first memory fault, whole.
    pub fault: Option<MemFault>,
    /// The object a body asked to delete, which stopped it
    /// ([`Self::delete_object`]).
    pub deleting: Option<u32>,
    /// First unvisited slot of a sweep resumed after a guest delete.
    pub object_cursor: u16,
    /// A body asked to park its calling thread
    /// ([`CommandScriptHost::park_thread`]).
    pub parked: bool,
}

impl<'a> GuestHost<'a> {
    pub fn new(m: &'a mut dyn GuestMemory) -> Self {
        Self { m, fault: None, deleting: None, object_cursor: 0, parked: false }
    }

    fn fail(&mut self, e: MemFault) -> Fault {
        let fault = Fault { at: e.addr, write: e.write };
        self.fault.get_or_insert(e);
        fault
    }

    /// Run a memory access, keeping its fault.
    fn at<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> HostResult<T> {
        f(&mut *self.m).map_err(|e| self.fail(e))
    }
}

/// The body of the object a handle's index names, with no salt or bound
/// check (the evaluators that skip `0x000badc0`).
pub(super) fn unchecked_body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

/// `0x000badc0(handle, -1)`: the object's body, or 0.
fn checked_body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    typed_body(m, handle, u32::MAX)
}

/// `0x000badc0(handle, types)`: the object's body when the salt and the
/// pool's bound hold and `1 << type` (the type byte `+3` of its datum, the
/// count taken mod 32) is in `types`; else 0.
pub(super) fn typed_body(m: &dyn GuestMemory, handle: u32, types: u32) -> Result<u32, MemFault> {
    if handle == NONE {
        return Ok(0);
    }
    let array = m.u32(OBJECTS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.i32(array.wrapping_add(0x38))? {
        return Ok(0);
    }
    let at = m.u32(array.wrapping_add(0x24))?.wrapping_mul(index).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let salt = m.u16(at)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(0);
    }
    if types & (1u32 << (m.u8(at.wrapping_add(3))? & 31)) == 0 {
        return Ok(0);
    }
    m.u32(at.wrapping_add(8))
}

/// The body `access` reaches, 0 for none.
fn reach(m: &dyn GuestMemory, object: u32, access: Access) -> Result<u32, MemFault> {
    match access {
        Access::Unchecked => unchecked_body(m, object),
        Access::Checked(types) => typed_body(m, object, types),
    }
}

/// A vitality read: no object, the depleted flag (bit 2 of the byte at
/// `+0x10a`), or the float at `field`.
fn vitality(m: &dyn GuestMemory, handle: u32, field: u32) -> Result<Vitality, MemFault> {
    let body = checked_body(m, handle)?;
    if body == 0 {
        return Ok(Vitality::NoObject);
    }
    if m.u8(body.wrapping_add(BODY_DEPLETED))? >> 2 & 1 != 0 {
        return Ok(Vitality::Depleted);
    }
    Ok(Vitality::Value(m.u32(body.wrapping_add(field))?))
}

/// A pointer-held record: the word at `global`, then the field.
fn record(m: &dyn GuestMemory, global: u32, field: u32) -> Result<u32, MemFault> {
    Ok(m.u32(global)?.wrapping_add(field))
}

/// The in-cinematic byte (`[0x00510c50] + 5`) as the guest holds it, `None`
/// before the cinematic block exists.
#[cfg(any(feature = "runtime-glue", test))]
pub fn in_cinematic(m: &dyn GuestMemory) -> Option<bool> {
    let block = m.u32(CINEMATIC).ok().filter(|b| *b != 0)?;
    Some(m.u8(block.wrapping_add(5)).ok()? != 0)
}

/// Tell the [`on_cinematic`](super::on_cinematic) watchers what the guest's
/// in-cinematic byte now holds. A checkpoint revert puts the byte back as
/// the save had it without `cinematic_start` or `cinematic_stop` running (a
/// skipped cutscene that began after its save is passed over by the restored
/// script, so its own `cinematic_stop` never runs), so the watchers' last
/// word is stale until this runs. Returns what the byte holds.
#[cfg(any(feature = "runtime-glue", test))]
pub fn resync_cinematic(m: &dyn GuestMemory) -> Option<bool> {
    let on = in_cinematic(m)?;
    super::cinematic_changed(on);
    Some(on)
}

impl GameHost for GuestHost<'_> {
    /// Game globals `+8`.
    fn game_mode(&mut self) -> HostResult<u32> {
        self.at(|m| m.u32(record(m, GAME_GLOBALS, GAME_MODE)?))
    }
    /// Game globals `+0x132`.
    fn difficulty(&mut self) -> HostResult<u16> {
        self.at(|m| m.u16(record(m, GAME_GLOBALS, GAME_DIFFICULTY)?))
    }
    /// Game globals `+0x134`.
    fn cooperative(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(record(m, GAME_GLOBALS, GAME_COOPERATIVE)?))
    }
    /// Game globals `+0x130`.
    fn playtest(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(record(m, GAME_GLOBALS, GAME_PLAYTEST)?))
    }
    fn bsp_index(&mut self) -> HostResult<u16> {
        self.at(|m| m.u16(BSP_INDEX))
    }
    /// `[[0x00510c54] + 2]`.
    fn ticks_per_second(&mut self) -> HostResult<i16> {
        self.at(|m| m.u16(record(m, TIME, 2)?).map(|v| v as i16))
    }
    /// `[[0x00510c54] + 8]`.
    fn game_time(&mut self) -> HostResult<i32> {
        self.at(|m| m.i32(record(m, TIME, 8)?))
    }
    /// The globals pointer is not null and its `+0x1120` byte is set.
    fn time_gate(&mut self) -> HostResult<bool> {
        self.at(|m| {
            let game = m.u32(GAME_GLOBALS)?;
            Ok(game != 0 && m.u8(game.wrapping_add(GAME_TIME_GATE))? != 0)
        })
    }
    fn request_revert(&mut self) -> HostResult<()> {
        self.at(crate::game_seam::save::request_revert)
    }
    fn flashlights_allowed(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(m.u32(FLASHLIGHT)?))
    }
    fn set_flashlights_allowed(&mut self, allowed: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(m.u32(FLASHLIGHT)?, allowed))
    }
    fn set_flashlight_stamp(&mut self, tick: i32) -> HostResult<()> {
        self.at(|m| m.set_i32(record(m, FLASHLIGHT, 4)?, tick))
    }
    fn save_level(&mut self) -> HostResult<i32> {
        self.at(|m| m.i32(SAVE_LEVEL))
    }
    fn start_save(&mut self, level: i32, tick: i32) -> HostResult<()> {
        self.at(|m| {
            m.set_i32(SAVE_LEVEL, level)?;
            m.set_u32(SAVE_PROGRESS, 0)?;
            m.set_i32(SAVE_TICK, tick)?;
            m.set_u16(SAVE_STATE, 0)
        })
    }
    fn cancel_save(&mut self) -> HostResult<()> {
        self.at(|m| m.set_u32(SAVE_LEVEL, 0))
    }
    fn saving_byte(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(SAVING))
    }
    fn reverted_tick(&mut self) -> HostResult<i32> {
        self.at(|m| m.i32(REVERTED_TICK))
    }
    fn clear_objectives(&mut self) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(OBJECTIVES)?;
            (0..5).try_for_each(|i| m.set_u32(block.wrapping_add(i * 4), 0))
        })
    }
    /// Game globals `+0xc`.
    fn game_state_byte(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(record(m, GAME_GLOBALS, 0xc)?))
    }
    fn set_scene_byte(&mut self, at: u32, value: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, SCENE, at)?, value))
    }
    fn set_flashlight_mode(&mut self, value: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, FLASHLIGHT, 8)?, value))
    }
    fn bsp_count(&mut self) -> HostResult<i32> {
        self.at(|m| m.i32(record(m, SCENARIO, 0x210)?))
    }
    fn bsp_switch_pending(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(BSP_PENDING))
    }
    fn set_bsp_switch(&mut self, bsp: u16, pending: u8) -> HostResult<()> {
        self.at(|m| {
            m.set_u16(BSP_REQUEST, bsp)?;
            m.set_u8(BSP_PENDING, pending)
        })
    }
    fn clear_scripted_hud_messages(&mut self) -> HostResult<()> {
        self.at(|m| bsp_notice::clear_messages(m))
    }
    fn bsp_switch_notice(&mut self, bsp: u16, pending: u8) -> HostResult<()> {
        let _ = bsp;
        self.at(|m| bsp_notice::send(m, pending))
    }
    fn finish_objectives(&mut self, count: usize) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(OBJECTIVES)?;
            (0..count as u32).try_for_each(|i| m.set_u32(block.wrapping_add(i * 4), 2))
        })
    }
}

impl ObjectHost for GuestHost<'_> {
    /// The list's node chain from its record's `+8`, each node's object
    /// (`+4`) and next (`+8`), up to the first none object.
    fn list_objects(&mut self, list: u32) -> HostResult<Vec<u32>> {
        self.at(|m| {
            let mut node = m.u32(GuestEngine::list(m, list)?.wrapping_add(FIRST))?;
            let nodes = DatumArray::at(m.u32(NODES)?);
            let mut objects = Vec::new();
            while node != NONE && objects.len() < CHAIN_LIMIT {
                let at = nodes.element_addr(&*m, (node & 0xffff) as i32)?;
                let object = m.u32(at.wrapping_add(NODE_OBJECT))?;
                objects.push(object);
                if object == NONE {
                    break;
                }
                node = m.u32(at.wrapping_add(NODE_NEXT))?;
            }
            Ok(objects)
        })
    }
    /// The list record's count word (`+6`).
    fn list_count(&mut self, list: u32) -> HostResult<u16> {
        self.at(|m| m.u16(GuestEngine::list(m, list)?.wrapping_add(COUNT)))
    }
    fn object_health(&mut self, object: u32) -> HostResult<Vitality> {
        self.at(|m| vitality(m, object, BODY_HEALTH))
    }
    fn object_shield(&mut self, object: u32) -> HostResult<Vitality> {
        self.at(|m| vitality(m, object, BODY_SHIELD))
    }
    fn device_position(&mut self, device: u32) -> HostResult<u32> {
        self.at(|m| m.u32(unchecked_body(m, device)?.wrapping_add(BODY_DEVICE_POSITION)))
    }
    /// The group pool's data (`[[0x004e0328] + 0x44]`), 12 bytes a group,
    /// the float at `+4`.
    fn device_group_value(&mut self, group: u32) -> HostResult<u32> {
        self.at(|m| {
            let data = m.u32(record(m, DEVICE_GROUPS, 0x44)?)?;
            m.u32(data.wrapping_add((group & 0xffff).wrapping_mul(12)).wrapping_add(4))
        })
    }
    fn object_parent(&mut self, object: u32) -> HostResult<u32> {
        self.at(|m| m.u32(unchecked_body(m, object)?.wrapping_add(BODY_PARENT)))
    }
    fn set_hidden(&mut self, object: u32, hidden: bool) -> HostResult<()> {
        // The lights an unhide links make guest calls: the driver links them
        // and then records the prediction (`super::light_link`).
        if let Some(lights) = self.at(|m| unit_actions::set_attached(m, object, hidden))? {
            super::light_link::request(super::light_link::Relink { unit: object, lights });
        }
        Ok(())
    }
    fn set_phantom_power(&mut self, object: u32, on: bool) -> HostResult<()> {
        self.at(|m| {
            let at = unchecked_body(m, object)?.wrapping_add(BODY_PHANTOM);
            let byte = m.u8(at)?;
            m.set_u8(at, if on { byte | 4 } else { byte & !4 })
        })
    }
    fn set_cannot_die(&mut self, object: u32, on: bool) -> HostResult<()> {
        self.at(|m| {
            let at = unchecked_body(m, object)?.wrapping_add(BODY_CANNOT_DIE);
            let byte = m.u8(at)?;
            m.set_u8(at, if on { byte | 0x40 } else { byte & !0x40 })
        })
    }
    fn set_deleted_when_deactivated(&mut self, object: u32) -> HostResult<()> {
        self.at(|m| {
            let at = unchecked_body(m, object)?.wrapping_add(BODY_FLAGS);
            let flags = m.u32(at)?;
            m.set_u32(at, flags | DELETED_WHEN_DEACTIVATED)
        })
    }
    fn shield_maximum(&mut self, object: u32) -> HostResult<u32> {
        self.at(|m| m.u32(unchecked_body(m, object)?.wrapping_add(BODY_SHIELD_MAX)))
    }
    fn set_shield(&mut self, object: u32, bits: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(unchecked_body(m, object)?.wrapping_add(BODY_SHIELD), bits))
    }
    fn set_shield_stun(&mut self, object: u32, ticks: u16) -> HostResult<()> {
        self.at(|m| m.set_u16(unchecked_body(m, object)?.wrapping_add(BODY_STUN), ticks))
    }
    fn new_list(&mut self, objects: &[u32]) -> HostResult<u32> {
        self.at(|m| {
            let list = GuestEngine::new_list(m)?;
            if list != NONE {
                for &object in objects {
                    GuestEngine::append(m, list, object)?;
                }
            }
            Ok(list)
        })
    }
    /// `0x000baeb0` over the object pool: records of 12 bytes from the
    /// data (`+0x44`) up to the high-water word (`+0x38`); a record matches
    /// with a nonzero salt (`+0`) and its type bit (`+3`) in `types`. The
    /// handle is the salt over the index.
    fn object_next(&mut self, types: u32, cursor: u16) -> HostResult<Option<(u32, u16)>> {
        let cursor = cursor.max(self.object_cursor);
        self.at(|m| {
            let array = m.u32(OBJECTS)?;
            let bound = m.i32(array.wrapping_add(0x38))?;
            let data = m.u32(array.wrapping_add(0x44))?;
            let mut index = i32::from(cursor as i16);
            while index < bound {
                let at = data.wrapping_add((index as u32).wrapping_mul(12));
                let salt = m.u16(at)?;
                let next = (index + 1) as u16;
                if salt != 0 && types & (1u32 << (m.u8(at.wrapping_add(3))? & 31)) != 0 {
                    return Ok(Some(((u32::from(salt) << 16) | index as u32, next)));
                }
                index += 1;
            }
            Ok(None)
        })
    }
    /// The delete (`0x000b8540`) makes guest calls, so it runs between
    /// segments ([`super::delete`]): the body stops here, the object is
    /// named in [`Self::deleting`], and the driver deletes it and runs the
    /// body again (docs/formats/hs/hs_vm.md, "Builtins in Rust").
    fn delete_object(&mut self, object: u32) -> HostResult<()> {
        self.deleting = Some(object);
        Err(Fault { at: 0, write: false })
    }
    fn append_object(&mut self, list: u32, object: u32) -> HostResult<()> {
        self.at(|m| GuestEngine::append(m, list, object))
    }
    fn body_read(&mut self, object: u32, access: Access, at: u32, width: Width) -> HostResult<Option<u32>> {
        self.at(|m| {
            let body = reach(m, object, access)?;
            if body == 0 && matches!(access, Access::Checked(_)) {
                return Ok(None);
            }
            let at = body.wrapping_add(at);
            Ok(Some(match width {
                Width::Byte => u32::from(m.u8(at)?),
                Width::Short => u32::from(m.u16(at)?),
                Width::Long => m.u32(at)?,
            }))
        })
    }
    fn body_write(
        &mut self,
        object: u32,
        access: Access,
        at: u32,
        width: Width,
        value: u32,
    ) -> HostResult<bool> {
        self.at(|m| {
            let body = reach(m, object, access)?;
            if body == 0 && matches!(access, Access::Checked(_)) {
                return Ok(false);
            }
            let at = body.wrapping_add(at);
            match width {
                Width::Byte => m.set_u8(at, value as u8)?,
                Width::Short => m.set_u16(at, value as u16)?,
                Width::Long => m.set_u32(at, value)?,
            }
            Ok(true)
        })
    }
    fn object_position(&mut self, object: u32) -> HostResult<[u32; 3]> {
        self.at(|m| {
            let mut out = [0; 3];
            builtins::object_position(m, object, &mut out)?;
            Ok(out)
        })
    }
}

impl PlayerHost for GuestHost<'_> {
    /// The player pool's records (`PLAYER_SIZE` bytes, the unit at `+0x2c`),
    /// in table order.
    fn player_units(&mut self) -> HostResult<Vec<u32>> {
        self.at(|m| {
            let table = DatumArray::at(m.u32(PLAYERS)?);
            let mut units = Vec::new();
            let mut at = table.next_index(&*m, 0)?;
            while let Some(index) = at {
                let data = m.u32(table.addr.wrapping_add(guest_layout::datum::layout::DATA))?;
                let unit =
                    m.u32(data.wrapping_add(PLAYER_SIZE.wrapping_mul(index as u32)).wrapping_add(UNIT))?;
                if unit != NONE {
                    units.push(unit);
                }
                at = table.next_index(&*m, index + 1)?;
            }
            Ok(units)
        })
    }
}

impl VolumeHost for GuestHost<'_> {
    /// `0x0011c470` over the scenario's trigger-volume block (`+0x10c`).
    fn volume_holds(&mut self, volume: i32, object: u32) -> HostResult<bool> {
        self.at(|m| {
            let position = unchecked_body(m, object)?.wrapping_add(0x30);
            builtins::volume_contains(m, volume, position)
        })
    }
}

impl UnitHost for GuestHost<'_> {
    fn unit_riders(&mut self, unit: u32) -> HostResult<u32> {
        self.at(|m| hand_calls::unit_scripting_unit_riders(m, DatumHandle(unit)))
            .map(DatumHandle::raw)
    }
    fn unit_seat(&mut self, unit: u32) -> HostResult<u16> {
        self.at(|m| m.u16(unchecked_body(m, unit)?.wrapping_add(BODY_UNIT_SEAT)))
    }
    fn action_word(&mut self, word: ActionWord) -> HostResult<u32> {
        self.at(|m| m.u32(record(m, ACTION_BLOCK, action_offset(word))?))
    }
    fn set_action_word(&mut self, word: ActionWord, value: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, ACTION_BLOCK, action_offset(word))?, value))
    }
    fn set_input_disabled(&mut self, disabled: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, PLAYER_CONTROL, 6)?, disabled))
    }
    fn set_movement_disabled(&mut self, disabled: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, PLAYER_CONTROL, 7)?, disabled))
    }
    fn set_training_text_shown(&mut self, shown: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, HUD, 0x6c4)?, shown))
    }
    fn set_training_enabled(&mut self, enabled: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, HUD, 0x6c5)?, enabled))
    }
    fn reset_action_slots(&mut self) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(ACTION_BLOCK)?;
            for (byte, short) in [(0x9d, 0x42), (0x131, 0xd6), (0x1c5, 0x16a), (0x259, 0x1fe)] {
                m.set_u8(block.wrapping_add(byte), 0)?;
                m.set_u16(block.wrapping_add(short), 0xffff)?;
            }
            Ok(())
        })
    }
}

fn action_offset(word: ActionWord) -> u32 {
    match word {
        ActionWord::Held => 4,
        ActionWord::Asked => 8,
        ActionWord::Latched => 0xc,
        ActionWord::Camera => 0x10,
    }
}

impl AiHost for GuestHost<'_> {
    fn set_dialogue_enabled(&mut self, enabled: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, AI_GLOBALS, 0x20)?, enabled))
    }
    fn ai_counts(&mut self, ai: u32, mode: i16) -> HostResult<Counts> {
        self.at(|m| ai::counts(m, ai, mode))
    }
    fn ai_first_unit(&mut self, reference: u32) -> HostResult<u32> {
        self.at(|m| ai::first_unit(m, reference))
    }
    fn ai_objects(&mut self, reference: u32) -> HostResult<Vec<u32>> {
        self.at(|m| ai::object_list_from_ai(m, reference))
    }
    fn ai_vehicle(&mut self, reference: u32) -> HostResult<u32> {
        self.at(|m| ai::vehicle(m, reference))
    }
    fn ai_vehicle_from_start(&mut self, reference: u32) -> HostResult<u32> {
        self.at(|m| ai::vehicle_from_start(m, reference))
    }

}

impl CameraHost for GuestHost<'_> {
    // 0x2a8bb0 sets the camera mode, enable byte and full unit datum.
    fn camera_first_person(&mut self, unit: u32) -> HostResult<()> {
        self.at(|m| {
            let camera = m.u32(CAMERA_CLOCK)?;
            m.set_u16(camera.wrapping_add(2), 4)?;
            m.set_u8(camera.wrapping_add(1), 1)?;
            m.set_u32(camera.wrapping_add(0x3c), unit)
        })
    }
    fn camera_clock(&mut self) -> HostResult<i32> {
        self.at(|m| m.i32(record(m, CAMERA_CLOCK, 0x14)?))
    }
    fn tick_seconds(&mut self) -> HostResult<u32> {
        self.at(|m| m.u32(record(m, TIME, 4)?))
    }
    fn set_pvs_object(&mut self, object: u32) -> HostResult<()> {
        self.at(|m| {
            let game = m.u32(GAME_GLOBALS)?;
            m.set_u32(game.wrapping_add(GAME_PVS_OBJECT), object)?;
            m.set_u16(game.wrapping_add(GAME_PVS_ENABLE), 1)
        })
    }
    fn clear_pvs(&mut self) -> HostResult<()> {
        self.at(|m| m.set_u16(record(m, GAME_GLOBALS, GAME_PVS_ENABLE)?, 0))
    }
    fn texture_camera_off(&mut self) -> HostResult<()> {
        self.at(|m| {
            m.write(TEXTURE_CAMERA, &[0; TEXTURE_CAMERA_BYTES])?;
            m.set_u32(TEXTURE_CAMERA, NONE)?;
            m.set_u8(TEXTURE_CAMERA_ENABLE, 0)
        })
    }
    fn reset_camera_settings(&mut self) -> HostResult<()> {
        self.at(|m| {
            let settings = m.u32(CAMERA_SETTINGS)?;
            if settings == 0 {
                return Ok(());
            }
            m.write(settings, &[0; 0x3fc])?;
            for at in [0x180, 0x184, 0x188, 0x18c, 0x3f8] {
                m.set_u32(settings.wrapping_add(at), 0x3f80_0000)?;
            }
            m.set_u32(settings.wrapping_add(0x190), 0)
        })
    }
    fn clear_camera_clock_words(&mut self) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(CAMERA_CLOCK)?;
            (1..5).try_for_each(|i| m.set_u32(block.wrapping_add(i * 4), 0))
        })
    }
    fn has_camera_settings(&mut self) -> HostResult<bool> {
        self.at(|m| Ok(m.u32(CAMERA_SETTINGS)? != 0))
    }
    fn set_far_clip(&mut self, bits: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, CAMERA_SETTINGS, 0x194)?, bits))
    }
    fn set_near_clip(&mut self, bits: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, CAMERA_SETTINGS, 0x190)?, bits))
    }
    fn set_bloom_override(&mut self, enabled: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(m.u32(BLOOM_OVERRIDE)?, enabled))
    }
}

impl CinematicHost for GuestHost<'_> {
    fn title_index(&mut self, slot: u8) -> HostResult<i16> {
        self.at(|m| Ok(m.u16(record(m, CINEMATIC, 8 + 4 * u32::from(slot))?)? as i16))
    }
    fn set_title_index(&mut self, slot: u8, title: i16) -> HostResult<()> {
        self.at(|m| m.set_u16(record(m, CINEMATIC, 8 + 4 * u32::from(slot))?, title as u16))
    }
    fn set_title_elapsed(&mut self, slot: u8, ticks: i16) -> HostResult<()> {
        self.at(|m| m.set_u16(record(m, CINEMATIC, 10 + 4 * u32::from(slot))?, ticks as u16))
    }
    fn frame_time(&mut self) -> HostResult<f64> {
        self.at(|m| {
            let mut clock = [0; 8];
            m.read(CROSSFADE_BASE, &mut clock)?;
            Ok(f64::from_le_bytes(clock))
        })
    }
    fn set_focus(&mut self, focus: f32) -> HostResult<()> {
        self.at(|m| m.set_f32(record(m, CAMERA_SETTINGS, 0xd8)?, focus))
    }
    fn set_blur(&mut self, side: BlurSide, from: f32, to: f32, start: f32, end: f32) -> HostResult<()> {
        self.at(|m| {
            let offset = match side {
                BlurSide::Near => 0xdc,
                BlurSide::Far => 0xec,
            };
            let at = record(m, CAMERA_SETTINGS, offset)?;
            m.set_f32(at.wrapping_add(8), start)?;
            m.set_f32(at, from)?;
            m.set_f32(at.wrapping_add(4), to)?;
            m.set_f32(at.wrapping_add(12), end)
        })
    }
    fn bitmap_type(&mut self, bitmap: u32) -> HostResult<u16> {
        self.at(|m| m.u16(guest_layout::tags::tag_data_raw(m, bitmap)?))
    }
    fn bitmap_count(&mut self, bitmap: u32) -> HostResult<i32> {
        self.at(|m| m.i32(guest_layout::tags::tag_data_raw(m, bitmap)?.wrapping_add(0x44)))
    }
    fn set_environment_map_bitmap(&mut self, bitmap: u32) -> HostResult<()> {
        self.at(|m| {
            let settings = m.u32(CAMERA_SETTINGS)?;
            m.set_u8(settings.wrapping_add(0x1ac), 1)?;
            m.set_u32(settings.wrapping_add(0x1b0), bitmap)
        })
    }
    fn kill_recording(&mut self, unit: u32) -> HostResult<()> {
        self.at(|m| crate::tick_phases::recording_playback::kill(m, unit))
    }
    fn hud_fade(&mut self, target: u32, seconds: u32) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(HUD_FADE)?;
            if f32::from_bits(seconds) == 0.0 {
                m.set_u32(block.wrapping_add(0x1d8), target)?;
                m.set_u32(block.wrapping_add(0x1dc), target)?;
                return m.set_u32(block.wrapping_add(0x1e0), 0);
            }
            let ticks = crate::players_phases::leaves::seconds_to_ticks(&*m, seconds)? as i32;
            let from = f32::from_bits(m.u32(block.wrapping_add(0x1d8))?);
            m.set_u32(block.wrapping_add(0x1dc), target)?;
            let step = (f32::from_bits(target) - from) / ticks.max(1) as f32;
            m.set_u32(block.wrapping_add(0x1e0), step.to_bits())
        })
    }
    fn set_skip(&mut self, skipping: bool) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, CINEMATIC, 6)?, u8::from(skipping)))
    }
    fn set_letterbox_immediate(&mut self, shown: u8, amount: u32) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(CINEMATIC)?;
            m.set_u8(block.wrapping_add(4), shown)?;
            m.set_u32(block, amount)
        })
    }
    fn start_outro(&mut self) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, CINEMATIC, 0x22)?, 1))
    }
    fn set_in_cinematic(&mut self, on: bool) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, CINEMATIC, 5)?, u8::from(on)))?;
        super::cinematic_changed(on);
        Ok(())
    }
    fn set_game_cinematic(&mut self, on: bool) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, GAME_GLOBALS, 0x11f8)?, u8::from(on)))
    }
    fn set_render_cinematic(&mut self, on: bool) -> HostResult<()> {
        self.at(|m| m.set_u8(m.u32(RENDER_STATE)?, u8::from(on)))
    }
}

impl SoundHost for GuestHost<'_> {
    fn suppress_ambience_update_on_revert(&mut self) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, SOUND_GLOBALS, 0x241)?, 1))
    }
    fn sound_call(&mut self, call: sim_script::natives::sound::SoundCall) -> HostResult<()> {
        super::sound::request(call);
        Ok(())
    }
    fn class_target(&mut self, word: u32, decibels: u32, seconds: u32) -> HostResult<()> {
        self.at(|m| crate::tick_phases::sound_classes::set_target(m, word, decibels, seconds))
    }
    fn gain_decibels(&mut self, gain: u32) -> u32 {
        crate::tick_phases::sound_classes::decibels(gain)
    }
    fn sound_word(&mut self, at: u32) -> HostResult<u32> {
        self.at(|m| m.u32(at))
    }
}

impl WorldHost for GuestHost<'_> {
    fn set_cinematic_shadow(&mut self, enabled: bool, object: u32, marker: u32, scale: f32) -> HostResult<()> {
        self.at(|m| hand_calls::render_light_set_cinematic_shadow(m, enabled, DatumHandle(object), marker, scale))
    }
    fn set_letterbox_shown(&mut self, shown: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, CINEMATIC, 4)?, shown))
    }
    fn start_fade_out(&mut self, colour: [u32; 3], ticks: u16, start: i32) -> HostResult<()> {
        self.at(|m| {
            for (i, word) in colour.into_iter().enumerate() {
                m.set_u32(FADE_COLOUR + i as u32 * 4, word)?;
            }
            let block = m.u32(EFFECT_BLOCK)?;
            m.set_u16(block.wrapping_add(4), ticks)?;
            m.set_u8(block.wrapping_add(6), 1)?;
            m.set_u32(block, start as u32)
        })
    }
    fn set_training_text(&mut self, id: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, HUD, 0x6c0)?, id))
    }
    fn set_hud_shown(&mut self, shown: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, HUD_FADE, HUD_SHOWN)?, shown))
    }
    fn set_help_text_shown(&mut self, shown: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, HUD_FLAGS, HELP_SHOWN)?, shown))
    }
    fn set_player_effect_translation(&mut self, translation: [u32; 3]) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(EFFECT_BLOCK)?;
            for (i, word) in translation.into_iter().enumerate() {
                m.set_u32(block.wrapping_add(8 + i as u32 * 4), word)?;
            }
            Ok(())
        })
    }
    fn set_player_effect_rotation(&mut self, rotation: [u32; 3]) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(EFFECT_BLOCK)?;
            for (i, word) in rotation.into_iter().enumerate() {
                m.set_u32(block.wrapping_add(0x14 + i as u32 * 4), word)?;
            }
            Ok(())
        })
    }
    fn set_player_effect_rumble(&mut self, low: u32, high: u32) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(RUMBLE)?;
            m.set_u32(block.wrapping_add(0x220), low)?;
            m.set_u32(block.wrapping_add(0x224), high)
        })
    }
    fn start_player_effect(&mut self, intensity: u32, ticks: u16) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(EFFECT_BLOCK)?;
            m.set_u32(block.wrapping_add(0x20), intensity)?;
            let flags = m.u32(block.wrapping_add(0x28))?;
            m.set_u16(block.wrapping_add(0x24), ticks)?;
            m.set_u16(block.wrapping_add(0x26), ticks)?;
            m.set_u32(block.wrapping_add(0x28), (flags & !2) | 1)
        })
    }
    fn stop_player_effect(&mut self, ticks: u16) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(EFFECT_BLOCK)?;
            m.set_u16(block.wrapping_add(0x24), ticks)?;
            m.set_u16(block.wrapping_add(0x26), ticks)?;
            let flags = m.u32(block.wrapping_add(0x28))?;
            m.set_u32(block.wrapping_add(0x28), flags | 2)
        })
    }
    fn start_screen_effect(&mut self, reset: bool) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(CAMERA_SETTINGS)?;
            if block == 0 {
                return Ok(());
            }
            if reset || m.u8(block.wrapping_add(0xad))? == 0 {
                m.write(block, &[0u8; 0xac])?;
                m.set_u8(block.wrapping_add(0xad), 1)?;
            }
            m.set_u8(block.wrapping_add(0xac), 1)
        })
    }
    fn stop_screen_effect(&mut self) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(CAMERA_SETTINGS)?;
            if block == 0 {
                return Ok(());
            }
            m.write(block, &[0u8; 0x3fc])?;
            if m.u32(SCREEN_EFFECT_STOP_FLAG)? != 0 && m.u8(SCREEN_EFFECT_STOP_DONE)? == 0 {
                m.set_u8(SCREEN_EFFECT_STOP_DONE, 1)?;
            }
            Ok(())
        })
    }
    fn set_crossfade(&mut self, seconds: u32) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(CAMERA_SETTINGS)?;
            if block == 0 {
                return Ok(());
            }
            // `fld qword [0x4858a0]`, then `fst dword [+0x178]`.
            let base = f64::from_bits(u64::from(m.u32(CROSSFADE_BASE)?) | u64::from(m.u32(CROSSFADE_BASE + 4)?) << 32);
            m.set_u32(block.wrapping_add(0x178), (base as f32).to_bits())?;
            m.set_u8(block.wrapping_add(0x170), 1)?;
            let window = m.u32(CROSSFADE_WINDOW)?;
            m.set_u32(block.wrapping_add(0x174), window)?;
            let end = base + f64::from(f32::from_bits(seconds));
            m.set_u32(block.wrapping_add(0x17c), (end as f32).to_bits())
        })
    }
    fn set_sound_environment(&mut self, cells: [u32; 6]) -> HostResult<()> {
        self.at(|m| {
            let at = record(m, SOUND_GLOBALS, 0x228)?;
            for (i, word) in cells.into_iter().enumerate() {
                m.set_u32(at.wrapping_add(4 * i as u32), word)?;
            }
            Ok(())
        })
    }
    fn set_ambience_details(&mut self, on: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, SOUND_GLOBALS, 0x240)?, on))
    }
    fn help_flash_on(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(record(m, HUD_GLOBALS, 0x1384)?))
    }
    fn set_help_flash_on(&mut self, on: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, HUD_GLOBALS, 0x1384)?, on))
    }
    fn set_help_flash_start(&mut self, tick: i32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, HUD_GLOBALS, 0x1380)?, tick as u32))
    }
    fn set_bsp_object_suppression(&mut self, on: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(record(m, CINEMATIC, 7)?, on))
    }
    fn set_breakable_surfaces_enabled(&mut self, on: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(m.u32(BREAKABLE_SURFACES)?, on))
    }
    fn reset_breakable_surfaces(&mut self) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(BREAKABLE_SURFACES)?;
            m.write(block, &[0xff; BREAKABLE_RESET])
        })
    }
    fn player_control_byte_5(&mut self) -> HostResult<u8> {
        self.at(|m| m.u8(record(m, PLAYER_CONTROL, 5)?))
    }
    fn set_bloom_threshold(&mut self, bits: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, BLOOM_OVERRIDE, 8)?, bits))
    }
    fn set_bloom_brightness(&mut self, bits: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, BLOOM_OVERRIDE, 0xc)?, bits))
    }
    fn set_lightmap_shadows(&mut self, on: u8) -> HostResult<()> {
        self.at(|m| m.set_u8(LIGHTMAP_SHADOWS, on))
    }
    fn block_cache_one_frame(&mut self) -> HostResult<()> {
        self.at(|m| m.set_u8(CACHE_BLOCK, 1))
    }
    fn ice_cream_flavour(&mut self, index: i32) -> HostResult<u8> {
        self.at(|m| m.u8(ICE_CREAM.wrapping_add(index as u32)))
    }
    fn set_gravity(&mut self, bits: u32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, PHYSICS, 0)?, bits))
    }
    fn set_velocity_frame(&mut self, frame: [u32; 3]) -> HostResult<()> {
        self.at(|m| {
            let block = m.u32(PHYSICS)?;
            for (i, word) in frame.into_iter().enumerate() {
                m.set_u32(block.wrapping_add(0xc + i as u32 * 4), word)?;
            }
            Ok(())
        })
    }
    fn set_adhesion_until(&mut self, tick: i32) -> HostResult<()> {
        self.at(|m| m.set_u32(record(m, PHYSICS, 0x18)?, tick as u32))
    }
    fn set_ambient_light(&mut self, light: [u32; 3]) -> HostResult<()> {
        self.at(|m| {
            let scene = m.u32(SCENE)?;
            for (i, word) in light.into_iter().enumerate() {
                m.set_u32(scene.wrapping_add(0x1c + i as u32 * 4), word)?;
            }
            Ok(())
        })
    }
    fn disable_kill_volume(&mut self, volume: i16) -> HostResult<()> {
        self.at(|m| {
            if volume == -1 {
                return Ok(());
            }
            let volumes = m.u32(m.u32(SCENARIO)?.wrapping_add(0x10c))?;
            let at = volumes.wrapping_add((i32::from(volume) as u32).wrapping_mul(0x44));
            let kill = m.u16(at.wrapping_add(0x40))? as i16;
            if kill == -1 {
                return Ok(());
            }
            let word = m.u32(KILL_VOLUMES)?.wrapping_add(((i32::from(kill) >> 5) as u32).wrapping_mul(4));
            let bits = m.u32(word)?;
            m.set_u32(word, bits | 1u32 << (kill as u32 & 0x1f))
        })
    }
}

impl CommandScriptHost for GuestHost<'_> {
    fn command_script_store(&mut self, at: u32, bytes: &[u8]) -> HostResult<bool> {
        self.at(|m| {
            let index = m.u32(COMMAND_SCRIPT_CURRENT)?;
            if index == NONE {
                return Ok(false);
            }
            let data = m.u32(m.u32(COMMAND_SCRIPTS)?.wrapping_add(0x44))?;
            let script = data.wrapping_add((index & 0xffff).wrapping_mul(0xd4));
            m.write(script.wrapping_add(at), bytes)?;
            Ok(true)
        })
    }
    fn command_script_words(&mut self) -> HostResult<[u32; 2]> {
        self.at(|m| Ok([m.u32(COMMAND_SCRIPT_ACTOR)?, m.u32(COMMAND_SCRIPT_CURRENT)?]))
    }
    fn park_thread(&mut self) -> HostResult<()> {
        self.parked = true;
        Ok(())
    }
    fn command_script_moving(&mut self) -> HostResult<bool> {
        self.at(|m| {
            let index = m.u32(COMMAND_SCRIPT_ACTOR)?;
            if index == NONE {
                return Ok(false);
            }
            let data = m.u32(m.u32(ACTORS)?.wrapping_add(0x44))?;
            let actor = data.wrapping_add((index & 0xffff).wrapping_mul(0x888));
            if m.u8(actor.wrapping_add(0x50c))? == 0 {
                return Ok(false);
            }
            Ok(m.u16(actor.wrapping_add(0x504))? == 1)
        })
    }
}

#[cfg(test)]
mod cinematic_watch_tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use std::sync::{Arc, atomic::{AtomicU8, Ordering}};

    #[test]
    fn cinematic_sweep_resumes_after_each_deferred_delete() {
        use super::super::{EngineCall, HsType, builtins::Outcome};
        let mut g = FakeGuest::new();
        for (i, ptr) in [SCENE, PLAYER_CONTROL, AI_GLOBALS, CINEMATIC, GAME_GLOBALS,
            RENDER_STATE, SOUND_GLOBALS, OBJECTS].into_iter().enumerate()
        {
            let base = 0x0060_0000 + i as u32 * 0x2000;
            g.map(ptr, 4).map(base, 0x2000).put_u32(ptr, base);
        }
        let array = g.u32(OBJECTS).unwrap();
        let data = array + 0x100;
        g.map(LIGHTMAP_SHADOWS, 1).put_u8(LIGHTMAP_SHADOWS, 1);
        g.put_u32(array + 0x38, 4).put_u32(array + 0x44, data);
        for slot in [1, 3] {
            g.put_u16(data + slot * 12, 0x8111).put_u8(data + slot * 12 + 3, 5);
        }
        let call = EngineCall {
            index: 0, name: None, evaluate: 0x002a_9740, return_type: HsType::VOID,
            parameters: &[], arguments: &[], thread: 0,
        };
        let mut outcome = builtins::run(&mut g, &call);
        for slot in [1, 3] {
            let Some(Outcome::Delete(object)) = outcome else { panic!("{outcome:?}") };
            assert_eq!(object, 0x8111_0000 | slot);
            // The engine marks the header, but the salt and type survive this tick.
            g.put_u8(data + slot * 12 + 2, 0x10);
            outcome = builtins::after_delete(&mut g, &call, object);
        }
        assert!(matches!(outcome, Some(Outcome::Done(Ok(_)))), "{outcome:?}");
        assert_eq!(g.u8(g.u32(GAME_GLOBALS).unwrap() + 0x11f8).unwrap(), 1);
        assert_eq!(g.u8(g.u32(RENDER_STATE).unwrap()).unwrap(), 1);
        assert_eq!(g.u8(LIGHTMAP_SHADOWS).unwrap(), 0);
    }

    /// `cinematic_start` and `cinematic_stop` run in Rust, so the guest's
    /// entries never fire; a watcher is told from the in-cinematic byte's
    /// writer (`0x0013c01e`, `0x0013cac2`).
    #[test]
    fn watchers_hear_the_in_cinematic_byte_set_and_cleared() {
        const SEEN: u8 = 0b10;
        let mut g = FakeGuest::new();
        g.map(CINEMATIC, 4).map(0x0061_0000, 0x40).put_u32(CINEMATIC, 0x0061_0000);
        let state = Arc::new(AtomicU8::new(0));
        let seen = state.clone();
        super::super::on_cinematic("test-watch", Arc::new(move |on| seen.store(SEEN | u8::from(on), Ordering::SeqCst)));
        GuestHost::new(&mut g).set_in_cinematic(true).unwrap();
        assert_eq!(state.load(Ordering::SeqCst), SEEN | 1);
        GuestHost::new(&mut g).set_in_cinematic(false).unwrap();
        assert_eq!(state.load(Ordering::SeqCst), SEEN);
        assert_eq!(g.u8(0x0061_0005).unwrap(), 0);
    }

    /// A revert restores the byte without the builtins running: the
    /// watchers are told what it holds, and nothing before the block exists.
    #[test]
    fn a_resync_tells_watchers_what_the_byte_holds_after_a_revert() {
        let mut g = FakeGuest::new();
        assert_eq!(resync_cinematic(&g), None);
        g.map(CINEMATIC, 4).map(0x0061_0000, 0x40).put_u32(CINEMATIC, 0x0061_0000);
        let state = Arc::new(AtomicU8::new(0));
        let seen = state.clone();
        super::super::on_cinematic("test-resync", Arc::new(move |on| seen.store(0b10 | u8::from(on), Ordering::SeqCst)));
        GuestHost::new(&mut g).set_in_cinematic(true).unwrap();
        assert_eq!(state.load(Ordering::SeqCst), 0b11);
        // The revert: the byte goes back to 0 with no `cinematic_stop`.
        g.set_u8(0x0061_0005, 0).unwrap();
        assert_eq!(resync_cinematic(&g), Some(false));
        assert_eq!(state.load(Ordering::SeqCst), 0b10);
    }
}
