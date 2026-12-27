//! The physics lab (docs/apps/studio/physics-lab.md): what moves in the
//! running game, one thing of it followed tick by tick, and the shapes a
//! model falls by. The readings are `app::physics_lab`'s; the game is read
//! only while this pane is drawn.

mod shapes;

use dear_imgui_rs::Ui;

use super::land;
use super::properties::shown;
use crate::app::App;
use crate::app::physics_lab::{PhysicsLab, Subject, frame_cursor, length};
use crate::play::pair::Request;
use crate::play::step::Route;
use crate::ui::kit::button::Button;
use crate::ui::kit::chart::{Bar, Chart};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::Number;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::live;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;

pub(super) const ID: &str = "physics";

/// Rows there is room for of what moves, of what happened, and of what the
/// followed one touches, whatever the game has now.
const ROWS: usize = 8;
const EVENTS: usize = 5;
const TOUCHES: usize = 3;
/// How tall the strip of readings is.
const STRIP: f32 = 3.0 * size::ROW;
const PLAYER: &str = "player.0";
const NO_GAME: &str = "No game is running the level";
const NOT_READ: &str = "Not read";
const SPEED: &str = "units a second";
/// The speed at the top of the strip when nothing went faster.
const SLOW: f32 = 1.0;

pub(super) struct Physics {
    /// The clock, what is near, the followed one, what happened, and the
    /// shapes.
    open: [bool; 5],
    shapes: shapes::Shapes,
}

impl Default for Physics {
    fn default() -> Self {
        Self { open: [true, true, true, true, false], shapes: Default::default() }
    }
}

pub(super) fn holds(app: &App) -> bool {
    app.physics_lab.open && app.session.is_open()
}

fn three(v: Option<[f64; 3]>) -> String {
    v.map_or_else(|| NOT_READ.to_owned(), |v| v.map(|v| format!("{v:.2}")).join(", "))
}

/// What the game calls a body's state, as a person would.
fn state(word: &str) -> &str {
    match word {
        "active" => "Awake",
        "inactive" => "Asleep",
        "fixed" => "Fixed",
        other => other,
    }
}

/// What a contact is with.
fn partner(name: &str) -> &str {
    if name == "level" { "The level" } else { name }
}

/// What the list can be gathered around: each one's id, and its name. The
/// one it is around now is always there.
fn places(lab: &PhysicsLab) -> Vec<(String, String)> {
    let mut out = vec![(PLAYER.to_owned(), "The player".to_owned())];
    let followed = lab.subject().and_then(|s| s.object.clone());
    for id in followed.into_iter().chain([lab.focus.clone()]) {
        if !id.is_empty() && !out.iter().any(|(at, _)| *at == id) {
            out.push((id.clone(), id));
        }
    }
    out.push((String::new(), "The whole level".to_owned()));
    out
}

/// The strip's bars: how fast the followed one was at each reading.
fn speeds(lab: &PhysicsLab) -> Vec<Bar> {
    let bar = |(n, s): (usize, &crate::app::physics_lab::Sample)| Bar { id: s.serial, value: s.speed.unwrap_or(0.0) as f32, marked: false, gap: n > 0 && !s.joined };
    lab.samples().iter().enumerate().map(bar).collect()
}

/// What is said over the pane.
fn said(lab: &PhysicsLab) -> Vec<(Level, String)> {
    if !lab.live() {
        return vec![(Level::Info, "Play the level to see what moves in it".to_owned())];
    }
    let mut out: Vec<_> = lab.note.iter().map(|note| (Level::Warning, crate::plain::told(note))).collect();
    if lab.gone && lab.subject().is_some() {
        out.push((Level::Warning, "The followed one was not in the level when it was last read".to_owned()));
    }
    out
}

impl Physics {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        // Both ask for more readings: the pump's, and the trail in the level.
        cx.app.physics_lab.wanted = true;
        cx.app.physics_lab.drawn_frame = Some(ui.frame_count());
        let room = live::above(ui, "physics-said", &said(&cx.app.physics_lab), room);
        scroll(ui, "##physics-pane", room, || {
            self.clock(cx);
            if cx.app.physics_lab.live() {
                self.near(cx);
                self.followed(cx);
                self.happened(cx);
            }
            form::band(ui, "physics-shapes", "Shapes it falls by", "", &mut self.open[4]);
            if self.open[4] {
                self.shapes.draw(cx);
            }
        });
    }

    fn clock(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let lab = &cx.app.physics_lab;
        let tick = lab.samples().back().map_or_else(String::new, |s| format!("tick {}", s.tick));
        form::band(ui, "physics-clock", "The game", &tick, &mut self.open[0]);
        if self.open[0] {
            clock(ui, cx.app);
        }
    }

    fn near(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let lab = &cx.app.physics_lab;
        let more = if lab.more { ", and more" } else { "" };
        let count = format!("{} of {}{more}", lab.bodies.len(), lab.total);
        form::band(ui, "physics-near", "What moves", &count, &mut self.open[1]);
        if self.open[1] {
            around(ui, &mut cx.app.physics_lab);
            bodies(cx);
        }
    }

    fn followed(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let label = cx.app.physics_lab.subject().map(Subject::label);
        form::band(ui, "physics-followed", "Followed", label.as_deref().unwrap_or("none"), &mut self.open[2]);
        if !self.open[2] {
            return;
        }
        if label.is_none() {
            land::say(ui, Level::Info, "Press one in the list to follow it");
            return;
        }
        readings(cx);
        state_of(ui, &cx.app.physics_lab);
        let (mut stop, mut clear) = (false, false);
        land::acts(ui, |w| {
            let half = land::half(w);
            stop = Button::new("physics-stop", "Stop following", "Lets go of it and of its readings").width(half).show(ui);
            ui.same_line_with_spacing(0.0, space::WORD);
            let off = (cx.app.physics_lab.samples().is_empty() && cx.app.physics_lab.events().is_empty()).then_some("Nothing was read yet");
            clear = Button::new("physics-clear", "Start again", "Forgets the readings so far, and follows it on").width(half).off(off).show(ui);
        });
        if stop {
            cx.app.physics_lab.select(None);
        } else if clear {
            cx.app.physics_lab.clear_history();
        }
    }

    fn happened(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.app.physics_lab.subject().is_none() {
            return;
        }
        let events = cx.app.physics_lab.events();
        form::band(ui, "physics-events", "What happened", &events.len().to_string(), &mut self.open[3]);
        if !self.open[3] {
            return;
        }
        live::list(ui, "##physics-happened", EVENTS, events.len(), "Nothing changed yet", || {
            for (n, e) in events.iter().enumerate().rev() {
                let tick = format!("tick {}", e.tick);
                Row::new(&format!("physics-event-{n}"), &e.text).list().note(&tick).does("What changed between two readings, not why").show(ui);
            }
        });
    }
}

/// Pause or go on, and one tick.
fn clock(ui: &Ui, app: &mut App) {
    let link = app.pairing.link.as_ref();
    let paused = link.is_some_and(|l| l.paused);
    let at_rest = app.pairing.held && link.is_some_and(|l| l.own.is_some());
    let (words, does, request) = if paused {
        ("Go on", "Lets the game run again", Request::Resume)
    } else if at_rest {
        ("Play", "Plays the level from its start", Request::Mode { play: true, here: false })
    } else {
        ("Pause", "Holds the game where it is", Request::Pause)
    };
    let off = link.map_or(Some(NO_GAME), |l| request.refusal(l));
    let step_off = link.map_or(Some(NO_GAME), |l| match l.step {
        Route::Refused(why) => Some(why),
        Route::Rest | Route::Session => None,
    });
    let (mut run, mut step) = (false, false);
    land::acts(ui, |w| {
        let half = land::half(w);
        run = Button::new("physics-run", words, does).width(half).off(off).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        step = Button::new("physics-step", "One tick", "Runs the game for a thirtieth of a second").width(half).off(step_off).show(ui);
    });
    if run {
        app.pairing.requests.push(request);
    }
    if step {
        app.pairing.requests.push(Request::Step(1));
    }
}

/// What the list is gathered around, and how far.
fn around(ui: &Ui, lab: &mut PhysicsLab) {
    let places = places(lab);
    let names: Vec<&str> = places.iter().map(|(_, name)| name.as_str()).collect();
    let on = places.iter().position(|(id, _)| *id == lab.focus).unwrap_or(0);
    if let Some(n) = land::one_of(ui, "physics-around", Tip::new("Around", "Lists what is near this, nearest first"), &names, on) {
        let radius = lab.radius;
        lab.look_at(&places[n].0, radius);
    }
    if lab.focus.is_empty() {
        return;
    }
    let tip = Tip::new("Within", "How far from it the list goes");
    let mut radius = lab.radius;
    let mut moved = false;
    land::property(ui, "physics-radius", tip, None, |w| {
        moved = Number::new("physics-radius", tip, w).ends([1.0, 100.0]).step(0.1, 0).unit("units").show(ui, &mut radius)
    });
    if moved {
        let focus = lab.focus.clone();
        lab.look_at(&focus, radius);
    }
}

fn bodies(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let lab = &cx.app.physics_lab;
    let count = lab.bodies.len() + lab.transients.len();
    let none = if lab.focus.is_empty() { "Nothing moves in the level" } else { "Nothing that moves is this near" };
    let subject = lab.subject();
    let mut chose = None;
    live::list(ui, "##physics-bodies", ROWS, count, none, || {
        for b in &lab.bodies {
            let on = subject.is_some_and(|s| s.entity.as_ref() == Some(&b.entity) || s.entity.is_none() && s.object.is_some() && s.object == b.object);
            let name = b.object.clone().unwrap_or_else(|| format!("Body {}", b.entity));
            let speed = length(b.velocity);
            let note = if speed < 0.005 { state(&b.state).to_owned() } else { format!("{speed:.2}") };
            let does = format!("{}, {speed:.2} {SPEED}. Press to follow it", state(&b.state));
            let icon = if b.state == "fixed" { Icon::Lock } else { Icon::Crate };
            if Row::new(&format!("physics-body-{}", b.entity), &name).list().icon(icon).note(&note).selected(on, cx.focused).does(&does).show(ui).clicked {
                chose = Some(Subject { object: b.object.clone(), entity: Some(b.entity.clone()) });
            }
        }
        for shot in &lab.transients {
            let on = subject.is_some_and(|s| s.object.as_ref() == Some(&shot.id));
            let note = shot.velocity.map_or_else(String::new, |v| format!("{:.2}", length(v)));
            let does = shot.name.as_deref().unwrap_or("A shot in the air. Press to follow it");
            if Row::new(&format!("physics-shot-{}", shot.id), &shot.id).list().icon(Icon::Target).note(&note).selected(on, cx.focused).does(does).show(ui).clicked {
                chose = Some(Subject::object(&shot.id));
            }
        }
    });
    if chose.is_some() {
        cx.app.physics_lab.select(chose);
    }
}

/// The strip of readings: press one to hold it, and the game goes on. It
/// stands before the first one is read too.
fn readings(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let lab = &cx.app.physics_lab;
    let at = lab.cursor().map(|(at, sample)| (at, sample.serial, sample.tick));
    let (count, following) = (lab.samples().len(), lab.following());
    let bars = speeds(lab);
    let top = bars.iter().map(|b| b.value).fold(SLOW, f32::max);
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    let does = "How fast it went, a bar a reading. Press one to see it as it was: the game goes on";
    let chart = Chart { id: "physics-speed", name: "Speed", does, bars: &bars, rules: &[], top: top * 1.05, colour: t::GOLD, picks: true };
    let wide = (ui.content_region_avail()[0] - space::EDGE).max(1.0);
    let picked = chart.show_in(ui, [wide, STRIP], at.map(|(_, serial, _)| serial), SPEED).picked;
    end_at(ui, [x, y + STRIP + 2.0 * space::ICON]);
    let words = at.map_or_else(|| NOT_READ.to_owned(), |(at, _, tick)| format!("{} of {count}, tick {tick}", at + 1));
    shown(ui, "physics-reading", Tip::new("Reading", if following { "The newest one" } else { "Held: newer ones come in behind it" }), &words);
    let elsewhere = (lab.map() != cx.app.session.map_name()).then_some("The game runs another level than the one open");
    let elsewhere = elsewhere.or(at.is_none().then_some("It is not read yet"));
    let (mut latest, mut look) = (false, false);
    land::acts(ui, |w| {
        let half = land::half(w);
        let off = following.then_some("It shows the newest already");
        latest = Button::new("physics-latest", "The newest", "Shows each reading as it comes in").width(half).off(off).show(ui);
        ui.same_line_with_spacing(0.0, space::WORD);
        look = Button::new("physics-look", "Look at it", "Goes to where it was in the level").width(half).off(elsewhere).show(ui);
    });
    if latest {
        cx.app.physics_lab.latest();
    } else if let Some(n) = picked.and_then(|id| bars.iter().position(|b| b.id == id)) {
        cx.app.physics_lab.pick(n);
    }
    if look && let Err(why) = frame_cursor(cx.app) {
        cx.app.physics_lab.note = Some(why.into());
    }
}

/// The shown reading, in numbers. A line stands before its number is read.
fn state_of(ui: &Ui, lab: &PhysicsLab) {
    let s = lab.cursor().map(|(_, s)| s);
    let name = lab.name.as_deref().unwrap_or_default();
    let short = if name.is_empty() { NOT_READ } else { name.rsplit('\\').next().unwrap_or(name) };
    shown(ui, "physics-name", Tip::new("Is a", "The tag it was made from").note(name), short);
    let is = s.map_or(NOT_READ, |s| s.state.as_deref().map_or("Not listed", state));
    shown(ui, "physics-state", Tip::new("Is", "Whether it moves, came to rest, or never moves"), is);
    let speed = s.and_then(|s| s.speed).map_or_else(|| NOT_READ.to_owned(), |v| format!("{v:.2} {SPEED}"));
    shown(ui, "physics-fast", Tip::new("Speed", "How fast it goes, any way"), &speed);
    for (id, name, does, value) in [
        ("physics-at", "Place", "Where it is, in the level's units", s.map(|s| s.pos)),
        ("physics-goes", "Goes", "How fast it goes along X, Y and Z", s.and_then(|s| s.velocity)),
        ("physics-spins", "Spins", "How fast it turns about X, Y and Z", s.and_then(|s| s.angular_velocity)),
        ("physics-faces", "Faces", "Which way its front is", s.and_then(|s| s.forward)),
    ] {
        shown(ui, id, Tip::new(name, does), &three(value));
    }
    let contacts = s.and_then(|s| s.contacts.as_deref());
    live::room(ui, "##physics-contacts", TOUCHES as f32 * size::PROPERTY, || match contacts {
        None => shown(ui, "physics-touches", Tip::new("Touches", "What it is against"), NOT_READ),
        Some([]) => shown(ui, "physics-touches", Tip::new("Touches", "What it is against"), "Nothing"),
        Some(rows) => {
            for (n, r) in rows.iter().enumerate() {
                let note = format!("At {} points, pushed by {:.2}, {:.3} apart. Less than 0 apart is inside it", r.points, r.impulse, r.distance);
                let name = if n == 0 { "Touches" } else { "And" };
                shown(ui, &format!("physics-touches-{n}"), Tip::new(name, "What it is against").note(&note), partner(&r.partner));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_is_around_is_always_one_of_the_choices() {
        let mut lab = PhysicsLab::default();
        let ids = |lab: &PhysicsLab| places(lab).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(ids(&lab), [PLAYER, ""]);
        lab.select(Some(Subject::object("crate.1")));
        assert_eq!(ids(&lab), [PLAYER, "crate.1", ""]);
        lab.look_at("crate.1", 5.0);
        lab.select(Some(Subject::object("warthog.2")));
        assert_eq!(ids(&lab), [PLAYER, "warthog.2", "crate.1", ""]);
        lab.select(None);
        lab.look_at("", 5.0);
        assert_eq!(ids(&lab), [PLAYER, ""]);
    }

    #[test]
    fn a_reading_that_came_after_a_gap_is_marked_as_one() {
        let mut lab = PhysicsLab::default();
        lab.select(Some(Subject::object("crate.1")));
        for tick in 0..3 {
            lab.record(tick, [tick as f64, 0.0, 0.0]);
        }
        let bars = speeds(&lab);
        assert_eq!(bars.len(), 3);
        assert!(!bars[0].gap, "nothing is before the first");
        assert_eq!(bars[2].value, 0.0, "a speed that was not read is none");
        let joined: Vec<bool> = lab.samples().iter().skip(1).map(|s| s.joined).collect();
        assert_eq!(bars[1..].iter().map(|b| !b.gap).collect::<Vec<_>>(), joined);
    }

    #[test]
    fn what_was_not_read_says_so() {
        assert_eq!(three(None), "Not read");
        assert_eq!(three(Some([1.0, -2.5, 0.0])), "1.00, -2.50, 0.00");
        assert_eq!((state("inactive"), partner("level"), partner("crate.1")), ("Asleep", "The level", "crate.1"));
    }
}
