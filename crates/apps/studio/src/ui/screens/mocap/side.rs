//! The panes at the right: the character as he copies you and what the
//! camera sees of you, what is cleaned of a take, and where the clip goes.

use std::collections::BTreeMap;

use dear_imgui_rs::{StyleVar, Ui};
use mocap::{Clean, FPS, Foot, Hand, Joint};
use mocap_desk::Rules;

use super::super::model::parts::property;
use super::super::parts::{Held, fact, inset, says, words_in};
use super::tracks::{feet, in_hand};
use super::{act, told};
use crate::app::App;
use crate::app::mocap::{Act, PARTS, Step, seen};
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Boxed, Combo, Number, Slider};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Pad};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::pose::{Who, short_name};
use crate::ui::shell::Cx;

/// The most of the pane his picture takes.
const COPY: f32 = 0.45;
const NO_TAKE: &str = "Record a take first";
/// The most frames a clip's end is joined to its start over.
const JOIN: f32 = 30.0;

const HANDS: [(&str, Hand); 3] = [("Open", Hand::Open), ("Relaxed", Hand::Relaxed), ("Closed", Hand::Closed)];
const WHERE: [(&str, &str); 2] =
    [("Replace a clip", "Yours plays wherever the game plays that one of his"), ("Add a new one", "Beside all of his. Nothing plays it until something names it")];

#[derive(Default)]
pub(super) struct Side {
    /// The bands a press opened or folded.
    open: BTreeMap<&'static str, bool>,
    /// The name while it is typed.
    typed: Held,
    held: bool,
}

fn yes(on: bool) -> &'static str {
    if on { "Yes" } else { "No" }
}

impl Side {
    /// Whether something was changed that is written when it is let go of.
    pub(super) fn let_go(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    fn band(&mut self, ui: &Ui, id: &'static str, words: &str) -> bool {
        let open = self.open.entry(id).or_insert(true);
        form::band(ui, id, words, "", open);
        *open
    }

    fn edit(&mut self, app: &mut App, name: &str, change: impl FnOnce(&mut Clean)) {
        let run = Some(app.mocap.run());
        let done = app.mocap_clean(name, run, change);
        told(app, done);
        self.held = true;
    }

    /// Him, what the camera sees, and what a recording is.
    pub(super) fn you(&mut self, cx: &mut Cx<'_, '_>, who: &Who, pictures: &mut super::pictures::Pictures) {
        let (ui, room) = (cx.ui, cx.room);
        let mut pane = Dock::new(ui, Area::here(ui, room));
        // On the other pages he is in the picture over the page.
        if cx.app.mocap.step == Step::SetUp {
            pane.top((room[1] * COPY).min(room[0]), |area| {
                let whole = std::mem::replace(&mut cx.room, area.size());
                pictures.copy(cx, who, area.size());
                cx.room = whole;
            });
        }
        pane.fill(|area| {
            scroll(ui, "##mocap-you", area.size(), || {
                let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
                self.sees(ui, cx.app);
                self.recording(ui, cx.app, who);
            });
        });
    }

    fn sees(&mut self, ui: &Ui, app: &App) {
        if !self.band(ui, "mocap-sees", "Can it see you?") {
            return;
        }
        let bench = &app.mocap;
        let Some(frame) = &bench.live else {
            words_in(ui, if bench.nobody { "Nobody is in view." } else if bench.looking() { "Looking for you." } else { "The camera is off." });
            return;
        };
        for (n, (name, joints)) in PARTS.iter().enumerate() {
            fact(ui, &format!("mocap-sees-{n}"), name, "Whether every joint of it is in the picture", yes(seen(frame, joints)));
        }
        if seen(frame, &[Joint::Root]) {
            let far = format!("{:.1} m", frame.root[2].abs());
            fact(ui, "mocap-far", "How far away", "From the camera to your hips, as it works it out", &far);
        }
    }

    fn recording(&mut self, ui: &Ui, app: &mut App, who: &Who) {
        if !self.band(ui, "mocap-recording", "The recording") {
            return;
        }
        self.name(ui, app);
        if let Who::Here(c) | Who::Away(c, _) = who {
            fact(ui, "mocap-becomes", "You become", "Picked at the foot of Set up", short_name(&c.name));
        }
        let rules = Rules::CAMERA;
        fact(ui, "mocap-count", "Count in", "Time to get into place after Record", &format!("{:.0} s", rules.count_in));
        if let Some(limit) = rules.limit {
            fact(ui, "mocap-limit", "Stops after", "It stops by itself then, and keeps the take", &format!("{limit:.0} s"));
        }
        let bench = &app.mocap;
        let mut tall = bench.height.unwrap_or(1.8);
        let note = match (bench.height, bench.measured) {
            (Some(_), true) => "measured",
            (None, _) => "not measured",
            _ => "",
        };
        let tip = Tip::new("Your height", "How far you move is worked out from it. The camera measures it unless you write it");
        let mut changed = false;
        property(ui, "mocap-tall-row", tip, note, None, |w| {
            changed = Number::new("mocap-tall", tip, w).step(0.005, 2).unit("m").ends([0.5, 2.5]).show(ui, &mut tall);
        });
        if changed {
            act(app, &Act::Height { height: tall });
            self.held = true;
        }
    }

    /// The capture's name, which a new clip has too.
    fn name(&mut self, ui: &Ui, app: &mut App) {
        let tip = Tip::new("Name", "What it is kept as, and what a new clip is called. Return puts it in");
        let mut name = None;
        property(ui, "mocap-name-row", tip, "", app.mocap.busy().then_some(super::OUT), |w| {
            name = self.typed.show(ui, "mocap-name", &Boxed { tip, width: w, ..Boxed::default() }, "motion_1", &app.mocap.name);
        });
        if let Some(name) = name {
            act(app, &Act::Rename { name });
        }
    }

    /// What is cleaned of the take in front, and of the foot's bar `foot`.
    pub(super) fn clean(&mut self, cx: &mut Cx<'_, '_>, foot: Option<usize>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##mocap-clean", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let app = &mut *cx.app;
            let Some(clean) = app.mocap.clean().cloned() else {
                words_in(ui, "Record a take first. What is cleaned is each take's own.");
                return;
            };
            self.smooth(ui, app, &clean);
            self.foot(ui, app, foot);
            self.trim(ui, app, &clean);
            self.hands(ui, app, &clean);
            self.limits(ui, app, &clean);
        });
    }

    fn smooth(&mut self, ui: &Ui, app: &mut App, clean: &Clean) {
        if !self.band(ui, "mocap-smooth", "Smooth") {
            return;
        }
        let usual = Clean::default();
        type Part = (&'static str, &'static str, fn(&mut Clean) -> &mut f32);
        const PARTS: [Part; 3] = [
            ("Body", "How much of the shake of the back, the hips and the legs is taken out", |c| &mut c.smooth_body),
            ("Arms and hands", "Less keeps a quick wave quick", |c| &mut c.smooth_arms),
            ("Head", "How much of the shake of the head is taken out", |c| &mut c.smooth_head),
        ];
        for (n, (name, does, of)) in PARTS.into_iter().enumerate() {
            let mut value = *of(&mut clean.clone()) * 100.0;
            let usual = *of(&mut usual.clone()) * 100.0;
            let tip = Tip::new(name, does);
            let mut changed = false;
            property(ui, &format!("mocap-smooth-row-{n}"), tip, "", None, |w| {
                let id = format!("mocap-smooth-{n}");
                changed = Slider { id: &id, tip, width: w, ends: [0.0, 100.0], decimals: 0, unit: "%", usual, off: None }.show(ui, &mut value);
            });
            if changed {
                self.edit(app, "Smooth", |c| *of(c) = (value / 100.0).clamp(0.0, 1.0));
            }
        }
        self.tick(ui, app, "mocap-snap-kept", "Keep the snap in quick moves", "A punch or a flick is not smoothed away", clean.keep_snap, |c| &mut c.keep_snap);
    }

    /// The bar that is picked in the timeline.
    fn foot(&mut self, ui: &Ui, app: &mut App, picked: Option<usize>) {
        let solved = app.mocap_solved();
        let plant = picked.zip(solved).and_then(|(n, s)| Some((n, feet(app.mocap.clean(), &s).get(n)?.clone(), s)));
        let Some((n, plant, solved)) = plant else {
            if self.band(ui, "mocap-foot", "Feet") {
                words_in(ui, "Pick a green bar in the timeline: it is when a foot is on the floor.");
            }
            return;
        };
        let words = if plant.foot == Foot::Left { "Left foot" } else { "Right foot" };
        if !self.band(ui, "mocap-foot", words) {
            return;
        }
        let long = app.mocap.taken().map_or(0.0, |t| t.length());
        let mut next = plant.clone();
        let ends = [("Lands", "When it is on the floor from", plant.from as f32, [0.0, plant.to as f32]), ("Lifts", "When it leaves the floor", plant.to as f32, [plant.from as f32, long])];
        for (k, (name, does, mut at, room)) in ends.into_iter().enumerate() {
            let tip = Tip::new(name, does);
            property(ui, &format!("mocap-foot-row-{k}"), tip, "", None, |w| {
                if Number::new(["mocap-lands", "mocap-lifts"][k], tip, w).step(0.01, 2).unit("s").ends(room).show(ui, &mut at) {
                    if k == 0 { next.from = at.into() } else { next.to = at.into() }
                }
            });
        }
        let tip = Tip::new("Hold it still", "The foot does not slide while it is down");
        inset(ui, Pad::sides(space::EDGE, space::ICON), |_| check(ui, "mocap-foot-still", &tip, &mut next.hold, !plant.hold, None));
        let off = (!next.hold).then_some("Only a foot that is held still is eased");
        let tip = Tip::new("Ease in and out", "How many frames it takes to come to rest, and to go on");
        let mut ease = plant.ease as f32;
        property(ui, "mocap-ease-row", tip, "", off, |w| {
            if Number::new("mocap-ease", tip, w).step(0.1, 0).unit("frames").usual(3.0).ends([0.0, JOIN]).off(off).show(ui, &mut ease) {
                next.ease = ease.round().max(0.0) as u32;
            }
        });
        if next != plant {
            self.edit(app, words, |c| {
                if let Some(plant) = in_hand(c, &solved).get_mut(n) {
                    *plant = next;
                }
            });
        }
    }

    fn trim(&mut self, ui: &Ui, app: &mut App, clean: &Clean) {
        if !self.band(ui, "mocap-trim-band", "Trim and loop") {
            return;
        }
        let long = app.mocap.taken().map_or(0.0, |t| t.length());
        let ends = [clean.trim_start.unwrap_or(0.0) as f32, clean.trim_end.map_or(long, |to| to as f32)];
        for (n, (name, does)) in [("Starts", "Where in the take the clip starts"), ("Ends", "Where in the take it ends")].into_iter().enumerate() {
            let mut at = ends[n];
            let tip = Tip::new(name, does);
            let room = if n == 0 { [0.0, ends[1] - 1.0 / FPS as f32] } else { [ends[0] + 1.0 / FPS as f32, long] };
            let mut changed = false;
            property(ui, &format!("mocap-trim-row-{n}"), tip, "", None, |w| {
                let id = format!("mocap-trim-{n}");
                changed = Number::new(&id, tip, w).step(0.01, 2).unit("s").ends(room).show(ui, &mut at);
            });
            if changed {
                self.edit(app, "Trim", |c| if n == 0 { c.trim_start = Some(at.into()) } else { c.trim_end = Some(at.into()) });
            }
        }
        self.tick(ui, app, "mocap-loops", "Goes round", "Its end is joined to its start, for a clip that repeats", clean.looping, |c| &mut c.looping);
        let mut join = clean.join as f32;
        let off = (!clean.looping).then_some("Only a clip that goes round is joined");
        let tip = Tip::new("Join over", "How many frames at its end go over to its start");
        let mut changed = false;
        property(ui, "mocap-join-row", tip, "", off, |w| {
            changed = Number::new("mocap-join", tip, w).step(0.1, 0).unit("frames").ends([0.0, JOIN]).off(off).show(ui, &mut join);
        });
        if changed {
            self.edit(app, "Join", |c| c.join = join.round().max(0.0) as u32);
        }
        self.tick(ui, app, "mocap-spot", "Stays on the spot", "He does not go where you went. The game moves him", clean.stay_on_spot, |c| &mut c.stay_on_spot);
    }

    fn hands(&mut self, ui: &Ui, app: &mut App, clean: &Clean) {
        if !self.band(ui, "mocap-hands", "Hands") {
            return;
        }
        type Of = fn(&mut Clean) -> &mut Hand;
        let hands: [(&str, Hand, Of); 2] = [("Left hand", clean.left_hand, |c| &mut c.left_hand), ("Right hand", clean.right_hand, |c| &mut c.right_hand)];
        for (n, (name, now, of)) in hands.into_iter().enumerate() {
            let on = HANDS.iter().position(|(_, h)| *h == now).unwrap_or(1);
            let tip = Tip::new(name, "The camera sees no fingers: this is how they are held all through");
            let mut picked = None;
            property(ui, &format!("mocap-hand-row-{n}"), tip, "", None, |w| {
                picked = Combo::new(["mocap-hand-left", "mocap-hand-right"][n], tip, HANDS[on].0, w).icon(Icon::Hand).choose(ui, &HANDS.map(|(words, _)| words), on);
            });
            if let Some(to) = picked {
                self.edit(app, name, |c| *of(c) = HANDS[to].1);
            }
        }
    }

    fn limits(&mut self, ui: &Ui, app: &mut App, clean: &Clean) {
        if !self.band(ui, "mocap-limits", "Limits") {
            return;
        }
        self.tick(ui, app, "mocap-bends", "Elbows and knees never bend back", "What the camera got wrong is put right", clean.limit_bends, |c| &mut c.limit_bends);
        self.tick(ui, app, "mocap-arms-out", "Arms stay out of his body", "His chest may be wider than yours", clean.keep_arms_out, |c| &mut c.keep_arms_out);
    }

    /// A setting that is on or off.
    #[allow(clippy::too_many_arguments)]
    fn tick(&mut self, ui: &Ui, app: &mut App, id: &str, name: &str, does: &str, now: bool, of: fn(&mut Clean) -> &mut bool) {
        let mut on = now;
        let usual = *of(&mut Clean::default());
        let hit = inset(ui, Pad::sides(space::EDGE, space::ICON), |_| check(ui, id, &Tip::new(name, does), &mut on, now != usual, None));
        if hit {
            self.edit(app, name, |c| *of(c) = on);
        }
    }

    /// Where the clip goes, what it is, and Save.
    pub(super) fn put(&mut self, cx: &mut Cx<'_, '_>, who: &Who) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##mocap-put", room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            let clips = cx.app.mocap_clips().unwrap_or_default();
            let over = cx.app.mocap.put.over;
            let on = usize::from(over.is_none());
            let mut to = None;
            inset(ui, Pad::sides(space::EDGE, space::EDGE), |_| to = tabs::switch(ui, "mocap-where", &WHERE, on).filter(|n| *n != on));
            match to {
                Some(0) => match clips.iter().find(|c| c.error.is_none()) {
                    Some(clip) => act(cx.app, &Act::Over { clip: Some(clip.index) }),
                    None => cx.app.mocap.said = Some(Err("He has no clip to replace".to_owned())),
                },
                Some(_) => act(cx.app, &Act::Over { clip: None }),
                None => {}
            }
            let was = over.and_then(|index| clips.iter().find(|c| c.index == index));
            if let Who::Here(c) | Who::Away(c, _) = who {
                fact(ui, "mocap-whose", "Whose", "Picked at the foot of Set up", short_name(&c.name));
            }
            match was {
                Some(clip) => fact(ui, "mocap-over", "Replaces", "Pick another in the list at the left", &clip.name),
                None => self.name(ui, cx.app),
            }
            if let Some(clean) = cx.app.mocap.clean().cloned() {
                self.tick(ui, cx.app, "mocap-put-loops", "Goes round", "Its end is joined to its start, for a clip that repeats", clean.looping, |c| &mut c.looping);
            }
            if self.band(ui, "mocap-check", "Check") {
                check_of(ui, cx.app, was.map(|c| c.frames));
            }
            let off = cx.app.mocap_put_off();
            let into = format!("Puts it in {}. The clip on your disc is left as it is", cx.app.write_target_name());
            inset(ui, Pad::sides(space::EDGE, space::EDGE), |w| {
                let save = Button::new("mocap-save", "Save", &into).icon(Icon::Save).tone(Tone::Primary).big().key(Bound::Shell(crate::app::shortcuts::Command::Save)).off(off);
                if save.width(w).show(ui) {
                    act(cx.app, &Act::Put {});
                }
            });
            if let Some(done) = &cx.app.mocap.put.done {
                says(ui, Level::Info, done);
            }
        });
    }
}

/// What the clip will be. `was` is the length of the one it replaces.
fn check_of(ui: &Ui, app: &mut App, was: Option<usize>) {
    let rig = match app.mocap_rig() {
        Ok(rig) => rig,
        Err(why) => return says(ui, Level::Warning, &why),
    };
    let long = match (app.mocap_frames(), was) {
        (Some(now), Some(was)) => format!("{now} frames, was {was}"),
        (Some(now), None) => format!("{now} frames"),
        (None, _) if app.mocap.taken().is_none() => NO_TAKE.to_owned(),
        (None, _) => "Being worked out".to_owned(),
    };
    fact(ui, "mocap-long", "Length", "At 30 frames a second, as all of his are", &long);
    let bones = format!("{} of {} follow you", rig.map.bones.len(), rig.skeleton.bones.len());
    fact(ui, "mocap-moved", "Bones", "The others stay as they rest on the ones that move", &bones);
    if !rig.map.missing.is_empty() {
        let none: Vec<_> = rig.map.missing.iter().map(|p| crate::app::mocap::part_words(*p)).collect();
        says(ui, Level::Warning, &format!("He has no bone for these: {}", none.join(", ")));
    }
}
