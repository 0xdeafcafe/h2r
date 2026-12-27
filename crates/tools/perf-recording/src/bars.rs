//! One frame, laid out by thread.
//!
//! The agent API says how long each part of a frame took and never when it
//! began, so the bars of a thread stand end to end in the order a frame
//! runs them: their lengths are measured, their places are not. A trace
//! has real starts, and its bars are where they were ([`Laid::placed`]).

use crate::costs::{Lane, part};
use crate::{Frame, Part, Recording};

/// The parts of a frame in the order it runs them.
const ORDER: [&str; 9] = ["cpu", "render", "d3d", "decode", "render-wait", "pace", "encode", "submit", "gpu-wait"];

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub name: String,
    pub does: String,
    /// Milliseconds from the frame's start.
    pub from: f64,
    pub ms: f64,
    pub waits: bool,
    /// What the longest call was given, for a call.
    pub given: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub does: String,
    /// How far in: a system's row is under its thread's.
    pub depth: u8,
    pub lane: Lane,
    pub bars: Vec<Bar>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub rows: Vec<Row>,
    /// Milliseconds the rows are drawn over.
    pub length: f64,
    /// The bars are where they ran, not end to end.
    pub placed: bool,
}

/// `parts` end to end from the frame's start, the first at the left.
fn end_to_end(parts: &[Part], does: &str) -> Vec<Bar> {
    let mut at = 0.0;
    let bar = |p: &Part| {
        let from = at;
        at += p.ms;
        let calls = if p.calls > 1 { format!("{does}, {} times", p.calls) } else { does.to_owned() };
        Bar { name: p.name.clone(), does: calls, from, ms: p.ms, waits: false, given: p.given.iter().map(|(k, w)| (k.clone(), w.clone())).collect() }
    };
    parts.iter().map(bar).collect()
}

fn thread(frame: &Frame, lane: Lane) -> Vec<Bar> {
    let known = ORDER.iter().copied().filter(|k| frame.phases.contains_key(*k));
    let others = frame.phases.keys().map(String::as_str).filter(|k| !ORDER.contains(k));
    let mut at = 0.0;
    let mut out = Vec::new();
    for key in known.chain(others) {
        let (of, name, does, waits) = part(key);
        let ms = frame.phases.get(key).copied().unwrap_or(0.0);
        if of != lane || ms <= 0.0 {
            continue;
        }
        out.push(Bar { name: name.to_owned(), does: does.to_owned(), from: at, ms, waits, given: Vec::new() });
        at += ms;
    }
    out
}

impl Recording {
    /// Frame `number` by thread: the game's, with the tick's systems, their
    /// calls and the waits on a lock under it, then the renderer's.
    pub fn laid(&self, number: u64) -> Option<Laid> {
        if let Some(laid) = self.traced(number) {
            return Some(laid);
        }
        let frame = self.frame(number)?;
        let mut rows = vec![Row {
            name: "Game".into(),
            does: "The game's thread".into(),
            depth: 0,
            lane: Lane::Game,
            bars: thread(frame, Lane::Game),
        }];
        if let Some(sim) = &frame.sim {
            let lists = [
                ("Systems", "The eight longest systems of the ticks in this frame", &sim.systems, "A system of the game tick"),
                ("Calls", "The eight longest calls they made. They run inside the systems", &sim.calls, "A call a system made"),
                ("Copies", "Copies between the game's memory and the engine's. They run inside the systems", &sim.copies, "A copy between the game's memory and the engine's"),
                ("Lock waits", "Threads that waited for another to let go of the game's memory", &sim.waits, "A wait for the game's memory"),
            ];
            for (name, does, parts, each) in lists.into_iter().filter(|(_, _, parts, _)| !parts.is_empty()) {
                rows.push(Row { name: name.into(), does: does.into(), depth: 1, lane: Lane::Game, bars: end_to_end(parts, each) });
            }
        }
        rows.push(Row { name: "Renderer".into(), does: "The renderer's thread".into(), depth: 0, lane: Lane::Renderer, bars: thread(frame, Lane::Renderer) });
        rows.retain(|r| !r.bars.is_empty());
        let ends = rows.iter().flat_map(|r| &r.bars).map(|b| b.from + b.ms);
        let length = ends.fold(frame.ms, f64::max);
        Some(Laid { rows, length, placed: false })
    }

    /// The same from a trace's stretches, each where it ran.
    fn traced(&self, number: u64) -> Option<Laid> {
        if self.stretches.is_empty() {
            return None;
        }
        let n = self.frames.iter().position(|f| f.number == number)?;
        let start: f64 = self.frames[..n].iter().map(|f| f.ms).sum();
        let end = start + self.frames[n].ms;
        let mut rows: Vec<Row> = Vec::new();
        let inside = self.stretches.iter().filter(|s| s.from < end && s.from + s.ms > start);
        for s in inside {
            let (from, to) = (s.from.max(start) - start, (s.from + s.ms).min(end) - start);
            let depth = s.depth.min(u32::from(u8::MAX)) as u8;
            let bar = Bar { name: s.name.clone(), does: format!("On {}", s.thread), from, ms: to - from, waits: false, given: Vec::new() };
            match rows.iter_mut().find(|r| r.name == s.thread && r.depth == depth) {
                Some(r) => r.bars.push(bar),
                None => rows.push(Row { name: s.thread.clone(), does: "A thread of the game".into(), depth, lane: lane_of(&s.thread), bars: vec![bar] }),
            }
        }
        rows.sort_by(|a, b| (a.lane, &a.name, a.depth).cmp(&(b.lane, &b.name, b.depth)));
        Some(Laid { rows, length: self.frames[n].ms, placed: true })
    }
}

/// A trace names its threads: only the renderer's own is the renderer's.
fn lane_of(thread: &str) -> Lane {
    if thread == "render" { Lane::Renderer } else { Lane::Game }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Stretch, Tick, frame};

    #[test]
    fn a_frame_is_laid_out_by_thread_with_its_tick_under_the_game() {
        let part = |name: &str, ms| Part { name: name.into(), calls: 2, ms, ..Part::default() };
        let sim = Tick { systems: vec![part("ai", 3.0), part("objects", 1.0)], calls: vec![part("ai_update", 2.0)], ..Tick::default() };
        let phases = [("cpu", 6.0), ("pace", 2.0), ("encode", 4.0), ("submit", 0.0)].map(|(k, ms)| (k.to_owned(), ms));
        let f = Frame { phases: phases.into(), sim: Some(sim), ..frame(7, 8.0) };
        let laid = Recording { frames: vec![f], ..Recording::default() }.laid(7).unwrap();
        let names: Vec<(&str, u8, usize)> = laid.rows.iter().map(|r| (r.name.as_str(), r.depth, r.bars.len())).collect();
        assert_eq!(names, [("Game", 0, 2), ("Systems", 1, 2), ("Calls", 1, 1), ("Renderer", 0, 1)]);
        assert!(!laid.placed, "it says how long, not when");
        assert_eq!((laid.rows[0].bars[1].from, laid.rows[0].bars[1].waits), (6.0, true));
        assert_eq!(laid.rows[1].bars[1].from, 3.0);
        assert_eq!(laid.length, 8.0);
    }

    #[test]
    fn a_trace_s_bars_are_where_they_ran() {
        let s = |thread: &str, name: &str, from, ms, depth| Stretch { thread: thread.into(), name: name.into(), from, ms, depth };
        let stretches = vec![s("guest", "tick", 11.0, 4.0, 0), s("guest", "ai", 12.0, 1.0, 1), s("render", "encode", 8.0, 5.0, 0), s("render", "later", 30.0, 1.0, 0)];
        let r = Recording { frames: vec![frame(1, 10.0), frame(2, 10.0)], stretches, ..Recording::default() };
        let laid = r.laid(2).unwrap();
        assert!(laid.placed);
        let got: Vec<(&str, u8, f64, f64)> = laid.rows.iter().map(|r| (r.name.as_str(), r.depth, r.bars[0].from, r.bars[0].ms)).collect();
        // What began in the frame before is cut at its start.
        assert_eq!(got, [("guest", 0, 1.0, 4.0), ("guest", 1, 2.0, 1.0), ("render", 0, 0.0, 3.0)]);
        assert_eq!(r.laid(9), None);
    }
}
