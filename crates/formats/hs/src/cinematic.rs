//! Cinematics as the scripts spell them (docs/apps/studio/cinematics.md, "What
//! a cinematic is"): a script's decompiled source read back as forms, the
//! calls that drive a cutscene picked out by name, and the tick each one
//! runs at when the script is walked from its top.
//!
//! A cinematic has no data of its own in a scenario. It is a script that
//! takes the camera (`camera_control`, `camera_set`), frames the screen
//! (`cinematic_start`, `cinematic_show_letterbox`, `fade_in`), shows a
//! title (`cinematic_set_title`) and waits (`sleep`). [`timeline`] walks
//! the source in order, adds each literal `sleep` to a clock, and gives
//! every call of [`CALLS`] the clock's tick. What the walk cannot time
//! (`sleep_until`, a `sleep` of an expression, a branch) is counted in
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
    /// How long the call's effect takes, when an argument says: the ticks
    /// a camera takes to reach its point, a fade's length.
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
    /// Ticks the literal sleeps add up to, with the longest effect that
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
    is_script: &'a dyn Fn(&str) -> bool,
    out: Timeline,
    tick: u32,
    reach: u32,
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
        let (at, reach) = (self.tick, self.reach);
        let mut moved = false;
        for a in args {
            self.form(a);
            moved |= (self.tick, self.reach) != (at, reach);
            (self.tick, self.reach) = (at, reach);
        }
        moved
    }

    fn form(&mut self, form: &Form) {
        let Some((name, args)) = form.call() else {
            return;
        };
        match name.to_ascii_lowercase().as_str() {
            "begin" => self.sequence(args),
            "sleep" => match args.first().and_then(ticks_of) {
                // `sleep` with a script argument puts that script to
                // sleep, not this one.
                Some(n) if args.len() == 1 => {
                    self.tick = self.tick.saturating_add(n);
                    self.reach = self.reach.max(self.tick);
                }
                Some(_) => {}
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
                    let ticks = k.ticks_arg.and_then(|i| args.get(i)).and_then(ticks_of);
                    self.event(form, name, args, k.track, ticks);
                } else if (self.is_script)(name) {
                    self.event(form, name, args, Track::Script, None);
                }
                self.inside(args);
            }
        }
    }
}

/// The timeline of script `name` from its decompiled `source`
/// (`(script <kind> [<type>] <name> <body>...)`). `is_script` says whether
/// a call's name is another script of the map.
pub fn timeline(
    source: &str,
    name: &str,
    is_script: &dyn Fn(&str) -> bool,
) -> Result<Timeline, String> {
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
        is_script,
        out: Timeline::default(),
        tick: 0,
        reach: 0,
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
    /// Cutscene titles: name string ID `+0`, fade in, up and fade out
    /// seconds `+0x18`.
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
        /// Fade in, up and fade out, seconds.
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
            let s: f32 = self
                .seconds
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
        assert_eq!(read.ticks(), 90);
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
