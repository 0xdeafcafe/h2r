//! Keep a10's cryotube closed until the script asks it to open.

use guest_layout::{
    Object,
    handle::DatumHandle,
    memory::{GuestMemory, MemFault},
    points,
    view::objects,
};
use hooks::{Builder, Flow};

const TUBE: &str = r"halo1\levels\a10\devices\cryotube\cryotube";
const OPENING: u32 = 0x0700_005c;
const ACTION: u32 = 0x7c;
const STATUS: u32 = 0x11;
const FRAME: u32 = 0x1c;
const AT_END: u8 = 2;
const STOPPED: u8 = 8;

// Halo 2 vehicle_new requests "opening" and snaps it to the end
// (0xeec21..0xeec4e, 0x1cdf50, 0x1c6500). Both a10 setup scripts seat
// the player immediately after creating the tube. Its only clip is
// "stand opening", whose first sample is the closed pose.
fn seat(m: &mut dyn GuestMemory, vehicle: u32, tube: u32) -> Result<(), MemFault> {
    let Some((objects::VEHICLE, body)) = objects::get(m, DatumHandle(vehicle))? else {
        return Ok(());
    };
    if body.definition(m)? != Some(DatumHandle(tube)) {
        return Ok(());
    }
    let offset = m.u16(Object::ANIMATION_MANAGER.at(body.addr))? as i16;
    if offset < Object::SIZE as i16 {
        return Ok(());
    }
    let manager = body.addr + offset as u32;
    if m.u32(manager + ACTION)? != OPENING || m.u16(manager + 6)? != 0 {
        return Ok(());
    }
    let status = m.u8(manager + STATUS)?;
    if status & (STOPPED | AT_END) != (STOPPED | AT_END) {
        return Ok(());
    }
    // Leave the primary channel bound and stopped so the closed pose
    // still samples. A repeated action is a no-op at 0x113fd5..0x113fdf,
    // so release its name for the later unit_open request.
    m.set_f32(manager + FRAME, 0.0)?;
    m.set_u8(manager + STATUS, status & !AT_END)?;
    m.set_u32(manager + ACTION, u32::MAX)
}

pub(super) fn install(b: &mut Builder) {
    b.raw()
        .before(
            &points::UNIT_ENTER_VEHICLE,
            "Seat the player in the closed cryotube",
            |call| {
                let mut m = call.ctx.memory();
                if crate::health::read_map_name(&*m, &mut [0; 32]).is_ok_and(|name| name == "a10")
                    && let Some(tube) = sim_bridge::tag_names::datum_of(TUBE, *b"vehi")
                {
                    seat(&mut *m, call.cpu.ebx, tube).map_err(crate::h1_particle_physics::fault)?;
                }
                Ok(Flow::Continue)
            },
        )
        .context_only();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{datum::layout, testing::FakeGuest, view::objects::Header};

    const VEHICLE: u32 = 0x8000_0000;
    const DEFINITION: u32 = 0xe259_00e5;
    const BODY: u32 = 0x30000;
    const MANAGER: u32 = BODY + 0x400;
    const GRAPH: u32 = 0xedb0_0c3c;

    fn spawned() -> FakeGuest {
        const TABLE: u32 = 0x10000;
        const SLOT: u32 = 0x20000;
        let mut m = FakeGuest::new();
        m.map(points::OBJECTS.base, 4)
            .map(TABLE, layout::HEADER_SIZE)
            .map(SLOT, Header::SIZE)
            .map(BODY, 0x500)
            .put_u32(points::OBJECTS.base, TABLE)
            .put_u32(TABLE + layout::ELEMENT_SIZE, Header::SIZE)
            .put_u32(TABLE + layout::HIGH_WATER, 1)
            .put_u32(TABLE + layout::DATA, SLOT)
            .put_u16(SLOT + Header::SALT, DatumHandle(VEHICLE).salt())
            .put_u8(SLOT + Header::KIND, objects::VEHICLE)
            .put_u32(SLOT + Header::BODY, BODY)
            .put_u32(BODY, DEFINITION)
            .put_u16(Object::ANIMATION_MANAGER.at(BODY), (MANAGER - BODY) as u16)
            .put_u32(MANAGER, GRAPH)
            .put_u16(MANAGER + 6, 0)
            .put_u32(MANAGER + ACTION, OPENING)
            .put_u8(MANAGER + STATUS, STOPPED | AT_END | 1)
            .put_f32(MANAGER + FRAME, 153.0001);
        m
    }

    #[test]
    fn seating_holds_frame_zero_and_releases_the_name_for_unit_open() {
        let mut m = spawned();
        seat(&mut m, VEHICLE, DEFINITION).unwrap();
        assert_eq!(m.f32(MANAGER + FRAME).unwrap(), 0.0);
        assert_eq!(m.u8(MANAGER + STATUS).unwrap(), STOPPED | 1);
        assert_eq!(m.u32(MANAGER + ACTION).unwrap(), u32::MAX);
        assert_eq!(m.u32(MANAGER).unwrap(), GRAPH);
        assert_eq!(m.u16(MANAGER + 6).unwrap(), 0);
    }

    #[test]
    fn another_vehicle_a_stale_handle_and_an_opening_in_progress_are_untouched() {
        let mut m = spawned();
        seat(&mut m, VEHICLE, DEFINITION + 1).unwrap();
        seat(&mut m, VEHICLE + 0x10000, DEFINITION).unwrap();
        assert_eq!(m.f32(MANAGER + FRAME).unwrap(), 153.0001);
        m.put_f32(MANAGER + FRAME, 70.0).put_u8(MANAGER + STATUS, 0);
        seat(&mut m, VEHICLE, DEFINITION).unwrap();
        assert_eq!(m.f32(MANAGER + FRAME).unwrap(), 70.0);
        assert_eq!(m.u32(MANAGER + ACTION).unwrap(), OPENING);
    }
}
