//! Skies to start from, as pictures of themselves.

use sky_edit::{Kind, Sky, angles, way};

use super::titled;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::{Card, SMALL_PICTURE, picture::preview};
use crate::ui::kit::{pane, tile};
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
    /// The preset `sky` still is.
    pub(super) fn named(&self, sky: &Sky) -> Option<String> {
        self.all.iter().find(|(_, preset)| preset == sky).map(|(name, _)| titled(name))
    }

    /// The one that was pressed.
    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>) -> Option<&'static str> {
        self.cards(cx, now, &(0..self.all.len()).collect::<Vec<_>>(), false)
    }

    pub(super) fn draw_compact(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>) -> Option<&'static str> {
        let (mut first, rest) = card_groups(&self.all, now);
        if self.more_open {
            first.extend(rest);
        }
        self.cards(cx, now, &first, true)
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Sky>, indices: &[usize], compact: bool) -> Option<&'static str> {
        // A picture has every star and cloud looked at: one per group a frame.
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
                let tip = format!("{}. In place of the sky the level has. Undo puts that back", does(self.all[i].0));
                tile::Thumb::new(id, words, tip)
            }).collect();
            let selected = indices.iter().position(|&i| now == Some(&self.all[i].1));
            let ui = cx.ui;
            let mut hit = None;
            pane::inset(ui, ui.content_region_avail()[0], |_| {
                hit = tile::thumbnail_grid(ui, &tiles, selected, [88.0, 44.0], |dl, i, a, b| {
                    preview(ui, dl, a, b, shown[i].2.map(|id| (id, SMALL_PICTURE.map(|n| n as u32))), Icon::Sky);
                });
            });
            return hit.map(|n| self.all[indices[n]].0);
        }
        let cards: Vec<Card<'_>> = shown
            .iter()
            .zip(indices.iter().map(|&i| &self.all[i]))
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
        swatch::cards(cx.ui, &cards).map(|n| self.all[indices[n]].0)
    }
}

fn card_groups(all: &[(&str, Sky)], now: Option<&Sky>) -> (Vec<usize>, Vec<usize>) {
    let mut first: Vec<_> = (0..all.len().min(3)).collect();
    if let Some(i) = all.iter().position(|(_, sky)| Some(sky) == now)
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
        let (first, rest) = card_groups(&skies.all, Some(&skies.all[last].1));
        assert_eq!(first, [0, 1, last]);
        assert_eq!(first.len() + rest.len(), skies.all.len());
        assert!(!rest.contains(&last));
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
