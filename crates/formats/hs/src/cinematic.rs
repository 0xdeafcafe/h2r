//! Cinematics as the scripts spell them (docs/apps/studio/cinematics.md, "What
//! a cinematic is"): a script's decompiled source read back as forms, the
//! calls that drive a cutscene picked out by name, and the tick each one
//! runs at when the script is walked from its top.
//!
//! A cinematic has no data of its own in a scenario. It is a script that
//! takes the camera (`camera_control`, `camera_set`), frames the screen
//! (`cinematic_start`, `cinematic_show_letterbox`, `fade_in`), shows a
//! title (`cinematic_set_title`) and waits (`sleep`). [`timeline`] walks
//! the source in order, adds each `sleep` it can count to a clock, and
//! gives every call of [`CALLS`] the clock's tick.
//!
//! Halo 2's own cutscenes put the camera on an animation
//! (`camera_set_animation_relative graph animation unit flag`), play the
//! actors' animations at the same anchor (`custom_animation_relative`,
//! `scenery_animation_start_relative`) and sleep on what is left of the
//! camera's move (`(sleep (- (camera_time) sound_offset))`). With a
//! [`Lookup`] that knows the map's animation lengths and constant
//! globals ([`timeline_in`]), each animation lasts its frame count (one a
//! tick, [`animation_ticks`]) and such a sleep is counted ([`value`]).
//! What the walk still cannot time (`sleep_until`, a `sleep` of an
//! expression it cannot work out, a branch) is counted in
//! [`Timeline::open`]: the ticks after it are a lower bound.
//!
//! The game and the editor both read cinematics through this module, so
//! `cinematic.list` in each names the same scripts.

/// The game's tick rate: `sleep` and `camera_set` count in these.
pub const TICKS_PER_SECOND: u32 = 30;

/// A form of the source: an atom or a parenthesised list, with its byte
/// span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    Atom {
        text: String,
        start: usize,
        end: usize,
    },
    List {
        items: Vec<Form>,
        start: usize,
        end: usize,
    },
}

impl Form {
    pub fn span(&self) -> (usize, usize) {
        match self {
            Form::Atom { start, end, .. } | Form::List { start, end, .. } => (*start, *end),
        }
    }

    /// An atom's text.
    pub fn atom(&self) -> Option<&str> {
        match self {
            Form::Atom { text, .. } => Some(text),
            Form::List { .. } => None,
        }
    }

    /// A list's head atom and the forms after it.
    pub fn call(&self) -> Option<(&str, &[Form])> {
        match self {
            Form::List { items, .. } => {
                let (head, args) = items.split_first()?;
                Some((head.atom()?, args))
            }
            Form::Atom { .. } => None,
        }
    }
}

/// Read `source` as forms. A string is one atom, without its quotes; a
/// `;` comment runs to the end of its line.
pub fn parse(source: &str) -> Result<Vec<Form>, String> {
    let bytes = source.as_bytes();
    let mut stack: Vec<(usize, Vec<Form>)> = Vec::new();
    let mut top: Vec<Form> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => {
                stack.push((i, std::mem::take(&mut top)));
                i += 1;
            }
            b')' => {
                let (start, outer) = stack
                    .pop()
                    .ok_or_else(|| format!("a `)` at byte {i} closes nothing"))?;
                let items = std::mem::replace(&mut top, outer);
                top.push(Form::List {
                    items,
                    start,
                    end: i + 1,
                });
                i += 1;
            }
            b';' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => {
                let start = i;
                let mut text = Vec::new();
                i += 1;
                loop {
                    match bytes.get(i) {
                        None => return Err(format!("the string at byte {start} does not end")),
                        Some(b'"') => break,
                        Some(b'\\') if i + 1 < bytes.len() => {
                            text.push(bytes[i + 1]);
                            i += 2;
                        }
                        Some(&b) => {
                            text.push(b);
                            i += 1;
                        }
                    }
                }
                i += 1;
                top.push(Form::Atom {
                    text: String::from_utf8_lossy(&text).into_owned(),
                    start,
                    end: i,
                });
            }
            b if b.is_ascii_whitespace() => i += 1,
            _ => {
                let start = i;
                while i < bytes.len()
                    && !bytes[i].is_ascii_whitespace()
                    && !matches!(bytes[i], b'(' | b')' | b'"' | b';')
                {
                    i += 1;
                }
                top.push(Form::Atom {
                    text: source[start..i].to_owned(),
                    start,
                    end: i,
                });
            }
        }
    }
    match stack.last() {
        Some((start, _)) => Err(format!("the `(` at byte {start} is not closed")),
        None => Ok(top),
    }
}

/// The row of the timeline a call belongs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Track {
    /// The cinematic's frame: start, stop, skip, letterbox, camera control.
    Control,
    /// Where the camera is: a camera point, an animation, a field of view.
    Camera,
    /// A chapter title.
    Title,
    /// A fade to or from a colour.
    Fade,
    /// A recording played on a unit.
    Recording,
    /// A call of another script of the map.
    Script,
    /// A wait the walk cannot time.
    Wait,
}

impl Track {
    pub const ALL: [Track; 7] = [
        Track::Control,
        Track::Camera,
        Track::Title,
        Track::Fade,
        Track::Recording,
        Track::Script,
        Track::Wait,
    ];

    /// The name the agent APIs use.
    pub const fn name(self) -> &'static str {
        match self {
            Track::Control => "control",
            Track::Camera => "camera",
            Track::Title => "title",
            Track::Fade => "fade",
            Track::Recording => "recording",
            Track::Script => "script",
            Track::Wait => "wait",
        }
    }
}

/// One call the timeline shows: its track, and which argument (from 0)
/// holds how many ticks it runs for, when one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    pub name: &'static str,
    pub track: Track,
    pub ticks_arg: Option<usize>,
}

const fn known(name: &'static str, track: Track, ticks_arg: Option<usize>) -> Known {
    Known {
        name,
        track,
        ticks_arg,
    }
}

/// The calls that drive a cutscene, by the name the game's function table
/// gives them.
pub const CALLS: &[Known] = &[
    known("cinematic_start", Track::Control, None),
    known("cinematic_stop", Track::Control, None),
    known("cinematic_skip_start", Track::Control, None),
    known("cinematic_skip_stop", Track::Control, None),
    known("cinematic_show_letterbox", Track::Control, None),
    known("camera_control", Track::Control, None),
    known("camera_set", Track::Camera, Some(1)),
    known("camera_set_relative", Track::Camera, Some(1)),
    known("camera_set_animation", Track::Camera, None),
    known("camera_set_animation_relative", Track::Camera, None),
    known("camera_set_field_of_view", Track::Camera, Some(1)),
    known("camera_set_first_person", Track::Camera, None),
    known("camera_set_dead", Track::Camera, None),
    known("cinematic_set_title", Track::Title, None),
    known("cinematic_set_title_delayed", Track::Title, None),
    known("fade_in", Track::Fade, Some(3)),
    known("fade_out", Track::Fade, Some(3)),
    known("recording_play", Track::Recording, None),
    known("recording_play_and_delete", Track::Recording, None),
    known("recording_play_and_hover", Track::Recording, None),
];

/// The calls whose presence in a script's own source makes it a
/// cinematic.
pub const MARKERS: &[&str] = &[
    "cinematic_start",
    "camera_set",
    "camera_set_relative",
    "camera_set_animation",
    "camera_set_animation_relative",
    "cinematic_set_title",
    "cinematic_set_title_delayed",
];

fn lookup(name: &str) -> Option<&'static Known> {
    CALLS.iter().find(|k| k.name.eq_ignore_ascii_case(name))
}

/// The calls that move the camera to a new place: what `camera_time`
/// counts down is the last of these to run.
pub const CAMERA_MOVES: &[&str] = &[
    "camera_set",
    "camera_set_relative",
    "camera_set_animation",
    "camera_set_animation_relative",
];

/// One call that plays an animation of a graph: the argument (from 0)
/// that names the graph tag (the animation's name is the next), and the
/// argument that gives the frame it starts at, for the calls that take
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plays {
    pub name: &'static str,
    pub graph_arg: usize,
    pub start_arg: Option<usize>,
}

const fn plays(name: &'static str, graph_arg: usize, start_arg: Option<usize>) -> Plays {
    Plays {
        name,
        graph_arg,
        start_arg,
    }
}

/// The calls whose length is their animation's frame count, with the
/// argument order the maps' decompiled sources use. The looping calls
/// have no end and are not here.
pub const ANIMATIONS: &[Plays] = &[
    plays("camera_set_animation", 0, None),
    plays("camera_set_animation_relative", 0, None),
    plays("custom_animation", 1, None),
    plays("custom_animation_relative", 1, None),
    plays("scenery_animation_start", 1, None),
    plays("scenery_animation_start_relative", 1, None),
    plays("scenery_animation_start_at_frame", 1, Some(3)),
    plays("unit_custom_animation_at_frame", 1, Some(4)),
];

fn no_frames(_: &str, _: &str) -> Option<u32> {
    None
}

fn no_global(_: &str) -> Option<f64> {
    None
}

/// What the walk reads from the map besides the script's source.
#[derive(Clone, Copy)]
pub struct Lookup<'a> {
    /// Whether a call's name is another script of the map.
    pub is_script: &'a dyn Fn(&str) -> bool,
    /// How many frames animation `animation` (the second argument) of
    /// graph tag `graph` (the first, its path as the source spells it)
    /// has. One frame plays a tick.
    pub frames: &'a dyn Fn(&str, &str) -> Option<u32>,
    /// The value of a global no script changes ([`constants`]).
    pub global: &'a dyn Fn(&str) -> Option<f64>,
}

impl<'a> Lookup<'a> {
    /// Scripts only: no animation has a length and no global a value.
    pub fn scripts(is_script: &'a dyn Fn(&str) -> bool) -> Self {
        Self {
            is_script,
            frames: &no_frames,
            global: &no_global,
        }
    }
}

/// How many ticks call `name` with `args` plays an animation for: its
/// animation's frame count from `lookup`, less the frame it starts at.
/// `None` for a call that is not one of [`ANIMATIONS`], or an animation
/// the lookup does not know.
pub fn animation_ticks(name: &str, args: &[Form], lookup: &Lookup) -> Option<u32> {
    let p = ANIMATIONS
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))?;
    let graph = args.get(p.graph_arg)?.atom()?;
    let animation = args.get(p.graph_arg + 1)?.atom()?;
    let frames = (lookup.frames)(graph, animation)?;
    let start = p
        .start_arg
        .and_then(|i| args.get(i))
        .and_then(ticks_of)
        .unwrap_or(0);
    Some(frames.saturating_sub(start))
}

/// The value of expression `form` at tick `now`, when the walk can work
/// it out: a number, a global the lookup knows, `(camera_time)` (the
/// ticks left until `camera`, the end of the camera's last move), and
/// `+`, `-`, `*`, `min` and `max` of those.
pub fn value(form: &Form, now: u32, camera: Option<u32>, lookup: &Lookup) -> Option<f64> {
    if let Some(a) = form.atom() {
        return match a.parse::<f64>() {
            Ok(v) => v.is_finite().then_some(v),
            Err(_) => (lookup.global)(a).filter(|v| v.is_finite()),
        };
    }
    let (head, args) = form.call()?;
    let all = || {
        args.iter()
            .map(|a| value(a, now, camera, lookup))
            .collect::<Option<Vec<f64>>>()
    };
    match head.to_ascii_lowercase().as_str() {
        "camera_time" if args.is_empty() => Some(f64::from(camera?.saturating_sub(now))),
        "+" => Some(all()?.iter().sum()),
        "*" => Some(all()?.iter().product()),
        "-" => match all()?.as_slice() {
            [x] => Some(-x),
            [x, rest @ ..] => Some(x - rest.iter().sum::<f64>()),
            [] => None,
        },
        "min" => all()?.into_iter().reduce(f64::min),
        "max" => all()?.into_iter().reduce(f64::max),
        _ => None,
    }
}

/// The ticks `(sleep arg)` waits at tick `now`: [`value`] of its one
/// argument, rounded. An expression below 0 waits none (a sleep on
/// `camera_time` the camera has already passed ends at once); a written
/// number below 0 is not counted. `None` when the walk cannot work it
/// out, or the sleep names a script (it puts that one to sleep).
pub fn sleep_ticks(args: &[Form], now: u32, camera: Option<u32>, lookup: &Lookup) -> Option<u32> {
    let [arg] = args else {
        return None;
    };
    let v = value(arg, now, camera, lookup)?;
    if v > 1.0e6 || (v < 0.0 && arg.atom().is_some()) {
        return None;
    }
    Some(v.max(0.0).round() as u32)
}

/// The globals of `sources` (each a script or global's decompiled
/// source) whose value is known wherever a script reads it: those
/// declared with a number (`(global short sound_offset 15)`) that no
/// source `set`s. Keyed by the name in lower case.
pub fn constants<'a>(sources: impl IntoIterator<Item = &'a str>) -> std::collections::BTreeMap<String, f64> {
    fn sets(forms: &[Form], out: &mut Vec<String>) {
        for f in forms {
            if let Form::List { items, .. } = f {
                if let Some(("set", [name, ..])) = f.call()
                    && let Some(n) = name.atom()
                {
                    out.push(n.to_ascii_lowercase());
                }
                sets(items, out);
            }
        }
    }
    let (mut declared, mut set) = (std::collections::BTreeMap::new(), Vec::new());
    for source in sources {
        let Ok(forms) = parse(source) else {
            continue;
        };
        for f in &forms {
            if let Some(("global", [_, name, init])) = f.call()
                && let (Some(n), Some(Ok(v))) = (name.atom(), init.atom().map(str::parse::<f64>))
                && v.is_finite()
            {
                declared.insert(n.to_ascii_lowercase(), v);
            }
        }
        sets(&forms, &mut set);
    }
    for n in set {
        declared.remove(&n);
    }
    declared
}

/// One call on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The tick the call runs at, counted from the script's first.
    pub tick: u32,
    pub track: Track,
    /// The call's name as the source spells it.
    pub call: String,
    /// Each argument's source text.
    pub args: Vec<String>,
    /// How long the call's effect takes, when an argument or the map
    /// says: the ticks a camera takes to reach its point, a fade's length,
    /// a camera animation's frames ([`animation_ticks`]).
    pub ticks: Option<u32>,
    /// The call's byte span in the source.
    pub span: (usize, usize),
    /// Whether an untimed wait or a branch came before it, so `tick` is a
    /// lower bound.
    pub after_open: bool,
}

impl Event {
    /// The first argument: a camera point, a title, a recording's unit.
    pub fn subject(&self) -> Option<&str> {
        self.args.first().map(String::as_str)
    }
}

/// A script's cutscene calls in the order the walk meets them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timeline {
    pub events: Vec<Event>,
    /// Ticks the counted sleeps add up to, with the longest effect that
    /// outlasts them.
    pub ticks: u32,
    /// Waits and branches the walk could not time.
    pub open: u32,
}

impl Timeline {
    /// Whether the script's own source makes it a cinematic.
    pub fn is_cinematic(&self) -> bool {
        self.events
            .iter()
            .any(|e| MARKERS.iter().any(|m| m.eq_ignore_ascii_case(&e.call)))
    }

    /// The camera point each `camera_set` names, once each, in order.
    pub fn camera_points(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for e in &self.events {
            if matches!(e.call.as_str(), "camera_set" | "camera_set_relative")
                && let Some(p) = e.subject()
                && !out.iter().any(|o| o.eq_ignore_ascii_case(p))
            {
                out.push(p);
            }
        }
        out
    }

    /// The title each `cinematic_set_title` names, once each, in order.
    pub fn titles(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for e in &self.events {
            if e.track == Track::Title
                && let Some(t) = e.subject()
                && !out.iter().any(|o| o.eq_ignore_ascii_case(t))
            {
                out.push(t);
            }
        }
        out
    }

    /// The `camera_set` in effect at `tick` and the one before it: the
    /// camera travels from `from` (where it was when `to` ran) and is at
    /// `to`'s point `to.ticks` after `to.tick`.
    pub fn camera_at(&self, tick: u32) -> Option<(Option<&Event>, &Event)> {
        let sets: Vec<&Event> = self
            .events
            .iter()
            .filter(|e| e.call == "camera_set" && e.tick <= tick)
            .collect();
        let to = *sets.last()?;
        let from = sets.len().checked_sub(2).map(|i| sets[i]);
        Some((from, to))
    }
}

/// A literal count of ticks: a whole number, or a real the decompiler
/// printed with a fraction.
fn ticks_of(form: &Form) -> Option<u32> {
    let v: f64 = form.atom()?.parse().ok()?;
    (v.is_finite() && (0.0..=1.0e6).contains(&v)).then(|| v.round() as u32)
}

struct Walk<'a> {
    source: &'a str,
    lookup: &'a Lookup<'a>,
    out: Timeline,
    tick: u32,
    reach: u32,
    /// The tick the camera's last move ends at, when the walk knows it:
    /// what `(camera_time)` counts down to.
    camera: Option<u32>,
}

impl Walk<'_> {
    fn text(&self, f: &Form) -> String {
        let (a, b) = f.span();
        self.source[a..b].to_owned()
    }

    fn event(&mut self, form: &Form, name: &str, args: &[Form], track: Track, ticks: Option<u32>) {
        if let Some(t) = ticks {
            self.reach = self.reach.max(self.tick.saturating_add(t));
        }
        self.out.events.push(Event {
            tick: self.tick,
            track,
            call: name.to_owned(),
            args: args.iter().map(|a| self.text(a)).collect(),
            ticks,
            span: form.span(),
            after_open: self.out.open > 0,
        });
    }

    /// Walk `forms` one after another: each runs when the one before it
    /// has finished.
    fn sequence(&mut self, forms: &[Form]) {
        for f in forms {
            self.form(f);
        }
    }

    /// Walk the arguments of a call that is not a sequence: their calls
    /// show at this tick, and the time they take is not counted, in the
    /// clock or in the length.
    /// Whether any of them moved the clock or the length (a sleep inside).
    fn inside(&mut self, args: &[Form]) -> bool {
        let (at, reach, camera) = (self.tick, self.reach, self.camera);
        let mut moved = false;
        for a in args {
            self.form(a);
            moved |= (self.tick, self.reach) != (at, reach);
            (self.tick, self.reach, self.camera) = (at, reach, camera);
        }
        moved
    }

    fn form(&mut self, form: &Form) {
        let Some((name, args)) = form.call() else {
            return;
        };
        match name.to_ascii_lowercase().as_str() {
            "begin" => self.sequence(args),
            // `sleep` with a script argument puts that script to sleep,
            // not this one.
            "sleep" if args.len() > 1 => {}
            "sleep" => match sleep_ticks(args, self.tick, self.camera, self.lookup) {
                Some(n) => {
                    self.tick = self.tick.saturating_add(n);
                    self.reach = self.reach.max(self.tick);
                }
                None => {
                    self.out.open += 1;
                    self.event(form, name, args, Track::Wait, None);
                    self.inside(args);
                }
            },
            "sleep_until" | "sleep_forever" => {
                self.out.open += 1;
                self.event(form, name, args, Track::Wait, None);
                self.inside(args);
            }
            "if" | "cond" | "begin_random" => {
                let (before, before_open) = (self.out.events.len(), self.out.open);
                // A branch may or may not run, and the time it takes is not
                // counted after the join: what it holds, and what follows, is
                // inferred when it holds cutscene calls or moves the clock.
                self.out.open += 1;
                let moved = self.inside(args);
                if !(self.out.events.len() > before || moved) {
                    self.out.open = before_open;
                }
            }
            _ => {
                if let Some(k) = lookup(name) {
                    let ticks = k
                        .ticks_arg
                        .and_then(|i| args.get(i))
                        .and_then(ticks_of)
                        .or_else(|| animation_ticks(name, args, self.lookup));
                    if CAMERA_MOVES.iter().any(|c| c.eq_ignore_ascii_case(name)) {
                        self.camera = ticks.map(|t| self.tick.saturating_add(t));
                    }
                    self.event(form, name, args, k.track, ticks);
                } else if (self.lookup.is_script)(name) {
                    self.event(form, name, args, Track::Script, None);
                }
                self.inside(args);
            }
        }
    }
}

/// The timeline of script `name` from its decompiled `source`
/// (`(script <kind> [<type>] <name> <body>...)`). `is_script` says whether
/// a call's name is another script of the map. No animation has a length
/// here; [`timeline_in`] reads them from the map.
pub fn timeline(
    source: &str,
    name: &str,
    is_script: &dyn Fn(&str) -> bool,
) -> Result<Timeline, String> {
    timeline_in(source, name, &Lookup::scripts(is_script))
}

/// The timeline of script `name`, with what `lookup` knows of the map:
/// each camera animation lasts its frame count, and a sleep on
/// `(camera_time)` or a constant global is counted.
pub fn timeline_in(source: &str, name: &str, lookup: &Lookup) -> Result<Timeline, String> {
    let forms = parse(source)?;
    let script = forms
        .iter()
        .find(|f| f.call().is_some_and(|(head, _)| head == "script"))
        .ok_or("the source holds no (script ...)")?;
    let (_, rest) = script.call().expect("found by its head");
    // The header is the kind, a type for the kinds that return one, and
    // the name; the body is what follows the name.
    let body = match rest.iter().take(3).position(|f| f.atom() == Some(name)) {
        Some(i) => &rest[i + 1..],
        None => rest.get(2..).unwrap_or(&[]),
    };
    let mut walk = Walk {
        source,
        lookup,
        out: Timeline::default(),
        tick: 0,
        reach: 0,
        camera: None,
    };
    walk.sequence(body);
    walk.out.ticks = walk.reach.max(walk.tick);
    Ok(walk.out)
}

/// The scenario data a cutscene's calls name: cutscene flags, camera
/// points and titles, as elements of the scenario root's blocks
/// (docs/games/h1/campaign/scripts.md, "Level data the scripts name";
/// `h1_campaign::scripts::level::h2` writes the same layout).
pub mod level {
    /// Cutscene flags: (root offset, element size). Name (32 bytes) `+4`,
    /// position `+0x24`, facing (yaw, pitch) `+0x30`.
    pub const FLAGS: (usize, usize) = (0x1e0, 0x38);
    /// Camera points: flags and type `+0`, name (32 bytes) `+4`, position
    /// `+0x28`, orientation (yaw, pitch, roll) `+0x34`.
    pub const CAMERA_POINTS: (usize, usize) = (0x1e8, 0x40);
    /// Cutscene titles: name string ID `+0`; from `+0x18`, seconds: the fade
    /// in, how long after its start the title begins to go, and the fade out
    /// (`0x13c8ec`..`0x13c924` draws it by these, `0x13c744` ends it).
    pub const TITLES: (usize, usize) = (0x1f0, 0x24);
    /// A sanity bound on a block's count, not the engine's.
    pub const MAX: usize = 0x1000;

    const NAME: usize = 4;
    const NAME_LEN: usize = 32;
    pub const FLAG_POSITION: usize = 0x24;
    pub const FLAG_FACING: usize = 0x30;
    pub const POINT_POSITION: usize = 0x28;
    pub const POINT_ORIENTATION: usize = 0x34;
    const TITLE_SECONDS: usize = 0x18;

    fn name(e: &[u8]) -> String {
        let b = &e[NAME..NAME + NAME_LEN];
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    }

    fn reals<const N: usize>(e: &[u8], at: usize) -> [f32; N] {
        std::array::from_fn(|i| {
            f32::from_le_bytes(
                e[at + 4 * i..at + 4 * i + 4]
                    .try_into()
                    .expect("four bytes"),
            )
        })
    }

    fn put_reals(e: &mut [u8], at: usize, v: &[f32]) {
        for (i, x) in v.iter().enumerate() {
            e[at + 4 * i..at + 4 * i + 4].copy_from_slice(&x.to_le_bytes());
        }
    }

    /// One camera point.
    #[derive(Debug, Clone, PartialEq)]
    pub struct CameraPoint {
        pub name: String,
        pub position: [f32; 3],
        /// Yaw, pitch and roll, radians.
        pub orientation: [f32; 3],
    }

    impl CameraPoint {
        /// Read one element; `None` when it is not one element long.
        pub fn parse(e: &[u8]) -> Option<Self> {
            (e.len() == CAMERA_POINTS.1).then(|| Self {
                name: name(e),
                position: reals(e, POINT_POSITION),
                orientation: reals(e, POINT_ORIENTATION),
            })
        }

        /// `e` with this point's position and orientation written over
        /// its own; every other byte, the name included, is kept.
        pub fn place(&self, e: &mut [u8]) {
            put_reals(e, POINT_POSITION, &self.position);
            put_reals(e, POINT_ORIENTATION, &self.orientation);
        }
    }

    /// One cutscene flag.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Flag {
        pub name: String,
        pub position: [f32; 3],
        /// Yaw and pitch, radians.
        pub facing: [f32; 2],
    }

    impl Flag {
        pub fn parse(e: &[u8]) -> Option<Self> {
            (e.len() == FLAGS.1).then(|| Self {
                name: name(e),
                position: reals(e, FLAG_POSITION),
                facing: reals(e, FLAG_FACING),
            })
        }
    }

    /// One cutscene title: what the scripts name by its index.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Title {
        /// The name's string ID.
        pub name_id: u32,
        /// The fade in, the time from the start to the fade out, and the fade
        /// out, seconds. The second takes in the first.
        pub seconds: [f32; 3],
    }

    impl Title {
        pub fn parse(e: &[u8]) -> Option<Self> {
            (e.len() == TITLES.1).then(|| Self {
                name_id: u32::from_le_bytes(e[..4].try_into().expect("four bytes")),
                seconds: reals(e, TITLE_SECONDS),
            })
        }

        /// How long the title is on screen, in ticks.
        pub fn ticks(&self) -> u32 {
            let s: f32 = self.seconds[1..]
                .iter()
                .copied()
                .filter(|v| v.is_finite() && *v > 0.0)
                .sum();
            (s * super::TICKS_PER_SECOND as f32).round() as u32
        }
    }

    /// An invented camera point element, for tests and fixtures.
    pub fn camera_point_element(p: &CameraPoint) -> Vec<u8> {
        let mut e = vec![0; CAMERA_POINTS.1];
        let n = p.name.as_bytes();
        e[NAME..NAME + n.len().min(NAME_LEN - 1)].copy_from_slice(&n[..n.len().min(NAME_LEN - 1)]);
        p.place(&mut e);
        e
    }

    /// An invented cutscene flag element, for tests and fixtures.
    pub fn flag_element(f: &Flag) -> Vec<u8> {
        let mut e = vec![0; FLAGS.1];
        let n = f.name.as_bytes();
        e[NAME..NAME + n.len().min(NAME_LEN - 1)].copy_from_slice(&n[..n.len().min(NAME_LEN - 1)]);
        put_reals(&mut e, FLAG_POSITION, &f.position);
        put_reals(&mut e, FLAG_FACING, &f.facing);
        e
    }

    /// An invented title element, for tests and fixtures.
    pub fn title_element(t: &Title) -> Vec<u8> {
        let mut e = vec![0; TITLES.1];
        e[..4].copy_from_slice(&t.name_id.to_le_bytes());
        put_reals(&mut e, TITLE_SECONDS, &t.seconds);
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_elements_read_back_and_a_move_keeps_every_other_byte() {
        use level::{CameraPoint, Flag, Title};
        let p = CameraPoint {
            name: "cam_a".into(),
            position: [1.0, 2.0, 3.0],
            orientation: [0.5, -0.25, 0.0],
        };
        let mut e = level::camera_point_element(&p);
        assert_eq!(e.len(), level::CAMERA_POINTS.1);
        // The flags and type word is not the point's to change.
        e[0] = 7;
        assert_eq!(CameraPoint::parse(&e).unwrap(), p);
        let moved = CameraPoint {
            position: [9.0, 8.0, 7.0],
            ..p.clone()
        };
        let before = e.clone();
        moved.place(&mut e);
        assert_eq!(CameraPoint::parse(&e).unwrap(), moved);
        assert_eq!(e[..level::POINT_POSITION], before[..level::POINT_POSITION]);
        assert_eq!(
            e[level::POINT_ORIENTATION..],
            before[level::POINT_ORIENTATION..]
        );
        assert!(CameraPoint::parse(&e[1..]).is_none());

        let f = Flag {
            name: "flag_one".into(),
            position: [4.0, 5.0, 6.0],
            facing: [1.5, 0.0],
        };
        assert_eq!(Flag::parse(&level::flag_element(&f)).unwrap(), f);
        let t = Title {
            name_id: 0x0500_0002,
            seconds: [0.5, 2.0, 0.5],
        };
        let read = Title::parse(&level::title_element(&t)).unwrap();
        assert_eq!(read, t);
        assert_eq!(read.ticks(), 75, "the fade in is part of the 2 seconds");
    }

    const INTRO: &str = "(script static void intro\n  (begin\n    (cinematic_start)\n    \
        (camera_control true)\n    (camera_set cam_a 0)\n    (sleep 30)\n    \
        (camera_set cam_b 60)\n    (cinematic_set_title title_one)\n    (sleep 90)\n    \
        (fade_out 0 0 0 15)\n    (sleep 15)\n    (helper)\n    (cinematic_stop)))\n";

    fn intro() -> Timeline {
        timeline(INTRO, "intro", &|n| n == "helper").unwrap()
    }

    #[test]
    fn forms_keep_their_spans_strings_and_comments() {
        let f = parse("(a \"b c)\" ; not (this\n (d 1))").unwrap();
        assert_eq!(f.len(), 1);
        let (head, args) = f[0].call().unwrap();
        assert_eq!(head, "a");
        assert_eq!(args[0].atom(), Some("b c)"));
        assert_eq!(args[0].span(), (3, 9));
        assert_eq!(args[1].call().unwrap().0, "d");
        assert_eq!(f[0].span(), (0, 29));
        assert!(parse("(a (b)").unwrap_err().contains("not closed"));
        assert!(parse("a)").unwrap_err().contains("closes nothing"));
        assert!(parse("(\"a").unwrap_err().contains("does not end"));
    }

    #[test]
    fn literal_sleeps_time_each_cutscene_call() {
        let t = intro();
        let rows: Vec<_> = t
            .events
            .iter()
            .map(|e| (e.tick, e.track, e.call.as_str(), e.ticks))
            .collect();
        assert_eq!(
            rows,
            [
                (0, Track::Control, "cinematic_start", None),
                (0, Track::Control, "camera_control", None),
                (0, Track::Camera, "camera_set", Some(0)),
                (30, Track::Camera, "camera_set", Some(60)),
                (30, Track::Title, "cinematic_set_title", None),
                (120, Track::Fade, "fade_out", Some(15)),
                (135, Track::Script, "helper", None),
                (135, Track::Control, "cinematic_stop", None),
            ]
        );
        assert_eq!((t.ticks, t.open), (135, 0));
        assert!(t.is_cinematic());
        assert_eq!(t.camera_points(), ["cam_a", "cam_b"]);
        assert_eq!(t.titles(), ["title_one"]);
        // Each event's span is its call in the source.
        let set = &t.events[3];
        assert_eq!(&INTRO[set.span.0..set.span.1], "(camera_set cam_b 60)");
        assert_eq!(set.subject(), Some("cam_b"));
    }

    #[test]
    fn the_camera_in_effect_is_the_last_set_before_the_tick() {
        let t = intro();
        assert!(t.camera_at(0).unwrap().0.is_none());
        assert_eq!(t.camera_at(29).unwrap().1.subject(), Some("cam_a"));
        let (from, to) = t.camera_at(45).unwrap();
        assert_eq!(from.unwrap().subject(), Some("cam_a"));
        assert_eq!(
            (to.subject(), to.tick, to.ticks),
            (Some("cam_b"), 30, Some(60))
        );
        assert!(Timeline::default().camera_at(10).is_none());
    }

    #[test]
    fn an_effect_that_outlasts_the_sleeps_sets_the_length() {
        let t = timeline(
            "(script dormant tail\n  (camera_set cam_a 0)\n  (sleep 10)\n  (camera_set cam_b 90))\n",
            "tail",
            &|_| false,
        )
        .unwrap();
        assert_eq!(t.ticks, 100);
        assert_eq!(t.events[1].tick, 10);
    }

    #[test]
    fn untimed_waits_and_branches_are_counted_not_guessed() {
        let src = "(script startup mission\n  (begin\n    (sleep_until (volume_test_objects tv (players)) 15)\n    \
            (if (cinematic_skip_start) (begin (camera_set cam_a 0) (sleep 300)))\n    \
            (sleep (sound_time snd))\n    (sleep 5 other)\n    (cinematic_set_title title_one)))\n";
        let t = timeline(src, "mission", &|_| false).unwrap();
        let calls: Vec<_> = t
            .events
            .iter()
            .map(|e| (e.call.as_str(), e.tick, e.after_open))
            .collect();
        assert_eq!(
            calls,
            [
                ("sleep_until", 0, true),
                ("cinematic_skip_start", 0, true),
                ("camera_set", 0, true),
                ("sleep", 0, true),
                ("cinematic_set_title", 0, true),
            ]
        );
        // The wait, the branch and the sleep of an expression; the sleep
        // inside the branch and the sleep of another script add nothing.
        assert_eq!((t.open, t.ticks), (3, 0));
        assert!(t.is_cinematic());
    }

    /// A branch's calls and what follows it are inferred, and so is what
    /// follows a branch that only sleeps (its time is not counted).
    #[test]
    fn a_branch_marks_what_it_holds_and_what_follows_as_inferred() {
        let src = "(script static void s\n  (begin\n    (camera_set cam_a 0)\n    \
            (if (some_test) (begin (cinematic_set_title t)))\n    (sleep 5)\n    (camera_set cam_b 0)))\n";
        let t = timeline(src, "s", &|_| false).unwrap();
        let open: Vec<_> = t.events.iter().map(|e| e.after_open).collect();
        assert_eq!(open, [false, true, true]);
        assert_eq!(t.open, 1);
        let src = "(script static void s\n  (begin\n    (camera_set cam_a 0)\n    (sleep 30)\n    \
            (if (some_test) (sleep 10))\n    (camera_set cam_b 0)))\n";
        let t = timeline(src, "s", &|_| false).unwrap();
        let open: Vec<_> = t.events.iter().map(|e| e.after_open).collect();
        assert_eq!(open, [false, true], "a conditional sleep leaves what follows a lower bound");
        assert_eq!(t.open, 1);
        // A branch that does nothing leaves the clock certain.
        let src = "(script static void s\n  (begin\n    (camera_set cam_a 0)\n    (if (some_test) (begin))\n    \
            (camera_set cam_b 0)))\n";
        let t = timeline(src, "s", &|_| false).unwrap();
        assert_eq!((t.open, t.events.iter().any(|e| e.after_open)), (0, false));
    }

    /// A Halo 2 cutscene as `01b_spacestation`'s scripts write one: the
    /// camera and an actor on animations at an anchor, then sleeps on
    /// what is left of the camera's.
    const SCENE: &str = r#"(script static void scene_06
  (begin
    (scene_06_setup)
    (camera_set_animation_relative "objects\\characters\\cinematic_camera\\scene\\scene" scene_06 none anchor_flag)
    (custom_animation_relative chief "objects\\characters\\masterchief\\scene\\scene" chief_06 false anchor)
    (sleep
      (-
        (camera_time) sound_offset))
    (sound_impulse_predict "sound\\scene_fol")
    (sleep
      (camera_time))
    (cinematic_stop)))
"#;

    fn scene_frames(graph: &str, animation: &str) -> Option<u32> {
        match (graph, animation) {
            (r"objects\characters\cinematic_camera\scene\scene", "scene_06") => Some(60),
            (r"objects\characters\masterchief\scene\scene", "chief_06") => Some(58),
            _ => None,
        }
    }

    #[test]
    fn a_camera_animation_lasts_its_frames_and_camera_time_counts_down_to_its_end() {
        let is_script = |n: &str| n == "scene_06_setup";
        let global = |n: &str| (n == "sound_offset").then_some(15.0);
        let lookup = Lookup {
            is_script: &is_script,
            frames: &scene_frames,
            global: &global,
        };
        let t = timeline_in(SCENE, "scene_06", &lookup).unwrap();
        assert_eq!((t.ticks, t.open), (60, 0));
        let rows: Vec<_> = t
            .events
            .iter()
            .map(|e| (e.tick, e.call.as_str(), e.ticks, e.after_open))
            .collect();
        assert_eq!(
            rows,
            [
                (0, "scene_06_setup", None, false),
                (0, "camera_set_animation_relative", Some(60), false),
                (60, "cinematic_stop", None, false),
            ]
        );
        // The actor's animation is timed by the same lookup.
        let forms = parse("(custom_animation_relative chief \"objects\\\\characters\\\\masterchief\\\\scene\\\\scene\" chief_06 false anchor)").unwrap();
        let (name, args) = forms[0].call().unwrap();
        assert_eq!(animation_ticks(name, args, &lookup), Some(58));

        // Without the map the animation has no length and both sleeps
        // are open, as before.
        let t = timeline(SCENE, "scene_06", &is_script).unwrap();
        assert_eq!((t.ticks, t.open), (0, 2));
        assert_eq!(t.events[1].ticks, None);
        assert!(t.events.last().unwrap().after_open);
    }

    #[test]
    fn a_sleep_past_the_camera_end_waits_none_and_an_unknown_global_stays_open() {
        let frames = |_: &str, _: &str| -> Option<u32> { Some(30) };
        let global = |_: &str| -> Option<f64> { None };
        let lookup = Lookup {
            is_script: &|_| false,
            frames: &frames,
            global: &global,
        };
        let src = "(script static void s\n  (begin\n    \
            (camera_set_animation \"cam\" a)\n    (sleep 40)\n    (sleep (- (camera_time) 15.0))\n    \
            (cinematic_stop)\n    (sleep (- (camera_time) offset))\n    (cinematic_start)))\n";
        let t = timeline_in(src, "s", &lookup).unwrap();
        let rows: Vec<_> = t
            .events
            .iter()
            .map(|e| (e.call.as_str(), e.tick, e.after_open))
            .collect();
        assert_eq!(
            rows,
            [
                ("camera_set_animation", 0, false),
                ("cinematic_stop", 40, false),
                ("sleep", 40, true),
                ("cinematic_start", 40, true),
            ]
        );
        assert_eq!((t.ticks, t.open), (40, 1));
    }

    #[test]
    fn constants_are_the_number_globals_no_script_sets() {
        let sources = [
            "(global short sound_offset\n  15)",
            "(global short prediction_offset 45)",
            "(global real moved 1.5)",
            "(global boolean flag false)",
            "(script static void s (begin (set moved 2.0) (sleep moved)))",
        ];
        let c = constants(sources);
        assert_eq!(
            c.into_iter().collect::<Vec<_>>(),
            [("prediction_offset".to_owned(), 45.0), ("sound_offset".to_owned(), 15.0)]
        );
    }

    #[test]
    fn a_script_without_cutscene_calls_is_not_a_cinematic() {
        let t = timeline(
            "(script static void helper\n  (object_destroy door))\n",
            "helper",
            &|_| false,
        )
        .unwrap();
        assert!(t.events.is_empty() && !t.is_cinematic());
        // A script that only fades or sleeps is not one either.
        let t = timeline(
            "(script static void f\n  (fade_in 1 1 1 30))\n",
            "f",
            &|_| false,
        )
        .unwrap();
        assert_eq!(t.events.len(), 1);
        assert!(!t.is_cinematic());
        assert!(timeline("(global short x 3)", "x", &|_| false).is_err());
    }
}
