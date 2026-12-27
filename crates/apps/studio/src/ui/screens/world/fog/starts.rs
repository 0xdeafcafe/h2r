//! Air and mist to start from, as pictures of themselves.

use sky_edit::fogs;

use crate::app::map_pack::Picture;
use crate::ui::kit::card::Card;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::swatch;
use crate::ui::shell::Cx;

/// The hour the pictures are of: dawn mist lies then.
const HOUR: f32 = 7.0;
const SIZE: [u32; 2] = [132, 78];

/// What one is, by its name.
pub(super) fn does(name: &str) -> &'static str {
    match name {
        "dawn mist" => "Pale mist in the low places, and a little haze",
        "marsh" => "Dull green mist about the knees, and murk behind it",
        "graveyard" => "Green mist on the ground, under a brown haze",
        "blizzard" => "White all round, and little to see",
        "dust" => "Sand in the air, blown one way",
        "Flood spores" => "Yellow murk that lies on the floor in patches",
        "deep blue" => "Blue air that closes in far off",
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

pub(super) struct Starts(swatch::Made<()>);

impl Default for Starts {
    fn default() -> Self {
        Self(swatch::Made::new("fog-preset-"))
    }
}

impl Starts {
    /// The one that was pressed, and the one under the pointer.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) -> [Option<&'static str>; 2] {
        // Each has a small valley looked at through it: one a frame.
        let mut drawn = false;
        let mut shown = Vec::new();
        for name in fogs::NAMES {
            let made = self.0.has(name, &());
            let picture = if made || !drawn { self.0.show(cx, name, &(), |()| picture(name)) } else { None };
            drawn |= !made;
            shown.push((titled(name), format!("fog-start-{}", name.replace(' ', "-").to_ascii_lowercase()), picture));
        }
        if drawn {
            crate::perf::keep_drawing("fog pictures");
        }
        let cards: Vec<Card<'_>> = shown
            .iter()
            .zip(fogs::NAMES)
            .map(|((words, id, picture), name)| Card {
                id,
                tip: Tip::new(words, does(name)).note("The picture has it while you point at it. A press gives it to the level, in place of its own"),
                note: "",
                picture: *picture,
                icon: Icon::Fog,
                selected: false,
                off,
            })
            .collect();
        swatch::cards_over(cx.ui, &cards).map(|n| Some(fogs::NAMES[n?]))
    }

    /// All of them in one list, for the bar over the picture.
    pub(super) fn names() -> Vec<String> {
        fogs::NAMES.map(titled).to_vec()
    }
}

fn picture(name: &str) -> Picture {
    let [width, height] = SIZE;
    let rgba = fogs::picture(name, HOUR, width as usize, height as usize);
    let rgba = rgba.unwrap_or_else(|_| vec![0; (width * height * 4) as usize]);
    Picture { width, height, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_says_what_it_is_and_has_a_picture() {
        for name in fogs::NAMES {
            assert!(!does(name).is_empty(), "{name}");
            assert_eq!(picture(name).rgba.len(), 132 * 78 * 4);
        }
        assert_eq!(Starts::names()[5], "Flood spores");
    }
}
