//! The block-out's lights and the disc maps its looks read from
//! (docs/apps/studio/blockout.md, "Lighting"): the template's `lights`
//! with the document's `mood` over them ([`lights`]), the lights the build
//! lights the map with and the look flow measures under, and the maps a
//! starter pick's shader is read from ([`Sources`], `app::look`).

use blockout_build::{Mood, Starter};
use content_kit::stage::layout::{Layout, Light, Lights, Player};
use scenario_edit::MapSource;

use crate::app::App;

/// Where the shaders are read from: the disc maps the preview may open.
#[derive(Default)]
pub(crate) struct Sources {
    /// Disc maps by name: the base and each set's.
    pub maps: Vec<(String, MapSource)>,
}

impl Sources {
    /// The maps `built` may read its shaders from, off the open source: the
    /// document's base and the map each set was picked from.
    pub fn of(app: &App, base: &str) -> Sources {
        let Some(source) = app.source() else {
            return Sources::default();
        };
        let mut wanted = vec![base.to_owned()];
        if let Ok(s) = Starter::builtin() {
            wanted.extend(s.maps.values().cloned());
        }
        let have = source.map_names();
        let mut maps: Vec<(String, MapSource)> = Vec::new();
        for want in wanted {
            let Some(name) = have.iter().find(|n| n.eq_ignore_ascii_case(&want)) else {
                continue;
            };
            if maps.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                continue;
            }
            if let Ok((path, region)) = source.location(name) {
                maps.push((name.clone(), MapSource::region(path, region)));
            }
        }
        Sources { maps }
    }
}

/// The template's `lights` block as the stage lights a day bay with it: the
/// sun and the sky fill, the layout of one bay.
pub(crate) fn quick_layout() -> Result<Layout, String> {
    let t = starter_map::Template::builtin().map_err(|e| e.to_string())?;
    let mut layout = t
        .layout(Player { height: 0.7, radius: 0.2 })
        .map_err(|e| e.to_string())?;
    layout.bays[0].light = Light::Day;
    Ok(layout)
}

/// [`quick_layout`] lit by `mood` over the template's `lights`
/// (`blockout_build::mood`); with none, the template's exactly.
pub(crate) fn quick_layout_lit(mood: Option<&Mood>) -> Result<Layout, String> {
    let mut layout = quick_layout()?;
    if let Some(m) = mood {
        m.apply(&mut layout.lights);
    }
    Ok(layout)
}

/// The lights a document lights with: the template's, its `mood` over
/// them. The look flow measures and previews under these.
pub(crate) fn lights(mood: Option<&Mood>) -> Result<Lights, String> {
    quick_layout_lit(mood).map(|l| l.lights)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_quick_layout_is_one_day_bay_with_the_templates_lights() {
        let l = quick_layout().expect("the layout");
        assert_eq!(l.bays.len(), 1);
        assert_eq!(l.bays[0].light, Light::Day);
        assert!(l.lights.sun.power > 0.0);
    }

    /// The lights read the document's mood: no mood is the template's
    /// exactly; a mood's sun is the one lit with.
    #[test]
    fn the_lights_are_the_templates_without_a_mood_and_change_with_one() {
        use blockout_build::mood::{Fill, Sun};
        assert_eq!(quick_layout_lit(None).unwrap(), quick_layout().unwrap());
        assert_eq!(quick_layout_lit(Some(&Mood::default())).unwrap(), quick_layout().unwrap());
        let dusk = Mood {
            sun: Some(Sun { azimuth: 30.0, elevation: 12.0, color: [1.0, 0.55, 0.3], intensity: 0.8 }),
            fill: Some(Fill { color: [0.4, 0.5, 1.0], intensity: 0.2 }),
            sky: None,
        };
        let l = lights(Some(&dusk)).unwrap();
        assert_eq!((l.sun.azimuth, l.sun.power), (30.0, 0.8));
        assert_eq!((l.flat, l.dark), (quick_layout().unwrap().lights.flat, quick_layout().unwrap().lights.dark));
    }
}
