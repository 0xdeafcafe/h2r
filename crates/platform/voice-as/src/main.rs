//! The program (README.md): `weights` makes the file, `say` converts lines.
use std::{fs, path::Path, time::Instant};

use anyhow::{Context, Result, bail, ensure};
use burn::tensor::backend::Backend;
use voice_as::{Rows, Voice, audio, bundle};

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
        Some("say") => {
            #[cfg(feature = "wgpu")]
            return say::<burn::backend::Wgpu>(&args[1..]);
            #[cfg(all(feature = "cpu", not(feature = "wgpu")))]
            return say::<burn::backend::NdArray>(&args[1..]);
            #[cfg(not(any(feature = "cpu", feature = "wgpu")))]
            bail!("this was built for no device")
        }
        _ => bail!("expected weights or say"),
    }
}

/// One line to make.
struct Job<'a> {
    line: &'a str,
    out: &'a str,
    /// Moments averaged, or 0 to say the line's own again.
    near: usize,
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
            [line, out, near] => Ok(Job {
                line,
                out,
                near: near.parse()?,
            }),
            _ => bail!("expected rows of LINE.wav OUT.wav NEAR, with tabs"),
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
        if job.near > 0 {
            // A line of the voice itself is made from the others.
            let here = Path::new(job.line).canonicalize()?;
            let others = known.iter().filter(|(p, _)| *p != here);
            let pool = Rows(others.flat_map(|(_, r)| &r.0).copied().collect());
            rows = voice.swap(&rows, &pool, job.near)?;
        }
        let mut out = voice.speak(&rows)?;
        let made = audio::loudness(&out);
        ensure!(made > 0., "{} came out silent", job.line);
        let peak = out.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
        // As loud as the line, and never past full scale.
        let gain = (audio::loudness(&line) / made).min(0.99 / peak);
        out.iter_mut().for_each(|x| *x *= gain);
        audio::write(job.out.as_ref(), &out)?;
        println!(
            "{}: {:.1} s of sound in {:.1} s",
            job.out,
            out.len() as f32 / audio::RATE as f32,
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
