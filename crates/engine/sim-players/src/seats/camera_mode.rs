//! Director modes read by player zoom and sound.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectorKind {
    FirstPerson,
    Following,
    Dead,
    Flying,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CameraMode {
    FirstPerson,
    Following,
    Detached,
    Other,
}

impl DirectorKind {
    pub fn mode(self, blended: bool, special_flying: bool) -> CameraMode {
        match self {
            Self::FirstPerson if !blended => CameraMode::FirstPerson,
            Self::Following => CameraMode::Following,
            Self::Dead => CameraMode::Detached,
            Self::Flying if special_flying => CameraMode::Detached,
            _ => CameraMode::Other,
        }
    }
}
