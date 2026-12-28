//! The Clouds tab (docs/apps/studio/clouds-editor.md): skies that are ready
//! made and the clouds' numbers, for either kind a level has: its own layer
//! with depth, or the clouds painted in its own sky (`app::clouds_home`). A
//! number the painted ones have none of is off and says why. What the pointer
//! is over shows in the level itself, and the World pane and the Skybox screen
//! both draw this.

mod dials;
mod pictures;

use dear_imgui_rs::Ui;
use native_render::own_light;
use sky_clouds::SkyClouds;
use timeline::host_clock::Instant;

use self::dials::{BANDS, Band, DENSITY, Dial, Line, OPACITY, Of, Tick, Tint, When};
use self::pictures::Pictures;
use crate::app::clouds::{self, CloudTag};
use crate::app::clouds_home::{self, Home};
use crate::app::clouds_render::Daylight;
use crate::app::clouds_style::{self, STYLES};
use crate::app::environment::{self as env, SunAt};
use crate::app::{App, clouds_hands, sky_pick};
use crate::fields::colour::STRONGEST;
use crate::play::engine::Lighting;
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Card, SMALL};
use crate::ui::kit::colour::{ColourField, Kept};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{over, text, tight};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// The hours that have a picture, with what each is called.
const HOURS: [(f32, &str); 8] =
    [(5.5, "Dawn"), (8.0, "Morning"), (11.0, "Late morning"), (14.0, "Afternoon"), (17.0, "Low sun"), (18.5, "Sunset"), (20.0, "Dusk"), (0.0, "Midnight")];

const NUMBERS: usize = dials::BANDS.len();
/// The two pictures and the hours, under the numbers.
const BESIDE: usize = NUMBERS;
const DAY: usize = NUMBERS + 1;
const ALL: usize = NUMBERS + 2;

/// What the clouds with depth are to have done to them.
enum Do {
    #[cfg(feature = "native")]
    Save,
    PutBack,
    Remove,
}

/// The clouds as they are, as they are saved, and the light on them.
struct Seen {
    home: Home,
    now: SkyClouds,
    saved: SkyClouds,
    light: Daylight,
    /// They stand in for the level's painted clouds.
    over: bool,
    /// Those say where they are.
    placed: bool,
    /// Why they are only shown.
    stays: Option<&'static str>,
}

pub(in crate::ui::screens) struct Volume {
    open: [bool; ALL],
    pictures: Pictures,
    /// The row whose drag goes on: only the first of its changes begins a step
    /// of Undo.
    dragged: Option<&'static str>,
    /// The clouds as they were when it began.
    before: Option<SkyClouds>,
    /// The number the pointer was over in the last frame.
    over: Option<&'static Dial>,
    /// Another layer is in the level's picture for a moment.
    looks: bool,
}

impl Default for Volume {
    fn default() -> Self {
        let mut open = [false; ALL];
        for band in open.iter_mut().take(3) {
            *band = true;
        }
        Self { open, pictures: Pictures::default(), dragged: None, before: None, over: None, looks: false }
    }
}

/// The sun at `hour`, or now, and the one the layer's colours were picked
/// under. Now has the light of the level's own sky, where it has one.
fn daylight(app: &mut App, hour: Option<f32>, layer: &SkyClouds) -> Daylight {
    if let Some(sky) = app.level_sky() {
        let own = if hour.is_none() { own_light::now() } else { None };
        return Daylight { to_sun: sky.day.sun(hour.unwrap_or_else(|| super::hour(app))), authored: sky.day.sun(12.0), own };
    }
    let Some((tag, _)) = env::tag_sun(app) else {
        let sun = layer.fallback_sun();
        return Daylight { to_sun: sun, authored: sun, own: None };
    };
    let to_sun = match hour {
        Some(hour) => env::sun_dir(&env::world(app), tag, SunAt::Hour(hour)),
        None => sky_pick::lights(app, Instant::now()).map_or(tag, |lights| lights.sun),
    };
    Daylight { to_sun, authored: tag, own: None }
}

/// Which of [`HOURS`] it is.
fn hour_of(now: f32) -> Option<usize> {
    HOURS.iter().position(|(hour, _)| {
        let apart = (now - hour).rem_euclid(24.0);
        apart.min(24.0 - apart) < 0.26
    })
}

/// A deck with the same number of columns on each line, including its last.
fn grid<const COLUMNS: usize>(ui: &Ui, cards: usize, height: f32, mut draw: impl FnMut(usize, Area)) {
    let gap = space::icon();
    let pad = Pad { bottom: space::edge(), ..Pad::sides(space::edge(), gap) };
    layout::column(ui, |column| column.inset(pad, |column| {
        column.gap(gap);
        for line in 0..cards.div_ceil(COLUMNS) {
            column.put(|width| {
                layout::across(ui, [width, height], &[Len::REST; COLUMNS], gap, |n, cell| {
                    let card = line * COLUMNS + n;
                    if card < cards {
                        draw(card, cell);
                    }
                });
            });
        }
    }));
}

impl Volume {
    fn begins(&mut self, id: &'static str, now: &SkyClouds) -> bool {
        let begins = self.dragged.replace(id) != Some(id);
        if begins {
            self.before = Some(*now);
        }
        begins
    }

    fn settle(&mut self, held: bool) {
        if !held {
            self.dragged = None;
            self.before = None;
        }
    }

    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>) -> Result<(), String> {
        let ui = cx.ui;
        self.settle(ui.is_any_item_active());
        self.pictures.begin();
        let home = match clouds_home::home(cx.app) {
            Ok(home) => home,
            Err(why) => {
                land::say(ui, Level::Info, &why);
                return Ok(());
            }
        };
        let tag = if let Home::Tag(tag) = &home { Some((**tag).clone()) } else { None };
        if let Some(why) = tag.as_ref().and_then(|tag| tag.problem.as_deref()) {
            land::say(ui, Level::Warning, why);
        }
        let Some(now) = home.now(cx.app) else { return self.none(cx, home, tag.as_ref()) };
        let mut done = Ok(());
        let light = daylight(cx.app, None, &now);
        let seen = match &tag {
            Some(tag) => {
                super::shared(cx, tag.shared_with().as_deref());
                if let Some(why) = tag.stays() {
                    land::say(ui, Level::Info, why);
                }
                done = notices(cx, &now, tag);
                let saved = tag.saved.or(tag.built).unwrap_or(now);
                Seen { home, now, saved, light, over: tag.over_painted(), placed: tag.painting_places(&now), stays: tag.stays() }
            }
            // They are kept with the sky as they change, so they are as they
            // were saved.
            None => Seen { home, now, saved: now, light, over: false, placed: false, stays: None },
        };
        let previous = self.over.take();
        let mut look = self.ready(cx, &seen, &mut done);
        for (n, band) in BANDS.iter().enumerate() {
            let changed = band.lines.iter().filter(|line| line.changed(&seen)).count();
            let note = if changed == 0 { String::new() } else { format!("{changed} changed") };
            if self.band(ui, n, band.id, band.name, &note) {
                self.lines(cx, band, &seen, &mut done);
            }
        }
        // The pictures are of clouds with depth, which these are not.
        if tag.is_some() {
            if self.band(ui, BESIDE, "clouds-beside", "Before and after", "") {
                let over = std::mem::replace(&mut self.over, previous);
                look = look.or(self.beside(cx, &seen));
                self.over = over;
            }
            if self.band(ui, DAY, "clouds-day", "Hour by hour", &env::clock(super::hour(cx.app))) {
                self.day(cx, &seen, &mut done);
            }
        }
        self.looked(cx.app, look);
        let Some(tag) = tag.filter(|_| seen.stays.is_none()) else { return done };
        let kept = keep(cx, &tag);
        done.and(kept)
    }

    /// Has the level show `look` in place of its own layer with depth, for as
    /// long as it is asked for.
    fn looked(&mut self, app: &mut App, look: Option<SkyClouds>) {
        match look {
            Some(layer) => clouds::show_now(app, layer),
            None if self.looks => clouds::show_over(app),
            None => {}
        }
        self.looks = look.is_some();
    }

    /// A level with no clouds: a press on a card gives it those.
    fn none(&mut self, cx: &mut Cx<'_, '_>, home: Home, tag: Option<&CloudTag>) -> Result<(), String> {
        let ui = cx.ui;
        if tag.is_some_and(CloudTag::waits_for_a_build) {
            land::say(ui, Level::Info, "The clouds are in the level the next time it is built");
            return Ok(());
        }
        land::say(ui, Level::Info, "This level has no clouds of its own yet. Pick a kind to give it some");
        // Nothing is written over a file that did not read.
        let stays = tag.and_then(|tag| tag.problem.as_ref()).map(|_| "The clouds kept for this level cannot be read");
        let now = SkyClouds { coverage: 0.0, ..SkyClouds::default() };
        let light = daylight(cx.app, None, &now);
        let seen = Seen { home, now, saved: now, light, over: false, placed: false, stays };
        let mut done = Ok(());
        let look = self.ready(cx, &seen, &mut done);
        self.looked(cx.app, look);
        done
    }

    fn band(&mut self, ui: &Ui, n: usize, id: &str, words: &str, note: &str) -> bool {
        form::band(ui, id, words, note, &mut self.open[n]);
        self.open[n]
    }

    /// The two pictures: as they were and as they are; with the pointer on a
    /// number, the least and the most of it. The first one, held, answers
    /// what the level shows meanwhile.
    fn beside(&mut self, cx: &mut Cx<'_, '_>, seen: &Seen) -> Option<SkyClouds> {
        let ui = cx.ui;
        let now = ("Now".to_owned(), seen.now);
        let two = match (self.before, self.over) {
            (Some(before), _) => [("Before".to_owned(), before), now],
            (None, Some(dial)) => dial.ends.map(|end| (format!("{}: {}", dial.name, dial.says(end)), dial.at(&seen.now, end))),
            (None, None) => [(clouds::WAS.to_owned(), seen.saved), now],
        };
        let mut look = None;
        let gap = space::icon();
        layout::column(ui, |column| column.inset(Pad::sides(space::edge(), gap), |column| {
            column.put(|width| {
                let cells = [Len::REST; 2];
                let [picture_w, picture_h] = size::SKY_PICTURE;
                let card_w = layout::solve(&cells, width, gap)[0].1;
                let tall = (card_w * picture_h / picture_w).round().max(1.0);
                let caption = size::row();
                layout::across(ui, [width, tall + caption], &cells, gap, |n, cell| {
                    let (name, layer) = &two[n];
                    let parts = cell.rows(&[Len::Is(tall), Len::Is(caption)], 0.0);
                    parts[0].draw(ui, |photo| {
                        let card = self.preview(cx, n, name, layer, seen.light);
                        if card.plain(ui, photo.size()).held && n == 0 {
                            look = Some(*layer);
                        }
                    });
                    let ([x, y], _) = parts[1].corners();
                    let _small = crate::ui::kit::words::push_caption(ui);
                    text(ui, &theme::paint(), x, y, parts[1].height(), parts[1].width(), t::DIM, name);
                });
            });
        }));
        look
    }

    fn preview<'a>(&mut self, cx: &mut Cx<'_, '_>, n: usize, name: &'a str, layer: &SkyClouds, light: Daylight) -> Card<'a> {
        let (id, does) = if n == 0 {
            ("clouds-was", "Hold it to see these in the level")
        } else {
            ("clouds-is", "The clouds from the ground, in the light they have now")
        };
        let picture = self.pictures.show(cx.gpu, id, layer, light, true);
        Card { id, tip: Tip::new(name, does), note: "", picture, icon: Icon::Volume, selected: false, off: None }
    }

    /// The skies to start from. The one under the pointer is in the level
    /// until it leaves.
    fn ready(&mut self, cx: &mut Cx<'_, '_>, seen: &Seen, done: &mut Result<(), String>) -> Option<SkyClouds> {
        let ui = cx.ui;
        let on = seen.home.style(cx.app).map(|style| style.name);
        let flat = seen.home.is_flat();
        // A painted layer is as many times smaller as it is nearer: its cards
        // are of the clouds a build makes of it.
        let base = if flat { SkyClouds::default() } else { seen.now };
        let (mut look, mut pressed) = (None, None);
        grid::<3>(ui, STYLES.len(), Card::swatch_height(size::SKY_PICTURE[1]), |n, cell| {
            let style = &STYLES[n];
            let layer = clouds_style::styled(&base, style);
            let id = format!("clouds-ready-{}", style.name);
            let picture = self.pictures.show(cx.gpu, &id, &layer, seen.light, false);
            let card = Card {
                id: &id,
                tip: Tip::new(style.label, style.about).note(style.looks),
                note: style.looks,
                picture,
                icon: Icon::Volume,
                selected: on == Some(style.name),
                off: seen.stays,
            };
            let hit = card.swatch(ui, [cell.width(), size::SKY_PICTURE[1]]);
            if hit.hovered && seen.stays.is_none() {
                if flat {
                    seen.home.show(cx.app, style);
                } else {
                    look = Some(layer);
                }
            }
            if hit.clicked {
                pressed = Some(style);
            }
        });
        if let Some(style) = pressed {
            *done = seen.home.wear(cx.app, style);
        }
        look
    }

    /// The clouds over the day, and the way to each of its hours.
    fn day(&mut self, cx: &mut Cx<'_, '_>, seen: &Seen, done: &mut Result<(), String>) {
        let ui = cx.ui;
        let off = super::held(cx.app);
        let on = hour_of(super::hour(cx.app));
        let mut go = None;
        let layer = seen.now;
        grid::<4>(ui, HOURS.len(), SMALL[1], |n, cell| {
            let (hour, name) = HOURS[n];
            let light = daylight(cx.app, Some(hour), &layer);
            let (id, clock) = (format!("clouds-hour-{n}"), env::clock(hour));
            let picture = self.pictures.show(cx.gpu, &id, &layer, light, false);
            let card =
                Card { id: &id, tip: Tip::new(&clock, "The level goes to this hour"), note: name, picture, icon: Icon::Clock, selected: on == Some(n), off };
            if card.small(ui, cell.width(), "").clicked {
                go = Some(hour);
            }
        });
        if let Some(hour) = go {
            *done = env::set_hour(cx.app, hour).map(drop);
        }
    }

    fn lines(&mut self, cx: &mut Cx<'_, '_>, band: &'static Band, seen: &Seen, done: &mut Result<(), String>) {
        for line in band.lines {
            let _off = crate::ui::kit::touch::disabled::off(cx.ui, line.off(seen));
            let result = match line {
                Line::Dial(dial) if dial.there(&seen.now) => self.dial(cx, dial, seen),
                Line::Tint(tint) => self.tint(cx, tint, seen),
                Line::Tick(tick) if seen.over => tick.show(cx, seen),
                Line::Dial(_) | Line::Tick(_) => Ok(()),
            };
            if result.is_err() {
                *done = result;
            }
        }
    }

    fn dial(&mut self, cx: &mut Cx<'_, '_>, dial: &'static Dial, seen: &Seen) -> Result<(), String> {
        let ui = cx.ui;
        let mut shown = dial.read(&seen.now);
        let was = dial.changed(seen).then(|| dial.says(dial.read(&seen.saved)));
        let tip = Tip::new(dial.name, dial.does);
        // One that is out of the ends already can stay there.
        let ends = dial.ends_of(seen.home.is_flat());
        let ends = [ends[0].min(shown), ends[1].max(shown)];
        let off = dial.why_off(seen);
        let mut moved = false;
        let back = tight(ui, || ui.group(|| {
            land::property(ui, dial.id, tip, was.as_deref(), |w| {
                moved = Number::new(dial.id, tip, w).step(0.0, dial.places()).ends(ends).unit(dial.unit).off(off).show(ui, &mut shown);
            })
        }));
        if off.is_none() && over(ui, ui.item_rect_min(), ui.item_rect_max()) {
            self.over = Some(dial);
        }
        if back {
            return put_back(cx.app, dial, seen);
        }
        if !moved {
            return Ok(());
        }
        let begins = self.begins(dial.id, &seen.now);
        // A painted cloud has one size for all its parts.
        let sets: Vec<_> = dial.sets(&seen.now, shown).into_iter().filter(|(field, _)| seen.home.off(field).is_none()).map(|(field, v)| (field, Some(v))).collect();
        seen.home.set(cx.app, &sets, &format!("clouds {}", dial.name), begins)
    }

    fn tint(&mut self, cx: &mut Cx<'_, '_>, tint: &'static Tint, seen: &Seen) -> Result<(), String> {
        let ui = cx.ui;
        let mut rgb = tint.read(&seen.now);
        let was = (rgb != tint.read(&seen.saved)).then_some(clouds::WAS_ONE);
        let tip = Tip::new(tint.name, tint.does);
        let (kept, most) = if tint.light { (Kept::Light, STRONGEST) } else { (Kept::Screen, 1.0) };
        let most = rgb.into_iter().fold(most, f32::max);
        let mut moved = false;
        let back = land::property(ui, tint.id, tip, was, |w| moved = ColourField::new(tint.id, tip, w, kept).strong(most).show(ui, &mut rgb).changed);
        let sets: Vec<_> = tint.fields.iter().zip(rgb).map(|(field, v)| (*field, (!back).then_some(v))).collect();
        if !back && !moved {
            return Ok(());
        }
        let begins = back || self.begins(tint.id, &seen.now);
        seen.home.set(cx.app, &sets, &format!("clouds {}", tint.name), begins)
    }
}

fn put_back(app: &mut App, dial: &Dial, seen: &Seen) -> Result<(), String> {
    if dial.of == Of::Cover {
        return seen.home.set(app, &[(clouds::COVERAGE, None)], "clouds Cover", true);
    }
    // How solid they are is saved in the one or the other.
    let fields = if matches!(dial.id, DENSITY | OPACITY) { &["density", "opacity"][..] } else { dial.fields() };
    let sets: Vec<_> = fields.iter().map(|field| (*field, seen.saved.field(field))).collect();
    seen.home.set(app, &sets, &format!("clouds {}", dial.name), true)
}

impl Dial {
    fn changed(&self, seen: &Seen) -> bool {
        self.fields().iter().any(|field| seen.now.field(field) != seen.saved.field(field)) && self.read(&seen.now) != self.read(&seen.saved)
    }

    /// Why it does nothing now, with the painted sky saying where they are
    /// (`placed`) or not.
    fn off(&self, placed: bool) -> Option<&'static str> {
        (placed && self.when == When::Own).then_some(clouds_hands::PAINTED)
    }

    /// The same, for the clouds that are seen: painted ones have none of some
    /// numbers.
    fn why_off(&self, seen: &Seen) -> Option<&'static str> {
        let mut lacks = self.fields().iter().map(|field| seen.home.off(field));
        let none = if lacks.clone().all(|why| why.is_some()) { lacks.next().flatten() } else { None };
        seen.stays.or_else(|| self.off(seen.placed)).or(none)
    }
}

impl Tick {
    fn read(&self, layer: &SkyClouds) -> bool {
        layer.field(self.field) == Some(1.0)
    }

    fn show(&self, cx: &mut Cx<'_, '_>, seen: &Seen) -> Result<(), String> {
        let mut on = self.read(&seen.now);
        if !land::tick(cx.ui, self.id, self.name, self.words, self.does, &mut on) {
            return Ok(());
        }
        let to = if on { 1.0 } else { 0.0 };
        seen.home.set(cx.app, &[(self.field, Some(to))], &format!("clouds {}", self.name), true)
    }
}

impl Tint {
    fn read(&self, layer: &SkyClouds) -> [f32; 3] {
        self.fields.map(|field| layer.field(field).unwrap_or(0.0))
    }
}

impl Line {
    /// Why the whole row is off.
    fn off(&self, seen: &Seen) -> Option<&'static str> {
        match self {
            // A number says it itself.
            Line::Dial(_) => seen.stays,
            Line::Tint(tint) => seen.stays.or_else(|| seen.home.off(tint.fields[0])),
            Line::Tick(tick) => seen.stays.or_else(|| seen.home.off(tick.field)),
        }
    }

    fn changed(&self, seen: &Seen) -> bool {
        match self {
            Line::Dial(dial) => dial.there(&seen.now) && dial.changed(seen),
            Line::Tint(tint) => tint.read(&seen.now) != tint.read(&seen.saved),
            Line::Tick(tick) => tick.read(&seen.now) != tick.read(&seen.saved),
        }
    }
}

/// Why what is changed here is not seen in the level, each with its way out.
fn notices(cx: &mut Cx<'_, '_>, now: &SkyClouds, tag: &CloudTag) -> Result<(), String> {
    let ui = cx.ui;
    let ask = |id: &str, name: &str, does: &str| {
        let mut hit = false;
        land::acts(ui, |w| hit = Button::new(id, name, does).width(w).show(ui));
        hit
    };
    if cx.app.pairing.engine.lighting_shown() == Lighting::Retail {
        land::say(ui, Level::Info, "The game draws these with its lighting at Evolve. At Retail the sky is as it was painted");
    }
    if own_light::now().is_some() {
        land::say(ui, Level::Info, "The level's own sky lights these. Its sun or moon goes over Sunlit side, Sunlight and Shade");
    }
    if clouds::hidden(cx.app) {
        land::say(ui, Level::Info, "They are hidden here. The level keeps them");
        if ask("clouds-unhide", "Show them", "Puts them back in the pictures") {
            clouds::set_hidden(cx.app, false);
        }
    }
    let over = clouds::overrides(cx.app).len();
    if over > 0 {
        land::say(ui, Level::Warning, &format!("{over} of their numbers are set over what the level keeps"));
        if ask("clouds-let-go", "Let go of them", "The clouds are as the level keeps them again") {
            clouds::clear_overrides(cx.app);
        }
    }
    if tag.painting_places(now) {
        land::say(
            ui,
            Level::Info,
            "These are the level's painted clouds with depth: where they are and their colours come from the painting. The pictures here have a plain sky, so they are not in the same places",
        );
        let does = "They go by their own cover and size, and you can drag them in the sky. The painted ones stay out";
        if tag.stays().is_none() && ask("clouds-own-shape", "Give them their own shape", does) {
            return clouds::set_fields(cx.app, &[("own_place", Some(1.0))], "clouds with their own shape", true).map(drop);
        }
    }
    Ok(())
}

/// Under the numbers: put them back, take them out. They are written as they
/// change, so there is nothing to save.
#[cfg(not(feature = "native"))]
fn keep(cx: &mut Cx<'_, '_>, tag: &CloudTag) -> Result<(), String> {
    let ui = cx.ui;
    let home = cx.app.package_name(&cx.app.patch_package(None));
    let kept = format!("This browser keeps them as they change, in {home}. Build in the Skybox makes the level with them, for you to download");
    land::say(ui, Level::Info, &kept);
    let same = tag.saved == clouds::now(cx.app, tag);
    let mut what = None;
    land::acts(ui, |w| {
        layout::across(ui, [w, size::button()], &[Len::REST; 2], space::word(), |n, cell| {
            let (button, action) = if n == 0 {
                let off = same.then_some("They are as they were");
                (Button::new("clouds-back", "Put back", "All of them as they were when the level opened, or as they were added").off(off), Do::PutBack)
            } else {
                let does = "Takes them out of the level. Adding clouds brings the same ones back";
                (Button::new("clouds-remove", "Remove", does), Do::Remove)
            };
            if button.width(cell.width()).show(ui) {
                what = Some(action);
            }
        });
    });
    match (what, tag.saved) {
        (Some(Do::PutBack), Some(were)) => clouds::set_layer(cx.app, were, "clouds as they were").map(drop),
        (Some(Do::Remove), _) => clouds::remove(cx.app).map(|said| cx.app.info(said)),
        _ => Ok(()),
    }
}

/// Under the numbers: save them, put them back, take them out.
#[cfg(feature = "native")]
fn keep(cx: &mut Cx<'_, '_>, tag: &CloudTag) -> Result<(), String> {
    let ui = cx.ui;
    let pending = clouds::pending(cx.app);
    let plan = clouds::plan_remove(cx.app).err();
    let does = match &pending {
        Ok((file, fields)) => format!("Writes {} into {}", fields.join(", "), file.display()),
        Err(_) => "Keeps the clouds for this level".to_owned(),
    };
    let mut what = None;
    land::acts(ui, |w| {
        layout::across(ui, [w, size::button()], &[Len::REST; 3], space::icon(), |n, cell| {
            let off = pending.as_ref().err().map(String::as_str);
            let (button, action) = match n {
                0 => (Button::new("clouds-save", "Save", &does).tone(crate::ui::kit::button::Tone::Primary).off(off), Do::Save),
                1 => (Button::new("clouds-back", "Put back", "All of them as they were last saved").off(off), Do::PutBack),
                _ => {
                    let does = "Takes them out of the level. Adding clouds brings the same ones back";
                    (Button::new("clouds-remove", "Remove", does).off(plan.as_deref()), Do::Remove)
                }
            };
            if button.width(cell.width()).show(ui) {
                what = Some(action);
            }
        });
    });
    match (what, tag.saved) {
        (Some(Do::Save), _) => clouds::save(cx.app).map(|said| cx.app.info(said)),
        (Some(Do::PutBack), Some(saved)) => clouds::set_layer(cx.app, saved, "clouds as saved").map(drop),
        (Some(Do::Remove), _) => clouds::remove(cx.app).map(|said| cx.app.info(said)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_one_step_and_keeps_what_was_before_it() {
        let (mut volume, layer) = (Volume::default(), SkyClouds::default());
        assert!(volume.begins("clouds-cover", &layer));
        volume.settle(true);
        assert!(!volume.begins("clouds-cover", &SkyClouds { coverage: 0.9, ..layer }), "the same drag");
        assert_eq!(volume.before, Some(layer));
        volume.settle(false);
        assert_eq!(volume.before, None);
        assert!(volume.begins("clouds-cover", &layer), "the next drag of it");
    }

    #[test]
    fn the_hours_are_known_round_midnight() {
        assert_eq!(hour_of(0.1), Some(7));
        assert_eq!(hour_of(23.9), Some(7));
        assert_eq!(hour_of(11.2), Some(2));
        assert_eq!(hour_of(12.5), None);
    }

    #[test]
    fn painted_clouds_say_why_a_number_is_not_theirs() {
        let layer = SkyClouds::default();
        let light = Daylight { to_sun: [0.0, 0.0, 1.0], authored: [0.0, 0.0, 1.0], own: None };
        let seen = Seen { home: Home::Sky("clouds".into()), now: layer, saved: layer, light, over: false, placed: false, stays: None };
        let mut can = Vec::new();
        for line in BANDS.iter().flat_map(|band| band.lines) {
            let (id, off) = match line {
                Line::Dial(dial) => (dial.id, dial.why_off(&seen)),
                Line::Tint(tint) => (tint.id, line.off(&seen)),
                Line::Tick(tick) => (tick.id, line.off(&seen)),
            };
            if off.is_none() {
                can.push(id);
            }
        }
        can.sort_unstable();
        assert_eq!(
            can,
            ["clouds-broken", "clouds-cover", "clouds-height", "clouds-size", "clouds-speed", "clouds-stretch", "clouds-sun", "clouds-sun-colour", "clouds-towards", "clouds-wisps"]
        );
    }

    #[test]
    fn each_band_has_its_own_fold() {
        assert_eq!(ALL, BANDS.len() + 2);
        assert_ne!(BESIDE, DAY);
    }

    #[test]
    fn a_number_that_does_nothing_says_why() {
        let off = |id: &str, placed: bool| {
            let line = BANDS.iter().flat_map(|band| band.lines).find_map(|line| match line {
                Line::Dial(dial) if dial.id == id => Some(dial.off(placed)),
                _ => None,
            });
            line.expect("it is a row").is_some()
        };
        assert_eq!((off(dials::COVER, false), off(dials::COVER, true)), (false, true));
        assert!(!off("clouds-height", true), "their height is theirs whoever places them");
    }
}
