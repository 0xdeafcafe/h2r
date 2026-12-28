//! The Weather tab (docs/apps/studio/sky-weather.md, "The tab"): a few plain
//! words or a card for all of the weather, the time of day, and a row for each
//! thing it set, which can be changed or locked by itself.

use sky_edit::Sky as Doc;
use sky_weather::{Pick, Row, USUAL, Weather, change};

use super::dials::Dials;
use super::{Part, Sky, air};
use crate::app::App;
use crate::app::clouds_home;
use crate::app::clouds_style::STYLES;
use crate::app::map_pack::Picture;
use crate::app::weather::Done;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Len, Pad, column};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::{land, swatch, water};
use crate::ui::shell::Cx;

/// A card's picture, at twice its size.
const PICTURE: [u32; 2] = [128, 80];
/// The hour the cards' pictures are of.
const NOON: f32 = 13.0;
/// What the game does not draw or play of what is on the rows.
const PARTS: [(&str, &str); 5] = [("rain", "rain"), ("snow", "snow"), ("lightning", "lightning"), ("wind", "the wind"), ("sound", "its sound")];

/// What the tab has that is no part of the level.
pub(super) struct Desk {
    words: String,
    /// What the last pick said of itself.
    notes: Vec<String>,
    /// How many rows it set.
    set: usize,
    /// "How much" is being dragged.
    dragged: bool,
    cards: swatch::Made<()>,
}

impl Default for Desk {
    fn default() -> Self {
        Self { words: String::new(), notes: Vec::new(), set: 0, dragged: false, cards: swatch::Made::new("sky-weather-") }
    }
}

impl Desk {
    fn did(&mut self, done: Result<Done, String>) -> Result<(), String> {
        let done = done?;
        self.set = done.rows.len();
        self.notes = done.notes;
        Ok(())
    }
}

/// The rows a pick leaves alone, under the lock at the top of the pane.
pub(super) fn locks(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let count = cx.app.weather_locked().len();
    let does = if count == 0 { "Pick what the next weather leaves as it is" } else { "Some of these stay as they are when a weather is picked" };
    let tool = Tool::new("sky-locks", Icon::Lock, "Lock", does).on(count > 0).more();
    let app = &mut *cx.app;
    form::popup_under(ui, "sky-locks", &tool, || {
        for row in Row::ALL {
            let mut on = app.weather_locked().contains(&row);
            if land::tick(ui, &format!("sky-lock-{}", row.key()), row.label(), "Stays as it is", "A weather that is picked leaves it alone", &mut on) {
                app.weather_lock(row, on);
            }
        }
    });
}

impl Sky {
    pub(super) fn weather_tab(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>, now: f32, runs: bool) {
        if !cx.ui.is_any_item_active() {
            self.weather.dragged = false;
        }
        let off = cx.app.weather_off();
        self.words(cx, off.as_deref());
        self.weathers(cx, off.as_deref());
        self.how_much(cx, off.as_deref());
        for note in &self.weather.notes {
            land::say(cx.ui, Level::Info, note);
        }
        if self.band(cx.ui, Part::Day, "sky-day", "Time of day", "") {
            self.day(cx, dials, now, runs);
            self.hours(cx);
        }
        self.what_it_set(cx, dials);
    }

    /// Plain words, and what they ask for.
    fn words(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) {
        let ui = cx.ui;
        let tip = Tip::new("Say the weather", "A weather, a time, or both: \u{201c}raining at dusk\u{201d}, \u{201c}stormy night\u{201d}, \u{201c}light snow\u{201d}");
        let set = Button::new("sky-weather-set", "Set it", "Gives the level what the words ask for").key(Bound::Own("Return"));
        let set = set.off(off.or(self.weather.words.trim().is_empty().then_some("Say a weather first")));
        let mut asked = false;
        column(ui, |body| body.inset(Pad::sides(space::EDGE, space::GROUP), |line| {
            line.put(|width| {
                let cells = [Len::REST, Len::Is(set.natural(ui))];
                layout::across(ui, [width, size::field()], &cells, space::icon(), |n, cell| {
                    if n == 0 {
                        asked |= TextField::new("sky-weather-words", tip, "raining at dusk", cell.width()).on_return().off(off).show(ui, &mut self.weather.words);
                    } else {
                        asked |= set.show(ui);
                    }
                });
            });
        }));
        if !asked || self.weather.words.trim().is_empty() {
            return;
        }
        let done = cx.app.weather_words(&self.weather.words);
        let done = self.weather.did(done);
        self.told(done);
    }

    /// The cards. The one under the pointer is in the level's picture until it
    /// leaves; a press gives it to the level.
    fn weathers(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) {
        let on = cx.app.weather_now().map(|now| now.weather);
        // Each has a valley looked at under it: one a frame.
        let mut drawn = false;
        let mut pictures = Vec::new();
        for weather in Weather::ALL {
            let (made, name) = (self.weather.cards.has(weather.name(), &()), weather.name());
            pictures.push(if made || !drawn { self.weather.cards.show(cx, name, &(), |()| picture(weather)) } else { None });
            drawn |= !made;
        }
        if drawn {
            crate::perf::keep_drawing("pictures of the weather");
        }
        let ids = Weather::ALL.map(card_id);
        let cards: Vec<Card<'_>> = Weather::ALL
            .into_iter()
            .enumerate()
            .map(|(n, weather)| Card {
                id: &ids[n],
                tip: Tip::new(weather.name(), weather.about()).note("The level's picture has it while you point at it. A press gives it to the level, and one Undo takes all of it back"),
                note: "",
                picture: pictures[n],
                icon: Icon::Sky,
                selected: on == Some(weather),
                off,
            })
            .collect();
        let [pressed, over] = swatch::picture_cards(cx.ui, &cards, size::WEATHER_PICTURE);
        if off.is_some() {
            return;
        }
        if let Some(n) = over {
            cx.app.weather_show(Weather::ALL[n]);
        }
        if let Some(n) = pressed {
            let done = cx.app.weather_set(&Pick { weather: Some(Weather::ALL[n]), ..Pick::default() });
            let done = self.weather.did(done);
            self.told(done);
        }
    }

    fn how_much(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) {
        let ui = cx.ui;
        let now = cx.app.weather_now();
        let off = off.or(now.is_none().then_some("Pick a weather first"));
        let mut much = (now.map_or(USUAL, |now| now.amount) * 100.0).round();
        let tip = Tip::new("How much", "How strong the weather is: more cloud, heavier rain, thicker mist");
        let mut moved = false;
        land::property(ui, "sky-weather-much", tip, None, |w| {
            moved = Number::new("sky-weather-much", tip, w).ends([0.0, 100.0]).step(0.5, 0).unit("%").off(off).show(ui, &mut much);
        });
        if !moved {
            return;
        }
        let begin = !std::mem::replace(&mut self.weather.dragged, true);
        let done = cx.app.weather_much(much / 100.0, begin);
        let done = self.weather.did(done);
        self.told(done);
    }

    /// Everything the weather is made of. Each is a row to change by itself.
    fn what_it_set(&mut self, cx: &mut Cx<'_, '_>, dials: Option<&Dials<'_>>) {
        let ui = cx.ui;
        let title = cx.app.weather_now().map_or_else(|| "What it sets".to_owned(), |now| format!("What {} set", now.weather.name()));
        let note = noted(self.weather.set, cx.app.weather_locked().len());
        if !self.band(ui, Part::Weather, "sky-weather", &title, &note) {
            return;
        }
        let Some(dials) = dials else {
            land::say(ui, Level::Info, "The level has the sky it was built with. Pick a weather above and it has one of its own, for you to change");
            return;
        };
        let done = clouds(cx);
        self.heard(done);
        let sun = dials.show_named(cx, "sun", &[("strength", "Sun")]);
        self.edit(cx, sun.as_slice());
        if let Some(fog) = cx.app.sky_fog() {
            let op = dials.show_named(cx, &fog.id, &[("starts", "Fog from")]);
            self.edit(cx, op.as_slice());
        }
        let wind = dials.show_named(cx, "wind", &[("speed", "Wind")]);
        self.edit(cx, wind.as_slice());
        let falls = air::weather(cx, dials);
        self.edit(cx, &falls);
        let mut next = dials.sky.weather.clone();
        let does = "A looping sound that is heard everywhere with this weather";
        if water::looping_sound(cx, "sky-weather-sound", Tip::new("Sound", does), &mut next.sound) {
            self.edit(cx, &[sky_edit::Op::Weather { weather: next }]);
        }
        air::not_drawn(cx, dials.sky, &PARTS);
    }
}

/// The kind of clouds, with their cover. The rest of them are the Clouds
/// tab's.
fn clouds(cx: &mut Cx<'_, '_>) -> Result<(), String> {
    let ui = cx.ui;
    let home = clouds_home::home(cx.app)?;
    let names = STYLES.map(|style| style.label);
    let on = home.style(cx.app).and_then(|style| STYLES.iter().position(|s| s.name == style.name));
    let words = cloud_words(cx.app, &home);
    let tip = Tip::new("Clouds", "What kind they are. The Clouds tab has the rest of them");
    let mut picked = None;
    land::property(ui, "sky-weather-clouds", tip, None, |w| {
        picked = Combo::new("sky-weather-clouds", tip, &words, w).choose(ui, &names, on.unwrap_or(usize::MAX));
    });
    match picked {
        Some(n) if Some(n) != on => home.wear(cx.app, &STYLES[n]),
        _ => Ok(()),
    }
}

/// "Nimbus, 92% cover".
fn cloud_words(app: &App, home: &clouds_home::Home) -> String {
    let Some(now) = home.now(app) else { return "None".to_owned() };
    let cover = format!("{:.0}% cover", now.coverage * 100.0);
    match home.style(app) {
        Some(style) => format!("{}, {cover}", style.label),
        None => cover,
    }
}

/// What the band says of the last pick, and of what the next leaves alone.
fn noted(set: usize, locked: usize) -> String {
    match (set, locked) {
        (0, 0) => String::new(),
        (set, 0) => set.to_string(),
        (0, locked) => format!("{locked} locked"),
        (set, locked) => format!("{set}, {locked} locked"),
    }
}

pub(super) fn card_id(weather: Weather) -> String {
    format!("sky-weather-{}", weather.name().to_lowercase())
}

/// A weather over a small valley, with what falls out of it.
fn picture(weather: Weather) -> Picture {
    let [width, height] = PICTURE;
    let (w, h) = (width as usize, height as usize);
    let sky = change(&Doc::default(), &Pick::of(weather, USUAL), NOON, &[]).map(|change| change.sky).unwrap_or_default();
    let mut rgba = sky_edit::looks::over_a_valley(&sky, NOON, w, h).unwrap_or_else(|_| vec![0; w * h * 4]);
    falls(weather, &mut rgba, [w, h]);
    Picture { width, height, rgba }
}

/// Draws streaks for rain and dots for snow: no more than a mark on a card,
/// always in the same places.
fn falls(weather: Weather, rgba: &mut [u8], [w, h]: [usize; 2]) {
    let (count, long) = match weather {
        Weather::Rain => (60, 9),
        Weather::Storm => (110, 12),
        Weather::Snow => (90, 2),
        _ => return,
    };
    for n in 0..count {
        // Two steps with no common part fill the card evenly.
        let (x, y) = (n * 47 % w, n * 29 % h);
        for step in 0..long {
            let slant = if weather == Weather::Snow { step % 2 } else { step / 4 };
            let (x, y) = (x + slant, y + if weather == Weather::Snow { 0 } else { step });
            if x >= w || y >= h {
                continue;
            }
            for channel in &mut rgba[(y * w + x) * 4..][..3] {
                *channel = channel.saturating_add(if weather == Weather::Snow { 150 } else { 60 });
            }
        }
    }
}

/// The step of Undo there is, at the top of the pane.
pub(super) fn undo(cx: &mut Cx<'_, '_>) {
    let off = (!cx.app.environment_can_undo(true)).then_some("Nothing of the sky was changed");
    if Tool::new("sky-undo", Icon::Undo, "Undo", "Takes the last change of the sky back").off(off).show(cx.ui) {
        cx.actions.push(crate::app::Action::Undo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_band_counts_what_was_set_and_what_is_locked() {
        assert_eq!([noted(0, 0), noted(6, 0), noted(0, 1), noted(5, 2)], ["", "6", "1 locked", "5, 2 locked"]);
    }

    #[test]
    fn each_weather_has_a_picture_of_its_own() {
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for weather in Weather::ALL {
            let made = picture(weather);
            assert_eq!(made.rgba.len(), (made.width * made.height * 4) as usize);
            assert!(!seen.contains(&made.rgba), "{}", weather.name());
            seen.push(made.rgba);
        }
    }
}
