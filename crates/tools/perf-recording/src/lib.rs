//! A recording of the game's frames (docs/apps/studio/design/profiler.md).
//!
//! What the agent API measures comes in pieces: a window of frames
//! (`profile.capture`), a window of GPU stages (`profile.gpu`), totals that
//! only grow (`profile.counters`, `sim.ledger`), and readings of one moment
//! (`host.threads`, `host.memory`, `render.frame`). [`Recording`] puts them
//! in one place, [`read`] fills it, [`costs`] says what took the time, and
//! [`bars`] lays one frame out.
//!
//! A number the game did not give stays `None` or absent: nothing here
//! makes one up. Times are milliseconds.

pub mod bars;
pub mod bench;
pub mod costs;
pub mod file;
pub mod read;
pub mod trace;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A 60th and a 120th of a second.
pub const LINE_60: f64 = 1000.0 / 60.0;
pub const LINE_120: f64 = 1000.0 / 120.0;

/// Something that ran in a frame: a system of the tick, a call it made, a
/// wait on a lock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    pub calls: u64,
    pub ms: f64,
    /// The longest single call, where the game keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ms: Option<f64>,
    /// What that call was given, by name, as hex words.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub given: BTreeMap<String, String>,
}

/// The game ticks that ended in a frame. Each list holds the eight longest
/// of the frame, which is all the game says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tick {
    pub ticks: u64,
    pub ms: f64,
    pub systems: Vec<Part>,
    /// Calls the systems made. They run inside the systems.
    pub calls: Vec<Part>,
    /// Copies between the game's memory and the engine's. They run inside
    /// the systems and the calls.
    pub copies: Vec<Part>,
    pub waits: Vec<Part>,
    #[serde(default)]
    pub cpu_ms: f64,
    #[serde(default)]
    pub faults: u64,
    #[serde(default)]
    pub major_faults: u64,
    #[serde(default)]
    pub preempted: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// The game's own count of frames shown.
    pub number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// From the frame before being shown to this one being shown.
    pub ms: f64,
    /// `ms` less the time the frame was held back to keep its rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy_ms: Option<f64>,
    /// How long each part of the frame took, by the game's name for it
    /// (`cpu`, `encode`, `gpu-wait`).
    pub phases: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, u64>,
    /// What the game's own rules blame for a long frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim: Option<Tick>,
}

/// A frame the GPU timed. Its number is the renderer's count of draws, not
/// the game's count of frames: nothing says which frame of the game it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuFrame {
    pub number: u64,
    pub ms: f64,
    /// Its five longest stages, by their paths.
    pub stages: Vec<(String, f64)>,
}

/// A stage of the picture, over the GPU frames timed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub name: String,
    /// Its view, its slot and its name, as a GPU frame lists it.
    pub path: String,
    /// Milliseconds over every frame, summed.
    pub total_ms: f64,
}

/// A total the game only adds to, over the time it was watched.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sum {
    pub name: String,
    pub total_ms: f64,
    pub calls: u64,
}

/// Totals and the frames they are over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sums {
    pub frames: f64,
    pub rows: Vec<Sum>,
}

/// A function the sampler caught running, in a build that can sample.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub samples: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Thread {
    pub name: String,
    /// How many threads have the name.
    pub count: u64,
    /// Percent of one core.
    pub cpu: f64,
}

/// One reading of the game's memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// Milliseconds since the recording began.
    pub at_ms: f64,
    pub bytes: u64,
    pub peak: u64,
}

/// A run of draws on one target, of one frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pass {
    pub index: u64,
    /// The stages in it, first to last.
    pub stages: Vec<String>,
    pub target: String,
    pub draws: u64,
    pub vertices: u64,
    /// `None` when not every draw of the pass was listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<u64>,
    /// Draws by the format of the pictures they read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub textures: BTreeMap<String, u64>,
    pub blended: u64,
    pub depth_writes: u64,
}

/// One frame's drawing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// The game's count of frames shown when it was drawn.
    pub number: u64,
    pub ms: f64,
    pub draws: u64,
    pub vertices: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangles: Option<u64>,
    pub passes: Vec<Pass>,
}

/// A stretch of a thread with its real start, which only a trace has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stretch {
    pub thread: String,
    pub name: String,
    /// Milliseconds from the start of the recording.
    pub from: f64,
    pub ms: f64,
    pub depth: u32,
}

/// Where a recording came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Game,
    Bench,
    Table,
    Trace,
}

impl Source {
    pub fn words(self) -> &'static str {
        match self {
            Self::Game => "the running game",
            Self::Bench => "a lab bench",
            Self::Table => "a table of frames",
            Self::Trace => "a trace",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recording {
    pub name: String,
    pub source: Source,
    /// The build that ran, as the game names it.
    pub build: Option<String>,
    /// When it ended, in milliseconds since 1970.
    pub ended: u64,
    /// In the order they were shown.
    pub frames: Vec<Frame>,
    pub gpu: Vec<GpuFrame>,
    /// Every GPU frame timed, those trimmed from `gpu` too.
    pub gpu_frames: f64,
    pub stages: Vec<Stage>,
    /// Why there are no GPU times.
    pub no_gpu: Option<String>,
    /// The tick's systems, from the tick driver's own totals.
    pub systems: Sums,
    /// What the game's thread does round the tick.
    pub steps: Sums,
    /// The functions the sampler caught most, and every sample it took.
    pub functions: Vec<Function>,
    pub samples: u64,
    /// Why there are no functions.
    pub no_functions: Option<String>,
    pub threads: Vec<Thread>,
    /// Percent of one core, over the whole process.
    pub cpu: Option<f64>,
    pub memory: Vec<Memory>,
    /// The game's own counts and bytes, by name (`_bytes` are bytes).
    pub census: BTreeMap<String, f64>,
    /// The bytes of the renderer's targets, by what they are for.
    pub targets: BTreeMap<String, u64>,
    pub drawing: Option<Drawing>,
    pub stretches: Vec<Stretch>,
}

/// A recording's frames in a few numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub frames: usize,
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

/// The value `share` of the way up `sorted`, by nearest rank.
fn rank(sorted: &[f64], share: f64) -> f64 {
    let n = (share * sorted.len() as f64).ceil() as usize;
    sorted.get(n.clamp(1, sorted.len().max(1)) - 1).copied().unwrap_or(0.0)
}

impl Spread {
    pub fn of(values: impl Iterator<Item = f64>) -> Option<Spread> {
        let mut all: Vec<f64> = values.filter(|v| v.is_finite()).collect();
        if all.is_empty() {
            return None;
        }
        all.sort_by(f64::total_cmp);
        Some(Spread {
            frames: all.len(),
            mean: all.iter().sum::<f64>() / all.len() as f64,
            p50: rank(&all, 0.50),
            p95: rank(&all, 0.95),
            p99: rank(&all, 0.99),
            max: *all.last().unwrap_or(&0.0),
        })
    }

    pub fn fps(&self) -> f64 {
        if self.mean > 0.0 { 1000.0 / self.mean } else { 0.0 }
    }
}

/// A frame that took far longer than those before it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hitch {
    pub frame: Frame,
    /// The middle of the frames before it.
    pub usual_ms: f64,
    /// When it was seen, in milliseconds since 1970: 0 in a recording that
    /// did not keep it.
    #[serde(default)]
    pub at: u64,
}

/// How many frames a hitch is held against, and how many there must be.
const BEFORE: usize = 120;
const ENOUGH: usize = 20;
/// A hitch is this many times the usual frame, and this much longer.
pub const TIMES: f64 = 2.0;
pub const LONGER: f64 = 8.0;

/// The hitches among `frames[from..]`, each held against the 120 before it.
pub fn hitches(frames: &[Frame], from: usize) -> Vec<Hitch> {
    let mut out = Vec::new();
    for n in from.max(ENOUGH)..frames.len() {
        let ms = frames[n].ms;
        // Most frames are short: only a long one is worth the sort.
        if ms < LONGER {
            continue;
        }
        let mut before: Vec<f64> = frames[n.saturating_sub(BEFORE)..n].iter().map(|f| f.ms).collect();
        before.sort_by(f64::total_cmp);
        let usual = rank(&before, 0.5);
        if ms >= usual * TIMES && ms >= usual + LONGER {
            out.push(Hitch { frame: frames[n].clone(), usual_ms: usual, at: 0 });
        }
    }
    out
}

impl Recording {
    /// Milliseconds from the first frame to the last.
    pub fn length_ms(&self) -> f64 {
        self.frames.iter().map(|f| f.ms).sum()
    }

    /// The level most of its frames were in.
    pub fn map(&self) -> Option<&str> {
        let mut by: BTreeMap<&str, usize> = BTreeMap::new();
        for map in self.frames.iter().filter_map(|f| f.map.as_deref()) {
            *by.entry(map).or_default() += 1;
        }
        by.into_iter().max_by_key(|(_, n)| *n).map(|(map, _)| map)
    }

    pub fn spread(&self) -> Option<Spread> {
        Spread::of(self.frames.iter().map(|f| f.ms))
    }

    pub fn gpu_spread(&self) -> Option<Spread> {
        Spread::of(self.gpu.iter().map(|f| f.ms))
    }

    /// Frames the game showed that are not here: the ones between two
    /// windows of a capture.
    pub fn missed(&self) -> u64 {
        let gap = |w: &[Frame]| w[1].number.saturating_sub(w[0].number).saturating_sub(1);
        self.frames.windows(2).map(gap).sum()
    }

    pub fn over(&self, line_ms: f64) -> usize {
        self.frames.iter().filter(|f| f.ms > line_ms).count()
    }

    pub fn frame(&self, number: u64) -> Option<&Frame> {
        self.frames.iter().find(|f| f.number == number)
    }

    /// Keep the last `ms` of frames and as many GPU frames.
    pub fn trim(&mut self, ms: f64) {
        let mut kept = 0.0;
        let from = self.frames.iter().rposition(|f| {
            kept += f.ms;
            kept > ms
        });
        if let Some(n) = from {
            self.frames.drain(..=n);
        }
        let most = self.frames.len().max(1);
        if self.gpu.len() > most {
            self.gpu.drain(..self.gpu.len() - most);
        }
        // The totals fade with them: a mean stays, and what is new weighs
        // as much as it would over as many frames.
        self.systems.fade(most as f64);
        self.steps.fade(most as f64);
        if self.gpu_frames > most as f64 {
            let by = most as f64 / self.gpu_frames;
            self.gpu_frames = most as f64;
            self.stages.iter_mut().for_each(|s| s.total_ms *= by);
        }
        let old = self.memory.len().saturating_sub(READINGS);
        self.memory.drain(..old);
    }
}

/// The readings of memory a trim keeps.
const READINGS: usize = 600;

impl Sums {
    /// Weigh no more than `most` frames.
    fn fade(&mut self, most: f64) {
        if self.frames > most {
            let by = most / self.frames;
            self.frames = most;
            self.rows.iter_mut().for_each(|r| r.total_ms *= by);
        }
    }
}

#[cfg(test)]
pub(crate) fn frame(number: u64, ms: f64) -> Frame {
    Frame { number, ms, ..Frame::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spread_is_by_nearest_rank_and_nothing_has_none() {
        let s = Spread::of((1..=100).map(f64::from)).unwrap();
        assert_eq!((s.frames, s.mean, s.p50, s.p95, s.p99, s.max), (100, 50.5, 50.0, 95.0, 99.0, 100.0));
        assert_eq!(Spread::of(std::iter::empty()), None);
        assert_eq!(Spread::of([20.0].into_iter()).unwrap().fps(), 50.0);
    }

    #[test]
    fn a_hitch_is_twice_the_frames_before_it_and_well_over_them() {
        let mut frames: Vec<Frame> = (0..60).map(|n| frame(n, 8.0)).collect();
        frames[40].ms = 40.0;
        // Twice as long, but by too little to feel.
        frames[50].ms = 15.9;
        let found = hitches(&frames, 0);
        assert_eq!(found.iter().map(|h| (h.frame.number, h.usual_ms)).collect::<Vec<_>>(), [(40, 8.0)]);
        assert!(hitches(&frames, 41).is_empty(), "only those from there on");
        // The first frames have nothing to be held against.
        let short: Vec<Frame> = vec![frame(0, 8.0), frame(1, 90.0)];
        assert!(hitches(&short, 0).is_empty());
    }

    #[test]
    fn frames_between_two_windows_are_missed_not_made_up() {
        let r = Recording { frames: vec![frame(1, 8.0), frame(2, 8.0), frame(5, 20.0)], ..Recording::default() };
        assert_eq!(r.missed(), 2);
        assert_eq!(r.over(LINE_60), 1);
        assert_eq!(r.length_ms(), 36.0);
    }

    #[test]
    fn a_trim_keeps_the_last_of_them() {
        let mut r = Recording { frames: (0..100).map(|n| frame(n, 10.0)).collect(), ..Recording::default() };
        r.gpu = (0..100).map(|n| GpuFrame { number: n, ms: 2.0, stages: Vec::new() }).collect();
        r.gpu_frames = 100.0;
        r.stages = vec![Stage { name: "world".into(), path: "0/main/world".into(), total_ms: 200.0 }];
        r.trim(100.0);
        assert_eq!((r.gpu_frames, r.stages[0].total_ms), (10.0, 20.0), "its mean is what it was");
        assert_eq!(r.frames.len(), 10);
        assert_eq!(r.frames[0].number, 90);
        assert_eq!(r.gpu.len(), 10);
        r.trim(1000.0);
        assert_eq!(r.frames.len(), 10);
    }

    #[test]
    fn the_level_is_the_one_most_frames_were_in() {
        let on = |n: u64, map: &str| Frame { map: Some(map.into()), ..frame(n, 8.0) };
        let r = Recording { frames: vec![on(0, "mainmenu"), on(1, "coagulation"), on(2, "coagulation")], ..Recording::default() };
        assert_eq!(r.map(), Some("coagulation"));
        assert_eq!(Recording::default().map(), None);
    }
}
