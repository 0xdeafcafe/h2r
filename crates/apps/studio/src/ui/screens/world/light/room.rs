//! The light of one room (docs/apps/studio/cluster-light.md): the level is
//! cut into rooms, and Evolve lights what moves in one by a few numbers and at
//! most four lights. They are read from the running game.

use agent_proto_render::{CLUSTER_MAX_BOUNCE_SCALE, CLUSTER_MAX_LIGHTS, RenderCluster, RenderClusterLightWhy};

use crate::app::environment::clusters::{self, Clusters, Stands, Target};
use crate::fields::colour::STRONGEST;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::screens::world::{land, swatch};
use crate::ui::shell::Cx;

const BUILT: &str = "as it was built";

/// What a row's tooltip adds about where its value is.
fn note(stands: Stands) -> &'static str {
    match stands {
        Stands::Built => "As it was built",
        Stands::Saved => "Changed, and saved",
        Stands::Live => "Changed in the game, and not saved",
        Stands::Pending => "On its way to the game",
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let root = cx.app.data_root();
    let c = &mut cx.app.pairing.environment.clusters;
    c.wanted = true;
    if c.map().is_none() {
        land::say(ui, Level::Info, c.note.as_deref().unwrap_or("Play the level first: this is read from the game"));
        return;
    }
    if let Some(why) = &c.read_only {
        land::say(ui, Level::Info, why);
    }
    which(cx);
    let c = &cx.app.pairing.environment.clusters;
    let mut done = Ok(());
    match c.shown().cloned() {
        Some(room) => done = one(cx, &room),
        None => {
            let words = match c.target {
                Target::Camera => "The camera is in no room",
                Target::Index(_) => "Reading the room",
            };
            land::say(ui, Level::Info, c.note.as_deref().unwrap_or(words));
        }
    }
    if let Some(said) = file(cx, &root) {
        done = done.and(said);
    }
    let c = &mut cx.app.pairing.environment.clusters;
    if let Err(why) = done {
        c.said = Some(why);
    }
    if let Some(said) = &c.said {
        land::say(ui, Level::Info, said);
    }
}

/// Which room: where the camera is, or one by its number.
fn which(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let c = &mut cx.app.pairing.environment.clusters;
    let by_number = matches!(c.target, Target::Index(_));
    let tip = Tip::new("Room", "The one the camera is in, as it goes from one to the next, or one by its number");
    if let Some(n) = land::one_of(ui, "light-room-by", tip, &["Where the camera is", "By its number"], usize::from(by_number)) {
        c.aim(if n == 0 { Target::Camera } else { Target::Index(c.chosen.unwrap_or(0)) });
    }
    let count = c.info.as_ref().map_or(0, |i| i.count);
    if let Target::Index(now) = c.target {
        let tip = Tip::new("Number", "Rooms are counted from 0");
        if let Some(to) = land::whole(ui, "light-room-number", tip, now, [0, count.saturating_sub(1).max(now)], "") {
            c.aim(Target::Index(to));
        }
    }
    let here: Vec<u32> = c.info.iter().flat_map(|i| &i.clusters).map(|k| k.index).collect();
    if here.len() > 1 {
        let words: Vec<String> = here.iter().map(|i| format!("Room {i}")).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let on = here.iter().position(|i| Some(*i) == c.chosen).unwrap_or(usize::MAX);
        let tip = Tip::new("Here", "Rooms overlap where the camera is: this is the one that is shown");
        if let Some(n) = land::one_of(ui, "light-room-here", tip, &words, on) {
            c.chosen = Some(here[n]);
        }
    }
}

fn one(cx: &mut Cx<'_, '_>, room: &RenderCluster) -> Result<(), String> {
    let ui = cx.ui;
    let c = &mut cx.app.pairing.environment.clusters;
    let i = room.index;
    let now = c.current(i).unwrap_or_default();
    let held = c.read_only.clone();
    let off = held.as_deref();
    let is = format!("Room {i} of {}, {:.0} % open to the sky", c.info.as_ref().map_or(0, |i| i.count), room.openness * 100.0);
    land::say(ui, Level::Info, &is);

    let mut sides = now.hemi.unwrap_or([room.upper, room.ground]);
    let stands = note(c.stands(i, |e| e.hemi));
    let was = now.hemi.is_some().then_some(BUILT).filter(|_| off.is_none());
    let (mut moved, mut back) = (false, false);
    let rows = [("light-room-above", "From above", "The light the room gets from over it"), ("light-room-below", "From below", "The light its floor gives back")];
    for ((id, name, does), side) in rows.into_iter().zip(&mut sides) {
        let tip = Tip::new(name, does).note(stands);
        back |= land::property(ui, id, tip, was, |w| moved |= swatch::colour_in(ui, id, tip, side, w, STRONGEST, off));
    }
    if back || moved {
        c.edit(i, |e| e.hemi = (!back).then_some(sides))?;
    }

    let mut bounce = now.bounce.unwrap_or(1.0);
    let tip = Tip::new("Given back", "How much of the light its walls give back: 1 is as it was built").note(note(c.stands(i, |e| e.bounce.map(f32::to_bits))));
    let was = now.bounce.is_some().then_some(BUILT).filter(|_| off.is_none());
    let mut moved = false;
    let back = land::property(ui, "light-room-bounce", tip, was, |w| {
        moved = Number::new("light-room-bounce", tip, w).step(0.0, 2).ends([0.0, CLUSTER_MAX_BOUNCE_SCALE]).unit("\u{d7}").off(off).show(ui, &mut bounce);
    });
    if back || moved {
        c.edit(i, |e| e.bounce = (!back).then_some(bounce))?;
    }
    lights(cx, room, off)?;

    let c = &mut cx.app.pairing.environment.clusters;
    let mut clear = false;
    let none = (c.current(i).is_none() && !c.pending.contains_key(&i)).then_some("Nothing of this room was changed");
    land::acts(ui, |w| clear = Button::new("light-room-back", "Put the room back", "All of it, as it was built").width(w).off(off.or(none)).show(ui));
    if clear { c.put(i, None) } else { Ok(()) }
}

/// The lights that reach the room: those it has first, then those it does not.
fn lights(cx: &mut Cx<'_, '_>, room: &RenderCluster, off: Option<&str>) -> Result<(), String> {
    let ui = cx.ui;
    let c = &mut cx.app.pairing.environment.clusters;
    let i = room.index;
    if room.lights.is_empty() && room.spare.is_empty() {
        land::say(ui, Level::Info, "No light reaches this room");
        return Ok(());
    }
    let own = c.current(i).and_then(|e| e.lights);
    let has: Vec<u32> = own.clone().unwrap_or_else(|| room.lights.iter().map(|l| l.id).collect());
    let stands = note(c.stands(i, |e| e.lights.clone()));
    let full = has.len() >= CLUSTER_MAX_LIGHTS;
    let mut flipped = None;
    let mut back = false;
    for l in room.lights.iter().chain(&room.spare) {
        let mut on = has.contains(&l.id);
        let why = match l.why {
            _ if !room.lights.iter().any(|h| h.id == l.id) => clusters::spare_why(room),
            RenderClusterLightWhy::Strongest => "one of the strongest",
            RenderClusterLightWhy::Override => "chosen here",
        };
        let (id, name) = (format!("light-room-light-{}", l.id), format!("Light {}", l.id));
        let does = format!("Whether it lights what moves in the room. Its strength here is {:.2}: {why}", l.strength);
        let tip = Tip::new(&name, &does).note(stands);
        let most = (full && !on).then_some("A room has four lights at the most: take one out first");
        let was = own.is_some().then_some("one of the strongest four").filter(|_| off.is_none());
        back |= land::property(ui, &id, tip, was, |_| {
            if button::check(ui, &id, &Tip::new("Lights it", &does), &mut on, false, off.or(most)) {
                flipped = Some(l.id);
            }
        });
    }
    if back {
        return c.edit(i, |e| e.lights = None);
    }
    flipped.map_or(Ok(()), |id| c.toggle_light(i, id))
}

/// Why the rooms cannot be saved.
fn save_off(c: &Clusters) -> Option<&str> {
    let waits = || c.replacing().then_some("The game is taking the last change");
    let same = || (c.differs() != Some(true)).then_some("Nothing changed since they were last saved");
    c.read_only.as_deref().or_else(waits).or_else(same)
}

/// Every room at once: what was changed is saved in a file of the level's.
fn file(cx: &mut Cx<'_, '_>, root: &std::path::Path) -> Option<Result<(), String>> {
    let ui = cx.ui;
    let c = &mut cx.app.pairing.environment.clusters;
    if !c.pending.is_empty() {
        land::say(ui, Level::Info, "The game is taking the last change");
    }
    let to = format!("Keeps every room that was changed, in {}", clusters::path(root, c.map().unwrap_or_default()).display());
    let (mut save, mut load, mut clear) = (false, false, false);
    land::acts(ui, |w| {
        let half = land::half(w);
        save = Button::new("light-rooms-save", "Save the rooms", &to).tone(Tone::Primary).width(half).off(save_off(c)).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        let none = c.saved.is_none().then_some("None of them was ever saved");
        load = Button::new("light-rooms-load", "As saved", "Reads the saved rooms again and puts them in the game")
            .width(half)
            .off(c.read_only.as_deref().or(none))
            .show(ui);
    });
    land::acts(ui, |w| {
        let none = c.effective().is_none_or(|e| e.clusters.is_empty()).then_some("No room was changed");
        clear = Button::new("light-rooms-clear", "Put every room back", "As they were built. The saved ones stay saved")
            .width(w)
            .off(c.read_only.as_deref().or(none))
            .show(ui);
    });
    if save {
        c.said = Some("The rooms are saved".to_owned());
        return Some(c.save(root).map(drop));
    }
    if load {
        c.said = None;
        return Some(c.load(root).map(drop));
    }
    clear.then(|| c.clear_all())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rooms_are_saved_only_when_there_is_something_to_save() {
        let mut c = Clusters::default();
        assert!(save_off(&c).unwrap().starts_with("Nothing changed"));
        c.read_only = Some("It is another's game".into());
        assert_eq!(save_off(&c), Some("It is another's game"), "why it cannot be is said before that");
    }
}
