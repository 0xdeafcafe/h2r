//! The marks round the clouds in a picture (docs/apps/studio/clouds-editor.md,
//! "In the sky"): the blue ring is how much of the sky they cover, the white
//! one how large they are, the arrow up how thick, and the gold arrow the
//! wind. The Skybox and World's own picture both draw these, and what a drag
//! on one makes of the clouds is `app::clouds_hands`'.

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::clouds_hands::{CloudGrip, CloudMarks};
use crate::app::sky_screen::Hand;
use crate::ui::kit::marks::Over;
use crate::ui::kit::tokens::{self as t, size, space};

type Place = Option<[f32; 2]>;

/// What the marks are of: the ways from the eye, what each says, and what
/// cannot be dragged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CloudSeen {
    pub marks: CloudMarks,
    /// "Cover 45%", and so on.
    pub cover: String,
    pub thick: String,
    pub wind: String,
    /// Something else says where they are, so they are not moved, sized or
    /// spread.
    pub stay: bool,
    /// They are painted on the sky, so they have a size and a cover and no
    /// depth.
    pub flat: bool,
}

/// The clouds of the level from `eye`, in a picture that looks `way`.
pub(crate) fn seen(app: &mut App, eye: [f32; 3], way: [f32; 3]) -> Option<CloudSeen> {
    let marks = app.cloud_marks(eye, way)?;
    let layer = app.clouds_layer()?;
    let (_, speed) = crate::app::clouds_hands::blows(&layer);
    Some(CloudSeen {
        marks,
        cover: format!("Cover {:.0}%", layer.coverage * 100.0),
        thick: format!("Thickness {:.0} units", layer.thickness),
        wind: format!("Wind {speed:.1}"),
        stay: app.clouds_grip_off(CloudGrip::Size).is_some(),
        flat: app.clouds_flat(),
    })
}

/// The marks in a picture, 0 to 1 over it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Placed {
    mid: Place,
    edge: Vec<Place>,
    reach: Vec<Place>,
    size: [Place; 4],
    cover: Place,
    top: Place,
    wind: Place,
    stay: bool,
    flat: bool,
    says: [String; 3],
}

impl Placed {
    /// `at` answers where a way from the eye is in the picture.
    pub(crate) fn new(seen: &CloudSeen, at: impl Fn([f32; 3]) -> Place) -> Self {
        let closed = |ways: &[[f32; 3]]| -> Vec<_> { ways.iter().chain(ways.first()).map(|w| at(*w)).collect() };
        let marks = &seen.marks;
        Self {
            mid: at(marks.mid),
            edge: closed(&marks.edge),
            reach: closed(&marks.reach),
            size: marks.size.map(&at),
            cover: at(marks.cover),
            top: at(marks.top).filter(|_| !seen.flat),
            wind: at(marks.wind),
            stay: seen.stay,
            flat: seen.flat,
            says: [seen.cover.clone(), seen.thick.clone(), seen.wind.clone()],
        }
    }

    /// The mark a press at `at`, in points, takes hold of.
    pub(crate) fn mark(&self, room: [f32; 2], at: [f32; 2]) -> Option<CloudGrip> {
        let marks = Over::new([0.0; 2], room);
        let on = |p: Place| p.is_some_and(|p| marks.on_handle(p, at));
        if on(self.top) {
            return Some(CloudGrip::Depth);
        }
        if on(self.wind) {
            return Some(CloudGrip::Wind);
        }
        if self.stay {
            return None;
        }
        if on(self.cover) {
            return Some(CloudGrip::Cover);
        }
        self.size.into_iter().any(on).then_some(CloudGrip::Size)
    }

    /// The same, or a cloud: with Move in hand any place is one.
    pub(crate) fn grip(&self, room: [f32; 2], at: [f32; 2], hand: Hand) -> Option<CloudGrip> {
        if let Some(mark) = self.mark(room, at) {
            return Some(mark);
        }
        // They stay where they are painted: the press is the sky's.
        if self.flat {
            return None;
        }
        match hand {
            Hand::Move => Some(CloudGrip::Body),
            Hand::Size if !self.stay => Some(CloudGrip::Size),
            _ => within(&self.edge, [0, 1].map(|i| at[i] / room[i].max(1.0))).then_some(CloudGrip::Body),
        }
    }

    /// The faint line round one cloud, while the pointer is over its row.
    pub(crate) fn hint(&self, marks: &Over) {
        marks.trace(&self.edge, t::MARK_PART, false);
    }

    /// `hot` is the mark that is held or under the pointer.
    pub(crate) fn draw(&self, ui: &Ui, marks: &Over, hot: Option<CloudGrip>) {
        let says = |at: Place, words: &str, ink: [f32; 4]| {
            if let Some(at) = at {
                let [x, y] = marks.place(at);
                marks.chip(ui, [x + 2.0 * space::WORD, y - size::TOOL * 0.5], words, ink);
            }
        };
        let [cover, thick, wind] = &self.says;
        marks.trace(&self.edge, t::MARK, true);
        if !self.stay {
            marks.trace(&self.reach, t::STAGE_LINK, false);
            for square in self.size.into_iter().flatten() {
                marks.square(square, hot == Some(CloudGrip::Size));
            }
            if let Some(at) = self.cover {
                marks.knob(at, t::STAGE_LINK, hot == Some(CloudGrip::Cover));
            }
        }
        if let Some((mid, top)) = self.mid.zip(self.top) {
            marks.arrow(mid, top, t::STAGE_LINK, hot == Some(CloudGrip::Depth));
        }
        if let Some((mid, end)) = self.mid.zip(self.wind) {
            marks.arrow(mid, end, t::STAGE_GOLD, hot == Some(CloudGrip::Wind));
        }
        if !self.stay {
            says(self.cover, cover, t::STAGE_LINK);
        }
        says(self.top, thick, t::STAGE_LINK);
        says(self.wind, wind, t::STAGE_GOLD);
    }
}

/// Whether `p` is inside the closed line `edge`. One with a place out of
/// sight has no inside.
fn within(edge: &[Place], p: [f32; 2]) -> bool {
    let Some(edge) = edge.iter().copied().collect::<Option<Vec<_>>>() else { return false };
    let crossed = |w: &&[[f32; 2]]| {
        let (a, b) = (w[0], w[1]);
        (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
    };
    edge.windows(2).filter(crossed).count() % 2 == 1
}

/// What a drag on `grip` does, for the status bar and a tooltip.
pub(crate) fn does(grip: CloudGrip) -> &'static str {
    match grip {
        CloudGrip::Body => "Moving the clouds. The wheel takes them nearer or further, Shift keeps them as far off, Escape puts them back.",
        CloudGrip::Size => "How large the clouds are. Escape puts them back.",
        CloudGrip::Cover => "How much of the sky is cloud. Escape puts it back.",
        CloudGrip::Depth => "How thick the clouds are. Escape puts it back.",
        CloudGrip::Wind => "Where the wind takes the clouds, and how fast. Escape puts it back.",
    }
}

/// What the marks are, with none of them held.
pub(crate) fn legend(flat: bool) -> &'static str {
    if flat {
        return "The blue ring is how much, its squares how large, the gold arrow the wind. These clouds are painted on the sky, so they stay in their place.";
    }
    "Drag a cloud to move them all. The blue ring is how much, the arrow up how thick, the gold arrow the wind."
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed() -> Placed {
        let ring = |r: f32| [[0.5 - r, 0.5 - r], [0.5 + r, 0.5 - r], [0.5 + r, 0.5 + r], [0.5 - r, 0.5 + r], [0.5 - r, 0.5 - r]].map(Some).to_vec();
        Placed {
            mid: Some([0.5; 2]),
            edge: ring(0.2),
            reach: ring(0.4),
            size: [[0.5, 0.3], [0.3, 0.5], [0.5, 0.7], [0.7, 0.5]].map(Some),
            cover: Some([0.1, 0.1]),
            top: Some([0.5, 0.1]),
            wind: Some([0.9, 0.5]),
            stay: false,
            flat: false,
            says: Default::default(),
        }
    }

    #[test]
    fn a_press_on_the_clouds_takes_the_mark_under_it_or_a_cloud() {
        let mut clouds = placed();
        let room = [800.0, 400.0];
        let at = |x: f32, y: f32| [x * room[0], y * room[1]];
        for (press, hand, grip) in [
            (at(0.5, 0.1), Hand::Pick, Some(CloudGrip::Depth)),
            (at(0.9, 0.5), Hand::Move, Some(CloudGrip::Wind)),
            (at(0.1, 0.1), Hand::Pick, Some(CloudGrip::Cover)),
            (at(0.3, 0.5), Hand::Pick, Some(CloudGrip::Size)),
            (at(0.45, 0.45), Hand::Pick, Some(CloudGrip::Body)),
            (at(0.05, 0.9), Hand::Pick, None),
            (at(0.05, 0.9), Hand::Move, Some(CloudGrip::Body)),
            (at(0.05, 0.9), Hand::Size, Some(CloudGrip::Size)),
        ] {
            assert_eq!(clouds.grip(room, press, hand), grip, "{press:?} {hand:?}");
        }
        // Where the painted sky places them only the wind and the depth go. A
        // press on one is still a cloud, which says why it stays.
        clouds.stay = true;
        assert_eq!(clouds.grip(room, at(0.1, 0.1), Hand::Pick), None);
        assert_eq!(clouds.grip(room, at(0.45, 0.45), Hand::Pick), Some(CloudGrip::Body));
        assert_eq!(clouds.grip(room, at(0.9, 0.5), Hand::Pick), Some(CloudGrip::Wind));
        // Partly behind the eye there is no inside.
        clouds.edge[2] = None;
        assert_eq!(clouds.grip(room, at(0.45, 0.45), Hand::Pick), None);
    }

    #[test]
    fn a_press_on_painted_clouds_beside_the_marks_is_the_skys() {
        let clouds = Placed { flat: true, ..placed() };
        assert_eq!(clouds.grip([800.0, 400.0], [360.0, 180.0], Hand::Move), None);
        assert_eq!(clouds.grip([800.0, 400.0], [720.0, 200.0], Hand::Move), Some(CloudGrip::Wind));
    }

    #[test]
    fn a_press_between_the_marks_is_none_of_them() {
        assert_eq!(placed().mark([800.0, 400.0], [360.0, 180.0]), None);
    }

    #[test]
    fn painted_clouds_have_no_mark_of_how_thick_they_are() {
        let marks = CloudMarks {
            mid: [0.5; 3],
            edge: vec![[0.4; 3]],
            size: [[0.3; 3]; 4],
            reach: vec![[0.2; 3]],
            cover: [0.1; 3],
            top: [0.9; 3],
            wind: [0.7; 3],
        };
        let seen = |flat| CloudSeen { marks: marks.clone(), cover: String::new(), thick: String::new(), wind: String::new(), stay: false, flat };
        let top = |flat| Placed::new(&seen(flat), |way| Some([way[0], way[1]])).top;
        assert_eq!((top(false), top(true)), (Some([0.9; 2]), None));
    }
}
