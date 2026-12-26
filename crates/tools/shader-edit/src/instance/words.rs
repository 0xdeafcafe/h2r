//! A curve in one line, for a node that has no room to draw it.

use tags::effects::function::{Function, FunctionType, Set};

/// What a curve does: `a wave, 2 times, 0 to 1`, `0xff204080 to
/// 0xffffffff, eased`.
pub fn curve_words(f: &Function) -> String {
    let (_, stops) = f.colour_stops();
    let range = if !stops.is_empty() {
        stops
            .iter()
            .map(|c| format!("#{:06x}", c & 0x00ff_ffff))
            .collect::<Vec<_>>()
            .join(" to ")
    } else if f.is_raw_output() {
        "0 to 1".to_owned()
    } else {
        format!("{} to {}", short(f.range[0]), short(f.range[1]))
    };
    let shape = match (f.kind, f.set_values(0)) {
        // An unranged constant is the first end of its range.
        (FunctionType::Constant, _) if !f.is_ranged() => {
            return match stops.first() {
                Some(c) => format!("always #{:06x}", c & 0x00ff_ffff),
                None => format!("always {}", short(f.range[0])),
            };
        }
        (FunctionType::Constant, _) => "from its second input".to_owned(),
        (FunctionType::Identity, _) => "as its input".to_owned(),
        (FunctionType::Transition, Some(Set::Transition { from, to })) if from > to => {
            "falling".to_owned()
        }
        (FunctionType::Transition, _) => "rising".to_owned(),
        (FunctionType::Periodic, Some(Set::Periodic { frequency, .. })) => {
            format!("a wave, {} times", short(frequency))
        }
        (FunctionType::Linear, Some(Set::Linear { slope, .. })) if slope < 0.0 => {
            "a falling line".to_owned()
        }
        (FunctionType::Linear, _) => "a line".to_owned(),
        (FunctionType::LinearKey, _) => "keys".to_owned(),
        (FunctionType::Spline | FunctionType::Spline2, _) => "a curve".to_owned(),
        (FunctionType::Exponent, Some(Set::Exponent { power, .. })) => {
            format!("to the power {}", short(power))
        }
        _ => {
            return format!(
                "a {} curve, which the game does not draw",
                f.kind.word().replace('_', " ")
            );
        }
    };
    format!("{range}, {shape}")
}

/// A number to three places, without the zeros.
pub(super) fn short(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}
