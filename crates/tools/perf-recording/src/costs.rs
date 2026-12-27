//! What took the time in a recording, and what changed since another.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Frame, Recording};

/// Which list a cost is in. Costs of one kind can be added up; those of two
/// cannot, since a system runs inside the game's part of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The frame's own parts, by the thread that waits on them.
    Part,
    /// The systems of the game tick.
    System,
    /// What the game's thread does round the tick.
    Step,
    /// Calls and copies the systems made.
    Call,
    /// The stages of the picture on the GPU.
    Stage,
    /// Crates, by the functions the sampler caught.
    Crate,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Part, Kind::System, Kind::Step, Kind::Call, Kind::Stage, Kind::Crate];

    pub fn id(self) -> &'static str {
        match self {
            Self::Part => "part",
            Self::System => "system",
            Self::Step => "step",
            Self::Call => "call",
            Self::Stage => "stage",
            Self::Crate => "crate",
        }
    }

    pub fn parse(id: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Part => "Threads",
            Self::System => "Systems",
            Self::Step => "Steps",
            Self::Call => "Calls",
            Self::Stage => "GPU",
            Self::Crate => "Crates",
        }
    }
}

/// Who runs a part of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Game,
    Renderer,
    Gpu,
}

impl Lane {
    pub fn words(self) -> &'static str {
        match self {
            Self::Game => "Game",
            Self::Renderer => "Renderer",
            Self::Gpu => "GPU",
        }
    }
}

/// A part of a frame: the thread it is on, its name in words, what it is,
/// and whether it is waiting and not work.
pub fn part(phase: &str) -> (Lane, &str, &'static str, bool) {
    match phase {
        "cpu" => (Lane::Game, "Game", "The game's own work: the tick, the scene and what runs between them", false),
        "render" => (Lane::Game, "Hand over the scene", "Making the frame's draws ready for the renderer", false),
        "d3d" => (Lane::Game, "Direct3D calls", "The game's own Direct3D calls", false),
        "decode" => (Lane::Game, "Read its commands", "Reading the commands the game wrote for the Xbox's GPU", false),
        "render-wait" => (Lane::Game, "Wait for the renderer", "The game's thread waits for the renderer to take the frame", true),
        "pace" => (Lane::Game, "Hold the rate", "The frame is early and waits its turn", true),
        "encode" => (Lane::Renderer, "Write GPU commands", "The renderer writes the frame's commands", false),
        "submit" => (Lane::Renderer, "Hand to the GPU", "The driver takes the commands", false),
        "gpu-wait" => (Lane::Renderer, "Wait for the GPU", "The renderer waits for the GPU to be free", true),
        other => (Lane::Game, other, "A part of the frame the game names itself", false),
    }
}

/// One row: something that takes time every frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub kind: Kind,
    pub name: String,
    /// Its thread, its crate or its slot: who it belongs to.
    pub of: String,
    pub does: String,
    /// Milliseconds a frame, over every frame.
    pub mean: f64,
    /// Its longest frame, where frames keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst: Option<f64>,
    /// The number of that frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_at: Option<u64>,
    pub waits: bool,
}

impl Cost {
    fn new(kind: Kind, name: &str, of: &str, does: &str, mean: f64) -> Cost {
        Cost { kind, name: name.into(), of: of.into(), does: does.into(), mean, worst: None, worst_at: None, waits: false }
    }
}

/// The longest of `each` over the frames, and the frame it was in.
fn worst<'a>(frames: &'a [Frame], each: impl Fn(&'a Frame) -> Option<f64>) -> (Option<f64>, Option<u64>) {
    let top = frames.iter().filter_map(|f| Some((each(f)?, f.number))).max_by(|a, b| a.0.total_cmp(&b.0));
    (top.map(|t| t.0), top.map(|t| t.1))
}

fn in_words(name: &str) -> String {
    let mut words = name.replace(['_', '-'], " ");
    if let Some(first) = words.get(..1).map(str::to_uppercase) {
        words.replace_range(..1, &first);
    }
    words
}

/// The crate a function is in: the first part of its path, past `<` and
/// `&`. `None` for one that is not a path.
pub fn crate_of(function: &str) -> Option<&str> {
    let path = function.trim_start_matches(['<', '&', '*']).trim_start_matches("mut ").trim_start_matches("dyn ");
    let (head, _) = path.split_once("::")?;
    let plain = !head.is_empty() && head.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    plain.then_some(head)
}

impl Recording {
    /// Every cost of `kind`, the most first. Empty where the recording has
    /// none: [`Recording::lacks`] says why.
    pub fn costs(&self, kind: Kind) -> Vec<Cost> {
        let mut out = match kind {
            Kind::Part => self.parts(),
            // A bench keeps no totals: what its frames list stands in.
            Kind::System if self.systems.frames <= 0.0 => self.listed(kind),
            Kind::System | Kind::Step => self.sums(kind),
            Kind::Call => self.listed(kind),
            Kind::Stage => self.gpu_stages(),
            Kind::Crate => self.crates(),
        };
        out.retain(|c| c.mean > 0.0 || c.worst.is_some_and(|w| w > 0.0));
        out.sort_by(|a, b| b.mean.total_cmp(&a.mean).then_with(|| a.name.cmp(&b.name)));
        out
    }

    fn parts(&self) -> Vec<Cost> {
        let mut names: Vec<&str> = self.frames.iter().flat_map(|f| f.phases.keys().map(String::as_str)).collect();
        names.sort_unstable();
        names.dedup();
        let n = self.frames.len().max(1) as f64;
        let row = |key: &str| {
            let (lane, name, does, waits) = part(key);
            let mean = self.frames.iter().filter_map(|f| f.phases.get(key)).sum::<f64>() / n;
            let mut cost = Cost::new(Kind::Part, name, lane.words(), does, mean);
            (cost.worst, cost.worst_at) = worst(&self.frames, |f| f.phases.get(key).copied());
            cost.waits = waits;
            cost
        };
        names.into_iter().map(row).collect()
    }

    fn sums(&self, kind: Kind) -> Vec<Cost> {
        let sums = if kind == Kind::System { &self.systems } else { &self.steps };
        if sums.frames <= 0.0 {
            return Vec::new();
        }
        let row = |s: &crate::Sum| {
            let mean = s.total_ms / sums.frames;
            if kind == Kind::Step {
                let owned = [("loop_", "Main loop"), ("hook_", "Feature")].into_iter().find_map(|(lead, of)| Some((of, s.name.strip_prefix(lead)?)));
                let (of, name) = owned.unwrap_or((if s.name.starts_with("thread_") { "Another thread" } else { "Frame" }, s.name.as_str()));
                let mut cost = Cost::new(kind, &in_words(name), of, "A step of the game's thread", mean);
                cost.waits = s.name == "frame_wait";
                return cost;
            }
            let mut cost = Cost::new(kind, &in_words(&s.name), "Tick", "A system of the game tick", mean);
            let ran = |f: &Frame| f.sim.as_ref()?.systems.iter().find(|p| p.name == s.name).map(|p| p.ms);
            (cost.worst, cost.worst_at) = worst(&self.frames, ran);
            cost
        };
        sums.rows.iter().map(row).collect()
    }

    /// What the frames list themselves: the eight longest of each frame, so
    /// a short one's mean is less than it took.
    fn listed(&self, kind: Kind) -> Vec<Cost> {
        type Seen<'a> = BTreeMap<(&'static str, &'a str), (f64, f64, u64)>;
        let mut by: Seen<'_> = BTreeMap::new();
        for f in &self.frames {
            let Some(sim) = &f.sim else { continue };
            let lists = if kind == Kind::System { vec![("Tick", &sim.systems)] } else { vec![("Call", &sim.calls), ("Copy", &sim.copies)] };
            for (of, p) in lists.into_iter().flat_map(|(of, parts)| parts.iter().map(move |p| (of, p))) {
                let row = by.entry((of, p.name.as_str())).or_default();
                row.0 += p.ms;
                if p.ms > row.1 {
                    (row.1, row.2) = (p.ms, f.number);
                }
            }
        }
        let n = self.frames.len().max(1) as f64;
        let mut out = Vec::new();
        for ((of, name), (total, worst, at)) in by {
            let (name, does) = match of {
                "Tick" => (in_words(name), "A system of the game tick"),
                "Copy" => (name.to_owned(), "A copy between the game's memory and the engine's"),
                _ => (name.to_owned(), "A call a system of the tick made"),
            };
            out.push(Cost { worst: Some(worst), worst_at: Some(at), ..Cost::new(kind, &name, of, does, total / n) });
        }
        out
    }

    fn gpu_stages(&self) -> Vec<Cost> {
        if self.gpu_frames == 0 {
            return Vec::new();
        }
        let row = |s: &crate::Stage| {
            let slot = s.path.split('/').nth(1).unwrap_or("");
            let listed = self.gpu.iter().filter_map(|f| f.stages.iter().find(|(p, _)| *p == s.path)).map(|(_, ms)| *ms);
            let worst = listed.max_by(f64::total_cmp);
            let mirrored = if s.path.ends_with(crate::read::MIRRORED) { ", in a mirror" } else { "" };
            Cost { worst, ..Cost::new(Kind::Stage, &format!("{}{mirrored}", in_words(&s.name)), slot, "A stage of the picture on the GPU", s.total_ms / self.gpu_frames as f64) }
        };
        self.stages.iter().map(row).collect()
    }

    /// By the share of samples: a sample is a thread caught in a function,
    /// so what a frame spent is that share of the process's time.
    fn crates(&self) -> Vec<Cost> {
        let (Some(cpu), Some(spread), true) = (self.cpu, self.spread(), self.samples > 0) else { return Vec::new() };
        let a_frame = spread.mean * cpu / 100.0;
        let mut by: BTreeMap<&str, u64> = BTreeMap::new();
        for f in &self.functions {
            *by.entry(crate_of(&f.name).unwrap_or("Other")).or_default() += f.samples;
        }
        let row = |(name, samples): (&str, u64)| Cost::new(Kind::Crate, name, "Sampled", "Functions of this crate the sampler caught running, on any thread", a_frame * samples as f64 / self.samples as f64);
        by.into_iter().map(row).collect()
    }

    /// Why there are no costs of `kind`.
    pub fn lacks(&self, kind: Kind) -> Option<String> {
        let no = |why: &str| Some(why.to_owned());
        match kind {
            _ if !self.costs(kind).is_empty() => None,
            Kind::Part => no("No frame yet"),
            Kind::System | Kind::Call => no("No game tick ran in these frames"),
            Kind::Step => no("This source does not say what the game's thread did round the tick"),
            Kind::Stage => self.no_gpu.clone().or_else(|| no("No frame has been timed on the GPU")),
            Kind::Crate => self.no_functions.clone().or_else(|| no("Only a recording made with Sample functions on, from a build that can sample, has crates")),
        }
    }
}

/// A cost beside the same one in another recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beside {
    pub cost: Cost,
    /// What it took in the other. `None` when it is not there.
    pub was: Option<f64>,
}

impl Beside {
    /// How much longer it takes a frame than it did.
    pub fn change(&self) -> Option<f64> {
        self.was.map(|was| self.cost.mean - was)
    }
}

/// `now`'s costs beside `then`'s, and those only `then` has at none.
pub fn beside(now: Vec<Cost>, then: &[Cost]) -> Vec<Beside> {
    let same = |a: &Cost, b: &Cost| a.kind == b.kind && a.name == b.name && a.of == b.of;
    let gone: Vec<Beside> = then
        .iter()
        .filter(|t| !now.iter().any(|c| same(c, t)))
        .map(|t| Beside { cost: Cost { mean: 0.0, worst: None, worst_at: None, ..t.clone() }, was: Some(t.mean) })
        .collect();
    let mut all: Vec<Beside> = now.into_iter().map(|cost| Beside { was: then.iter().find(|t| same(&cost, t)).map(|t| t.mean), cost }).collect();
    all.extend(gone);
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Function, GpuFrame, Part, Stage, Sum, Sums, Tick, frame};

    fn with_parts(n: u64, cpu: f64, pace: f64) -> Frame {
        let sim = Tick { systems: vec![Part { name: "ai".into(), calls: 1, ms: cpu / 2.0, ..Part::default() }], ..Tick::default() };
        Frame { phases: [("cpu".to_owned(), cpu), ("pace".to_owned(), pace)].into(), sim: Some(sim), ..frame(n, cpu + pace) }
    }

    #[test]
    fn the_longest_part_is_first_and_knows_its_worst_frame() {
        let r = Recording { frames: vec![with_parts(1, 4.0, 4.0), with_parts(2, 12.0, 0.0)], ..Recording::default() };
        let parts = r.costs(Kind::Part);
        assert_eq!(parts.iter().map(|c| (c.name.as_str(), c.mean, c.waits)).collect::<Vec<_>>(), [("Game", 8.0, false), ("Hold the rate", 2.0, true)]);
        assert_eq!((parts[0].worst, parts[0].worst_at), (Some(12.0), Some(2)));
        assert_eq!(r.lacks(Kind::Part), None);
        assert!(r.lacks(Kind::Stage).is_some());
    }

    #[test]
    fn a_system_s_mean_is_the_ledger_s_and_its_worst_a_frame_s() {
        let systems = Sums { frames: 4.0, rows: vec![Sum { name: "ai".into(), total_ms: 8.0, calls: 4 }] };
        let r = Recording { frames: vec![with_parts(1, 4.0, 4.0), with_parts(2, 12.0, 0.0)], systems, ..Recording::default() };
        let c = &r.costs(Kind::System)[0];
        assert_eq!((c.name.as_str(), c.mean, c.worst, c.worst_at), ("Ai", 2.0, Some(6.0), Some(2)));
    }

    #[test]
    fn a_step_says_whose_it_is() {
        let sum = |name: &str| Sum { name: name.into(), total_ms: 1.0, calls: 0 };
        let steps = Sums { frames: 1.0, rows: vec![sum("draw_view"), sum("loop_input_poll"), sum("frame_wait")] };
        let r = Recording { steps, ..Recording::default() };
        let rows: Vec<(String, String, bool)> = r.costs(Kind::Step).into_iter().map(|c| (c.name, c.of, c.waits)).collect();
        let want = [("Draw view", "Frame", false), ("Frame wait", "Frame", true), ("Input poll", "Main loop", false)];
        assert_eq!(rows, want.map(|(n, o, w)| (n.to_owned(), o.to_owned(), w)));
    }

    #[test]
    fn a_stage_is_over_every_gpu_frame() {
        let stage = Stage { name: "world".into(), path: "0/main/world".into(), total_ms: 30.0 };
        let gpu = vec![GpuFrame { number: 1, ms: 5.0, stages: vec![("0/main/world".into(), 4.0)] }];
        let r = Recording { stages: vec![stage], gpu, gpu_frames: 10, ..Recording::default() };
        let c = &r.costs(Kind::Stage)[0];
        assert_eq!((c.name.as_str(), c.of.as_str(), c.mean, c.worst), ("World", "main", 3.0, Some(4.0)));
    }

    #[test]
    fn crates_come_from_functions_alone() {
        let f = |name: &str, samples| Function { name: name.into(), samples };
        let functions = vec![f("sim_collision::mopp::walk", 60), f("<sim_collision::Shape as core::fmt::Debug>::fmt", 20), f("memcpy", 10)];
        let r = Recording { frames: vec![frame(1, 10.0)], functions, samples: 100, cpu: Some(200.0), ..Recording::default() };
        let rows: Vec<(String, f64)> = r.costs(Kind::Crate).into_iter().map(|c| (c.name, c.mean)).collect();
        assert_eq!(rows, [("sim_collision".to_owned(), 16.0), ("Other".to_owned(), 2.0)]);
        assert_eq!([crate_of("memcpy"), crate_of("<&mut a::B>::c")], [None, Some("a")]);
        assert!(Recording::default().costs(Kind::Crate).is_empty());
    }

    #[test]
    fn two_recordings_side_by_side_keep_what_only_one_has() {
        let cost = |name: &str, mean| Cost::new(Kind::Call, name, "Call", "", mean);
        let rows = beside(vec![cost("a", 3.0), cost("b", 1.0)], &[cost("a", 2.0), cost("c", 5.0)]);
        let got: Vec<(&str, Option<f64>)> = rows.iter().map(|r| (r.cost.name.as_str(), r.change())).collect();
        assert_eq!(got, [("a", Some(1.0)), ("b", None), ("c", Some(-5.0))]);
    }
}
