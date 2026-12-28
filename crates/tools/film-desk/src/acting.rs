//! Where people are and what is said, worked out for an edit.

use short_film::{ActionKind, Film, Line, Person, Span, Vec3};

/// How fast they walk, in world units a second.
pub const WALK: f64 = 0.75;
/// The shortest walk, in seconds.
pub const ARRIVE: f64 = 0.3;

fn far(a: Vec3, b: Vec3) -> f64 {
    (0..3).map(|n| (b[n] - a[n]).powi(2)).sum::<f64>().sqrt()
}

/// Where `person` stands at `at`: on the last mark, or on the way to it.
pub fn stands(person: &Person, at: f64) -> Vec3 {
    let mut here = person.place.position;
    for action in &person.actions {
        let ActionKind::Walk { mark, .. } = action.what else { continue };
        if at <= action.span.from {
            break;
        }
        let along = ((at - action.span.from) / (action.span.to - action.span.from)).min(1.0);
        here = std::array::from_fn(|n| here[n] + (mark[n] - here[n]) * along);
    }
    here
}

/// How long it takes to walk there.
pub(crate) fn walk_seconds(from: Vec3, to: Vec3) -> f64 {
    (far(from, to) / WALK).max(ARRIVE)
}

/// Every walk of `person` at the pace that has him on its mark when its bar
/// ends, after he, a mark or a bar was moved.
pub(crate) fn pace(person: &mut Person) {
    person.actions.sort_by(|a, b| a.span.from.total_cmp(&b.span.from));
    let mut here = person.place.position;
    for action in &mut person.actions {
        let long = action.span.to - action.span.from;
        let ActionKind::Walk { mark, speed } = &mut action.what else { continue };
        let needs = far(here, *mark) / long;
        // A little over, so that he is there and not almost.
        *speed = if needs > 1e-9 { needs * (1.0 + 1e-9) } else { WALK };
        here = *mark;
    }
}

/// The first time from `at` on when nobody talks for `seconds`.
pub fn spoken_for(film: &Film, at: f64, seconds: f64) -> f64 {
    let mut lines: Vec<Span> = film.lines.iter().map(|l| l.span).collect();
    lines.sort_by(|a, b| a.from.total_cmp(&b.from));
    lines.iter().fold(at, |at, l| if l.from < at + seconds && at < l.to { l.to } else { at })
}

/// `line` over `span`, with its words over the same parts of it.
pub(crate) fn stretched(line: &Line, span: Span) -> Line {
    let by = (span.to - span.from) / (line.span.to - line.span.from);
    let mut line = line.clone();
    line.span = span;
    if (by - 1.0).abs() > 1e-9 {
        for word in &mut line.words {
            (word.span.from, word.span.to) = (word.span.from * by, word.span.to * by);
        }
        // The lips' curves are of the sound at its own length.
        line.mouth = None;
    }
    line
}
