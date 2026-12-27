//! Skies to start from, as pictures of themselves.

use sky_edit::{Kind, Sky, angles, way};

use crate::app::map_pack::Picture;
use crate::ui::kit::card::Card;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::swatch;
use crate::ui::shell::Cx;

/// Degrees across a picture, and those at its top and at its foot.
const ACROSS: f32 = 110.0;
const HEAD: f32 = 62.0;
const FOOT: f32 = -12.0;

/// What a sky is for, by its preset's name.
fn does(name: &str) -> &'static str {
    match name {
        "clear day" => "Early afternoon, blue, with some cloud",
        "golden evening" => "A low sun and a warm haze",
        "night under the ring" => "Stars, a moon, and the ring overhead",
        "harvest moon" => "Violet overhead, orange low down, and one huge moon",
        "storm" => "Dark cloud, rain, and lightning",
        "snowfall" => "White cloud and snow, and little to see far off",
        "a day that runs" => "A whole day and night, and then the next",
        "space" => "Stars all round, and a planet",
        _ => "",
    }
}

fn titled(name: &str) -> String {
    let mut words = name.to_owned();
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
}

pub(in crate::ui::screens) struct Skies {
    all: Vec<(&'static str, Sky)>,
    made: swatch::Made<()>,
}

impl Default for Skies {
    fn default() -> Self {
        Self { all: sky_edit::presets::all(), made: swatch::Made::new("sky-preset-") }
    }
}

impl Skies {
    /// The preset `sky` still is.
    pub(super) fn named(&self, sky: &Sky) -> Option<String> {
        self.all.iter().find(|(_, preset)| preset == sky).map(|(name, _)| titled(name))
    }

    /// The one that was pressed.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>) -> Option<&'static str> {
        // A picture has every star and cloud looked at: one a frame.
        let mut drawn = false;
        let mut shown = Vec::new();
        for (name, sky) in &self.all {
            let made = self.made.has(name, &());
            let picture = if made || !drawn { self.made.show(cx, name, &(), |()| picture(sky)) } else { None };
            drawn |= !made;
            shown.push((titled(name), format!("sky-start-{}", name.replace(' ', "-")), picture));
        }
        if drawn {
            crate::perf::keep_drawing("sky pictures");
        }
        let cards: Vec<Card<'_>> = shown
            .iter()
            .zip(&self.all)
            .map(|((words, id, picture), (name, sky))| Card {
                id,
                tip: Tip::new(words, does(name)).note("In place of the sky the level has. Undo puts that back"),
                note: "",
                picture: *picture,
                icon: Icon::Sky,
                selected: now == Some(sky),
                off: None,
            })
            .collect();
        swatch::cards(cx.ui, &cards).map(|n| self.all[n].0)
    }
}

/// The sky at the hour it begins at: towards its sun, or at night towards its
/// ring or its moon.
fn picture(sky: &Sky) -> Picture {
    let hour = sky.day.hour(0.0);
    let [sun, up] = angles(sky.day.sun(hour));
    let ring = sky.layers.iter().find_map(|l| if let Kind::Ring(ring) = &l.kind { Some(ring.azimuth + sky.turn) } else { None });
    let ahead = if up > -4.0 { sun } else { ring.unwrap_or(sun + 180.0) };
    let now = sky.at(hour, 0.0, None).ok();
    swatch::paint(|x, y| {
        let to = way(ahead + (0.5 - x) * ACROSS, HEAD + (FOOT - HEAD) * y);
        now.as_ref().map_or([0.0; 3], |now| now.colour(to))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_says_what_it_is_for_and_has_a_picture_of_its_own() {
        let skies = Skies::default();
        let mut pictures = Vec::new();
        for (name, sky) in &skies.all {
            assert!(!does(name).is_empty(), "{name}");
            let rgba = picture(sky).rgba;
            assert!(rgba.chunks(4).any(|p| p[..3] != rgba[..3]), "{name} is one colour");
            assert!(!pictures.contains(&rgba), "{name} looks like another");
            pictures.push(rgba);
        }
        assert_eq!(skies.named(&skies.all[0].1).as_deref(), Some("Clear day"));
        assert_eq!(skies.named(&Sky { turn: 4.0, ..skies.all[0].1.clone() }), None, "one that was changed is its own");
    }
}
