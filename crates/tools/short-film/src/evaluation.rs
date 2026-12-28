use crate::math::{add, at, distance, mix, scale, sub};
use crate::*;

struct Body<'a> {
    place: Place,
    animation: Option<&'a Animation>,
    animation_time: f64,
}

pub(crate) fn walks(person: &Person) -> Vec<&Action> {
    let mut walks: Vec<_> = person
        .actions
        .iter()
        .filter(|action| matches!(action.what, ActionKind::Walk { .. }))
        .collect();
    walks.sort_by(|a, b| a.span.from.total_cmp(&b.span.from));
    walks
}

pub(crate) fn place(person: &Person, time: f64) -> Place {
    body(person, time).place
}

fn body(person: &Person, time: f64) -> Body<'_> {
    let mut place = person.place;
    let mut walking = None;
    let mut stopped = 0.0_f64;
    for action in walks(person) {
        if action.span.from > time {
            break;
        }
        let ActionKind::Walk { mark, speed } = action.what else {
            continue;
        };
        let direction = sub(mark, place.position);
        if direction[0].hypot(direction[1]) > 1e-9 {
            place.facing = direction[1].atan2(direction[0]);
        }
        let travel = distance(place.position, mark) / speed;
        let elapsed = time - action.span.from;
        if elapsed + 1e-9 < travel {
            place.position = mix(place.position, mark, elapsed / travel);
            walking = Some((action.span.from, elapsed));
            break;
        }
        place.position = mark;
        stopped = (action.span.from + travel).min(time);
    }

    let playing = person
        .actions
        .iter()
        .filter_map(|action| match &action.what {
            ActionKind::Play { animation, speed } if action.span.contains(time) => Some((
                action.span.from,
                animation,
                (time - action.span.from) * speed,
            )),
            _ => None,
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));

    let (animation, animation_time) = match (walking, playing) {
        (Some((_, elapsed)), None) => (person.walk.as_ref().or(person.idle.as_ref()), elapsed),
        (Some((starts, elapsed)), Some((plays, _, _))) if starts > plays => {
            (person.walk.as_ref().or(person.idle.as_ref()), elapsed)
        }
        (_, Some((_, animation, seconds))) => (Some(animation), seconds),
        (None, None) => {
            let last_clip = person
                .actions
                .iter()
                .filter(|action| {
                    matches!(action.what, ActionKind::Play { .. }) && action.span.to <= time
                })
                .map(|action| action.span.to)
                .fold(stopped, f64::max);
            (person.idle.as_ref(), time - last_clip)
        }
    };
    Body {
        place,
        animation,
        animation_time,
    }
}

/// Sample the authored film at timeline time in seconds. Use the actual pixel
/// size of the picture for automatic framing. Times outside the export window
/// clamp to its first or last instant.
pub fn evaluate(film: &Film, time: f64, size: [u32; 2]) -> Frame {
    let time = if time.is_nan() {
        film.range.from
    } else {
        time.max(film.range.from).min(film.range.to)
    };
    let bodies: Vec<_> = film
        .people
        .iter()
        .map(|person| body(person, time))
        .collect();
    let places = |id| {
        film.people
            .iter()
            .zip(&bodies)
            .find(|(person, _)| person.id == id)
            .map(|(person, body)| (person, body.place))
    };

    let people = film
        .people
        .iter()
        .zip(&bodies)
        .map(|(person, body)| {
            let said = latest_line(film, time, |line| line.person == person.id);
            let mouth = said
                .filter(|line| line.lips)
                .and_then(|line| {
                    line.mouth
                        .as_ref()
                        .map(|mouth| mouth.weights_at(time - line.span.from))
                })
                .unwrap_or_default();
            let nod = if person.nods {
                said.map_or(0.0, |line| nod_at(line, time, mouth))
            } else {
                0.0
            };

            let mut hands = [None, None];
            let mut look = None;
            let mut face = Face::Neutral;
            let mut actions: Vec<_> = person
                .actions
                .iter()
                .filter(|action| action.span.contains(time))
                .collect();
            actions.sort_by(|a, b| a.span.from.total_cmp(&b.span.from));
            let target = |target: &Target| match *target {
                Target::Point { position } => Some(position),
                Target::Person { id, offset } => places(id).map(|(_, place)| at(place, offset)),
                Target::Prop { id, offset } => film
                    .props
                    .iter()
                    .find(|prop| prop.id == id)
                    .map(|prop| at(prop.place, scale(offset, prop.scale))),
            };
            for action in actions {
                match &action.what {
                    ActionKind::Look { target: where_to } => look = target(where_to),
                    ActionKind::Reach {
                        hand,
                        target: where_to,
                    } => {
                        let i = if *hand == Hand::Left { 0 } else { 1 };
                        hands[i] = target(where_to).map(|position| HandTarget {
                            hand: *hand,
                            position,
                        });
                    }
                    ActionKind::Hug { person: target } => {
                        if let Some((person, place)) = places(*target) {
                            let chest = person.head_height * 0.68;
                            let side = person.head_height * 0.19;
                            hands = [
                                Some(HandTarget {
                                    hand: Hand::Left,
                                    position: at(place, [-side, -side, chest]),
                                }),
                                Some(HandTarget {
                                    hand: Hand::Right,
                                    position: at(place, [-side, side, chest]),
                                }),
                            ];
                        }
                    }
                    ActionKind::Face { face: expression } => face = *expression,
                    ActionKind::Play { .. } | ActionKind::Walk { .. } => {}
                }
            }
            Acting {
                id: person.id,
                model: person.model.clone(),
                map: person.map.clone(),
                variant: person.variant.clone(),
                place: body.place,
                animation: body.animation.cloned(),
                animation_time: body.animation_time,
                hands: hands.into_iter().flatten().collect(),
                look,
                face,
                mouth,
                nod,
                blink: if person.blinks {
                    blink_at(person.id, time)
                } else {
                    0.0
                },
            }
        })
        .collect();

    let subtitle = film
        .subtitles
        .then(|| {
            latest_line(film, time, |line| {
                line.subtitle && !line.text.trim().is_empty()
            })
        })
        .flatten()
        .map(|line| Subtitle {
            line: line.id,
            person: line.person,
            text: line.text.clone(),
            word: line.word_at(time),
            words: line.words.clone(),
        });

    let speech = film
        .lines
        .iter()
        .filter(|line| {
            line.span.contains(time) && (!line.text.trim().is_empty() || line.audio.is_some())
        })
        .map(|line| Speech {
            line: line.id,
            person: line.person,
            word: line.word_at(time),
        })
        .collect();
    let (shot, camera) = crate::camera::at_time(film, time, size);
    let mut fades: Vec<_> = film
        .fades
        .iter()
        .filter(|fade| fade.span.from <= time && time <= fade.span.to)
        .map(|fade| {
            let part = (time - fade.span.from) / fade.span.duration();
            FadeLayer {
                colour: fade.colour,
                opacity: fade.from + (fade.to - fade.from) * part,
            }
        })
        .collect();

    if let Some(opacity) = crate::camera::transition_at(film, time) {
        fades.push(FadeLayer {
            colour: [0.0; 3],
            opacity,
        });
    }
    Frame {
        backdrop: film.backdrop.clone(),
        time,
        people,
        props: film.props.clone(),
        lights: film.lights.clone(),
        ambient: crate::presets::ambient(film.look),
        shot,
        camera,
        speech,
        subtitle,
        titles: film
            .titles
            .iter()
            .filter(|title| title.span.contains(time))
            .cloned()
            .collect(),
        black_bars: film.black_bars,
        fades,
    }
}

impl Line {
    /// The word at this timeline time, including gaps between words.
    pub fn word_at(&self, time: f64) -> Option<usize> {
        let local = time - self.span.from;
        self.words.iter().position(|word| word.span.contains(local))
    }
}

pub(crate) fn latest_line(
    film: &Film,
    time: f64,
    predicate: impl Fn(&Line) -> bool,
) -> Option<&Line> {
    film.lines
        .iter()
        .filter(|line| line.span.contains(time) && predicate(line))
        .max_by(|a, b| {
            a.span
                .from
                .total_cmp(&b.span.from)
                .then_with(|| a.id.cmp(&b.id))
        })
}

fn nod_at(line: &Line, time: f64, mouth: Amounts) -> f64 {
    let local = time - line.span.from;
    let jaw = mouth.jaw(&Amounts::JAW);
    if line.lips && line.mouth.is_some() {
        return jaw.clamp(0.0, 1.0);
    }
    if let Some(word) = line.words.iter().find(|word| word.span.contains(local)) {
        let part = (local - word.span.from) / word.span.duration();
        return 0.55 * (std::f64::consts::PI * part).sin();
    }
    if line.words.is_empty() && (line.audio.is_some() || !line.text.trim().is_empty()) {
        let pulse = (std::f64::consts::TAU * 2.4 * local).sin();
        let edge = (local.min(line.span.to - time) / 0.08).clamp(0.0, 1.0);
        return (0.25 + 0.2 * pulse) * edge;
    }
    0.0
}

fn blink_at(id: Id, seconds: f64) -> f64 {
    let interval = 3.2 + (id % 9) as f64 * 0.17;
    let phase = (seconds + (id % 23) as f64 * 0.213).rem_euclid(interval);
    let blink = 1.0 - (phase - (interval - 0.12)).abs() / 0.09;
    blink.max(0.0)
}

pub(crate) fn head(person: &Person, place: Place) -> Vec3 {
    add(place.position, [0.0, 0.0, person.head_height])
}
