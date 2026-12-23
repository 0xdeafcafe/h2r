//! Teleport to camera: the first local user's unit, or the vehicle it sits in, moved to where that
//! user's camera is.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::view::objects;

use super::user;
use crate::cheats::Outcome;
use crate::skulls_custom::BODY_PARENT;

/// The game's `object_set_position`: EAX the position, ECX the forward and EDX the up (both none
/// here), stdcall `(object, 0, 0)`.
pub(super) const SET_POSITION: u32 = super::super::OBJECT_SET_POSITION;

/// The first local user's observer result (`observer_update` fills it, `0x16f280`): each user's is
/// [`OBSERVER_STRIDE`] after the one before.
pub(super) const OBSERVER_RESULTS: u32 = 0x004e_9c8c;
pub(super) const OBSERVER_STRIDE: u32 = 0x358;
/// In a result: the camera's position (three floats), and the word that names the cluster it is in,
/// none outside the map (`observer_result_clear`, `0x16f3c0`, sets it to none).
const RESULT_POSITION: u32 = 0x0;
const RESULT_CLUSTER: u32 = 0x10;
/// An object's flags (u32), and the bit that puts it in limbo.
const OBJECT_FLAGS: u32 = 0x4;
const IN_LIMBO: u32 = 0x80;
/// Parents followed before the chain is taken for a loop.
const PARENT_LIMIT: u32 = 64;

/// What a teleport does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Teleport {
    /// The object to move: the unit's ultimate parent.
    pub object: DatumHandle,
    /// Where its flags are, when it is in limbo.
    pub limbo: Option<u32>,
    /// The camera's position.
    pub to: [f32; 3],
}

/// Why nothing moves: the camera is not in the map (the original prints the same).
pub(super) const OUTSIDE_MAP: &str = "the camera is outside the map";
/// Why nothing moves: the unit's parent chain has an object that is not live, or goes round.
pub(super) const BROKEN_CHAIN: &str = "the unit's parent chain is not a live one";

/// What to do for the first active user, or why nothing: no user plays ([`user::NO_PLAYER`]), the
/// camera is outside the map ([`OUTSIDE_MAP`]), the player has no unit ([`user::NO_UNIT`]) or the
/// unit's parent chain is not one ([`BROKEN_CHAIN`]).
pub(super) fn plan(m: &dyn GuestMemory) -> Result<Result<Teleport, &'static str>, MemFault> {
    let Some((user, player)) = user::first_active(m)? else {
        return Ok(Err(user::NO_PLAYER));
    };
    let result = OBSERVER_RESULTS.wrapping_add(user.wrapping_mul(OBSERVER_STRIDE));
    if m.u16(result.wrapping_add(RESULT_CLUSTER))? == u16::MAX {
        return Ok(Err(OUTSIDE_MAP));
    }
    let Some(unit) = user::unit_of(m, player)? else {
        return Ok(Err(user::NO_UNIT));
    };
    let Some((object, body)) = ultimate_parent(m, unit)? else {
        return Ok(Err(BROKEN_CHAIN));
    };
    let flags = body.wrapping_add(OBJECT_FLAGS);
    let mut to = [0.0; 3];
    for (i, c) in to.iter_mut().enumerate() {
        *c = m.f32(result.wrapping_add(RESULT_POSITION + 4 * i as u32))?;
    }
    Ok(Ok(Teleport { object, limbo: (m.u32(flags)? & IN_LIMBO != 0).then_some(flags), to }))
}

/// The object `object_get_ultimate_parent` (`0xbaf80`) names for `unit` and its body: the end of the
/// parent chain. None when an object on it is not live, or the chain goes round.
fn ultimate_parent(m: &dyn GuestMemory, unit: DatumHandle) -> Result<Option<(DatumHandle, u32)>, MemFault> {
    let mut at = unit;
    for _ in 0..PARENT_LIMIT {
        let Some((_, body)) = objects::get(m, at)? else {
            return Ok(None);
        };
        match DatumHandle::from_raw(m.u32(body.addr.wrapping_add(BODY_PARENT))?) {
            Some(parent) => at = parent,
            None => return Ok(Some((at, body.addr))),
        }
    }
    Ok(None)
}

/// Gets `t`'s object ready for the move: out of limbo if it is in it, and the position in `scratch`.
pub(super) fn stage(m: &mut dyn GuestMemory, t: &Teleport, scratch: u32) -> Result<(), MemFault> {
    if let Some(flags) = t.limbo {
        let now = m.u32(flags)?;
        m.set_u32(flags, now & !IN_LIMBO)?;
    }
    for (i, c) in t.to.iter().enumerate() {
        m.set_f32(scratch.wrapping_add(4 * i as u32), *c)?;
    }
    Ok(())
}

/// The call that moves the object to the position staged at `scratch`.
pub(super) fn move_call(t: &Teleport, scratch: u32) -> GuestCall {
    GuestCall::new(SET_POSITION).eax(scratch).ecx(0).edx(0).args([t.object.raw(), 0, 0])
}

/// Teleports the first active user's unit to its camera; nothing, with the reason, when [`plan`]
/// has none.
pub(super) async fn run(cx: &Cx, scratch: u32) -> Result<Outcome, EntryError> {
    let t = match cx.read(plan)? {
        Ok(t) => t,
        Err(why) => return Ok(Outcome::nothing(why)),
    };
    cx.write(|m| stage(m, &t, scratch))?;
    cx.call(move_call(&t, scratch)).await?;
    Ok(Outcome::Done)
}
