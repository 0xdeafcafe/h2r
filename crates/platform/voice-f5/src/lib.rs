//! Native F5-TTS v1 Base for English voice prompts, with the Vocos decoder.
//! The bundle is supplied by the caller. Nothing is fetched at runtime.
pub mod alike;
pub mod audio;
pub mod differ;
mod dit;
mod layers;
pub mod measure;
mod noise;
pub mod samples;
pub mod serve;
pub mod teach;
pub mod train;
mod vocos;

use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, backend::Backend};
use dit::{Dit, Rope};
use layers::Weights;
use safetensors::SafeTensors;
use std::{collections::HashMap, fs, ops::Range, path::Path};
use vocos::Vocos;

/// Re-decode saved frame-major mels directly through Vocos. This returns
/// floating-point audio before prompt gain compensation or PCM quantization.
pub fn vocode<B: Backend>(dir: &Path, device: B::Device, mel: Vec<f32>) -> Result<Vec<f32>> {
    ensure!(
        (100..=307200).contains(&mel.len())
            && mel.len().is_multiple_of(100)
            && mel.iter().all(|v| v.is_finite()),
        "expected 1..3072 finite frames of 100 bins"
    );
    let bytes = fs::read(dir.join("vocos.safetensors"))?;
    let vocos = Vocos::load(&Weights::<B> {
        file: SafeTensors::deserialize(&bytes)?,
        device: &device,
    })?;
    let n = mel.len() / 100;
    vocos.decode(Tensor::from_data(
        TensorData::new(mel, [1, n, 100]),
        &device,
    ))
}

struct Vocab(HashMap<char, i32>);
impl Vocab {
    fn parse(s: &str) -> Self {
        Self(
            s.trim_start_matches('\u{feff}')
                .lines()
                .enumerate()
                .filter_map(|(i, s)| {
                    let mut cs = s.chars();
                    let ch = cs.next()?;
                    cs.next().is_none().then_some((ch, i as i32))
                })
                .collect(),
        )
    }
    fn encode(&self, s: &str) -> Result<Vec<i32>> {
        spaced(s)
            .chars()
            .map(|c| {
                let c = match c {
                    '‘' | '’' => '\'',
                    '“' | '”' => '"',
                    ';' => ',',
                    _ => c,
                };
                self.0
                    .get(&c)
                    .copied()
                    .with_context(|| format!("no way to say {c:?}: write it in letters"))
            })
            .collect()
    }
}

/// The spaces the base was taught with. Its text went through a word
/// splitter (`convert_char_to_pinyin` of F5-TTS 1.0.0, over jieba) that puts
/// one before every piece of two characters or more that does not follow a
/// space, a colon or a quote: `Slip- space`, `wait ...`.
fn spaced(text: &str) -> String {
    #[derive(PartialEq, Clone, Copy)]
    enum Kind {
        Letters,
        Marks,
        Alone,
    }
    let kind = |c: char| match c {
        'a'..='z' | 'A'..='Z' | '0'..='9' => Kind::Letters,
        '+' | '#' | '&' | '.' | '_' | '%' | '-' => Kind::Marks,
        _ => Kind::Alone,
    };
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let one = kind(first);
        let mut end = match one {
            Kind::Alone => first.len_utf8(),
            _ => rest.find(|c| kind(c) != one).unwrap_or(rest.len()),
        };
        if one == Kind::Letters {
            // A number keeps its decimals and its per cent sign.
            let digits = rest[end..].strip_prefix('.').map_or(0, |d| {
                d.find(|c: char| !c.is_ascii_digit()).unwrap_or(d.len())
            });
            if digits > 0 {
                end += 1 + digits;
            }
            if rest[end..].starts_with('%') {
                end += 1;
            }
        }
        let piece = &rest[..end];
        let open = out.chars().last().is_some_and(|c| !" :'\"‘’“”".contains(c));
        if one != Kind::Alone && piece.len() > 1 && open {
            out.push(' ');
        }
        out.push_str(piece);
        rest = &rest[end..];
    }
    out
}

pub struct Model<B: Backend> {
    dit: Dit<B>,
    vocos: Vocos<B>,
    vocab: Vocab,
    device: B::Device,
}

/// A line to say after the reference.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    /// The words of the reference, as they are said in it.
    pub prompt: &'a str,
    pub text: &'a str,
    /// Euler steps, 1 to 128.
    pub steps: usize,
    pub seed: u64,
    /// How fast it is said: 1 is the pace of the reference.
    pub speed: f32,
    /// The noise it starts from instead of the seed's.
    pub initial: Option<&'a [f32]>,
}

/// Output before and after Vocos. The flat mel array has 100 values per frame.
pub struct Speech {
    pub mel: Vec<f32>,
    pub samples: Vec<f32>,
}

fn reference_text(text: &str) -> String {
    // F5's `preprocess_ref_audio_text` ends it with ". " and
    // `infer_batch_process` puts one more space after that.
    let mut s = text.trim_end().to_string();
    if !s.ends_with('.') {
        s.push('.')
    }
    s.push_str("  ");
    s
}

fn schedule(steps: usize) -> Vec<f32> {
    // F5's `get_epss_timesteps`: short schedules take uneven steps.
    let grid: &[u32] = match steps {
        5 => &[0, 2, 4, 8, 16, 32],
        6 => &[0, 2, 4, 6, 8, 16, 32],
        7 => &[0, 2, 4, 6, 8, 16, 24, 32],
        10 => &[0, 2, 4, 6, 8, 12, 16, 20, 24, 28, 32],
        12 => &[0, 2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32],
        16 => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 20, 24, 28, 32],
        _ => &[],
    };
    (0..=steps)
        .map(|i| {
            let t = if grid.is_empty() {
                i as f32 / steps as f32
            } else {
                grid[i] as f32 / 32.
            };
            t - ((f32::from_bits(0x40490fda) * 0.5 * t).cos() - 1. + t)
        })
        .collect()
}

fn level(input: &[f32]) -> Result<(Vec<f32>, f32)> {
    let rms = (input.iter().map(|x| x * x).sum::<f32>() / input.len() as f32).sqrt();
    ensure!(rms.is_finite() && rms > 1e-6, "silent or invalid reference");
    let gain = (0.1 / rms).max(1.);
    Ok((input.iter().map(|x| x * gain).collect(), gain))
}

impl<B: Backend> Model<B> {
    pub fn load(dir: &Path, device: B::Device) -> Result<Self> {
        let vocab = Vocab::parse(&fs::read_to_string(dir.join("vocab.txt"))?);
        ensure!(
            vocab.0.get(&' ') == Some(&0) && vocab.0.values().all(|i| *i < 2545),
            "expected v1 Base vocabulary"
        );
        let read = |name: &str| fs::read(dir.join(name)).with_context(|| format!("loading {name}"));
        let bytes = read("model.safetensors")?;
        let dit = Dit::load(&Weights {
            file: SafeTensors::deserialize(&bytes)?,
            device: &device,
        })?;
        drop(bytes);
        let bytes = read("vocos.safetensors")?;
        let vocos = Vocos::load(&Weights {
            file: SafeTensors::deserialize(&bytes)?,
            device: &device,
        })?;
        Ok(Self {
            dit,
            vocos,
            vocab,
            device,
        })
    }
    pub fn synthesize(&self, reference: &[f32], line: &Line<'_>) -> Result<Speech> {
        let Line {
            prompt,
            text,
            steps,
            seed,
            speed: pace,
            initial,
        } = *line;
        ensure!(
            (0.25..=4.).contains(&pace),
            "expected a speed of 0.25 to 4, got {pace}"
        );
        ensure!(
            (1..=128).contains(&steps) && !text.trim().is_empty() && !prompt.trim().is_empty(),
            "expected text, prompt and 1..128 steps"
        );
        ensure!(
            (512..=24_000 * 20).contains(&reference.len()),
            "invalid reference duration"
        );
        let reference = &audio::edges(reference)[..];
        ensure!(reference.len() >= 512, "the line it copies is silent");
        let prompt = reference_text(prompt);
        let mut ids = self
            .vocab
            .encode(&prompt)
            .context("the words of the line it copies")?;
        ids.extend(self.vocab.encode(text).context("the words to say")?);
        let (input, gain) = level(reference)?;
        let raw = reference.len() / 256;
        let cond_len = raw + 1;
        let own = if text.len() < 10 { 0.3 } else { 1. };
        let speed = own * pace;
        let n = (raw + (raw as f32 / prompt.len() as f32 * text.len() as f32 / speed) as usize)
            .max(cond_len + 1)
            .max(ids.len() + 1);
        ensure!(n <= 3072, "sequence too long ({n} frames)");
        let mut m = audio::mel(&input);
        m.resize(n * 100, 0.);
        let cond = self.frames(m);
        let x = self.flow(cond.clone(), &ids, steps, seed, initial)?;
        // F5 puts the reference's frames back, then cuts at floor(samples/hop).
        let out = Tensor::cat(
            vec![cond.narrow(1, raw, 1), x.narrow(1, cond_len, n - cond_len)],
            1,
        );
        self.heard(out, gain)
    }

    /// A line with the part between two times said again, as F5's
    /// `speech_edit.py` does it: the rest of the line is what it copies, the
    /// words are those of the whole line, and the length stays.
    pub fn fill(&self, line: &[f32], words: &str, hole: Range<f32>, seed: u64) -> Result<Speech> {
        ensure!(
            (512..=24_000 * 30).contains(&line.len()) && !words.trim().is_empty(),
            "expected a line of up to 30 s and its words"
        );
        let (input, gain) = level(line)?;
        let mut m = audio::mel(&input);
        let n = m.len() / 100;
        let at = |s: f32| ((s * 24_000. / 256.).round() as usize).min(n);
        let (from, to) = (at(hole.start), at(hole.end));
        ensure!(from < to, "nothing to fill between {hole:?} s");
        m[from * 100..to * 100].fill(0.);
        let ids = self.vocab.encode(words.trim())?;
        ensure!(ids.len() < n, "more words than frames");
        let cond = self.frames(m);
        let x = self.flow(cond.clone(), &ids, 32, seed, None)?;
        let mut parts = vec![x.narrow(1, from, to - from)];
        if from > 0 {
            parts.insert(0, cond.clone().narrow(1, 0, from));
        }
        if to < n {
            parts.push(cond.narrow(1, to, n - to));
        }
        self.heard(Tensor::cat(parts, 1), gain)
    }

    /// Sound to a mel and back through Vocos, as a reference is given to the
    /// network: what is lost here no teaching brings back.
    pub fn again(&self, line: &[f32]) -> Result<Speech> {
        let (input, gain) = level(line)?;
        self.heard(self.frames(audio::mel(&input)), gain)
    }

    fn frames(&self, mel: Vec<f32>) -> Tensor<B, 3> {
        let n = mel.len() / 100;
        Tensor::from_data(TensorData::new(mel, [1, n, 100]), &self.device)
    }

    /// From noise to a mel, along `cond` and the words, with a guidance of 2.
    fn flow(
        &self,
        cond: Tensor<B, 3>,
        ids: &[i32],
        steps: usize,
        seed: u64,
        initial: Option<&[f32]>,
    ) -> Result<Tensor<B, 3>> {
        let n = cond.dims()[1];
        let text = Tensor::cat(
            vec![
                self.dit.text_features(ids, n, false),
                self.dit.text_features(ids, n, true),
            ],
            0,
        );
        let padded = Tensor::cat(vec![cond.clone(), cond.zeros_like()], 0);
        let rope = Rope::new(n, &self.device);
        let mut x = if let Some(start) = initial {
            ensure!(start.len() == n * 100, "expected {} noise values", n * 100);
            self.frames(start.to_vec())
        } else {
            self.frames(noise::normal(seed, n * 100))
        };
        for ts in schedule(steps).windows(2) {
            let v = self.dit.forward(
                Tensor::cat(vec![x.clone(), x.clone()], 0),
                padded.clone(),
                text.clone(),
                ts[0],
                &rope,
            );
            let pred = v.clone().narrow(0, 0, 1);
            let velocity = pred.clone() + (pred - v.narrow(0, 1, 1)) * 2.;
            x = x + velocity * (ts[1] - ts[0]);
        }
        Ok(x)
    }

    /// A mel as it sounds, with the gain its reference was given taken off.
    fn heard(&self, out: Tensor<B, 3>, gain: f32) -> Result<Speech> {
        let mel = out
            .clone()
            .into_data()
            .convert::<f32>()
            .into_vec::<f32>()
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        ensure!(mel.iter().all(|v| v.is_finite()), "non-finite output mel");
        let mut samples = self.vocos.decode(out)?;
        for x in &mut samples {
            *x /= gain
        }
        Ok(Speech { mel, samples })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_and_spacing() {
        let v = Vocab::parse(" \r\nA\r\nba\r\n'\r\n");
        assert_eq!(v.encode("A’ ").unwrap(), vec![1, 3, 0]);
        assert!(v.encode("Z").is_err());
        assert_eq!(reference_text("Hello."), "Hello.  ");
    }
    #[test]
    fn text_is_spaced_as_the_base_was_taught() {
        for (from, to) in [
            ("Hold on, Chief.", "Hold on, Chief."),
            ("Slip-space ruptures", "Slip- space ruptures"),
            ("for us both...", "for us both ..."),
            ("I'll wait. A bit", "I'll wait. A bit"),
            ("It’s 3.5% of (them)", "It’s 3.5% of ( them)"),
            ("say \"now\"", "say \"now\""),
        ] {
            assert_eq!(spaced(from), to);
        }
    }
    #[test]
    fn time_grid() {
        let t = schedule(32);
        assert_eq!(t.len(), 33);
        assert!((t[1] - 0.0012045503).abs() < 1e-7);
        assert!(t.windows(2).all(|w| w[1] > w[0]));
    }
}
