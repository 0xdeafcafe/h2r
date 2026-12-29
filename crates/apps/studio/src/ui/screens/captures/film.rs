//! A film: the game's own picture of it, the camera, and at the foot its
//! timeline with the kills and the clips. What is played is
//! `app::films::Player`'s, which `theater.*` and the film API ask too.
//! The timeline works with nothing played: a clip can be marked, moved and
//! saved from the film's file alone.

use std::collections::BTreeSet;
use std::time::Instant;

use agent_proto::theater::CameraMode;
use dear_imgui_rs::{Key as K, Ui};

use super::command::{Ask, NOT_PLAYING};
use super::parts::Thing;
use super::pressed;
use crate::app::films::{self, CameraRequest, ClipRow, FilmOp, FilmRow, Key, Phase, SPEEDS};
use crate::app::{Action, App};
use crate::play::pane_size;
use crate::play::picture::State;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tabs;
use crate::ui::kit::timeline::{self, Clock, Hit, Item, Span, Timeline, Track, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cell, Cx};

const MENU: &str = "##captures-line-menu";
const SPEED_W: f32 = size::VALUE_ROW_INLINE;
/// The numbers of the timeline's two tracks.
const KILLS: u32 = 1;
const CLIPS: u32 = 2;
/// How long before a kill a press on it goes, s.
const BEFORE: f32 = 3.0;
/// How far the free camera goes in a second, and with Shift.
const WALK: f32 = 4.0;
const RUN: f32 = 12.0;
/// How often the free camera's moves are sent.
const EVERY_MS: u128 = 50;

const CAMERAS: [(CameraMode, &str, &str); 3] = [
    (CameraMode::Free, "Free", "Goes where you take it: drag to look, W A S D to move, Q and E for down and up"),
    (CameraMode::Follow, "Follow", "Stays behind the player picked beside it"),
    (CameraMode::FirstPerson, "First person", "Sees what the player picked beside it sees"),
];

/// Where the film is, as the page shows it.
struct Now {
    tick: u64,
    length: u64,
    tps: f32,
    /// The session has this film and answers.
    live: bool,
    paused: bool,
}

impl Now {
    fn of(app: &App, f: &FilmRow) -> Self {
        let player = &app.films.player;
        let live = app.films.plays(&f.path) && player.phase == Phase::Playing;
        let (tick, length) = if live { player.position() } else { (0, f.length_ticks.max(1)) };
        let paused = player.state.as_ref().is_none_or(|s| s.paused);
        Self { tick, length, tps: f32::from(f.tps.max(1)), live, paused: !live || paused }
    }

    fn secs(&self, tick: u64) -> f32 {
        tick as f32 / self.tps
    }

    fn tick(&self, secs: f32) -> u64 {
        ((f64::from(secs) * f64::from(self.tps)).round().max(0.0) as u64).min(self.length)
    }
}

/// What the free camera is still to be sent.
#[derive(Default)]
struct Hand {
    look: [f32; 2],
    go: [f32; 3],
    sent: Option<Instant>,
}

pub(super) struct Film {
    /// The film the rest is of.
    of: std::path::PathBuf,
    span: Span,
    /// The part marked for a clip, s.
    mark: Option<[f32; 2]>,
    /// The tick asked for, until the game answers after it was.
    aim: Option<(u64, Instant)>,
    /// The bar in hand, where it is now.
    held: Option<(Key, [f32; 2])>,
    hand: Hand,
    /// What the timeline's menu is about.
    on: Option<Key>,
}

impl Default for Film {
    fn default() -> Self {
        Self {
            of: std::path::PathBuf::new(),
            span: Span::film(),
            mark: None,
            aim: None,
            held: None,
            hand: Hand::default(),
            on: None,
        }
    }
}

/// The part marked when `now` becomes its start (`end` 0) or its end (1).
fn marked(was: Option<[f32; 2]>, now: f32, end: usize, length: f32) -> [f32; 2] {
    let [from, to] = was.unwrap_or([0.0, length]);
    match end {
        0 => [now, if to > now { to } else { length }],
        _ => [if from < now { from } else { 0.0 }, now],
    }
}

/// `1`, `0.25`: a speed as it is written.
fn speed_words(speed: f64) -> String {
    format!("{speed} \u{d7}")
}

impl Film {
    /// Take over the film `f` and where it is. Once a frame.
    pub(super) fn follow(&mut self, app: &App, f: &FilmRow) {
        if self.of != f.path {
            *self = Self { of: f.path.clone(), ..Self::default() };
        }
        let now = Now::of(app, f);
        if !now.live || self.span.scrubbing() {
            return;
        }
        let answered = app.films.player.state_at;
        self.aim.take_if(|(_, asked)| answered.is_some_and(|at| at > *asked));
        let seeking = app.films.player.seeking().map(|s| s.target);
        let tick = self.aim.map(|a| a.0).or(seeking).unwrap_or(now.tick);
        self.span.head = now.secs(tick);
    }

    /// Go to `secs`. Only the place moves while nothing is played.
    fn go(&mut self, app: &mut App, f: &FilmRow, secs: f32) {
        let now = Now::of(app, f);
        let to = now.tick(secs);
        self.span.head = now.secs(to);
        if !now.live || to == now.tick {
            return;
        }
        // Past the clip that plays, the film is watched as a whole again.
        app.films.player.clip.take_if(|c| !(c.clip.from_tick..=c.clip.to_tick).contains(&to));
        self.aim = Some((to, Instant::now()));
        app.film_op(if now.paused && to == now.tick + 1 { FilmOp::Step(1) } else { FilmOp::Seek(to) });
    }

    fn jump(&mut self, app: &mut App, f: &FilmRow, by: f32) {
        self.go(app, f, (self.span.head + by).max(0.0));
    }

    /// Play or pause it, or start its game.
    fn toggle(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) {
        let now = Now::of(cx.app, f);
        if now.live {
            cx.app.film_op(if now.paused { FilmOp::Play } else { FilmOp::Pause });
        } else if play_off(cx.app, f).is_none() {
            cx.actions.push(Action::OpenFilm(f.path.clone()));
        }
    }

    fn camera(&mut self, app: &mut App, f: &FilmRow, mode: CameraMode, who: Option<String>) {
        if Now::of(app, f).live {
            let who = who.or_else(|| watched(app, f));
            if mode == CameraMode::Free || who.is_some() {
                app.film_op(FilmOp::Camera(CameraRequest::mode(mode, who.filter(|_| mode != CameraMode::Free))));
            }
        }
    }

    fn speed(&mut self, app: &mut App, f: &FilmRow, step: isize) {
        let at = SPEEDS.iter().position(|s| *s == speed_of(app)).unwrap_or(2);
        let to = at.saturating_add_signed(step).min(SPEEDS.len() - 1);
        if to != at && Now::of(app, f).live {
            app.film_op(FilmOp::Speed(SPEEDS[to]));
        }
    }

    fn mark_here(&mut self, f: &FilmRow, end: usize) {
        let length = f.length_ticks as f32 / f32::from(f.tps.max(1));
        self.mark = Some(marked(self.mark, self.span.head, end, length));
    }

    /// Why no clip can be saved.
    fn save_off(&self) -> Option<&'static str> {
        match self.mark {
            None => Some("Set where it starts and ends first"),
            Some([a, b]) => (a >= b).then_some("It ends before it starts"),
        }
    }

    fn save(&mut self, app: &mut App, f: &FilmRow) {
        let Some([a, b]) = self.mark.filter(|_| self.save_off().is_none()) else { return };
        let now = Now::of(app, f);
        match app.films.add_clip(&f.path, now.tick(a), now.tick(b), None) {
            Ok(row) => {
                app.films.pick(Some(Key::of_clip(&row)));
                app.films.notice = Some(format!("Saved {}. Its name is in Properties", row.title()));
                self.mark = None;
            }
            Err(why) => app.error(why),
        }
    }

    /// The film's keys. The timeline has its own for the first of them.
    pub(super) fn press(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow, line: bool) -> Option<Ask> {
        let ui = cx.ui;
        let io = ui.io();
        if io.key_super() || io.key_ctrl() {
            return None;
        }
        if !line {
            if pressed(ui, K::Space) {
                self.toggle(cx, f);
            }
            if pressed(ui, K::Home) {
                self.go(cx.app, f, 0.0);
            }
            if pressed(ui, K::End) {
                self.go(cx.app, f, f32::MAX);
            }
            let frame = 1.0 / f32::from(f.tps.max(1));
            for (key, by) in [(K::Comma, -frame), (K::Period, frame)] {
                if ui.is_key_pressed(key) {
                    self.jump(cx.app, f, by);
                }
            }
            for (key, end) in [(K::I, 0), (K::O, 1)] {
                if pressed(ui, key) {
                    self.mark_here(f, end);
                }
            }
            if pressed(ui, K::F) {
                self.look(cx.app, f);
            }
        }
        if crate::ui::kit::rename::pressed(ui)
            && let Some(key) = cx.app.films.selected()
            && cx.app.films.clips_of(f).iter().any(|clip| Key::of_clip(clip) == *key)
        {
            return Some(Ask::Name(key.clone()));
        }
        // With a clip picked on the timeline, these move the clip.
        if !line || !self.span.picked.iter().any(|i| matches!(i, Item::Clip(_))) {
            for (key, by) in [(K::LeftArrow, -films::JUMP_S), (K::RightArrow, films::JUMP_S)] {
                if ui.is_key_pressed(key) {
                    self.jump(cx.app, f, by as f32);
                }
            }
        }
        for (key, by) in [(K::Minus, -1), (K::Equal, 1)] {
            if pressed(ui, key) {
                self.speed(cx.app, f, by);
            }
        }
        for (key, camera) in [K::Key1, K::Key2, K::Key3].into_iter().zip(CAMERAS) {
            if pressed(ui, key) {
                self.camera(cx.app, f, camera.0, None);
            }
        }
        if pressed(ui, K::T) && cx.app.films.plays(&f.path) {
            cx.app.film_op(FilmOp::Close);
        }
        if pressed(ui, K::X) {
            self.mark = None;
        }
        if pressed(ui, K::C) {
            self.save(cx.app, f);
        }
        if pressed(ui, K::P) && Now::of(cx.app, f).live {
            cx.app.film_op(FilmOp::Screenshot);
        }
        let delete = !line && (pressed(ui, K::Delete) || pressed(ui, K::Backspace));
        if delete { delete_clip(cx.app) } else { None }
    }

    /// Look at the clip that is picked, or at the whole film.
    fn look(&mut self, app: &App, f: &FilmRow) {
        let now = Now::of(app, f);
        let clip = app.films.selected().and_then(|k| app.films.clip_at(k))
            .filter(|c| c.root == f.root && c.clip.film == f.id);
        let sight = clip.map(|c| [now.secs(c.clip.from_tick), now.secs(c.clip.to_tick)]);
        self.span.look(sight.map(|[a, b]| [a - (b - a) * 0.2, b + (b - a) * 0.2]));
    }

    /// The picture, over the whole room.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) {
        let (ui, room) = (cx.ui, cx.room);
        let plays = cx.app.films.plays(&f.path);
        let now = Instant::now();
        let mut shown = None;
        if plays && let Some(picture) = cx.app.pairing.picture.as_mut() {
            picture.show(now);
            picture.poll(now);
            if !matches!(picture.stats(now).state, State::Failed(_)) {
                let on = cx.studio.play.game_view.upload(picture, cx.gpu);
                shown = on.zip(picture.frame().map(|f| [f.width, f.height]));
            }
        }
        let live = shown.is_some();
        let shown = shown.or_else(|| Thing::Film(f.clone()).picture(cx));
        let shape = shown.map_or(room, |(_, px)| pane_size::letterbox(room, px));
        let words = self.words(cx.app, f, live);
        let busy = plays && (!live || cx.app.films.player.seeking().is_some());
        let does = if live { "Click to play or pause it" } else { "Click to watch it. The game plays it on its own level" };
        let tip = Tip::new("The film", does).key(Bound::Panel("Play the film, or pause it"));
        let stage = Stage { id: "captures-film", tip, picture: shown.map(|s| s.0), icon: Icon::Film, words: &words, busy };
        let area = Area::here(ui, room);
        let hit = area.draw(ui, |area| {
            area.stick(Stick::Centre, shape).draw(ui, |picture| stage.show(ui, picture.size()))
        }).flatten();
        let Some(hit) = hit else { return };
        if hit.at.is_some() || (hit.touch.clicked && hit.touch.focused) {
            self.toggle(cx, f);
        }
        let free = cx.app.films.player.state.as_ref().is_some_and(|s| matches!(s.camera, CameraMode::Free | CameraMode::Orbit));
        if live && free {
            self.steer(cx, hit.turn, hit.touch.hovered || hit.touch.held);
        }
    }

    /// The line at the picture's foot: the jump that is made, what it waits
    /// for, or why it stopped.
    fn words(&self, app: &App, f: &FilmRow, live: bool) -> String {
        let player = &app.films.player;
        if let Some(why) = play_off(app, f).filter(|_| !app.films.plays(&f.path)) {
            return why.to_owned();
        }
        if app.films.plays(&f.path) {
            return match (player.seeking(), live) {
                (Some(seek), _) => seek.line(player.tps()),
                (None, true) => String::new(),
                (None, false) if player.phase == Phase::Starting => "The game is starting on the film's level".into(),
                (None, false) => "Waiting for the game's picture".into(),
            };
        }
        match &player.phase {
            Phase::Ended(why) if player.film.as_ref().is_some_and(|p| p.path == f.path) => why.as_ref().map_or_else(|| "The film stopped. Click to watch it again".into(), |w| format!("The film stopped: {w}")),
            _ => "Click to watch it".into(),
        }
    }

    /// The free camera, sent a few times a second.
    fn steer(&mut self, cx: &mut Cx<'_, '_>, turn: [f32; 2], over: bool) {
        let ui = cx.ui;
        let io = ui.io();
        let hand = &mut self.hand;
        // The stage's turn is a model's: the camera's is half as much.
        hand.look = [0, 1].map(|i| hand.look[i] - turn[i] * 0.5);
        if over && !io.want_text_input() && !io.key_super() && !io.key_ctrl() {
            let step = io.delta_time() * if io.key_shift() { RUN } else { WALK };
            let along = |on: K, back: K| f32::from(u8::from(ui.is_key_down(on))) - f32::from(u8::from(ui.is_key_down(back)));
            for (i, by) in [along(K::D, K::A), along(K::W, K::S), along(K::E, K::Q)].into_iter().enumerate() {
                hand.go[i] += by * step;
            }
        }
        if hand.look == [0.0; 2] && hand.go == [0.0; 3] {
            return;
        }
        crate::perf::keep_drawing("film camera");
        if hand.sent.is_none_or(|t| t.elapsed().as_millis() >= EVERY_MS) {
            let request = CameraRequest { mode: CameraMode::Free, player: None, look: hand.look, movement: hand.go };
            *hand = Hand { sent: Some(Instant::now()), ..Hand::default() };
            cx.app.film_op(FilmOp::Camera(request));
        }
    }

    /// The bar over the picture: watch it, who is watched, a picture of it.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) {
        let ui = cx.ui;
        let off = (!Now::of(cx.app, f).live).then_some(NOT_PLAYING);
        let take = Button::new("captures-take", "Take a picture", "Keeps this frame with the level and camera")
            .icon(Icon::Camera).key(Bound::Panel("Take a picture of the film")).off(off);
        bar::tools(ui, "captures-film-more", cx.room[0], take.natural(ui), |end, _| match end {
            bar::End::Left => self.left(cx, f),
            bar::End::Right => {
                if take.show(ui) {
                    cx.app.film_op(FilmOp::Screenshot);
                }
            }
        });
    }

    fn left(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) {
        let ui = cx.ui;
        let stopped = (!cx.app.films.plays(&f.path)).then_some(NOT_PLAYING);
        if Tool::new("captures-stop", Icon::Stop, "Stop the film", "Closes the game that plays it").key(Bound::Panel("Stop the film")).off(stopped).show(ui) {
            cx.app.film_op(FilmOp::Close);
        }
        bar::gap(ui);
        let live = Now::of(cx.app, f).live;
        let mode = camera_of(cx.app);
        let on = CAMERAS.iter().position(|c| c.0 == mode).unwrap_or(1);
        let names: Vec<&str> = f.players.iter().map(|p| p.name.as_str()).collect();
        let camera_off = CAMERAS.map(|(mode, _, _)| {
            if !live {
                Some(NOT_PLAYING)
            } else if mode != CameraMode::Free && names.is_empty() {
                Some("The film does not say who played")
            } else {
                None
            }
        });
        if let Some(n) = tabs::segmented_all(ui, &CAMERAS.map(|c| c.1), &CAMERAS.map(|c| c.2), &camera_off, "captures-camera", on) {
            self.camera(cx.app, f, CAMERAS[n].0, None);
        }
        bar::next(ui);
        let who = watched(cx.app, f);
        let at = names.iter().position(|n| who.as_deref() == Some(*n)).unwrap_or(0);
        let off = if names.is_empty() { Some("The film does not say who played") } else { (!live).then_some(NOT_PLAYING) };
        let tip = Tip::new("Who is watched", "The player the camera follows, or looks through");
        if let Some(n) = Combo::new("captures-who", tip, names.get(at).copied().unwrap_or("Nobody"), size::FILM_PLAYER)
            .bar().icon(Icon::Players).off(off).choose(ui, &names, at)
        {
            let mode = if mode == CameraMode::FirstPerson { mode } else { CameraMode::Follow };
            self.camera(cx.app, f, mode, Some(names[n].to_owned()));
        }
    }

    /// The Timeline pane.
    pub(super) fn timeline(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) -> Option<Ask> {
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let fit = Tool::new("captures-fit", Icon::Fit, "Fit", "Shows the selected clip, or the whole film if no clip is selected")
            .key(Bound::Panel("Show the clip picked, or the whole film"));
        pane.top(size::PANE_TOOLS, |bar| {
            bar::pane_bar(ui, "captures-transport", bar.width(), size::TOOL, |end, _| match end {
                bar::End::Left => self.transport(cx, f),
                bar::End::Right => {
                    if fit.show(ui) {
                        self.look(cx.app, f);
                    }
                }
            });
        });
        let now = Now::of(cx.app, f);
        let clips: Vec<ClipRow> = cx.app.films.clips_of(f).into_iter().cloned().collect();
        let names: Vec<String> = clips.iter().map(ClipRow::title).collect();
        self.pick(cx.app, &clips);
        let place = |c: &ClipRow| match &self.held {
            Some((key, at)) if *key == Key::of_clip(c) => *at,
            _ => [now.secs(c.clip.from_tick), now.secs(c.clip.to_tick)],
        };
        let kills = cx.app.films.player.state.as_ref().filter(|_| now.live).map(|s| s.kills.clone()).unwrap_or_default();
        let kill_count = if now.live { kills.len().to_string() } else { "seen once it plays".into() };
        let clip_count = clips.len().to_string();
        let tracks = [
            Track {
                id: KILLS,
                icon: Some(Icon::Skull),
                name: "Kills",
                does: "Press one to go to a moment before it",
                note: &kill_count,
                keys: kills.iter().enumerate().map(|(n, k)| timeline::Key { id: n as u32, at: now.secs(*k), value: None }).collect(),
                ..Track::default()
            },
            Track {
                id: CLIPS,
                icon: Some(Icon::Clip),
                name: "Clips",
                does: "The parts that are saved. Theater has the same ones",
                note: &clip_count,
                clips: clips
                    .iter()
                    .zip(&names)
                    .enumerate()
                    .map(|(n, (c, name))| timeline::Clip {
                        id: n as u32,
                        from: place(c)[0],
                        to: place(c)[1],
                        name,
                        does: "Drag it to move it, or its ends to show more or less. Double-click to play it",
                        colour: ink::PICTURE,
                        moves: true,
                        trims: [true; 2],
                        ..timeline::Clip::default()
                    })
                    .collect(),
                ..Track::default()
            },
        ];
        let playing = cx.app.films.player.clip.as_ref().filter(|_| cx.app.films.plays(&f.path));
        let range = self.mark.or(playing.map(|p| [now.secs(p.clip.from_tick), now.secs(p.clip.to_tick)]));
        let line = Timeline {
            id: "captures",
            length: now.secs(now.length),
            clock: Clock::Seconds,
            step: 1.0 / now.tps,
            tracks: &tracks,
            marks: &[],
            range,
            snap: true,
            takes: None,
            off: None,
        };
        let hits = pane.fill(|area| line.show(ui, area.size(), &mut self.span)).unwrap_or_default();
        let mut ask = None;
        for hit in hits {
            ask = self.hit(cx, f, &clips, &kills, hit).or(ask);
        }
        self.menu(cx, f).or(ask)
    }

    /// The clip the page has picked is the one picked on the timeline.
    fn pick(&mut self, app: &App, clips: &[ClipRow]) {
        if self.held.is_some() {
            return;
        }
        let lead = clips.iter().position(|c| app.films.selected() == Some(&Key::of_clip(c)));
        self.span.picked.retain(|i| !matches!(i, Item::Clip(_)));
        if let Some(n) = lead {
            self.span.picked = [Item::Clip(n as u32)].into();
        }
    }

    fn hit(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow, clips: &[ClipRow], kills: &[u64], hit: Hit) -> Option<Ask> {
        let now = Now::of(cx.app, f);
        let clip = |id: u32| clips.get(id as usize);
        match hit {
            Hit::Head { at, done: true } => self.go(cx.app, f, at),
            Hit::Picked => {
                let alone = (self.span.picked.len() == 1).then(|| self.span.picked.iter().next().copied()).flatten();
                match alone {
                    Some(Item::Key(n)) => {
                        let at = now.secs(*kills.get(n as usize)?);
                        self.go(cx.app, f, (at - BEFORE).max(0.0));
                        // It can be pressed again.
                        self.span.picked.clear();
                    }
                    Some(Item::Clip(n)) => cx.app.films.pick(clip(n).map(Key::of_clip)),
                    // The film itself again.
                    _ => cx.app.films.pick(Some(Key::File(f.path.clone()))),
                }
            }
            Hit::Moved { clips, done } => {
                let (id, from) = *clips.first()?;
                let row = clip(id)?;
                self.place(cx.app, &now, row, [from, from + now.secs(row.clip.to_tick - row.clip.from_tick)], done);
            }
            Hit::Trimmed { clip: id, from, to, done } => self.place(cx.app, &now, clip(id)?, [from, to], done),
            // I past the end, or O before the start: the other end gives way.
            Hit::Range(Some([a, b])) if a >= b => self.mark_here(f, usize::from(a == self.span.head)),
            Hit::Range(range) => self.mark = range,
            Hit::Open(Item::Clip(n)) => return Some(Ask::Open(Key::of_clip(clip(n)?))),
            Hit::Menu { on, anchor, .. } => {
                self.on = if let Some(Item::Clip(n)) = on { clip(n).map(Key::of_clip) } else { None };
                menu::open_at(cx.ui, MENU, anchor);
            }
            Hit::Play => self.toggle(cx, f),
            Hit::Delete => return delete_clip(cx.app),
            _ => {}
        }
        None
    }

    /// Put a clip somewhere else. It is written once, when it is let go.
    fn place(&mut self, app: &mut App, now: &Now, row: &ClipRow, [from, to]: [f32; 2], done: bool) {
        if !done {
            self.held = Some((Key::of_clip(row), [from, to]));
            return;
        }
        self.held = None;
        let long = now.tick(to).saturating_sub(now.tick(from));
        // Moved past the end it stops there, as long as it was.
        let from = now.tick(from).min(now.length.saturating_sub(long));
        if let Err(why) = app.films.trim_clip(&row.root, &row.clip, from, from + long) {
            app.error(why);
        }
    }

    fn menu(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) -> Option<Ask> {
        let ui = cx.ui;
        let _menu = menu::popup(ui, MENU)?;
        if let Some(key) = self.on.clone() {
            let thing = Thing::at(cx.app, &key)?;
            return super::command::menu(cx, &key, &thing);
        }
        for (id, words, does, label, end) in [
            ("captures-line-in", "Start here", "Marks the start of a clip at the playhead", STARTS, 0),
            ("captures-line-out", "End here", "Marks the end of a clip at the playhead", ENDS, 1),
        ] {
            if MenuRow::new(id, words).does(does).key(Bound::Panel(label)).show(ui) {
                self.mark_here(f, end);
            }
        }
        let save = MenuRow::new("captures-line-save", "Save the clip").icon(Icon::Clip).does("Keeps the part that is marked").key(Bound::Panel(SAVES));
        if save.off(self.save_off()).show(ui) {
            self.save(cx.app, f);
        }
        if MenuRow::new("captures-line-clear", "Forget the marks").does("Nothing is marked any more").key(Bound::Panel("Clear the clip marks")).off(self.mark.is_none().then_some("Nothing is marked")).show(ui) {
            self.mark = None;
        }
        None
    }

    /// The buttons over the timeline.
    fn transport(&mut self, cx: &mut Cx<'_, '_>, f: &FilmRow) {
        let ui = cx.ui;
        let now = Now::of(cx.app, f);
        if Tool::new("captures-start", Icon::ToStart, "To the start", "Goes to the start of the film").key(Bound::Own("Home")).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            self.go(cx.app, f, 0.0);
        }
        bar::next(ui);
        if Tool::new("captures-back", Icon::Back, "Back 10 seconds", "Goes 10 seconds back").key(Bound::Panel("Back 10 seconds")).show(ui) {
            self.jump(cx.app, f, -films::JUMP_S as f32);
        }
        bar::next(ui);
        let (face, name, does) = match (now.live, now.paused) {
            (true, false) => (Icon::Pause, "Pause", "Stops here"),
            (true, true) => (Icon::Play, "Play", "Goes on from here"),
            _ => (Icon::Play, "Watch it", "Starts it in the game, on its own level"),
        };
        if Tool::new("captures-play", face, name, does).key(Bound::Panel("Play the film, or pause it")).off(play_off(cx.app, f).filter(|_| !now.live)).show(ui) {
            self.toggle(cx, f);
        }
        bar::next(ui);
        if Tool::new("captures-on", Icon::Forward, "On 10 seconds", "Goes 10 seconds on").key(Bound::Panel("On 10 seconds")).show(ui) {
            self.jump(cx.app, f, films::JUMP_S as f32);
        }
        bar::gap(ui);
        bar::word(ui, "Speed");
        let words = SPEEDS.map(speed_words);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let on = SPEEDS.iter().position(|s| *s == speed_of(cx.app)).unwrap_or(2);
        let tip = Tip::new("Speed", "How fast it plays. The game runs as fast as it can and no faster").key(Bound::Panel("Play it faster"));
        let off = (!now.live).then_some(NOT_PLAYING);
        if let Some(n) = Combo::new("captures-speed", tip, words[on], SPEED_W).bar().off(off).choose(ui, &words, on) {
            cx.app.film_op(FilmOp::Speed(SPEEDS[n]));
        }
        bar::gap(ui);
        for (id, name, does, label, end) in [
            ("captures-in", "Start here", "Marks the start of a clip at the playhead", STARTS, 0),
            ("captures-out", "End here", "Marks the end of a clip at the playhead", ENDS, 1),
        ] {
            if bar::centred(ui, size::BUTTON, || Button::new(id, name, does).key(Bound::Panel(label)).show(ui)) {
                self.mark_here(f, end);
            }
            bar::next(ui);
        }
        if Tool::new("captures-save", Icon::Save, "Save the clip", "Keeps the part that is marked").key(Bound::Panel(SAVES)).off(self.save_off()).show(ui) {
            self.save(cx.app, f);
        }
    }

    pub(super) fn cells(&self, app: &App, f: &FilmRow) -> Vec<Cell> {
        let now = Now::of(app, f);
        let long = films::clock(f.seconds());
        let at = films::clock(f64::from(self.span.head));
        let words = if now.live && now.paused { format!("Paused at {at}") } else { format!("{at} of {long}") };
        let mut cells = vec![Cell { id: "time", words, does: "Where the film is. Press to go to its start", acts: true }];
        if !now.live {
            return cells;
        }
        let Some(state) = &app.films.player.state else { return cells };
        let who = state.camera_player.as_deref().unwrap_or("nobody");
        let camera = match state.camera {
            CameraMode::Free | CameraMode::Orbit => "Free camera".to_owned(),
            CameraMode::FirstPerson => format!("Through {who}'s eyes"),
            _ => format!("Follows {who}"),
        };
        cells.push(Cell { id: "camera", words: camera, does: "What the film is seen from", acts: false });
        if let Some(reached) = state.speed_reached.filter(|r| *r + 0.05 < state.speed) {
            cells.push(Cell { id: "speed", words: format!("Runs at {reached:.1}\u{d7}"), does: "The speed this machine reaches, under the one asked for", acts: false });
        }
        cells.push(Cell { id: "film-session", words: "Film running".into(), does: "The game has this film open", acts: false });
        cells
    }

    pub(super) fn to_start(&mut self, app: &mut App, f: &FilmRow) {
        self.go(app, f, 0.0);
    }

    /// What the next press does.
    pub(super) fn hint(&self, app: &App, f: &FilmRow) -> String {
        if let Some(why) = play_off(app, f).filter(|_| !app.films.plays(&f.path)) {
            return why.to_owned();
        }
        if let Some(clip) = app.films.player.clip.as_ref().filter(|_| app.films.plays(&f.path)) {
            return if clip.ended { format!("{} has ended. Space plays on", clip.title) } else { format!("Plays {}, and stops at its end", clip.title) };
        }
        match self.mark {
            Some([a, b]) => format!("Marked {} to {}. C saves it as a clip", films::clock(f64::from(a)), films::clock(f64::from(b))),
            None if Now::of(app, f).live => "Space plays. Drag the ends of a clip to trim it. Double-click to play it.".into(),
            None => "Space watches it in the game".into(),
        }
    }
}

/// The rows of the shortcut table the marks have.
pub(super) const STARTS: &str = "A clip starts here";
pub(super) const ENDS: &str = "The clip ends here";
pub(super) const SAVES: &str = "Save the clip that is marked";

/// The clip that is picked goes, and not the film.
fn delete_clip(app: &App) -> Option<Ask> {
    let clip = app.films.selected().filter(|k| k.file().is_none())?;
    Some(Ask::Remove(BTreeSet::from([clip.clone()])))
}

/// Why the film can't be watched.
fn play_off<'a>(app: &App, f: &'a FilmRow) -> Option<&'a str> {
    let starting = app.films.plays(&f.path) && app.films.player.phase == Phase::Starting;
    f.retired.as_deref().or(f.problem.as_deref()).or(starting.then_some("The game is starting"))
}

fn speed_of(app: &App) -> f64 {
    app.films.player.state.as_ref().map_or(1.0, |s| s.speed)
}

fn camera_of(app: &App) -> CameraMode {
    let player = &app.films.player;
    let mode = player.state.as_ref().map(|s| s.camera).or(player.camera.as_ref().map(|c| c.mode)).unwrap_or(CameraMode::Follow);
    if mode == CameraMode::Orbit { CameraMode::Free } else { mode }
}

/// The player the camera is on, or would go to.
fn watched(app: &App, f: &FilmRow) -> Option<String> {
    let player = &app.films.player;
    let now = player.state.as_ref().and_then(|s| s.camera_player.clone());
    let asked = || player.camera.as_ref().and_then(|c| c.player.clone());
    now.or_else(asked).filter(|n| f.players.iter().any(|p| p.name == *n)).or_else(|| f.players.first().map(|p| p.name.clone()))
}

/// The room the picture has, in pixels: the game opens at it.
pub(super) fn pixels(ui: &Ui, room: [f32; 2]) -> [u32; 2] {
    let scale = ui.io().display_framebuffer_scale();
    [0, 1].map(|i| (room[i] * scale[i]).round().clamp(64.0, 8192.0) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_frames_the_selected_clip_without_starting_playback() {
        use crate::app::films::tests::write_film;
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::play::testing::Temp;
        use crate::script::{Button, Step};

        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let temp = Temp::new("captures-fit");
        let root = temp.0.join("data");
        std::fs::create_dir_all(root.join("films")).unwrap();
        let path = root.join("films/long.h2film");
        write_film(&path, "lockout", 30 * 600);
        let mut app = App::new();
        app.set_data_root(root.clone());
        app.films.rescan_now(&root);
        app.dispatch(Action::OpenFilms);
        app.show_film(&path);
        let clip = app.films.add_clip(&path, 30 * 20, 30 * 50, None).unwrap();
        let key = Key::of_clip(&clip);
        app.films.pick(Some(key.clone()));
        h.frames(&mut app, 4).unwrap();
        let width = |h: &Headless| {
            let ([x, _, end, _], _) = h.scene.find("pane-captures-timeline>##captures-clip-0").unwrap();
            end - x
        };
        let full = width(&h);
        let fit = Step::Click("pane-captures-timeline>##captures-fit".into(), Button::Left);
        h.step(&mut app, &fit).unwrap();
        assert_eq!(app.films.selected(), Some(&key));
        assert!(width(&h) > full * 2.0);
        app.films.pick(Some(Key::File(path)));
        h.step(&mut app, &fit).unwrap();
        assert!((width(&h) - full).abs() <= 1.0);
        assert!(app.pairing.requests.is_empty());
    }

    #[test]
    fn a_mark_has_a_start_before_its_end() {
        assert_eq!(marked(None, 4.0, 0, 60.0), [4.0, 60.0]);
        assert_eq!(marked(Some([4.0, 60.0]), 9.0, 1, 60.0), [4.0, 9.0]);
        assert_eq!(marked(Some([4.0, 9.0]), 20.0, 0, 60.0), [20.0, 60.0], "a start past the end takes the rest");
        assert_eq!(marked(Some([4.0, 9.0]), 2.0, 1, 60.0), [0.0, 2.0], "an end before the start takes what is before it");
    }

    #[test]
    fn a_tick_and_its_time_go_there_and_back() {
        let now = Now { tick: 0, length: 100_000, tps: 30.0, live: false, paused: true };
        for tick in [0, 1, 29, 30, 18_360, 99_999] {
            assert_eq!(now.tick(now.secs(tick)), tick);
        }
        assert_eq!(now.tick(f32::MAX), 100_000);
        assert_eq!(speed_words(0.25), "0.25 \u{d7}");
    }
}
