//! Standalone game controls and the LOCAL-space anchor shared by the game
//! and its launch cards. This state belongs to the XR session, so a failed
//! launch and a retry keep the player's chosen size and position.

/// Matches pose.h. Keep the C bit masks 32-bit until the pad boundary.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Pad {
    pub b: u32,
    pub edge: u32,
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
    pub lg: f32,
    pub rg: f32,
    pub touch: u32,
}
const _: () = assert!(size_of::<Pad>() == 44);

// XrPosef is a quaternion (x, y, z, w) followed by a position in metres.
// The C declarations and layout checks are in game_screen.h.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    orientation: [f32; 4],
    position: [f32; 3],
}

#[repr(C)]
#[derive(Default)]
pub struct Placement {
    pose: Pose,
    game_width: f32,
    card_width: f32,
}

const _: () = assert!(size_of::<Pose>() == 28 && size_of::<Placement>() == 36);

// The XR thread in quest_game.c supplies these discriminants.
#[cfg_attr(not(test), allow(dead_code))]
#[repr(i32)]
#[derive(Clone, Copy)]
pub enum Stage {
    Loading = 0,
    Active = 1,
    Failed = 2,
    Retryable = 3,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Hidden = 0,
    Wait = 1,
    Run = 2,
    Retry = 3,
    Quit = 4,
}

// Physical Touch bits from pose.h. Either controller can operate the cards.
const RETRY: u32 = 1 | 4; // A or X
const QUIT: u32 = 2 | 8; // B or Y
const DISTANCE: f32 = 2.4;
const BASE_WIDTH: f32 = 3.36;

impl Pose {
    /// Keep the screen upright at eye height, even when looking straight up
    /// or down. At a pole the right axis still gives a horizontal heading.
    fn ahead(self) -> Option<Self> {
        let norm = self.orientation.iter().map(|x| x * x).sum::<f32>();
        if !(norm > 0.99 && norm < 1.01 && self.position.iter().all(|x| x.is_finite())) {
            return None;
        }
        let [x, y, z, w] = self.orientation;
        let back_x = 2.0 * (x * z + w * y);
        let back_z = 1.0 - 2.0 * (x * x + y * y);
        let yaw = if back_x.hypot(back_z) > 1e-5 {
            back_x.atan2(back_z)
        } else {
            (2.0 * (w * y - x * z)).atan2(1.0 - 2.0 * (y * y + z * z))
        };
        let (sin, cos) = yaw.sin_cos();
        let (half_sin, half_cos) = (yaw * 0.5).sin_cos();
        let [x, y, z] = self.position;
        Some(Self {
            orientation: [0.0, half_sin, 0.0, half_cos],
            position: [x - sin * DISTANCE, y, z - cos * DISTANCE],
        })
    }
}

#[derive(Default)]
pub struct Screen {
    anchor: Option<Pose>,
    pending: bool,
    adjusting: bool,
    stick_used: bool,
    size_step: i8,
    retry_buttons: u32,
}

impl Screen {
    fn place(&mut self, head: Option<&Pose>) -> Option<Placement> {
        // A recenter pulse can arrive during a gap in tracking. Continue to
        // show the old anchor until a new pose is valid.
        if (self.pending || self.anchor.is_none())
            && let Some(next) = head.copied().and_then(Pose::ahead)
        {
            self.anchor = Some(next);
            self.pending = false;
        }
        let game_width = BASE_WIDTH + 0.4 * f32::from(self.size_step);
        Some(Placement {
            pose: self.anchor?,
            game_width,
            card_width: game_width * (DISTANCE / BASE_WIDTH),
        })
    }

    fn controls(&mut self, menu: bool, recenter: bool, pad: &mut Pad) {
        // Consume a held Retry until each pressed button is released.
        self.retry_buttons &= pad.b;
        pad.edge &= !self.retry_buttons;
        pad.b &= !self.retry_buttons;

        self.pending |= recenter;
        self.adjusting = recenter || (menu && self.adjusting);
        // Wait for the stick to spring back before another resize or
        // returning camera control to the guest.
        let (x, y) = (pad.rx.abs(), pad.ry.abs());
        if x < 0.35 && y < 0.35 {
            self.stick_used = false;
        }
        if self.adjusting && !self.stick_used && y >= 0.7 && y > x {
            self.size_step = (self.size_step + if pad.ry > 0.0 { 1 } else { -1 }).clamp(-2, 2);
            self.stick_used = true;
        }
        if menu || self.stick_used {
            pad.rx = 0.0;
            pad.ry = 0.0;
        }
    }

    fn action(&mut self, stage: Stage, pad: &Pad) -> Action {
        match stage {
            Stage::Active => Action::Run,
            Stage::Loading => Action::Wait,
            Stage::Failed | Stage::Retryable if pad.edge & QUIT != 0 => Action::Quit,
            Stage::Retryable if pad.edge & RETRY != 0 => {
                self.retry_buttons = pad.b & RETRY;
                Action::Retry
            }
            _ => Action::Wait,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn quest_screen_new() -> *mut Screen {
    Box::into_raw(Box::default())
}

/// Called on the XR thread, before guest boot as well as during play.
/// A missing head means tracking is unavailable. The pad is filtered in
/// place for quest_frame. Hidden is the only action without a placement.
#[unsafe(no_mangle)]
pub extern "C" fn quest_screen_step(
    screen: &mut Screen,
    head: Option<&Pose>,
    menu: bool,
    recenter: bool,
    focused: bool,
    stage: Stage,
    pad: &mut Pad,
    placement: &mut Placement,
) -> Action {
    // The XR loop supplies an empty pad out of focus. It is not evidence
    // that a held retry button or a deflected stick has been released.
    if focused {
        screen.controls(menu, recenter, pad);
    } else {
        screen.adjusting = false;
    }
    let Some(next) = screen.place(head) else {
        return Action::Hidden;
    };
    *placement = next;
    if focused {
        screen.action(stage, pad)
    } else {
        Action::Wait
    }
}

/// # Safety
/// Pass null or the unique result of quest_screen_new, once, after all steps.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quest_screen_free(screen: *mut Screen) {
    if !screen.is_null() {
        // SAFETY: the XR thread returns the pointer created by Box::into_raw.
        unsafe { drop(Box::from_raw(screen)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_1_SQRT_2;

    const HEAD: Pose = Pose {
        orientation: [0., 0., 0., 1.],
        position: [0., 1.65, 0.],
    };

    fn near(left: f32, right: f32) {
        assert!((left - right).abs() < 1e-4, "{left} != {right}");
    }

    #[test]
    fn recenter_survives_tracking_loss_and_does_not_drag_the_screen() {
        let mut s = Screen::default();
        assert!(s.place(None).is_none());
        assert!(s.place(Some(&Pose::default())).is_none());
        let placed = s.place(Some(&HEAD)).unwrap();
        assert_eq!(placed.pose.position, [0., 1.65, -2.4]);
        near(placed.card_width, 2.4);
        near(placed.game_width, 3.36);
        let turned = Pose {
            orientation: [0., FRAC_1_SQRT_2, 0., FRAC_1_SQRT_2],
            position: [0., 1.1, 0.],
        };
        assert_eq!(s.place(Some(&turned)).unwrap().pose, placed.pose);
        s.controls(true, true, &mut Pad::default());
        let bad_position = Pose {
            position: [f32::NAN, 0., 0.],
            ..HEAD
        };
        let bad_orientation = Pose {
            orientation: [0., f32::INFINITY, 0., 0.],
            ..HEAD
        };
        for head in [None, Some(&bad_position), Some(&bad_orientation)] {
            assert_eq!(s.place(head).unwrap().pose, placed.pose);
            assert!(s.pending);
        }
        let moved = s.place(Some(&turned)).unwrap().pose;
        assert!(!s.pending);
        near(moved.position[0], -2.4);
        near(moved.position[1], 1.1);
        near(moved.position[2], 0.);
        assert_eq!(s.place(Some(&HEAD)).unwrap().pose, moved);
    }

    #[test]
    fn upright_heading_when_looking_straight_up_or_down() {
        for sign in [-1., 1.] {
            // A quarter turn to the left followed by a vertical pitch.
            let tilted = Pose {
                orientation: [sign * 0.5, 0.5, -sign * 0.5, 0.5],
                ..HEAD
            };
            let flat = tilted.ahead().unwrap();
            assert_eq!(flat.orientation[0], 0.);
            assert_eq!(flat.orientation[2], 0.);
            near(flat.orientation[1], FRAC_1_SQRT_2);
            near(flat.position[0], -2.4);
            near(flat.position[1], 1.65);
            near(flat.position[2], 0.);
        }
    }

    fn stick(x: f32, y: f32) -> Pad {
        Pad {
            rx: x,
            ry: y,
            ..Pad::default()
        }
    }

    #[test]
    fn resize_needs_a_hold_and_one_vertical_stroke_per_step() {
        let mut s = Screen::default();
        s.controls(true, false, &mut stick(0., 1.));
        assert_eq!(s.size_step, 0);
        s.controls(true, true, &mut stick(1., 0.9));
        assert_eq!(s.size_step, 0);
        s.controls(true, false, &mut stick(0., 0.7));
        for y in [1., 0.5, 0.35, -1.] {
            s.controls(true, false, &mut stick(0., y));
            assert_eq!(s.size_step, 1);
        }
        for (sign, expected) in [(1., 4.16), (-1., 2.56)] {
            for _ in 0..8 {
                s.controls(true, false, &mut stick(0., 0.));
                s.controls(true, false, &mut stick(0., sign));
            }
            let placement = s.place(Some(&HEAD)).unwrap();
            near(placement.game_width, expected);
            near(
                placement.card_width / placement.game_width,
                DISTANCE / BASE_WIDTH,
            );
        }
        let mut released = stick(0., -1.);
        s.controls(false, false, &mut released);
        assert_eq!(released.ry, 0.);
        s.controls(false, false, &mut stick(0., 0.1));
        let mut guest = stick(0., 0.8);
        s.controls(false, false, &mut guest);
        assert_eq!(guest.ry, 0.8);
    }

    #[test]
    fn either_controller_can_retry_but_quit_wins_and_loading_cannot_skip() {
        for edge in [1, 4] {
            let mut s = Screen::default();
            let pad = Pad {
                b: edge,
                edge,
                ..Pad::default()
            };
            assert_eq!(s.action(Stage::Failed, &pad), Action::Wait);
            assert_eq!(s.action(Stage::Retryable, &pad), Action::Retry);
            for quit in [2, 8] {
                let both = Pad {
                    edge: edge | quit,
                    ..pad
                };
                assert_eq!(s.action(Stage::Retryable, &both), Action::Quit);
                assert_eq!(s.action(Stage::Failed, &both), Action::Quit);
                assert_eq!(s.action(Stage::Loading, &both), Action::Wait);
                assert_eq!(s.action(Stage::Active, &both), Action::Run);
            }
        }
    }

    #[test]
    fn held_retry_stays_consumed_across_focus_loss_until_physical_release() {
        let mut s = Screen::default();
        let mut p = Placement::default();
        let mut step = |focused, stage, pad: &mut Pad| {
            quest_screen_step(
                &mut s,
                Some(&HEAD),
                false,
                false,
                focused,
                stage,
                pad,
                &mut p,
            )
        };
        let mut held = Pad {
            b: RETRY,
            edge: RETRY,
            ..Pad::default()
        };
        assert_eq!(step(true, Stage::Retryable, &mut held), Action::Retry);
        let mut empty = Pad {
            edge: QUIT,
            ..Pad::default()
        };
        assert_eq!(step(false, Stage::Failed, &mut empty), Action::Wait);
        held.b |= 2;
        held.edge |= 2;
        assert_eq!(step(true, Stage::Active, &mut held), Action::Run);
        assert_eq!((held.b, held.edge), (2, 2));
        step(true, Stage::Active, &mut Pad::default());
        let mut again = Pad {
            b: RETRY,
            edge: RETRY,
            ..Pad::default()
        };
        step(true, Stage::Active, &mut again);
        assert_eq!((again.b, again.edge), (RETRY, RETRY));
    }
}
