//! Select the aircraft look controls only for the pilot of a plane or fighter.

#[derive(Clone, Copy)]
pub struct PlayerId(pub u32);
#[derive(Clone, Copy)]
pub struct ObjectId(pub u32);

pub const PLANE: i16 = 3;
pub const FIGHTER: i16 = 5;

/// Resolve each link only after the previous one has been found.
pub trait PilotView {
    type Error;

    fn player(&mut self, controller: i32) -> Result<PlayerId, Self::Error>;
    fn controlled_unit(&mut self, player: PlayerId) -> Result<ObjectId, Self::Error>;
    fn parent(&mut self, unit: ObjectId) -> Result<ObjectId, Self::Error>;
    fn seat_index(&mut self) -> Result<i16, Self::Error>;
    fn vehicle_type(&mut self, vehicle: ObjectId) -> Result<i16, Self::Error>;
    fn driver_seat(&mut self, seat: i16) -> Result<bool, Self::Error>;
}

pub fn piloting_aircraft<V: PilotView>(controller: i32, view: &mut V) -> Result<bool, V::Error> {
    const NONE: u32 = u32::MAX;
    if controller == -1 {
        return Ok(false);
    }
    let player = view.player(controller)?;
    if player.0 == NONE {
        return Ok(false);
    }
    let unit = view.controlled_unit(player)?;
    if unit.0 == NONE {
        return Ok(false);
    }
    let vehicle = view.parent(unit)?;
    if vehicle.0 == NONE {
        return Ok(false);
    }
    let seat = view.seat_index()?;
    if seat == -1 || !matches!(view.vehicle_type(vehicle)?, PLANE | FIGHTER) {
        return Ok(false);
    }
    view.driver_seat(seat)
}

pub fn is_driver_seat(flags: u32) -> bool {
    flags & (1 << 2) != 0
}
