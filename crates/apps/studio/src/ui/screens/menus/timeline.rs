//! What moves (docs/apps/studio/design/hud-ui.md, "Moments"): the moment of
//! the screen or the HUD that is picked, a track to a piece, played, gone
//! through by hand and, where a tag holds its keys, changed.

use dear_imgui_rs::Ui;

use std::collections::BTreeMap;

use crate::app::menus::moments::{Line, Moment, Motion, SPEEDS};
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::animation::{TICKS_PER_SECOND, Transition};
use crate::app::screen_kit::ui_kit::preview::MENU_MAP;
use crate::app::ui_screens::edit::EditAction;
use crate::app::ui_screens::edit::tracks::Part;
use crate::app::ui_screens::ingame::SHARED_MAP;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::timeline::{Clip, Clock, Hit, Item, Key, Span, Switch, Timeline, Track, ink};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const MOMENT_W: f32 = size::MENU_MOMENT;
const SPEED_W: f32 = size::MENU_SPEED;
const NUMBER_W: f32 = size::FACT_LABEL[0];
/// How tall a track with a curve is.
const HIGH: f32 = size::WAVE_TRACK;
/// Room for this many keys in the numbers of a track's.
const KEYS: u32 = 1000;

#[derive(Default)]
pub(super) struct Moving {
    span: Span,
    /// What the span is of.
    of: Option<(Front, Moment)>,
    /// How tall the tracks are that were dragged taller or lower.
    high: BTreeMap<u32, f32>,
    /// A number is being changed: letting go of it ends the step.
    changing: bool,
}

/// The way a line's key is numbered in the timeline.
fn key_id(line: usize, n: usize) -> u32 {
    line as u32 * KEYS + n as u32
}

/// How far a track moves its piece, in words.
fn slides(line: &Line) -> String {
    let far = |axis: usize| line.keys.iter().map(|k| k.shift[axis]).max_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.0);
    let (across, up) = (far(0), far(1));
    let mut words = Vec::new();
    if across.abs() >= 0.5 {
        words.push(format!("{:.0} {}", across.abs(), if across > 0.0 { "right" } else { "left" }));
    }
    if up.abs() >= 0.5 {
        words.push(format!("{:.0} {}", up.abs(), if up > 0.0 { "up" } else { "down" }));
    }
    if words.is_empty() { "Fades".to_owned() } else { format!("From {}", words.join(", ")) }
}

fn edit(line: &Line, part: Part, to: f32) -> Option<Action> {
    Some(Action::UiEdit(EditAction::SetTrack { place: line.place?, part, to, merge: true }))
}

/// How long the period is with the bar of `line` ending at `to` seconds.
fn period(line: &Line, to: f32) -> f32 {
    let was = (line.to - line.from).max(0.001);
    (line.period_ms * (to - line.from) / was).max(1.0)
}

/// Keep the action whole even when the explanation only fits in its tooltip.
fn map_prompt(ui: &Ui, app: &mut App, actions: &mut Vec<Action>, tag: &str, map: &str, why: &str, width: f32) {
    let (label, does) = match map {
        SHARED_MAP => ("Open a level", "Choose a level on Home to edit its copy of this animation"),
        MENU_MAP => ("Open main menu map", "Opens this screen in the main menu map so you can edit its animation"),
        _ => ("Open map", "Opens this screen in its map so you can edit its animation"),
    };
    let button = Button::new("ui-animation-open-map", label, does).key(Bound::Focused("Return"));
    let room = width - button.natural(ui) - bar::GAP - size::TOOL;
    bar::pane_tools(ui, width, 0.0, |end| {
        if end == bar::End::Right {
            return;
        }
        if bar::centred(ui, size::button(), || button.show(ui)) {
            if map == SHARED_MAP {
                if let Err(why) = app.open_page("home") {
                    app.error(why);
                }
            } else {
                app.menus_open_map(tag, map, actions);
            }
        }
        if ui.calc_text_size(why)[0] <= room {
            bar::gap(ui);
            bar::said(ui, why);
            tips::last(ui, &Tip::new("Preview only", does).note(&format!("{map}.map\n{tag}")));
        }
    });
}

pub(super) fn ticks(app: &App, front: &Front) -> Option<String> {
    let way = match (front, app.menus.play.moment(front)?) {
        (Front::Ours(_), Moment::Open) => Transition::Open,
        (Front::Ours(_), Moment::Close) => Transition::Close,
        _ => return None,
    };
    let ticks = way.ticks();
    if app.menus.play.shows {
        let at = (app.menus.play.at * TICKS_PER_SECOND as f32 + 0.001).floor() as u32;
        Some(format!("{} of {ticks} ticks", at.min(ticks)))
    } else {
        Some(format!("{ticks} ticks"))
    }
}

fn timing(front: &Front, moment: Moment) -> &'static str {
    match front {
        Front::Ours(_) if matches!(moment, Moment::Open | Moment::Close) => "Timing set by the kit",
        Front::Ours(_) => "The list sets the timing",
        Front::Menu(_) => "Preview only",
        _ => "The game sets the timing",
    }
}

impl Moving {
    /// Once a frame: the moment goes on whether the pane is up or not.
    pub(super) fn follow(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.menus_advance(cx.ui.io().delta_time());
        if cx.app.menus.play.on || cx.app.menus.walk.going() {
            crate::perf::keep_drawing("menus-moment");
        }
        if self.changing && !cx.ui.is_any_item_active() {
            self.changing = false;
            cx.actions.push(Action::UiEdit(EditAction::Seal));
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>) {
        let (ui, room) = (cx.ui, cx.room);
        let nothing = |title: &str, hint: &str| {
            feedback::empty(ui, "menus-still", Icon::Clip, title, hint, None, room);
        };
        let Some(front) = front else { return nothing("Nothing is picked", "Pick a screen or a HUD to see how it moves") };
        if cx.app.menus_needs_level(front) {
            return nothing("No level is open", "Choose a level to preview the HUD in motion");
        }
        let Some(moment) = cx.app.menus.play.moment(front) else {
            return nothing("Its package moves it", "A HUD of a package names its own moments. They are in State, in Design");
        };
        if self.of.as_ref().is_none_or(|(at, was)| at != front || *was != moment) {
            self.of = Some((front.clone(), moment));
            self.high.clear();
            self.span.picked.clear();
            self.span.fit();
        }
        let motion = cx.app.menus_motion(front);
        let fixed = motion.as_ref().filter(|motion| motion.open_map.is_none()).and_then(|motion| motion.fixed.as_deref())
            .map(|why| (timing(front, moment), why));
        let mut pane = Dock::new(ui, Area::here(ui, room));
        pane.top(size::PANE_TOOLS, |bar| self.bar(cx, front, moment, motion.as_deref(), fixed, bar.width()));
        let Some(motion) = motion.as_deref() else {
            crate::perf::keep_drawing("menus-motion");
            return;
        };
        if fixed.is_none() {
            pane.top(size::PANE_TOOLS, |bar| self.about(cx, front, motion, bar.width()));
        }
        pane.fill(|area| {
            if let Some(why) = &motion.still {
                feedback::empty(ui, "menus-still", Icon::Clip, "Nothing moves", why, None, area.size());
            } else {
                self.tracks(cx, front, motion, area.size());
            }
        });
    }

    fn bar(&mut self, cx: &mut Cx<'_, '_>, front: &Front, moment: Moment, motion: Option<&Motion>, fixed: Option<(&str, &str)>, width: f32) {
        let ui = cx.ui;
        let off = motion.and_then(|m| m.still.as_deref());
        let length = motion.map_or(1.0, |m| m.length);
        let ticks = ticks(cx.app, front).unwrap_or_default();
        let play = &mut cx.app.menus.play;
        let time = if play.shows {
            format!("{:.0} of {:.0} ms", play.at * 1000.0, length * 1000.0)
        } else {
            format!("{:.0} ms", length * 1000.0)
        };
        let words_w = |words: &str| ui.calc_text_size(words)[0].ceil();
        let tools = 2.0 * (size::TOOL + bar::GAP) + bar::NEXT + MOMENT_W + words_w(&time) + 2.0 * space::icon();
        let ends = size::TOOL + bar::NEXT + SPEED_W;
        let lock = size::TOOL + space::icon() + bar::GAP;
        // In a narrow pane the lock alone says it is fixed, and its tooltip why.
        let fixed = fixed.map(|(words, why)| (if tools + lock + words_w(words) + ends + 2.0 * space::EDGE <= width { words } else { "" }, why));
        let right = fixed.map_or(0.0, |(words, _)| lock + words_w(words)) + ends;
        bar::pane_bar(ui, "menus-timeline-more", width, right, |end, _| match end {
            bar::End::Left => {
                let (icon, name, does) =
                    if play.on { (Icon::Pause, "Pause", "Holds it where it is") } else { (Icon::Play, "Play", "Shows it move as it does in the game") };
                if Tool::new("ui-play", icon, name, does).key(Bound::Own("Space")).off(off).show(ui) {
                    play.toggle(length);
                }
                bar::next(ui);
                let rests = (!play.shows).then_some("It is at rest");
                if Tool::new("ui-rest", Icon::Stop, "At rest", "Shows it as it stands once nothing moves").off(rests).show(ui) {
                    play.rest();
                }
                bar::gap(ui);
                let all = Moment::of(front);
                let names: Vec<&str> = all.iter().map(|m| m.words().0).collect();
                let tip = Tip::new("Moment", moment.words().1);
                let on = all.iter().position(|m| *m == moment).unwrap_or(0);
                if let Some(n) = Combo::new("ui-moment", tip, names[on], MOMENT_W).bar().choose(ui, &names, on) {
                    play.pick(all[n]);
                }
                bar::gap(ui);
                let tip = Tip::new("Time", "The playhead and the length of this animation").note(&ticks);
                let _skip = crate::ui::kit::touch::passed_by(ui);
                bar::stated(ui, "menus-time", &tip, &time);
            }
            bar::End::Right => {
                if let Some((words, why)) = fixed {
                    bar::locked(ui, "menus-fixed", &Tip::new("Fixed timing", why), words);
                    bar::gap(ui);
                }
                if Tool::new("ui-round", Icon::Loop, "Again and again", "Starts it over each time it ends").switch(play.round).show(ui) {
                    play.round = !play.round;
                }
                bar::next(ui);
                let tip = Tip::new("Speed", "How fast it goes by");
                let on = SPEEDS.iter().position(|(speed, _)| *speed == play.speed).unwrap_or(2);
                if let Some(n) = Combo::new("ui-speed", tip, SPEEDS[on].1, SPEED_W).bar().choose(ui, &SPEEDS.map(|(_, words)| words), on) {
                    play.speed = SPEEDS[n].0;
                }
            }
        });
    }

    /// The numbers of what is picked, or why there are none.
    fn about(&mut self, cx: &mut Cx<'_, '_>, front: &Front, motion: &Motion, width: f32) {
        let ui = cx.ui;
        if let (Front::Menu(tag), Some(map), Some(why)) = (front, &motion.open_map, &motion.fixed) {
            return map_prompt(ui, cx.app, cx.actions, tag, map, why, width);
        }
        let mut acts = Vec::new();
        let mut one = self.span.picked.iter();
        let picked = one.next().copied().filter(|_| one.next().is_none());
        bar::pane_tools(ui, width, 0.0, |end| {
            if end == bar::End::Right {
                return;
            }
            let words = |words: &str| {
                let shown = crate::ui::kit::words::fit(ui, words, width - 2.0 * size::TOOL);
                bar::said(ui, &shown);
            };
            let of = match picked {
                Some(Item::Key(id)) => Some(((id / KEYS) as usize, Some((id % KEYS) as usize))),
                Some(Item::Track(id) | Item::Clip(id)) => Some((id as usize, None)),
                None => None,
            };
            let Some((line, key)) = of.and_then(|(n, key)| Some((motion.lines.get(n)?, key))) else {
                return words("Pick a key to say what shows and where the piece is. Drag the end of a bar to change how long it takes");
            };
            let mut number = |id: &str, tip: Tip<'_>, unit: &str, ends: [f32; 2], decimals: usize, mut value: f32, part: Part, share: f32| {
                bar::word(ui, tip.name);
                bar::next(ui);
                if bar::centred(ui, size::FIELD, || Number::new(id, tip, NUMBER_W).step(1.0, decimals).ends(ends).unit(unit).show(ui, &mut value)) {
                    acts.extend(edit(line, part, value / share));
                }
                bar::gap(ui);
            };
            match key.and_then(|n| line.keys.iter().find(|k| k.n == n)) {
                Some(key) => {
                    number("ui-key-shows", Tip::new("Shows", "How much of the piece shows at this key"), "%", [0.0, 100.0], 0, key.alpha * 100.0, Part::Alpha(key.n), 100.0);
                    number("ui-key-right", Tip::new("Right", "How far right of its place the piece is at this key"), "px", [-640.0, 640.0], 1, key.shift[0], Part::Right(key.n), 1.0);
                    number("ui-key-up", Tip::new("Up", "How far over its place the piece is at this key"), "px", [-480.0, 480.0], 1, key.shift[1], Part::Up(key.n), 1.0);
                }
                None => number("ui-takes", Tip::new("Takes", "How long it moves. Its keys stay evenly spaced over it"), "ms", [1.0, 2000.0], 0, line.period_ms, Part::Period, 1.0),
            }
            if line.shared > 1 {
                bar::said(ui, &format!("{} pieces move with it", line.shared));
            }
        });
        self.changing |= !acts.is_empty();
        cx.actions.extend(acts);
    }

    fn tracks(&mut self, cx: &mut Cx<'_, '_>, front: &Front, motion: &Motion, room: [f32; 2]) {
        let ui = cx.ui;
        let fixed = motion.fixed.as_deref();
        let alone = cx.app.menus.play.alone.clone();
        let notes: Vec<[String; 3]> = motion
            .lines
            .iter()
            .map(|line| {
                let takes = format!("{:.0} ms", (line.to - line.from) * 1000.0);
                let does = fixed.map_or_else(|| line.does.clone(), |why| format!("{}. {why}", line.does));
                [takes, does, if line.keys.is_empty() { String::new() } else { slides(line) }]
            })
            .collect();
        let ends: Vec<[&str; 2]> = motion.lines.iter().map(|line| [line.top.as_str(), "0"]).collect();
        let colour = if matches!(front, Front::Hud(_)) { ink::LIGHT } else { ink::PICTURE };
        let tracks: Vec<Track<'_>> = motion
            .lines
            .iter()
            .enumerate()
            .zip(&notes)
            .map(|((n, line), [takes, does, under])| {
                let id = n as u32;
                let clip = Clip { id, from: line.from, to: line.to, name: "", does, colour, trims: [false, fixed.is_none()], faint: fixed.is_some(), ..Clip::default() };
                let keys = if fixed.is_none() { line.keys.iter().map(|k| Key { id: key_id(n, k.n), at: k.at, value: Some(k.alpha.clamp(0.0, 1.0)) }).collect() } else { Vec::new() };
                let one = line.place.is_some() || line.id.starts_with("value:");
                let switch = one.then(|| Switch { icon: Icon::Spot, on: alone.as_deref() == Some(line.id.as_str()), tip: Tip::new("This one alone", "Moves this one and leaves the others at rest") });
                Track {
                    id,
                    depth: u8::from(line.under),
                    name: &line.name,
                    does,
                    note: takes,
                    under,
                    high: if line.curve.is_empty() { 0.0 } else { self.high.get(&id).copied().unwrap_or(HIGH) },
                    clips: vec![clip],
                    keys,
                    lines: if line.curve.is_empty() { Vec::new() } else { vec![line.curve.clone()] },
                    ends: (!line.curve.is_empty()).then_some(ends[n]),
                    switch,
                    ..Track::default()
                }
            })
            .collect();
        if !self.span.scrubbing() {
            self.span.head = if cx.app.menus.play.shows { cx.app.menus.play.at } else { 0.0 };
        }
        let clock = if motion.length < 1.5 { Clock::Millis } else { Clock::Seconds };
        let hits = Timeline { id: "menus-line", length: motion.length, clock, step: 0.0, tracks: &tracks, marks: &[], range: cx.app.menus.play.range, snap: false, takes: None, off: None }.show(ui, room, &mut self.span);
        for hit in hits {
            match hit {
                Hit::Head { at, .. } => cx.app.menus.play.hold(at.min(motion.length)),
                Hit::Play => cx.app.menus.play.toggle(motion.length),
                Hit::Range(range) => cx.app.menus.play.range = range,
                Hit::Switched(n) => {
                    if let Some(line) = motion.lines.get(n as usize) {
                        let on = alone.as_deref() == Some(line.id.as_str());
                        cx.app.menus.play.alone = (!on).then(|| line.id.clone());
                    }
                }
                Hit::Picked => self.pick(cx, front, motion),
                Hit::High { track, high } => { self.high.insert(track, high); }
                Hit::Trimmed { clip, to, .. } => {
                    if let Some(line) = motion.lines.get(clip as usize) {
                        self.changing = true;
                        cx.actions.extend(edit(line, Part::Period, period(line, to)));
                    }
                }
                // Its keys are evenly spaced: a key goes up and down alone.
                Hit::KeysMoved { keys, .. } => {
                    for key in keys {
                        let of = motion.lines.get((key.id / KEYS) as usize);
                        if let (Some(line), Some(to)) = (of, key.value) {
                            self.changing = true;
                            cx.actions.extend(edit(line, Part::Alpha((key.id % KEYS) as usize), to));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The piece of the track that is picked is the one of the page.
    fn pick(&self, cx: &mut Cx<'_, '_>, front: &Front, motion: &Motion) {
        let Some(line) = self.span.picked.iter().next().and_then(|item| {
            let n = match item {
                Item::Track(n) | Item::Clip(n) => *n,
                Item::Key(n) => *n / KEYS,
            };
            motion.lines.get(n as usize)
        }) else {
            return;
        };
        let there = cx.app.pieces(front).is_some_and(|all| all.iter().any(|p| p.id == line.id));
        if there && cx.app.piece_picked(front).as_deref() != Some(line.id.as_str()) {
            cx.actions.push(App::piece_pick(front, Some(&line.id)));
        }
    }
}

/// Space plays, from anywhere on the page.
pub(super) fn keys(ui: &Ui, cx: &mut Cx<'_, '_>, front: Option<&Front>) {
    let Some(front) = front else { return };
    if ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::Space, false)
        && let Some(motion) = cx.app.menus_motion(front).filter(|m| m.still.is_none())
    {
        cx.app.menus.play.toggle(motion.length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::menus::moments::Key as At;
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::{Condition, Key as Input};
    use scenario_edit::fixture;

    #[test]
    fn open_map_unlocks_the_screen_from_the_animation_bar() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([560.0, 130.0], 1.0).unwrap();
        let dir = crate::app::map_cards_tests::Temp::new("animation-map");
        std::fs::write(dir.0.join("mainmenu.map"), fixture::fixture_with_screen()).unwrap();

        // The fixture has a screen tag but no disc artwork. Draw just the
        // animation bar, using the same tag document and opener as the page.
        let frame = |h: &mut Headless, app: &mut App, focus: bool| {
            let mut motion = Motion::default();
            app.menus_track_access(fixture::SCREEN_TAG, &mut motion);
            let mut actions = Vec::new();
            h.draw(|ui| {
                crate::ui::kit::begin_frame(ui);
                ui.window("Animation").position([0.0; 2], Condition::Always).size([550.0, 120.0], Condition::Always).build(|| {
                    if let (Some(map), Some(why)) = (&motion.open_map, &motion.fixed) {
                        assert_eq!(why, "Open the map to edit this animation.");
                        if focus {
                            crate::ui::kit::keys::take();
                            ui.set_keyboard_focus_here();
                            ui.set_nav_cursor_visible(true);
                        }
                        map_prompt(ui, app, &mut actions, fixture::SCREEN_TAG, map, why, 510.0);
                    }
                });
                crate::ui::kit::end_frame(ui);
            }).unwrap();
            for action in actions {
                app.dispatch(action);
            }
        };
        let button = "Open main menu map###ui-animation-open-map";
        for keyboard in [false, true] {
            let mut app = App::new();
            app.set_data_root(dir.0.join("data"));
            app.dispatch(Action::OpenSource(dir.0.clone()));
            app.dispatch(Action::UiPick(crate::app::Pick::retail(fixture::SCREEN_TAG)));
            assert_eq!(app.loaded_map(), None);
            frame(&mut h, &mut app, keyboard);
            frame(&mut h, &mut app, false);
            let (_, at) = h.scene.find(button).unwrap();
            if !keyboard {
                h.mouse(at, false);
                frame(&mut h, &mut app, false);
            }
            for down in [true, false] {
                if keyboard {
                    h.hold(Input::Enter, down);
                } else {
                    h.mouse(at, down);
                }
                frame(&mut h, &mut app, false);
            }
            assert_eq!(app.loaded_map(), Some(MENU_MAP));
            assert_eq!(app.ui_retail_tag(fixture::SCREEN_TAG), Ok(fixture::id(4)));
            assert_eq!(app.ui_tracks_off(), None);
            assert_eq!(app.front_doc(), Some(crate::app::shell::Doc::Tag(fixture::id(4))));
            frame(&mut h, &mut app, false);
            assert!(h.scene.find(button).is_err());
        }
    }

    fn line() -> Line {
        let key = |n, alpha, shift| At { n, at: n as f32 * 0.1, alpha, shift };
        Line { from: 0.1, to: 0.3, period_ms: 200.0, keys: vec![key(0, 0.0, [-20.0, 0.0]), key(1, 1.0, [0.0, 0.0])], ..Line::default() }
    }

    #[test]
    fn a_track_says_where_its_piece_comes_from() {
        assert_eq!(slides(&line()), "From 20 left");
        assert_eq!(slides(&Line::default()), "Fades");
    }

    #[test]
    fn the_end_of_a_bar_is_how_long_it_takes() {
        assert!((period(&line(), 0.5) - 400.0).abs() < 0.01);
        assert_eq!(period(&line(), 0.0), 1.0, "it takes some time");
    }
}
