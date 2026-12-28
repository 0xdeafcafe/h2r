//! Skies to start from, as pictures of themselves.

use sky_edit::{Kind, Sky, angles, way};

use super::titled;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::Card;
use crate::ui::kit::tile;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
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
        "storm" => "Dark cloud, rain, and lightning",
        "snowfall" => "White cloud and snow, and little to see far off",
        "a day that runs" => "A whole day and night, and then the next",
        "space" => "Stars all round, and a planet",
        _ => "",
    }
}

pub(in crate::ui::screens) struct Skies {
    all: Vec<(&'static str, Sky)>,
    made: swatch::Made<()>,
    pub(super) more_open: bool,
}

impl Default for Skies {
    fn default() -> Self {
        Self { all: sky_edit::presets::all(), made: swatch::Made::new("sky-preset-"), more_open: false }
    }
}

impl Skies {
    pub(super) fn count(&self) -> usize {
        self.all.len()
    }

    /// The preset the sky still wears.
    pub(super) fn named(&self, sky: &Sky) -> Option<String> {
        let selected = selected_preset(&self.all, sky)?;
        Some(titled(self.all[selected].0))
    }

    /// The one that was pressed.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>) -> Option<&'static str> {
        self.cards(cx, now, &(0..self.all.len()).collect::<Vec<_>>(), false)
    }

    pub(super) fn draw_compact(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>) -> Option<&'static str> {
        let (mut first, rest) = card_groups(&self.all, now, if now.is_some() { 4 } else { 3 });
        if self.more_open {
            first.extend(rest);
        }
        self.cards(cx, now, &first, true)
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>, indices: &[usize], compact: bool) -> Option<&'static str> {
        // A picture has every star and cloud looked at: one per group a frame.
        let selected = now.and_then(|sky| selected_preset(&self.all, sky));
        let mut drawn = false;
        let mut shown = Vec::new();
        for &i in indices {
            let (name, sky) = &self.all[i];
            let made = self.made.has(name, &());
            let picture = if made || !drawn { self.made.show(cx, name, &(), |()| picture(sky)) } else { None };
            drawn |= !made;
            shown.push((titled(name), format!("sky-start-{}", name.replace(' ', "-")), picture));
        }
        if drawn {
            crate::perf::keep_drawing("sky pictures");
        }
        if compact {
            let tiles: Vec<_> = shown.iter().zip(indices).map(|((words, id, _), &i)| {
                let name = self.all[i].0;
                let caption = match name {
                    "golden evening" => "Dusk",
                    "night under the ring" => "Night",
                    _ => words,
                };
                let tip = format!("{words}. {}. In place of the sky the level has. Undo puts that back", does(name));
                tile::Thumb::new(id, caption, tip)
            }).collect();
            let selected = indices.iter().position(|&i| Some(i) == selected);
            let picture = if now.is_some() { size::SKY_HOUR_PICTURE } else { size::SKY_PICTURE };
            let hit = swatch::presets(cx.ui, &tiles, selected, picture, Icon::Sky, |i| shown[i].2);
            return hit.map(|n| self.all[indices[n]].0);
        }
        let cards: Vec<Card<'_>> = shown
            .iter()
            .zip(indices)
            .map(|((words, id, picture), &i)| Card {
                id,
                tip: Tip::new(words, does(self.all[i].0)).note("In place of the sky the level has. Undo puts that back"),
                note: "",
                picture: *picture,
                icon: Icon::Sky,
                selected: selected == Some(i),
                off: None,
            })
            .collect();
        swatch::cards(cx.ui, &cards).map(|n| self.all[indices[n]].0)
    }
}

fn selected_preset(all: &[(&str, Sky)], sky: &Sky) -> Option<usize> {
    // Hours, sun dials and additional layers leave the backdrop and the
    // preset's own layers in place. Only mark an unambiguous match.
    if let Some(exact) = all.iter().position(|(_, preset)| preset == sky) {
        return Some(exact);
    }
    let mut matching = all.iter().enumerate().filter(|(_, (_, preset))| {
        preset.horizon == sky.horizon && preset.backdrop == sky.backdrop && preset.turn == sky.turn
            && preset.layers.iter().all(|layer| sky.layer(&layer.id) == Some(layer))
    });
    let (i, _) = matching.next()?;
    matching.next().is_none().then_some(i)
}

fn card_groups(all: &[(&str, Sky)], now: Option<&Sky>, count: usize) -> (Vec<usize>, Vec<usize>) {
    let mut first: Vec<_> = (0..all.len().min(count)).collect();
    if let Some(i) = now.and_then(|sky| selected_preset(all, sky))
        && !first.contains(&i)
        && let Some(last) = first.last_mut()
    {
        *last = i;
    }
    let rest = (0..all.len()).filter(|i| !first.contains(i)).collect();
    (first, rest)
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
    fn sky_cards_keep_the_active_preset_in_the_first_row() {
        let skies = Skies::default();
        let last = skies.all.len() - 1;
        let (first, rest) = card_groups(&skies.all, Some(&skies.all[last].1), 3);
        assert_eq!(first, [0, 1, last]);
        assert_eq!(first.len() + rest.len(), skies.all.len());
        assert!(!rest.contains(&last));
    }

    #[test]
    fn the_dusk_card_stays_picked_when_the_sun_changes() {
        let skies = Skies::default();
        let mut sky = sky_edit::presets::named("golden evening").unwrap();
        sky.sun.strength = 1.85.into();
        assert_eq!(skies.named(&sky).as_deref(), Some("Golden evening"));
        sky.backdrop = sky_edit::Backdrop::Plain([0.0; 3].into());
        assert_eq!(skies.named(&sky), None);
    }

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
