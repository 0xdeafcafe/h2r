//! What `voice-f5 teach` tells on its standard output, a line at a time
//! (crates/platform/voice-f5/src/teach.rs).

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The model is read, onto the device of that name.
    Loading { on: String },
    /// How many of the lines it was given it can use.
    Used { lines: usize, of: usize },
    /// Why it can't use one.
    LeftOut(String),
    GoingOn { after: u64 },
    Step { step: u64, of: u64, loss: f32 },
    /// It says one of the lines, `n` of `of`, as it is after `step`.
    Saying { n: usize, of: usize, step: u64 },
    /// All of the lines are said after `step`, in that folder.
    Point { step: u64, dir: PathBuf },
    Done { dir: PathBuf },
}

impl Event {
    /// What `line` tells; `None` for anything else.
    pub fn of(line: &str) -> Option<Event> {
        let line = line.trim();
        if let Some(on) = line.strip_prefix("Loading the base on ") {
            return Some(Event::Loading { on: on.into() });
        }
        if let Some(why) = line.strip_prefix("Left out: ") {
            return Some(Event::LeftOut(why.into()));
        }
        if let Some(n) = line.strip_prefix("Going on after step ") {
            return Some(Event::GoingOn { after: n.parse().ok()? });
        }
        if let Some(dir) = line.strip_prefix("Done: ").or_else(|| line.strip_prefix("Already done: ")) {
            return Some(Event::Done { dir: dir.into() });
        }
        if let Some(rest) = line.strip_prefix("point ") {
            let (step, dir) = rest.split_once(": ")?;
            return Some(Event::Point { step: step.parse().ok()?, dir: dir.into() });
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["step", step, "of", of, "loss", loss, ..] => {
                Some(Event::Step { step: step.parse().ok()?, of: of.parse().ok()?, loss: loss.parse().ok()? })
            }
            ["saying", n, "of", of, "after", "step", step] => {
                Some(Event::Saying { n: n.parse().ok()?, of: of.parse().ok()?, step: step.parse().ok()? })
            }
            [lines, "of", of, "lines", "are", "used"] => {
                Some(Event::Used { lines: lines.parse().ok()?, of: of.parse().ok()? })
            }
            _ => None,
        }
    }
}

/// Why the program ended, from what it wrote on its standard error: its own
/// sentence and what was under it, without the numbers of the list.
pub fn why(stderr: &str) -> Option<String> {
    let mut lines = stderr.lines().skip_while(|l| !l.starts_with("Error: "));
    let head = lines.next()?.trim_start_matches("Error: ").trim();
    let cause = lines
        .skip_while(|l| l.trim() != "Caused by:")
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .last()
        .map(|l| l.trim().trim_start_matches(|c: char| c.is_ascii_digit()).trim_start_matches(':').trim());
    Some(match cause {
        Some(c) if !c.is_empty() => format!("{head}: {c}"),
        _ => head.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_teach_tells_is_known() {
        let step = Event::of("step 12 of 600  loss 0.6312  2.05 s a step  20 min 05 s left");
        assert_eq!(step, Some(Event::Step { step: 12, of: 600, loss: 0.6312 }));
        for (line, is) in [
            ("Loading the base on wgpu", Event::Loading { on: "wgpu".into() }),
            ("162 of 163 lines are used", Event::Used { lines: 162, of: 163 }),
            ("Left out: a.wav is silent", Event::LeftOut("a.wav is silent".into())),
            ("Going on after step 340", Event::GoingOn { after: 340 }),
            ("saying 2 of 3 after step 200", Event::Saying { n: 2, of: 3, step: 200 }),
            ("point 200: /a b/points/00200", Event::Point { step: 200, dir: "/a b/points/00200".into() }),
            ("Done: /a b/run", Event::Done { dir: "/a b/run".into() }),
            ("Already done: /run/adapter.safetensors", Event::Done { dir: "/run/adapter.safetensors".into() }),
        ] {
            assert_eq!(Event::of(line), Some(is), "{line}");
        }
        for other in ["", "warning: something", "step by step", "step 1 of many  loss 0"] {
            assert_eq!(Event::of(other), None, "{other}");
        }
    }

    #[test]
    fn a_failure_is_one_sentence() {
        let said = "warning: x\nError: the lines, /a/train.jsonl\n\nCaused by:\n    0: reading\n    1: No such file or directory (os error 2)\n\nStack backtrace:\n   0: main\n";
        assert_eq!(why(said).unwrap(), "the lines, /a/train.jsonl: No such file or directory (os error 2)");
        assert_eq!(why("Error: no training clips\n").unwrap(), "no training clips");
        assert_eq!(why("killed"), None);
    }
}
