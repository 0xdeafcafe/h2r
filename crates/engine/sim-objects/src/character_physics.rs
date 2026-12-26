//! Initialization of the mode-specific part of a character's movement state.
//! Only the fields of the selected mode change. Vector copies are ordered
//! because the supplied position can overlap the destination.

use std::convert::Infallible;

/// Storage for a ground-mode control link. Vector and transform constants
/// come from the backing store so a copy can read one component at a time.
pub trait GroundPayload {
    type Error;

    fn support(&mut self, object: u32) -> Result<(), Self::Error>;
    fn zero_velocity(&mut self) -> Result<(), Self::Error>;
    fn contact(&mut self, active: bool) -> Result<(), Self::Error>;
    fn up_normal(&mut self) -> Result<(), Self::Error>;
    fn invalid_material(&mut self) -> Result<(), Self::Error>;
    fn references(&mut self, value: u32) -> Result<(), Self::Error>;
    fn distance(&mut self, distance: f32) -> Result<(), Self::Error>;
    fn identity_transform(&mut self) -> Result<(), Self::Error>;
}

pub fn initialize_ground<G: GroundPayload + ?Sized>(ground: &mut G) -> Result<(), G::Error> {
    ground.support(u32::MAX)?;
    ground.zero_velocity()?;
    ground.contact(false)?;
    ground.up_normal()?;
    ground.invalid_material()?;
    ground.references(u32::MAX)?;
    ground.distance(0.0)?;
    ground.identity_transform()
}

impl GroundPayload for [u32] {
    type Error = Infallible;

    fn support(&mut self, object: u32) -> Result<(), Infallible> {
        self[3] = object;
        Ok(())
    }

    fn zero_velocity(&mut self) -> Result<(), Infallible> {
        self[..3].fill(0);
        Ok(())
    }

    fn contact(&mut self, active: bool) -> Result<(), Infallible> {
        self[24] = (self[24] & 0xff00_ffff) | (u32::from(active) << 16);
        Ok(())
    }

    fn up_normal(&mut self) -> Result<(), Infallible> {
        self[25..28].copy_from_slice(&[0, 0, 1f32.to_bits()]);
        Ok(())
    }

    fn invalid_material(&mut self) -> Result<(), Infallible> {
        self[24] |= u32::from(u16::MAX);
        Ok(())
    }

    fn references(&mut self, value: u32) -> Result<(), Infallible> {
        self[22..24].fill(value);
        self[7..9].fill(value);
        Ok(())
    }

    fn distance(&mut self, distance: f32) -> Result<(), Infallible> {
        self[28] = distance.to_bits();
        Ok(())
    }

    fn identity_transform(&mut self) -> Result<(), Infallible> {
        let one = 1f32.to_bits();
        self[9..22].copy_from_slice(&[one, one, 0, 0, 0, one, 0, 0, 0, one, 0, 0, 0]);
        Ok(())
    }
}

/// Storage for either sentinel mode. The position and mode byte are inputs
/// supplied by the control link switch.
pub trait SentinelPayload {
    type Error;

    fn zero_velocity(&mut self) -> Result<(), Self::Error>;
    fn copy_position(&mut self) -> Result<(), Self::Error>;
    fn active(&mut self, active: bool) -> Result<(), Self::Error>;
    fn zero_offset(&mut self) -> Result<(), Self::Error>;
    fn copy_mode(&mut self) -> Result<(), Self::Error>;
    fn indices(&mut self, first: i16, second: i16) -> Result<(), Self::Error>;
}

pub fn initialize_sentinel<S: SentinelPayload>(sentinel: &mut S) -> Result<(), S::Error> {
    sentinel.zero_velocity()?;
    sentinel.copy_position()?;
    sentinel.active(false)?;
    sentinel.zero_offset()?;
    sentinel.copy_mode()?;
    sentinel.indices(-1, -1)
}

pub struct SentinelLink<'a> {
    pub payload: &'a mut [u32],
    pub position: [f32; 3],
    pub mode: bool,
}

impl SentinelPayload for SentinelLink<'_> {
    type Error = Infallible;

    fn zero_velocity(&mut self) -> Result<(), Infallible> {
        self.payload[3..6].fill(0);
        Ok(())
    }

    fn copy_position(&mut self) -> Result<(), Infallible> {
        self.payload[..3].copy_from_slice(&self.position.map(f32::to_bits));
        Ok(())
    }

    fn active(&mut self, active: bool) -> Result<(), Infallible> {
        self.payload[10] = (self.payload[10] & !0xff00) | (u32::from(active) << 8);
        Ok(())
    }

    fn zero_offset(&mut self) -> Result<(), Infallible> {
        self.payload[6..9].fill(0);
        Ok(())
    }

    fn copy_mode(&mut self) -> Result<(), Infallible> {
        self.payload[10] = (self.payload[10] & !0xff) | u32::from(self.mode);
        Ok(())
    }

    fn indices(&mut self, first: i16, second: i16) -> Result<(), Infallible> {
        self.payload[9] = u32::from(first as u16) | (u32::from(second as u16) << 16);
        Ok(())
    }
}
