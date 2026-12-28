//! Teaches a voice from a shell, whole: the rows are read, the fit goes on
//! from where it was stopped, and what was learnt is put in a folder with a
//! README (README.md, "Teach a voice and hear it"). Along the way it can say
//! the same lines every few hundred steps, so that what it learns is heard.
use crate::{
    Model, audio,
    measure::Tone,
    samples,
    serve::{RATE, SEED, steps_for},
    train::{Event, Fit, mark},
};
use anyhow::{Context, Result, bail, ensure};
use burn::{backend::Autodiff, tensor::backend::Backend};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// What was learnt, in the folder a voice is kept in.
pub const ADAPTER: &str = "adapter.safetensors";
/// What a stopped fit goes on from, beside it.
const GOING: &str = "going.safetensors";
/// What did best so far on the lines that are held back, beside both.
const BEST: &str = "adapter.best";
/// Where it is heard along the way, beside both: a folder for each point.
pub const POINTS: &str = "points";
/// How the points are named, so that they sort.
pub fn point_dir(step: usize) -> String {
    format!("{step:05}")
}

/// What is said at each point, and how often there is one.
#[derive(Clone, Debug, PartialEq)]
pub struct Hear {
    /// A line of text for each take. One that starts with `#` is passed over.
    pub words: PathBuf,
    pub every: usize,
    /// Part of the path of the row to copy, instead of the one picked.
    pub like: Option<String>,
    /// How the line that is picked is said.
    pub tone: Tone,
}

/// What a voice is taught with, and where it is kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Teach {
    pub base: PathBuf,
    /// A JSONL file with `path` and `text` per row.
    pub lines: PathBuf,
    /// The folder what was learnt is in, once it is done.
    pub out: PathBuf,
    pub steps: Option<usize>,
    pub rate: f32,
    pub seed: u64,
    pub hear: Option<Hear>,
    /// How much is learnt on each layer, and from how many rows a step.
    pub rank: usize,
    pub batch: usize,
    /// Rows that are not learnt from, to tell which step did best.
    pub held: Option<PathBuf>,
    pub check: usize,
    /// How long it rests after each row, as a share of the time it took.
    pub rest: f32,
    /// Stop after this long, and go on when it is asked for again.
    pub minutes: Option<f32>,
}

const USAGE: &str = "expected teach BASE LINES.jsonl OUT [--steps N] [--rate R] [--seed N] \
                     [--rank N] [--batch N] [--held HELD.jsonl [--check N]] [--rest SHARE] \
                     [--for MINUTES] \
                     [--say WORDS.txt --every N [--like PART] [--tone calm|even|tense]]";

impl Teach {
    /// The arguments as in [`USAGE`], after `teach`.
    pub fn of(args: &[String]) -> Result<Self> {
        let (plain, mut given) = options(args)?;
        let [base, lines, out] = &plain[..] else {
            bail!(USAGE)
        };
        let words: Option<PathBuf> = take(&mut given, "say")?;
        let every: Option<usize> = take(&mut given, "every")?;
        let like: Option<String> = take(&mut given, "like")?;
        let tone: Option<Tone> = take(&mut given, "tone")?;
        let hear = match (words, every) {
            (Some(words), Some(every)) if every > 0 => Some(Hear {
                words,
                every,
                like,
                tone: tone.unwrap_or(Tone::Even),
            }),
            (None, None) if like.is_none() && tone.is_none() => None,
            _ => bail!("--say and --every go together, and --every is 1 or more"),
        };
        let plain_fit = Fit::new(Path::new(""), 1, Path::new(""));
        let ask = Self {
            base: base.into(),
            lines: lines.into(),
            out: out.into(),
            steps: take(&mut given, "steps")?,
            rate: take(&mut given, "rate")?.unwrap_or(RATE as f32),
            seed: take(&mut given, "seed")?.unwrap_or(SEED),
            hear,
            rank: take(&mut given, "rank")?.unwrap_or(plain_fit.rank),
            batch: take(&mut given, "batch")?.unwrap_or(plain_fit.batch),
            held: take(&mut given, "held")?,
            check: take(&mut given, "check")?.unwrap_or(plain_fit.check),
            rest: take(&mut given, "rest")?.unwrap_or(plain_fit.rest),
            minutes: take(&mut given, "for")?,
        };
        ensure!(
            ask.minutes.is_none_or(|m| m > 0. && m.is_finite()),
            "--for is a number of minutes"
        );
        no_more(&given)?;
        Ok(ask)
    }

    /// Where it is made until it is done.
    fn part(&self) -> Result<PathBuf> {
        let mut name = self
            .out
            .file_name()
            .context("OUT has no name")?
            .to_os_string();
        name.push(".part");
        Ok(self.out.with_file_name(name))
    }
}

type Options = Vec<(String, String)>;

/// The arguments that are in their place, and the `--name value` ones.
pub(crate) fn options(args: &[String]) -> Result<(Vec<String>, Options)> {
    let (mut plain, mut given) = (Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.strip_prefix("--") {
            Some(name) => {
                let value = args
                    .next()
                    .with_context(|| format!("{arg} is given nothing"))?;
                given.push((name.to_owned(), value.clone()));
            }
            None => plain.push(arg.clone()),
        }
    }
    Ok((plain, given))
}

/// Takes the option `name` out of `given`.
pub(crate) fn take<T: std::str::FromStr>(given: &mut Options, name: &str) -> Result<Option<T>> {
    let Some(i) = given.iter().position(|(n, _)| n == name) else {
        return Ok(None);
    };
    let (_, value) = given.remove(i);
    match value.parse() {
        Ok(v) => Ok(Some(v)),
        Err(_) => bail!("--{name} can't be {value}"),
    }
}

pub(crate) fn no_more(given: &Options) -> Result<()> {
    match given.first() {
        Some((name, _)) => bail!("no option --{name}"),
        None => Ok(()),
    }
}

/// What the README of a voice tells.
struct Told<'a> {
    ask: &'a Teach,
    on: &'a str,
    steps: usize,
    rows: usize,
    clips: usize,
    left_out: &'a [String],
    probes: (f32, f32),
    /// The losses on the lines that were held back: the base's, and the
    /// lowest with the step it was after.
    held: Option<(f32, f32, usize)>,
    bytes: &'a [u8],
}

fn readme(t: &Told<'_>) -> String {
    let left = match t.left_out {
        [] => "none".to_owned(),
        some => format!("{}. {}", some.len(), some.join("; ")),
    };
    let Teach {
        base,
        lines,
        out,
        rate,
        seed,
        rank,
        batch,
        check,
        ..
    } = t.ask;
    let (kept, held) = match (&t.ask.held, t.held) {
        (Some(path), Some((base, best, step))) => (
            format!(
                "| Lines held back | `{}` |\n| Loss on them, the base and the best step | \
                 {base:.4}, {best:.4} after step {step}, which is the one kept |\n",
                path.display()
            ),
            format!(" --held '{}' --check {check}", path.display()),
        ),
        _ => (String::new(), String::new()),
    };
    format!(
        "# {name}

A voice that voice-f5 {version} learnt: a rank-{rank} adapter on every dense
layer of F5-TTS v1 Base, averaged over its steps.
It was learnt from recordings on this machine. It and they stay here: neither
is committed, packed or sent anywhere.

The base weights are CC-BY-NC-4.0. This adapter, and every line said with it,
is not for commercial use.

| | |
|---|---|
| Base | `{base}` |
| Lines | `{lines}`, mark {rows_mark:016x} |
| Rows used | {clips} of {rows} |
| Left out | {left} |
| Steps, rows a step, rate, seed | {steps}, {batch}, {rate}, {seed} |
| Device | {on} |
{kept}| Loss on one row, before and after | {before:.4}, {after:.4} |
| `{ADAPTER}` | {size} bytes, mark {mark:016x} |

The loss tells that the fit moved, not how the voice sounds. A mark is FNV-1a,
to tell two files apart.

## Again

```sh
voice-f5 teach '{base}' '{lines}' '{out}' --steps {steps} --rate {rate} --seed {seed} --rank {rank} --batch {batch}{held}
voice-f5 samples '{base}' '{lines}' '{out}' WORDS.txt SAMPLES
```
",
        name = out.file_name().unwrap_or_default().to_string_lossy(),
        version = env!("CARGO_PKG_VERSION"),
        base = base.display(),
        lines = lines.display(),
        out = out.display(),
        rows_mark = mark(&fs::read(lines).unwrap_or_default()),
        clips = t.clips,
        rows = t.rows,
        steps = t.steps,
        on = t.on,
        before = t.probes.0,
        after = t.probes.1,
        size = t.bytes.len(),
        mark = mark(t.bytes),
    )
}

/// Whole minutes and seconds.
pub(crate) fn clock(seconds: f32) -> String {
    let s = seconds.round() as u64;
    match s / 60 {
        0 => format!("{s} s"),
        m => format!("{m} min {:02} s", s % 60),
    }
}

/// Says the lines of `hear` at a point of a fit, into a folder of its own.
/// Takes that are there already are passed over.
struct Heard {
    words: Vec<String>,
    copied: samples::Row,
    reference: Vec<f32>,
    dir: PathBuf,
    seed: u64,
}

impl Heard {
    fn new(hear: &Hear, ask: &Teach, part: &Path) -> Result<Self> {
        let text = fs::read_to_string(&hear.words)
            .with_context(|| format!("the words, {}", hear.words.display()))?;
        let words: Vec<_> = samples::words(&text).into_iter().map(String::from).collect();
        ensure!(!words.is_empty(), "{} has no words", hear.words.display());
        let rows = samples::rows(&ask.lines)?;
        let copied = samples::pick(&rows, hear.like.as_deref(), hear.tone)?.clone();
        let reference = audio::read(&copied.path)?;
        Ok(Self {
            words,
            copied,
            reference,
            dir: part.join(POINTS),
            seed: ask.seed,
        })
    }

    fn point<B: Backend>(
        &self,
        model: &mut Model<B>,
        step: usize,
        say: &mut dyn FnMut(&str),
    ) -> Result<()> {
        let dir = self.dir.join(point_dir(step));
        fs::create_dir_all(&dir).with_context(|| format!("the folder {}", dir.display()))?;
        // Before the first step it is the base, and nothing is learnt.
        if step > 0 {
            model.save_adapter(&dir.join(ADAPTER), step)?;
        }
        for (i, text) in self.words.iter().enumerate() {
            let file = dir.join(format!("{:02}.wav", i + 1));
            if file.is_file() {
                continue;
            }
            say(&format!("saying {} of {} after step {step}", i + 1, self.words.len()));
            samples::take_of(model, &self.reference, &self.copied, text, self.seed, &file)?;
        }
        say(&format!("point {step}: {}", dir.display()));
        Ok(())
    }
}

/// Teaches the voice, or goes on where it was stopped. `say` is told how far
/// it is, a line at a time.
pub fn run<B: Backend>(
    ask: &Teach,
    device: B::Device,
    on: &str,
    say: &mut dyn FnMut(&str),
) -> Result<()> {
    let begun = Instant::now();
    let done = ask.out.join(ADAPTER);
    if done.is_file() {
        say(&format!("Already done: {}", done.display()));
        return Ok(());
    }
    ensure!(
        !ask.out.exists(),
        "{} is there and holds no voice: name another folder",
        ask.out.display()
    );
    let part = ask.part()?;
    let rows = fs::read_to_string(&ask.lines)
        .with_context(|| format!("the lines, {}", ask.lines.display()))?
        .lines()
        .count();
    let steps = ask.steps.unwrap_or_else(|| steps_for(rows));
    fs::create_dir_all(&part).with_context(|| format!("the folder {}", part.display()))?;
    let (adapter, going) = (part.join(ADAPTER), part.join(GOING));
    say(&format!("Loading the base on {on}"));
    let mut model = Model::<Autodiff<B>>::load(&ask.base, device)?;
    let heard = match &ask.hear {
        Some(hear) => {
            let heard = Heard::new(hear, ask, &part)?;
            for w in &heard.words {
                model.vocab.encode(w).with_context(|| format!("{w:?}"))?;
            }
            Some(heard)
        }
        None => None,
    };
    let fit = Fit {
        lr: ask.rate,
        seed: ask.seed,
        going: Some(&going),
        every: ask.hear.as_ref().map(|h| h.every),
        rank: ask.rank,
        batch: ask.batch,
        held: ask.held.as_deref(),
        check: ask.check,
        rest: ask.rest,
        until: ask
            .minutes
            .map(|m| begun + Duration::from_secs_f32(m * 60.)),
        ..Fit::new(&ask.lines, steps, &adapter)
    };
    // Every try on the held-back lines, kept over stops.
    let tries = part.join("held.tsv");
    // Both what is told and what is heard are said through it, in turn.
    let say = std::cell::RefCell::new(say);
    let tell = |line: &str| (say.borrow_mut())(line);
    let (mut clips, mut first) = (0, 0);
    let mut unused = Vec::new();
    let mut probes = (0., 0.);
    // When the steps began, less the time it was heard in between.
    let start = Cell::new(Instant::now());
    let mut told = |event: Event<'_>| match event {
        Event::Read { clips: n, left_out } => {
            clips = n;
            unused = left_out.to_vec();
            tell(&format!("{n} of {rows} lines are used"));
            for why in left_out {
                tell(&format!("Left out: {why}"));
            }
        }
        Event::Begin { after, probe } => {
            (first, probes.0) = (after, probe);
            start.set(Instant::now());
            if after > 0 {
                tell(&format!("Going on after step {after}"));
            }
        }
        Event::Step { step, loss } => {
            let each = start.get().elapsed().as_secs_f32() / (step - first) as f32;
            tell(&format!(
                "step {step} of {steps}  loss {loss:.4}  {each:.2} s a step  {} left",
                clock(each * (steps - step) as f32)
            ));
        }
        Event::Held { step, loss, best } => {
            let row = format!("{step}\t{loss}\n");
            let kept = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&tries)
                .and_then(|mut f| std::io::Write::write_all(&mut f, row.as_bytes()));
            if let Err(why) = kept {
                tell(&format!("{} is not kept: {why}", tries.display()));
            }
            let best = if best { "  the best so far" } else { "" };
            tell(&format!("held back: loss {loss:.4} after step {step}{best}"));
        }
        Event::End { probe } => probes.1 = probe,
    };
    let done = model.train_heard(&fit, &mut told, &mut |model, step| {
        let begun = Instant::now();
        if let Some(heard) = &heard {
            heard.point(model, step, &mut |line| tell(line))?;
        }
        start.set(start.get() + begun.elapsed());
        Ok(())
    })?;
    if !done {
        tell(&format!(
            "Stopped, with its place kept: {}. The same command goes on",
            going.display()
        ));
        return Ok(());
    }
    let tried = fs::read_to_string(&tries).unwrap_or_default();
    let told = readme(&Told {
        ask,
        on,
        steps,
        rows,
        clips,
        left_out: &unused,
        probes,
        held: lowest(&tried),
        bytes: &fs::read(&adapter)?,
    });
    fs::write(part.join("README.md"), told)?;
    fs::remove_file(&going).with_context(|| format!("clearing {}", going.display()))?;
    if part.join(BEST).is_file() {
        fs::remove_file(part.join(BEST))?;
    }
    fs::rename(&part, &ask.out).with_context(|| format!("keeping {}", ask.out.display()))?;
    tell(&format!("Done: {}", ask.out.display()));
    Ok(())
}

/// The base's loss, and the lowest with its step, of a table of tries.
fn lowest(tries: &str) -> Option<(f32, f32, usize)> {
    let rows: Vec<(usize, f32)> = tries
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(s, l)| Some((s.parse().ok()?, l.parse().ok()?)))
        .collect();
    let base = rows.iter().find(|(s, _)| *s == 0)?.1;
    let (step, best) = rows
        .iter()
        .filter(|(s, _)| *s > 0)
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((base, *best, *step))
}

/// The adapter of the voice kept at `path`, a folder of [`run`]'s or a file.
pub fn adapter(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join(ADAPTER)
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn a_voice_is_asked_for_in_words() {
        let ask = Teach::of(&args("base --steps 40 a.jsonl models/kept --seed 7")).unwrap();
        assert_eq!((ask.steps, ask.seed), (Some(40), 7));
        assert_eq!(ask.rate, RATE as f32);
        assert_eq!(ask.part().unwrap(), Path::new("models/kept.part"));
        for wrong in [
            "base a.jsonl",
            "base a.jsonl kept --steps",
            "base a.jsonl kept --steps many",
            "base a.jsonl kept --speed 2",
            "base a.jsonl kept --say words.txt",
            "base a.jsonl kept --every 200",
            "base a.jsonl kept --say words.txt --every 0",
            "base a.jsonl kept --tone calm",
            "base a.jsonl kept --for 0",
        ] {
            assert!(Teach::of(&args(wrong)).is_err(), "{wrong}");
        }
        assert_eq!(ask.hear, None);
        let ask = Teach::of(&args("base a.jsonl kept --say words.txt --every 200")).unwrap();
        let hear = ask.hear.unwrap();
        assert_eq!((hear.words, hear.every), ("words.txt".into(), 200));
        let ask = Teach::of(&args(
            "base a.jsonl kept --held h.jsonl --rank 16 --batch 6 --rest 0.5 --for 3",
        ))
        .unwrap();
        assert_eq!((ask.rank, ask.batch, ask.check), (16, 6, 25));
        assert_eq!((ask.rest, ask.minutes), (0.5, Some(3.)));
        assert_eq!(ask.held, Some("h.jsonl".into()));
        assert_eq!(lowest("0\t0.9\n25\t0.7\n50\t0.8\n"), Some((0.9, 0.7, 25)));
        assert_eq!(lowest(""), None);
        assert!(point_dir(200) < point_dir(1_000), "they sort");
        assert_eq!([clock(8.6), clock(125.)], ["9 s", "2 min 05 s"]);
    }

    #[test]
    fn what_was_learnt_tells_its_terms_and_how_it_was_made() {
        let ask = Teach::of(&args("base a.jsonl models/kept --held h.jsonl")).unwrap();
        let told = readme(&Told {
            ask: &ask,
            on: "cpu",
            steps: 120,
            rows: 3,
            clips: 2,
            left_out: &["b.wav is silent".into()],
            probes: (0.5, 0.25),
            held: Some((0.75, 0.625, 50)),
            bytes: b"adapter",
        });
        for part in [
            "# kept\n",
            "CC-BY-NC-4.0",
            "| 2 of 3 |",
            "1. b.wav is silent",
            "120, 4, 0.0001, 42",
            "0.7500, 0.6250 after step 50",
            "0.5000, 0.2500",
            "'models/kept' --steps 120 --rate 0.0001 --seed 42 --rank 32 --batch 4 --held 'h.jsonl'",
        ] {
            assert!(told.contains(part), "{part} is not in {told}");
        }
    }
}
