//! The program (README.md): `weights` makes the file, `say` converts lines,
//! `bands` tells how bright a sound is. The rest is for a taught voice
//! ([`voice_as::act`]).
use std::{fs, path::Path, time::Instant};

use ::audio::resample::resample_clean;
use anyhow::{Context, Result, bail, ensure};
use burn::tensor::backend::Backend;
use voice_as::{
    Rows, Voice,
    act::{self, Actor, Ask, Ears},
    audio, average, bundle, clear, measure,
};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("weights") => {
            let [wavlm, hifigan, out] = &args[1..] else {
                bail!("expected weights WavLM-Large.pt prematch_g_02500000.pt OUT.safetensors")
            };
            let count = bundle::make(wavlm.as_ref(), hifigan.as_ref(), out.as_ref())?;
            println!("{count} tensors in {out}");
            Ok(())
        }
        Some("act-weights") => {
            let [content, pitch, voice, against, out] = &args[1..] else {
                bail!("expected act-weights hubert_base.pt rmvpe.pt f0G32k.pth f0D32k.pth FOLDER")
            };
            let out = Path::new(out);
            let ears = bundle::ears(
                content.as_ref(),
                pitch.as_ref(),
                &out.join("ears.safetensors"),
            )?;
            let base = bundle::base(
                voice.as_ref(),
                against.as_ref(),
                &out.join("base.safetensors"),
            )?;
            println!("{ears} tensors to listen with, {base} to teach from");
            Ok(())
        }
        Some("bands") => {
            for path in &args[1..] {
                let got = measure::bands(&audio::read_at(path.as_ref(), measure::RATE)?);
                let row: Vec<String> = got.iter().map(|x| format!("{x:.1}")).collect();
                println!("{}\t{path}", row.join("\t"));
            }
            Ok(())
        }
        #[cfg(all(feature = "cpu", feature = "wgpu"))]
        Some("probe") if args.last().is_some_and(|a| a == "cpu") => {
            on::<burn::backend::NdArray>("probe", &args[1..args.len() - 1])
        }
        Some(what @ ("say" | "act" | "again" | "check" | "lesson" | "teach" | "probe")) => {
            #[cfg(feature = "wgpu")]
            return on::<burn::backend::Wgpu>(what, &args[1..]);
            #[cfg(all(feature = "cpu", not(feature = "wgpu")))]
            return on::<burn::backend::NdArray>(what, &args[1..]);
            #[cfg(not(any(feature = "cpu", feature = "wgpu")))]
            bail!("this was built for no device")
        }
        _ => bail!("expected weights, say, bands, act-weights, lesson, teach, act, again or check"),
    }
}

/// What needs a device.
#[cfg(any(feature = "cpu", feature = "wgpu"))]
fn on<B: Backend>(what: &str, args: &[String]) -> Result<()> {
    let device = B::Device::default();
    let began = Instant::now();
    match (what, args) {
        ("say", _) => return say::<B>(args),
        ("act", [ears, voice, jobs]) => return act::<B>(ears, voice, jobs),
        ("again", [ears, voice, line, out]) => {
            let ears = Ears::<B>::load(ears.as_ref(), device)?;
            let line = audio::read_at(line.as_ref(), act::RATE)?;
            audio::write_at(
                out.as_ref(),
                &act::again(&ears, voice.as_ref(), &line)?,
                act::RATE,
            )?;
        }
        // The publisher's own numbers for a sound: .npy of 32 bits.
        ("check", [ears, line, known]) => {
            let ears = Ears::<B>::load(ears.as_ref(), device)?;
            let got = ears.hear(&audio::read(line.as_ref())?)?;
            let bytes = fs::read(known)?;
            let head = 10 + usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
            let want: Vec<f32> = bytes[head..]
                .chunks_exact(4)
                .map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
                .collect();
            println!("{} values, {} known", got.said.len(), want.len());
            let pairs = || got.said.iter().zip(&want);
            let off = pairs().map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
            let dot: f64 = pairs().map(|(a, b)| f64::from(a * b)).sum();
            let long =
                |x: &mut dyn Iterator<Item = &f32>| x.map(|x| f64::from(x * x)).sum::<f64>().sqrt();
            let alike = dot / (long(&mut got.said.iter()) * long(&mut want.iter()));
            println!(
                "furthest off {off:.4}, alike {alike:.6}, pitch {:?}",
                act::middle(&got.hz)
            );
        }
        ("lesson", [ears, lines, out]) => {
            let ears = Ears::<B>::load(ears.as_ref(), device)?;
            let rows = fs::read_to_string(lines)?;
            let paths = rows.lines().map(|row| {
                let row: serde_json::Value = serde_json::from_str(row)?;
                Ok(row["path"].as_str().context("a line with no path")?.into())
            });
            let paths = paths.collect::<Result<Vec<_>>>()?;
            let long = act::teach::lesson(&ears, &paths, out.as_ref())?;
            println!("{} lines, {long:.1} minutes", paths.len());
        }
        // What is wrong with teaching: BASE LESSON FRAMES slopes LOSS [PART OF A NAME], or
        // BASE LESSON FRAMES overfit LOSSES STEPS RATE. A last word of cpu
        // does it there.
        ("probe", [base, lesson, most, how @ ..]) => {
            use act::teach::probe;
            type Slopes<B> = burn::backend::Autodiff<B>;
            let (base, lesson, most) = (base.as_ref(), lesson.as_ref(), most.parse()?);
            let mut on = |row: String| println!("{row}");
            match how {
                [what, loss, only @ ..] if what == "slopes" => {
                    let only = only.first().map_or("", String::as_str);
                    probe::slopes::<Slopes<B>>(base, lesson, most, loss, only, &device, &mut on)?;
                }
                [what, losses, steps, rate] if what == "overfit" => {
                    let losses: Vec<&str> = losses.split(',').collect();
                    let (steps, rate) = (steps.parse()?, rate.parse()?);
                    probe::overfit::<Slopes<B>>(
                        base, lesson, most, &losses, steps, rate, &device, &mut on,
                    )?;
                }
                _ => bail!("expected slopes LOSS, or overfit LOSSES STEPS RATE"),
            }
        }
        ("teach", [base, lesson, held, out, steps, rest @ ..]) => {
            let minutes: Option<f32> = rest.first().map(|m| m.parse()).transpose()?;
            let plan = act::teach::Plan {
                base: base.as_ref(),
                lesson: lesson.as_ref(),
                held: held.as_ref(),
                patience: 3,
                out: out.as_ref(),
                steps: steps.parse()?,
                keep: 250,
                until: minutes.map(|m| began + std::time::Duration::from_secs_f32(m * 60.)),
                rest: rest.get(1).map_or(Ok(0.), |r| r.parse())?,
                seed: 1,
            };
            println!("step\tseconds\t{}", act::teach::LOSSES.join("\t"));
            let mut sums = [0.0_f32; 6];
            let mut count = 0.;
            let last =
                act::teach::teach::<burn::backend::Autodiff<B>>(&plan, &device, &mut |told| {
                    count += 1.;
                    sums[0] += told.took.as_secs_f32();
                    (0..5).for_each(|i| sums[i + 1] += told.losses[i]);
                    if told.step.is_multiple_of(25) || told.step < 6 {
                        let row: Vec<String> =
                            sums.iter().map(|x| format!("{:.3}", x / count)).collect();
                        println!("{}\t{}", told.step, row.join("\t"));
                        (sums, count) = ([0.; 6], 0.);
                    }
                    told.losses.iter().all(|x| x.is_finite())
                })?;
            println!("kept at step {last}");
        }
        _ => bail!("{what} was given other files than it takes (README.md)"),
    }
    println!("done in {:.1} s", began.elapsed().as_secs_f32());
    Ok(())
}

/// Rows of LINE.wav OUT.wav SHIFT HERS: semitones or auto, and 0 to 1.
#[cfg(any(feature = "cpu", feature = "wgpu"))]
fn act<B: Backend>(ears: &str, voice: &str, jobs: &str) -> Result<()> {
    let jobs = fs::read_to_string(jobs).with_context(|| format!("reading {jobs}"))?;
    let actor = Actor::<B>::load(ears.as_ref(), voice.as_ref(), B::Device::default())?;
    for row in jobs.lines() {
        let [line, out, shift, hers] = row.split('\t').collect::<Vec<_>>()[..] else {
            bail!("expected rows of LINE.wav OUT.wav SHIFT HERS, with tabs")
        };
        let ask = Ask {
            shift: if shift == "auto" {
                None
            } else {
                Some(shift.parse()?)
            },
            hers: hers.parse()?,
            seed: 0,
        };
        let began = Instant::now();
        let line = audio::read(line.as_ref())?;
        let made = actor.say(&line, &ask, &mut |_| true)?.context("stopped")?;
        audio::write_at(out.as_ref(), &made, act::RATE)?;
        println!(
            "{out}: {:.1} s of sound in {:.1} s",
            made.len() as f32 / act::RATE as f32,
            began.elapsed().as_secs_f32()
        );
    }
    Ok(())
}

/// One line to make.
struct Job<'a> {
    line: &'a str,
    out: &'a str,
    /// Moments averaged, or 0 to say the line's own again.
    near: usize,
    /// Bring it to 32 kHz with the sound of the moments it was made from.
    clear: bool,
}

#[cfg(any(feature = "cpu", feature = "wgpu"))]
fn say<B: Backend>(args: &[String]) -> Result<()> {
    let [weights, lines, jobs] = args else {
        bail!("expected say WEIGHTS.safetensors LINES.jsonl JOBS.tsv")
    };
    let jobs = fs::read_to_string(jobs).with_context(|| format!("reading {jobs}"))?;
    let jobs: Vec<Job> = jobs
        .lines()
        .map(|row| match row.split('\t').collect::<Vec<_>>()[..] {
            [line, out, near, ref how @ ..] if how.is_empty() || how == ["clear"] => Ok(Job {
                line,
                out,
                near: near.parse()?,
                clear: !how.is_empty(),
            }),
            _ => bail!("expected rows of LINE.wav OUT.wav NEAR [clear], with tabs"),
        })
        .collect::<Result<_>>()?;
    let start = Instant::now();
    let voice = Voice::<B>::load(weights.as_ref(), B::Device::default())?;
    println!("loaded in {:.1} s", start.elapsed().as_secs_f32());
    let mut known: Vec<(std::path::PathBuf, Rows)> = Vec::new();
    if jobs.iter().any(|j| j.near > 0) {
        let start = Instant::now();
        for row in fs::read_to_string(lines)?.lines() {
            let row: serde_json::Value = serde_json::from_str(row)?;
            let path = Path::new(row["path"].as_str().context("a line with no path")?);
            known.push((path.canonicalize()?, voice.hear(&audio::read(path)?)?));
        }
        let rows: usize = known.iter().map(|(_, r)| r.count()).sum();
        println!(
            "{} lines of the voice, {:.1} minutes, heard in {:.1} s",
            known.len(),
            rows as f32 / 3_000.,
            start.elapsed().as_secs_f32()
        );
    }
    for job in jobs {
        let start = Instant::now();
        let line = audio::read(job.line.as_ref())?;
        let mut rows = voice.hear(&line)?;
        let mut from = None;
        if job.near > 0 {
            // A line of the voice itself is made from the others.
            let here = Path::new(job.line).canonicalize()?;
            let others: Vec<_> = known.iter().filter(|(p, _)| *p != here).collect();
            let pool = Rows(others.iter().flat_map(|(_, r)| &r.0).copied().collect());
            let lists = voice.nearest(&rows, &pool, job.near)?;
            rows = average(&pool, &lists);
            from = Some((others, lists));
        }
        let mut out = voice.speak(&rows)?;
        let mut rate = audio::RATE;
        if job.clear {
            let (others, lists) = from.context("clear needs moments to be made from")?;
            let lines = others.iter().map(|(p, r)| {
                Ok(clear::Line {
                    samples: audio::read_at(p, clear::RATE)?,
                    rows: r.count(),
                })
            });
            let lines = lines.collect::<Result<Vec<_>>>()?;
            out = clear::clear(&resample_clean(&out, rate, clear::RATE), &lists, &lines);
            rate = clear::RATE;
        }
        let made = audio::loudness(&out);
        ensure!(made > 0., "{} came out silent", job.line);
        let peak = out.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        // As loud as the line, and never past full scale.
        let gain = (audio::loudness(&line) / made).min(0.99 / peak);
        out.iter_mut().for_each(|x| *x *= gain);
        audio::write_at(job.out.as_ref(), &out, rate)?;
        println!(
            "{}: {:.1} s of sound in {:.1} s",
            job.out,
            out.len() as f32 / rate as f32,
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
