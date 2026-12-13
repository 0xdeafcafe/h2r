//! `render.sun.coverage`' source (docs/extensions/agent/agent-api-render.md,
//! "render.sun.coverage"): the coverage the sun shadow's last planned frame
//! published (`native_render::sun_world::coverage`) as the agent's answer.

use agent_proto_render::{SunShadowCoverage, SunShadowRedraw};
use native_render::sun_world::{self, SunCoverage};

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_sun_coverage_source(|| sun_world::coverage().map(answer));
}

fn answer(c: SunCoverage) -> SunShadowCoverage {
    SunShadowCoverage {
        centre: c.centre,
        half: c.half,
        texel: c.texel,
        to_light: c.to_light,
        redraw: c.redraw.map(|r| SunShadowRedraw {
            bands_done: r.bands_done,
            bands: r.bands,
            to_light: r.to_light,
        }),
        moving_centre: c.moving_centre,
        moving_half: c.moving_half,
        moving_texel: c.moving_texel,
        fade: c.fade,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::sun_world::Redraw;

    #[test]
    fn the_coverage_keeps_the_read_map_and_the_redraw_apart() {
        let c = SunCoverage {
            centre: [1.0, 2.0, 3.0],
            half: 128.0,
            texel: 0.25,
            to_light: [0.0, 0.0, 1.0],
            redraw: Some(Redraw {
                bands_done: 1,
                bands: 4,
                to_light: [0.0, 1.0, 0.0],
            }),
            moving_centre: [4.0, 5.0, 6.0],
            moving_half: 24.0,
            moving_texel: 0.09375,
            fade: [70.0, 100.0],
        };
        let a = answer(c);
        assert_eq!(
            (a.centre, a.half, a.texel, a.to_light),
            ([1.0, 2.0, 3.0], 128.0, 0.25, [0.0, 0.0, 1.0])
        );
        assert_eq!(
            (a.moving_centre, a.moving_half, a.moving_texel, a.fade),
            ([4.0, 5.0, 6.0], 24.0, 0.09375, [70.0, 100.0])
        );
        let r = a.redraw.expect("a redraw");
        assert_eq!((r.bands_done, r.bands, r.to_light), (1, 4, [0.0, 1.0, 0.0]));
        assert!(answer(SunCoverage { redraw: None, ..c }).redraw.is_none());
    }
}
