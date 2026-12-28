use crate::document::require;
use crate::math::{at, sub};
use crate::*;

impl Person {
    pub fn new(
        id: Id,
        name: impl Into<String>,
        model: impl Into<String>,
        head_height: f64,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            model: model.into(),
            map: None,
            variant: None,
            place: Place::default(),
            head_height,
            idle: None,
            walk: None,
            dance: None,
            nods: false,
            blinks: true,
            actions: Vec::new(),
        }
    }
}

impl Line {
    pub fn new(id: Id, person: Id, span: Span) -> Self {
        Self {
            id,
            person,
            span,
            text: String::new(),
            words: Vec::new(),
            mouth: None,
            audio: None,
            takes: Vec::new(),
            subtitle: true,
            lips: true,
            feel: String::new(),
            gain: 1.0,
        }
    }
}

/// A film staged around the origin. Animation references come from the
/// selected people's local animation catalogue.
pub fn starting_film(
    kind: Starter,
    name: &str,
    seconds: f64,
    backdrop: Backdrop,
    people: Vec<Person>,
) -> Result<Film, String> {
    let mut film = Film::new(name);
    film.backdrop = backdrop;
    film.range.to = seconds;
    film.range.check()?;
    film.people = people;

    // These are new film entries, independent of catalogue IDs.
    for (i, person) in film.people.iter_mut().enumerate() {
        person.id = 4 + i as Id;
        person.place.position = [i as f64 * 0.95 - 0.475, 0.0, 0.0];
        person.actions.clear();
    }

    match kind {
        Starter::TwoPeopleTalking => {
            require(
                film.people.len() >= 2,
                "Pick two people for this starting film",
            )?;
            for i in 0..2 {
                let other = &film.people[1 - i];
                let other_id = other.id;
                let other_height = other.head_height;
                let person = &mut film.people[i];
                person.place.facing = i as f64 * std::f64::consts::PI;
                person.actions.push(Action {
                    span: film.range,
                    what: ActionKind::Look {
                        target: Target::Person {
                            id: other_id,
                            offset: [0.0, 0.0, other_height],
                        },
                    },
                });
                let id = person.id;
                let start = [0.12, 0.54][i] * seconds;
                let end = [0.46, 0.88][i] * seconds;
                film.lines.push(Line::new(
                    film.next_id(),
                    id,
                    Span {
                        from: start,
                        to: end,
                    },
                ));
            }
            film.shots = cut_for_me(&film)?;
        }
        Starter::SomeoneWalksIn => {
            let person = film.people.first_mut().ok_or("Pick someone to walk in")?;
            require(
                person.walk.is_some(),
                "Pick someone with a walking animation",
            )?;
            let mark = person.place.position;
            person.place.position[0] -= 1.6;
            person.place.position[1] += 0.6;
            let direction = sub(mark, person.place.position);
            person.place.facing = direction[1].atan2(direction[0]);
            let duration = seconds * 0.65;
            person.actions.push(Action {
                span: Span {
                    from: 0.0,
                    to: duration,
                },
                what: ActionKind::Walk {
                    mark,
                    speed: crate::math::length(direction) / duration,
                },
            });
            choose(&mut film, Suggestion::Follow);
        }
        Starter::ADance => {
            let person = film.people.first_mut().ok_or("Pick someone to dance")?;
            let animation = person
                .dance
                .clone()
                .ok_or("Pick someone with a dance animation")?;
            person.actions.push(Action {
                span: film.range,
                what: ActionKind::Play {
                    animation,
                    speed: 1.0,
                },
            });
            choose(&mut film, Suggestion::Wide);
        }
        Starter::Nothing => {}
    }
    film.check()?;
    Ok(film)
}

fn choose(film: &mut Film, wanted: Suggestion) {
    film.shots = suggested_shots(film, film.range.from)
        .into_iter()
        .filter(|shot| matches!(shot.camera, ShotCamera::Suggested { kind, .. } if kind == wanted))
        .collect();
}

/// A light rig in stage coordinates with IDs 1, 2 and 3. Commands installing
/// it in an existing film keep the existing rig's IDs.
pub fn lights_for(look: Look, place: Place) -> Vec<Light> {
    let names = ["Main light", "Soft light", "Back light"];
    let (positions, colours, strengths) = match look {
        Look::Studio => (
            [[-1.6, -2.0, 2.2], [1.8, -0.5, 1.6], [0.4, 1.6, 2.0]],
            [[1.0, 0.82, 0.65], [0.45, 0.64, 1.0], [0.48, 0.65, 1.0]],
            [1.35, 0.66, 0.92],
        ),
        Look::Spooky => (
            [[-1.2, -0.9, 0.18], [1.3, -0.35, 0.55], [0.2, 1.5, 1.9]],
            [[0.40, 0.80, 0.59], [0.26, 0.36, 0.73], [0.46, 0.33, 0.90]],
            [1.2, 0.16, 1.0],
        ),
        Look::Sunset => (
            [[-2.0, -0.65, 0.72], [1.4, -0.6, 1.3], [0.6, 1.5, 1.25]],
            [[1.0, 0.53, 0.24], [0.55, 0.40, 0.64], [1.0, 0.63, 0.33]],
            [1.6, 0.36, 1.15],
        ),
        Look::Disco => (
            [[-1.6, -1.5, 1.8], [1.6, -1.0, 1.4], [0.0, 1.4, 1.9]],
            [[1.0, 0.12, 0.55], [0.12, 0.67, 1.0], [0.38, 1.0, 0.16]],
            [1.5, 1.15, 1.2],
        ),
    };
    (0..3)
        .map(|i| Light {
            id: 1 + i as Id,
            name: names[i].into(),
            position: at(place, positions[i]),
            colour: colours[i],
            strength: strengths[i],
            reach: 5.0,
        })
        .collect()
}

pub(crate) fn ambient(look: Option<Look>) -> Colour {
    match look {
        Some(Look::Spooky) => [0.035, 0.045, 0.06],
        Some(Look::Sunset) => [0.16, 0.08, 0.07],
        Some(Look::Disco) => [0.06, 0.035, 0.1],
        Some(Look::Studio) | None => [0.12, 0.13, 0.15],
    }
}
