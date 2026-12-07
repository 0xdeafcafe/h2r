//! The light probe's source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.pick" `lights` and "render.lights.mask"): the requests become
//! `native_render::light_probe` ones that the next walking frame's light
//! stages answer (`native_lights_glue`'s `RunPass`), and the answers are
//! named with the lights' numbers and positions
//! (`native_render::light_toggles`).

use crate::render_agent::{LightsAnswer, LightsRequest, LightsSource};
use agent_proto_render::PickLight;
use native_render::light_probe::{self, Answer, Request};
use native_render::light_toggles;

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_lights_source(LightsSource { arm, take });
}

fn arm(request: &LightsRequest) -> Result<u64, String> {
    Ok(light_probe::arm(match *request {
        LightsRequest::Point { u, v } => {
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                return Err(format!("the point ({u}, {v}) is outside the window"));
            }
            Request::Point { u, v }
        }
        LightsRequest::Mask { n } => {
            let known = light_toggles::count();
            if n >= known {
                return Err(format!(
                    "no light {n}: {known} lights have a number so far (the native_lights log line gives one when a light first draws)"
                ));
            }
            Request::Mask { light: n }
        }
    }))
}

fn take(seq: u64) -> Option<Result<LightsAnswer, String>> {
    light_probe::take(seq).map(|r| r.map(answer))
}

fn answer(a: Answer) -> LightsAnswer {
    match a {
        Answer::Point { lit, skipped, .. } => {
            let mut lights: Vec<PickLight> = lit
                .iter()
                .map(|l| PickLight {
                    n: l.light,
                    position: light_toggles::origin(l.light).unwrap_or_default(),
                    layer: l.layer,
                    contribution: l.luma(),
                    rgb: l.rgb,
                    source: native_render::glow_lights::is_glow(l.light).then(|| "glow".to_owned()),
                })
                .collect();
            lights.sort_by(|a, b| b.contribution.total_cmp(&a.contribution));
            LightsAnswer::Point { lights, skipped }
        }
        Answer::Mask { light, size, lit, skipped } => LightsAnswer::Mask {
            n: light,
            position: light_toggles::origin(light).unwrap_or_default(),
            size,
            lit,
            skipped,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::light_probe::Lit;

    #[test]
    fn a_point_answer_names_the_lights_brightest_first() {
        let (a, _) = light_toggles::ordinal([7, 8, 9]);
        let lit = vec![
            Lit { light: a, layer: 12, rgb: [0.1, 0.1, 0.1] },
            Lit { light: a, layer: 13, rgb: [0.5, 0.5, 0.5] },
        ];
        let LightsAnswer::Point { lights, skipped } =
            answer(Answer::Point { texel: (1, 1), size: (2, 2), lit, skipped: 2 })
        else {
            panic!("a point")
        };
        assert_eq!(skipped, 2);
        assert_eq!(lights.iter().map(|l| l.layer).collect::<Vec<_>>(), vec![13, 12]);
        assert_eq!(lights[0].position, [f32::from_bits(7), f32::from_bits(8), f32::from_bits(9)]);
        assert_eq!(lights[0].source, None, "the game's own light");
        native_render::glow_lights::mark(a);
        let LightsAnswer::Point { lights, .. } = answer(Answer::Point {
            texel: (1, 1),
            size: (2, 2),
            lit: vec![Lit { light: a, layer: 12, rgb: [0.1, 0.2, 0.9] }],
            skipped: 0,
        }) else {
            panic!("a point")
        };
        assert_eq!(lights[0].source.as_deref(), Some("glow"), "a glow light is named");
    }

    #[test]
    fn a_mask_of_an_unknown_light_is_refused() {
        let known = light_toggles::count();
        assert!(arm(&LightsRequest::Mask { n: known + 1000 }).is_err());
        assert!(arm(&LightsRequest::Point { u: 2.0, v: 0.5 }).is_err());
    }
}
