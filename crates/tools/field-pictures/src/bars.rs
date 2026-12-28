//! A number, or two, on a bar.

/// The ends of a bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub lo: f32,
    pub hi: f32,
}

impl Bar {
    /// A bar for `values`: the range the field is known to have, else a
    /// round number past the largest, moved out to hold every value.
    pub fn over(values: &[f32], known: Option<(f32, f32)>) -> Self {
        let finite = || values.iter().copied().filter(|v| v.is_finite());
        let (lo, hi) = known.unwrap_or_else(|| {
            let low = finite().fold(0.0, f32::min);
            (-round_up(-low), round_up(finite().fold(0.0, f32::max)))
        });
        let (lo, hi) = (finite().fold(lo, f32::min), finite().fold(hi, f32::max));
        if hi > lo { Self { lo, hi } } else { Self { lo, hi: lo + 1.0 } }
    }

    /// How far along the bar `v` is, 0 to 1.
    pub fn at(self, v: f32) -> f32 {
        if v.is_finite() { ((v - self.lo) / (self.hi - self.lo)).clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The value `along` the bar, in steps a person would type.
    pub fn value(self, along: f32) -> f32 {
        let v = self.lo + (self.hi - self.lo) * along.clamp(0.0, 1.0);
        let step = step(self.hi - self.lo);
        ((v / step).round() * step).clamp(self.lo, self.hi)
    }

    /// The value one press of an arrow away.
    pub fn stepped(self, v: f32, by: f32) -> f32 {
        (v + step(self.hi - self.lo) * by).clamp(self.lo, self.hi)
    }
}

/// The step of a drag along a bar `span` long: about two hundred on it.
pub fn step(span: f32) -> f32 {
    if !(span.is_finite() && span > 0.0) {
        return 0.01;
    }
    10f32.powf((span / 200.0).log10().ceil()) * 0.5
}

/// The round number at or past `v`: 1, 2 or 5 and noughts, with room to
/// drag further.
pub fn round_up(v: f32) -> f32 {
    if !(v.is_finite() && v > 0.0) {
        return 0.0;
    }
    let ten = 10f32.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * ten).find(|r| *r > v * 1.001).unwrap_or(ten * 20.0)
}

/// Which end of a range a press at `at` takes. The nearer; of two in one
/// place, the one that can go that way.
pub fn takes_upper(at: f32, lo: f32, hi: f32) -> bool {
    let (low, high) = ((at - lo).abs(), (at - hi).abs());
    if low == high { at >= hi } else { high < low }
}

/// The range with one end moved to `v`: an end stops at the other.
pub fn moved(range: [f32; 2], upper: bool, v: f32) -> [f32; 2] {
    let [lo, hi] = range;
    if upper { [lo, v.max(lo)] } else { [v.min(hi), hi] }
}

/// A chance in words: `about 1 time in 3`.
pub fn chance_words(v: f32) -> String {
    if !v.is_finite() || v <= 0.0 {
        return "never".into();
    }
    if v >= 1.0 {
        return "every time".into();
    }
    if v <= 0.5 {
        return format!("about 1 time in {}", (1.0 / v).round());
    }
    // More often than not: so many of the fewest that comes near.
    let near = (3..=10).map(|n| ((v * n as f32).round(), n)).filter(|(k, n)| *k < *n as f32).find(|(k, n)| (k / *n as f32 - v).abs() <= 0.03);
    match near {
        Some((k, n)) => format!("about {k} times in {n}"),
        None => "nearly every time".into(),
    }
}

/// The sentence of a chance field: a skip is of skipping.
pub fn chance_sentence(name: &str, v: f32) -> String {
    let what = if name.split('_').any(|w| w == "skip") { "Skipped" } else { "Happens" };
    match chance_words(v).as_str() {
        "never" => if what == "Skipped" { "Never skipped".into() } else { "Never happens".into() },
        words => format!("{what} {words}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_ends_on_a_round_number_past_the_value() {
        assert_eq!(Bar::over(&[9.0, 15.0], None), Bar { lo: 0.0, hi: 20.0 });
        assert_eq!(Bar::over(&[0.3], None), Bar { lo: 0.0, hi: 0.5 });
        assert_eq!(Bar::over(&[-3.0, 1.5], None), Bar { lo: -5.0, hi: 2.0 });
        assert_eq!(Bar::over(&[0.0, 0.0], None), Bar { lo: 0.0, hi: 1.0 });
        // A known range is kept, and moved out for a value past it.
        assert_eq!(Bar::over(&[0.2], Some((0.0, 1.0))), Bar { lo: 0.0, hi: 1.0 });
        assert_eq!(Bar::over(&[1.4], Some((0.0, 1.0))), Bar { lo: 0.0, hi: 1.4 });
        assert_eq!(Bar::over(&[f32::NAN], None), Bar { lo: 0.0, hi: 1.0 });
    }

    #[test]
    fn a_place_on_the_bar_is_a_number_a_person_would_type() {
        let bar = Bar { lo: 0.0, hi: 20.0 };
        assert_eq!(bar.at(15.0), 0.75);
        assert_eq!(bar.value(0.7512), 15.0);
        assert_eq!(bar.value(2.0), 20.0);
        assert!((bar.stepped(15.0, 1.0) - 15.05).abs() < 1e-4 || bar.stepped(15.0, 1.0) > 15.0);
    }

    #[test]
    fn an_end_stops_at_the_other() {
        assert!(takes_upper(14.0, 9.0, 15.0));
        assert!(!takes_upper(10.0, 9.0, 15.0));
        assert!(takes_upper(12.0, 9.0, 9.0) && !takes_upper(3.0, 9.0, 9.0));
        assert_eq!(moved([9.0, 15.0], false, 18.0), [15.0, 15.0]);
        assert_eq!(moved([9.0, 15.0], true, 2.0), [9.0, 9.0]);
    }

    #[test]
    fn a_chance_is_said_as_a_person_would() {
        assert_eq!(chance_sentence("skip_fraction", 0.35), "Skipped about 1 time in 3");
        assert_eq!(chance_sentence("melee_chance", 0.75), "Happens about 3 times in 4");
        assert_eq!(chance_sentence("melee_chance", 1.0), "Happens every time");
        assert_eq!(chance_sentence("skip_fraction", 0.0), "Never skipped");
        assert_eq!(chance_words(0.99), "nearly every time");
        assert_eq!(chance_words(0.5), "about 1 time in 2");
    }
}
