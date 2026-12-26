//! Control requests for an actor participating in a joint vehicle flip.

use crate::behaviour::action::{LookMode, LookRequest};

pub const ALERT_LEVEL: i16 = 7;

#[derive(Clone, Copy)]
pub struct JointAim {
    pub look: LookRequest,
    pub enable_aim: bool,
    pub weight: f32,
}

#[derive(Clone, Copy)]
pub struct VehicleInteraction {
    pub priority: u16,
    pub target_mode: VehicleTarget,
    pub seat: Option<u16>,
}

#[derive(Clone, Copy)]
#[repr(u16)]
pub enum VehicleTarget {
    Object = 6,
}

/// The control writer reads the selected joint's data when applying the
/// request. Unselected directions and targets need not be available.
pub trait FlipControl {
    type Error;

    fn joint_active(&mut self) -> Result<bool, Self::Error>;
    fn awareness_level(&mut self) -> Result<i16, Self::Error>;
    fn participant_flags(&mut self) -> Result<u16, Self::Error>;
    fn joint_direction_weight(&mut self) -> Result<f32, Self::Error>;

    fn follow_target(&mut self, look: LookRequest) -> Result<(), Self::Error>;
    fn focus_on_target(&mut self, look: LookRequest, track_target: bool)
    -> Result<(), Self::Error>;
    fn face_joint_direction(&mut self, aim: JointAim) -> Result<(), Self::Error>;
    fn interact_with_vehicle(&mut self, request: VehicleInteraction) -> Result<(), Self::Error>;
}

pub fn control_vehicle_flip<C: FlipControl>(state: &mut C) -> Result<(), C::Error> {
    if !state.joint_active()? {
        let awareness = state.awareness_level()?;
        state.follow_target(LookRequest::new(2, LookMode::FOLLOW_TARGET))?;
        if awareness >= ALERT_LEVEL {
            state.focus_on_target(LookRequest::new(3, LookMode::FOLLOW_TARGET), true)?;
        }
        return Ok(());
    }

    const READY: u16 = 0x02;
    const ALIGNED: u16 = 0x10;
    let flags = state.participant_flags()?;
    if flags & (READY | ALIGNED) == READY | ALIGNED {
        let weight = state.joint_direction_weight()?;
        state.face_joint_direction(JointAim {
            look: LookRequest::new(3, LookMode::DIRECTION),
            enable_aim: true,
            weight,
        })
    } else {
        state.interact_with_vehicle(VehicleInteraction {
            priority: 2,
            target_mode: VehicleTarget::Object,
            seat: None,
        })
    }
}
