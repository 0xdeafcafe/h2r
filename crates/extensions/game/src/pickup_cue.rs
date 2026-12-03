//! The pickup cue's sim side (docs/extensions/game/vr-head-look.md, "The
//! pickup cue"): the item the retail interaction chose, the one its prompt
//! names, and whether the unit's eye sees it.
//!
//! The interaction code keeps one record per local user in the table
//! `[0x004ed284]` (`0x94` bytes each, the record at `+0x80`): a kind word
//! at `+0`, the object's datum at `+4`. The prompt's picker reads the item
//! from it (`0x00191d9a`, `mov eax,[ebx+4]`, then the string ids at
//! `weap +0xcc..+0xdc` and `0x00191e42` writing the prompt) and the held-X
//! action takes it for kinds 1 and 7 (`0x0015195c`..`0x00151971`). The cue
//! is that object while the user's prompt shows (`+0x444`, set by
//! `0x0024c98c`, `hud_kit::PROMPT_SHOWN`), so the bracket and the prompt
//! name one item.

use guest_layout::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::view::objects;

/// The interaction records' table pointer, a user's stride, and where the
/// record stands in it (E `0x001918a8`, `0x001918c0`, `0x001918d7`).
pub const INTERACTIONS: u32 = 0x004e_d284;
pub const STRIDE: u32 = 0x94;
pub const RECORD: u32 = 0x80;
/// The record's kind word and the object's datum.
pub const KIND: u32 = 0;
pub const OBJECT: u32 = 4;
/// The kinds whose held-X action is the primary pickup (E `0x00151961`,
/// `0x00151967`).
pub const WEAPON_KINDS: [u16; 2] = [1, 7];
/// How much nearer than the item a cast may hit and still see it: the
/// item's own box (world units).
pub const OCCLUSION_MARGIN: f32 = 0.4;

/// The item the retail action chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub object: DatumHandle,
    pub kind: u16,
    pub world: [f32; 3],
    /// The prompt's text as retail wrote it.
    pub prompt: String,
}

/// The prompt text at `+0x220` of `user`'s HUD state, to its zero.
fn prompt_text(mem: &dyn GuestMemory, state: u32) -> Result<String, MemFault> {
    let mut units = Vec::new();
    for n in 0..crate::hud_kit::PROMPT_UNITS as u32 {
        let unit = mem.u16(state + crate::hud_kit::PROMPT_TEXT + 2 * n)?;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    Ok(String::from_utf16_lossy(&units))
}

/// `user`'s candidate: the weapon its interaction record names while its
/// prompt shows. `None` with no interaction, another kind, a prompt not
/// shown, or an object that is gone or no weapon.
pub fn candidate(mem: &dyn GuestMemory, user: u32) -> Result<Option<Candidate>, MemFault> {
    let table = mem.u32(INTERACTIONS)?;
    if table == 0 || user >= 4 {
        return Ok(None);
    }
    let record = table.wrapping_add(user * STRIDE + RECORD);
    let kind = mem.u16(record + KIND)?;
    if !WEAPON_KINDS.contains(&kind) {
        return Ok(None);
    }
    let huds = mem.u32(crate::hud_kit::USER_HUDS)?;
    let state = huds.wrapping_add(user * crate::hud_kit::USER_HUD_LEN);
    if mem.u8(state + crate::hud_kit::PROMPT_SHOWN)? == 0 {
        return Ok(None);
    }
    let object = DatumHandle(mem.u32(record + OBJECT)?);
    let Some((object_kind, body)) = objects::get(mem, object)? else {
        return Ok(None);
    };
    if object_kind != objects::WEAPON {
        return Ok(None);
    }
    let Some(world) = crate::h1_hud_text::weapon::origin::position(mem, body)? else {
        return Ok(None);
    };
    Ok(Some(Candidate {
        object,
        kind,
        world,
        prompt: prompt_text(mem, state)?,
    }))
}

/// Whether a cast from the eye toward an item `distance` away, which hit
/// at `hit` (`None`: it did not cast; infinity: it missed), saw a wall
/// first. A cast that did not run leaves the item seen.
pub fn occluded(hit: Option<f32>, distance: f32) -> bool {
    hit.is_some_and(|hit| hit + OCCLUSION_MARGIN < distance)
}

/// One tick: the candidate, and whether the unit's eye is walled off from
/// it, to the headset's draw (`immersive::set_pickup`). Nothing without a
/// headset pose.
#[cfg(feature = "gpu")]
pub fn tick(c: &hooks::TickCtx) {
    use native_render::immersive;
    if !immersive::present() {
        return;
    }
    let mut mem = c.memory();
    let cue = match candidate(&*mem, 0) {
        Ok(Some(found)) => {
            let hit = eye_cast(&mut mem, found.world);
            Some(immersive::PickupCue {
                object: found.object.0,
                kind: found.kind,
                world: found.world,
                occluded: occluded(hit.map(|(d, _)| d), hit.map_or(0.0, |(_, away)| away)),
                prompt: found.prompt,
            })
        }
        Ok(None) => None,
        Err(why) => {
            logging::error_once!(target: "pickup_cue", "the pickup candidate did not read: {why:?}");
            None
        }
    };
    immersive::set_pickup(cue);
}

#[cfg(not(feature = "gpu"))]
pub fn tick(_: &hooks::TickCtx) {}

/// The cast from the unit's sight point toward `world`: the hit distance
/// (infinity for a miss) and the distance to `world`; `None` with no unit
/// or a declined cast.
#[cfg(feature = "gpu")]
pub(crate) fn eye_cast(mem: &mut runtime::ffi::MemoryGuard<'_>, world: [f32; 3]) -> Option<(f32, f32)> {
    let origin = crate::aim_hit::shot(&**mem, 0).ok().flatten()?.origin;
    let to = [0, 1, 2].map(|i| world[i] - origin[i]);
    let away = to.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !(away.is_finite() && away > 1e-3) {
        return None;
    }
    let ray = crate::aim_hit::ray_from(&**mem, 0, origin, to)
        .ok()
        .flatten()?;
    // The reach is the distance to the item, not the firing ray's.
    let ray = crate::aim_hit::Ray { delta: to, ..ray };
    Some((crate::aim_hit::cast(mem, &ray)?, away))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TABLE: u32 = 0x1_0000;
    const HUDS: u32 = 0x2_0000;

    /// A table whose user 0 record has `kind`, the object `0x1234` and a
    /// prompt `shown` or not.
    fn world(kind: u16, shown: bool) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(TABLE, 0x400).map(HUDS, 0x400);
        m.put_u32(INTERACTIONS, TABLE)
            .put_u32(crate::hud_kit::USER_HUDS, HUDS);
        m.put_u16(TABLE + RECORD + KIND, kind)
            .put_u32(TABLE + RECORD + OBJECT, 0x1234);
        m.put_u8(HUDS + crate::hud_kit::PROMPT_SHOWN, u8::from(shown));
        m
    }

    /// The cue needs the weapon kinds' record and a prompt up; the object
    /// is then read through the object table (not mapped here: no weapon).
    #[test]
    fn only_a_shown_prompt_on_a_weapon_record_names_a_candidate() {
        assert_eq!(candidate(&world(0, true), 0), Ok(None), "no interaction");
        assert_eq!(candidate(&world(3, true), 0), Ok(None), "another kind");
        assert_eq!(
            candidate(&world(1, false), 0),
            Ok(None),
            "the prompt is not shown"
        );
        assert_eq!(candidate(&world(1, true), 4), Ok(None), "no fifth user");
        let mut none = world(1, true);
        none.put_u32(INTERACTIONS, 0);
        assert_eq!(candidate(&none, 0), Ok(None), "no table yet");
    }

    #[test]
    fn the_prompt_text_reads_to_its_zero() {
        let mut m = world(1, true);
        for (i, u) in "Hold X to pick up SMG".encode_utf16().enumerate() {
            m.put_u16(HUDS + crate::hud_kit::PROMPT_TEXT + 2 * i as u32, u);
        }
        assert_eq!(prompt_text(&m, HUDS).unwrap(), "Hold X to pick up SMG");
    }

    /// A wall nearer than the item (past its own box) hides it; the item's
    /// own hit, a miss and a cast that did not run leave it seen.
    #[test]
    fn a_wall_before_the_item_occludes_it_and_its_own_box_does_not() {
        assert!(occluded(Some(2.0), 5.0));
        assert!(!occluded(Some(4.8), 5.0), "its own box");
        assert!(!occluded(Some(f32::INFINITY), 5.0), "a miss");
        assert!(!occluded(None, 5.0), "no cast");
        assert!(occluded(Some(4.5), 5.0), "past the margin");
    }
}
