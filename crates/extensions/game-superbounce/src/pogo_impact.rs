//! The local Pogo's launch flash, carried by the same image as the world marks.
//! The verdict arrives several ticks after contact. Leave the pressure ring at
//! the landing and let the hot spray ride up with the foot, still in shot.

use gfx::world_lines::{Glow, LineStyle};
use pogo::Style;

use crate::pogo::{FLARE_TICKS, Sample};
use crate::superbounce_charge::{LAUNCH_TICKS, LandingResult};
use crate::superbounce_mode::State;
use crate::superbounce_prompts::Callout;
use crate::superbounce_world::ring;

pub(super) fn append(out: &mut Vec<Callout>, state: &State, sample: &Sample) {
    // Only a chain verdict lights the flare. Reuse its clock, including on
    // repeated presents, pause and seek.
    let f = sample.flare;
    if !(f > 0.0 && f <= 1.0) {
        return;
    }
    let Some(mut foot) = state.position.filter(|p| p.iter().all(|v| v.is_finite())) else {
        return;
    };
    // The pose lives in a private render copy. Estimate the shaft centre
    // from the same mounted keys. Compression lowers the frame by its travel.
    if let Ok(keys) = crate::pogo_pose::keys() {
        let (sin, cos) = state
            .yaw
            .filter(|a| a.is_finite())
            .unwrap_or_default()
            .sin_cos();
        foot[0] += keys.mounted.stick_forward * cos;
        foot[1] += keys.mounted.stick_forward * sin;
        foot[2] += keys.mounted.tuck_lift * sample.tuck;
    }
    let tint = match sample.style {
        Style::Unsc => [1.0, 0.67, 0.22],
        Style::Covenant => [0.84, 0.45, 1.0],
        Style::Forerunner => [0.22, 0.88, 1.0],
    };
    let mark = |anchor, edges, color, width, alpha| Callout {
        anchor,
        edges,
        color,
        label: None,
        style: LineStyle {
            width,
            alpha,
            glow: Some(Glow {
                width: 9.0 * f,
                alpha: 0.55,
            }),
            ..LineStyle::default()
        },
    };
    let spread = 1.0 - f * f;
    if let (Some(tick), Some(hit)) = (state.tick, state.last_landing)
        && hit.result == LandingResult::Bounce
        && tick.wrapping_sub(hit.tick) < LAUNCH_TICKS + FLARE_TICKS
        && hit.at.iter().all(|v| v.is_finite())
    {
        out.push(mark(
            hit.at,
            ring(hit.at, 0.14 + 0.68 * spread, false),
            tint,
            4.0,
            0.9 * f,
        ));
    }

    // Uneven lengths and elevations keep the sparks legible when the
    // camera sees the ring edge-on. The trails shorten as they fly out.
    let mut sparks = Vec::with_capacity(14);
    for i in 0..14 {
        let (sin, cos) = (i as f32 * 2.4).sin_cos();
        let radius = (0.23 + 0.36 * spread) * (0.68 + 0.08 * (i % 5) as f32);
        let height = 0.04 + 0.055 * (i % 4) as f32 - 0.26 * spread;
        let point = |d: f32| {
            [
                foot[0] + cos * radius * d,
                foot[1] + sin * radius * d,
                foot[2] + height * d,
            ]
        };
        sparks.push([point(0.08 + 0.84 * spread), point(1.0)]);
    }
    out.push(mark(foot, sparks, tint, 2.0 + 2.0 * f, f));
    out.push(mark(
        foot,
        ring(foot, 0.046 + 0.12 * spread, false),
        [1.0, 0.98, 0.9],
        6.0,
        f * f,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pogo::{Bounce, Rider, RiderTick};
    use crate::superbounce_charge::Landing;

    #[test]
    fn a_stale_landing_never_pulls_the_flash_off_the_rider() {
        let sample = Rider::new()
            .step(Some(&RiderTick {
                style: Style::Covenant,
                airborne: true,
                vz: 10.0,
                bounce: Some(Bounce {
                    chain: 2,
                    monster: false,
                }),
            }))
            .sample
            .unwrap();
        let mut state = State {
            position: Some([3.0, 4.0, 5.0]),
            tick: Some(100),
            last_landing: Some(Landing {
                result: LandingResult::Bounce,
                tick: 1,
                at: [0.0; 3],
            }),
            ..State::default()
        };
        let mut marks = Vec::new();
        append(&mut marks, &state, &sample);
        assert_eq!(marks.len(), 2);
        assert!(
            marks
                .iter()
                .all(|m| m.anchor[2] >= 5.0 && m.style.glow.is_some())
        );
        marks.clear();
        state.position = None;
        append(&mut marks, &state, &sample);
        assert!(marks.is_empty());
    }

    #[test]
    fn only_a_confirmed_launch_lights_the_foot_and_it_fades_out() {
        let mut rider = Rider::new();
        let mut state = State {
            position: Some([0.0; 3]),
            ..State::default()
        };
        let mut tick = RiderTick {
            style: Style::Unsc,
            airborne: true,
            vz: -9.0,
            bounce: None,
        };
        let mut marks = Vec::new();
        for _ in 0..10 {
            append(&mut marks, &state, &rider.step(Some(&tick)).sample.unwrap());
        }
        tick.airborne = false;
        tick.vz = 0.0;
        append(&mut marks, &state, &rider.step(Some(&tick)).sample.unwrap());
        assert!(marks.is_empty());

        tick.airborne = true;
        tick.vz = 9.0;
        tick.bounce = Some(Bounce {
            chain: 1,
            monster: false,
        });
        state.last_landing = Some(Landing {
            result: LandingResult::Bounce,
            tick: 12,
            at: [0.0; 3],
        });
        let mut alpha = 2.0;
        for age in 0..=FLARE_TICKS {
            marks.clear();
            state.tick = Some(12 + LAUNCH_TICKS + age);
            state.position = Some([0.0, 0.0, 0.3 + age as f32 * 0.2]);
            append(&mut marks, &state, &rider.step(Some(&tick)).sample.unwrap());
            tick.bounce = None;
            if age == FLARE_TICKS {
                assert!(marks.is_empty());
                break;
            }
            assert_eq!(marks.len(), 3);
            assert_eq!(marks[0].anchor, [0.0; 3]);
            assert!(marks[1].anchor[2] >= state.position.unwrap()[2]);
            assert!(marks[1].style.alpha < alpha);
            alpha = marks[1].style.alpha;
        }
    }
}
