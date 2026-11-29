//! Prediction correction: what a client does with a host update's position
//! for an object it also simulates (docs/live/netcode-options.md,
//! "Correction"). Retail decides in `0xa9f70` and applies in `0xaa260`;
//! the decision is a pure function of a few object facts and the distance
//! between the host's position and the client's own, so it lives here and
//! the bridge reads the facts from the `World`'s stores.
//!
//! ```text
//!   delta = host position - local position
//!   delta^2 > wide^2   -> the host wins outright (Set)
//!   delta^2 > tight^2  -> a remote biped or vehicle blends (Blend)
//!   else               -> the local state stands (Keep)
//! ```
//!
//! Margins are retail's constants: wide 3 or 8 (a vehicle) for the
//! predicting machine's own unit, 2 or 5 for the second sort; tight 0.2,
//! 1.5 or 0.8 by whether the unit is driven here.

/// What the update does to the object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The host's transform is dropped (`0xaa260` mode 0).
    Keep = 0,
    /// The transform is set in one step (`0xaa260` mode 1, `0xaab40`).
    Set = 1,
    /// The transform moves through the blend `0xaaca0` (`0xaa260` mode 2).
    Blend = 2,
}

/// Which pass asks (`0xa9f70`'s second argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Argument 0: the margins 2 and 5.
    Remote,
    /// Argument 1: the margins 3 and 8.
    Local,
    /// Any other value: the margin is read as for argument 0 and a miss of
    /// the wide margin sets nothing.
    Other,
}

/// The facts `0xa9f70` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub pass: Pass,
    /// The object's type byte (`+0xaa`); only its low five bits are read.
    pub kind: u8,
    /// The object's flag word (`+0x134`); bit 27 marks a unit this machine
    /// drives with its own input.
    pub flags: u32,
    /// `0xaa970`: the object is driven by a controller on this machine.
    pub local: bool,
    /// The object has no parent (`+0x14` is `-1`).
    pub unattached: bool,
    /// The object table entry's byte at `+3`.
    pub slot_kind: u8,
    /// Host position minus the object's own; none when the update carries
    /// no position.
    pub delta: Option<[f32; 3]>,
    /// The session byte `0x4e6948 + 0xc` is 4; the ray test is then not run.
    pub session_mode_4: bool,
}

/// `z^2 + y^2 + x^2`, the order `0xa9f70` and the second term of `0xaa260`
/// add in.
fn len_sq_zyx(d: [f32; 3]) -> f32 {
    d[2] * d[2] + d[1] * d[1] + d[0] * d[0]
}

/// `0xa9f70`. `blocked` is the ray test that runs last, only for a
/// position-carrying update to an unattached, non-remote slot that the
/// rest left at [`Mode::Set`] outside session mode 4 (`0xaa16f` on); it
/// answers true when retail goes on to [`Mode::Blend`]. The bridge supplies
/// it from the world's collision; it is not run otherwise.
pub fn choose(f: &Facts, blocked: &mut dyn FnMut() -> bool) -> Mode {
    let second_sort = f.kind & 31 == 1;
    let mut tight = 0.2f32;
    let mut wide_hit = false;
    let mut tight_hit = false;
    if let Some(d) = f.delta {
        if f.local {
            tight = if (f.flags >> 27) & 1 != 0 { 1.5 } else { 0.8 };
        }
        let wide = match (f.pass, second_sort) {
            (Pass::Local, true) => 8.0f32,
            (Pass::Local, false) => 3.0,
            (_, true) => 5.0,
            (_, false) => 2.0,
        };
        let d2 = len_sq_zyx(d);
        wide_hit = d2 > wide * wide;
        tight_hit = d2 > tight * tight;
    }
    // The branch on the unit's slot kind: kinds 0, 1 and 11 take the blend.
    let by_slot = |tight_hit: bool| {
        if tight_hit {
            Mode::Set
        } else if matches!(f.slot_kind & 31, 0 | 1 | 11) {
            Mode::Blend
        } else {
            Mode::Set
        }
    };
    let mode = if f.unattached {
        match f.pass {
            Pass::Remote => by_slot(tight_hit),
            Pass::Local => {
                if wide_hit {
                    Mode::Set
                } else {
                    Mode::Keep
                }
            }
            Pass::Other => {
                if wide_hit {
                    Mode::Keep
                } else {
                    by_slot(tight_hit)
                }
            }
        }
    } else {
        Mode::Keep
    };
    if f.session_mode_4 || f.delta.is_none() || f.slot_kind != 0 || mode != Mode::Set {
        return mode;
    }
    if blocked() { Mode::Blend } else { mode }
}

/// `0xaa260`'s dead band for [`Mode::Blend`]: which parts of the update the
/// blend takes. `second` is the update's second vector (retail's `ebp`,
/// the velocity) when it carries one. `phase_blend` is the stack argument
/// `0xaa260` tests against 2.
pub fn blend_parts(phase_blend: bool, position: Option<[f32; 3]>, second: Option<[f32; 3]>) -> (bool, bool) {
    let keep_position = position.is_some_and(|d| {
        let n = d[2] * d[2] + d[0] * d[0] + d[1] * d[1];
        !phase_blend || n > 0.06f32
    });
    let keep_second = second.is_some_and(|d| !phase_blend || len_sq_zyx(d) > 0.01f32);
    (keep_position, keep_second)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(pass: Pass, delta: Option<[f32; 3]>) -> Facts {
        Facts {
            pass,
            kind: 0,
            flags: 0,
            local: false,
            unattached: true,
            slot_kind: 5,
            delta,
            session_mode_4: true,
        }
    }

    fn never() -> bool {
        panic!("the ray test ran")
    }

    #[test]
    fn a_local_pass_keeps_inside_three_units_and_sets_outside() {
        let near = facts(Pass::Local, Some([2.9, 0.0, 0.0]));
        let far = facts(Pass::Local, Some([3.1, 0.0, 0.0]));
        assert_eq!(choose(&near, &mut never), Mode::Keep);
        assert_eq!(choose(&far, &mut never), Mode::Set);
    }

    #[test]
    fn a_vehicle_gets_the_wider_margin() {
        let mut f = facts(Pass::Local, Some([5.0, 0.0, 0.0]));
        assert_eq!(choose(&f, &mut never), Mode::Set);
        f.kind = 1;
        assert_eq!(choose(&f, &mut never), Mode::Keep);
        f.delta = Some([8.1, 0.0, 0.0]);
        assert_eq!(choose(&f, &mut never), Mode::Set);
    }

    #[test]
    fn a_remote_pass_blends_a_small_error_of_a_biped_slot() {
        let mut f = facts(Pass::Remote, Some([0.1, 0.0, 0.0]));
        f.slot_kind = 1;
        assert_eq!(choose(&f, &mut never), Mode::Blend);
        f.slot_kind = 5;
        assert_eq!(choose(&f, &mut never), Mode::Set);
    }

    #[test]
    fn a_driven_unit_widens_the_tight_margin() {
        let mut f = facts(Pass::Remote, Some([1.0, 0.0, 0.0]));
        f.slot_kind = 1;
        f.local = true;
        f.flags = 1 << 27;
        assert_eq!(choose(&f, &mut never), Mode::Blend);
        f.flags = 0;
        assert_eq!(choose(&f, &mut never), Mode::Set);
    }

    #[test]
    fn the_ray_test_runs_only_for_a_set_in_an_open_slot() {
        let mut f = facts(Pass::Remote, Some([0.5, 0.0, 0.0]));
        f.session_mode_4 = false;
        f.slot_kind = 0;
        assert_eq!(choose(&f, &mut || true), Mode::Blend);
        assert_eq!(choose(&f, &mut || false), Mode::Set);
        f.delta = Some([0.1, 0.0, 0.0]);
        // Blend already: the ray test is not asked.
        assert_eq!(choose(&f, &mut never), Mode::Blend);
    }

    #[test]
    fn the_blend_dead_band_drops_small_parts() {
        assert_eq!(blend_parts(true, Some([0.2, 0.0, 0.0]), Some([0.05, 0.0, 0.0])), (false, false));
        assert_eq!(blend_parts(true, Some([0.3, 0.0, 0.0]), Some([0.2, 0.0, 0.0])), (true, true));
        assert_eq!(blend_parts(false, Some([0.0; 3]), None), (true, false));
    }
}
