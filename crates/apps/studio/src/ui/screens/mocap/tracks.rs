//! What is over time at the foot: while it records, how much each part of the
//! person moves; in Clean up, when each foot is down, what was guessed and a
//! curve for each part of the body before and after it is cleaned, with the
//! buttons that play it.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::Ui;
use mocap::{Clean, Curve, FPS, Foot, Group, Plant, Solved};

use super::{act, go, next_guess, record_or_stop, secs, toggle};
use crate::app::App;
use crate::app::mocap::{Act, PARTS, Show, part_words, seen};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::text;
use crate::ui::kit::{bar, countdown, feedback};
use crate::theme;
use crate::ui::shell::Cx;

const FRAME: f32 = 1.0 / FPS as f32;
const SPEEDS: [f32; 5] = [0.1, 0.25, 0.5, 1.0, 2.0];
const SPEED_W: f32 = 68.0;
/// How tall a curve is.
const CURVE: f32 = 48.0;

const GUESSED: u32 = 1;
const LEFT: u32 = 2;
const RIGHT: u32 = 3;
/// The first curve: the others are after it, in the order of [`CURVES`].
const FIRST: u32 = 4;
/// A curve, its name and what it is of.
const CURVES: [(Group, &str, &str); 5] = [
    (Group::Travel, "Moves him", "How far from where he began he is taken"),
    (Group::Head, "Head", "How far the head leans"),
    (Group::LeftArm, "Left arm", "How high the left hand is over the hips"),
    (Group::RightArm, "Right arm", "How high the right hand is over the hips"),
    (Group::Legs, "Body and legs", "How high the hips and the knees are"),
];
/// The lanes of a recording, in the order of [`PARTS`].
const LANES: [Group; 3] = [Group::Body, Group::Arms, Group::Legs];
/// The big numbers beside Stop, and how wide what is there is.
const BIG: f32 = 22.0;
const SIDE_W: f32 = 176.0;

/// The number of a guess's bar; those of the feet are their places in the
/// list.
const GUESS: u32 = 1 << 16;
const MENU: &str = "##mocap-foot-menu";

pub(super) struct Tracks {
    /// The capture's name and the take the timeline is of.
    of: Option<(String, u32)>,
    span: Span,
    seen: Span,
    held: bool,
    /// What the menu that is open is of, and the time it was asked at.
    menu: (Option<Item>, f32),
    /// The curves that are drawn tall.
    tall: BTreeSet<u32>,
    /// How tall those are that were dragged taller or lower.
    high: BTreeMap<u32, f32>,
    curves: Option<(Clean, Vec<Curve>)>,
}

impl Default for Tracks {
    fn default() -> Self {
        let span = Span::editor_ruler(size::LEFT.0);
        Self { of: None, span: span.clone(), seen: span, held: false, menu: (None, 0.0), tall: BTreeSet::from([FIRST + 2]), high: BTreeMap::new(), curves: None }
    }
}

/// When the feet are down: as they were moved by hand, or as they were found.
/// A bar's number is its place here, whatever order the clip has them in.
pub(super) fn feet(clean: Option<&Clean>, solved: &Solved) -> Vec<Plant> {
    clean.and_then(|c| c.plants.clone()).unwrap_or_else(|| solved.plants.clone())
}

/// The same to change: a person has them in hand from now on.
pub(super) fn in_hand<'a>(clean: &'a mut Clean, solved: &Solved) -> &'a mut Vec<Plant> {
    clean.plants.get_or_insert_with(|| solved.plants.clone())
}

/// How far from where he begins he is taken at the most.
fn travelled(solved: &Solved) -> String {
    let from = solved.root.first().copied().unwrap_or_default();
    let far = solved.root.iter().map(|r| (r[0] - from[0]).hypot(r[1] - from[1])).fold(0.0, f32::max);
    format!("{far:.1} units")
}

/// Stop, large, with how long it has been and the count before it.
fn stop(ui: &Ui, app: &mut App, area: Area) {
    let busy = app.mocap.busy();
    let recording = matches!(app.mocap.state(), mocap_desk::State::Recording(_));
    let mut pane = Dock::new(ui, area.pad(Pad::all(space::EDGE)));
    pane.gap(space::ICON);
    let off = if busy { None } else { app.mocap.no_camera() };
    pane.top(size::dialog_button_height(), |row| {
        let (words, does, icon, tone) = if busy {
            ("Stop", "Keeps the take. Walking out of view does too", Icon::Stop, Tone::Danger)
        } else {
            ("Record", super::pictures::RECORD, Icon::Record, Tone::Primary)
        };
        let wide = if busy { row.width() - size::TOOL - space::ICON } else { row.width() };
        if Button::new("mocap-stop", words, does).icon(icon).tone(tone).big().width(wide).key(Bound::Panel("Record, stop, or play the take")).off(off).show(ui) {
            record_or_stop(app);
        }
        if busy {
            row.stick(Stick::Right, [size::TOOL; 2]).draw(ui, |_| {
                if Tool::new("mocap-discard", Icon::Delete, "Throw it away", "Stops, and keeps nothing of it").key(Bound::Panel("Throw the recording away")).show(ui) {
                    act(app, &Act::Discard {});
                }
            });
        }
    });
    let bench = &app.mocap;
    let line = |area: Area, colour: [f32; 4], words: &str| {
        let ([x, y], _) = area.corners();
        text(ui, &theme::paint(), x, y, area.height(), area.width(), colour, words);
    };
    pane.top(size::CAPTION_LINE, |area| line(area, t::DIM, if busy { "Space or walk out of view" } else { "Space, then five to get ready" }));
    let (long, frames) = match bench.taken().filter(|_| !busy) {
        Some(taken) => (taken.length(), taken.take.frames.len()),
        None if recording => (bench.so_far().0 as f32, bench.so_far().1),
        None => (0.0, 0),
    };
    pane.top(BIG, |area| {
        let _font = ui.push_font_with_size(theme::BOLD_FONT.get(), BIG);
        line(area, t::TEXT, &secs(long));
    });
    pane.top(size::CAPTION_LINE, |area| line(area, t::DIM, &format!("{frames} frames")));
    pane.top(size::TOOL, |_| countdown::cells(ui, mocap_desk::Rules::CAMERA.count_in as u32, bench.count()));
}

impl Tracks {
    /// Whether a drag was under way, which is let go of now.
    pub(super) fn let_go(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    /// The bar that is picked, when it is one alone and a foot's.
    pub(super) fn foot(&self) -> Option<usize> {
        let mut picked = self.span.picked.iter();
        match (picked.next(), picked.next()) {
            (Some(Item::Clip(id)), None) if *id < GUESS => Some(*id as usize),
            _ => None,
        }
    }

    /// The recording under way, or the take in front.
    pub(super) fn recording(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let app = &mut *cx.app;
        let busy = app.mocap.busy();
        let recording = matches!(app.mocap.state(), mocap_desk::State::Recording(_));
        pane.left(Len::Is(SIDE_W), |area| stop(ui, app, area));
        let bench = &app.mocap;
        let shown = bench.taken().filter(|_| !busy);
        let lanes = LANES.map(|group| match shown {
            Some(taken) => mocap::busy(&taken.take.frames, group),
            None => mocap::busy(&bench.recorded().cloned().collect::<Vec<_>>(), group),
        });
        let so_far = shown.map_or(bench.so_far().0 as f32, crate::app::mocap::Taken::length);
        // While it records the whole of the longest take is in sight.
        let long = match (shown, &bench.from) {
            (Some(taken), _) => taken.length(),
            (None, Some(crate::app::mocap::From::Video(_))) => bench.so_far().0 as f32,
            _ => mocap_desk::Rules::CAMERA.limit.unwrap_or(30.0) as f32,
        };
        self.seen.head = if recording { bench.so_far().0 as f32 } else { 0.0 };
        let tracks: Vec<Track<'_>> = PARTS
            .iter()
            .zip(&lanes)
            .enumerate()
            .map(|(n, ((name, joints), lane))| {
                let clip = Clip { id: n as u32, from: 0.0, to: so_far, does: "How much it moves. It is flat where the camera did not see it", colour: ink::PERSON, ..Clip::default() };
                let note = match &bench.live {
                    Some(frame) if seen(frame, joints) => "Seen",
                    Some(_) => "Not seen",
                    None => "",
                };
                let clips = if lane.is_empty() { Vec::new() } else { vec![clip] };
                Track { id: n as u32 + 1, icon: Some(Icon::Players), name: *name, note, does: "How much it moves, and whether the camera sees it now", clips, wave: lane, ..Track::default() }
            })
            .collect();
        let timeline = Timeline {
            id: "mocap-seen",
            length: long.max(FRAME),
            clock: Clock::Seconds,
            step: FRAME,
            tracks: &tracks,
            marks: &[],
            range: None,
            snap: false,
            takes: None,
            off: None,
        };
        pane.fill(|area| {
            // It is only looked at: nothing here is moved.
            timeline.show(ui, area.size(), &mut self.seen);
        });
    }

    /// The take in front, and what of it is cleaned over time.
    pub(super) fn timeline(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let app = &mut *cx.app;
        let Some(taken) = app.mocap.taken().cloned() else {
            feedback::empty(ui, "mocap-no-timeline", Icon::Film, "No take in front", "Record one, or pick one under Takes", None, cx.room);
            return;
        };
        let of = Some((app.mocap.name.clone(), taken.id));
        if self.of != of {
            *self = Self { of, ..Self::default() };
        }
        let long = taken.length();
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::TOOLBAR, |head| {
            bar::ground(ui, head.width(), head.height());
            let long_words = app.mocap_solved().map(|s| s.rotations.len()).map(|n| format!("{:.1} s, {n} frames", n as f32 / FPS as f32)).unwrap_or_default();
            let wide = ui.calc_text_size(&long_words)[0].ceil() + space::EDGE + size::TOOL;
            bar::tools(ui, "mocap-timeline-more", head.width(), wide, |end, _| match end {
                bar::End::Left => self.left(ui, app, long),
                bar::End::Right => {
                    bar::word(ui, &long_words);
                    bar::next(ui);
                    if Tool::new("mocap-fit", Icon::Fit, "Show all of it", "Puts the whole take in sight").show(ui) {
                        crate::ui::kit::touch::acted("fit");
                        self.span.fit();
                    }
                }
            });
        });
        if !self.span.scrubbing() {
            self.span.head = app.mocap.head;
            let clean = app.mocap.clean();
            let ends = |c: &Clean| [c.trim_start.unwrap_or(0.0) as f32, c.trim_end.map_or(long, |to| to as f32)];
            self.span.kept = clean.map(ends);
        }
        let Some(solved) = app.mocap_solved() else {
            let why = match app.mocap_rig() {
                Ok(_) => "Working it out on his bones".to_owned(),
                Err(why) => why,
            };
            pane.fill(|area| feedback::empty(ui, "mocap-solving", Icon::Clock, "Not on the character yet", &why, None, area.size()));
            return;
        };
        let hits = pane.fill(|area| self.show(ui, app, &taken.take, &solved, long, area.size())).unwrap_or_default();
        for hit in hits {
            self.hit(ui, app, &solved, long, hit);
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            self.rows(ui, app, &solved, long);
        }
    }

    fn left(&mut self, ui: &Ui, app: &mut App, long: f32) {
        if Tool::new("mocap-start", Icon::ToStart, "To the start", "Puts the playhead on the first frame").key(Bound::Panel("To the start of the take")).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            go(app, 0.0);
        }
        bar::next(ui);
        let (icon, name) = if app.mocap.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if Tool::new("mocap-play", icon, name, "Plays you and him together").key(Bound::Panel("Record, stop, or play the take")).show(ui) {
            toggle(app);
        }
        bar::next(ui);
        if Tool::new("mocap-end", Icon::ToEnd, "To the end", "Puts the playhead on the last frame").key(Bound::Panel("To the end of the take")).show(ui) {
            go(app, long);
        }
        bar::next(ui);
        let bench = &mut app.mocap;
        if Tool::new("mocap-repeat", Icon::Repeat, "Go round", "Starts again at the end").switch(bench.looping).show(ui) {
            bench.looping = !bench.looping;
        }
        bar::gap(ui);
        bar::word(ui, "Speed");
        let words = SPEEDS.map(|s| format!("{s}\u{d7}"));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let shown = format!("{}\u{d7}", bench.speed);
        let on = SPEEDS.iter().position(|s| *s == bench.speed).unwrap_or(SPEEDS.len());
        let tip = Tip::new("Speed", "How fast it plays here. The clip keeps the speed you moved at");
        if let Some(n) = Combo::new("mocap-speed", tip, &shown, SPEED_W).bar().choose(ui, &words, on) {
            bench.speed = SPEEDS[n];
        }
        bar::gap(ui);
        if Tool::new("mocap-snap", Icon::Snap, "Snap", "What is dragged catches on the ends of the others and on the playhead").switch(bench.snap).show(ui) {
            bench.snap = !bench.snap;
        }
        bar::next(ui);
        let does = "Keeps from the first movement to the last, or the part marked on the ruler with Shift. The rest stays in the take";
        if Button::new("mocap-trim", "Trim to the action", does).icon(Icon::Slice).beside_field().key(Bound::Panel("Trim to the action")).show(ui) {
            act(app, &Act::TrimToAction {});
        }
        bar::next(ui);
        if Tool::new("mocap-guess", Icon::Warning, "The next guess", "Goes to the next part the camera did not see").key(Bound::Panel("The next part the camera guessed")).show(ui) {
            next_guess(app);
        }
    }

    fn show(&mut self, ui: &Ui, app: &App, take: &mocap::Take, solved: &Solved, long: f32, room: [f32; 2]) -> Vec<Hit> {
        let clean = app.mocap.clean();
        let by_hand = clean.is_some_and(|c| c.plants.is_some());
        let feet = feet(clean, solved);
        let foot = |foot: Foot| {
            let own = feet.iter().enumerate().filter(move |(_, p)| p.foot == foot);
            own.map(|(n, p)| Clip {
                id: n as u32,
                from: (p.from as f32).max(0.0),
                to: (p.to as f32).min(long),
                name: "Down",
                does: "The foot is on the floor. Drag an end to where it lands or lifts",
                colour: ink::PERSON,
                moves: true,
                trims: [true; 2],
                faint: !p.hold,
                ..Clip::default()
            })
            .collect()
        };
        let guesses = solved.guesses.iter().enumerate().map(|(n, g)| Clip {
            id: GUESS + n as u32,
            from: g.from as f32,
            to: (g.to as f32).max(g.from as f32 + FRAME),
            name: part_words(g.part),
            does: "It was not seen here. The movement goes on from before it to after it",
            colour: t::GOLD,
            warns: true,
            ..Clip::default()
        });
        let count = solved.guesses.len().to_string();
        let note = if by_hand { "by hand" } else { "on the floor" };
        let does = "When it is on the floor. A double click where there is no bar puts it down there";
        let mut tracks = vec![
            Track { id: GUESSED, icon: Some(Icon::Warning), name: "Camera guessed", does: "What it did not see, and when", note: &count, clips: guesses.collect(), ..Track::default() },
            Track { id: LEFT, icon: Some(Icon::Lock), name: "Left foot", does, note, clips: foot(Foot::Left), ..Track::default() },
            Track { id: RIGHT, icon: Some(Icon::Lock), name: "Right foot", does, note, clips: foot(Foot::Right), ..Track::default() },
        ];
        if let Some(clean) = clean
            && self.curves.as_ref().is_none_or(|(of, _)| of != clean)
        {
            self.curves = Some((clean.clone(), mocap::curves(take, clean, &CURVES.map(|(group, ..)| group))));
        }
        let curves: &[Curve] = self.curves.as_ref().map_or(&[], |(_, all)| all);
        let show = app.mocap.show;
        let far = travelled(solved);
        // The faint one lies under the other.
        const INKS: [[f32; 4]; 2] = [t::DIM, t::LINK];
        let (of, inks): (&str, &[[f32; 4]]) = match show {
            Show::Both => ("before and after", &INKS),
            Show::After => ("after", &INKS[1..]),
            Show::Before => ("before", &INKS[..1]),
        };
        for (n, ((group, name, does), curve)) in CURVES.iter().zip(curves).enumerate() {
            let id = FIRST + n as u32;
            let tall = self.tall.contains(&id);
            let lines = match show {
                Show::Both => vec![curve.before.clone(), curve.after.clone()],
                Show::After => vec![curve.after.clone()],
                Show::Before => vec![curve.before.clone()],
            };
            let (icon, note) = if *group == Group::Travel { (Icon::Move, far.as_str()) } else { (Icon::Bone, "") };
            tracks.push(Track { id, icon: Some(icon), name, does, note, under: of, folds: Some(tall), high: if tall { self.high.get(&id).copied().unwrap_or(CURVE) } else { 0.0 }, lines, inks, ..Track::default() });
        }
        let timeline = Timeline {
            id: "mocap-timeline",
            length: long.max(FRAME),
            clock: Clock::Seconds,
            step: FRAME,
            tracks: &tracks,
            marks: &[],
            range: app.mocap.range,
            snap: app.mocap.snap,
            takes: None,
            off: None,
        };
        timeline.show(ui, room, &mut self.span)
    }

    fn hit(&mut self, ui: &Ui, app: &mut App, solved: &Solved, long: f32, hit: Hit) {
        match hit {
            Hit::Head { at, .. } => go(app, at),
            Hit::Play => toggle(app),
            Hit::High { track, high } => { self.high.insert(track, high); }
            Hit::Folded(id) => {
                if !self.tall.remove(&id) {
                    self.tall.insert(id);
                }
            }
            Hit::Kept { part: [from, to], .. } => {
                let run = Some(app.mocap.run());
                let done = app.mocap_clean("Trim", run, |c| (c.trim_start, c.trim_end) = (Some(from.into()), Some(to.into())));
                super::told(app, done);
                self.held = true;
            }
            Hit::Range(range) => app.mocap.range = range.filter(|[a, b]| b - a >= FRAME && !(*a <= 0.0 && *b >= long)),
            Hit::Trimmed { clip, from, to, .. } => self.edit(app, solved, "Move a foot", |plants| {
                if let Some(plant) = plants.get_mut(clip as usize) {
                    (plant.from, plant.to) = (from.into(), to.into());
                }
            }),
            Hit::Moved { clips, .. } => self.edit(app, solved, "Move a foot", |plants| {
                for (id, at) in clips {
                    if let Some(plant) = plants.get_mut(id as usize) {
                        let at = f64::from(at);
                        (plant.from, plant.to) = (at, at + plant.to - plant.from);
                    }
                }
            }),
            Hit::AddKey { track: track @ (LEFT | RIGHT), at, .. } => self.put_down(app, solved, track, at),
            Hit::Delete => self.lift(app, solved),
            Hit::Open(Item::Clip(id)) if id >= GUESS => {
                if let Some(guess) = solved.guesses.get((id - GUESS) as usize) {
                    go(app, guess.from as f32);
                }
            }
            Hit::Menu { on, at, anchor } => {
                self.menu = (on, at);
                menu::open_at(ui, MENU, anchor);
            }
            // Nothing here folds, fades, is muted or takes a thing dropped.
            _ => {}
        }
    }

    /// Change when the feet are down, one step for a whole drag.
    fn edit(&mut self, app: &mut App, solved: &Solved, name: &str, change: impl FnOnce(&mut Vec<Plant>)) {
        let run = Some(app.mocap.run());
        let done = app.mocap_clean(name, run, |clean| change(in_hand(clean, solved)));
        super::told(app, done);
        self.held = true;
    }

    /// A foot is on the floor for a while from `at`, where it was not.
    fn put_down(&mut self, app: &mut App, solved: &Solved, track: u32, at: f32) {
        let foot = if track == LEFT { Foot::Left } else { Foot::Right };
        let from = f64::from(at);
        // Until it is down again anyway.
        let feet = feet(app.mocap.clean(), solved);
        let next = feet.iter().filter(|p| p.foot == foot && p.from > from).map(|p| p.from).fold(from + 0.3, f64::min);
        self.edit(app, solved, "Put a foot down", |plants| plants.push(Plant { foot, from, to: next, ..Plant::default() }));
    }

    /// The bars picked are off the floor.
    fn lift(&mut self, app: &mut App, solved: &Solved) {
        let gone: BTreeSet<usize> = self.span.picked.iter().filter_map(|i| if let Item::Clip(id) = i { Some(*id as usize) } else { None }).filter(|n| *n < GUESS as usize).collect();
        if gone.is_empty() {
            app.mocap.said = Some(Err("Pick a green bar first".to_owned()));
            return;
        }
        self.edit(app, solved, "Lift a foot", |plants| {
            let mut n = 0;
            plants.retain(|_| {
                n += 1;
                !gone.contains(&(n - 1))
            });
        });
        self.span.picked.clear();
    }

    fn rows(&mut self, ui: &Ui, app: &mut App, solved: &Solved, long: f32) {
        let (on, at) = self.menu;
        let feet = feet(app.mocap.clean(), solved);
        let bar = on.and_then(|i| if let Item::Clip(id) = i { feet.get(id as usize).map(|p| (id, p.hold)) } else { None });
        let none = bar.is_none().then_some("Right click a green bar for this");
        let hold = bar.is_some_and(|(_, hold)| hold);
        if MenuRow::new("mocap-hold", "Hold it still").does("The foot does not slide while it is down").check(hold).off(none).show(ui)
            && let Some((id, hold)) = bar
        {
            self.edit(app, solved, "Hold a foot", |plants| {
                if let Some(plant) = plants.get_mut(id as usize) {
                    plant.hold = !hold;
                }
            });
        }
        if MenuRow::new("mocap-lift", "Lift it").does("The foot is not on the floor here").icon(Icon::Delete).off(none).show(ui)
            && let Some((id, _)) = bar
        {
            self.span.picked = BTreeSet::from([Item::Clip(id)]);
            self.lift(app, solved);
        }
        menu::rule(ui);
        let at = f64::from(at.clamp(0.0, long));
        if MenuRow::new("mocap-from-here", "The clip starts here").does("What is before it stays in the take").icon(Icon::ToStart).show(ui) {
            let done = app.mocap_clean("Trim", None, |c| c.trim_start = Some(at));
            super::told(app, done);
            self.held = true;
        }
        if MenuRow::new("mocap-to-here", "The clip ends here").does("What is after it stays in the take").icon(Icon::ToEnd).show(ui) {
            let done = app.mocap_clean("Trim", None, |c| c.trim_end = Some(at));
            super::told(app, done);
            self.held = true;
        }
        menu::rule(ui);
        let found = app.mocap.clean().is_none_or(|c| c.plants.is_none()).then_some("They are as they were found");
        if MenuRow::new("mocap-find-feet", "Find the feet again").does("Forgets what was moved by hand").icon(Icon::Refresh).off(found).show(ui) {
            let done = app.mocap_clean("Find the feet again", None, |c| c.plants = None);
            super::told(app, done);
            self.held = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_far_he_is_taken_is_across_the_ground() {
        let root = vec![[0.0, 0.0, 0.0], [0.3, 0.4, 9.0], [0.1, 0.0, 0.0]];
        let solved = Solved { name: String::new(), fps: FPS, root, rotations: Vec::new(), guesses: Vec::new(), plants: Vec::new() };
        assert_eq!(travelled(&solved), "0.5 units");
    }

    #[test]
    fn the_feet_found_are_kept_when_one_is_moved_by_hand() {
        let plant = |foot, from| Plant { foot, from, to: from + 0.5, ..Plant::default() };
        let solved = Solved { name: String::new(), fps: FPS, root: Vec::new(), rotations: Vec::new(), guesses: Vec::new(), plants: vec![plant(Foot::Left, 0.0), plant(Foot::Right, 1.0)] };
        let mut clean = Clean::default();
        in_hand(&mut clean, &solved)[1].to = 2.0;
        let plants = clean.plants.unwrap();
        assert_eq!((plants.len(), plants[0].to, plants[1].to), (2, 0.5, 2.0));
    }
}
