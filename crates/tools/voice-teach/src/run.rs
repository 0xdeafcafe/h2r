//! A teaching on disk, in the voice's `model` folder: `run.part` while it is
//! learning or stopped and `run` once it is done (`voice-f5 teach` names
//! them), what it was asked for in `run.json`, a folder for each point it is
//! heard at, and in `kept` the points a person kept.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// What was learnt, in a point's folder and in a kept one.
pub const ADAPTER: &str = "adapter.safetensors";
/// The folder `teach` is given, which it makes when it is done.
pub const OUT: &str = "run";
/// The words it says at each point, a line each.
pub const WORDS: &str = "say.txt";
const PART: &str = "run.part";
const ASKED: &str = "run.json";
const GOING: &str = "going.safetensors";
const POINTS: &str = "points";
const KEPT: &str = "kept";
const ABOUT: &str = "kept.json";

/// What a teaching was asked for with. One that goes on is asked for the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub steps: u64,
    pub every: u64,
    /// The lines it learns from, and how long they are.
    pub lines: usize,
    pub ms: u64,
    pub say: Vec<String>,
    /// When it was begun, in seconds since 1970.
    pub began: u64,
}

impl Ask {
    fn json(&self) -> Value {
        json!({
            "steps": self.steps, "every": self.every, "lines": self.lines, "ms": self.ms,
            "say": self.say, "began": self.began,
        })
    }

    fn of(v: &Value) -> Option<Ask> {
        Some(Ask {
            steps: v["steps"].as_u64()?,
            every: v["every"].as_u64().filter(|n| *n > 0)?,
            lines: v["lines"].as_u64()? as usize,
            ms: v["ms"].as_u64()?,
            say: v["say"].as_array()?.iter().map(|s| s.as_str().map(str::to_owned)).collect::<Option<_>>()?,
            began: v["began"].as_u64()?,
        })
    }

    /// The steps it is heard after, 0 before the first.
    pub fn points(&self) -> Vec<u64> {
        let mut at: Vec<u64> = (0..self.steps).step_by(self.every as usize).collect();
        at.push(self.steps);
        at
    }
}

/// Where a teaching is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not done. Whether it is learning now is for whoever started it to say.
    Begun,
    Done,
}

/// A point that can be heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point {
    pub step: u64,
    /// The takes that are there, in the order of the lines.
    pub takes: Vec<Option<PathBuf>>,
    /// What was learnt by then. Before the first step there is nothing.
    pub adapter: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub ask: Ask,
    pub state: State,
    /// The step it goes on after.
    pub step: u64,
    pub points: Vec<Point>,
}

fn whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = path.with_extension("tmp");
    fs::write(&part, bytes)?;
    fs::rename(part, path)
}

fn value(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The step a fit is kept at, from the head of its file.
fn step_of(path: &Path) -> Option<u64> {
    let mut file = fs::File::open(path).ok()?;
    let mut long = [0; 8];
    file.read_exact(&mut long).ok()?;
    let long = u64::from_le_bytes(long);
    if long > 1 << 20 {
        return None;
    }
    let mut head = Vec::new();
    file.take(long).read_to_end(&mut head).ok()?;
    let head: Value = serde_json::from_slice(&head).ok()?;
    head["__metadata__"]["step"].as_str()?.parse().ok()
}

fn point(dir: &Path, step: u64, says: usize) -> Option<Point> {
    let dir = dir.join(format!("{step:05}"));
    let there = |name: String| Some(dir.join(name)).filter(|p| p.is_file());
    let takes: Vec<_> = (1..=says).map(|n| there(format!("{n:02}.wav"))).collect();
    takes.iter().any(Option::is_some).then(|| Point { step, takes, adapter: there(ADAPTER.into()) })
}

/// Clears what was learnt last and was not kept, and writes down what is
/// asked for: its record, and the words it says at each point.
pub fn begin(model: &Path, ask: &Ask) -> io::Result<()> {
    clear(model)?;
    fs::create_dir_all(model)?;
    whole(&model.join(WORDS), (ask.say.join("\n") + "\n").as_bytes())?;
    whole(&model.join(ASKED), ask.json().to_string().as_bytes())
}

/// Removes the teaching in `model`. The kept points stay.
pub fn clear(model: &Path) -> io::Result<()> {
    let gone = |r: io::Result<()>| r.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    gone(fs::remove_file(model.join(ASKED)))?;
    gone(fs::remove_dir_all(model.join(PART)))?;
    gone(fs::remove_dir_all(model.join(OUT)))
}

/// The teaching in `model`; `None` when none was begun.
pub fn read(model: &Path) -> Option<Run> {
    let ask = Ask::of(&value(&model.join(ASKED))?)?;
    let done = model.join(OUT).join(ADAPTER).is_file();
    let dir = model.join(if done { OUT } else { PART });
    let step = if done { ask.steps } else { step_of(&dir.join(GOING)).unwrap_or(0) };
    let points = ask.points().into_iter().filter_map(|s| point(&dir.join(POINTS), s, ask.say.len())).collect();
    Some(Run { ask, state: if done { State::Done } else { State::Begun }, step, points })
}

/// A point that was kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: String,
    pub step: u64,
    pub lines: usize,
    pub ms: u64,
    /// When its teaching was begun, in seconds since 1970.
    pub began: u64,
    pub adapter: PathBuf,
    /// All it takes on disk.
    pub bytes: u64,
}

fn bytes_in(dir: &Path) -> u64 {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.filter_map(|f| f.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

fn kept_at(dir: &Path) -> Option<Kept> {
    let v = value(&dir.join(ABOUT))?;
    let adapter = dir.join(ADAPTER);
    adapter.is_file().then_some(())?;
    Some(Kept {
        id: dir.file_name()?.to_str()?.to_owned(),
        step: v["step"].as_u64()?,
        lines: v["lines"].as_u64()? as usize,
        ms: v["ms"].as_u64()?,
        began: v["began"].as_u64()?,
        adapter,
        bytes: bytes_in(dir),
    })
}

/// The kept points of `model`, the newest teaching first.
pub fn kept(model: &Path) -> Vec<Kept> {
    let dirs = fs::read_dir(model.join(KEPT)).into_iter().flatten().flatten();
    let mut all: Vec<_> = dirs.filter_map(|d| kept_at(&d.path())).collect();
    all.sort_by_key(|k| std::cmp::Reverse((k.began, k.step)));
    all
}

/// Keeps what was learnt by `step`, with its takes. The same point is kept
/// once, however often this is asked.
pub fn keep(model: &Path, step: u64) -> Result<Kept, String> {
    let run = read(model).ok_or("It has not been taught yet")?;
    let point = run.points.iter().find(|p| p.step == step).ok_or_else(|| format!("It has not been heard after step {step}"))?;
    let adapter = point.adapter.as_ref().ok_or("Before the first step nothing is learnt yet, so there is nothing to keep")?;
    let dir = model.join(KEPT).join(format!("{}-{step:05}", run.ask.began));
    let io = |e: io::Error| format!("{}: {e}", dir.display());
    fs::create_dir_all(&dir).map_err(io)?;
    for from in point.takes.iter().flatten().chain([adapter]) {
        fs::copy(from, dir.join(from.file_name().unwrap_or_default())).map_err(io)?;
    }
    // Written last: a folder without it was not kept whole.
    let about = json!({"step": step, "lines": run.ask.lines, "ms": run.ask.ms, "began": run.ask.began, "say": run.ask.say});
    whole(&dir.join(ABOUT), about.to_string().as_bytes()).map_err(io)?;
    kept_at(&dir).ok_or_else(|| format!("{} does not read back", dir.display()))
}

/// Removes the kept point `id` from this computer.
pub fn remove(model: &Path, id: &str) -> Result<(), String> {
    let k = kept(model).into_iter().find(|k| k.id == id).ok_or_else(|| format!("nothing kept is called {id}"))?;
    let dir = k.adapter.parent().ok_or("it has no folder")?;
    fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("voice-teach-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Temp(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn ask() -> Ask {
        Ask { steps: 500, every: 200, lines: 163, ms: 860_000, say: vec!["One.".into(), "Two.".into()], began: 1_798_000_000 }
    }

    /// Writes a point as `teach` does, with `takes` of its lines.
    fn made(run: &Path, step: u64, takes: usize) {
        let dir = run.join(POINTS).join(format!("{step:05}"));
        fs::create_dir_all(&dir).unwrap();
        if step > 0 {
            fs::write(dir.join(ADAPTER), [7; 100]).unwrap();
        }
        for n in 1..=takes {
            fs::write(dir.join(format!("{n:02}.wav")), [1; 10]).unwrap();
        }
    }

    #[test]
    fn a_teaching_is_read_as_far_as_it_came() {
        let t = Temp::new("read");
        assert_eq!(read(&t.0), None);
        begin(&t.0, &ask()).unwrap();
        assert_eq!(fs::read_to_string(t.0.join(WORDS)).unwrap(), "One.\nTwo.\n");
        let new = read(&t.0).unwrap();
        assert_eq!((new.state, new.step, new.points.len()), (State::Begun, 0, 0));

        let part = t.0.join(PART);
        made(&part, 0, 2);
        made(&part, 200, 1);
        let head = r#"{"__metadata__":{"step":"230","asked":"x"}}"#;
        let mut going = (head.len() as u64).to_le_bytes().to_vec();
        going.extend(head.as_bytes());
        fs::write(part.join(GOING), going).unwrap();
        let run = read(&t.0).unwrap();
        assert_eq!((run.state, run.step), (State::Begun, 230));
        assert_eq!(run.points.iter().map(|p| p.step).collect::<Vec<_>>(), [0, 200]);
        assert!(run.points[0].adapter.is_none() && run.points[1].takes[1].is_none());

        made(&part, 500, 2);
        fs::write(part.join(ADAPTER), [7; 100]).unwrap();
        fs::rename(&part, t.0.join(OUT)).unwrap();
        let run = read(&t.0).unwrap();
        assert_eq!((run.state, run.step, run.points.len()), (State::Done, 500, 3));
        assert_eq!(ask().points(), [0, 200, 400, 500]);
        assert_eq!(Ask { steps: 400, ..ask() }.points(), [0, 200, 400]);
    }

    #[test]
    fn a_kept_point_outlives_its_teaching_until_it_is_removed() {
        let t = Temp::new("keep");
        begin(&t.0, &ask()).unwrap();
        made(&t.0.join(PART), 0, 2);
        made(&t.0.join(PART), 200, 2);
        assert!(keep(&t.0, 0).unwrap_err().contains("nothing to keep"));
        assert!(keep(&t.0, 400).unwrap_err().contains("step 400"));
        let k = keep(&t.0, 200).unwrap();
        assert_eq!((k.step, k.lines, k.bytes > 120), (200, 163, true));
        assert_eq!(keep(&t.0, 200).unwrap(), k, "once");

        begin(&t.0, &Ask { began: 1_798_000_500, ..ask() }).unwrap();
        assert!(read(&t.0).unwrap().points.is_empty());
        made(&t.0.join(PART), 200, 2);
        let newer = keep(&t.0, 200).unwrap();
        assert_eq!(kept(&t.0), [newer.clone(), k.clone()]);
        remove(&t.0, &k.id).unwrap();
        assert_eq!(kept(&t.0), [newer]);
        assert!(remove(&t.0, "../run").is_err());
    }
}
