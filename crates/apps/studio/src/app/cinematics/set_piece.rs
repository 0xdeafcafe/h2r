//! A cutscene as a set piece (docs/apps/studio/cinematics.md, "Set
//! pieces"): its shots, the actors it moves, the lines it speaks and every
//! call it makes, each with its tick, read from the script's source alone.
//! No UI and no map: [`read`] takes the source text, and [`retime`] and
//! [`add_shot`] give the source with one shot changed.
//!
//! The clock is `hs::cinematic::timeline_in`'s: a literal `(sleep N)` on
//! the script's own sequence moves it `N` ticks, a sleep on what is left
//! of the camera's animation (`(sleep (camera_time))`) moves it to the
//! animation's end, a wait it cannot count is open, and a branch's calls
//! show at the branch's tick. Each camera and actor animation lasts its
//! frame count, from the map ([`hs::cinematic::Lookup`]). The walk here
//! mirrors that one, and keeps what it drops: where each literal sleep is
//! (so a shot can be retimed by rewriting it), each counted sleep of an
//! expression (track [`COUNTED`]: not rewritten, so no edit lands after
//! it) and the calls outside the timeline's tracks (actors, lines and the
//! rest).
//!
//! What is read, and how sure it is:
//!
//! | Piece | From | Label |
//! |---|---|---|
//! | Shot | each `camera_set`, `camera_set_relative`, `camera_set_animation(_relative)` to the next, or to its animation's end | Code: the timeline's clock and the animation's frame count |
//! | Actor | the first argument of a recording, custom animation, teleport, create or `ai_place` call ([`ACTOR_CALLS`]) | Code: the call names; argument order is the builtins' as the maps' decompiled sources use them, not checked against the executable's parameter table |
//! | Line | `sound_impulse_*`, `sound_looping_start`, `ai_play_line*` and the title calls ([`LINE_CALLS`]) | as Actor |
//!
//! Studio never guesses a time: a shot, actor or line after an open wait
//! says so, and a shot whose length no literal sleep sets cannot be
//! retimed.

pub mod edit;

use hs::cinematic::{self, CALLS, Form, Lookup, Track};

/// The track of a counted sleep of an expression (`(sleep (camera_time))`):
/// it moves the clock, but Studio does not rewrite it.
pub const COUNTED: &str = "sleep";

/// Calls that start a shot: the camera goes somewhere new.
pub const SHOT_CALLS: &[&str] = &[
    "camera_set",
    "camera_set_relative",
    "camera_set_animation",
    "camera_set_animation_relative",
];

/// How a call moves an actor, and which argument names what it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorKind {
    /// `recording_play*`: the unit plays a recording (argument 1).
    Recording,
    /// A custom or scenery animation: graph and animation (arguments 1, 2).
    Animation,
    /// Created, destroyed or teleported (to the cutscene flag, argument 1).
    Object,
    /// `ai_place`: a squad or actor placed.
    Ai,
}

impl ActorKind {
    /// How call `name` moves an actor, if it is one of [`ACTOR_CALLS`].
    pub fn of_call(name: &str) -> Option<Self> {
        actor_kind(name)
    }

    pub fn name(self) -> &'static str {
        match self {
            ActorKind::Recording => "recording",
            ActorKind::Animation => "animation",
            ActorKind::Object => "object",
            ActorKind::Ai => "ai",
        }
    }
}

/// The calls that name an actor in their first argument.
pub const ACTOR_CALLS: &[(&str, ActorKind)] = &[
    ("recording_play", ActorKind::Recording),
    ("recording_play_and_delete", ActorKind::Recording),
    ("recording_play_and_hover", ActorKind::Recording),
    ("custom_animation", ActorKind::Animation),
    ("custom_animation_loop", ActorKind::Animation),
    ("custom_animation_relative", ActorKind::Animation),
    ("custom_animation_relative_loop", ActorKind::Animation),
    ("unit_custom_animation_at_frame", ActorKind::Animation),
    ("scenery_animation_start", ActorKind::Animation),
    ("scenery_animation_start_loop", ActorKind::Animation),
    ("scenery_animation_start_relative", ActorKind::Animation),
    ("scenery_animation_start_relative_loop", ActorKind::Animation),
    ("scenery_animation_start_at_frame", ActorKind::Animation),
    ("object_create", ActorKind::Object),
    ("object_create_anew", ActorKind::Object),
    ("object_destroy", ActorKind::Object),
    ("object_teleport", ActorKind::Object),
    ("ai_place", ActorKind::Ai),
];

/// The calls that speak or show a line: `(call, what argument 0 is)`.
pub const LINE_CALLS: &[(&str, LineArg)] = &[
    ("sound_impulse_start", LineArg::Sound),
    ("sound_impulse_start_effect", LineArg::Sound),
    ("sound_impulse_trigger", LineArg::Sound),
    ("sound_looping_start", LineArg::Sound),
    ("ai_play_line", LineArg::LastIsLine),
    ("ai_play_line_at_player", LineArg::LastIsLine),
    ("ai_play_line_on_object", LineArg::LastIsLine),
    ("cinematic_set_title", LineArg::Title),
    ("cinematic_set_title_delayed", LineArg::Title),
];

/// What a line call's arguments hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineArg {
    /// Argument 0 is a sound tag.
    Sound,
    /// The last argument is the dialogue line's name.
    LastIsLine,
    /// Argument 0 is a cutscene title.
    Title,
}

/// One literal `(sleep N)` the walk counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sleep {
    /// The tick it starts at.
    pub tick: u32,
    pub ticks: u32,
    /// The byte span of `N` in the source: what a retime rewrites.
    pub span: (usize, usize),
    /// On the script's own sequence (not in a branch or an argument): the
    /// clock is the same whichever way the script goes, so the sleep can
    /// be rewritten to move what follows.
    pub top: bool,
}

/// One call, at its tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub tick: u32,
    /// The timeline's track (`camera`, `title`, ...), or `actor`, `line`
    /// or `call` for the calls outside its tracks.
    pub track: &'static str,
    pub call: String,
    pub args: Vec<String>,
    /// How long its effect takes, when an argument or the map says: a
    /// travel, a fade, an animation's frames.
    pub ticks: Option<u32>,
    pub span: (usize, usize),
    /// An untimed wait or a branch precedes it: its tick is a lower bound.
    pub after_open: bool,
    /// On the script's own sequence ([`Sleep::top`]).
    pub top: bool,
}

/// One shot: from a camera call to the next, or to the end of its
/// animation when that comes first (the camera holds its last frame
/// after it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    pub index: usize,
    pub call: String,
    pub start: u32,
    pub ticks: u32,
    /// The camera points it names (`camera_set`'s first argument).
    pub points: Vec<String>,
    /// `camera_set`'s travel ticks: the camera eases from the point before
    /// over these.
    pub travel: Option<u32>,
    /// The camera call's span in the source.
    pub span: (usize, usize),
    /// Its start or length is a lower bound: an open wait or a branch
    /// precedes or is inside it, or the camera call is in a branch.
    pub open: bool,
    /// The literal sleep whose value sets the shot's length, when there
    /// is one on the script's own sequence: the last before the next shot.
    pub sleep: Option<Sleep>,
}

/// One thing an actor is made to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cue {
    pub tick: u32,
    pub call: String,
    /// The recording, the `graph animation`, or the flag it is put at.
    pub source: Option<String>,
    /// How long it plays, when the map says: an animation's frames, or a
    /// recording's own length (filled by the editor,
    /// [`SetPiece::time_recordings`]).
    pub ticks: Option<u32>,
    pub after_open: bool,
}

/// Something the cutscene moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    /// The first argument as written: an object name, a squad, or an
    /// expression (`(unit (list_get ...))`).
    pub name: String,
    pub kind: ActorKind,
    /// Whether [`Self::name`] is a plain name (an atom), so the map's
    /// object names can place it.
    pub named: bool,
    pub cues: Vec<Cue>,
    /// Where the scenario places it (its object name's placement), when it
    /// has one; filled by the editor.
    pub placed: Option<[f32; 3]>,
}

/// Where an actor is drawn at a tick, and on what grounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub position: [f32; 3],
    /// `flag` (the last teleport's cutscene flag) or `placement` (the
    /// scenario's placement of its name).
    pub at: &'static str,
}

impl Actor {
    /// Where the actor stands at `tick`: the cutscene flag of the last
    /// `object_teleport` by then, else its placement. Schematic: a
    /// recording holds unit control input (throttle, aim), not positions,
    /// and an animation's root movement is not read, so nothing moves the
    /// actor between those.
    pub fn stand_at(&self, tick: u32, flags: &[cinematic::level::Flag]) -> Option<Stand> {
        let flag = self
            .cues
            .iter()
            .rev()
            .filter(|c| c.call == "object_teleport" && c.tick <= tick)
            .filter_map(|c| c.source.as_deref())
            .find_map(|name| flags.iter().find(|f| f.name.eq_ignore_ascii_case(name)));
        if let Some(f) = flag {
            return Some(Stand {
                position: f.position,
                at: "flag",
            });
        }
        self.placed.map(|position| Stand {
            position,
            at: "placement",
        })
    }

    /// The first tick it is cued, and the last tick a cue with a length
    /// runs to.
    pub fn span(&self) -> (u32, u32) {
        let start = self.cues.iter().map(|c| c.tick).min().unwrap_or(0);
        let end = self
            .cues
            .iter()
            .map(|c| c.tick.saturating_add(c.ticks.unwrap_or(0)))
            .max()
            .unwrap_or(start);
        (start, end)
    }
}

/// A spoken or shown line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub tick: u32,
    pub call: String,
    pub sound: Option<String>,
    /// The dialogue line's or the title's name.
    pub text: Option<String>,
    pub span: (usize, usize),
    pub after_open: bool,
}

/// The cutscene as shots, actors, lines and calls.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SetPiece {
    pub name: String,
    pub ticks: u32,
    /// Waits and branches that could not be timed.
    pub open: u32,
    pub shots: Vec<Shot>,
    pub actors: Vec<Actor>,
    pub lines: Vec<Line>,
    pub calls: Vec<Call>,
    pub sleeps: Vec<Sleep>,
}

impl SetPiece {
    /// Give each recording cue the length `ticks_of` says its recording
    /// has (by name, without case).
    pub fn time_recordings(&mut self, ticks_of: &dyn Fn(&str) -> Option<u32>) {
        for a in &mut self.actors {
            for c in &mut a.cues {
                if c.call.starts_with("recording_play")
                    && let Some(s) = &c.source
                {
                    c.ticks = ticks_of(s);
                }
            }
        }
    }

    /// This piece doing `calls` as well, those of its helpers among them
    /// ([`whole`](super::told::whole)): its shots and actors are theirs. It
    /// is as long as it was, and no source has all of it.
    pub fn doing(&self, calls: Vec<Call>) -> SetPiece {
        SetPiece {
            name: self.name.clone(),
            ticks: self.ticks,
            open: self.open,
            shots: shots(&calls, &[], self.ticks),
            actors: actors(&calls),
            lines: Vec::new(),
            calls,
            sleeps: Vec::new(),
        }
    }

    /// The shot at `tick`: the last that starts at or before it.
    pub fn shot_at(&self, tick: u32) -> Option<&Shot> {
        self.shots.iter().rfind(|s| s.start <= tick)
    }
}

fn ticks_of(form: &Form) -> Option<u32> {
    let v: f64 = form.atom()?.parse().ok()?;
    (v.is_finite() && (0.0..=1.0e6).contains(&v)).then(|| v.round() as u32)
}

fn known(name: &str) -> Option<&'static cinematic::Known> {
    CALLS.iter().find(|k| k.name.eq_ignore_ascii_case(name))
}

fn actor_kind(name: &str) -> Option<ActorKind> {
    ACTOR_CALLS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, k)| *k)
}

fn line_arg(name: &str) -> Option<LineArg> {
    LINE_CALLS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, k)| *k)
}

/// The calls that are control flow, not things the cutscene does.
const FLOW: &[&str] = &["begin", "if", "cond", "begin_random", "sleep", "sleep_until", "sleep_forever", "script"];

struct Walk<'a> {
    source: &'a str,
    lookup: &'a Lookup<'a>,
    tick: u32,
    reach: u32,
    open: u32,
    /// The tick the camera's last move ends at, when known: what
    /// `(camera_time)` counts down to.
    camera: Option<u32>,
    sleeps: Vec<Sleep>,
    calls: Vec<Call>,
}

impl Walk<'_> {
    fn text(&self, f: &Form) -> String {
        let (a, b) = f.span();
        self.source[a..b].to_owned()
    }

    fn call(&mut self, form: &Form, name: &str, args: &[Form], track: &'static str, top: bool, ticks: Option<u32>) {
        let args = args.iter().map(|a| self.text(a)).collect();
        self.calls.push(Call {
            tick: self.tick,
            track,
            call: name.to_owned(),
            args,
            ticks,
            span: form.span(),
            after_open: self.open > 0,
            top,
        });
    }

    fn sequence(&mut self, forms: &[Form], top: bool, stmt: bool) {
        for f in forms {
            self.form(f, top, stmt);
        }
    }

    /// Each of `args` from the same tick, as `hs::cinematic`'s walk does.
    /// Whether any of them moved the clock or the length (a sleep inside).
    fn inside(&mut self, args: &[Form], stmt: bool) -> bool {
        let (at, reach, camera) = (self.tick, self.reach, self.camera);
        let mut moved = false;
        for a in args {
            self.form(a, false, stmt);
            moved |= (self.tick, self.reach) != (at, reach);
            (self.tick, self.reach, self.camera) = (at, reach, camera);
        }
        moved
    }

    /// `top`: on the script's own sequence. `stmt`: in a statement's
    /// place (a sequence's item or a branch's arm), not an argument.
    fn form(&mut self, form: &Form, top: bool, stmt: bool) {
        let Some((name, args)) = form.call() else {
            return;
        };
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "begin" => self.sequence(args, top, stmt),
            "sleep" => match args.first().and_then(ticks_of) {
                Some(n) if args.len() == 1 => {
                    self.sleeps.push(Sleep {
                        tick: self.tick,
                        ticks: n,
                        span: args[0].span(),
                        top,
                    });
                    self.tick = self.tick.saturating_add(n);
                    self.reach = self.reach.max(self.tick);
                }
                // `sleep` with a script argument puts that script to
                // sleep, not this one.
                _ if args.len() > 1 => {}
                _ => match cinematic::sleep_ticks(args, self.tick, self.camera, self.lookup) {
                    Some(n) => {
                        self.call(form, name, args, COUNTED, top, Some(n));
                        self.tick = self.tick.saturating_add(n);
                        self.reach = self.reach.max(self.tick);
                    }
                    None => {
                        self.open += 1;
                        self.call(form, name, args, Track::Wait.name(), top, None);
                        self.inside(args, false);
                    }
                },
            },
            "sleep_until" | "sleep_forever" => {
                self.open += 1;
                self.call(form, name, args, Track::Wait.name(), top, None);
                self.inside(args, false);
            }
            "if" | "cond" | "begin_random" => {
                let (before, before_open) = (self.calls.len(), self.open);
                // An `if`'s arms are statements; its test is not.
                let (test, arms) = match lower.as_str() {
                    "if" => args.split_at(args.len().min(1)),
                    _ => (&args[..0], args),
                };
                let moved_test = self.inside(test, false);
                // Whatever an arm does may not happen, and any time it takes
                // is not counted after the join: what it holds, and what
                // follows, is inferred.
                self.open += 1;
                let moved = self.inside(arms, stmt);
                if !(self.calls.len() > before || moved || moved_test) {
                    self.open = before_open;
                }
            }
            _ => {
                let animation = cinematic::animation_ticks(name, args, self.lookup);
                if let Some(k) = known(name) {
                    let ticks = k.ticks_arg.and_then(|i| args.get(i)).and_then(ticks_of).or(animation);
                    if let Some(t) = ticks {
                        self.reach = self.reach.max(self.tick.saturating_add(t));
                    }
                    if cinematic::CAMERA_MOVES.iter().any(|c| c.eq_ignore_ascii_case(name)) {
                        self.camera = ticks.map(|t| self.tick.saturating_add(t));
                    }
                    self.call(form, name, args, k.track.name(), top, ticks);
                } else if actor_kind(name).is_some() {
                    self.call(form, name, args, "actor", top, animation);
                } else if line_arg(name).is_some() {
                    self.call(form, name, args, "line", top, None);
                } else if (self.lookup.is_script)(name) {
                    self.call(form, name, args, Track::Script.name(), top, None);
                } else if stmt && !FLOW.contains(&lower.as_str()) {
                    self.call(form, name, args, "call", top, None);
                }
                self.inside(args, false);
            }
        }
    }
}

/// The body of the `(script ...)` named `name` in `forms`, as
/// `hs::cinematic::timeline` finds it.
fn body<'a>(forms: &'a [Form], name: &str) -> Result<&'a [Form], String> {
    let script = forms
        .iter()
        .find(|f| f.call().is_some_and(|(head, _)| head == "script"))
        .ok_or("the source holds no (script ...)")?;
    let (_, rest) = script.call().expect("found by its head");
    Ok(match rest.iter().take(3).position(|f| f.atom() == Some(name)) {
        Some(i) => &rest[i + 1..],
        None => rest.get(2..).unwrap_or(&[]),
    })
}

/// Read script `name`'s source as a set piece. `is_script` says which
/// names are the map's other scripts (their calls go on the `script`
/// track). No animation has a length here; [`read_in`] reads them from
/// the map.
pub fn read(source: &str, name: &str, is_script: &dyn Fn(&str) -> bool) -> Result<SetPiece, String> {
    read_in(source, name, &Lookup::scripts(is_script))
}

/// Read script `name`'s source as a set piece, with what `lookup` knows
/// of the map: the animations' lengths and the constant globals.
pub fn read_in(source: &str, name: &str, lookup: &Lookup) -> Result<SetPiece, String> {
    let forms = cinematic::parse(source)?;
    let body = body(&forms, name)?;
    let mut w = Walk {
        source,
        lookup,
        tick: 0,
        reach: 0,
        open: 0,
        camera: None,
        sleeps: Vec::new(),
        calls: Vec::new(),
    };
    w.sequence(body, true, true);
    let ticks = w.reach.max(w.tick);
    let shots = shots(&w.calls, &w.sleeps, ticks);
    let actors = actors(&w.calls);
    let lines = w
        .calls
        .iter()
        .filter_map(|c| {
            let arg = line_arg(&c.call)?;
            let (sound, text) = match arg {
                LineArg::Sound => (c.args.first().map(|a| unquote(a)), None),
                LineArg::LastIsLine => (None, c.args.last().map(|a| unquote(a))),
                LineArg::Title => (None, c.args.first().map(|a| unquote(a))),
            };
            Some(Line {
                tick: c.tick,
                call: c.call.clone(),
                sound,
                text,
                span: c.span,
                after_open: c.after_open,
            })
        })
        .collect();
    Ok(SetPiece {
        name: name.to_owned(),
        ticks,
        open: w.open,
        shots,
        actors,
        lines,
        calls: w.calls,
        sleeps: w.sleeps,
    })
}

fn shots(calls: &[Call], sleeps: &[Sleep], ticks: u32) -> Vec<Shot> {
    let cams: Vec<&Call> = calls
        .iter()
        .filter(|c| SHOT_CALLS.iter().any(|s| s.eq_ignore_ascii_case(&c.call)))
        .collect();
    cams.iter()
        .enumerate()
        .map(|(i, c)| {
            let next = cams.get(i + 1);
            let is_set = c.call.eq_ignore_ascii_case("camera_set")
                || c.call.eq_ignore_ascii_case("camera_set_relative");
            // An animation the map gives a length ends the shot when it
            // comes first: its length is the animation's, not a sleep's.
            let animation = c.ticks.filter(|_| !is_set);
            let mut end = next.map_or(ticks, |n| n.tick);
            if let Some(t) = animation {
                end = end.min(c.tick.saturating_add(t));
            }
            let end = end.max(c.tick);
            // What lies between this camera call and the next, in the text.
            let until = next.map_or(usize::MAX, |n| n.span.0);
            let between = |span: (usize, usize)| span.0 >= c.span.1 && span.1 <= until;
            let waits = calls
                .iter()
                .any(|w| w.track == Track::Wait.name() && between(w.span));
            let sleep = sleeps
                .iter()
                .rfind(|s| s.top && between(s.span))
                .filter(|_| animation.is_none())
                .cloned();
            Shot {
                index: i,
                call: c.call.clone(),
                start: c.tick,
                ticks: end - c.tick,
                points: if is_set { c.args.first().cloned().into_iter().collect() } else { Vec::new() },
                travel: if is_set {
                    c.args.get(1).and_then(|a| a.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0).map(|v| v.round() as u32)
                } else {
                    None
                },
                span: c.span,
                open: c.after_open || waits || !c.top,
                sleep,
            }
        })
        .collect()
}

/// A string argument's text without its quotes, its escapes read: a tag
/// path has one backslash between its parts, as the map holds it.
fn unquote(arg: &str) -> String {
    let t = arg.trim();
    let inner = t.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
    match inner {
        Some(s) => super::words::unescape(s),
        None => t.to_owned(),
    }
}

fn actors(calls: &[Call]) -> Vec<Actor> {
    let mut out: Vec<Actor> = Vec::new();
    for c in calls {
        let Some(kind) = actor_kind(&c.call) else {
            continue;
        };
        let Some(name) = c.args.first() else {
            continue;
        };
        let source = match kind {
            ActorKind::Recording => c.args.get(1).map(|a| unquote(a)),
            ActorKind::Animation => match (c.args.get(1), c.args.get(2)) {
                (Some(g), Some(a)) => Some(format!("{} {}", unquote(g), unquote(a))),
                (Some(g), None) => Some(unquote(g)),
                _ => None,
            },
            ActorKind::Object if c.call.eq_ignore_ascii_case("object_teleport") => {
                c.args.get(1).map(|a| unquote(a))
            }
            ActorKind::Object | ActorKind::Ai => None,
        };
        let cue = Cue {
            tick: c.tick,
            call: c.call.clone(),
            source,
            // An animation's frames; a recording's length is the editor's.
            ticks: c.ticks.filter(|_| kind == ActorKind::Animation),
            after_open: c.after_open,
        };
        match out.iter_mut().find(|a| a.name.eq_ignore_ascii_case(name)) {
            Some(a) => {
                // A unit that plays something is shown by what it plays.
                if matches!(a.kind, ActorKind::Object | ActorKind::Ai)
                    && matches!(kind, ActorKind::Recording | ActorKind::Animation)
                {
                    a.kind = kind;
                }
                a.cues.push(cue);
            }
            None => out.push(Actor {
                name: name.clone(),
                kind,
                named: !name.starts_with('('),
                cues: vec![cue],
                placed: None,
            }),
        }
    }
    out
}

/// Why a shot cannot be changed.
pub type Refused = String;

/// The source with shot `shot` lasting `ticks`: its sleep ([`Shot::sleep`])
/// rewritten by the difference. Refused for a shot no literal sleep on
/// the script's own sequence times, and for a length the sleep cannot
/// reach (it would go below 0).
pub fn retime(source: &str, piece: &SetPiece, shot: usize, ticks: u32) -> Result<String, Refused> {
    let s = piece
        .shots
        .get(shot)
        .ok_or_else(|| format!("no shot {shot} (the cutscene has {})", piece.shots.len()))?;
    let sleep = s.sleep.as_ref().ok_or_else(|| {
        format!(
            "shot {shot} has no literal (sleep N) on the script's own sequence: its length is not the script's to set here"
        )
    })?;
    let now = i64::from(sleep.ticks) + i64::from(ticks) - i64::from(s.ticks);
    if now < 0 {
        return Err(format!(
            "shot {shot} cannot be {ticks} ticks: its last sleep is {} of its {} ticks",
            sleep.ticks, s.ticks
        ));
    }
    let mut out = source.to_owned();
    out.replace_range(sleep.span.0..sleep.span.1, &now.to_string());
    Ok(out)
}

/// The whitespace a line starts with, for the line holding byte `at`.
fn indent(source: &str, at: usize) -> &str {
    let start = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &source[start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// A name the source can carry as a symbol.
fn symbol(name: &str) -> Result<&str, Refused> {
    let ok = !name.is_empty()
        && name
            .bytes()
            .all(|b| !b.is_ascii_whitespace() && !matches!(b, b'(' | b')' | b'"' | b';'));
    if ok {
        Ok(name)
    } else {
        Err(format!("{name:?} is not a camera point name the source can hold"))
    }
}

/// The source with a shot added after shot `after`: `(camera_set point
/// travel)` then `(sleep ticks)`, before the next shot's camera call (or,
/// after the last shot, after its sleep or its camera call). The shots
/// after it start `ticks` later. Refused where the place is in a branch.
pub fn add_shot(
    source: &str,
    piece: &SetPiece,
    after: usize,
    point: &str,
    ticks: u32,
    travel: u32,
) -> Result<String, Refused> {
    let point = symbol(point)?;
    let s = piece
        .shots
        .get(after)
        .ok_or_else(|| format!("no shot {after} (the cutscene has {})", piece.shots.len()))?;
    let next = piece.shots.get(after + 1);
    let top = |span: (usize, usize)| piece.calls.iter().any(|c| c.span == span && c.top);
    let mut out = source.to_owned();
    match next {
        Some(n) => {
            if !top(n.span) {
                return Err(format!("shot {} starts in a branch: a shot cannot go before it", n.index));
            }
            let pad = indent(source, n.span.0).to_owned();
            out.insert_str(
                n.span.0,
                &format!("(camera_set {point} {travel})\n{pad}(sleep {ticks})\n{pad}"),
            );
        }
        None => {
            let at = match &s.sleep {
                Some(sleep) => source[sleep.span.1..]
                    .find(')')
                    .map(|i| sleep.span.1 + i + 1)
                    .ok_or("the shot's sleep does not close")?,
                None if top(s.span) => s.span.1,
                None => {
                    return Err(format!("shot {after} is in a branch: a shot cannot follow it"));
                }
            };
            let pad = indent(source, s.span.0).to_owned();
            out.insert_str(
                at,
                &format!("\n{pad}(camera_set {point} {travel})\n{pad}(sleep {ticks})"),
            );
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "set_piece_tests.rs"]
mod tests;
