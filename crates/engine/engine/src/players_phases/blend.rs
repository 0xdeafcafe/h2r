//! First-person palette and blend timer access at the retail boundary.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::seats::first_person::PoseBlend;

const CLOCK: u32 = 0x0051_0c54;

pub(crate) fn read(m: &dyn GuestMemory, timer: u32) -> Result<PoseBlend, MemFault> {
    let duration = m.u8(timer.wrapping_add(1))? as i8;
    if duration == 0 {
        return Ok(PoseBlend::default());
    }
    Ok(PoseBlend {
        elapsed: m.u8(timer)? as i8,
        duration,
        flags: m.u8(timer.wrapping_add(3))?,
    })
}

pub(crate) fn write(m: &mut dyn GuestMemory, timer: u32, blend: PoseBlend) -> Result<(), MemFault> {
    m.set_u8(timer.wrapping_add(1), blend.duration as u8)?;
    m.set_u8(timer, blend.elapsed as u8)?;
    m.set_u8(timer.wrapping_add(3), blend.flags)
}

pub(crate) fn accepts(
    m: &dyn GuestMemory,
    blend: PoseBlend,
    duration: f32,
) -> Result<bool, MemFault> {
    let tick_seconds = if blend.duration == 0 {
        0.0
    } else {
        f32::from_bits(m.u32(m.u32(CLOCK)?.wrapping_add(4))?)
    };
    Ok(blend.accepts(duration, tick_seconds))
}

pub(crate) fn restart(
    m: &mut dyn GuestMemory,
    timer: u32,
    state: PoseBlend,
    seconds: f32,
) -> Result<(), MemFault> {
    let rate = m.u16(m.u32(CLOCK)?.wrapping_add(2))? as i16;
    write(m, timer, state.restart_forward(seconds, rate))
}

pub(crate) fn copy(
    m: &mut dyn GuestMemory,
    source: u32,
    dest: u32,
    nodes: u32,
) -> Result<(), MemFault> {
    // A forward copy must see earlier writes when the spans overlap.
    for offset in (0..(nodes << 5)).step_by(4) {
        let value = m.u32(source.wrapping_add(offset))?;
        m.set_u32(dest.wrapping_add(offset), value)?;
    }
    Ok(())
}
