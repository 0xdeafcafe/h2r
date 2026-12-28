//! The times of one thing on one line.

use crate::bars;

/// Fields that follow one another in the game, by their names in order.
/// Times not here each start at nought: nothing says which is first.
const FOLLOWING: &[&[&str]] = &[&["delay", "duration"], &["delay_bounds", "duration_bounds"]];

/// A bar on the line, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: f32,
    pub to: f32,
}

/// Where each of the times `(name, seconds)` is on the line.
pub fn line(times: &[(&str, f32)]) -> Vec<Span> {
    let long = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let follows = FOLLOWING.iter().any(|names| times.len() == names.len() && times.iter().zip(*names).all(|((n, _), want)| n == want));
    let mut from = 0.0;
    times
        .iter()
        .map(|(_, v)| {
            let span = Span { from, to: from + long(*v) };
            if follows {
                from = span.to;
            }
            span
        })
        .collect()
}

/// Whether the times are drawn one after the other.
pub fn follows(names: &[&str]) -> bool {
    FOLLOWING.contains(&names)
}

/// The end of the line and the seconds between its marks: three to six
/// marks, the last at or past the longest bar.
pub fn marks(spans: &[Span]) -> (f32, f32) {
    let last = spans.iter().map(|s| s.to).fold(0.0, f32::max);
    if last <= 0.0 {
        return (1.0, 0.5);
    }
    let ten = 10f32.powf(last.log10().floor());
    let step = [0.2, 0.5, 1.0, 2.0].iter().map(|m| m * ten).find(|s| last / s <= 5.001).unwrap_or(ten * 2.0);
    // Nine tenths of a mark past the end is room enough to drag into.
    let end = ((last / step).floor() + 1.0) * step;
    (end, step)
}

/// A mark's words: `0`, `1 s`, `0.5 s`.
pub fn mark_words(at: f32) -> String {
    if at == 0.0 {
        return "0".into();
    }
    let text = format!("{at:.2}");
    format!("{} s", text.trim_end_matches('0').trim_end_matches('.'))
}

/// The seconds a bar's end dragged to `at` seconds along the line gives.
pub fn dragged(span: Span, at: f32, end: f32) -> f32 {
    let step = bars::step(end);
    (((at - span.from) / step).round() * step).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_times_known_to_follow_one_another_do() {
        let after = line(&[("delay", 0.4), ("duration", 0.7)]);
        assert_eq!(after[1], Span { from: 0.4, to: 1.1 });
        let beside = line(&[("reload_time", 2.1), ("chamber_time", 0.7)]);
        assert_eq!(beside[1], Span { from: 0.0, to: 0.7 });
        assert_eq!(line(&[("stun_time", f32::NAN)])[0], Span { from: 0.0, to: 0.0 });
    }

    #[test]
    fn the_marks_are_round_and_hold_every_bar() {
        assert_eq!(marks(&[Span { from: 1.1, to: 2.7 }]), (3.0, 1.0));
        assert_eq!(marks(&[]), (1.0, 0.5));
        for last in [0.03, 0.4, 1.0, 7.5, 60.0, 420.0] {
            let (end, step) = marks(&[Span { from: 0.0, to: last }]);
            assert!(end > last && end / step <= 7.0, "{last}: {end} {step}");
        }
        assert_eq!(mark_words(0.5), "0.5 s");
        assert_eq!(mark_words(10.0), "10 s");
    }

    #[test]
    fn a_dragged_end_is_measured_from_the_bars_start() {
        let v = dragged(Span { from: 0.4, to: 1.1 }, 1.4, 3.0);
        assert!((v - 1.0).abs() < 1e-4);
        assert_eq!(dragged(Span { from: 0.4, to: 1.1 }, 0.0, 3.0), 0.0);
    }
}
