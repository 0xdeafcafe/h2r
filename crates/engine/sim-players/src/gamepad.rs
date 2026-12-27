//! Controller presence and the local player's vibration preference.

#[derive(Clone, Copy)]
pub struct GamepadType(pub u32);

/// The type table can retain an old value after a disconnect.
pub fn gamepad_type<E>(
    connected: bool,
    read_type: impl FnOnce() -> Result<GamepadType, E>,
) -> Result<GamepadType, E> {
    if connected {
        read_type()
    } else {
        Ok(GamepadType(0))
    }
}

#[derive(Clone, Copy)]
pub struct Motors {
    pub left: u16,
    pub right: u16,
}

pub enum Vibration {
    Requested(Motors),
    Muted,
}

impl Vibration {
    pub fn motors(&self) -> Motors {
        match self {
            Self::Requested(pair) => *pair,
            Self::Muted => Motors { left: 0, right: 0 },
        }
    }
}

/// The two sources are lazy. A player without a profile never needs a
/// saved setting, and a muted player needs neither requested motor speed.
pub trait VibrationInput {
    type Error;

    fn enabled(&mut self) -> Result<bool, Self::Error>;
    fn requested(&mut self) -> Result<Motors, Self::Error>;
}

pub fn vibration<I: VibrationInput>(
    has_profile: bool,
    input: &mut I,
) -> Result<Vibration, I::Error> {
    if has_profile && !input.enabled()? {
        Ok(Vibration::Muted)
    } else {
        input.requested().map(Vibration::Requested)
    }
}
