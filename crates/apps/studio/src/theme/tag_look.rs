//! Temporary alternatives for the Tag data form. The switch is read once.
//! Only the form enters this scope, leaving shared controls elsewhere alone.
use std::cell::Cell;
use std::sync::LazyLock;

use super::{Density, Space};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Cards,
    Flat,
    Lined,
    Dense,
}

static LOOK: LazyLock<Look> = LazyLock::new(|| match std::env::var("H2_TAG_LOOK").as_deref() {
    Ok("flat") => Look::Flat,
    Ok("lined") => Look::Lined,
    Ok("dense") => Look::Dense,
    _ => Look::Cards,
});

thread_local! {
    static ACTIVE: Cell<Look> = const { Cell::new(Look::Cards) };
    #[cfg(test)]
    static OVERRIDE: Cell<Option<Look>> = const { Cell::new(None) };
}

pub(crate) fn requested() -> Look {
    #[cfg(test)]
    if let Some(look) = OVERRIDE.get() {
        return look;
    }
    *LOOK
}

/// Capture several looks on one UI thread without changing the environment.
#[cfg(test)]
pub(crate) fn preview(look: Look) -> impl Drop {
    struct Restore(Option<Look>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.set(self.0);
        }
    }
    Restore(OVERRIDE.replace(Some(look)))
}

pub(crate) fn enter() -> impl Drop {
    struct Restore(Look);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0);
        }
    }
    Restore(ACTIVE.replace(requested()))
}

pub(crate) fn active() -> Look {
    ACTIVE.get()
}

impl Look {
    pub(crate) fn space(self) -> Space {
        let mut sp = Density::Form.space();
        if self != Self::Cards {
            sp.item_spacing[1] = 2.0;
        }
        if self == Self::Dense {
            sp.control_h = 20.0;
            sp.row_h = sp.control_h;
            sp.frame_padding[1] = (sp.control_h - super::FONT_SIZE) * 0.5;
        }
        sp
    }

    pub(crate) fn radius(self) -> f32 {
        match self {
            Self::Cards => super::CONTROL_R,
            Self::Flat | Self::Lined => 2.0,
            Self::Dense => 0.0,
        }
    }

    pub(crate) fn unset(self) -> [f32; 4] {
        if self == Self::Cards { super::FAINT } else { super::DIM }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(look: Look) -> (f32, f32, f32) {
        let s = look.space();
        (s.control_h, s.control_h + s.item_spacing[1], look.radius())
    }

    #[test]
    fn flat_pitch_and_corners() {
        assert_eq!(metrics(Look::Flat), (24.0, 26.0, 2.0));
    }

    #[test]
    fn lined_pitch_and_corners() {
        assert_eq!(metrics(Look::Lined), (24.0, 26.0, 2.0));
    }

    #[test]
    fn dense_pitch_and_corners() {
        assert_eq!(metrics(Look::Dense), (20.0, 22.0, 0.0));
    }
}
