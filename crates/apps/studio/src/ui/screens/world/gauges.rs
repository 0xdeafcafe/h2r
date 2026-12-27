//! The renderer's own numbers as rows (docs/apps/studio/light-lens.md,
//! "Dials"): one it has not said a value of has no row, and the three parts of
//! a colour are one swatch. Sky and Light show them.

use super::{land, swatch};
use crate::app::environment_undo::set_dial;
use crate::play::look::{self, Control, Dial, Group};
use crate::ui::kit::button;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

/// What a changed one goes back to.
const WAS: &str = "the game's own";

/// `words` with a large first letter.
fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// The places shown of a number that goes from `lo` to `hi`: fewer, the
/// further it goes.
pub(super) fn places(lo: f32, hi: f32) -> usize {
    match (hi - lo).abs() {
        span if span >= 100.0 => 0,
        span if span >= 10.0 => 1,
        span if span > 0.5 => 2,
        _ => 3,
    }
}

/// The colour a name is a part of, and which part: `night.fog.g` is the
/// second of `night.fog`. Other names that end in one of the letters are none.
pub(super) fn channel(name: &str) -> Option<(&str, usize)> {
    let at = "rgb".find(name.chars().last()?)?;
    let stem = name[..name.len() - 1].strip_suffix(['.', '_', ' '])?;
    (!stem.is_empty()).then_some((stem, at))
}

/// The three parts of the colour `d` is one of, when `all` has them.
fn triple<'a>(d: &Dial, all: &'a [Dial]) -> Option<[&'a Dial; 3]> {
    let (stem, _) = channel(&d.name)?;
    let find = |part: usize| all.iter().find(|o| o.group == d.group && channel(&o.name) == Some((stem, part)));
    Some([find(0)?, find(1)?, find(2)?])
}

/// Whether the level keeps `d` itself, as one of its night's numbers: those
/// have rows of their own.
fn is_the_nights(d: &Dial) -> bool {
    sky_light::night::dial(&d.name).is_some()
}

/// Whether no pass of the renderer reads `d` yet: the haze of the air far off.
/// A row for it would change nothing.
fn is_not_read(d: &Dial) -> bool {
    matches!(d.name.as_str(), "atmo.scale" | "fog.aerial")
}

/// The rows of `group`. Whether it has any.
pub(super) fn rows(cx: &mut Cx<'_, '_>, all: &[Dial], group: Group) -> bool {
    let mut any = false;
    for d in all.iter().filter(|d| d.group == group && !is_the_nights(d) && !is_not_read(d)) {
        if let Some(parts) = triple(d, all) {
            any |= parts[0].name == d.name && colour(cx, parts);
        } else if let Some(value) = d.value.filter(|v| v.is_finite()) {
            row(cx, d, value);
            any = true;
        }
    }
    any
}

fn colour(cx: &mut Cx<'_, '_>, parts: [&Dial; 3]) -> bool {
    let ui = cx.ui;
    let [Some(r), Some(g), Some(b)] = parts.map(|d| d.value.filter(|v| v.is_finite())) else { return false };
    let mut value = [r as f32, g as f32, b as f32];
    let id = format!("dial-{}", channel(&parts[0].name).map_or(parts[0].name.as_str(), |(stem, _)| stem));
    let name = channel(&parts[0].label).map_or(parts[0].label.as_str(), |(name, _)| name);
    let does = sentence(&parts[0].about);
    let tip = Tip::new(name, &does);
    let was = parts.iter().any(|d| d.set).then_some(WAS);
    // As strong as the furthest its three numbers go.
    let ends = parts.iter().filter_map(|d| if let Control::Slider { max, .. } = d.control { Some(max as f32) } else { None });
    let most = ends.fold(1.0, f32::max);
    let mut moved = false;
    let back = land::property(ui, &id, tip, was, |w| moved = swatch::colour_in(ui, &id, tip, &mut value, w, most, None));
    if back || moved {
        for (d, v) in parts.iter().zip(value) {
            set_dial(cx.app, &d.name, (!back).then_some(f64::from(v)));
        }
    }
    true
}

fn row(cx: &mut Cx<'_, '_>, d: &Dial, value: f64) {
    let ui = cx.ui;
    let id = format!("dial-{}", d.name);
    let does = sentence(&d.about);
    let tip = Tip::new(&d.label, &does);
    let mut to = None;
    let back = land::property(ui, &id, tip, d.set.then_some(WAS), |w| match &d.control {
        Control::Slider { min, max } => {
            let (mut v, lo, hi) = (value as f32, *min as f32, *max as f32);
            if Number::new(&id, tip, w).step(0.0, places(lo, hi)).ends([lo, hi]).unit(look::unit_of(&d.name)).show(ui, &mut v) {
                to = Some(f64::from(v));
            }
        }
        Control::Switch => {
            let mut on = value >= 0.5;
            if button::check(ui, &id, &Tip::new("On", &does), &mut on, false, None) {
                to = Some(f64::from(u8::from(on)));
            }
        }
        Control::Choice(of) => {
            let names: Vec<&str> = of.iter().map(|(_, name)| *name).collect();
            let on = of.iter().position(|(v, _)| (*v - value).abs() < 0.5).unwrap_or(usize::MAX);
            let shown = names.get(on).copied().unwrap_or("Another");
            to = Combo::new(&id, tip, shown, w).choose(ui, &names, on).map(|n| of[n].0);
        }
    });
    if back {
        set_dial(cx.app, &d.name, None);
    } else if to.is_some() {
        set_dial(cx.app, &d.name, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_fewer_places_the_further_it_goes() {
        assert_eq!([places(-90.0, 90.0), places(0.0, 40.0), places(0.0, 1.0), places(0.0, 0.2)], [0, 1, 2, 3]);
    }

    #[test]
    fn the_part_of_a_colour_is_told_from_a_name_that_ends_in_its_letter() {
        assert_eq!(channel("clouds.sun_tint.r"), Some(("clouds.sun_tint", 0)));
        assert_eq!(channel("clouds.ambient_g"), Some(("clouds.ambient", 1)));
        assert_eq!(channel("Lit tone b"), Some(("Lit tone", 2)));
        for name in ["coverage", "clouds.blur", "clouds.wind.x", "r", ""] {
            assert_eq!(channel(name), None, "{name}");
        }
    }

    #[test]
    fn what_no_pass_reads_has_no_row() {
        let dial = |name: &str| Dial {
            name: name.into(),
            group: Group::Atmosphere,
            label: name.into(),
            value: Some(1.0),
            set: false,
            about: String::new(),
            control: Control::Slider { min: 0.0, max: 1.0 },
        };
        let names = ["atmo.mie", "atmo.scale", "fog.aerial", "sky.cloud"];
        let shown: Vec<&str> = names.into_iter().filter(|n| !is_not_read(&dial(n))).collect();
        assert_eq!(shown, ["atmo.mie", "sky.cloud"]);
    }

    #[test]
    fn a_colour_is_whole_or_it_is_numbers() {
        let part = |name: &str| Dial {
            name: name.into(),
            group: Group::Other,
            label: name.into(),
            value: Some(1.0),
            set: false,
            about: String::new(),
            control: Control::Slider { min: 0.0, max: 1.0 },
        };
        let all = ["tone.r", "tone.g", "tone.b", "edge.r"].map(part);
        assert!(all[..3].iter().all(|d| triple(d, &all).is_some_and(|t| t[0].name == "tone.r")));
        assert!(triple(&all[3], &all).is_none());
        assert_eq!(sentence("how bright it is"), "How bright it is");
    }
}
