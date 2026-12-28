//! Requests as lines of JSON on standard input, and their answers on
//! standard output, so a program of any kind can ask for lines without
//! linking the model (README.md, "Answer requests").
//!
//! The base stays loaded between lines. The process ends when nothing has
//! been asked for [`IDLE`], which gives its memory back, and when the end
//! that asks closes.
use crate::{
    Line, Model, audio,
    train::{Event, Fit},
};
use anyhow::{Context, Result, bail};
use burn::{backend::Autodiff, tensor::backend::Backend};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How long the base is kept with nothing to say.
pub const IDLE: Duration = Duration::from_secs(600);

/// Euler steps of a line.
pub(crate) const STEPS: usize = 32;
/// Adam's rate, and the seed of a fit, when none is given.
pub const RATE: f64 = 2e-4;
pub const SEED: u64 = 42;

/// The updates of a fit that names no number: once over the rows, within
/// bounds. Chosen by reckoning, not by ear.
pub fn steps_for(rows: usize) -> usize {
    rows.clamp(120, 600)
}

/// What a line is asked for with.
#[derive(Debug, PartialEq)]
struct Say {
    text: String,
    speed: f32,
    seed: u64,
    reference: PathBuf,
    prompt: String,
    checkpoint: Option<PathBuf>,
    out: PathBuf,
}

/// What a voice is taught with.
#[derive(Debug, PartialEq)]
struct Train {
    manifest: PathBuf,
    /// The folder the adapter goes in.
    out: PathBuf,
    steps: Option<usize>,
    rate: f32,
    seed: u64,
}

fn word(v: &Value, name: &str) -> Result<String> {
    let given = v[name].as_str().filter(|s| !s.trim().is_empty());
    given
        .map(str::to_owned)
        .with_context(|| format!("{name} is missing"))
}

/// The number `name`, or `or` when it is left out.
fn number(v: &Value, name: &str, or: f64) -> Result<f64> {
    match &v[name] {
        Value::Null => Ok(or),
        given => given
            .as_f64()
            .with_context(|| format!("{name} is not a number")),
    }
}

fn whole(v: &Value, name: &str) -> Result<Option<u64>> {
    match &v[name] {
        Value::Null => Ok(None),
        given => given
            .as_u64()
            .map(Some)
            .with_context(|| format!("{name} is not a whole number")),
    }
}

impl Say {
    fn of(v: &Value) -> Result<Self> {
        Ok(Self {
            text: word(v, "text")?,
            speed: number(v, "speed", 1.)? as f32,
            seed: whole(v, "seed")?.unwrap_or(0),
            reference: word(&v["reference"], "path").context("reference")?.into(),
            prompt: word(&v["reference"], "text").context("reference")?,
            checkpoint: match &v["checkpoint"] {
                Value::Null => None,
                _ => Some(word(v, "checkpoint")?.into()),
            },
            out: word(v, "out")?.into(),
        })
    }
}

impl Train {
    fn of(v: &Value) -> Result<Self> {
        Ok(Self {
            manifest: word(v, "manifest")?.into(),
            out: word(v, "out")?.into(),
            steps: whole(v, "steps")?.map(|n| n as usize),
            rate: number(v, "rate", RATE)? as f32,
            seed: whole(v, "seed")?.unwrap_or(SEED),
        })
    }
}

/// Quietens a take that is past full scale, so it isn't cut off there.
pub(crate) fn within_scale(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    if peak >= 1. {
        for s in samples {
            *s *= 0.99 / peak;
        }
    }
}

fn progress(stage: &str, done: usize, total: usize, text: Option<String>) -> Value {
    json!({"stage": stage, "done": done, "total": total, "text": text})
}

struct Desk<'a, B: Backend> {
    dir: &'a Path,
    device: B::Device,
    /// What it runs on, by name.
    on: &'static str,
    speaker: Option<Model<B>>,
}

impl<B: Backend> Desk<'_, B> {
    fn answer(&mut self, asked: &Value, tell: &mut dyn FnMut(Value)) -> Result<Value> {
        let given = &asked["params"];
        match asked["op"].as_str() {
            Some("hello") => Ok(json!({"model": "F5TTS_v1_Base", "on": self.on})),
            Some("say") => self.say(&Say::of(given)?, tell),
            Some("train") => self.train(&Train::of(given)?, tell),
            other => bail!("no op {:?}", other.unwrap_or_default()),
        }
    }

    fn say(&mut self, say: &Say, tell: &mut dyn FnMut(Value)) -> Result<Value> {
        let reference = audio::read(&say.reference)?;
        let model = match &mut self.speaker {
            Some(model) => model,
            none => {
                tell(progress("load", 0, 0, None));
                none.insert(Model::load(self.dir, self.device.clone())?)
            }
        };
        // Read each time: a voice that is taught again may keep its file.
        model.drop_adapter();
        if let Some(taught) = &say.checkpoint {
            model
                .load_adapter(taught)
                .with_context(|| format!("what was learnt, {}", taught.display()))?;
        }
        let line = Line {
            prompt: &say.prompt,
            text: say.text.trim(),
            steps: STEPS,
            seed: say.seed,
            speed: say.speed,
            initial: None,
        };
        let mut speech = model.synthesize(&reference, &line)?;
        within_scale(&mut speech.samples);
        audio::write(&say.out, &speech.samples)?;
        Ok(json!({"out": say.out, "on": self.on}))
    }

    fn train(&mut self, ask: &Train, tell: &mut dyn FnMut(Value)) -> Result<Value> {
        // One copy of the base at a time.
        self.speaker = None;
        let rows = fs::read_to_string(&ask.manifest)
            .with_context(|| format!("the lines, {}", ask.manifest.display()))?
            .lines()
            .count();
        let steps = ask.steps.unwrap_or_else(|| steps_for(rows));
        tell(progress("load", 0, steps, None));
        fs::create_dir_all(&ask.out)
            .with_context(|| format!("the folder {}", ask.out.display()))?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        // A name of its own, so what was learnt before stays.
        let taught = ask.out.join(format!("voice-{now}.safetensors"));
        let part = taught.with_extension("part");
        let mut model = Model::<Autodiff<B>>::load(self.dir, self.device.clone())?;
        let fit = Fit {
            manifest: &ask.manifest,
            steps,
            lr: ask.rate,
            seed: ask.seed,
            out: &part,
            strict: false,
            going: None,
            every: None,
        };
        let mut used = 0;
        let mut unused = 0;
        model.train(&fit, &mut |event| match event {
            Event::Read { clips, left_out } => {
                (used, unused) = (clips, left_out.len());
                if let Some(why) = left_out.first() {
                    let text = format!("{unused} of {rows} lines are left out. The first: {why}");
                    tell(progress("read", clips, rows, Some(text)));
                }
            }
            Event::Step { step, loss } => {
                tell(progress(
                    "train",
                    step,
                    steps,
                    Some(format!("loss {loss:.4}")),
                ));
            }
            Event::Begin { .. } | Event::End { .. } => {}
        })?;
        fs::rename(&part, &taught).with_context(|| format!("keeping {}", taught.display()))?;
        Ok(json!({
            "checkpoint": taught, "steps": steps, "clips": used, "left_out": unused, "on": self.on,
        }))
    }
}

/// Answers each line of `input` in turn. `gone` is called when `input` ends,
/// whatever is being made then.
pub fn run<B: Backend>(
    dir: &Path,
    device: B::Device,
    on: &'static str,
    input: impl BufRead + Send + 'static,
    mut out: impl Write,
    gone: impl FnOnce() + Send + 'static,
) -> Result<()> {
    let (tx, asked) = mpsc::channel();
    thread::spawn(move || {
        for line in input.lines().map_while(|l| l.ok()) {
            if tx.send(line).is_err() {
                return;
            }
        }
        gone();
    });
    let mut desk = Desk::<B> {
        dir,
        device,
        on,
        speaker: None,
    };
    loop {
        let line = match asked.recv_timeout(IDLE) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Ok(()),
        };
        if line.trim().is_empty() {
            continue;
        }
        // Whoever asked is gone if this can't be written: `gone` ends it.
        let mut write = |v: Value| {
            let _ = writeln!(out, "{v}").and_then(|()| out.flush());
        };
        let answer = serde_json::from_str::<Value>(&line)
            .context("that isn't JSON")
            .and_then(|asked| desk.answer(&asked, &mut |p| write(json!({"progress": p}))));
        write(match answer {
            Ok(v) => json!({"ok": v}),
            Err(why) => json!({"error": format!("{why:#}")}),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_asked_for_with_its_reference() {
        let asked = json!({
            "backend": "f5", "text": "Hold on.", "speed": 1.5, "seed": 3,
            "reference": {"path": "a.wav", "text": "Wait here."},
            "checkpoint": null, "out": "b.wav",
        });
        let say = Say::of(&asked).unwrap();
        assert_eq!((say.speed, say.seed, say.checkpoint), (1.5, 3, None));
        assert_eq!(
            (say.reference, say.prompt.as_str()),
            ("a.wav".into(), "Wait here.")
        );
        let why = Say::of(&json!({"text": "Hold on.", "out": "b.wav"})).unwrap_err();
        assert_eq!(format!("{why:#}"), "reference: path is missing");
        assert!(Say::of(&json!({"text": " "})).is_err());

        let asked = json!({"manifest": "train.jsonl", "out": "model"});
        let train = Train::of(&asked).unwrap();
        assert_eq!(
            (train.steps, train.seed, train.rate),
            (None, SEED, RATE as f32)
        );
        assert!(Train::of(&json!({"manifest": "a", "out": "b", "steps": "many"})).is_err());
    }

    #[test]
    fn a_loud_take_is_quietened_and_any_other_is_left() {
        let mut loud = [0.5, -2.];
        within_scale(&mut loud);
        assert!((loud[1] + 0.99).abs() < 1e-6 && (loud[0] - 0.2475).abs() < 1e-6);
        let mut quiet = [0.5, -0.9];
        within_scale(&mut quiet);
        assert_eq!(quiet, [0.5, -0.9]);
        assert_eq!(
            [steps_for(3), steps_for(300), steps_for(9000)],
            [120, 300, 600]
        );
    }

    #[cfg(feature = "cpu")]
    #[test]
    fn each_request_has_its_answer_and_a_wrong_one_ends_nothing() {
        let input = "{\"op\": \"hello\"}\n\nwhat\n{\"op\": \"sing\"}\n{\"op\": \"hello\"}\n";
        let mut out = Vec::new();
        let input = std::io::Cursor::new(input);
        run::<burn::backend::NdArray>(
            Path::new("/none"),
            Default::default(),
            "cpu",
            input,
            &mut out,
            || {},
        )
        .unwrap();
        let said: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(said.len(), 4, "{said:?}");
        assert_eq!(said[0]["ok"]["on"], "cpu");
        assert!(said[1]["error"].as_str().unwrap().contains("JSON"));
        assert_eq!(said[2]["error"], "no op \"sing\"");
        assert_eq!(said[3], said[0]);
    }
}
