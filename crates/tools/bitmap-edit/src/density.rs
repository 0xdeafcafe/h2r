//! How sharp a picture is on a model, in numbers and in words: the dots to a
//! unit of a face, what a shade of the stretch colours means, and what a
//! piece needs to be as sharp as another. Sharpness is dots on a length
//! beside the usual, 1 being as usual, and how wide a dot is goes the other
//! way.

use crate::unwrap::{Face, MOST_STRETCH};

/// The dots of a picture of `size` to a world unit on `face`, the same way
/// round as a square with its room has them. None for a face with no room on
/// the model or the picture.
pub fn to_a_unit(face: &Face, size: [u32; 2]) -> Option<f32> {
    let [a, b, c] = face.at;
    let side = |p: [f32; 3]| [0, 1, 2].map(|i| f64::from(p[i]) - f64::from(a[i]));
    let [u, v] = [side(b), side(c)];
    let across = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let model = across.iter().map(|v| v * v).sum::<f64>().sqrt();
    let dots = face.uv.map(|p| [0, 1].map(|i| f64::from(p[i]) * f64::from(size[i])));
    let [a, b, c] = dots;
    let picture = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
    let to = (picture / model).sqrt() as f32;
    (model > 1e-12 && picture > 1e-6 && to.is_finite()).then_some(to)
}

/// The sharpness of the shade that lies `along` the scale, 0 at its coarse
/// end and 1 at its sharp one.
pub fn of_shade(along: f32) -> f32 {
    MOST_STRETCH.powf(2.0 * along.clamp(0.0, 1.0) - 1.0)
}

/// How wide the dots of a piece as `sharp` as that are beside the usual.
pub fn dots(sharp: f32) -> &'static str {
    let wide = 1.0 / sharp.max(1e-6);
    match () {
        _ if wide > 3.0 => "Its dots are over three times as wide",
        _ if wide > 2.0 => "Its dots are over twice as wide",
        _ if wide > 1.5 => "Its dots are over half as wide again",
        _ if wide > 4.0 / 3.0 => "Its dots are over a third bigger",
        _ if wide > 1.25 => "Its dots are over a quarter bigger",
        _ if wide > 1.1 => "Its dots are a little bigger",
        _ if sharp > 2.0 => "Its dots are under half as wide",
        _ if sharp > 1.5 => "Its dots are over a third smaller",
        _ if sharp > 1.1 => "Its dots are a little smaller",
        _ => "Its dots are as big as the rest",
    }
}

/// What a piece as `sharp` as that needs to become `to`: how many times the
/// room it has. `covers` is the share of the picture it lies on, and `free`
/// the share nothing lies on. None when it needs no more than it has.
pub fn needs(sharp: f32, to: f32, covers: f32, free: f32) -> Option<String> {
    let times = (to / sharp).powi(2);
    if !times.is_finite() || times < 1.05 {
        return None;
    }
    let much = match times {
        t if t < 1.9 => format!("{:.0}% more", (t - 1.0) * 100.0),
        t if t < 2.15 => "twice the".to_owned(),
        t => format!("{t:.1} times the"),
    };
    let fits = if covers * (times - 1.0) > free {
        "There is not enough free, so the other pieces would shrink to fit"
    } else {
        "There is enough free"
    };
    Some(format!("At {to:.1}× it needs {much} room on the picture. {fits}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unwrap::FaceName;

    fn face(side: f32, over: f32) -> Face {
        let at = [[0.0; 3], [side, 0.0, 0.0], [0.0, 0.0, side]];
        Face { name: FaceName { section: 0, face: 0 }, material: 0, at, uv: [[0.0; 2], [over, 0.0], [0.0, over]] }
    }

    #[test]
    fn dots_are_counted_along_a_unit_of_the_model() {
        assert_eq!(to_a_unit(&face(1.0, 0.5), [64, 64]), Some(32.0));
        assert_eq!(to_a_unit(&face(2.0, 0.5), [64, 64]), Some(16.0));
        assert_eq!(to_a_unit(&face(1.0, 0.5), [64, 16]), Some(16.0), "half as many one way, twice the other");
        assert_eq!(to_a_unit(&face(0.0, 0.5), [64, 64]), None);
        assert_eq!(to_a_unit(&face(1.0, 0.0), [64, 64]), None);
    }

    #[test]
    fn a_shade_says_what_the_colours_do() {
        assert_eq!([of_shade(0.0), of_shade(0.5), of_shade(1.0)], [0.25, 1.0, 4.0]);
        assert_eq!(of_shade(7.0), 4.0);
    }

    #[test]
    fn what_is_wrong_with_a_piece_is_said_in_words() {
        assert_eq!(dots(0.7), "Its dots are over a third bigger");
        assert_eq!(dots(0.3), "Its dots are over three times as wide");
        assert_eq!(dots(1.0), "Its dots are as big as the rest");
        assert_eq!(dots(1.2), "Its dots are a little smaller");
        assert_eq!(dots(0.0), "Its dots are over three times as wide");
    }

    #[test]
    fn more_room_is_asked_for_only_when_it_is_needed() {
        let said = needs(0.7, 1.0, 0.13, 0.05).unwrap();
        assert_eq!(said, "At 1.0× it needs twice the room on the picture. There is not enough free, so the other pieces would shrink to fit.");
        assert!(needs(0.7, 1.0, 0.02, 0.4).unwrap().ends_with("There is enough free."));
        assert_eq!(needs(1.0, 1.0, 0.1, 0.0), None);
        assert_eq!(needs(1.3, 1.0, 0.1, 0.0), None);
        assert_eq!(needs(0.0, 1.0, 0.1, 0.0), None);
        assert!(needs(0.5, 1.0, 0.1, 0.0).unwrap().contains("4.0 times the room"));
    }
}
