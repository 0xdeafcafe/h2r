//! The same words said by the base and by a voice that was taught, side by
//! side in one folder, to judge the voice by ear (README.md, "Teach a voice
//! and hear it").
use crate::{
    Line, Model, audio,
    measure::{Measure, Tone, scores},
    serve::{STEPS, within_scale},
    teach::{adapter, clock, no_more, options, take},
    train::mark,
};
use anyhow::{Context, Result, bail, ensure};
use burn::tensor::backend::Backend;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

/// The list of what is said, beside the takes.
const LIST: &str = "words.txt";
const RATE: usize = 24_000;

/// What is said, by whom and into which folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    pub base: PathBuf,
    /// The rows a line to copy the voice from is picked from.
    pub lines: PathBuf,
    /// The folder of a voice [`crate::teach`] made, or an adapter.
    pub taught: PathBuf,
    /// A line of text for each take. One that starts with `#` is passed over.
    pub words: PathBuf,
    pub out: PathBuf,
    /// Part of the path of the row to copy, instead of the one picked.
    pub like: Option<String>,
    /// How the line that is picked is said.
    pub tone: Tone,
    pub seed: u64,
}

impl Samples {
    /// `BASE LINES.jsonl TAUGHT WORDS.txt OUT [--like PART] [--tone T] [--seed N]`.
    pub fn of(args: &[String]) -> Result<Self> {
        let (plain, mut given) = options(args)?;
        let [base, lines, taught, words, out] = &plain[..] else {
            bail!(
                "expected samples BASE LINES.jsonl TAUGHT WORDS.txt OUT [--like PART] \
                 [--tone calm|even|tense] [--seed N]"
            )
        };
        let ask = Self {
            base: base.into(),
            lines: lines.into(),
            taught: taught.into(),
            words: words.into(),
            out: out.into(),
            like: take(&mut given, "like")?,
            tone: take(&mut given, "tone")?.unwrap_or(Tone::Even),
            seed: take(&mut given, "seed")?.unwrap_or(0),
        };
        no_more(&given)?;
        Ok(ask)
    }
}

/// A recorded line of the voice.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) path: PathBuf,
    text: String,
    /// Its words are the ones that were written for it, not heard.
    sure: bool,
    ms: usize,
}

/// The recordings that rows of `lines` name.
pub fn paths(lines: &Path) -> Result<Vec<PathBuf>> {
    Ok(rows(lines)?.into_iter().map(|r| r.path).collect())
}

pub(crate) fn rows(lines: &Path) -> Result<Vec<Row>> {
    let dir = lines.parent().unwrap_or(Path::new("."));
    let mut out = Vec::new();
    for line in fs::read_to_string(lines)
        .with_context(|| format!("the lines, {}", lines.display()))?
        .lines()
    {
        let row: Value = serde_json::from_str(line)?;
        let text = row["text"].as_str().unwrap_or("").trim();
        let Some(path) = row["path"].as_str().filter(|_| !text.is_empty()) else {
            continue;
        };
        let path = dir.join(path);
        let ms = match row["duration_ms"].as_u64() {
            Some(ms) => ms as usize,
            None => audio::read(&path)?.len() * 1000 / RATE,
        };
        out.push(Row {
            path,
            text: text.to_owned(),
            sure: row["text_from"] == "subtitle",
            ms,
        });
    }
    Ok(out)
}

/// The row to copy: the one named, else the one that scores best for `tone`
/// ([`scores`]), else one that is only of a good length.
pub(crate) fn pick<'a>(rows: &'a [Row], like: Option<&str>, tone: Tone) -> Result<&'a Row> {
    if let Some(part) = like {
        return rows
            .iter()
            .find(|r| r.path.to_string_lossy().contains(part))
            .with_context(|| format!("no line's path has {part} in it"));
    }
    match best_first(rows, tone)?.first() {
        Some(&(row, _, Ok(_))) => Ok(row),
        _ => by_length(rows),
    }
}

type Scored<'a> = (&'a Row, Measure, Result<f32, &'static str>);

/// Every row with its numbers and its score, the best first.
fn best_first(rows: &[Row], tone: Tone) -> Result<Vec<Scored<'_>>> {
    let heard = rows
        .iter()
        .map(|r| Ok((Measure::of(&audio::read(&r.path)?), r.sure)))
        .collect::<Result<Vec<_>>>()?;
    let mut all: Vec<Scored<'_>> = rows
        .iter()
        .zip(&heard)
        .zip(scores(&heard, tone))
        .map(|((row, (m, _)), score)| (row, *m, score))
        .collect();
    all.sort_by(|a, b| {
        let of = |s: &Scored<'_>| s.2.unwrap_or(-1.);
        of(b).total_cmp(&of(a))
    });
    Ok(all)
}

/// `LINES.jsonl [--tone calm|even|tense]`: every line with its numbers and
/// how good it is to copy, the best first.
pub fn lines(args: &[String], say: &mut dyn FnMut(&str)) -> Result<()> {
    let (plain, mut given) = options(args)?;
    let [lines] = &plain[..] else {
        bail!("expected lines LINES.jsonl [--tone calm|even|tense]")
    };
    let tone = take(&mut given, "tone")?.unwrap_or(Tone::Even);
    no_more(&given)?;
    say("score\tseconds\tunder 300 Hz\tpitch\tfull scale\tname\twords");
    for (row, m, score) in best_first(&rows(Path::new(lines))?, tone)? {
        let score = score.map_or_else(str::to_owned, |s| format!("{s:.3}"));
        say(&format!(
            "{score}\t{:.1}\t{:.1} dB\t{:.0} Hz\t{:.2} per mille\t{}\t{}",
            m.ms as f32 / 1000.,
            m.low,
            m.pitch,
            m.full * 1000.,
            row.path.file_stem().unwrap_or_default().to_string_lossy(),
            row.text
        ));
    }
    Ok(())
}

/// One of 3 to 10 s nearest 7 s, with words that are sure before any other,
/// else the longest up to 12 s.
fn by_length(rows: &[Row]) -> Result<&Row> {
    rows.iter()
        .filter(|r| (3_000..=10_000).contains(&r.ms))
        .min_by_key(|r| (!r.sure, r.ms.abs_diff(7_000), &r.path))
        .or_else(|| rows.iter().filter(|r| r.ms <= 12_000).max_by_key(|r| r.ms))
        .context("no line is short enough to copy the voice from")
}

pub(crate) fn words(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// The list of what is said. It is the same for the same request, which is
/// how a folder is known to be this one's.
fn list(words: &[&str], copied: &Row, taught: &Path, weights: &[u8], seed: u64) -> String {
    let mut out = format!(
        "NN-untrained.wav is the base, which only copies one line. NN-trained.wav copies the \
         same line after it was taught.\nStraight from the model: not trimmed, not levelled and \
         not cleaned. A take that went past full scale is quieter as a whole.\nMade with \
         CC-BY-NC-4.0 weights: not for commercial use.\n\nCopied line: {}\nTaught: {}, mark \
         {:016x}\n{STEPS} steps, seed {seed}\n\n",
        copied.path.display(),
        taught.display(),
        mark(weights),
    );
    for (i, w) in words.iter().enumerate() {
        out.push_str(&format!("{:02}  {w}\n", i + 1));
    }
    out
}

/// Says `text` as `copied` is said, into `file`, whole or not at all. The
/// answer tells how long it is and how long it took.
pub(crate) fn take_of<B: Backend>(
    model: &Model<B>,
    reference: &[f32],
    copied: &Row,
    text: &str,
    seed: u64,
    file: &Path,
) -> Result<String> {
    let start = Instant::now();
    let line = Line {
        prompt: &copied.text,
        text,
        steps: STEPS,
        seed,
        speed: 1.,
        initial: None,
    };
    let mut samples = model.synthesize(reference, &line)?.samples;
    let peak = samples.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
    within_scale(&mut samples);
    let part = file.with_extension("part");
    audio::write(&part, &samples)?;
    fs::rename(&part, file)?;
    let loud = if peak >= 1. {
        format!("  {:.1} dB past full scale", 20. * peak.log10())
    } else {
        String::new()
    };
    Ok(format!(
        "{:.1} s of speech in {}{loud}",
        samples.len() as f32 / RATE as f32,
        clock(start.elapsed().as_secs_f32())
    ))
}

/// Says every line twice, passing over the takes that are there already.
/// `say` is told how far it is, a line at a time.
pub fn run<B: Backend>(
    ask: &Samples,
    device: B::Device,
    on: &str,
    say: &mut dyn FnMut(&str),
) -> Result<()> {
    let text = fs::read_to_string(&ask.words)
        .with_context(|| format!("the words, {}", ask.words.display()))?;
    let words = words(&text);
    ensure!(!words.is_empty(), "{} has no words", ask.words.display());
    let rows = rows(&ask.lines)?;
    let copied = pick(&rows, ask.like.as_deref(), ask.tone)?;
    let taught = adapter(&ask.taught);
    let weights =
        fs::read(&taught).with_context(|| format!("what was learnt, {}", taught.display()))?;
    let told = list(&words, copied, &taught, &weights, ask.seed);
    fs::create_dir_all(&ask.out).with_context(|| format!("the folder {}", ask.out.display()))?;
    let listed = ask.out.join(LIST);
    match fs::read_to_string(&listed) {
        Ok(before) => ensure!(
            before == told,
            "{} holds the takes of another request: name another folder",
            ask.out.display()
        ),
        Err(_) => fs::write(&listed, &told)?,
    }
    let takes: Vec<_> = ["untrained", "trained"]
        .into_iter()
        .flat_map(|who| (0..words.len()).map(move |i| (who, i)))
        .map(|(who, i)| {
            let file = ask.out.join(format!("{:02}-{who}.wav", i + 1));
            (who, i, file)
        })
        .collect();
    if takes.iter().all(|(_, _, f)| f.is_file()) {
        say(&format!("Already done: {}", ask.out.display()));
        return Ok(());
    }
    let reference = audio::read(&copied.path)?;
    say(&format!("Loading the base on {on}"));
    let mut model = Model::<B>::load(&ask.base, device)?;
    for w in &words {
        model.vocab.encode(w).with_context(|| format!("{w:?}"))?;
    }
    let mut now = "untrained";
    for (n, (who, i, file)) in takes.iter().enumerate() {
        let head = format!("{} of {}  {:02}-{who}.wav", n + 1, takes.len(), i + 1);
        if file.is_file() {
            say(&format!("{head}  is there"));
            continue;
        }
        if *who != now {
            model.load_adapter(&taught)?;
            now = *who;
        }
        let took = take_of(&model, &reference, copied, words[*i], ask.seed, file)?;
        say(&format!("{head}  {took}"));
    }
    say(&format!("Done: {}", ask.out.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str, ms: usize, sure: bool) -> Row {
        Row {
            path: path.into(),
            text: "Wait here.".into(),
            sure,
            ms,
        }
    }

    #[test]
    fn the_line_to_copy_is_a_middling_one_with_sure_words() {
        let rows = [
            row("a.wav", 7_000, false),
            row("b.wav", 4_000, true),
            row("c.wav", 6_000, true),
            row("d.wav", 14_000, true),
        ];
        assert_eq!(by_length(&rows).unwrap(), &rows[2]);
        assert_eq!(pick(&rows, Some("b.w"), Tone::Calm).unwrap(), &rows[1]);
        assert!(pick(&rows, Some("e.wav"), Tone::Calm).is_err());
        assert_eq!(by_length(&rows[..1]).unwrap(), &rows[0]);
        assert!(by_length(&rows[3..]).is_err());
    }

    #[test]
    fn a_folder_of_takes_is_known_by_its_list() {
        let said = words("# Short\nHold on.\n\n  Which one?  \n");
        assert_eq!(said, ["Hold on.", "Which one?"]);
        let from = row("a.wav", 7_000, true);
        let one = list(&said, &from, Path::new("kept"), b"one", 0);
        assert!(one.contains("\n01  Hold on.\n02  Which one?\n"), "{one}");
        assert_eq!(one, list(&said, &from, Path::new("kept"), b"one", 0));
        assert_ne!(one, list(&said, &from, Path::new("kept"), b"two", 0));
        assert_ne!(one, list(&said, &from, Path::new("kept"), b"one", 1));
    }

    #[test]
    fn samples_are_asked_for_in_words() {
        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let ask = Samples::of(&args("base a.jsonl kept words.txt out --like c07")).unwrap();
        assert_eq!((ask.like.as_deref(), ask.seed), (Some("c07"), 0));
        let calm = Samples::of(&args("base a.jsonl kept words.txt out --tone calm")).unwrap();
        assert_eq!((ask.tone, calm.tone), (Tone::Even, Tone::Calm));
        assert!(Samples::of(&args("base a.jsonl kept words.txt out --tone sad")).is_err());
        assert!(Samples::of(&args("base a.jsonl kept words.txt")).is_err());
    }
}
