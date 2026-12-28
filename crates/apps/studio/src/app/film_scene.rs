//! From a film's moment to the picture of it: `short_film::Frame` as
//! film-view's `Moment`, and the levels of this Studio for it to read
//! (docs/apps/film-view/film-view.md, "In Studio").
//!
//! ```text
//!  short_film::evaluate ─> Frame ─> moment() ─> film_view::FilmView ─> Picture
//!  the open level, the disc ─────> Levels ───────────┘
//! ```

use std::path::Path;

use film_stage as stage;
use film_stage::{Backdrop, BonePose, Doing, Expression, LightKind, Moment, Target};
use film_view::{Discs, Iso, Open};
use key_curves::mouth::Shape;
use short_film::{Animation, Face, Frame};

use super::App;

/// Cinema's shape, which the black bars leave.
const CINEMA: f32 = 2.35;

fn place(v: [f64; 3]) -> [f32; 3] {
    v.map(|v| v as f32)
}

/// What `frame` has at a picture of `size`. `home` is the level whose file
/// has what names none, and `take` the bones of a person in a take at a time.
pub(crate) fn moment(
    frame: &Frame,
    size: [u32; 2],
    home: &str,
    take: &mut dyn FnMut(&str, f64) -> Result<Vec<BonePose>, String>,
) -> Result<Moment, String> {
    let map = |map: &Option<String>| map.clone().unwrap_or_else(|| home.to_owned());
    let mut people = Vec::new();
    for one in &frame.people {
        let doing = match &one.animation {
            None => Vec::new(),
            Some(Animation::Clip { name, looped, .. }) => {
                let doing = Doing::Animation { name: name.clone(), seconds: one.animation_time, round: *looped, moves: false };
                vec![stage::Layer { doing, weight: 1.0 }]
            }
            Some(Animation::Mocap { take: name }) => {
                vec![stage::Layer { doing: Doing::Bones(take(name, one.animation_time)?), weight: 1.0 }]
            }
        };
        let hand = |hand| match hand {
            short_film::Hand::Left => stage::Hand::Left,
            short_film::Hand::Right => stage::Hand::Right,
        };
        let expression = match one.face {
            Face::Neutral => None,
            Face::Happy => Some(Expression::Smug),
            Face::Angry => Some(Expression::Cross),
            Face::Surprised => Some(Expression::Shocked),
        };
        let mouth = |shape| one.mouth.get(shape) as f32;
        people.push(stage::Person {
            id: one.id,
            map: map(&one.map),
            object: one.model.clone(),
            variant: one.variant.clone(),
            at: place(one.place.position),
            facing: one.place.facing.to_degrees() as f32,
            doing,
            turns: Vec::new(),
            reach: one.hands.iter().map(|h| stage::Reach { hand: hand(h.hand), to: Target::At(place(h.position)), weight: 1.0 }).collect(),
            look: one.look.map(|at| stage::Look { at: Target::At(place(at)), head: 0.8, eyes: 1.0 }),
            mouth: stage::Mouth {
                closed: mouth(Shape::Closed),
                open: mouth(Shape::Open),
                round: mouth(Shape::Round),
                teeth: mouth(Shape::Teeth),
                wide: mouth(Shape::Wide),
            },
            expression: expression.map(|e| (e, 1.0)),
            blink: one.blink as f32,
            nod: one.nod as f32,
        });
    }
    let props = frame.props.iter().map(|p| stage::Prop {
        id: p.id,
        map: map(&p.map),
        object: p.model.clone(),
        variant: p.variant.clone(),
        at: place(p.place.position),
        facing: p.place.facing.to_degrees() as f32,
        scale: p.scale as f32,
        ..stage::Prop::default()
    });
    let lights = frame.lights.iter().map(|l| stage::Light {
        id: l.id,
        at: place(l.position),
        kind: LightKind::Round { reach: l.reach as f32 },
        colour: place(l.colour),
        strength: l.strength as f32,
        ..stage::Light::default()
    });
    Ok(Moment {
        people,
        props: props.collect(),
        lights: lights.collect(),
        ambient: stage::Ambient { colour: place(frame.ambient), strength: 1.0 },
        backdrop: match &frame.backdrop {
            short_film::Backdrop::NeonGrid => Backdrop::Grid,
            short_film::Backdrop::PlainStage { colour } => Backdrop::Plain { colour: place(*colour) },
            short_film::Backdrop::Level { level, place: at } => {
                Backdrop::Level { map: level.clone(), at: place(at.position), facing: at.facing.to_degrees() as f32 }
            }
        },
        camera: stage::Camera {
            at: place(frame.camera.position),
            toward: place(frame.camera.target),
            lens: lens(frame.camera.fov, size),
            tilt: frame.camera.roll.to_degrees() as f32,
            // It is in the place already.
            shake: stage::Shake::default(),
        },
        focus: frame.camera.focus.map(|f| stage::Focus { on: Target::Ahead(f.distance as f32), blur: f.blur as f32 }),
        bars: frame.black_bars.then_some(CINEMA),
        fade: fade(frame.fades.iter().map(|f| (place(f.colour), f.opacity as f32))),
        seconds: frame.time,
    })
}

/// A lens given from foot to top, as the stage has it: across the picture's
/// shorter side.
fn lens(vertical: f64, [w, h]: [u32; 2]) -> f32 {
    let shape = (f64::from(w) / f64::from(h.max(1))).min(1.0);
    (((vertical.to_radians() * 0.5).tan() * shape).atan() * 2.0).to_degrees() as f32
}

/// Fades laid one over another as one.
fn fade(all: impl Iterator<Item = ([f32; 3], f32)>) -> Option<stage::Fade> {
    let (colour, left) = all.fold(([0.0f32; 3], 1.0f32), |(under, left), (colour, much)| {
        let much = much.clamp(0.0, 1.0);
        (std::array::from_fn(|i| under[i] * (1.0 - much) + colour[i] * much), left * (1.0 - much))
    });
    let amount = 1.0 - left;
    (amount > 0.0).then(|| stage::Fade { colour: colour.map(|c| c / amount), amount })
}

/// The open level as Studio has it, and every other from the disc.
pub(crate) struct Levels {
    open: Option<Open>,
    discs: Vec<Iso>,
    /// Why a disc did not open.
    failed: Vec<String>,
}

impl Levels {
    /// `dir` is where the open level is written when only Studio's memory has
    /// it. It must stay for as long as the film's view does.
    pub(crate) fn of(app: &App, dir: &Path) -> Result<Self, String> {
        let open = crate::play::level_view::open_params(app, dir).transpose()?;
        let (mut discs, mut failed) = (Vec::new(), Vec::new());
        for path in app.halo2_sources().iter().filter(|p| p.is_file()) {
            match Iso::open(path) {
                Ok(disc) => discs.push(disc),
                Err(why) => failed.push(why),
            }
        }
        Ok(Self { open, discs, failed })
    }
}

impl Discs for Levels {
    fn level(&self, map: &str) -> Result<Open, String> {
        if let Some(open) = self.open.as_ref().filter(|o| o.name.eq_ignore_ascii_case(map)) {
            return Ok(open.clone());
        }
        let found = self.discs.iter().find_map(|disc| disc.level(map).ok());
        found.ok_or_else(|| match self.failed.first() {
            Some(why) => format!("no level {map}: {why}"),
            None => format!("no level {map} on the disc"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lens_is_the_same_wide_and_narrower_across_a_tall_picture() {
        assert!((lens(40.0, [1920, 1080]) - 40.0).abs() < 1e-4);
        let tall = lens(40.0, [1080, 1920]);
        assert!(tall < 24.0 && tall > 22.0);
    }

    #[test]
    fn two_fades_are_one() {
        assert_eq!(fade(std::iter::empty()), None);
        let one = fade([([1.0, 0.0, 0.0], 0.5), ([0.0; 3], 0.5)].into_iter()).unwrap();
        assert!((one.amount - 0.75).abs() < 1e-6 && (one.colour[0] - 1.0 / 3.0).abs() < 1e-6);
    }
}
