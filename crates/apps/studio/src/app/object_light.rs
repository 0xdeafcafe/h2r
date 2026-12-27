//! The light one object stands in when it is drawn alone in the browser: the
//! open level's sun and sky, or a bright morning. h2studio takes it from a
//! floor of the level (`app::object_lights`). [`shape_light`] is both's.

#[cfg(any(test, not(feature = "native")))]
use level_objects::host;
use level_objects::host::ObjectLight;
use scenario_edit::native_view::preview::{Lamp, ShapeLight};

#[cfg(any(test, not(feature = "native")))]
use super::App;

/// The sun of a map with none, or of one that is only browsed: a bright
/// late morning.
#[cfg(any(test, not(feature = "native")))]
const SUN: ([f32; 3], [f32; 3]) = ([1.0, 0.95, 0.87], [0.45, -0.45, 0.77]);

/// The light of the open level's sun and sky on an object in the open, as
/// the World lights one with no floor under it.
#[cfg(any(test, not(feature = "native")))]
pub(crate) fn level_light(app: &App) -> ObjectLight {
    let open = app.browsing().is_none();
    let sun = app
        .session
        .scene()
        .filter(|_| open)
        .and_then(|s| s.atmosphere.sun);
    let light = host::floor_light(None, Some(sun.map_or(SUN, |s| s.light())));
    // A sun always gives one: this is its base map as it is.
    light.unwrap_or(by_its_colours())
}

/// The light that shows an object by its colours: as much from everywhere as
/// draws a base map whole, and none from anywhere.
pub(crate) fn by_its_colours() -> ObjectLight {
    let down = [0.0, 0.0, -1.0];
    ObjectLight {
        ambient: [0.5; 3],
        primary: [0.0; 3],
        primary_direction: down,
        secondary: [0.0; 3],
        secondary_direction: down,
    }
}

/// The same on a shape that is not an object.
pub(crate) fn shape_light(light: &ObjectLight) -> ShapeLight {
    let lamp = |colour, from: [f32; 3]| Lamp {
        colour,
        toward: from.map(|v| -v),
    };
    ShapeLight {
        ambient: light.ambient,
        lamps: [
            lamp(light.primary, light.primary_direction),
            lamp(light.secondary, light.secondary_direction),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By its colours alone an object has the same light on every side.
    #[test]
    fn an_object_by_its_colours_has_no_lamp() {
        let light = by_its_colours();
        assert_eq!((light.primary, light.secondary), ([0.0; 3], [0.0; 3]));
        assert_eq!(light.ambient, [0.5; 3], "half range is a base map whole");
    }

    /// With no level open an object is lit as by day, from above, and a
    /// shape takes the very same light.
    #[test]
    fn with_no_level_it_is_a_bright_morning() {
        let light = level_light(&App::new());
        let shape = shape_light(&light);
        let brightest = shape.lamps[0];
        assert!(brightest.toward[2] > 0.2, "{brightest:?} is above");
        let whole =
            |c: usize| shape.ambient[c] + shape.lamps.iter().map(|l| l.colour[c]).sum::<f32>();
        assert!(
            (0..3).all(|c| whole(c) > 0.4 && whole(c) < 1.0),
            "{shape:?} draws the base map near whole"
        );
        assert_eq!(shape.ambient, light.ambient);
    }
}
