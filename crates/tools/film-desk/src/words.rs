//! What things are called on the pages, and how long words take to say.

use short_film::{ActionKind, Animation, Film, Id, Span, Suggestion, Word};

/// How long a letter takes to say, in seconds, until a voice says it.
const LETTER: f64 = 0.062;
const SHORTEST: f64 = 0.6;

/// How long `text` takes to say, near enough to lay it out before anybody
/// has said it.
pub fn seconds_to_say(text: &str) -> f64 {
    let letters = text.split_whitespace().map(|w| w.chars().count() + 1).sum::<usize>();
    (letters as f64 * LETTER).max(SHORTEST)
}

/// The words of `text` over `seconds`, the longer ones for longer.
pub fn spread(text: &str, seconds: f64) -> Vec<Word> {
    let long = |w: &str| w.chars().count() as f64 + 1.0;
    let all: f64 = text.split_whitespace().map(long).sum();
    let mut at = 0.0;
    text.split_whitespace()
        .map(|w| {
            let from = at;
            at += long(w) / all * seconds;
            Word { text: w.to_owned(), span: Span { from, to: at } }
        })
        .collect()
}

/// What a suggested shot is called. The one over the other's shoulder says
/// whose it is.
pub fn shot_words(kind: Suggestion, film: &Film, other: Option<Id>) -> String {
    match kind {
        Suggestion::Wide => "Wide".to_owned(),
        Suggestion::Both => "Both of them".to_owned(),
        Suggestion::OverShoulder => "Over his shoulder".to_owned(),
        Suggestion::ReverseShoulder => {
            let other = other.and_then(|id| film.people.iter().find(|p| p.id == id)).or(film.people.get(1));
            other.map_or("The other way round".to_owned(), |p| format!("Over {}", p.name))
        }
        Suggestion::CloseUp => "Close up".to_owned(),
        Suggestion::PushIn => "Push in".to_owned(),
        Suggestion::FromBelow => "From below".to_owned(),
        Suggestion::Follow => "Follow".to_owned(),
    }
}

/// What an action's bar says.
pub fn doing_words(what: &ActionKind, film: &Film) -> String {
    match what {
        ActionKind::Play { animation: Animation::Clip { name, .. }, .. } => name.replace([':', '_'], " "),
        ActionKind::Play { animation: Animation::Mocap { take }, .. } => take.clone(),
        ActionKind::Walk { .. } => "Walks".to_owned(),
        ActionKind::Look { .. } => "Looks".to_owned(),
        ActionKind::Reach { .. } => "Hand on".to_owned(),
        ActionKind::Hug { person } => film.people.iter().find(|p| p.id == *person).map_or("Hugs".to_owned(), |p| format!("Hugs {}", p.name)),
        ActionKind::Face { face } => match face {
            short_film::Face::Neutral => "Calm",
            short_film::Face::Angry => "Cross",
            short_film::Face::Surprised => "Shocked",
            short_film::Face::Happy => "Smug",
        }
        .to_owned(),
    }
}
