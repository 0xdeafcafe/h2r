//! Looks to start from: a sky, clouds and mist that go together, each as a
//! picture of itself over a small valley.

use sky_edit::looks::{LOOKS, Look};

use super::titled;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::world::{land, swatch};
use crate::ui::shell::Cx;

const SIZE: [u32; 2] = [132, 78];

/// The parts one sets, as short as a card has room for.
fn parts(look: &Look, clouds: bool) -> String {
    let parts = [Some("Sky"), clouds.then_some("clouds"), look.mist.map(|_| "mist")];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Each of them by its name in its own list.
fn sets(look: &Look, clouds: bool) -> String {
    let clouds = if clouds { format!("the clouds with depth to {}", titled(look.clouds)) } else { "the painted clouds".to_owned() };
    let mist = look.mist.map_or_else(|| "no mist over the ground".to_owned(), |name| format!("the air and mist to {}", titled(name)));
    format!("Sets the sky to {}, {clouds}, and {mist}", titled(look.sky))
}

pub(super) struct Looks(swatch::Made<()>);

impl Default for Looks {
    fn default() -> Self {
        Self(swatch::Made::new("sky-look-"))
    }
}

impl Looks {
    /// The cards. The one under the pointer is in the level's picture until it
    /// leaves; a press gives it to the level.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), String> {
        let clouds = cx.app.look_has_clouds();
        let off = cx.app.look_off();
        let on = cx.app.look_now();
        // Each has a valley looked at under it: one a frame.
        let mut drawn = false;
        let mut shown = Vec::new();
        for look in &LOOKS {
            let made = self.0.has(look.name, &());
            let picture = if made || !drawn { self.0.show(cx, look.name, &(), |()| picture(look)) } else { None };
            drawn |= !made;
            let does = format!("{}. {}", look.about, sets(look, clouds));
            shown.push((titled(look.name), does, parts(look, clouds), format!("sky-look-{}", look.name.replace(' ', "-")), picture));
        }
        if drawn {
            crate::perf::keep_drawing("pictures of looks");
        }
        let cards: Vec<Card<'_>> = shown
            .iter()
            .zip(&LOOKS)
            .map(|((name, does, parts, id, picture), look)| Card {
                id,
                tip: Tip::new(name, does).note("The level's picture has it while you point at it. A press gives it to the level, and one Undo takes all of it back"),
                note: parts,
                picture: *picture,
                icon: Icon::Sky,
                selected: on == Some(look),
                off: off.as_deref(),
            })
            .collect();
        let [pressed, over] = swatch::cards_over(cx.ui, &cards);
        if let Some(kept) = cx.app.look_keeps() {
            land::say(cx.ui, Level::Info, &kept);
        }
        if off.is_some() {
            return Ok(());
        }
        if let Some(n) = over {
            cx.app.look_show(&LOOKS[n]);
        }
        pressed.map_or(Ok(()), |n| cx.app.look_give(LOOKS[n].name))
    }
}

fn picture(look: &Look) -> Picture {
    let [width, height] = SIZE;
    let rgba = look.picture(width as usize, height as usize);
    let rgba = rgba.unwrap_or_else(|_| vec![0; (width * height * 4) as usize]);
    Picture { width, height, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_says_the_parts_it_sets_and_has_a_picture_of_its_own() {
        let dusk = sky_edit::looks::named("golden dusk").unwrap();
        let mut with_mist = *dusk;
        with_mist.name = "dusk with mist";
        with_mist.mist = Some("marsh");
        assert_eq!(parts(&with_mist, true), "Sky, clouds, mist");
        assert_eq!(parts(&with_mist, false), "Sky, mist");
        let all = sets(&with_mist, true);
        assert!(["Golden evening", "Torn", "Marsh"].iter().all(|name| all.contains(name)), "{all}");
        assert!(sets(dusk, true).contains("no mist"));
        let mut pictures = Vec::new();
        for look in LOOKS.iter().chain([&with_mist]) {
            let rgba = picture(look).rgba;
            assert!(rgba.iter().any(|v| *v != 0) && !pictures.contains(&rgba), "{}", look.name);
            pictures.push(rgba);
        }
    }
}
