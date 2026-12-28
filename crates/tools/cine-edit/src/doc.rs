//! The cinematic document, `cinematics/<map>/<script>.cine.yaml`
//! (docs/apps/studio/cinematics.md, "Package cinematics"): camera points,
//! cutscene flags, titles and shots, or a [`Timeline`] of tracks in place
//! of the last two. [`Cinematic::compiled`] turns the first kind into a
//! HaloScript cutscene and the camera points it names.
use serde::{Deserialize, Serialize};

use crate::Timeline;
use crate::compile::Limit;
use crate::lamp::Lamp;
use crate::timeline::Vec3;
use crate::walk::Walk;

/// The source's suffix.
pub const SUFFIX: &str = ".cine.yaml";
/// The document format this build reads and writes.
pub const FORMAT: u32 = 1;
/// The longest name HaloScript keeps (a 32-byte string with its NUL).
pub const NAME_MAX: usize = 31;
/// The longest script name a new cinematic takes from its title, leaving
/// room for the sample points' suffix.
pub const SCRIPT_MAX: usize = 24;
/// How often an animation shot's keys become camera points in the
/// compiled script, ticks: the camera travels a straight line between.
pub const SAMPLE: u32 = 5;
/// The most keys (ticks) one animation shot holds: ten minutes.
pub const KEYS_MAX: usize = 18_000;

/// One cinematic document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cinematic {
    pub format: u32,
    /// What the page shows.
    pub title: String,
    /// The script the cinematic compiles to: its name in the map.
    pub script: String,
    /// The map it is for, as the item's `maps` names it.
    pub map: String,
    /// What starts it.
    #[serde(default, skip_serializing_if = "Start::is_event")]
    pub start: Start,
    /// The player and the screen while it plays.
    #[serde(default, skip_serializing_if = "Watching::is_plain")]
    pub watching: Watching,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<Flag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<Title>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<Shot>,
    /// Tracks, in place of `titles` and `shots`, once the cinematic holds
    /// something those two can't ([`Cinematic::to_timeline`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Timeline>,
}

/// What starts a cinematic in a built map.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Start {
    /// An event of the match, or a script that calls it by name.
    #[default]
    Event,
    /// The level itself, as it starts.
    Level,
    /// The end of one of the level's own scripts.
    Script { script: String },
}

/// The player and the screen while a cinematic plays. All of it is put back
/// at the end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watching {
    #[serde(default)]
    pub player: Watcher,
    /// Black bars above and below the picture.
    #[serde(default)]
    pub bars: bool,
}

/// What becomes of the player's own character meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Watcher {
    /// Nothing: seen where it is, and as free to move as the level has it.
    #[default]
    Free,
    /// Seen, and can't move.
    Still,
    /// Not seen, and can't move.
    Hidden,
}

impl Watching {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// The calls that start it, or with `on` false put it back.
    pub(crate) fn calls(&self, on: bool) -> Vec<String> {
        let mut calls = Vec::new();
        if self.bars {
            calls.push(format!("(cinematic_show_letterbox {on})"));
        }
        calls.extend(self.world(on));
        calls
    }

    /// Those of them that change more than the picture.
    pub(crate) fn world(&self, on: bool) -> Vec<String> {
        let mut calls = Vec::new();
        if self.player != Watcher::Free {
            calls.push(format!("(player_enable_input {})", !on));
        }
        if self.player == Watcher::Hidden {
            // Two play a level together. The game skips one who isn't there.
            for who in 0..2 {
                calls.push(format!("(object_hide (list_get (players) {who}) {on})"));
            }
        }
        calls
    }
}

impl Start {
    fn is_event(&self) -> bool {
        *self == Start::Event
    }
}

/// A camera point: where the camera stands and where it looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub name: String,
    pub position: [f32; 3],
    /// Yaw, pitch and roll, radians.
    pub orientation: [f32; 3],
}

/// A cutscene flag: a place and a facing actors and shots anchor at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flag {
    pub name: String,
    pub position: [f32; 3],
    /// Yaw and pitch, radians.
    pub facing: [f32; 2],
}

/// A cutscene title: its text, when it goes up, and how long it fades in,
/// stays up and fades out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Title {
    pub name: String,
    pub text: String,
    /// The tick it goes up, from the cinematic's first.
    pub tick: u32,
    /// Fade in, up and fade out, seconds.
    pub seconds: [f32; 3],
}

/// One shot, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Shot {
    /// A cut to a camera point (or, with `travel`, a move to it over that
    /// many ticks), held `ticks`.
    Cut {
        point: String,
        ticks: u32,
        #[serde(default, skip_serializing_if = "is_zero")]
        travel: u32,
    },
    /// A camera animation: the camera at each key, one a tick, from a JMA
    /// file's camera node (`source` names the file it came from). With
    /// `anchor`, the keys are in that flag's frame (its position and yaw).
    Animation {
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
        keys: Vec<Key>,
    },
}

/// One tick of an animation shot's camera.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub position: [f32; 3],
    /// Yaw, pitch and roll, radians.
    pub orientation: [f32; 3],
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// The script and the blocks a document compiles to.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    /// The cutscene's source, as the Scripts tool's compiler takes it.
    pub source: String,
    /// The camera points the source names: the document's, then each
    /// animation shot's samples.
    pub points: Vec<Point>,
    /// The document's shot each `camera_set` of the source belongs to, in
    /// the source's order.
    pub shot_of: Vec<usize>,
    /// The cutscene flags the source needs: the document's, then those made
    /// for places it calls by name.
    pub flags: Vec<Flag>,
    /// The cutscene titles the source needs. One with no words is the map's
    /// own.
    pub titles: Vec<Title>,
    /// The subtitles the source shows, by the names it shows them by.
    pub subtitles: Vec<Subtitle>,
    /// The calls that change the world, with the tick each runs at: things
    /// made, moved and told what to do, and every script call written by
    /// hand. Without any, it is a camera, fades, titles, sounds, effects and
    /// the sun, which leave a match as it was.
    pub world: Vec<(u32, String)>,
    /// A second script, [`Cinematic::end_script`]: it puts back what the
    /// first leaves on when it is stopped part way, and is safe to run at
    /// any time.
    pub end_source: String,
    /// The sounds the build makes of the package's sound projects.
    pub sounds: Vec<Mixed>,
    /// The sounds of the map the build makes a copy of that moves no mouth.
    pub quiet: Vec<Quiet>,
    /// The animations the build makes of actors on their way along a path.
    pub walks: Vec<Walk>,
    /// The weapons the build places for actors to hold.
    pub held: Vec<Held>,
    /// The lamps the build places for its lights.
    pub lamps: Vec<Lamp>,
    /// What of the timeline the game doesn't play, or plays another way.
    pub limits: Vec<Limit>,
}

/// A sound of the map once more, which doesn't move the mouth of whoever says
/// it: a Face clip does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quiet {
    /// The path the script plays it by.
    pub tag: String,
    /// The path of the sound it is a copy of.
    pub of: String,
}

/// A weapon the build places in the scenario, which the script makes and ties
/// to an actor's hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// The scenario object it is.
    pub object: String,
    /// The path of its `weap`.
    pub weapon: String,
    /// The scenario object that holds it.
    pub by: String,
    pub position: Vec3,
}

impl Held {
    /// The marker of most hands. An elite's model has its own by another
    /// name, which the build puts in its place.
    pub const HAND: &'static str = "right_hand";

    /// The call that puts it in the hand at a marker.
    pub fn attach(&self, hand: &str) -> String {
        format!(
            "(objects_attach {} \"{hand}\" {} \"\")",
            self.by, self.object
        )
    }
}

/// What a line says, for whoever has subtitles on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtitle {
    /// The string `cinematic_subtitle` names.
    pub name: String,
    pub text: String,
}

/// A stretch of a sound project, as a clip plays it. The clip's trim, fades
/// and volume are in the sound, so the game has only to start it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mixed {
    /// The path of the `snd!` the script plays.
    pub tag: String,
    /// The project, as the clip names it.
    pub mix: String,
    /// How far into the project it starts, seconds.
    pub from: f64,
    /// How loud it is at each tick from its start to its end, 1 as the
    /// project has it. It ends at the last.
    pub gains: Vec<f64>,
}

impl Mixed {
    /// The project's file in the package.
    pub fn file(&self) -> String {
        const SUFFIX: &str = ".mix.yaml";
        let name = self.mix.strip_suffix(SUFFIX).unwrap_or(&self.mix);
        format!("{name}{SUFFIX}")
    }
}

impl Shot {
    /// How long the shot holds the camera.
    pub fn ticks(&self) -> u32 {
        match self {
            Shot::Cut { ticks, .. } => *ticks,
            Shot::Animation { keys, .. } => keys.len() as u32,
        }
    }
}

/// A script name from a title: lower case, a word character each, at most
/// [`SCRIPT_MAX`] long, starting with a letter.
pub fn script_name(title: &str) -> String {
    let mut s = String::new();
    for c in title.trim().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.is_empty() && !s.ends_with('_') {
            s.push('_');
        }
    }
    let s = s.trim_end_matches('_');
    let s = if s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        s.to_owned()
    } else {
        format!("cine_{s}")
    };
    s.chars()
        .take(SCRIPT_MAX)
        .collect::<String>()
        .trim_end_matches('_')
        .to_owned()
}

/// Whether `name` is a name HaloScript reads as one atom: a letter, digit,
/// `_` or `-` each, at most [`NAME_MAX`] long.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn finite(what: &str, v: &[f32]) -> Result<(), String> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(format!("{what}: {v:?} is not finite"))
    }
}

/// Every name in `names` valid and once, without case.
fn unique<'a>(block: &str, names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for n in names {
        if !valid_name(n) {
            return Err(format!(
                "{block} {n:?}: a name is 1 to {NAME_MAX} letters, digits, _ or -"
            ));
        }
        if !seen.insert(n.to_ascii_lowercase()) {
            return Err(format!("{block} {n:?} is named twice"));
        }
    }
    Ok(())
}

impl Cinematic {
    /// An empty document for `map`, named after `title`.
    pub fn new(title: &str, map: &str) -> Self {
        Self {
            format: FORMAT,
            title: title.trim().to_owned(),
            script: script_name(title),
            map: map.to_owned(),
            start: Start::Event,
            watching: Watching::default(),
            points: Vec::new(),
            flags: Vec::new(),
            titles: Vec::new(),
            shots: Vec::new(),
            timeline: None,
        }
    }

    /// Read a source: every key known by name, then [`Self::check`].
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        doc.check()?;
        Ok(doc)
    }

    /// The document as a source's YAML.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// The script that puts things back when the cinematic is stopped part
    /// way ([`Compiled::end_source`]).
    pub fn end_script(&self) -> String {
        let named = |end: &str| {
            let keep = NAME_MAX - end.len();
            let stem: String = self.script.chars().take(keep).collect();
            stem + end
        };
        let name = named("_end");
        if name.eq_ignore_ascii_case(&self.script) {
            return named("_end2");
        }
        name
    }

    /// The source's path in its package.
    pub fn source_path(&self) -> String {
        format!("cinematics/{}/{}{SUFFIX}", self.map, self.script)
    }

    /// How long the cinematic runs: its shots end to end, or its timeline.
    pub fn ticks(&self) -> u32 {
        if let Some(timeline) = &self.timeline {
            return timeline.main.ticks();
        }
        self.shots.iter().map(Shot::ticks).sum()
    }

    /// The tick shot `index` starts at.
    pub fn shot_start(&self, index: usize) -> u32 {
        self.shots.iter().take(index).map(Shot::ticks).sum()
    }

    pub fn point(&self, name: &str) -> Option<usize> {
        self.points
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn flag(&self, name: &str) -> Option<usize> {
        self.flags
            .iter()
            .position(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// A name of `stem` and a number that no point, flag or title has.
    pub fn free_name(&self, stem: &str) -> String {
        let taken = |n: &str| {
            self.points.iter().any(|p| p.name.eq_ignore_ascii_case(n))
                || self.flags.iter().any(|f| f.name.eq_ignore_ascii_case(n))
                || self.titles.iter().any(|t| t.name.eq_ignore_ascii_case(n))
        };
        (0..)
            .map(|i| format!("{stem}_{i}"))
            .find(|n| !taken(n))
            .expect("a free name")
    }

    /// What a document must hold to compile: its format, a title, a script
    /// and point, flag and title names HaloScript reads (each once in its
    /// block), finite numbers, shots that name points and flags it has and
    /// last a tick or more, and titles inside its length.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!(
                "format {}: this build reads format {FORMAT}",
                self.format
            ));
        }
        if self.title.trim().is_empty() {
            return Err("title: empty".into());
        }
        if !valid_name(&self.script) || !self.script.starts_with(|c: char| c.is_ascii_alphabetic())
        {
            return Err(format!(
                "script {:?}: a letter, then letters, digits, _ or -, at most {NAME_MAX}",
                self.script
            ));
        }
        if self.map.trim().is_empty() {
            return Err("map: empty".into());
        }
        if let Start::Script { script } = &self.start {
            if script.is_empty() || script.len() > NAME_MAX {
                return Err(format!("start: {script:?} isn't a script's name"));
            }
            let own = [self.script.as_str(), &self.end_script()];
            if own.iter().any(|own| own.eq_ignore_ascii_case(script)) {
                return Err("start: a cinematic can't start itself".into());
            }
        }
        unique("camera point", self.points.iter().map(|p| p.name.as_str()))?;
        unique("cutscene flag", self.flags.iter().map(|f| f.name.as_str()))?;
        unique("title", self.titles.iter().map(|t| t.name.as_str()))?;
        for p in &self.points {
            finite(
                &format!("camera point {}", p.name),
                &[p.position, p.orientation].concat(),
            )?;
        }
        for f in &self.flags {
            finite(
                &format!("cutscene flag {}", f.name),
                &[&f.position[..], &f.facing[..]].concat(),
            )?;
        }
        for (i, s) in self.shots.iter().enumerate() {
            match s {
                Shot::Cut {
                    point,
                    ticks,
                    travel,
                } => {
                    if self.point(point).is_none() {
                        return Err(format!("shot {i}: no camera point {point:?}"));
                    }
                    if *ticks == 0 || *ticks > 1_000_000 || *travel > 1_000_000 {
                        return Err(format!("shot {i}: {ticks} ticks with {travel} of travel"));
                    }
                }
                Shot::Animation {
                    source,
                    anchor,
                    keys,
                } => {
                    if source.trim().is_empty() {
                        return Err(format!(
                            "shot {i}: an animation names the file it came from"
                        ));
                    }
                    if keys.is_empty() || keys.len() > KEYS_MAX {
                        return Err(format!("shot {i}: {} keys (1 to {KEYS_MAX})", keys.len()));
                    }
                    if let Some(a) = anchor
                        && self.flag(a).is_none()
                    {
                        return Err(format!("shot {i}: no cutscene flag {a:?} to anchor at"));
                    }
                    for (k, key) in keys.iter().enumerate() {
                        finite(
                            &format!("shot {i} key {k}"),
                            &[key.position, key.orientation].concat(),
                        )?;
                    }
                }
            }
        }
        if let Some(timeline) = &self.timeline {
            if !self.shots.is_empty() || !self.titles.is_empty() {
                return Err("a cinematic holds its shots and titles in the timeline, or without one, not both".into());
            }
            timeline.check(self)?;
        }
        let end = self.ticks();
        for t in &self.titles {
            finite(&format!("title {}", t.name), &t.seconds)?;
            if t.seconds.iter().any(|s| *s < 0.0) {
                return Err(format!(
                    "title {}: a fade or hold is 0 seconds or more",
                    t.name
                ));
            }
            if t.tick > end {
                return Err(format!(
                    "title {}: tick {} is past the cinematic's end ({end})",
                    t.name, t.tick
                ));
            }
            if t.text.chars().count() > 255 {
                return Err(format!("title {}: at most 255 characters", t.name));
            }
        }
        if self.timeline.is_some() {
            // Compiling a timeline gives each point it makes a free name.
            return Ok(());
        }
        unique(
            "compiled camera point",
            self.compiled().points.iter().map(|p| p.name.as_str()),
        )
    }

    /// Where key `key` puts the camera, in the world: in `anchor`'s frame
    /// when the shot names one.
    pub fn key_placed(&self, key: &Key, anchor: Option<&str>) -> Key {
        let Some(f) = anchor.and_then(|a| self.flag(a)).map(|i| &self.flags[i]) else {
            return *key;
        };
        let (s, c) = f.facing[0].sin_cos();
        let p = key.position;
        Key {
            position: [
                f.position[0] + c * p[0] - s * p[1],
                f.position[1] + s * p[0] + c * p[1],
                f.position[2] + p[2],
            ],
            orientation: [
                key.orientation[0] + f.facing[0],
                key.orientation[1],
                key.orientation[2],
            ],
        }
    }

    /// What of [`Cinematic::watching`] changes the world, with its tick.
    pub(crate) fn watched(&self) -> Vec<(u32, String)> {
        let calls = self.watching.world(true).into_iter();
        calls.map(|call| (0, call)).collect()
    }

    /// The cutscene: `cinematic_start` and the camera taken, each shot's
    /// `camera_set` at its tick (an animation shot's keys sampled every
    /// [`SAMPLE`] ticks, and its last, the camera travelling between), each
    /// title's `cinematic_set_title` at its tick, sleeps between, then the
    /// camera given back and `cinematic_stop`. A timeline compiles to the
    /// calls [`crate::compile`] lists.
    pub fn compiled(&self) -> Compiled {
        if self.timeline.is_some() {
            return crate::compile::compiled(self);
        }
        let mut points = self.points.clone();
        let mut events: Vec<(u32, String)> = Vec::new();
        let mut shot_of = Vec::new();
        let mut at = 0u32;
        for (i, shot) in self.shots.iter().enumerate() {
            match shot {
                Shot::Cut { point, travel, .. } => {
                    events.push((at, format!("(camera_set {point} {travel})")));
                    shot_of.push(i);
                }
                Shot::Animation { anchor, keys, .. } => {
                    let last = keys.len().saturating_sub(1) as u32;
                    let mut ticks: Vec<u32> = (0..=last).step_by(SAMPLE as usize).collect();
                    if ticks.last() != Some(&last) {
                        ticks.push(last);
                    }
                    let mut before: Option<u32> = None;
                    for (j, &t) in ticks.iter().enumerate() {
                        let suffix = format!("_{i}_{j}");
                        let stem: String =
                            self.script.chars().take(NAME_MAX - suffix.len()).collect();
                        let name = format!("{stem}{suffix}");
                        let key = self.key_placed(&keys[t as usize], anchor.as_deref());
                        points.push(Point {
                            name: name.clone(),
                            position: key.position,
                            orientation: key.orientation,
                        });
                        // A cut to the first; each next one is travelled to
                        // from the one before, arriving at its own tick.
                        let (from, travel) = match before {
                            None => (t, 0),
                            Some(b) => (b, t - b),
                        };
                        events.push((at + from, format!("(camera_set {name} {travel})")));
                        shot_of.push(i);
                        before = Some(t);
                    }
                }
            }
            at += shot.ticks();
        }
        for t in &self.titles {
            events.push((t.tick, format!("(cinematic_set_title {})", t.name)));
        }
        // Stable: a title after the shot that starts at its tick.
        events.sort_by_key(|(tick, _)| *tick);
        Compiled {
            source: script_of(&self.script, &events, at, &self.watching),
            world: self.watched(),
            end_source: end_of(&self.end_script(), &events, &[], &self.watching),
            points,
            shot_of,
            flags: self.flags.clone(),
            titles: self.titles.clone(),
            subtitles: Vec::new(),
            sounds: Vec::new(),
            quiet: Vec::new(),
            walks: Vec::new(),
            held: Vec::new(),
            limits: Vec::new(),
            lamps: Vec::new(),
        }
    }
}

/// A cutscene of `events` in time order, `end` ticks long.
pub(crate) fn script_of(
    name: &str,
    events: &[(u32, String)],
    end: u32,
    watching: &Watching,
) -> String {
    let mut source =
        format!("(script static void {name}\n    (cinematic_start)\n    (camera_control true)\n");
    for call in watching.calls(true) {
        source.push_str(&format!("    {call}\n"));
    }
    let mut clock = 0;
    for (tick, line) in events {
        pause(&mut source, tick.saturating_sub(clock));
        clock = clock.max(*tick);
        source.push_str(&format!("    {line}\n"));
    }
    pause(&mut source, end.saturating_sub(clock));
    for call in watching.calls(false) {
        source.push_str(&format!("    {call}\n"));
    }
    source.push_str("    (camera_control false)\n    (cinematic_stop)\n)\n");
    source
}

/// Waits `ticks`, in as many calls as it takes: one counts to 32,767.
fn pause(source: &mut String, mut ticks: u32) {
    while ticks > 0 {
        let now = ticks.min(i16::MAX as u32);
        source.push_str(&format!("    (sleep {now})\n"));
        ticks -= now;
    }
}

/// The script that puts back what `events` may leave on, and takes away the
/// objects of `made`.
pub(crate) fn end_of(
    name: &str,
    events: &[(u32, String)],
    made: &[String],
    watching: &Watching,
) -> String {
    let mut source = format!("(script static void {name}\n");
    for call in crate::ending::undoing(events.iter().map(|(_, call)| call.as_str())) {
        source.push_str(&format!("    {call}\n"));
    }
    for object in made {
        source.push_str(&format!("    (object_destroy {object})\n"));
    }
    for call in watching.calls(false) {
        source.push_str(&format!("    {call}\n"));
    }
    source.push_str("    (camera_control false)\n    (cinematic_stop)\n)\n");
    source
}
