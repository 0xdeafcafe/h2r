//! The lamps of the level a mood colours (docs/apps/studio/level-mood.md,
//! "Lamps"): the light tags of the lights placed in it, each changed once
//! however many lights have it.

use level_mood::{Lamp, lamp};

use super::{Before, PICK_FIRST, STEP};
use crate::app::tag_doc::TagBytes;
use crate::app::{App, lighting, tag_api};

pub(super) const NO_LAMPS: &str = "The level has no lamp whose colour can be changed";

const COLOURS: [&str; 2] = ["diffuse_colour_lower", "diffuse_colour_upper"];
/// Three numbers of four bytes.
const WIDE: u32 = 12;

fn number(bytes: &[u8]) -> f32 {
    bytes.try_into().map_or(0.0, f32::from_le_bytes)
}

/// Where the two colours of a light tag are.
fn places(app: &App, tag: map::TagId) -> Option<[u32; 2]> {
    let at = |path: &str| {
        let (element, _, field) = tag_api::resolve(&app.tags, tag, path).ok()?;
        Some(element + field.offset)
    };
    Some([at(COLOURS[0])?, at(COLOURS[1])?])
}

/// The lamps of the open level that can be written, one of each tag.
pub(super) fn of_level(app: &App) -> Vec<Lamp> {
    let mut tags: Vec<map::TagId> = lighting::placed(app).into_iter().filter_map(|light| light.tag).collect();
    tags.sort_unstable_by_key(|tag| tag.0);
    tags.dedup();
    let read = |tag: map::TagId| {
        let places = places(app, tag)?;
        if places.into_iter().any(|at| app.tags.write_refusal(tag, at, WIDE, false).is_some()) {
            return None;
        }
        let colour = |at: u32| {
            let bytes = app.tags.read(tag, at, WIDE)?;
            Some([number(bytes.get(..4)?), number(bytes.get(4..8)?), number(bytes.get(8..12)?)])
        };
        Some(Lamp { tag: lighting::key_of(&app.tags, tag)?, lower: colour(places[0])?, upper: colour(places[1])? })
    };
    tags.into_iter().filter_map(read).collect()
}

/// The writes that make the lamps of the level `to`.
pub(super) fn writes(app: &App, to: &[Lamp]) -> Vec<TagBytes> {
    let mut out = Vec::new();
    for lamp in to {
        let Some(tag) = lighting::tag_id_of(&app.tags, &lamp.tag) else { continue };
        let Some(places) = places(app, tag) else { continue };
        for (at, colour) in places.into_iter().zip([lamp.lower, lamp.upper]) {
            let bytes: Vec<u8> = colour.into_iter().flat_map(f32::to_le_bytes).collect();
            if app.tags.read(tag, at, WIDE).as_deref() != Some(&bytes[..]) {
                out.push((tag, at, bytes));
            }
        }
    }
    out
}

/// What a hue is called.
pub(super) fn called(hue: [f32; 3]) -> &'static str {
    let warm = hue[0] / hue[2].max(1e-3);
    if warm > 1.15 {
        return "Warm";
    }
    if warm < 0.87 { "Cool" } else { "Neutral" }
}

impl App {
    /// The hue the level's lamps were given, or have together. None with no
    /// lamps.
    pub fn mood_lamps_now(&self) -> Option<[f32; 3]> {
        let has = lamp::hue(&of_level(self))?;
        Some(self.mood_worn().and_then(|worn| worn.lamps).unwrap_or(has))
    }

    /// Has the level's lamps go to another hue than the mood's, by hand. A
    /// drag that began is one step.
    pub fn mood_lamps(&mut self, to: [f32; 3], begin: bool) -> Result<(), String> {
        let worn = self.mood_worn().ok_or(PICK_FIRST)?;
        let now = of_level(self);
        if now.is_empty() {
            return Err(NO_LAMPS.into());
        }
        let next = lamp::lit(&lamp::based(&worn.before.lamps, &now), to, 1.0);
        let run = self.mood_run(begin);
        let writes = writes(self, &next);
        self.level_colours_change(run, &[], &[], writes)?;
        let before = Before::now(self);
        self.mood_keep(|held| {
            if let Some(worn) = &mut held.worn {
                worn.lamps = Some(to);
            }
        })?;
        if before != Before::now(self) {
            self.level_mood_noted(run, STEP, before);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use level_mood::{Ask, Mood, Row};
    use scenario_edit::fixture;
    use timeline::host_clock::Instant;

    use super::*;
    use crate::app::environment::level_docs;
    use crate::app::level_file::tests::Temp;

    #[test]
    fn a_mood_colours_the_lamps_of_the_level_in_its_own_step() {
        // A light tag as long as the game's, which has its colours far in.
        let mut map = fixture::fixture_with_spare(*b"ligh");
        fixture::put(&mut map, fixture::INDEX + 32 + 4 * 12 + 3 * 16 + 12, 0xe4);
        let t = Temp::with("mood-lamps", &map);
        let mut app = t.open();
        lighting::add(&mut app, r"ligh:objects\test\kit", [1.0, 2.0, 3.0]).unwrap();
        lighting::add(&mut app, r"ligh:objects\test\kit", [4.0, 2.0, 3.0]).unwrap();
        let white = Lamp { lower: [0.2; 3], upper: [0.8; 3], ..of_level(&app).remove(0) };
        app.weather_built_with(sky_edit::Sky::default());
        let writes = writes(&app, std::slice::from_ref(&white));
        app.level_colours_change(app.environment_run(), &[], &[], writes).unwrap();
        level_docs::tick(&mut app, Instant::now());
        assert_eq!(of_level(&app), [white.clone()], "two lights of one tag are one lamp");

        app.mood_set(Ask { strong: 1.0, ..Ask::of(Mood::Moody) }).unwrap();
        let moody = of_level(&app);
        assert!(moody[0].upper[0] > moody[0].upper[2] + 0.2, "{moody:?}");
        let row = |app: &mut App| app.mood_rows().into_iter().find(|now| now.row == Row::Lamps).unwrap();
        assert_eq!((row(&mut app).says.as_str(), row(&mut app).changed), ("Warm", false));
        app.mood_lamps([0.4, 0.6, 1.0], true).unwrap();
        assert_eq!((row(&mut app).says.as_str(), row(&mut app).changed), ("Cool", true));
        app.mood_back(Row::Lamps).unwrap();
        assert_eq!(of_level(&app), moody);
        for _ in 0..3 {
            assert!(app.environment_undo_redo(true));
        }
        assert_eq!((of_level(&app), app.mood_now()), (vec![white.clone()], None));

        app.mood_lock(Row::Lamps, true).unwrap();
        app.mood_set(Ask::of(Mood::Moody)).unwrap();
        assert_eq!(of_level(&app), [white], "a locked row stays");
    }
}
