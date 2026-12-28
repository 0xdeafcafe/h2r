//! A film at a time, as the stage draws it. The page, the pictures of its
//! shots and the video all come through here, so they are the same picture
//! at other sizes.

use film_stage as stage;
use key_curves::mouth::Shape;
use short_film::{Amounts, Animation, Face, Film, Frame, Hand, evaluate};

/// The cinema's shape, for a film with black bars.
const CINEMA: f32 = 2.35;
/// Where the lights point: the middle of the stage, at a chest's height.
const MIDDLE: [f32; 3] = [0.0, 0.0, 0.45];
const CONE: f32 = 70.0;

/// How far a mouth is in each of its shapes.
fn mouth(of: &Amounts) -> stage::Mouth {
    let [closed, open, round, teeth, wide] = [Shape::Closed, Shape::Open, Shape::Round, Shape::Teeth, Shape::Wide].map(|s| of.get(s) as f32);
    stage::Mouth { closed, open, round, teeth, wide }
}

fn small(v: [f64; 3]) -> [f32; 3] {
    v.map(|v| v as f32)
}

/// The stage of `film` at `at` seconds, through its own shot, for a picture
/// of `size`. `bones` are those of a take that was acted out, at a time of
/// it: None while there is no such take here.
pub fn moment(film: &Film, at: f64, size: [u32; 2], bones: &dyn Fn(&str, f64) -> Option<Vec<stage::BonePose>>) -> stage::Moment {
    of(&evaluate(film, at, size), size, bones)
}

/// [`moment`] of a frame that is worked out already.
pub fn of(frame: &Frame, size: [u32; 2], bones: &dyn Fn(&str, f64) -> Option<Vec<stage::BonePose>>) -> stage::Moment {
    let people = frame.people.iter().map(|p| {
        let doing = p.animation.as_ref().and_then(|animation| match animation {
            Animation::Clip { name, looped, .. } => Some(stage::Doing::Animation { name: name.clone(), seconds: p.animation_time, round: *looped, moves: false }),
            Animation::Mocap { take } => bones(take, p.animation_time).map(stage::Doing::Bones),
        });
        let hand = |h: Hand| if h == Hand::Left { stage::Hand::Left } else { stage::Hand::Right };
        stage::Person {
            id: p.id as stage::Id,
            map: p.map.clone().unwrap_or_default(),
            object: p.model.clone(),
            variant: p.variant.clone(),
            at: small(p.place.position),
            facing: p.place.facing.to_degrees() as f32,
            doing: doing.map(|doing| stage::Layer { doing, weight: 1.0 }).into_iter().collect(),
            reach: p.hands.iter().map(|h| stage::Reach { hand: hand(h.hand), to: stage::Target::At(small(h.position)), weight: 1.0 }).collect(),
            look: p.look.map(|to| stage::Look { at: stage::Target::At(small(to)), head: 0.8, eyes: 1.0 }),
            mouth: mouth(&p.mouth),
            expression: match p.face {
                Face::Neutral => None,
                Face::Angry => Some((stage::Expression::Cross, 1.0)),
                Face::Surprised => Some((stage::Expression::Shocked, 1.0)),
                Face::Happy => Some((stage::Expression::Smug, 1.0)),
            },
            blink: p.blink as f32,
            nod: p.nod as f32,
            ..stage::Person::default()
        }
    });
    let props = frame.props.iter().map(|p| stage::Prop {
        id: p.id as stage::Id,
        map: p.map.clone().unwrap_or_default(),
        object: p.model.clone(),
        variant: p.variant.clone(),
        at: small(p.place.position),
        facing: p.place.facing.to_degrees() as f32,
        scale: p.scale as f32,
        ..stage::Prop::default()
    });
    let lights = frame.lights.iter().map(|l| stage::Light {
        id: l.id as stage::Id,
        at: small(l.position),
        kind: stage::LightKind::Spot { toward: MIDDLE, wide: CONE },
        colour: small(l.colour),
        strength: l.strength as f32,
        ..stage::Light::default()
    });
    let camera = &frame.camera;
    // The strongest of the fades is what is seen.
    let fade = frame.fades.iter().filter(|f| f.opacity > 0.0).max_by(|a, b| a.opacity.total_cmp(&b.opacity));
    stage::Moment {
        people: people.collect(),
        props: props.collect(),
        lights: lights.collect(),
        ambient: stage::Ambient { colour: small(frame.ambient), strength: 1.0 },
        backdrop: match &frame.backdrop {
            short_film::Backdrop::NeonGrid => stage::Backdrop::Grid,
            short_film::Backdrop::PlainStage { colour } => stage::Backdrop::Plain { colour: small(*colour) },
            short_film::Backdrop::Level { level, place } => stage::Backdrop::Level { map: level.clone(), at: small(place.position), facing: place.facing.to_degrees() as f32 },
        },
        camera: stage_camera(camera, size),
        focus: camera.focus.filter(|f| f.blur > 0.0).map(|f| stage::Focus { on: stage::Target::At(small(along(camera, f.distance))), blur: f.blur as f32 }),
        bars: frame.black_bars.then_some(CINEMA),
        fade: fade.map(|f| stage::Fade { colour: small(f.colour), amount: f.opacity as f32 }),
        seconds: frame.time,
    }
}

fn along(camera: &short_film::Camera, far: f64) -> [f64; 3] {
    let to: [f64; 3] = std::array::from_fn(|n| camera.target[n] - camera.position[n]);
    let long = to.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
    std::array::from_fn(|n| camera.position[n] + to[n] / long * far)
}

/// A film's lens is up and down the picture, and the stage's across its
/// shorter side.
pub fn stage_camera(camera: &short_film::Camera, [w, h]: [u32; 2]) -> stage::Camera {
    let narrow = (f64::from(w.max(1)) / f64::from(h.max(1))).min(1.0);
    let lens = 2.0 * ((camera.fov.to_radians() * 0.5).tan() * narrow).atan();
    stage::Camera { at: small(camera.position), toward: small(camera.target), lens: lens.to_degrees() as f32, tilt: camera.roll.to_degrees() as f32, shake: stage::Shake::default() }
}

/// The other way round: a camera that was flown, as a shot has it.
pub fn film_camera(camera: &stage::Camera, [w, h]: [u32; 2], was: Option<&short_film::Camera>) -> short_film::Camera {
    let narrow = (f64::from(w.max(1)) / f64::from(h.max(1))).min(1.0);
    let fov = 2.0 * ((f64::from(camera.lens).to_radians() * 0.5).tan() / narrow).atan();
    short_film::Camera {
        position: camera.at.map(f64::from),
        target: camera.toward.map(f64::from),
        roll: f64::from(camera.tilt).to_radians(),
        fov: fov.to_degrees().clamp(1.0, 170.0),
        focus: was.and_then(|c| c.focus),
        shake: was.and_then(|c| c.shake),
    }
}
