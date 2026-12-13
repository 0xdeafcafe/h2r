//! The custom level's authored lights, shared by the transport report
//! and the GPU lightmap bake. No target pixels enter the solve.
use super::{Group, Sources, V3, World, add, cache, mul, scale, solve, transport};
use anyhow::{Result, ensure};

/// Accumulate each linear source group's contribution in the transport
/// cache's 0..255 units. PageLight converts back to page units once.
pub(super) fn solve_level(
    world: &World,
    t: &transport::Transport,
    sources: &Sources,
    sun_colours: &[V3],
    sky_colours: &[V3],
    sky_gain: f32,
) -> Result<cache::Baseline> {
    ensure!(t.skies == sources.skies && sky_colours.len() == sources.skies as usize, "transport skies differ from this level");
    ensure!(sun_colours.len() == sources.suns.len(), "missing sun colour");
    ensure!(sources.light_colours.len() == sources.definitions as usize, "missing light colour");
    ensure!(t.footprints.iter().all(|f| (f.light as usize) < sources.lights.len()), "transport lights differ from this level");
    let stored = |c| scale(c, 1.0 / cache::PAGE_UNIT);
    let mut baseline = cache::Baseline {
        gain: 1.0,
        surfels: vec![[0.0; 3]; t.surfels.len()],
        receivers: vec![[0.0; 3]; t.receivers.len()],
        probes: vec![[[0.0; 3]; 9]; t.probes.len()],
        sky: sky_colours.iter().flat_map(|&c| std::iter::repeat_n(stored(scale(c, sky_gain)), transport::SKY_BINS)).collect(),
        suns: sun_colours.iter().copied().map(stored).collect(),
        glows: vec![stored([1.0; 3]); sources.glows as usize],
        lights: sources.light_colours.iter().copied().map(stored).collect(),
        ..Default::default()
    };
    let rho = solve::reflectance(t, baseline.gain);
    for group in Group::all(sources) {
        let colour = match group {
            Group::Sun(i) => baseline.suns[i as usize],
            Group::Sky(i) => baseline.sky[i as usize * transport::SKY_BINS],
            Group::Light(i) => baseline.lights[i as usize],
            Group::Glow(i) => baseline.glows[i as usize],
        };
        if colour == [0.0; 3] {
            continue;
        }
        let direct = solve::Direct::of(world, t, sources, group);
        let solved = solve::group(t, &rho, &direct);
        for (sum, &value) in baseline.surfels.iter_mut().zip(&solved.surfel) {
            *sum = add(*sum, mul(value, colour));
        }
        for (i, sum) in baseline.receivers.iter_mut().enumerate() {
            *sum = add(*sum, mul(solved.receiver(i), colour));
        }
        for (probe, value) in baseline.probes.iter_mut().zip(&solved.probes) {
            for (sum, &sh) in probe.iter_mut().zip(value) {
                *sum = add(*sum, mul(sh, colour));
            }
        }
    }
    Ok(baseline)
}
