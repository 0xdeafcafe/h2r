use cine_edit::timeline as cine;
use cine_edit::{Cinematic, Keyed, Player, RATE, Timeline, Track, What};

use crate::evaluation::{head, latest_line, place};
use crate::math::{add, cross, dot, length, mix, scale, sub, unit};
use crate::*;

const MENU: [(Suggestion, &str); 8] = [
    (Suggestion::Wide, "Wide"),
    (Suggestion::Both, "Both of them"),
    (Suggestion::OverShoulder, "Over their shoulder"),
    (Suggestion::ReverseShoulder, "Over the other shoulder"),
    (Suggestion::CloseUp, "Close up"),
    (Suggestion::PushIn, "Push in"),
    (Suggestion::FromBelow, "From below"),
    (Suggestion::Follow, "Follow"),
];

/// Eight camera choices centred on the speaker at `at` and the nearest
/// other person. They adapt to the requested image when evaluated.
pub fn suggested_shots(film: &Film, at: f64) -> Vec<Shot> {
    let subject = latest_line(film, at, |line| {
        !line.text.is_empty() || line.audio.is_some()
    })
    .map(|line| line.person)
    .or_else(|| film.people.first().map(|person| person.id));
    let other = partner(film, subject, at);
    let mut ids = available_shot_ids(film);
    MENU.into_iter()
        .zip(&mut ids)
        .map(|((kind, _), id)| suggestion(film, id, kind, at, subject, other))
        .collect()
}

fn suggestion(
    film: &Film,
    id: Id,
    kind: Suggestion,
    at: f64,
    subject: Option<Id>,
    other: Option<Id>,
) -> Shot {
    let menu_name = MENU
        .iter()
        .find(|(preset, _)| *preset == kind)
        .map_or("Shot", |(_, name)| *name);
    let actor = match kind {
        Suggestion::OverShoulder => other,
        Suggestion::ReverseShoulder => subject,
        _ => None,
    };
    let name = actor
        .and_then(|id| film.people.iter().find(|person| person.id == id))
        .map_or_else(
            || menu_name.to_owned(),
            |person| format!("Over {}'s shoulder", person.name),
        );
    Shot {
        id,
        name,
        at,
        camera: ShotCamera::Suggested {
            kind,
            subject,
            other,
            changes: ShotChanges::default(),
        },
        comes_in: Arrival::Cut,
    }
}

fn available_shot_ids(film: &Film) -> impl Iterator<Item = Id> {
    let start = film.next_id();
    // In the usual sequence start is above all IDs. In the wraparound case
    // skip any occupied IDs while allocating the new list.
    let used = (start < u64::MAX - u64::try_from(film.lines.len()).unwrap_or_default().max(8))
        .then(|| {
            film.all_ids()
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
        });
    (start..=u64::MAX)
        .chain(1..start)
        .filter(move |id| used.as_ref().is_none_or(|used| !used.contains(id)))
}

/// One shot at each line within the export window, pointing at its speaker.
/// Alternate framing for consecutive lines by the same person.
pub fn cut_for_me(film: &Film) -> Result<Vec<Shot>, String> {
    let mut lines: Vec<_> = film
        .lines
        .iter()
        .filter(|line| line.span.from < film.range.to && line.span.to > film.range.from)
        .map(|line| {
            let start = if film.cuts_on_words {
                line.words
                    .iter()
                    .find(|word| {
                        line.span.from + word.span.to > film.range.from
                            && line.span.from + word.span.from < film.range.to
                    })
                    .map_or(line.span.from, |word| line.span.from + word.span.from)
            } else {
                line.span.from
            };
            (start.max(film.range.from), line)
        })
        .collect();
    lines.sort_by(|(from, a), (to, b)| from.total_cmp(to).then_with(|| a.id.cmp(&b.id)));
    if lines.is_empty() {
        return Err("Add a line to the film before cutting it automatically".into());
    }
    if lines.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(
            "Two lines start on the same cut. Move one of them to give each speaker a shot".into(),
        );
    }

    let mut previous = None;
    let mut shots = Vec::new();
    for ((start, line), id) in lines.into_iter().zip(available_shot_ids(film)) {
        let subject = Some(line.person);
        let other = partner(film, subject, start);
        let kind = if previous == Some((line.person, Suggestion::CloseUp)) {
            if other.is_some() {
                Suggestion::OverShoulder
            } else {
                Suggestion::FromBelow
            }
        } else {
            Suggestion::CloseUp
        };
        shots.push(suggestion(film, id, kind, start, subject, other));
        previous = Some((line.person, kind));
    }
    Ok(shots)
}

/// Find the nearest spoken word's start. At a tie, prefer the earlier word.
pub fn snap_to_word(film: &Film, near: f64, tolerance: f64) -> Option<f64> {
    if !near.is_finite() || !tolerance.is_finite() || tolerance < 0.0 {
        return None;
    }
    film.lines
        .iter()
        .flat_map(|line| {
            line.words
                .iter()
                .map(|word| line.span.from + word.span.from)
        })
        .filter(|at| (*at - near).abs() <= tolerance)
        .min_by(|a, b| {
            (a - near)
                .abs()
                .total_cmp(&(b - near).abs())
                .then_with(|| a.total_cmp(b))
        })
}

fn partner(film: &Film, subject: Option<Id>, time: f64) -> Option<Id> {
    let subject = film
        .people
        .iter()
        .find(|person| Some(person.id) == subject)?;
    let own = place(subject, time).position;
    film.people
        .iter()
        .filter(|person| person.id != subject.id)
        .min_by(|a, b| {
            let from = length(sub(own, place(a, time).position));
            let to = length(sub(own, place(b, time).position));
            from.total_cmp(&to).then_with(|| a.id.cmp(&b.id))
        })
        .map(|person| person.id)
}

pub(crate) fn at_time(film: &Film, time: f64, size: [u32; 2]) -> (Option<Id>, Camera) {
    let picked = film
        .shots
        .iter()
        .filter(|shot| shot.at <= time)
        .max_by(|a, b| a.at.total_cmp(&b.at));
    let aspect = f64::from(size[0].max(1)) / f64::from(size[1].max(1));
    let talker = latest_line(film, time, |line| {
        !line.text.is_empty() || line.audio.is_some()
    })
    .map(|line| line.person);
    let Some(shot) = picked else {
        return (
            None,
            framed(
                film,
                Suggestion::Wide,
                time,
                aspect,
                [None, None],
                0.0,
                ShotChanges::default(),
            ),
        );
    };

    let local = time - shot.at;
    let mut camera = match shot.camera {
        ShotCamera::Manual { mut camera, push } => {
            if let Some(push) = push {
                let part = cine_edit::Ease::EaseInOut.of((local / push.seconds).clamp(0.0, 1.0));
                let yaw_from = sub(camera.target, camera.position);
                camera.position = mix(camera.position, push.position, part);
                camera.target = mix(camera.target, push.target, part);
                if camera.position == camera.target {
                    camera.target = add(camera.position, yaw_from);
                }
            }
            camera
        }
        ShotCamera::Suggested {
            kind,
            subject,
            other,
            changes,
        } => {
            let end = film
                .shots
                .iter()
                .map(|shot| shot.at)
                .filter(|&start| start > time)
                .fold(film.range.to, f64::min);
            let progress = ((time - shot.at) / (end - shot.at).max(0.001)).clamp(0.0, 1.0);
            let anchor = if kind == Suggestion::Follow && changes.moves != Some(CameraMove::Still) {
                time
            } else {
                shot.at
            };
            framed(
                film,
                kind,
                anchor,
                aspect,
                [subject, other],
                progress,
                changes,
            )
        }
    };
    if let Some(shake) = camera.shake {
        shake_view(&mut camera, shake, local);
    }
    if let Some(focus) = &mut camera.focus {
        let id = (if focus.follows_talker { talker } else { None }).or(focus.on);
        if let Some(person) = film.people.iter().find(|person| Some(person.id) == id) {
            let forward = unit(sub(camera.target, camera.position), [1.0, 0.0, 0.0]);
            let delta = sub(head(person, place(person, time)), camera.position);
            focus.distance = dot(delta, forward).max(0.0);
            focus.on = Some(person.id);
        }
    }
    (Some(shot.id), camera)
}

pub(crate) fn transition_at(film: &Film, time: f64) -> Option<f64> {
    film.shots
        .iter()
        .filter_map(|shot| {
            let Arrival::ThroughBlack { seconds } = shot.comes_in else {
                return None;
            };
            let opacity = 1.0 - (time - shot.at).abs() * 2.0 / seconds;
            (opacity > 0.0).then_some(opacity)
        })
        .max_by(f64::total_cmp)
}

#[derive(Clone, Copy)]
struct Subject {
    id: Id,
    feet: Vec3,
    height: f64,
    facing: f64,
}
impl Subject {
    fn at_height(self, height: f64) -> Vec3 {
        add(self.feet, [0.0, 0.0, self.height * height])
    }
}

const UP: Vec3 = [0.0, 0.0, 1.0];
const FRONT: Vec3 = [0.0, -1.0, 0.0];

fn framed(
    film: &Film,
    kind: Suggestion,
    at: f64,
    aspect: f64,
    [subject, other]: [Option<Id>; 2],
    progress: f64,
    changes: ShotChanges,
) -> Camera {
    let subject_at = |person: &Person| {
        let place = place(person, at);
        Subject {
            id: person.id,
            feet: place.position,
            height: person.head_height,
            facing: place.facing,
        }
    };
    let find = |id| {
        film.people
            .iter()
            .find(|person| Some(person.id) == id)
            .map(subject_at)
    };
    let first = find(subject).or_else(|| film.people.first().map(subject_at));
    let second = find(other).or_else(|| find(partner(film, first.map(|subject| subject.id), at)));
    let front = match (first, second) {
        (Some(a), Some(b)) => {
            let along = sub(b.feet, a.feet);
            let mut front = unit(cross(along, UP), FRONT);
            if front[1] > 1e-9 || (front[1].abs() < 1e-9 && front[0] < 0.0) {
                front = scale(front, -1.0);
            }
            front
        }
        (Some(a), None) => [a.facing.cos(), a.facing.sin(), 0.0],
        _ => FRONT,
    };
    let first = first.unwrap_or(Subject {
        id: 0,
        feet: [0.0; 3],
        height: 0.7,
        facing: 0.0,
    });
    let second_or_first = second.unwrap_or(first);
    let side = cross(UP, front);
    let bowl = |side_offset, up| {
        unit(
            add(add(front, scale(side, side_offset)), [0.0, 0.0, up]),
            front,
        )
    };
    let close = |person: Subject| bounds(person, 0.64, 1.14, 0.26);
    let upper = |person: Subject| bounds(person, 0.35, 1.16, 0.29);
    let (target, from, fov, points, focus) = match kind {
        Suggestion::Wide => {
            let mut points: Vec<_> = film
                .people
                .iter()
                .map(subject_at)
                .flat_map(|person| bounds(person, 0.0, 1.19, 0.35))
                .collect();
            points.extend(film.props.iter().map(|prop| prop.place.position));
            if points.is_empty() {
                points.extend(bounds(first, 0.0, 1.19, 0.6));
            }
            (centre(&points), bowl(0.16, 0.32), 46.0, points, None)
        }
        Suggestion::Both => {
            let points = upper(first)
                .into_iter()
                .chain(upper(second_or_first))
                .collect::<Vec<_>>();
            (centre(&points), bowl(0.0, 0.09), 44.0, points, None)
        }
        Suggestion::OverShoulder | Suggestion::ReverseShoulder => {
            let (subject, shoulder) = if kind == Suggestion::OverShoulder {
                (first, second_or_first)
            } else {
                (second_or_first, first)
            };
            let sight = sub(shoulder.at_height(0.93), subject.at_height(0.93));
            let direction = unit(
                add(sight, scale(front, subject.height * 0.85)),
                bowl(0.5, 0.15),
            );
            let mut points = upper(subject);
            if second.is_some() {
                points.push(add(
                    shoulder.at_height(0.83),
                    scale(front, -0.15 * shoulder.height),
                ));
            }
            (
                subject.at_height(0.85),
                direction,
                48.0,
                points,
                Some(subject.id),
            )
        }
        Suggestion::CloseUp => (
            first.at_height(0.89),
            bowl(0.16, 0.07),
            34.0,
            close(first),
            Some(first.id),
        ),
        Suggestion::PushIn => (
            first.at_height(0.78),
            bowl(0.32, 0.13),
            38.0,
            upper(first),
            Some(first.id),
        ),
        Suggestion::FromBelow => (
            first.at_height(0.81),
            bowl(-0.2, -0.31),
            37.0,
            upper(first),
            Some(first.id),
        ),
        Suggestion::Follow => {
            let front = [first.facing.cos(), first.facing.sin(), 0.0];
            let angle = unit(add(scale(front, -0.65), [side[0], side[1], 0.32]), FRONT);
            (
                first.at_height(0.62),
                angle,
                43.0,
                bounds(first, 0.0, 1.16, 0.32),
                Some(first.id),
            )
        }
    };
    let fov = changes.fov.unwrap_or(fov);
    let right = unit(cross(UP, from), side);
    let up = cross(from, right);
    let tan_y = (0.5 * fov.to_radians()).tan() * 0.88;
    let tan_x = tan_y * aspect;
    let distance = points
        .into_iter()
        .map(|point| {
            let delta = sub(point, target);
            let fit = (dot(delta, right).abs() / tan_x).max(dot(delta, up).abs() / tan_y);
            dot(delta, from) + fit
        })
        .fold(first.height * 0.42, f64::max);
    let eased = cine_edit::Ease::EaseInOut.of(progress);
    let movement = changes
        .moves
        .or((kind == Suggestion::PushIn).then_some(CameraMove::Closer));
    let distance = distance
        * match movement {
            Some(CameraMove::Closer) => 1.25 - 0.25 * eased,
            Some(CameraMove::Away) => 1.0 + 0.25 * eased,
            Some(CameraMove::Still) | None => 1.0,
        };
    Camera {
        position: add(target, scale(from, distance)),
        target,
        roll: changes.roll.unwrap_or(0.0),
        fov,
        focus: changes.focus.or_else(|| {
            focus.filter(|id| *id != 0).map(|id| Focus {
                distance,
                blur: 0.2,
                on: Some(id),
                follows_talker: false,
            })
        }),
        shake: changes.shake,
    }
}

fn bounds(person: Subject, low: f64, high: f64, width: f64) -> Vec<Vec3> {
    let mut points = Vec::with_capacity(8);
    let half = person.height * width;
    for z in [low, high] {
        let mid = person.at_height(z);
        for x in [-half, half] {
            for y in [-half, half] {
                points.push(add(mid, [x, y, 0.0]));
            }
        }
    }
    points
}

fn centre(points: &[Vec3]) -> Vec3 {
    std::array::from_fn(|i| {
        let (min, max) = points
            .iter()
            .map(|p| p[i])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
                (min.min(value), max.max(value))
            });
        min + (max - min) * 0.5
    })
}

/// Sample the cinematic camera's existing look and deterministic shake. The
/// film supplies the already composed framing as the stand for this instant.
fn shake_view(camera: &mut Camera, shake: Shake, local: f64) {
    let ticks = local * f64::from(RATE);
    let mut camera_clip = cine::Camera::new(cine::Stand::Keys {
        position: Keyed::Fixed(camera.position),
        turn: Keyed::Fixed([0.0, 0.0, camera.roll]),
    });
    camera_clip.look = Some(cine::Look::Place {
        position: Keyed::Fixed(camera.target),
    });
    camera_clip.shake = Some(cine::Shake {
        shift: Keyed::Fixed(shake.shift),
        turn: Keyed::Fixed(shake.turn),
        rate: shake.rate,
        seed: shake.seed,
    });
    let mut timeline = Timeline::new();
    let mut track = Track::new(timeline.new_id(), "Film camera", cine::Kind::Camera);
    let len = (ticks.ceil() as u32).saturating_add(1);
    track.clips.push(cine::Clip::new(
        timeline.new_id(),
        "Film camera",
        0,
        len,
        What::Camera(camera_clip),
    ));
    timeline.main.tracks.push(track);
    let mut cinematic = Cinematic::new("Film camera", "");
    cinematic.timeline = Some(timeline);
    if let Some(view) = Player::new(&cinematic)
        .ok()
        .and_then(|player| player.at(ticks).camera)
    {
        let [yaw, pitch, roll] = view.turn;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let distance = length(sub(camera.target, camera.position));
        camera.position = view.position;
        camera.target = add(view.position, scale([cy * cp, sy * cp, sp], distance));
        camera.roll = roll;
    }
}
