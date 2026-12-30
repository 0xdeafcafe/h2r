//! Guilty Spark on the window (docs/apps/studio/spark.md): where he hangs, when he
//! is drawn, his box and its buttons. What he says and points at is
//! `app::spark`; his shape and his light are `kit::spark`.

use std::io;
use std::time::Instant;

use dear_imgui_rs::{Condition, Key, MouseButton, PopupQueryFlags, StyleVar, Ui, WindowFlags};
use spark_guide::lines::{self, Act, Lost};
use spark_guide::look::Control;
use spark_guide::pace::{Busy, Speaks};
use spark_motion::beam::Rect;
use spark_motion::nest::{self, Nest};
use spark_motion::place::{self, Stand};
use spark_motion::sound::{Moment, Sound};
use spark_motion::{Body, FRAME, Mood, Pose, Shape, Want, pulse};
use spark_portrait::Size;
use spark_portrait::layer::Put;

use super::Studio;
use super::kit::anchored::{self, Anchor, Host};
use super::kit::button::{Button, Tone};
use super::kit::field::{self, TextField};
use super::kit::layout;
use super::kit::icon::Icon;
use super::kit::offer::{Offer, offers};
use super::kit::tips::{Bound, Tip};
use super::kit::tokens::{self as t, size, space};
use super::kit::{bar, menu, pointed, popup_anchor, prose, spark as monitor};
use super::shell::Go;
use crate::app::guide::Does;
use crate::app::shortcuts::Command;
use crate::app::spark::{Spark, Talk};
use crate::viewport::Gpu;
use crate::app::{Action, App};

mod meets;

/// The row that asks him, in Help and on its key.
pub(crate) const ASK: &str = "ask-spark";
/// How wide his words may run, and what is round them in his box.
const BOX: f32 = 296.0;
const PAD: [f32; 2] = [12.0, 10.0];
/// How tall his box is taken to be before it was drawn once.
const BOX_TALL: f32 = 120.0;
/// How fast he comes in sight, a second.
const COMES: f32 = 4.0;
const MENU: &str = "##spark-menu";
/// The one of his place in the status bar.
const PLACE_MENU: &str = "##spark-place-menu";
/// How long nobody has to do with him before he goes home, in seconds.
const QUIET: f32 = 5.0;
/// How near his place the pointer is when he looks out of it, how tall he is
/// then, and how far over the middle of the place.
const NEAR: f32 = 70.0;
const PEEKS: f32 = 46.0;
const OVER: f32 = 42.0;
/// Two presses within this are one double press, in seconds.
const TWICE: f64 = 0.4;
/// How long after its last move a thing let go of was not thrown, in seconds.
const HELD: f64 = 0.08;
/// How long he flickers with what he said, a letter.
const LETTER: f32 = 0.035;
/// How long he waits to say who he is until it is known who can answer for
/// him, in seconds.
const KNOWS: f32 = 4.0;
/// How fast he grows to the size he has on a visit and back, a second.
const GROWS: f32 = 5.0;
/// How fast his light goes out to what he means, a second.
const REACH: f32 = 2.6;

/// How he hangs now.
#[derive(Default)]
pub(super) struct SparkUi {
    portrait: monitor::Portrait,
    body: Body,
    /// What he said last, and for how long he still flickers with it.
    said: String,
    speaks: f32,
    /// The control his light goes to, and how far out it is.
    on: Option<String>,
    out: f32,
    left: f32,
    here: bool,
    /// How much of him is to be seen: he comes up out of nothing.
    seen: f32,
    /// How far he is out of his place in the status bar, and how much of
    /// him shows for it.
    nest: Nest,
    faint: f32,
    /// That place as the bar drew it in this frame, and the middle of the
    /// last one there was.
    place: Option<Rect>,
    from: [f32; 2],
    /// This is a person's own window ([`Studio::spark_comes_out`]).
    own: bool,
    /// A frame was drawn.
    begun: bool,
    /// He has said who he is, whether that could be kept or not.
    greeted: bool,
    /// For how long he has waited to ([`KNOWS`]).
    waited: f32,
    /// A test says whether Reduce Motion is on.
    #[cfg(test)]
    held_still: Option<bool>,
    /// Where he and his box are, and how tall that box is.
    stand: Option<Stand>,
    words_tall: f32,
    /// What he keeps to, and how large he is drawn in it: the page, or the
    /// window while he is beside something round the page.
    room: Rect,
    /// He went off the page, and is not back on it.
    out_there: bool,
    /// The place a page has for him, how tall he is now, and whether he is on
    /// his way to the size he has there or back from it.
    visit: Option<Rect>,
    tall: f32,
    grows: bool,
    size: Option<Size>,
    /// The light that goes out from him as he is drawn, and whether it is
    /// kept off what is read or pressed near him.
    rings: Vec<Shape>,
    hushed: bool,
    /// The window draws him itself ([`Studio::floats_spark`]).
    floats: bool,
    /// When he last moved with no frame built, and how far that took him.
    drifted: Option<Instant>,
    ahead: f32,
    /// His own menu is open.
    menu: bool,
    /// Where on him the button went down, and where he is while somebody
    /// drags him.
    grip: [f32; 2],
    carried: Option<[f32; 2]>,
    /// How fast he is dragged, in points a second, and when he last moved so.
    thrown: [f32; 2],
    moved: f64,
    /// When he was last pressed.
    pressed: Option<f64>,
    /// For how long nobody had to do with him: after [`QUIET`] he goes home.
    quiet: f32,
    /// He looks out of his place, as the pointer is near it. One just put away
    /// does not, until it was elsewhere.
    peeks: bool,
    shy: bool,
    /// The control he was dragged away from: he shines on that one from where
    /// he was put.
    off: Option<String>,
    /// When he makes his sound.
    sound: Sound,
    /// The page the step under way was opened on, so that it is asked once.
    opened: String,
}

impl SparkUi {
    /// Him where the springs have him, whole on the page, or on the way
    /// between there and his place in the bar.
    fn held(&mut self, mut pose: Pose, size: Size) -> (Pose, Size) {
        place::hold(&mut pose, self.room, size.tall);
        self.faint = 1.0;
        if self.nest.is_out() {
            return (pose, size);
        }
        let flight = nest::fly(&mut pose, self.from, self.nest.way());
        self.faint = flight.seen;
        (pose, Size { tall: size.tall * flight.size, ..size })
    }

    /// The rings round him at `pose`: none on the way in and out, and none
    /// over a tip or a menu.
    fn pulses(&mut self, pose: &Pose, tall: f32) {
        self.rings.clear();
        if self.nest.is_out() && !self.hushed {
            self.rings.extend(self.body.pulse().rings().flat_map(|ring| pulse::drawn(ring, pose, tall)));
        }
    }

    /// Him and his rings for the window to draw.
    fn put(&self) -> Option<Put<'_>> {
        let but = self.stand.and_then(|stand| stand.words);
        self.portrait.put(self.shows()).map(|put| Put { rings: &self.rings, but, ..put })
    }

    /// The system's Reduce Motion.
    fn still(&self) -> bool {
        #[cfg(test)]
        if let Some(still) = self.held_still {
            return still;
        }
        host_shell::look().reduced_motion
    }

    /// How much of him shows.
    fn shows(&self) -> f32 {
        self.seen * self.faint
    }
}

/// What [`App::open_page`] calls the page a screen is.
fn page_key(screen: &str) -> &str {
    match screen {
        "cinematic" => "cinematics",
        "game-type" => "rules",
        "menus" => "ui",
        "package" => "packages",
        "rig" => "pose",
        "tag" => "tags",
        other => other,
    }
}

/// `**` is one star in the kit's text.
fn marked(words: &str) -> String {
    words.replace("**", "*")
}

impl Studio {
    /// Once a frame, after every window: follow what was pressed, then draw
    /// him over the page.
    pub(super) fn spark_frame(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) {
        let _t = crate::perf::span("ui.spark");
        let popup = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        let busy = Busy {
            typing: ui.io().want_text_input(),
            dragging: ui.is_mouse_dragging(MouseButton::Left) || self.viewport.looking(),
            dialog: popup || self.viewport.modal_active(),
            playing: app.pairing.input.captured(),
            filming: app.film.videos.running(),
            away: !app.no_window && !app.notices.is_front(),
        };
        let mut screen = pointed::take();
        let page = self.shell.front_id(app);
        // The picture of the level, once there is one, is pressed like a
        // control, and offers no tip.
        if page == "world" && app.frame.world.drawn.is_some() && let Some(area) = self.shell.document_area() {
            let ([x, y], [x1, y1]) = area.corners();
            screen.controls.push(Control {
                id: "level/the-level".to_owned(),
                name: "The level".to_owned(),
                does: "The picture of the level, to press and drag in".to_owned(),
                window: "level".to_owned(),
                rect: [x, y, x1, y1],
                ..Control::default()
            });
        }
        let choices = app.spark.choices();
        app.spark.greets = self.spark.own && !self.spark.greeted && !choices.introduced && app.spark.is_here();
        app.spark_saw(screen, page, busy);
        app.spark.shown_out &= app.frame.assistant.out;
        // He leaves his corner for a page with a place for him while nothing
        // else wants him.
        let visit = app.spark.visits.take().filter(|_| app.spark.free() && self.spark.carried.is_none() && !app.spark.shown_out);
        let left = visit.is_none() && self.spark.visit.is_some();
        self.spark.visit = visit;
        if let Some(id) = app.spark.runs.take() {
            match app.spark_command_off(&id) {
                Some(why) => app.info(why),
                None => self.run_command(ui, app, &id, actions),
            }
        }
        if std::mem::take(&mut app.spark.bring) {
            self.spark_brings(app);
        }
        pointed::forget_windows();

        let guides = matches!(app.spark.talk, Some(Talk::Step | Talk::Next | Talk::Words(_)));
        let out = app.spark.is_here() && !self.spark_rests(ui, app, left) || self.spark.carried.is_some();
        if !out {
            self.spark.sound.gone();
        }
        let veiled = popup && !guides && !self.spark.menu;
        let gone = busy.playing || busy.filming;
        let w = &mut self.spark;
        let cell = w.place.take();
        if let Some([l, t, r, b]) = cell {
            w.from = [(l + r) * 0.5, (t + b) * 0.5];
        }
        let was_in = w.nest.is_in();
        // A picture of a page has him there already: only in a person's own
        // window does he come out as ick starts.
        if !std::mem::replace(&mut w.begun, true) && !w.own {
            w.nest.put(out);
        }
        // There at once, and gone at once.
        let snaps = w.still() || cell.is_none() || busy.away;
        let pointer = ui.io().mouse_pos();
        let within = |at: [f32; 2], by: f32| (pointer[0] - at[0]).hypot(pointer[1] - at[1]) < by;
        let near = within(w.from, NEAR) || w.peeks && w.stand.is_some_and(|stand| within(stand.at, PEEKS * 0.5));
        w.shy &= near;
        let peeks = near && !w.shy && !out && !snaps && !popup && !busy.typing && !busy.dragging && (was_in || w.peeks) || w.peeks && w.menu;
        match self.shell.document_area().filter(|_| !veiled && !gone) {
            Some(room) if out => {
                let ([l, top], [r, b]) = room.corners();
                let room = place::room([l, top, r, b], ui.io().display_size(), size::STATUS);
                self.spark_himself(ui, app, gpu, room, busy, snaps);
            }
            Some(_) if !snaps && (peeks || !was_in) => self.spark_at_home(ui, app, gpu, peeks),
            _ => {
                self.spark.here = false;
                // Put away in a menu, he flies home once that is closed.
                if out || !veiled || gone || snaps {
                    self.spark.nest.unseen(out);
                }
            }
        }
        let w = &mut self.spark;
        if app.spark.greets && w.here && w.nest.is_out() && app.spark.talk.is_none() && !busy.any() {
            w.waited += ui.io().delta_time();
            // He says once how they stand, and not twice.
            if app.spark_knows_minds() || w.waited > KNOWS {
                w.greeted = true;
                let went = app.spark_introduces();
                told(app, went);
            }
        }
        app.spark.may_visit = app.spark.is_here() && app.spark.free() && !app.spark.shown_out && !gone && self.shell.document_area().is_some();
        app.spark.out = !self.spark.nest.is_in();
        if app.spark.out == was_in {
            // The bar was drawn before him, and shows it in the next frame.
            crate::perf::keep_drawing("spark");
        }
    }

    /// Nobody had to do with him for a while, so he is at home until somebody
    /// has. He stays where he was put by hand, and he `left` a page that had a
    /// place for him to go straight there. In a picture of a page he is out.
    fn spark_rests(&mut self, ui: &Ui, app: &App, left: bool) -> bool {
        let w = &mut self.spark;
        let pointer = ui.io().mouse_pos();
        let met = w.here && w.nest.is_out() && !w.peeks
            && w.stand.is_some_and(|stand| (pointer[0] - stand.at[0]).hypot(pointer[1] - stand.at[1]) < w.tall * 0.5);
        let s = &app.spark;
        let busy = s.talk.is_some() || s.guides() || s.thinks() || s.greets || w.visit.is_some() || w.carried.is_some() || met || w.menu && !w.peeks;
        if !w.own || busy || !s.is_here() || s.choices().place.is_some() {
            w.quiet = 0.0;
        } else if left {
            w.quiet = QUIET;
        } else {
            w.quiet = (w.quiet + ui.io().delta_time()).min(QUIET);
        }
        if w.quiet > 0.0 && w.quiet < QUIET && s.is_here() {
            // He alone builds no frame, and it is one that sends him home.
            crate::perf::keep_slow();
        }
        w.quiet >= QUIET
    }

    /// Put away: home from wherever he is, and quiet until he is asked for.
    fn spark_away(&mut self, app: &mut App) {
        (self.spark.shy, self.spark.pressed) = (true, None);
        kept(app, |spark| {
            spark.choose(|c| c.place = None)?;
            spark.speaks(Speaks::Off)
        });
    }

    /// This is a person's own window, and it has just come up: he comes out
    /// of his place in the status bar, and the first time ever he says who he
    /// is. A picture of a page, a test and an ick with no window do not ask.
    pub fn spark_comes_out(&mut self) {
        let w = &mut self.spark;
        (w.own, w.here, w.nest) = (true, false, Nest::default());
    }

    /// The window draws him over its own picture with [`Self::spark_put`],
    /// and between two frames with [`Self::spark_drift`]. Else he is in the
    /// interface's picture.
    pub fn floats_spark(&mut self) {
        self.spark.floats = true;
    }

    /// He is there, drawn by the window, and not held still.
    pub fn spark_floats(&self) -> bool {
        self.spark.here && self.spark.floats && self.spark.body.moves()
    }

    /// Him in the frame just built, where the window draws him.
    pub fn spark_put(&self) -> Option<Put<'_>> {
        let w = &self.spark;
        if !w.here || !w.floats {
            return None;
        }
        w.put()
    }

    /// Him a moment after the last frame, with nothing else built. None
    /// while he is not there or does not move.
    pub fn spark_drift(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Put<'_>> {
        if !self.spark_floats() {
            return None;
        }
        let w = &mut self.spark;
        let size = w.size?;
        let now = Instant::now();
        let dt = w.drifted.replace(now).map_or(FRAME, |was| (now - was).as_secs_f32().min(0.1));
        w.ahead += dt;
        w.seen = (w.seen + dt * COMES).min(1.0);
        let pose = w.body.drift(dt)?;
        let (pose, size) = w.held(pose, size);
        w.pulses(&pose, size.tall);
        w.portrait.again(device, queue, &pose, size);
        w.put()
    }

    /// Bring what the step is about to the front: its page, its pane, and
    /// the part of the pane it is scrolled to. Called again in the next frame
    /// where a page has to draw before what is on it can be found.
    fn spark_brings(&mut self, app: &mut App) {
        let step = app.spark.tour.as_ref().and_then(|tour| tour.now()).map(|step| (step.page.clone(), step.control.clone()));
        if let Some((page, _)) = &step
            && !page.is_empty()
            && *page != app.spark.page
            && self.spark.opened != *page
        {
            self.spark.opened = page.clone();
            match app.open_page(page_key(page)) {
                Ok(()) => {
                    self.shell.go(Go::Document);
                    app.spark.bring = true;
                }
                Err(why) => app.info(why),
            }
            return;
        }
        self.spark.opened.clear();
        match (app.spark.meant().cloned(), step) {
            (Some(control), _) if control.hidden => pointed::bring(&control),
            (None, Some((_, wants))) => self.shell.reveal_named(app, &wants),
            _ => {}
        }
    }

    fn spark_himself(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, room: Rect, busy: Busy, snaps: bool) {
        let still = self.spark.still();
        let dt = ui.io().delta_time();
        let talks = app.spark.talk.is_some();
        let him = app.spark_model();
        if him.is_none() && app.spark.model.reads() && !talks {
            // Not the ball for a second and then himself.
            self.spark.here = false;
            return;
        }

        let w = &mut self.spark;
        if busy.away && w.nest.is_in() && !talks {
            // He comes out once somebody is there to see it.
            w.here = false;
            return;
        }
        if snaps {
            w.nest.put(true);
        }
        let visit = w.visit.filter(|_| !talks);
        let aim = if visit.is_some() { monitor::VISITS } else { monitor::TALL[usize::from(!talks)] };
        w.grows |= visit.is_some();
        w.peeks = false;
        let tall = if still || snaps || !w.grows || w.tall == 0.0 || (aim - w.tall).abs() < 0.5 {
            aim
        } else {
            w.tall + (aim - w.tall) * (1.0 - (-dt * GROWS).exp())
        };
        w.grows = visit.is_some() || tall != aim;
        w.tall = tall;
        // What is laid out round him does not grow with him.
        let (shown, tall) = (tall, if talks { aim } else { tall });
        let (words, _) = app.spark.words();
        if w.said != words {
            w.speaks = if words.is_empty() { 0.0 } else { (words.chars().count() as f32 * LETTER).min(5.0) };
            w.said = words;
        }
        w.speaks = (w.speaks - dt).max(0.0);
        let points = app.spark.choices().points;
        let meant = app.spark.meant().filter(|c| !c.hidden && points).cloned();
        let on = meant.as_ref().map(|c| c.rect);

        // He, his box and his light each have a place of their own.
        let wide = BOX.min(place::widest(room, tall) - 2.0 * PAD[0]);
        if w.words_tall == 0.0 {
            w.words_tall = BOX_TALL;
        }
        let words = (talks && wide >= 160.0).then_some([wide + 2.0 * PAD[0], w.words_tall]);
        // He goes to what a step means, wherever in the window that is. A
        // hint nobody asked for, and a thing with no room beside it, are
        // shone on from the corner.
        let window = place::room([0.0, 0.0, f32::MAX, f32::MAX], ui.io().display_size(), size::STATUS);
        let place = w.carried.map(|at| place::part(window, at)).or(app.spark.choices().place);
        let id = meant.as_ref().map(|c| &c.id);
        if w.carried.is_some() {
            w.off = id.cloned();
        } else if w.off.as_ref() != id {
            w.off = None;
        }
        let beside = on.filter(|_| app.spark.guides() && w.carried.is_none() && w.off.is_none()).and_then(|on| {
            let others: Vec<Rect> = app.spark.screen.iter().filter(|c| !c.hidden && c.rect != on).map(|c| c.rect).collect();
            place::beside(window, tall, words, on, &others, w.stand.as_ref())
        });
        let by = beside.is_some();
        let visits = visit.and_then(|on| place::visit(window, monitor::VISITS, on));
        let put = place.filter(|_| !by && visits.is_none()).and_then(|part| place::put(window, tall, part, words, on, w.stand.as_ref()));
        let out_there = by || visits.is_some() || put.is_some();
        let there = beside.or(visits).or(put).or_else(|| match talks {
            true => place::stand(room, tall, words, on, w.stand.as_ref()),
            false => {
                let others: Vec<Rect> = app.spark.screen.iter().filter(|c| !c.hidden).map(|c| c.rect).collect();
                place::rest(room, tall, &others, w.stand.as_ref())
            }
        });
        let Some(stand) = there else {
            w.here = false;
            return;
        };
        w.stand = Some(stand);
        w.out_there |= out_there;
        w.room = if w.out_there { window } else { room };
        let home = stand.at;

        // What he means, else the person while they ask him, else the
        // pointer when it is near enough to matter.
        let pointer = ui.io().mouse_pos();
        let far = (pointer[0] - home[0]).hypot(pointer[1] - home[1]);
        let near = far < 520.0;
        let met = far < tall * 0.5 && !busy.dragging && !busy.typing && !busy.away;
        let hums = w.sound.step(dt, Moment { home, met, talks, carried: w.carried.is_some() });
        let look = match on {
            Some(c) => Some([(c[0] + c[2]) * 0.5, (c[1] + c[3]) * 0.5]),
            None if app.spark.talk == Some(Talk::Ask) => None,
            None => near.then_some(pointer),
        };
        let want = Want { at: home, look, mood: app.spark.mood(w.speaks > 0.0), met, points: by, still, away: busy.away, carried: w.carried.is_some() };
        if let Some(swell) = hums.filter(|_| !busy.away) {
            app.spark_hums(swell);
        }
        if !std::mem::replace(&mut w.here, true) {
            if w.nest.is_out() {
                // He comes up into his place, out of nothing.
                w.body.enter([home[0], home[1] + 12.0], want);
                w.seen = 0.0;
            } else {
                w.body.enter(home, want);
                w.seen = 1.0;
            }
        }
        w.seen = if still || busy.away { 1.0 } else { (w.seen + dt * COMES).min(1.0) };
        // Frames can come faster than he moves: he takes whole ones. What
        // he went since the last one is not gone again.
        w.left += (dt - std::mem::take(&mut w.ahead)).max(0.0);
        w.drifted = Some(Instant::now());
        let steps = if w.left >= FRAME || still { std::mem::take(&mut w.left) } else { 0.0 };
        let pose = w.body.step(want, steps);
        let size = Size { tall: shown, scale: ui.io().display_framebuffer_scale()[0].max(1.0) };
        w.size = Some(size);
        let flies = !w.nest.is_out();
        let (pose, drawn) = w.held(pose, size);
        w.nest.step(true, dt);

        // His light goes out once he is there, and never through his box.
        let there = (pose.at[0] - home[0]).hypot(pose.at[1] - home[1]) < 24.0;
        w.out_there &= out_there || !there;
        let free = !by && !flies && on.is_some_and(|on| stand.clear && there && stand.words.is_none_or(|words| place::lights(pose.at, tall, on, words)));
        let id = meant.as_ref().map(|c| c.id.clone());
        if w.on != id {
            (w.on, w.out) = (id, 0.0);
        }
        w.out = match free {
            false => 0.0,
            true if still => 1.0,
            true => (w.out + dt * REACH).min(1.0),
        };
        if w.body.moves() {
            // He alone, at most 30 times a second. The whole window only
            // while his light goes out or he comes, about half a second.
            crate::perf::keep_floating();
            if free && w.out < 1.0 || w.seen < 1.0 || flies || shown != aim {
                crate::perf::keep_animating("spark");
            }
        }
        if let Some(on) = on.filter(|_| by && !flies) {
            monitor::halo(on, w.body.beat());
        } else if let Some(on) = on {
            if w.out > 0.0 {
                monitor::shine(&pose, tall, on, w.body.time(), w.out, still);
            }
            // With no free way for his light, the line alone says which.
            if w.out >= 1.0 || !stand.clear {
                monitor::outline(on);
            }
        }
        // The pointer on him, or on a thing near enough to have its tip here.
        w.hushed = met || w.menu || busy.typing && visits.is_none() || busy.dragging || far < tall * 3.0 && ui.is_any_item_hovered();
        w.pulses(&pose, drawn.tall);
        w.portrait.draw(gpu, him, &pose, drawn);
        if !w.floats {
            monitor::rings(ui, &w.rings, w.shows(), stand.words);
            w.portrait.paint(gpu, w.shows());
        }
        self.spark_press(ui, app, home, tall, window, put.is_some());
        let Some(words) = stand.words else { return };
        // On his way he may cross where his box goes, and would hide what it
        // says. A field somebody types in stays where it is.
        if stand.crosses(pose.at, drawn.tall) && !busy.typing {
            crate::perf::keep_animating("spark");
        } else {
            let room = if out_there { window } else { room };
            self.spark_box(ui, app, words, room);
        }
        // Escape is one press that puts him away, from his field too.
        if ui.is_key_pressed(Key::Escape) && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) {
            app.spark.hush();
        }
    }

    /// Nobody wants him, or he was put away: from wherever he is back into
    /// his place in the status bar. While the pointer is near that he `peeks`
    /// out of it, small, to be pressed.
    fn spark_at_home(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, peeks: bool) {
        let dt = ui.io().delta_time();
        let him = app.spark_model();
        let window = place::room([0.0, 0.0, f32::MAX, f32::MAX], ui.io().display_size(), size::STATUS);
        let w = &mut self.spark;
        w.peeks |= peeks;
        if w.peeks {
            let inside = ui.io().display_size()[0] - PEEKS * 0.5;
            w.stand = Some(Stand::alone([w.from[0].min(inside), w.from[1] - OVER]));
            w.size = Some(Size { tall: PEEKS, scale: ui.io().display_framebuffer_scale()[0].max(1.0) });
            // From here he grows, if somebody has him out.
            (w.room, w.tall, w.grows) = (window, PEEKS, true);
        }
        let (Some(size), Some(stand)) = (w.size, w.stand) else {
            w.nest.put(false);
            w.here = false;
            return;
        };
        if !std::mem::replace(&mut w.here, true) {
            w.seen = 1.0;
        }
        (w.menu, w.on, w.out, w.left, w.ahead) = (false, None, 0.0, 0.0, 0.0);
        w.drifted = Some(Instant::now());
        let pointer = ui.io().mouse_pos();
        let met = peeks && (pointer[0] - stand.at[0]).hypot(pointer[1] - stand.at[1]) < PEEKS * 0.5;
        let want = Want { at: stand.at, look: peeks.then_some(pointer), mood: Mood::Calm, met, points: false, still: false, away: false, carried: false };
        if w.nest.is_in() {
            w.body.enter(stand.at, want);
        }
        let pose = w.body.step(want, dt);
        let (pose, size) = w.held(pose, size);
        w.rings.clear();
        w.portrait.draw(gpu, him, &pose, size);
        if !w.floats {
            w.portrait.paint(gpu, w.shows());
        }
        crate::perf::keep_floating();
        w.nest.step(peeks, dt);
        if !(peeks && w.nest.is_out()) {
            crate::perf::keep_animating("spark");
        }
        w.here = !w.nest.is_in();
        w.peeks &= w.here;
        if peeks {
            self.spark_press(ui, app, stand.at, PEEKS, window, false);
        }
    }

    /// His place, the last cell of the status bar: one press puts him away or
    /// brings him back, and its menu says how much he speaks.
    pub(super) fn spark_cell(&mut self, ui: &Ui, app: &mut App, mode: bar::Mode) {
        // Looking out of it he is still at home.
        let home = self.spark.nest.is_in() || self.spark.peeks;
        let icon = if self.spark.nest.is_in() { Icon::SparkIn } else { Icon::SparkOut };
        let tip = if !home {
            Tip::new("Put Guilty Spark away", "He keeps quiet until you press here again")
        } else if app.spark.is_here() {
            Tip::new("Ask Guilty Spark", lines::AT_HOME)
        } else {
            Tip::new("Bring Guilty Spark out", lines::SPEAKS[0].2)
        };
        // Looking out he is where a tooltip would be: the status bar says it.
        let tip = if self.spark.peeks { tip.row() } else { tip };
        let on = bar::seat(ui, mode, "status-spark", icon, &tip);
        let ([l, top], [r, b]) = (on.min, on.max);
        self.spark.place = Some([l, top, r, b]);
        if on.clicked && !home {
            self.spark_away(app);
        } else if on.clicked {
            if !app.spark.is_here() {
                kept(app, Spark::turns);
            }
            app.spark.listen();
        }
        if on.asks_menu(ui) {
            menu::open_here(ui, PLACE_MENU);
        }
        if ui.is_popup_open(PLACE_MENU) {
            popup_anchor::next_over_right([r - bar::NEXT, top - bar::NEXT]);
        }
        let Some(_menu) = menu::here(ui, PLACE_MENU) else { return };
        let now = app.spark.choices().speaks;
        for (n, (speaks, words, does)) in lines::SPEAKS.iter().enumerate() {
            if menu::MenuRow::new(&format!("spark-speaks-{n}"), words).does(does).radio(*speaks == now).show(ui) {
                kept(app, |spark| spark.speaks(*speaks));
            }
        }
        menu::rule(ui);
        asks_or_sets(ui, app);
    }

    /// The part of the window he is pressed on.
    fn spark_press(&mut self, ui: &Ui, app: &mut App, home: [f32; 2], tall: f32, window: Rect, put: bool) {
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _least = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let [l, top] = [home[0] - tall * 0.5, home[1] - tall * 0.5];
        let host = Host::rect([l, top, tall, tall]);
        let mut flags = WindowFlags::NO_DECORATION | WindowFlags::NO_BACKGROUND | WindowFlags::NO_FOCUS_ON_APPEARING;
        // A button he hangs over is still pressed: he only takes what is his.
        // But where somebody put him he is pressed himself, or nobody could
        // move him again.
        let under = app.spark.screen.iter().filter(|c| !c.hidden).map(|c| c.rect);
        if !self.spark.menu && !put && place::gives_way([l, top, l + tall, top + tall], ui.io().mouse_pos(), under) {
            flags |= WindowFlags::NO_MOUSE_INPUTS;
        }
        let (mut asks, mut menu_open, mut away) = (false, false, false);
        let pointer = ui.io().mouse_pos();
        let (mut grip, mut carried) = (self.spark.grip, None);
        // As large as he is now: one that fitted itself would be a frame behind
        // him as he grows.
        anchored::anchored_window(ui, monitor::WINDOW, host, Anchor::TopLeft, [0.0, 0.0], flags).size([tall.ceil(); 2], Condition::Always).build(|| {
            let does = if app.spark.talk.is_none() { lines::NO_HINT } else { "Press him to put his box away." };
            let tip = Tip::new("Ask Guilty Spark", does).note("Drag him anywhere. Press twice, or throw him at the corner, to put him away")
                .key(Bound::Shell(Command::Row(ASK)));
            let on = monitor::press(ui, tall, &tip);
            asks = on.clicked;
            if on.pressed {
                grip = [pointer[0] - home[0], pointer[1] - home[1]];
            }
            if on.held && ui.is_mouse_dragging(MouseButton::Left) {
                carried = Some([pointer[0] - grip[0], pointer[1] - grip[1]]);
            }
            if on.asks_menu(ui) {
                menu::open_here(ui, MENU);
            }
            if let Some(_menu) = menu::here(ui, MENU) {
                menu_open = true;
                asks_or_sets(ui, app);
                menu::rule(ui);
                if menu::MenuRow::new("spark-away", "Put him away").does("Into his place in the corner of the status bar. Press it to have him back").show(ui) {
                    away = true;
                }
            }
        });
        let (now, dt) = (ui.time(), ui.io().delta_time());
        let w = &mut self.spark;
        w.menu = menu_open;
        w.grip = grip;
        match (carried, w.carried) {
            (Some(at), Some(was)) if at != was => {
                w.thrown = [0, 1].map(|n| (at[n] - was[n]) / dt.max(0.001));
                w.moved = now;
            }
            (Some(_), None) => (w.thrown, w.moved) = ([0.0; 2], now),
            _ => {}
        }
        if away {
            return self.spark_away(app);
        }
        app.spark.shown_out |= carried.is_some() && self.spark.visit.is_some();
        if let Some(at) = std::mem::replace(&mut self.spark.carried, carried) {
            // Let go: he stays there, and the press was not a question.
            if carried.is_some() {
                return;
            }
            let w = &self.spark;
            let speed = if now - w.moved > HELD { [0.0; 2] } else { w.thrown };
            if place::thrown_home(at, speed, w.from) {
                self.spark_away(app);
            } else {
                kept(app, |spark| {
                    spark.choose(|c| c.place = Some(place::part(window, at)))?;
                    // Taken out of his place by hand he is back.
                    if spark.choices().speaks == Speaks::Off { spark.turns() } else { Ok(()) }
                });
            }
            return;
        }
        if asks {
            if self.spark.pressed.replace(now).is_some_and(|was| now - was < TWICE) {
                return self.spark_away(app);
            }
            if matches!(app.spark.talk, Some(Talk::Ask | Talk::Meets)) { app.spark.hush() } else { app.spark.listen() }
        }
    }

    /// His box, where `place` has put it.
    fn spark_box(&mut self, ui: &Ui, app: &mut App, [l, top, r, b]: Rect, room: Rect) {
        let host = Host::rect([l, top, r - l, b - top]);
        let width = r - l - 2.0 * PAD[0];
        let flags = WindowFlags::NO_DECORATION | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_FOCUS_ON_APPEARING;
        let _pad = ui.push_style_var(StyleVar::WindowPadding(PAD));
        let _face = crate::theme::Around::default()
            .colour(dear_imgui_rs::StyleColor::WindowBg, t::POPUP)
            .colour(dear_imgui_rs::StyleColor::Border, t::LINE);
        let mut tall = self.spark.words_tall;
        // As wide as it was given: what is in it is laid out by hand, and
        // the window would shrink to its buttons and cut the words off.
        let sized = anchored::anchored_window(ui, "##spark-box", host, Anchor::TopLeft, [0.0, 0.0], flags)
            .size_constraints([r - l, 1.0], [r - l, (room[3] - room[1]).max(1.0)]);
        sized.build(|| {
            layout::column_wide(ui, width, |column| {
                column.gap(space::WORD);
                if app.spark.talk == Some(Talk::Meets) {
                    return meets::draw(ui, app, column);
                }
                if app.spark.talk == Some(Talk::Ask) {
                    column.put(|w| ask_field(ui, app, w));
                }
                let (words, place) = app.spark.words();
                if let Some([step, of]) = place {
                    let title = app.spark.tour.as_ref().map(|t| t.title.clone()).unwrap_or_default();
                    let head = if title.is_empty() { format!("Step {step} of {of}") } else { format!("{title}, step {step} of {of}") };
                    column.put(|w| prose::say(ui, t::DIM, &head, w));
                }
                if !words.is_empty() {
                    column.put(|w| prose::say(ui, t::TEXT, &marked(&words), w));
                }
                let lost = app.spark.talk == Some(Talk::Step) && app.spark.meant().is_none();
                if app.spark.talk == Some(Talk::Ask) && !app.spark.asked.found.is_empty() {
                    column.put(|w| found(ui, app, w));
                }
                if lost {
                    column.put(|w| prose::say(ui, t::DIM, &marked(lines::NOT_HERE), w));
                }
                column.put(|_| buttons(ui, app));
            });
            tall = ui.window_size()[1];
        });
        if (tall - self.spark.words_tall).abs() > 0.5 {
            // Its foot belongs beside his: placed again at once.
            self.spark.words_tall = tall;
            crate::perf::keep_drawing("spark");
        }
    }
}

/// Changes how he is, and says so where that could not be kept.
pub(super) fn kept(app: &mut App, change: impl FnOnce(&mut Spark) -> io::Result<()>) {
    let went = change(&mut app.spark);
    told(app, went);
}

fn told(app: &mut App, went: io::Result<()>) {
    if let Err(why) = went {
        app.error(format!("The setting was not kept: {why}"));
    }
}

/// The rows both his menus have.
fn asks_or_sets(ui: &Ui, app: &mut App) {
    if menu::MenuRow::new("spark-ask", "Ask him\u{2026}").does("Opens his box, for a question").show(ui) {
        app.spark.listen();
    }
    if app.spark.choices().place.is_some()
        && menu::MenuRow::new("spark-corner", "Back to his corner").does("He hovers in the corner of the page again").show(ui)
    {
        app.spark.shown_out = false;
        kept(app, |spark| spark.choose(|c| c.place = None));
    }
    if menu::MenuRow::new("spark-settings", "Settings for Guilty Spark").does("When he speaks, how often, and the hints he has given").show(ui)
        && let Err(why) = app.open_page("settings")
    {
        app.error(why);
    }
}

fn ask_field(ui: &Ui, app: &mut App, width: f32) {
    if std::mem::take(&mut app.spark.typing) {
        ui.set_keyboard_focus_here();
    }
    let tip = Tip::new("Ask Guilty Spark", "Say what you want to do. Return asks").key(Bound::Focused("Return"));
    TextField::new("spark-question", tip, lines::ASK_FIELD, width).show(ui, &mut app.spark.asked.typed);
    if field::returned(ui) {
        let question = app.spark.asked.typed.clone();
        app.spark_ask(&question);
    }
}

/// What the guide has on the question: what it is called, the sentence that
/// matched, and what he can do with it.
fn found(ui: &Ui, app: &mut App, width: f32) {
    let ids = ["spark-found-0", "spark-found-1", "spark-found-2", "spark-found-3", "spark-found-4"];
    let rows: Vec<Offer<'_>> = app
        .spark
        .asked
        .found
        .iter()
        .zip(ids)
        .map(|(hit, id)| {
            let button = match hit.does {
                Does::Walk(_) => Button::new(id, "Show me", "He leads you through it, one step at a time"),
                Does::Page { .. } => Button::new(id, "Open the guide", "Opens the guide's page where it says so"),
            };
            Offer { name: &hit.title, said: &hit.said, ink: t::DIM, comes: None, button: Some(button) }
        })
        .collect();
    let hit = offers(ui, &rows, width).and_then(|n| app.spark.asked.found.get(n).cloned());
    if let Some(hit) = hit {
        app.spark_follows(&hit);
    }
}

/// Why his field cannot be asked from now.
fn ask_off(app: &App) -> Option<&'static str> {
    if app.spark.thinks() {
        return Some("He is thinking about the last one");
    }
    app.spark.asked.typed.trim().is_empty().then_some("Type a question first")
}

/// What can be pressed under his words.
fn buttons(ui: &Ui, app: &mut App) {
    let Some(talk) = app.spark.talk.clone() else { return };
    // Not under a hint, which is no answer.
    let chats = app.spark.asked.in_chat() && matches!(talk, Talk::Ask | Talk::Step | Talk::Next | Talk::Words(_));
    bar::action_group_spaced(ui, space::WORD, |row| {
        match talk {
            // `meets` draws the whole of it.
            Talk::Meets => {}
            Talk::Hint(hint) => {
                let off = app.spark_can(hint).err();
                let does = match hint.act {
                    Act::Show(_) => "He goes to it, and you press it",
                    Act::Command(_) => "Does it now",
                };
                if row.show(Button::new("spark-do", hint.button, does).tone(Tone::Primary).off(off.as_deref())) {
                    app.spark_had(hint, hint.button);
                    match hint.act {
                        Act::Command(id) => {
                            app.spark.hush();
                            app.spark.runs = Some(id.to_owned());
                        }
                        // His light is on it already: he says no more.
                        Act::Show(name) => {
                            if let Err((why, _)) = app.spark_show(name, hint.words, None, Some("press")) {
                                app.info(why);
                            }
                        }
                    }
                }
                if row.show(Button::new("spark-not-now", "Not now", "Puts the hint away. It does not come again").key(Bound::Own("Esc"))) {
                    app.spark_had(hint, "Not now");
                    app.spark.hush();
                }
            }
            Talk::Fault { log, .. } => {
                if log && row.show(Button::new("spark-log", "Show me", "Opens the Console, where all of it is written").tone(Tone::Primary)) {
                    app.spark.hush();
                    app.frame.drawer = Some(crate::app::frame::Drawer::Console);
                }
                if row.show(Button::new("spark-not-now", "Not now", "Puts this away").key(Bound::Own("Esc"))) {
                    app.spark.hush();
                }
            }
            Talk::Step => {
                let command = app.spark.tour.as_ref().and_then(|t| t.now()).and_then(|step| step.command.clone());
                let off = match &command {
                    Some(id) => app.spark_command_off(id),
                    None => Some(lines::NO_COMMAND.to_owned()),
                };
                let first = app.spark.tour.as_ref().is_none_or(|t| t.place()[0] == 1);
                if row.show(Button::new("spark-for-me", "Do it for me", "Runs the command this step is about").tone(Tone::Primary).off(off.as_deref())) {
                    app.spark.runs = command;
                    if let Some(tour) = &mut app.spark.tour {
                        tour.skip();
                    }
                    app.spark.bring = true;
                }
                if row.show(Button::new("spark-back", "Back", "The step before").off(first.then_some("This is the first step"))) {
                    if let Some(tour) = &mut app.spark.tour {
                        tour.back();
                    }
                    app.spark.bring = true;
                }
                if row.show(Button::new("spark-skip", "Skip", "Goes on without this step")) {
                    if let Some(tour) = &mut app.spark.tour {
                        tour.skip();
                    }
                    app.spark.bring = true;
                }
                if row.show(Button::new("spark-stop", "Stop", "Ends the walk. What you did stays").key(Bound::Own("Esc"))) {
                    app.spark.hush();
                    app.spark.says(lines::STOPPED);
                }
            }
            Talk::Ask => {
                let asked = &app.spark.asked;
                let looked = asked.looked;
                // Under the guide's answer once there is something else to ask.
                if (!looked || asked.typed.trim() != asked.about)
                    && row.show(Button::new("spark-go", "Ask", "He answers, and shows you").tone(Tone::Primary).off(ask_off(app)))
                {
                    let question = app.spark.asked.typed.clone();
                    return app.spark_ask(&question);
                }
                if looked && row.show(Button::new("spark-fine", "Very well", "Puts this away").key(Bound::Own("Esc"))) {
                    return app.spark.hush();
                }
                let another = Button::new("spark-another", "Use another AI", "Codex, Claude or Ollama").tone(Tone::Link);
                match app.spark.asked.lost {
                    Some(Lost::SignedOut) => {
                        if row.show(Button::new("spark-sign-in", "Sign in", "Opens its own sign-in, in a terminal. ick sees no password and no key").tone(Tone::Link)) {
                            app.spark_signs_in();
                        }
                    }
                    Some(_) => {
                        if row.show(another) {
                            app.spark_chooses_ai();
                        }
                    }
                    None if looked && app.spark.asked.found.is_empty() => {
                        let who = app.assistant.settings().chosen().map(|choice| format!("{} answers this one", choice.label()));
                        let does = who.as_deref().unwrap_or("Codex, Claude or Ollama. You choose which");
                        if row.show(Button::new("spark-instead", "Ask an AI instead", does).tone(Tone::Link)) {
                            app.spark_asks_instead();
                        }
                    }
                    None => {}
                }
            }
            Talk::Next => {
                if row.show(Button::new("spark-stop", "Stop", "Ends the walk. What you did stays").key(Bound::Own("Esc"))) {
                    app.spark.hush();
                    app.spark.says(lines::STOPPED);
                }
            }
            Talk::Words(_) => {
                if row.show(Button::new("spark-fine", "Very well", "Puts this away").key(Bound::Own("Esc"))) {
                    app.spark.hush();
                }
            }
        }
        if chats && row.show(Button::new("spark-chat", "Go to chat", "Opens the whole conversation in the Assistant").tone(Tone::Link)) {
            app.spark_goes_to_chat();
        }
    });
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::Headless;

    const WORDS: &str = "**Carry on** opens the level you had last, where you left it, in a few seconds. All of what you changed is there.";

    fn page(window: [f32; 2]) -> (Headless, App) {
        let mut app = App::default();
        app.no_window = true;
        app.spark.says(WORDS);
        (Headless::blind(window).unwrap(), app)
    }

    #[test]
    fn his_words_have_room_and_he_is_off_the_status_bar() {
        for window in [[1440.0, 900.0], [1000.0, 640.0], [1920.0, 1200.0]] {
            let (mut h, mut app) = page(window);
            for _ in 0..40 {
                h.frame(&mut app, FRAME).unwrap();
                if !h.studio.spark.here {
                    continue;
                }
                let r = monitor::TALL[0] * 0.5;
                let [x, y] = h.studio.spark.stand.unwrap().at;
                assert!(x + r < window[0] && y + r < window[1] - size::STATUS, "{window:?} {x} {y}");
            }
            let stand = h.studio.spark.stand.unwrap();
            let placed = stand.words.unwrap();
            let shown = h.scene.windows.iter().find(|w| w.name.contains("spark-box")).expect("his box").rect;
            assert!((0..4).all(|i| (placed[i] - shown[i]).abs() < 1.5), "{window:?}: placed {placed:?}, shown {shown:?}");
            assert_eq!(shown[2] - shown[0], BOX + 2.0 * PAD[0], "his words are cut off");
        }
    }

    /// A person's own window, that has just come up.
    fn window(still: bool) -> (Headless, App) {
        let mut app = App::default();
        app.no_window = true;
        let mut h = Headless::blind([1440.0, 900.0]).unwrap();
        h.studio.spark.held_still = Some(still);
        h.studio.spark_comes_out();
        (h, app)
    }

    /// The middle of him as he was drawn, and how large.
    fn drawn(h: &Headless) -> ([f32; 2], f32) {
        let [l, t, r, b] = h.studio.spark.portrait.put(1.0).expect("he is drawn").rect;
        ([(l + r) * 0.5, (t + b) * 0.5], r - l)
    }

    /// Frames until `there`, and him in each he is in.
    fn until(h: &mut Headless, app: &mut App, there: impl Fn(&Headless, &App) -> bool) -> Vec<([f32; 2], f32)> {
        let mut all = Vec::new();
        for _ in 0..2000 {
            if there(h, app) {
                return all;
            }
            h.frame(app, 1.0 / 60.0).unwrap();
            if h.studio.spark.here {
                all.push(drawn(h));
            }
            if h.studio.spark.nest.is_in() {
                // His model is read on a thread.
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        panic!("it never came");
    }

    fn near(a: [f32; 2], b: [f32; 2], by: f32) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < by
    }

    const CELL: &str = "##status-row>###status-spark";

    #[test]
    fn he_comes_out_of_his_place_and_goes_back_into_it() {
        let (mut h, mut app) = window(false);
        app.spark.choose(|_| ()).unwrap();
        let came = until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_out());
        let ([l, t, r, b], _) = h.scene.find(CELL).unwrap();
        let cell = [(l + r) * 0.5, (t + b) * 0.5];
        assert!(came.len() > 20, "he was there after {} frames", came.len());
        assert!(near(came[0].0, cell, 1.5), "{:?} is not in {cell:?}", came[0]);
        assert!(came.windows(2).all(|p| p[1].1 >= p[0].1), "he shrinks as he comes: {came:?}");
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        let (at, whole) = drawn(&h);
        assert!(near(at, h.studio.spark.stand.unwrap().at, 8.0), "{at:?}");
        assert!(came[0].1 < whole * 0.35, "{} of {whole}", came[0].1);
        assert_eq!(app.spark_state()["out"], true);

        app.spark.turns().unwrap();
        let went = until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_in());
        assert!(went.len() > 20, "he was gone after {} frames", went.len());
        assert!(went.windows(2).all(|p| p[1].1 <= p[0].1), "he grows as he goes: {went:?}");
        assert!(went.last().unwrap().1 < whole * 0.5);
        assert!(!h.studio.spark.here && app.spark_state()["out"] == false);
    }

    #[test]
    fn a_press_of_his_place_puts_him_away_and_brings_him_back() {
        use crate::script::{Button, Step};
        let (mut h, mut app) = window(false);
        app.spark.speaks(Speaks::Faults).unwrap();
        until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_out());
        h.step(&mut app, &Step::Click(CELL.into(), Button::Left)).unwrap();
        assert_eq!(app.spark.choices().speaks, Speaks::Off);
        until(&mut h, &mut app, |h, _| !h.studio.spark.here);
        h.step(&mut app, &Step::Click(CELL.into(), Button::Left)).unwrap();
        assert_eq!(app.spark.choices().speaks, Speaks::Faults);
        until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_out());
        // Its menu has the choices of Settings.
        h.step(&mut app, &Step::Click(CELL.into(), Button::Right)).unwrap();
        h.step(&mut app, &Step::Click("###menu-spark-speaks-0".into(), Button::Left)).unwrap();
        assert_eq!(app.spark.choices().speaks, Speaks::On);
    }

    #[test]
    fn left_alone_he_goes_home_and_looks_out_when_the_pointer_comes_near() {
        use crate::script::{Button, Step};
        let (mut h, mut app) = window(false);
        app.spark.choose(|_| ()).unwrap();
        until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_out());
        h.step(&mut app, &Step::Move("600,500".into())).unwrap();
        let stays = until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_in()).len();
        assert!((200..500).contains(&stays), "he went after {stays} frames");
        assert!(app.spark.is_here(), "he went by himself, and was not put away");
        h.frames(&mut app, 60).unwrap();
        assert!(!h.studio.spark.here, "he came back for nothing");

        let ([l, t, r, b], _) = h.scene.find(CELL).unwrap();
        let cell = [(l + r) * 0.5, (t + b) * 0.5];
        h.step(&mut app, &Step::Move(format!("{},{}", cell[0] - 30.0, cell[1] - 30.0))).unwrap();
        h.frames(&mut app, 60).unwrap();
        let (at, tall) = drawn(&h);
        assert!(h.studio.spark.peeks && near(at, [cell[0], cell[1] - OVER], 14.0), "{at:?} over {cell:?}");
        assert!(tall < monitor::TALL[1] * 1.5 && app.spark.talk.is_none(), "{tall}");
        h.step(&mut app, &Step::Move("600,500".into())).unwrap();
        until(&mut h, &mut app, |h, _| !h.studio.spark.here);

        // Pressed there he comes out and listens.
        h.step(&mut app, &Step::Move(format!("{},{}", cell[0], cell[1] - OVER))).unwrap();
        h.frames(&mut app, 60).unwrap();
        h.step(&mut app, &Step::Click(format!("{},{}", cell[0], cell[1] - OVER), Button::Left)).unwrap();
        assert_eq!(app.spark.talk, Some(Talk::Ask));
        h.frames(&mut app, 60).unwrap();
        assert!(!h.studio.spark.peeks && h.studio.spark.nest.is_out() && h.studio.spark.tall == monitor::TALL[0]);
    }

    #[test]
    fn pressed_twice_or_thrown_at_the_corner_he_is_away() {
        use crate::script::{Button, Step};
        let (mut h, mut app) = window(false);
        app.spark.choose(|c| c.place = Some([0.5, 0.5])).unwrap();
        until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_out());
        h.frames(&mut app, 60).unwrap();
        let on = |h: &Headless| {
            let at = h.studio.spark.stand.unwrap().at;
            format!("{},{}", at[0], at[1])
        };
        for _ in 0..2 {
            let at = on(&h);
            h.step(&mut app, &Step::Click(at, Button::Left)).unwrap();
        }
        assert_eq!((app.spark.choices().speaks, app.spark.choices().place, app.spark.is_here()), (Speaks::Off, None, false));
        until(&mut h, &mut app, |h, _| !h.studio.spark.here);

        app.spark.turns().unwrap();
        app.spark.choose(|c| c.place = Some([0.5, 0.5])).unwrap();
        until(&mut h, &mut app, |h, _| h.studio.spark.nest.is_out());
        h.frames(&mut app, 60).unwrap();
        for step in [Step::Move(on(&h)), Step::Down, Step::Move("760,480".into()), Step::Move("1000,620".into()), Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        h.frames(&mut app, 2).unwrap();
        assert_eq!((app.spark.choices().speaks, app.spark.choices().place), (Speaks::Off, None), "he was thrown");
    }

    #[test]
    fn he_is_dragged_and_stays_where_he_was_put() {
        use crate::script::{Button, Step};
        let (mut h, mut app) = window(true);
        app.spark.choose(|_| ()).unwrap();
        until(&mut h, &mut app, |h, _| h.studio.spark.here);
        h.frames(&mut app, 3).unwrap();
        let corner = h.studio.spark.stand.unwrap().at;
        let to = |at: [f32; 2]| Step::Move(format!("{},{}", at[0], at[1]));
        // Over a button, where he still takes the press.
        let middles = app.spark.screen.iter().filter(|c| !c.hidden).map(|c| [(c.rect[0] + c.rect[2]) * 0.5, (c.rect[1] + c.rect[3]) * 0.5]);
        let spot = middles.map(|at| at.map(f32::round)).find(|[x, y]| (450.0..950.0).contains(x) && (250.0..700.0).contains(y)).expect("a button to put him on");
        let there = format!("{},{}", spot[0], spot[1]);
        for step in [to(corner), Step::Down, to(spot)] {
            h.step(&mut app, &step).unwrap();
        }
        assert!(near(h.studio.spark.stand.unwrap().at, spot, 2.0) && near(drawn(&h).0, spot, 2.0), "he comes with the pointer");
        assert_eq!((app.spark.choices().place, app.spark.hums), (None, 0), "still in the hand");
        h.step(&mut app, &Step::Up).unwrap();
        h.step(&mut app, &to([spot[0] + 200.0, spot[1]])).unwrap();
        assert!(app.spark.talk.is_none(), "the drag was a question");
        assert!(near(drawn(&h).0, spot, 2.0), "{:?}", drawn(&h).0);
        assert!(app.spark.choices().place.is_some());
        // His box is beside him there, and a press still opens it.
        h.step(&mut app, &Step::Click(there.clone(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.spark.talk, Some(Talk::Ask));
        let stand = h.studio.spark.stand.unwrap();
        assert!(near(stand.at, spot, 2.0) && stand.words.is_some_and(|w| w[2] > spot[0] - 400.0 && w[0] < spot[0] + 400.0), "{stand:?}");
        app.spark.hush();
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Click(there.clone(), Button::Right)).unwrap();
        h.step(&mut app, &Step::Click("###menu-spark-corner".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(app.spark.choices().place.is_none() && near(drawn(&h).0, corner, 2.0), "{:?}", drawn(&h).0);
    }

    #[test]
    fn reduce_motion_has_him_there_and_gone_at_once() {
        let (mut h, mut app) = window(true);
        app.spark.choose(|_| ()).unwrap();
        let came = until(&mut h, &mut app, |h, _| h.studio.spark.here);
        assert!(h.studio.spark.nest.is_out());
        assert!(near(came[0].0, h.studio.spark.stand.unwrap().at, 1.5), "{came:?}");
        app.spark.turns().unwrap();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(!h.studio.spark.here && h.studio.spark.nest.is_in());
    }

    #[test]
    fn the_first_time_he_says_who_he_is_and_can_be_skipped() {
        use crate::script::{Button, Step};
        let (mut h, mut app) = window(true);
        until(&mut h, &mut app, |_, app| app.spark.talk == Some(Talk::Meets));
        assert!(app.spark.choices().introduced);
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Click("###spark-skip-him".into(), Button::Left)).unwrap();
        assert_eq!((app.spark.choices().speaks, app.spark.is_here()), (Speaks::Off, false));
        app.spark.turns().unwrap();
        h.frames(&mut app, 60).unwrap();
        assert!(h.studio.spark.here && app.spark.talk != Some(Talk::Meets), "he said it twice");
        // Nobody's window, such as a picture of a page.
        drop(h);
        let (mut h, mut app) = page([1440.0, 900.0]);
        app.spark.hush();
        h.frames(&mut app, 60).unwrap();
        assert!(app.spark.talk != Some(Talk::Meets) && !app.spark.choices().introduced);
    }

    /// The page keeps a place for him while nothing was said, and has him only
    /// for as long as nothing else wants him.
    #[test]
    fn he_visits_an_empty_conversation_and_goes_home_when_somebody_writes() {
        use crate::api::tour_state::assistant::moments::{Moment, moment};
        use crate::ui::kit::talk::placed;
        let root = tempfile::tempdir().unwrap();
        let (mut h, mut app) = window(true);
        app.set_data_root(root.path().to_owned());
        app.spark.choose(|_| ()).unwrap();
        let (assistant, _files) = moment(&mut app, Moment::Empty, None).unwrap();
        app.assistant = assistant;
        app.frame.assistant.out = true;
        crate::theme::motion::force_reduced(Some(true));
        h.frames(&mut app, 30).unwrap();
        placed::take();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        let (_, at, size) = placed::take().into_iter().find(|p| p.0 == "his place").expect("the page has a place for him");
        let middle = [at[0] + size[0] * 0.5, at[1] + size[1] * 0.5];
        let (stands, tall) = drawn(&h);
        assert!(near(stands, middle, 8.0), "he is at {stands:?}, and his place at {middle:?}");
        assert!(tall > monitor::TALL[1], "he is {tall} tall on a visit");

        app.assistant.draft.text = "make it night".into();
        h.frames(&mut app, 30).unwrap();
        assert!(!h.studio.spark.here, "he stays while somebody writes");
        app.assistant.draft.text.clear();
        h.frames(&mut app, 30).unwrap();
        assert!(near(drawn(&h).0, middle, 8.0), "and comes back to an empty box");
        // From a place of his own too, but not once he was dragged out.
        app.spark.choose(|c| c.place = Some([0.3, 0.3])).unwrap();
        h.frames(&mut app, 30).unwrap();
        assert!(near(drawn(&h).0, middle, 8.0), "he stays where he was put while the panel is open");
        use crate::script::Step;
        for step in [Step::Move(format!("{},{}", middle[0], middle[1])), Step::Down, Step::Move("420,460".into()), Step::Up] {
            h.step(&mut app, &step).unwrap();
        }
        h.frames(&mut app, 30).unwrap();
        assert!(near(drawn(&h).0, [420.0, 460.0], 8.0), "he went back in: {:?}", drawn(&h).0);
        app.frame.assistant.out = false;
        h.frames(&mut app, 30).unwrap();
        app.frame.assistant.out = true;
        h.frames(&mut app, 30).unwrap();
        assert!(near(drawn(&h).0, middle, 8.0), "the panel was opened again");
        app.spark.says(WORDS);
        h.frames(&mut app, 30).unwrap();
        assert!(!near(drawn(&h).0, middle, 100.0), "he is there though he has something to say");
        placed::take();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(placed::take().iter().all(|p| p.0 != "his place"), "and leaves a hole");
        crate::theme::motion::force_reduced(None);
    }

    #[test]
    fn he_floats_on_after_a_minute_and_stops_behind_another_window() {
        let (mut h, mut app) = page([1440.0, 900.0]);
        h.studio.floats_spark();
        for _ in 0..260 {
            h.frame(&mut app, 0.25).unwrap();
        }
        let still = host_shell::look().reduced_motion;
        assert_eq!(h.studio.spark.body.moves(), !still);
        assert!(h.studio.spark_put().is_some(), "the window has nothing to draw");
        let (device, queue) = h.card();
        assert_eq!(h.studio.spark_drift(&device, &queue).is_some(), !still);
        // The window goes behind another.
        app.no_window = false;
        app.notices.front(false);
        h.frame(&mut app, 0.25).unwrap();
        assert!(!h.studio.spark.body.moves());
        assert!(h.studio.spark_drift(&device, &queue).is_none());
        assert!(h.studio.spark_put().is_some(), "he is gone from a window that is only behind");
    }
}
