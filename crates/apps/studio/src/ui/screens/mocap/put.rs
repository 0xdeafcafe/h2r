//! Where the clip goes and how, at the right of the last part: over a clip of
//! his or beside them, how it blends with what is round it, what he holds,
//! what it will be, and the buttons that put it in the game and take it out.

use dear_imgui_rs::{StyleVar, Ui};
use map::FourCC;
use mocap::{Joins as Limits, Legs, Moves};

use super::super::model::parts::property;
use super::super::parts::{fact, inset, open_tag, says};
use super::act;
use super::side::Side;
use crate::app::App;
use crate::app::mocap::put::set_words;
use crate::app::mocap::{Act, part_words};
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Len, Pad, across};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::pose::{Who, short_name};
use crate::ui::shell::Cx;

const WHERE: [(&str, &str); 2] =
    [("Replace a clip", "Yours plays wherever the game plays that one of his"), ("Add a new one", "Beside all of his. Nothing plays it until something names it")];
const MOVES: [(&str, Moves); 3] = [("Arms, head and body", Moves::Upper), ("Arms and head", Moves::ArmsAndHead), ("Arms", Moves::Arms)];
const LEGS: [(&str, Legs); 2] = [("Yours", Legs::Yours), ("As he stands", Legs::Stance)];
/// A foot slides no further than this, in metres of the person, before it is
/// seen.
const STILL: f32 = 0.02;

/// A setting that is one of a few, in a row. The one that is chosen now.
fn choose(ui: &Ui, id: &str, tip: Tip<'_>, options: &[&str], on: usize) -> Option<usize> {
    let mut picked = None;
    property(ui, &format!("{id}-row"), tip, "", None, |w| picked = Combo::new(id, tip, options[on], w).choose(ui, options, on));
    picked.filter(|n| *n != on)
}

impl Side {
    /// Where the clip goes, how it joins, and Save.
    pub(super) fn put(&mut self, cx: &mut Cx<'_, '_>, who: &Who) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##mocap-put", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            self.goes(ui, cx, who);
            if self.band(ui, "mocap-blend", "Blend") {
                self.blend(ui, cx.app);
            }
            let holds = cx.app.mocap_weapon().map_or("Weapon".to_owned(), |w| w.name);
            if self.band(ui, "mocap-rifle", &holds) {
                self.weapon(ui, cx.app);
            }
            if self.band(ui, "mocap-check", "Check") {
                checks(ui, cx.app);
            }
            finish(ui, cx.app);
        });
    }

    fn goes(&mut self, ui: &Ui, cx: &mut Cx<'_, '_>, who: &Who) {
        let joined = cx.app.mocap.joined().clone();
        let on = usize::from(!joined.replace);
        let mut to = None;
        inset(ui, Pad::sides(space::EDGE, space::EDGE), |_| to = tabs::switch(ui, "mocap-where", &WHERE, on).filter(|n| *n != on));
        match to {
            // The one that was chosen before is chosen again.
            Some(0) => {
                cx.app.mocap_joins("Replace a clip", None, |j| j.replace = true);
                self.held = true;
            }
            Some(_) => act(cx.app, &Act::Over { clip: None }),
            None => {}
        }
        let whose = if let Who::Here(c) | Who::Away(c, _) = who { short_name(&c.name) } else { "Nobody" };
        let mut played = Vec::new();
        if joined.replace {
            let clip = cx.app.mocap_replaced();
            let shown = clip.as_ref().map_or("None yet", |c| c.name.as_str());
            fact(ui, "mocap-over", "Replaces", "Pick another in the list at the left", shown);
            let none = clip.is_none().then_some("Pick the clip in the list at the left");
            let mut pressed = [false; 3];
            inset(ui, Pad::sides(space::EDGE, space::ICON), |w| {
                across(ui, [w, size::FIELD], &[Len::REST; 3], space::ICON, |n, area| {
                    let button = match n {
                        0 => Button::new("mocap-over-open", "Open", "Opens the one on the disc in his clips"),
                        1 => Button::new("mocap-over-find", "Find", "Shows it in the list at the left"),
                        _ => Button::new("mocap-over-clear", "Clear", "Yours is a new clip, beside his"),
                    };
                    pressed[n] = button.off(none).beside_field().width(area.width()).show(ui);
                });
            });
            if let Some(clip) = clip {
                if pressed[0] {
                    open(cx, clip.index);
                }
                if pressed[1] {
                    cx.app.mocap.put.find.clone_from(&clip.name);
                }
                if pressed[2] {
                    act(cx.app, &Act::Over { clip: None });
                }
                played = cx.app.mocap_graph().map(|g| g.uses(clip.index)).unwrap_or_default();
            }
        } else {
            self.name(ui, cx.app);
        }
        let when = match (cx.app.mocap_place(), played.len(), joined.replace) {
            (Some((set, action)), n, true) if n > 0 => {
                let more = if n > 1 { format!(", and {} more", n - 1) } else { String::new() };
                format!("{}, {}{more}", set_words(&set), action.replace('_', " "))
            }
            (_, 0, true) if cx.app.mocap_replaced().is_some() => "Nothing asks for it by name".to_owned(),
            (_, _, true) => "Pick a clip first".to_owned(),
            (Some((set, action)), ..) => format!("When {} is asked for: {}", action.replace('_', " "), set_words(&set)),
            (None, ..) => "When something names it".to_owned(),
        };
        fact(ui, "mocap-when", "Plays when", "Where his animations ask for it", &when);
        let users = cx.app.mocap_users();
        fact(ui, "mocap-using", &format!("Using it: {whose}"), "The bodies of this level that have these clips. All of them get yours", &users);
        if let Some(clean) = cx.app.mocap.clean().cloned() {
            self.tick(ui, cx.app, "mocap-put-loops", "Its end joins its start", "For a clip that repeats", clean.looping, |c| &mut c.looping);
        }
    }

    fn joins(&mut self, app: &mut App, name: &str, change: impl FnOnce(&mut crate::app::mocap::Joined)) {
        let run = Some(app.mocap.run());
        app.mocap_joins(name, run, change);
        self.held = true;
    }

    fn blend(&mut self, ui: &Ui, app: &mut App) {
        let joined = app.mocap.joined().clone();
        let off = app.mocap_blend_off();
        let most = Limits::MOST_BLEND as f32;
        type Row = (&'static str, &'static str, &'static str, &'static str);
        const ROWS: [Row; 3] = [
            ("mocap-blend-in", "In", "How long he takes to go over into yours", "frames"),
            ("mocap-blend-out", "Out", "How long he takes to go on from yours", "frames"),
            ("mocap-times", "Goes round", "How many times yours is played in the one clip", "times"),
        ];
        let now = [joined.blend_in, joined.blend_out, joined.times];
        for (n, (id, name, does, unit)) in ROWS.into_iter().enumerate() {
            let tip = Tip::new(name, does);
            let (off, ends, usual) = if n < 2 { (off, [0.0, most], 6.0) } else { (None, [1.0, Limits::MOST_TIMES as f32], 1.0) };
            let mut value = now[n] as f32;
            let mut changed = false;
            property(ui, &format!("{id}-row"), tip, "", off, |w| {
                changed = Number::new(id, tip, w).step(0.1, 0).unit(unit).usual(usual).ends(ends).off(off).show(ui, &mut value);
            });
            if changed {
                let value = value.round().max(0.0) as u32;
                self.joins(app, name, |j| *[&mut j.blend_in, &mut j.blend_out, &mut j.times][n] = value);
            }
        }
        let on = MOVES.iter().position(|(_, m)| *m == joined.moves).unwrap_or(0);
        let tip = Tip::new("Yours moves", "The rest of him is as he stands");
        if let Some(n) = choose(ui, "mocap-moves", tip, &MOVES.map(|(words, _)| words), on) {
            self.joins(app, "Yours moves", |j| j.moves = MOVES[n].1);
        }
        let on = LEGS.iter().position(|(_, l)| *l == joined.legs).unwrap_or(0);
        let tip = Tip::new("Legs", "Yours, or those of how he stands with what he holds");
        if let Some(n) = choose(ui, "mocap-legs", tip, &LEGS.map(|(words, _)| words), on) {
            self.joins(app, "Legs", |j| j.legs = LEGS[n].1);
        }
    }

    fn weapon(&mut self, ui: &Ui, app: &mut App) {
        let joined = app.mocap.joined().clone();
        let off = app.mocap_grip_off();
        type Row = (&'static str, &'static str, &'static str);
        const ROWS: [Row; 2] = [
            ("mocap-on-grip", "Right hand stays on the grip", "Where it is while he stands with the weapon, whatever your hand did"),
            ("mocap-on-barrel", "Left hand stays on the barrel", "Where it is while he stands with the weapon. Off, it is yours"),
        ];
        for (n, (id, name, does)) in ROWS.into_iter().enumerate() {
            let mut on = [joined.on_grip, joined.on_barrel][n];
            let hit = inset(ui, Pad::sides(space::EDGE, space::ICON), |_| {
                let changed = !on;
                check(ui, id, &Tip::new(name, does), &mut on, changed, off)
            });
            if hit {
                self.joins(app, name, |j| *[&mut j.on_grip, &mut j.on_barrel][n] = on);
            }
        }
        let classes = app.mocap_classes();
        if !classes.is_empty() {
            crate::ui::kit::row::group(ui, "Also for");
        }
        for class in classes {
            let (id, name) = (format!("mocap-also-{class}"), class.replace('_', " "));
            let was = joined.also.contains(&class);
            let mut on = was;
            let tip = Tip::new(&name, "Save gives him one of it for this too, with how he stands with it");
            if inset(ui, Pad::sides(space::EDGE, space::ICON), |_| check(ui, &id, &tip, &mut on, was, None)) {
                self.joins(app, "Also for", |j| {
                    j.also.retain(|c| *c != class);
                    if on {
                        j.also.push(class);
                    }
                });
            }
        }
    }
}

/// The clip on the disc, in his own editor.
fn open(cx: &mut Cx<'_, '_>, index: usize) {
    let Ok(graph) = cx.app.pose_character().map(|c| c.graph) else { return };
    let path = cx.app.shown_tags().tags().iter().find(|t| t.id == graph).map(|t| t.name.to_string());
    let Some(path) = path else { return };
    match cx.app.anim_open(graph, index) {
        Ok(doc) => {
            cx.app.anim_review(doc);
            open_tag(cx.app, FourCC(*b"jmad"), &path, cx.actions);
        }
        Err(why) => cx.app.mocap.said = Some(Err(why.to_string())),
    }
}

/// What the clip will be.
fn checks(ui: &Ui, app: &mut App) {
    let rig = match app.mocap_rig() {
        Ok(rig) => rig,
        Err(why) => return says(ui, Level::Warning, &why),
    };
    let joining = match app.mocap_joining() {
        Ok(joining) => joining,
        Err(why) => return says(ui, Level::Info, &why),
    };
    let now = joining.clip.rotations.len();
    let long = match app.mocap_replaced() {
        Some(was) => format!("{now} frames, was {}", was.frames),
        None => format!("{now} frames"),
    };
    fact(ui, "mocap-long", "Length", "At 30 frames a second, as all of his are", &long);
    // A drag asks for another every frame: these are worked out when it stops.
    let held = ui.is_mouse_down(dear_imgui_rs::MouseButton::Left) && !joining.sized();
    let start = app.mocap.clean().and_then(|c| c.trim_start).unwrap_or(0.0);
    let (feet, bytes) = if held { (None, None) } else { (Some(joining.slides(&rig, start)), Some(joining.size(&rig).clone())) };
    let words = match feet {
        None => "Being worked out".to_owned(),
        Some(None) => "None is down".to_owned(),
        Some(Some(far)) if far <= STILL => "No sliding".to_owned(),
        Some(Some(far)) => format!("Slide {:.0} cm", far * 100.0),
    };
    fact(ui, "mocap-feet", "Feet", "How far a foot goes while it is down. Hold it still in Clean up", &words);
    let words = match &bytes {
        None => "Being worked out".to_owned(),
        Some(Ok(bytes)) => format!("{:.1} KB", *bytes as f32 / 1024.0),
        Some(Err(_)) => "It cannot be written".to_owned(),
    };
    fact(ui, "mocap-size", "Size on the disc", "As the game keeps it", &words);
    let (own, all) = (joining.clip.rotations.first().map_or(0, Vec::len), rig.skeleton.bones.len());
    let words = if own == all { format!("All {all} fit") } else { format!("{own} of {all} fit") };
    fact(ui, "mocap-moved", "Bones", &format!("{} of them follow you. The others stay as they rest on the ones that move", rig.map.bones.len()), &words);
    if let Some(Err(why)) = &bytes {
        says(ui, Level::Error, why);
    }
    if matches!(feet, Some(Some(far)) if far > STILL) {
        says(ui, Level::Warning, "A foot slides while it is down. Turn on Hold it still for it in Clean up");
    }
    for why in [joining.before.as_ref().err(), joining.after.as_ref().err(), joining.stance.as_ref().err()].into_iter().flatten().take(1) {
        says(ui, Level::Warning, why);
    }
    if !rig.map.missing.is_empty() {
        let none: Vec<_> = rig.map.missing.iter().map(|p| part_words(*p)).collect();
        says(ui, Level::Warning, &format!("He has no bone for these: {}", none.join(", ")));
    }
}

fn finish(ui: &Ui, app: &mut App) {
    let off = app.mocap_put_off();
    let into = format!("Puts it in {}. The clip on your disc is left as it is", app.write_target_name());
    let (try_off, back_off) = (app.mocap_try_off(), app.mocap_put_back_off());
    let mut pressed = None;
    inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| {
        let save = Button::new("mocap-save", "Save", &into).icon(Icon::Save).tone(Tone::Primary).big().key(Bound::Shell(crate::app::shortcuts::Command::Save)).off(off);
        if save.width(w).show(ui) {
            pressed = Some(Act::Put {});
        }
    });
    inset(ui, Pad::sides(space::EDGE, space::ICON), |w| {
        let button = Button::new("mocap-try", "Try it in the game", "Saves it, then plays the level that is open with it").icon(Icon::Play);
        if button.off(try_off.as_deref()).width(w).show(ui) {
            pressed = Some(Act::Try {});
        }
    });
    inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| {
        let button = Button::new("mocap-put-back", "Put the old one back", "Takes yours out of your package. The take stays here, so Save puts it in again").icon(Icon::Refresh);
        if button.off(back_off).width(w).show(ui) {
            pressed = Some(Act::PutBack {});
        }
    });
    if let Some(what) = pressed {
        act(app, &what);
    }
    if let Some(done) = &app.mocap.put.done {
        says(ui, Level::Info, done);
    }
}
