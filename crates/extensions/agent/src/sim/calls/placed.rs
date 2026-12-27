//! A sound started at a point of the world, with no object: the game's own
//! start for one (`SOUND_START_AT_POINT`, `0x1895f0`), as a breaking pane
//! makes it. The rules' `sound_at` and `audio.play`'s `pos` make the call.
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::points::{COLLISION_LOCATION, SOUND_START_AT_POINT};
use guest_layout::{GuestMemory, MemFault};

/// Packs a direction vector (EAX its address) into the word a sound's
/// record holds.
pub const PACK_DIRECTION: u32 = 0x0018_8dd0;
/// Pointers to the direction and the velocity the game gives a sound that
/// has none of its own, as a breaking pane's start reads them.
pub const NO_DIRECTION: u32 = 0x0046_87a8;
pub const NO_VELOCITY: u32 = 0x0046_87a4;

/// The point, its packed direction, a velocity and the point's place in the
/// structure BSP (a leaf, then a cluster and BSP), below the tick's frame
/// and above every callee's.
const RECORD: u32 = 0x24;
const DIRECTION: u32 = 0x0c;
const LOCATION: u32 = 0x1c;

/// Starts the `snd!` tag `sound` at `at`: its instance, or `u32::MAX` when
/// the game starts none, as for a place nobody on this machine can hear.
pub async fn start_at_point(cx: &Cx, sound: u32, at: [f32; 3]) -> Result<u32, EntryError> {
    let record = cx.entry().esp.wrapping_sub(RECORD);
    let (direction, velocity) = cx.read(|m| {
        let still = m.u32(NO_VELOCITY)?;
        let velocity = [m.u32(still)?, m.u32(still + 4)?, m.u32(still + 8)?];
        Ok::<_, MemFault>((m.u32(NO_DIRECTION)?, velocity))
    })?;
    let packed = cx.call(GuestCall::new(PACK_DIRECTION).eax(direction).reserve(RECORD)).await?.eax;
    cx.write(|m| {
        for (k, v) in at.into_iter().enumerate() {
            m.set_f32(record + 4 * k as u32, v)?;
        }
        m.set_u32(record + DIRECTION, packed)?;
        for (k, v) in velocity.into_iter().enumerate() {
            m.set_u32(record + DIRECTION + 4 + 4 * k as u32, v)?;
        }
        Ok::<_, MemFault>(())
    })?;
    cx.call(
        GuestCall::new(COLLISION_LOCATION.base).edx(record).esi(record + LOCATION).reserve(RECORD),
    )
    .await?;
    let started = cx
        .call(
            GuestCall::new(SOUND_START_AT_POINT.base)
                .edx(record)
                .xmm0(u128::from(1.0f32.to_bits()))
                .args([sound])
                .reserve(RECORD),
        )
        .await?;
    Ok(started.eax)
}
