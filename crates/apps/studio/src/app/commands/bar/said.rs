//! Plain words in the search that are a change of the level themselves:
//! "make it rain", "stormy night", "halo 3 water".

use super::{BarEntry, BarTarget};
use crate::app::Action;
use crate::app::sky_list::SkyAction;
use crate::app::water_of::Halo;

/// The row `text` asks for, and whether it comes before what is found: one
/// word can be the name of something too.
pub(super) fn row(text: &str) -> Option<(BarEntry, bool)> {
    let first = text.split_whitespace().nth(1).is_some();
    if let Some(of) = Halo::said(text) {
        let label = format!("{} water in all of this level", of.name());
        let detail = "What the level has, and what is made after. One step of Undo";
        return Some((BarEntry::new(format!("said:water:{}", of.id()), "command", label, detail, BarTarget::Action(Action::WaterOf(of))), true));
    }
    let said = sky_weather::read(text);
    if said.pick.is_empty() || !said.unknown.is_empty() {
        return None;
    }
    let label = said.pick.weather.map_or_else(|| "Change the sky".to_owned(), |weather| format!("Weather: {}", weather.name()));
    let detail = format!("\u{201c}{}\u{201d}: the clouds, the light, the fog, the wind and the hour, in one step of Undo", text.trim());
    let act = Action::Sky(SkyAction::Weather(text.trim().to_owned()));
    Some((BarEntry::new(format!("said:weather:{}", text.trim()), "command", label, detail, BarTarget::Action(act)), first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_for_the_weather_and_the_water_are_a_row_of_their_own() {
        let label = |text: &str| row(text).map(|(row, first)| (row.label, first));
        assert_eq!(label("make it rain"), Some(("Weather: Rain".to_owned(), true)));
        assert_eq!(label("stormy night"), Some(("Weather: Storm".to_owned(), true)));
        assert_eq!(label("snow"), Some(("Weather: Snow".to_owned(), false)));
        assert_eq!(label("halo 3 water"), Some(("Halo 3 water in all of this level".to_owned(), true)));
        assert_eq!(label("rain gutter"), None, "a word that is not known is a search");
        assert_eq!(label("warthog"), None);
        assert_eq!(label(""), None);
    }
}
