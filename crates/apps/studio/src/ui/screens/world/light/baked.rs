//! The light that is baked into the level (docs/apps/studio/light-lens.md,
//! "Bake"): what is out of date, one area or all of them baked again, how far
//! it is, and what every bake of the level goes by.

use crate::app::light_bake::{self, BakeStatus, Bsps, Landing, Reload, TIERS};
use crate::app::light_queue::{DEFAULT_MEMORY, Plan};
use crate::app::light_recipe::{RecipeEdit, SHADE_DENSITIES};
use crate::app::lighting::Bake;
use crate::app::lightmaps_view::age;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::Card;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::{land, swatch};
use crate::ui::shell::Cx;

const HOW_WELL: [&str; 3] = ["Fast, to look at", "As the level is played", "The best there is"];

#[derive(Default)]
pub(super) struct Baked {
    /// The area whose card was pressed; the picked light's, with none.
    area: Option<u16>,
}

/// An area as a person counts them.
fn area_words(bsp: u16) -> String {
    format!("Area {}", bsp + 1)
}

/// The last bake of the level, in a line.
fn result(status: &BakeStatus, landing: &Landing) -> (Level, String) {
    match (status.state.as_str(), &status.error) {
        ("success", _) => {
            let end = match landing {
                Landing::Applied => "The game shows it".to_owned(),
                Landing::Waiting => "The game shows it in a moment".to_owned(),
                Landing::Skipped(why) => format!("The game does not show it: {why}"),
                Landing::Written => "The next game that loads the level shows it".to_owned(),
            };
            (Level::Done, format!("Baked in {:.0} s. {end}", status.seconds))
        }
        ("stopped", _) => (Level::Info, "The last bake was stopped".to_owned()),
        (_, Some(why)) => (Level::Error, format!("The last bake failed: {why}")),
        _ => (Level::Error, "The last bake failed. Jobs has what it said".to_owned()),
    }
}

impl Baked {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(map) = cx.app.light_bake_map(None) else {
            land::say(ui, Level::Info, "The light of a level is baked once it has a name");
            return;
        };
        if let Err(why) = cx.app.light_bake_verdict(&map) {
            land::say(ui, Level::Info, &why);
            return;
        }
        if asked(cx) {
            return;
        }
        // The bake that goes on by itself as the level is worked on.
        if let Some(words) = cx.app.light_bake_words(crate::app::light_bake_auto::now_ms()) {
            land::say(ui, Level::Info, &words);
        }
        if let Some(why) = cx.app.lightmaps_stale() {
            land::say(ui, Level::Warning, why);
        }
        self.areas(cx, &map);
        let running = cx.app.light_bake_active();
        match &running {
            Some((other, status)) => going(cx, &map, other, status),
            None => {
                self.bake(cx, &map);
                last(cx, &map);
            }
        }
        if let Some(note) = cx.app.light_bake.note.clone() {
            land::say(ui, Level::Warning, &note);
        }
        recipe(cx, &map);
    }

    /// The area Bake this area is of: the pressed card's, else the picked
    /// light's, else the first.
    fn of(&self, cx: &Cx<'_, '_>) -> u16 {
        self.area.or_else(|| cx.app.light_picked().and_then(|r| r.bsp)).unwrap_or(0)
    }

    /// A card for each area there is a bake of, with its light laid flat.
    fn areas(&mut self, cx: &mut Cx<'_, '_>, map: &str) {
        let ui = cx.ui;
        let disk = cx.app.lightmaps_on_disk(map);
        if disk.is_empty() {
            land::say(ui, Level::Info, "None of the level's light is baked yet");
            return;
        }
        let on = self.of(cx);
        let now = crate::app::films::now_ms();
        let mut shown = Vec::new();
        for b in &disk {
            let picture = cx.app.lightmaps_view.thumb(&b.bundle);
            let key = format!("lightmaps/{}", b.bundle.display());
            let picture = picture.and_then(|p| cx.studio.map_list.picture(cx.gpu, &key, &p));
            let when = b.baked_ms.map_or_else(String::new, |ms| age(ms, now));
            let does = format!("Baked {when}, {:.1} MB. Press it for Bake this area to be of it", b.bytes as f64 / 1_048_576.0);
            shown.push((area_words(b.bsp), format!("light-area-{}", b.bsp), does, picture));
        }
        let cards: Vec<Card<'_>> = shown
            .iter()
            .zip(&disk)
            .map(|((name, id, does, picture), b)| Card {
                id,
                tip: Tip::new(name, does),
                note: "",
                picture: *picture,
                icon: Icon::Light,
                selected: b.bsp == on,
                off: None,
            })
            .collect();
        if let Some(n) = swatch::cards(ui, &cards) {
            self.area = Some(disk[n].bsp);
        }
    }

    fn bake(&self, cx: &mut Cx<'_, '_>, map: &str) {
        let ui = cx.ui;
        let tier = cx.app.light_bake.pick_tier.min(TIERS.len() - 1);
        let tip = Tip::new("How well", "A better bake takes longer: Fast and As played are about 6 seconds an area");
        if let Some(n) = land::one_of(ui, "light-tier", tip, &HOW_WELL, tier) {
            cx.app.light_bake.pick_tier = n;
        }
        let area = self.of(cx);
        let moving = self.area.is_none() && cx.app.light_picked().is_some_and(|r| r.bake == Some(Bake::Dynamic));
        let off = cx.app.light_bake.queue.active().then_some("Other levels are being baked: wait for them, or stop them in Jobs");
        let mut ask = None;
        land::acts(ui, |w| {
            let half = land::half(w);
            let does = format!("Bakes the light of {} again", area_words(area).to_lowercase());
            let none = moving.then_some("The picked light lights moving things alone: there is nothing of it to bake");
            if Button::new("light-bake-area", "Bake this area", &does).width(half).off(off.or(none)).show(ui) {
                ask = Some(Bsps::One(area));
            }
            ui.same_line_with_spacing(0.0, space::WORD);
            if Button::new("light-bake-all", "Bake the level", "Bakes the light of every area again").width(half).off(off).show(ui) {
                ask = Some(Bsps::All);
            }
        });
        if let Some(bsps) = ask {
            let plan = Plan { maps: vec![map.to_owned()], bsps, tier: TIERS[tier].into(), memory: DEFAULT_MEMORY.into(), skip_up_to_date: false };
            cx.app.light_bake.note = cx.app.light_queue_start(plan).err();
        }
    }
}

/// The page that bakes more levels than this one, which any level leads to.
pub(super) fn several(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let does = "Opens the page that bakes one level after another, and shows how far they are";
    let mut open = false;
    land::acts(ui, |w| open = Button::new("light-bake-several", "Bake several levels", does).width(w).show(ui));
    if open {
        cx.app.light_bake.dialog.open = true;
    }
}

/// A bake that was asked for elsewhere and waits for a yes. Whether one does.
fn asked(cx: &mut Cx<'_, '_>) -> bool {
    let ui = cx.ui;
    let Some(ask) = cx.app.light_bake.confirm.clone() else { return false };
    land::say(ui, Level::Info, &ask.question());
    let mut go = None;
    land::acts(ui, |w| {
        let half = land::half(w);
        if Button::new("light-bake-yes", "Bake", "Bakes the lighting now").tone(Tone::Primary).width(half).show(ui) {
            go = Some(true);
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        if Button::new("light-bake-no", "Not now", "Leaves the lighting as it is").width(half).show(ui) {
            go = Some(false);
        }
    });
    if let Some(go) = go {
        cx.app.light_bake.note = cx.app.light_bake_confirm(go).err();
    }
    true
}

/// The bake that runs, which may be another level's.
fn going(cx: &mut Cx<'_, '_>, map: &str, other: &str, status: &BakeStatus) {
    let ui = cx.ui;
    let own = light_bake::same_map(map, other);
    let words = if own { status.progress() } else { format!("{other} is being baked first. {}", status.progress()) };
    land::say(ui, Level::Info, &words);
    let done = cx.app.light_bake.run(status.job).map(|r| status.percent(&r.ask)).filter(|p| *p > 0);
    land::progress(ui, done.map(|p| p as f32 / 100.0));
    let mut stop = false;
    land::acts(ui, |w| stop = Button::new("light-bake-stop", "Stop", "Stops the bake. What was baked before stays").width(land::half(w)).show(ui));
    if stop {
        cx.app.light_bake.note = cx.app.light_bake_cancel(status.job).err();
    }
}

fn last(cx: &mut Cx<'_, '_>, map: &str) {
    let Some(job) = cx.app.light_bake.run_for(map).map(|r| r.job) else { return };
    let Ok(status) = cx.app.light_bake_status(job) else { return };
    let landing = cx.app.light_bake.landing(job).unwrap_or(Landing::Written);
    let (level, words) = result(&status, &landing);
    land::say(cx.ui, level, &words);
    let newest = cx.app.light_bake.last().is_some_and(|r| r.job == job);
    if let (Reload::Refused(why), true, false) = (&cx.app.light_bake.reload, newest, matches!(landing, Landing::Skipped(_))) {
        land::say(cx.ui, Level::Warning, &format!("The game does not show it: {why}"));
    }
}

/// What every bake of the level goes by. It is a file of its package: it is
/// written with Save, not as it is dragged.
fn recipe(cx: &mut Cx<'_, '_>, map: &str) {
    let ui = cx.ui;
    let held = cx.app.light_bake.recipe.take().filter(|r| !matches!(r, Ok(e) if e.file.map != map));
    let held = held.unwrap_or_else(|| cx.app.light_recipe_read(map));
    let next = match held {
        Ok(edit) => recipe_numbers(cx, edit),
        Err(why) => {
            land::say(ui, Level::Error, &why);
            let mut again = false;
            land::acts(ui, |w| again = Button::new("light-recipe-again", "Read it again", "Reads what the bake goes by from the package").width(land::half(w)).show(ui));
            if again { cx.app.light_recipe_read(map) } else { Err(why) }
        }
    };
    cx.app.light_bake.recipe = Some(next);
}

fn recipe_numbers(cx: &mut Cx<'_, '_>, mut edit: RecipeEdit) -> Result<RecipeEdit, String> {
    let ui = cx.ui;
    let was = edit.file.values();
    let v = &mut edit.values;
    let tip = Tip::new("Sun's size", "How wide the sun is. A wider one softens the shadows of what is far off");
    land::number(ui, "light-sun-size", tip, was.sun_radius_deg, &mut v.sun_radius_deg, |n| n.ends([0.05, 10.0]).step(0.01, 2).unit("\u{b0}"));
    let tip = Tip::new("Sky's light", "How much of the sky's light the level gets");
    land::number(ui, "light-sky-gain", tip, was.sky_gain, &mut v.sky_gain, |n| n.ends([0.0, 4.0]).step(0.01, 2).unit("\u{d7}"));
    let words = SHADE_DENSITIES.map(|d| format!("{d}\u{d7}"));
    let words = words.each_ref().map(String::as_str);
    let on = SHADE_DENSITIES.iter().position(|d| *d == v.shade_density).unwrap_or(0);
    let tip = Tip::new("Finer light", "How much more of it is worked out than is kept, for smoother edges of shadows");
    if let Some(n) = land::one_of(ui, "light-density", tip, &words, on) {
        v.shade_density = SHADE_DENSITIES[n];
    }
    if !edit.dirty() {
        return Ok(edit);
    }
    if edit.file.shared {
        land::say(ui, Level::Warning, "Other levels are baked by these too");
    }
    let (mut save, mut back) = (false, false);
    land::acts(ui, |w| {
        let half = land::half(w);
        save = Button::new("light-recipe-save", "Save", "Keeps these for every bake of the level from here on").tone(Tone::Primary).width(half).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        back = Button::new("light-recipe-back", "Put back", "Takes the last saved ones again").width(half).show(ui);
    });
    if save {
        match cx.app.light_recipe_write(&edit) {
            Ok(kept) => {
                cx.app.light_bake.note = None;
                return Ok(kept);
            }
            Err(why) => cx.app.light_bake.note = Some(why),
        }
    }
    if back {
        edit.values = edit.file.values();
    }
    Ok(edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_is_counted_from_one() {
        assert_eq!([area_words(0), area_words(2)], ["Area 1", "Area 3"]);
    }
}
