//! A cinematic as a package item (docs/apps/studio/cinematics.md, "Package
//! cinematics"): a `cinematics/<map>/<script>.cine.yaml` document of camera
//! points, cutscene flags, titles and shots, which Studio authors and
//! [`Cinematic::compiled`] turns into a HaloScript cutscene and the camera
//! points it names.
//!
//! The `cinematic` builder checks the document and changes no map: the
//! script and the blocks are not installed into a built map yet. Studio
//! lists the cutscene on the map's Cinematics page from the compiled
//! source, timed as any other script.
use serde::{Deserialize, Serialize};

use crate::build::{Cx, Failure};
use crate::builders::Job;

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<Flag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<Title>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<Shot>,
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
    let s = if s.starts_with(|c: char| c.is_ascii_alphabetic()) { s.to_owned() } else { format!("cine_{s}") };
    s.chars().take(SCRIPT_MAX).collect::<String>().trim_end_matches('_').to_owned()
}

/// Whether `name` is a name HaloScript reads as one atom: a letter, digit,
/// `_` or `-` each, at most [`NAME_MAX`] long.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME_MAX && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn finite(what: &str, v: &[f32]) -> Result<(), String> {
    if v.iter().all(|x| x.is_finite()) { Ok(()) } else { Err(format!("{what}: {v:?} is not finite")) }
}

/// Every name in `names` valid and once, without case.
fn unique<'a>(block: &str, names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for n in names {
        if !valid_name(n) {
            return Err(format!("{block} {n:?}: a name is 1 to {NAME_MAX} letters, digits, _ or -"));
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
            points: Vec::new(),
            flags: Vec::new(),
            titles: Vec::new(),
            shots: Vec::new(),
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

    /// The source's path in its package.
    pub fn source_path(&self) -> String {
        format!("cinematics/{}/{}{SUFFIX}", self.map, self.script)
    }

    /// How long the cinematic runs: its shots end to end.
    pub fn ticks(&self) -> u32 {
        self.shots.iter().map(Shot::ticks).sum()
    }

    /// The tick shot `index` starts at.
    pub fn shot_start(&self, index: usize) -> u32 {
        self.shots.iter().take(index).map(Shot::ticks).sum()
    }

    pub fn point(&self, name: &str) -> Option<usize> {
        self.points.iter().position(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn flag(&self, name: &str) -> Option<usize> {
        self.flags.iter().position(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// A name of `stem` and a number that no point, flag or title has.
    pub fn free_name(&self, stem: &str) -> String {
        let taken = |n: &str| {
            self.points.iter().any(|p| p.name.eq_ignore_ascii_case(n))
                || self.flags.iter().any(|f| f.name.eq_ignore_ascii_case(n))
                || self.titles.iter().any(|t| t.name.eq_ignore_ascii_case(n))
        };
        (0..).map(|i| format!("{stem}_{i}")).find(|n| !taken(n)).expect("a free name")
    }

    /// What a document must hold to compile: its format, a title, a script
    /// and point, flag and title names HaloScript reads (each once in its
    /// block), finite numbers, shots that name points and flags it has and
    /// last a tick or more, and titles inside its length.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {}: this build reads format {FORMAT}", self.format));
        }
        if self.title.trim().is_empty() {
            return Err("title: empty".into());
        }
        if !valid_name(&self.script) || !self.script.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Err(format!("script {:?}: a letter, then letters, digits, _ or -, at most {NAME_MAX}", self.script));
        }
        if self.map.trim().is_empty() {
            return Err("map: empty".into());
        }
        unique("camera point", self.points.iter().map(|p| p.name.as_str()))?;
        unique("cutscene flag", self.flags.iter().map(|f| f.name.as_str()))?;
        unique("title", self.titles.iter().map(|t| t.name.as_str()))?;
        for p in &self.points {
            finite(&format!("camera point {}", p.name), &[p.position, p.orientation].concat())?;
        }
        for f in &self.flags {
            finite(&format!("cutscene flag {}", f.name), &[&f.position[..], &f.facing[..]].concat())?;
        }
        for (i, s) in self.shots.iter().enumerate() {
            match s {
                Shot::Cut { point, ticks, travel } => {
                    if self.point(point).is_none() {
                        return Err(format!("shot {i}: no camera point {point:?}"));
                    }
                    if *ticks == 0 || *ticks > 1_000_000 || *travel > 1_000_000 {
                        return Err(format!("shot {i}: {ticks} ticks with {travel} of travel"));
                    }
                }
                Shot::Animation { source, anchor, keys } => {
                    if source.trim().is_empty() {
                        return Err(format!("shot {i}: an animation names the file it came from"));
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
                        finite(&format!("shot {i} key {k}"), &[key.position, key.orientation].concat())?;
                    }
                }
            }
        }
        let end = self.ticks();
        for t in &self.titles {
            finite(&format!("title {}", t.name), &t.seconds)?;
            if t.seconds.iter().any(|s| *s < 0.0) {
                return Err(format!("title {}: a fade or hold is 0 seconds or more", t.name));
            }
            if t.tick > end {
                return Err(format!("title {}: tick {} is past the cinematic's end ({end})", t.name, t.tick));
            }
            if t.text.chars().count() > 255 {
                return Err(format!("title {}: at most 255 characters", t.name));
            }
        }
        unique("compiled camera point", self.compiled().points.iter().map(|p| p.name.as_str()))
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
            position: [f.position[0] + c * p[0] - s * p[1], f.position[1] + s * p[0] + c * p[1], f.position[2] + p[2]],
            orientation: [key.orientation[0] + f.facing[0], key.orientation[1], key.orientation[2]],
        }
    }

    /// The cutscene: `cinematic_start` and the camera taken, each shot's
    /// `camera_set` at its tick (an animation shot's keys sampled every
    /// [`SAMPLE`] ticks, and its last, the camera travelling between), each
    /// title's `cinematic_set_title` at its tick, sleeps between, then the
    /// camera given back and `cinematic_stop`.
    pub fn compiled(&self) -> Compiled {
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
                        let stem: String = self.script.chars().take(NAME_MAX - suffix.len()).collect();
                        let name = format!("{stem}{suffix}");
                        let key = self.key_placed(&keys[t as usize], anchor.as_deref());
                        points.push(Point { name: name.clone(), position: key.position, orientation: key.orientation });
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
        let mut source = format!("(script static void {}\n    (cinematic_start)\n    (camera_control true)\n", self.script);
        let mut clock = 0;
        for (tick, line) in events {
            if tick > clock {
                source.push_str(&format!("    (sleep {})\n", tick - clock));
                clock = tick;
            }
            source.push_str(&format!("    {line}\n"));
        }
        if at > clock {
            source.push_str(&format!("    (sleep {})\n", at - clock));
        }
        source.push_str("    (camera_control false)\n    (cinematic_stop)\n)\n");
        Compiled { source, points, shot_of }
    }
}

fn read(job: &Job<'_>) -> Result<Cinematic, Failure> {
    if job.item.tag.is_some() {
        return Err("a cinematic item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!("a cinematic item's source is a `*{SUFFIX}` document, not {source:?}")));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = Cinematic::parse(text).map_err(Failure::from)?;
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!("the cinematic is for {}, which the item's maps do not take", doc.map)));
    }
    Ok(doc)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map yet: the source is read again so a build
/// stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invented() -> Cinematic {
        let mut c = Cinematic::new("The Arrival!", "example");
        c.points = vec![
            Point { name: "wide".into(), position: [0.0, 0.0, 2.0], orientation: [0.0; 3] },
            Point { name: "close".into(), position: [4.0, 0.0, 1.0], orientation: [3.0, 0.0, 0.0] },
        ];
        c.flags = vec![Flag { name: "anchor".into(), position: [10.0, 0.0, 0.0], facing: [std::f32::consts::FRAC_PI_2, 0.0] }];
        c.shots = vec![
            Shot::Cut { point: "wide".into(), ticks: 60, travel: 0 },
            Shot::Cut { point: "close".into(), ticks: 30, travel: 15 },
            Shot::Animation {
                source: "dolly.jma".into(),
                anchor: Some("anchor".into()),
                keys: (0..12).map(|k| Key { position: [k as f32, 0.0, 0.0], orientation: [0.0; 3] }).collect(),
            },
        ];
        c.titles = vec![Title { name: "chapter".into(), text: "Arrival".into(), tick: 60, seconds: [0.5, 2.0, 0.5] }];
        c
    }

    #[test]
    fn the_script_is_named_after_the_title() {
        assert_eq!(script_name("The Arrival!"), "the_arrival");
        assert_eq!(script_name("  3 ships  "), "cine_3_ships");
        assert_eq!(script_name("a very long title that goes on and on"), "a_very_long_title_that_g");
        assert_eq!(Cinematic::new("The Arrival!", "example").source_path(), "cinematics/example/the_arrival.cine.yaml");
    }

    #[test]
    fn the_source_reads_back_to_the_same_document() {
        let c = invented();
        c.check().unwrap();
        let text = c.to_yaml();
        assert!(text.contains("kind: animation"), "{text}");
        assert_eq!(Cinematic::parse(&text).unwrap(), c);
        assert!(Cinematic::parse("format: 1\ntitle: x\nscript: x\nmap: m\nfov: 3\n").is_err(), "an unknown key");
    }

    #[test]
    fn it_compiles_to_a_cutscene_timed_shot_by_shot() {
        let c = invented();
        let out = c.compiled();
        assert_eq!(c.ticks(), 102);
        // The animation's twelve keys sampled at 0, 5, 10 and its last, 11.
        let samples: Vec<&str> = out.points[2..].iter().map(|p| p.name.as_str()).collect();
        assert_eq!(samples, ["the_arrival_2_0", "the_arrival_2_1", "the_arrival_2_2", "the_arrival_2_3"]);
        assert_eq!(out.shot_of, [0, 1, 2, 2, 2, 2]);
        // Anchored: the flag's yaw turns +x into +y.
        let p = out.points[3].position;
        assert!((p[0] - 10.0).abs() < 1e-5 && (p[1] - 5.0).abs() < 1e-5, "{p:?}");
        let want = "(script static void the_arrival
    (cinematic_start)
    (camera_control true)
    (camera_set wide 0)
    (sleep 60)
    (camera_set close 15)
    (cinematic_set_title chapter)
    (sleep 30)
    (camera_set the_arrival_2_0 0)
    (camera_set the_arrival_2_1 5)
    (sleep 5)
    (camera_set the_arrival_2_2 5)
    (sleep 5)
    (camera_set the_arrival_2_3 1)
    (sleep 2)
    (camera_control false)
    (cinematic_stop)
)
";
        assert_eq!(out.source, want);
    }

    #[test]
    fn a_document_that_cannot_compile_says_why() {
        let mut c = invented();
        c.shots.push(Shot::Cut { point: "absent".into(), ticks: 30, travel: 0 });
        assert!(c.check().unwrap_err().contains("no camera point \"absent\""));
        let mut c = invented();
        c.points[1].name = "WIDE".into();
        assert!(c.check().unwrap_err().contains("named twice"));
        let mut c = invented();
        c.titles[0].tick = 500;
        assert!(c.check().unwrap_err().contains("past the cinematic's end"));
        let mut c = invented();
        c.flags[0].position[2] = f32::NAN;
        assert!(c.check().unwrap_err().contains("not finite"));
    }
}
