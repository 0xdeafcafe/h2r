//! The Mood tab (docs/apps/studio/level-mood.md, "The tab"): one pick for the
//! whole look of the level, how strong it is, a second one mixed in, and a row
//! for each thing it set.

use level_mood::{Ask, Mood, Own, Row, USUAL, USUAL_SHARE, Which, Xbox};
use sky_light::grade;

use super::{Part, Sky};
use crate::app::map_pack::Picture;
use crate::app::mood::{Done, PICK_FIRST, RowNow};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number, Shown};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::picks::{self, RowDid, Words};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::screens::world::properties::shown;
use crate::ui::screens::world::{land, mode, swatch};
use crate::ui::shell::Cx;

/// A card's picture, at twice its size.
const PICTURE: [u32; 2] = [128, 80];

/// What the tab has that is no part of the level.
pub(super) struct Desk {
    words: String,
    /// What the last pick said of itself.
    notes: Vec<String>,
    /// A number of it is being dragged.
    dragged: bool,
    cards: swatch::Made<()>,
    /// The mood of one's own that is being named, by its key, and what is
    /// typed.
    naming: Option<(String, String)>,
}

impl Default for Desk {
    fn default() -> Self {
        Self { words: String::new(), notes: Vec::new(), dragged: false, cards: swatch::Made::new("sky-mood-"), naming: None }
    }
}

impl Desk {
    fn did(&mut self, done: Result<Done, String>) -> Result<(), String> {
        self.notes = done?.notes;
        Ok(())
    }

    /// Whether a number that moved begins a drag.
    fn begins(&mut self) -> bool {
        !std::mem::replace(&mut self.dragged, true)
    }
}

/// The rows a mood leaves alone, under the lock at the top of the pane.
pub(super) fn locks(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let count = cx.app.mood_locked().len();
    let does = if count == 0 { "Pick what the next mood leaves as it is" } else { "Some of these stay as they are when a mood is picked" };
    let tool = Tool::new("sky-mood-locks", Icon::Lock, "Lock", does).on(count > 0).more();
    let app = &mut *cx.app;
    form::popup_under(ui, "sky-mood-locks", &tool, || {
        for row in Row::ALL {
            let mut on = app.mood_locked().contains(&row);
            if land::tick(ui, &format!("sky-mood-locks-{}", row.key()), row.label(), "Stays as it is", "A mood that is picked leaves it alone", &mut on)
                && let Err(why) = app.mood_lock(row, on)
            {
                app.error(why);
            }
        }
    });
}

/// What a row is, for its tooltip.
fn about(row: Row) -> &'static str {
    match row {
        Row::Hour => "The time of day, and how high the sun stands. The Weather tab has the whole day",
        Row::Tint => "What the level's own sky is coloured by. White leaves it as it is",
        Row::Temperature => "How warm or cold the level's own sky is",
        Row::Brightness => "How bright the level's own sky is",
        Row::Clouds => "How much of the sky they cover. The Clouds tab has the rest of them",
        Row::Sun => "How strong the sun is, or the moon at night. The Sky tab has the rest of it",
        Row::Light => "How much light the sky gives beside the sun: it is what shade is lit by",
        Row::Fog => "Where fog begins, where it is thickest and how much it hides there. The Air tab has the rest of it",
        Row::Falls => "What comes down, and lightning. The Weather tab has the rest of it",
        Row::Wind => "How hard it blows. The Air tab has the rest of it",
        Row::Water => "How the level's own water looks. The Water tool has the rest of it",
        Row::Lamps => "The hue of the lamps placed in the level. Each stays as bright, and one with a strong colour of its own keeps it. Light that is baked stays as it was until it is baked again",
        Row::Sound => "What is heard everywhere",
        Row::Picture => "How bright the picture is drawn, in stops: one more is twice the light",
        Row::Contrast => "How far darks and brights are apart. It is seen in the game, not in this picture",
        Row::Colour => "How strong colours are. It is seen in the game, not in this picture",
    }
}

impl Sky {
    pub(super) fn mood_tab(&mut self, cx: &mut Cx<'_, '_>) {
        if !cx.ui.is_any_item_active() {
            self.mood.dragged = false;
        }
        let off = cx.app.mood_off();
        let off = off.as_deref();
        self.mood_words(cx, off);
        self.moods(cx, off);
        let now = cx.app.mood_now();
        self.how_strong(cx, off, now.as_ref());
        for note in &self.mood.notes {
            land::say(cx.ui, Level::Info, note);
        }
        if let Some(name) = cx.app.mood_giving() {
            land::say(cx.ui, Level::Info, &format!("{name} waits for the level you open next"));
        }
        self.mixed(cx, off, now.as_ref());
        self.what_the_mood_set(cx, now.as_ref());
        self.on_xbox(cx);
        self.my_moods(cx);
    }

    /// The foot of the tab, which stays in sight.
    pub(super) fn mood_foot(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let off = cx.app.mood_off();
        let keep = Button::new("sky-mood-keep", "Keep as my mood", "Keeps how this level looks beside the twelve, for every level. The level stays as it is").off(off.as_deref());
        let gives = cx.app.mood_giving().is_some();
        let give = if gives {
            Button::new("sky-mood-give", "Don't give it", "No level gets the mood that waits")
        } else {
            let none = cx.app.mood_now().is_none().then_some(PICK_FIRST);
            Button::new("sky-mood-give", "Give it to\u{2026}", "Pick a level: it opens with this mood, as strong as here. One Undo there takes it back").off(none)
        };
        match picks::foot(cx.ui, area, [keep, give]) {
            Some(0) => {
                let done = cx.app.mood_keep_own(None).map(|own| {
                    self.want = Some(Part::MyMoods);
                    self.mood.notes = vec![format!("{} is kept, beside the twelve. Name it under My moods", own.name)];
                });
                self.told(done);
            }
            Some(_) if gives => cx.app.mood_give_not(),
            Some(_) => {
                let done = cx.app.mood_give();
                if done.is_ok() {
                    mode::to_levels(cx);
                }
                self.told(done);
            }
            None => {}
        }
    }

    /// The person's own moods, to name and to take away.
    fn my_moods(&mut self, cx: &mut Cx<'_, '_>) {
        let own: Vec<[String; 2]> = cx.app.moods_own().iter().map(|own| [own.key.clone(), own.name.clone()]).collect();
        if own.is_empty() || !self.band(cx.ui, Part::MyMoods, "sky-mood-mine", "My moods", &own.len().to_string()) {
            return;
        }
        let tip = Tip::new("Name", "What its card is called, on every level");
        for [key, name] in own {
            let typed = self.mood.naming.as_ref().filter(|(of, _)| *of == key).map(|(_, typed)| typed.clone());
            let mut typed = typed.unwrap_or_else(|| name.clone());
            let id = format!("sky-mood-name-{key}");
            let did = picks::name_row(cx.ui, &id, tip, "Takes it off the cards. A level that has it keeps it", &mut typed);
            if did.gone {
                self.mood.naming = None;
                let done = cx.app.mood_remove(&key);
                self.told(done);
                continue;
            }
            if did.typed {
                self.mood.naming = Some((key.clone(), typed.clone()));
            }
            let Some(keep) = did.done else { continue };
            self.mood.naming = None;
            if keep && typed.trim() != name {
                let done = cx.app.mood_rename(&key, &typed);
                self.told(done);
            }
        }
    }

    fn mood_words(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) {
        let words = Words {
            id: "sky-mood",
            tip: Tip::new("Say the mood", "A mood, and an hour, a weather or a water with it: \u{201c}moody at dusk with a rough sea\u{201d}"),
            hint: "moody at dusk with a rough sea",
            does: "Gives the level what the words ask for",
            off,
            empty: "Say a mood first",
        };
        if words.show(cx.ui, &mut self.mood.words) {
            let done = cx.app.mood_words(&self.mood.words);
            let done = self.mood.did(done);
            self.told(done);
        }
    }

    /// The cards. The one under the pointer is in the level's picture until it
    /// leaves; a press gives it to the level.
    fn moods(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>) {
        let now = cx.app.mood_now();
        let all = all(cx.app.moods_own());
        // Each has a valley looked at under it: one a frame.
        let mut drawn = false;
        let mut pictures = Vec::new();
        for mood in &all {
            let made = self.mood.cards.has(mood.key(), &());
            pictures.push(if made || !drawn { self.mood.cards.show(cx, mood.key(), &(), |()| picture(mood)) } else { None });
            drawn |= !made;
        }
        if drawn {
            crate::perf::keep_drawing("pictures of the moods");
        }
        let ids: Vec<String> = all.iter().map(|mood| format!("sky-mood-{}", mood.key())).collect();
        let shares: Vec<String> = all
            .iter()
            .map(|mood| match now.as_ref().and_then(|ask| ask.mix.as_ref()) {
                Some((other, share)) if other.is(mood) => format!("{:.0}%", share * 100.0),
                _ => String::new(),
            })
            .collect();
        let cards: Vec<Card<'_>> = all
            .iter()
            .enumerate()
            .map(|(n, mood)| Card {
                id: &ids[n],
                tip: Tip::new(mood.name(), about_mood(mood)).note("The level's picture has it while you point at it. A press gives it to the level, and one Undo takes all of it back"),
                note: &shares[n],
                picture: pictures[n],
                icon: Icon::Sky,
                selected: now.as_ref().is_some_and(|ask| ask.mood.is(mood)),
                off,
            })
            .collect();
        let [pressed, over] = picks::cards(cx.ui, &cards, size::WEATHER_PICTURE);
        if off.is_some() {
            return;
        }
        if let Some(n) = over {
            cx.app.mood_show(&all[n]);
        }
        if let Some(n) = pressed {
            let ask = cx.app.mood_ask(all[n].clone());
            let done = cx.app.mood_set(ask);
            let done = self.mood.did(done);
            self.told(done);
        }
    }

    fn how_strong(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>, now: Option<&Ask>) {
        let ui = cx.ui;
        let off = off.or(now.is_none().then_some(PICK_FIRST));
        let mut strong = (now.map_or(USUAL, |ask| ask.strong) * 100.0).round();
        let tip = Tip::new("How strong", "How far the level goes from how it was to the whole mood");
        let mut moved = false;
        land::property(ui, "sky-mood-strong", tip, None, |w| {
            moved = Number::new("sky-mood-strong", tip, w).ends([1.0, 100.0]).step(0.5, 0).unit("%").off(off).show(ui, &mut strong);
        });
        if moved {
            let begin = self.mood.begins();
            let done = cx.app.mood_strong(strong / 100.0, begin);
            let done = self.mood.did(done);
            self.told(done);
        }
    }

    fn mixed(&mut self, cx: &mut Cx<'_, '_>, off: Option<&str>, now: Option<&Ask>) {
        let ui = cx.ui;
        let mix = now.and_then(|ask| ask.mix.clone());
        let note = mix.as_ref().map_or_else(String::new, |(mood, share)| format!("{:.0}% {}", share * 100.0, cx.app.mood_name(mood)));
        if !self.band(ui, Part::Mix, "sky-mood-mix", "Mix in another", &note) {
            return;
        }
        let off = off.or(now.is_none().then_some(PICK_FIRST));
        let all = all(cx.app.moods_own());
        let mut names = vec!["None"];
        names.extend(all.iter().map(Which::name));
        let on = mix.as_ref().and_then(|(mood, _)| all.iter().position(|m| m.is(mood))).map_or(0, |n| n + 1);
        // One that was taken off the cards is still in the level.
        let shown = mix.as_ref().map_or("None", |(mood, _)| mood.name());
        let shown = if on > 0 { names[on] } else { shown };
        let tip = Tip::new("Mood", "A second mood, blended into the one that is picked");
        let mut picked = None;
        land::property(ui, "sky-mood-other", tip, None, |w| picked = Combo::new("sky-mood-other", tip, shown, w).off(off).choose(ui, &names, on));
        if let Some(n) = picked.filter(|n| *n != on || (on == 0 && mix.is_some())) {
            let share = mix.as_ref().map_or(USUAL_SHARE, |(_, share)| *share);
            let other = n.checked_sub(1).map(|n| (all[n].clone(), share));
            let done = cx.app.mood_mix(other, true);
            let done = self.mood.did(done);
            self.told(done);
            return;
        }
        let Some((mood, share)) = mix else { return };
        let mut much = (share * 100.0).round();
        let tip = Tip::new("How much of it", "What of the two is the second one's. The clouds' kind, the sound and what cannot be blended come from the larger share");
        let mut moved = false;
        land::property(ui, "sky-mood-share", tip, None, |w| {
            moved = Number::new("sky-mood-share", tip, w).ends([0.0, 100.0]).step(0.5, 0).unit("%").off(off).show(ui, &mut much);
        });
        if moved {
            let begin = self.mood.begins();
            let done = cx.app.mood_mix(Some((mood, much / 100.0)), begin);
            let done = self.mood.did(done);
            self.told(done);
        }
    }

    /// Everything the mood set. Each can be locked, and the mood's own put back.
    fn what_the_mood_set(&mut self, cx: &mut Cx<'_, '_>, now: Option<&Ask>) {
        let ui = cx.ui;
        let title = now.map_or_else(|| "What it sets".to_owned(), |ask| format!("What {} set", cx.app.mood_name(&ask.mood)));
        let rows = cx.app.mood_rows();
        let note = match rows.iter().filter(|row| row.changed).count() {
            _ if now.is_none() => String::new(),
            0 => Row::ALL.len().to_string(),
            n => format!("{}, {n} changed", Row::ALL.len()),
        };
        if !self.band(ui, Part::MoodSet, "sky-mood-set-rows", &title, &note) {
            return;
        }
        if now.is_none() {
            land::say(ui, Level::Info, "Pick a mood above, and everything it sets is here for you to change");
            return;
        }
        for row in rows {
            let did = self.mood_row(cx, &row);
            if did.lock {
                let done = cx.app.mood_lock(row.row, !row.locked);
                self.told(done);
            }
            if did.back {
                let done = cx.app.mood_back(row.row);
                let done = self.mood.did(done);
                self.told(done);
            }
        }
        let mut off = false;
        land::acts(ui, |w| off = Button::new("sky-mood-none", "Take the mood off", "The level is as it was before any mood. What you changed by hand stays").width(w).show(ui));
        if off {
            let done = cx.app.mood_clear();
            let done = self.mood.did(done);
            self.told(done);
        }
    }

    fn mood_row(&mut self, cx: &mut Cx<'_, '_>, now: &RowNow) -> RowDid {
        let ui = cx.ui;
        let row = now.row;
        let id = format!("sky-mood-row-{}", row.key());
        let tip = Tip::new(row.label(), about(row));
        let shown = picks::Row { id: &id, tip, changed: now.changed, locked: now.locked, off: now.off };
        let mut wash = cx.app.mood_wash_now();
        let mut picture = cx.app.pairing.environment.draft.grade;
        let mut hue = [1.0; 3];
        let mut moved = false;
        let mut number = |value: &mut f32, ends: [f32; 2], unit: &'static str| {
            shown.show(ui, |w| moved = Number::new(&id, tip, w).ends(ends).step(0.5, 0).unit(unit).off(now.off).show(ui, value))
        };
        let percent = |ends: [f32; 2]| ends.map(|v| v * 100.0);
        let did = match row {
            Row::Temperature => number(&mut wash.warmth, [-100.0, 100.0], ""),
            Row::Brightness => {
                let mut much = wash.bright * 100.0;
                let did = number(&mut much, [5.0, 300.0], "%");
                wash.bright = much / 100.0;
                did
            }
            Row::Contrast => {
                let mut much = picture.contrast * 100.0;
                let did = number(&mut much, percent(grade::CONTRAST), "%");
                picture.contrast = much / 100.0;
                did
            }
            Row::Colour => {
                let mut much = picture.colour * 100.0;
                let did = number(&mut much, percent(grade::COLOUR), "%");
                picture.colour = much / 100.0;
                did
            }
            Row::Tint => shown.show(ui, |w| moved = swatch::colour_in(ui, &id, tip, &mut wash.tint, w, 2.0, now.off)),
            Row::Lamps if now.off.is_none() => {
                hue = cx.app.mood_lamps_now().unwrap_or(hue);
                let word = format!("{id}-word");
                shown.show(ui, |w| picks::halves(ui, w, |first, half| {
                    if first {
                        moved = swatch::colour_in(ui, &id, tip, &mut hue, half, 1.0, None);
                    } else {
                        Shown::new(&word, tip, &now.says, half).show(ui);
                    }
                }))
            }
            _ => shown.say(ui, &now.says),
        };
        if moved {
            let begin = self.mood.begins();
            let done = match row {
                Row::Contrast | Row::Colour => cx.app.mood_grade(picture, begin),
                Row::Lamps => cx.app.mood_lamps(hue, begin),
                _ => cx.app.mood_wash(wash, begin),
            };
            self.told(done);
        }
        did
    }

    /// What of a mood an original Xbox has when the level is exported.
    fn on_xbox(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let of = |how: Xbox| Row::ALL.into_iter().filter(|row| row.on_xbox() == how).map(Row::label).collect::<Vec<_>>();
        let all = Row::ALL.len();
        let note = format!("{} of {all} go across", all - of(Xbox::LeftOut).len());
        if !self.band(ui, Part::Xbox, "sky-mood-xbox", "Original Xbox", &note) {
            return;
        }
        for (id, name, how, does) in [
            ("sky-mood-xbox-same", "The same", Xbox::Same, "An original Xbox has these as they are here"),
            ("sky-mood-xbox-way", "Another way", Xbox::AnotherWay, "It has these in the light that is baked into the level, as clouds that stand, and as Halo 2's own flat sheets of rain and snow"),
            ("sky-mood-xbox-out", "Left out", Xbox::LeftOut, "It has nothing to draw or play these with"),
        ] {
            shown(ui, id, Tip::new(name, does), &of(how).join(", "));
        }
    }
}

/// The twelve, and those of one's own after them.
fn all(own: &[Own]) -> Vec<Which> {
    Mood::ALL.into_iter().map(Which::Of).chain(own.iter().cloned().map(Which::from)).collect()
}

fn about_mood(mood: &Which) -> &'static str {
    match mood {
        Which::Of(mood) => mood.about(),
        Which::Own(_) => "One you kept, as the level it is from looked",
    }
}

/// The mood over a small valley, lit by its own sun and sky.
fn picture(mood: &Which) -> Picture {
    let [width, height] = PICTURE;
    let (w, h) = (width as usize, height as usize);
    let rgba = level_mood::card(mood.clone(), w, h).unwrap_or_else(|_| vec![0; w * h * 4]);
    Picture { width, height, rgba }
}
