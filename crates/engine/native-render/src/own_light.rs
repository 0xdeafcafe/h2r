//! The light of the level's own sky, in force
//! (docs/engine/native-render/post/clouds.md, "A sky of the level's own";
//! [`sky_light::own_light`]): the map load's, from the saved environment,
//! under what the `own.*` params say, which an editor sends while the sky is
//! being made.

use std::sync::{Mutex, MutexGuard};

use sky_clouds::SkyClouds;
use sky_light::own_light::NAMES;
pub use sky_light::own_light::OwnLight;

struct State {
    saved: Option<OwnLight>,
    said: [f32; NAMES.len()],
}

static STATE: Mutex<State> = Mutex::new(State { saved: None, said: [f32::NAN; NAMES.len()] });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn light(&self) -> Option<OwnLight> {
        OwnLight::of_values(self.said).or(self.saved)
    }
}

/// Puts a map load's in force; `None` for a level with no sky of its own.
pub fn set(light: Option<OwnLight>) {
    state().saved = light;
}

/// The light in force. `None` with no such sky, and while the clock has been
/// set: the hour's sun or moon lights the level then.
pub fn now() -> Option<OwnLight> {
    if crate::sun_live::time_now().is_some() { None } else { state().light() }
}

/// How far a lamp's colour goes to white on the clouds. A light scatters many
/// times in a cloud, so a deep orange moon leaves it tan and not orange.
const WHITER: f32 = 0.2;
/// The same in mist, whose written colour has some of its sky's hue already.
const WHITER_IN_MIST: f32 = 0.5;

/// `lamp` gone the share `by` of the way to white.
fn paler(lamp: [f32; 3], by: f32) -> [f32; 3] {
    let most = lamp.into_iter().fold(0.0, f32::max);
    lamp.map(|c| c + (most - c) * by)
}

/// The sun or moon of `own` as mist takes it.
pub(crate) fn in_mist(own: &OwnLight) -> [f32; 3] {
    paler(own.lamp, WHITER_IN_MIST)
}

/// How bright the light from above is where a sky is a night's, and where it is
/// a day's, as a luma. An overcast noon has about 0.18, a sun on the horizon
/// 0.1, half an hour later 0.01, and a night with a moon 0.01 to 0.02.
const NIGHT_TO_DAY: [f32; 2] = [0.03, 0.1];

/// How much what hangs in the air under `own` is shown by the curve that sky
/// is drawn by (`air_shown.wgsl`): all of it by day, none at night, whose mists
/// have the brightness they were made with.
pub(crate) fn by_day(own: &OwnLight) -> f32 {
    let [r, g, b] = own.above;
    let [night, day] = NIGHT_TO_DAY;
    let t = ((0.2126 * r + 0.7152 * g + 0.0722 * b - night) / (day - night)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A cloud layer under `own`, whatever light the layer was given for the sky
/// it was made for: its sun or moon in place of the layer's, and its light
/// from above where there is no sky cube.
pub fn on_clouds(look: &SkyClouds, own: &OwnLight) -> SkyClouds {
    SkyClouds { sun_tint: paler(own.over_clouds(), WHITER), sun_strength: 1.0, ambient: own.above, ..*look }
}

/// Declares the `own.*` params. With one of them unset the map load's holds.
#[cfg(feature = "gpu")]
pub(crate) fn declare(hub: &hot_render::Hub) {
    for (i, name) in NAMES.into_iter().enumerate() {
        let doc = "the light of the level's own sky on its clouds and mist, linear (NaN: the map's saved environment)";
        hub.declare_param_with(name, f32::NAN, doc, move |v| state().said[i] = v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A day's layer and a moon's are lit alike.
    #[test]
    fn clouds_have_the_light_of_the_levels_own_sky() {
        let own = OwnLight { lamp: [0.26, 0.12, 0.01], above: [0.02, 0.01, 0.04], below: [0.0; 3], through: 0.5 };
        let day = SkyClouds::default();
        let amber = SkyClouds { sun_tint: [1.0, 0.7, 0.5], sun_strength: 0.3, ..day };
        let lit = on_clouds(&day, &own);
        let (lamp, tint) = (own.over_clouds(), lit.sun_tint);
        assert_eq!((tint[0], lit.sun_strength, lit.ambient), (lamp[0], 1.0, own.above));
        assert!(tint[0] > tint[1] && tint[1] > tint[2] && tint[2] > lamp[2], "orange, and paler than the moon: {tint:?}");
        let mist = in_mist(&own);
        assert!(mist[0] == own.lamp[0] && mist[0] > mist[1] && mist[1] > mist[2] && mist[2] > 0.3 * mist[0], "{mist:?}");
        assert_eq!(on_clouds(&amber, &own), on_clouds(&day, &own));
        assert_eq!((lit.coverage, lit.silver), (day.coverage, day.silver), "the rest is the layer's");
    }

    #[test]
    fn what_an_editor_says_goes_over_the_map_loads_once_it_is_whole() {
        let light = |lamp: f32| OwnLight { lamp: [lamp; 3], above: [0.1; 3], below: [0.0; 3], through: 1.0 };
        let mut state = State { saved: None, said: [f32::NAN; NAMES.len()] };
        assert_eq!(state.light(), None);
        state.saved = Some(light(0.5));
        state.said[0] = 2.0;
        assert_eq!(state.light(), Some(light(0.5)));
        state.said = light(2.0).values();
        assert_eq!(state.light(), Some(light(2.0)));
    }
}
