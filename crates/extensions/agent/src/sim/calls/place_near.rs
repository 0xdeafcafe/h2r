//! The co-op placement's refusal, seen before the call and undone after it
//! (the teleport's [`super::Call::Teleport`];
//! docs/extensions/agent/agent-api-sim.md, "The game's own functions").
//!
//! `PLAYER_PLACE_NEAR` (`0x14e970`) places the unit through `0x14e200`,
//! which refuses in two ways. The room search (`0xc5460`) finds no room and
//! leaves the unit where it was. Or it finds room and moves the unit there,
//! but the unit's bound centre (`+0x30`) is inside a BSP switch volume
//! (`scnr +0x130`) whose source is the loaded BSP (`[0x4686c4]`): the loop
//! at `0x14e61c` over `0x11c470`. Either way `0x14ee20` then takes the unit
//! from the player, as a co-op player waiting to respawn has none: the unit
//! goes to player `+0x30` and players globals `+0xac`,
//! `player_set_unit_index` (`0x14cad0`) sets no unit, the dead flags
//! (`0x152340`) are worked out, then globals `+4` and `+5` are cleared, and
//! the unit is deactivated (`0xb7300`) and hidden (body flags bit 0, the
//! body of `object_set_hidden`, `0xb9c60`). Retail gives that unit back
//! only at the player's next spawn (`0x14f3ab..0x14f463`: a starting
//! location, `object_set_position`, `object_set_hidden(unit, 0)`,
//! `object_activate` (`0xb7290`), globals `+0xac` none, then `0x14cad0`).
//!
//! [`switch_at`] runs the volume test before the call, at the bound centre
//! the unit would have, so a point in a switch volume is refused with
//! nothing changed. [`undo`] runs the spawn's give-back at the unit's own
//! position after any other refusal.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::handle::DatumHandle;
use guest_layout::object::Object;
use guest_layout::view::{objects, players};
use guest_layout::{GuestMemory, MemFault};

use super::{SCRATCH_FORWARD, SCRATCH_POS, SCRATCH_UP, addr, body_of, player_unit, put_vec};
use crate::campaign_route;

/// `object_set_hidden`: EAX the object, stdcall `(hidden)`, `ret 4`.
pub const OBJECT_SET_HIDDEN: u32 = 0x000b_9c60;
/// `object_activate`: EDI the object, no stack arguments; nothing for an
/// active or attached object.
pub const OBJECT_ACTIVATE: u32 = 0x000b_7290;

pub const GUEST_CALLS: &[u32] = &[OBJECT_SET_HIDDEN, OBJECT_ACTIVATE];

/// Player: the unit `0x14ee20` keeps for the next spawn.
const PLAYER_KEPT_UNIT: u32 = 0x30;
/// Players globals (`*PLAYER_GLOBALS`): the all-dead and some-dead bytes
/// `0x152340` writes and `0x14ee20` clears, and the unit waiting for a
/// spawn.
const GLOBALS_ALL_DEAD: u32 = 0x4;
const GLOBALS_SOME_DEAD: u32 = 0x5;
const GLOBALS_WAITING_UNIT: u32 = 0xac;
/// How far above the point `0x14e970` asks for the unit: the up vector
/// (`[0x4687b0]`) times `[0x47f05c]`.
const RAISE: f32 = 0.0328;

/// A BSP switch volume a point lies in.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    pub volume: u16,
    /// The name the scripts spell it with, if any script names it.
    pub name: Option<String>,
    pub from: i16,
    pub to: i16,
}

impl Switch {
    /// What the refusal says: the volume, the BSPs and the way round.
    pub fn sentence(&self) -> String {
        let volume = match &self.name {
            Some(n) => format!("trigger volume {n} ({})", self.volume),
            None => format!("trigger volume {}", self.volume),
        };
        format!(
            "the point is in {volume}, the switch from BSP {} to BSP {}, and the game's placement \
             (0x14e200, its test at 0x14e61c) puts no unit there: load BSP {} first with \
             sim.bsp.switch {{\"bsp\":{}}}",
            self.from, self.to, self.to, self.to
        )
    }
}

/// Where the unit's bound centre would be with its origin placed at
/// `point`: `point` raised as `0x14e970` raises it, plus the centre's
/// offset from the unit's position now.
pub fn centre_after(m: &dyn GuestMemory, body: u32, point: [f32; 3]) -> [f32; 3] {
    let offset = (|| -> Result<[f32; 3], MemFault> {
        let centre = m.vec3(body + Object::BOUND_CENTER.offset)?;
        let at = objects::Body::at(body).position(m)?;
        Ok([centre[0] - at[0], centre[1] - at[1], centre[2] - at[2]])
    })()
    .unwrap_or([0.0; 3]);
    [
        point[0] + offset[0],
        point[1] + offset[1],
        point[2] + RAISE + offset[2],
    ]
}

/// The unit's bound centre now, the point `0x14e61c` tests.
pub fn centre(m: &dyn GuestMemory, body: u32) -> Option<[f32; 3]> {
    m.vec3(body + Object::BOUND_CENTER.offset).ok()
}

/// The BSP switch volume leaving the loaded BSP that holds `point`, as
/// `0x14e61c` asks: every `scnr +0x130` entry whose source is
/// `[0x4686c4]`, its volume's box. A volume parented to an object, or no
/// scenario, holds nothing.
pub fn switch_at(m: &dyn GuestMemory, point: [f32; 3]) -> Option<Switch> {
    let loaded = m.u16(addr::LOADED_STRUCTURE_BSP).ok()? as i16;
    let switches = campaign_route::bsp_switches(m).ok()?;
    let boxes = campaign_route::trigger_volumes(m).ok()?;
    let (volume, from, to) = switches.into_iter().find(|&(volume, from, _)| {
        from == loaded
            && boxes
                .get(usize::from(volume))
                .copied()
                .flatten()
                .is_some_and(|b| b.contains(point))
    })?;
    let name = campaign_route::scripts(m)
        .ok()
        .and_then(|s| {
            campaign_route::volume_names(&s)
                .into_iter()
                .find(|(i, _)| *i == volume)
        })
        .map(|(_, n)| n);
    Some(Switch {
        volume,
        name,
        from,
        to,
    })
}

/// What `0x14ee20` changes, read before the placement.
#[derive(Debug, Clone, Copy)]
pub struct Kept {
    position: [f32; 3],
    forward: [f32; 3],
    up: [f32; 3],
    /// Player `+0x30`: its address and value.
    kept_unit: Option<(u32, u32)>,
    /// Players globals: its address, `+4`, `+5` and `+0xac`.
    globals: Option<(u32, u8, u8, u32)>,
}

pub fn keep(m: &dyn GuestMemory, player: u32, body: u32) -> Result<Kept, MemFault> {
    let b = objects::Body::at(body);
    let kept_unit = players::array(m)
        .ok()
        .flatten()
        .and_then(|a| a.get(m, DatumHandle(player)).ok().flatten())
        .and_then(|p| {
            let at = p.addr + PLAYER_KEPT_UNIT;
            m.u32(at).ok().map(|v| (at, v))
        });
    let globals = (|| -> Result<_, MemFault> {
        let g = m.u32(guest_layout::global::PLAYER_GLOBALS.base)?;
        Ok((
            g,
            m.u8(g + GLOBALS_ALL_DEAD)?,
            m.u8(g + GLOBALS_SOME_DEAD)?,
            m.u32(g + GLOBALS_WAITING_UNIT)?,
        ))
    })()
    .ok()
    .filter(|&(g, ..)| g != 0);
    Ok(Kept {
        position: b.position(m)?,
        forward: b.forward(m)?,
        up: b.up(m)?,
        kept_unit,
        globals,
    })
}

/// Gives `unit` back to `player` where it stood, as the player's spawn
/// gives back a waiting unit (module doc), then puts back what `0x14ee20`
/// wrote. `Ok(false)`: the refusal left the player its unit, nothing to do.
pub async fn undo(
    cx: &Cx,
    scratch: u32,
    player: u32,
    unit: u32,
    kept: &Kept,
) -> Result<Result<bool, String>, EntryError> {
    match cx.read(|m| player_unit(m, player)) {
        Ok(Some((u, ..))) if u == unit => return Ok(Ok(false)),
        Ok(Some((u, ..))) => return Ok(Err(format!("the player has another unit now ({u:08x})"))),
        Ok(None) => {}
        Err(e) => return Ok(Err(e)),
    }
    if cx.read(|m| body_of(m, unit)).is_none() {
        return Ok(Err("the unit is gone".into()));
    }
    cx.write(|m| {
        put_vec(m, scratch + SCRATCH_POS, kept.position)?;
        put_vec(m, scratch + SCRATCH_FORWARD, kept.forward)?;
        put_vec(m, scratch + SCRATCH_UP, kept.up)
    })?;
    cx.call(
        GuestCall::new(addr::OBJECT_SET_POSITION)
            .eax(scratch + SCRATCH_POS)
            .ecx(scratch + SCRATCH_FORWARD)
            .edx(scratch + SCRATCH_UP)
            .args([unit, 0, 0]),
    )
    .await?;
    cx.call(GuestCall::new(OBJECT_SET_HIDDEN).eax(unit).args([0]))
        .await?;
    cx.call(GuestCall::new(OBJECT_ACTIVATE).edi(unit)).await?;
    if let Some((g, _, _, waiting)) = kept.globals {
        cx.write(|m| m.set_u32(g + GLOBALS_WAITING_UNIT, waiting))?;
    }
    cx.call(
        GuestCall::new(addr::PLAYER_SET_UNIT)
            .ebx(unit)
            .args([player]),
    )
    .await?;
    cx.write(|m| -> Result<(), MemFault> {
        if let Some((at, v)) = kept.kept_unit {
            m.set_u32(at, v)?;
        }
        if let Some((g, all, some, _)) = kept.globals {
            m.set_u8(g + GLOBALS_ALL_DEAD, all)?;
            m.set_u8(g + GLOBALS_SOME_DEAD, some)?;
        }
        Ok(())
    })?;
    match cx.read(|m| player_unit(m, player)) {
        Ok(Some((u, ..))) if u == unit => Ok(Ok(true)),
        Ok(_) => Ok(Err("the player did not take the unit back".into())),
        Err(e) => Ok(Err(e)),
    }
}
