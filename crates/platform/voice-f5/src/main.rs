//! Standalone offline runner. The host owns file paths and device selection.
use anyhow::{Result, bail, ensure};
use burn::tensor::backend::Backend;
use std::{fs, path::Path, time::Instant};
use voice_f5::{Model, audio};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        #[cfg(feature = "wgpu")]
        Some("wgpu") => run::<burn::backend::Wgpu>(&args[1..]),
        #[cfg(feature = "cpu")]
        Some("cpu") => run::<burn::backend::NdArray>(&args[1..]),
        #[cfg(feature = "cuda")]
        Some("cuda") => run::<burn::backend::Cuda>(&args[1..]),
        _ => bail!(
            "select a compiled backend (cpu, wgpu or cuda) followed by the bundle and command"
        ),
    }
}
fn floats(path: &str) -> Result<Vec<f32>> {
    let bytes = fs::read(path)?;
    ensure!(bytes.len() % 4 == 0, "invalid f32 byte count");
    Ok(bytes
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
        .collect())
}
fn run<B: Backend>(args: &[String]) -> Result<()> {
    let [dir, cmd, tail @ ..] = args else {
        bail!("expected BUNDLE say REF.wav PROMPT TEXT OUT.wav [STEPS SEED NOISE.f32]")
    };
    let device = B::Device::default();
    if cmd == "vocode" {
        let [mel, out, scale] = tail else {
            bail!("expected vocode MEL.f32 OUT.wav SCALE")
        };
        let scale: f32 = scale.parse()?;
        ensure!(scale > 0. && scale <= 1., "expected linear gain in (0,1]");
        let mut samples = voice_f5::vocode::<B>(Path::new(dir), device, floats(mel)?)?;
        let peak = samples.iter().fold(0.0_f32, |a, s| a.max(s.abs()));
        ensure!(peak * scale < 1., "peak {peak} would clip, reduce the gain");
        for sample in &mut samples {
            *sample *= scale;
        }
        eprintln!(
            "{mel}: peak={peak:.6} scale={scale} frames={}",
            samples.len() / 256
        );
        return audio::write(Path::new(out), &samples);
    }
    let start = Instant::now();
    if cmd == "train" {
        let [manifest, steps, lr, seed, out] = tail else {
            bail!("expected train DATA.jsonl STEPS LR SEED ADAPTER.safetensors")
        };
        let mut model = Model::<burn::backend::Autodiff<B>>::load(Path::new(dir), device)?;
        eprintln!("loaded in {:.2}s", start.elapsed().as_secs_f32());
        return model.train(
            Path::new(manifest),
            steps.parse()?,
            lr.parse()?,
            seed.parse()?,
            Path::new(out),
        );
    }
    let mut model = Model::<B>::load(Path::new(dir), device)?;
    let (cmd, tail) = if cmd == "adapted" {
        let [adapter, tsv @ ..] = tail else {
            bail!("expected adapted ADAPTER.safetensors BATCH.tsv")
        };
        model.load_adapter(Path::new(adapter))?;
        ("batch", tsv)
    } else {
        (cmd.as_str(), tail)
    };
    eprintln!("loaded in {:.2}s", start.elapsed().as_secs_f32());
    match cmd {
        "say" => say(&model, tail),
        "batch" => {
            ensure!(tail.len() == 1, "expected a TSV file of say arguments");
            for row in fs::read_to_string(&tail[0])?.lines() {
                let fields: Vec<_> = row.split('\t').map(String::from).collect();
                say(&model, &fields)?;
            }
            Ok(())
        }
        _ => bail!("expected say, batch, train, adapted or vocode"),
    }
}
fn say<B: Backend>(model: &Model<B>, args: &[String]) -> Result<()> {
    let [reference, prompt, text, out, opts @ ..] = args else {
        bail!("expected REF.wav PROMPT TEXT OUT.wav [STEPS SEED NOISE.f32]")
    };
    ensure!(opts.len() <= 3, "unexpected say arguments");
    let steps = opts.first().map(|x| x.parse()).transpose()?.unwrap_or(32);
    let seed = opts.get(1).map(|x| x.parse()).transpose()?.unwrap_or(0);
    let noise = opts.get(2).map(|s| floats(s)).transpose()?;
    let start = Instant::now();
    let speech = model.synthesize(
        &audio::read(Path::new(reference))?,
        prompt,
        text,
        steps,
        seed,
        noise.as_deref(),
    )?;
    audio::write(Path::new(out), &speech.samples)?;
    let bytes: Vec<u8> = speech.mel.iter().flat_map(|x| x.to_le_bytes()).collect();
    fs::write(Path::new(out).with_extension("mel.f32"), bytes)?;
    eprintln!(
        "{}: {} frames, {:.2}s",
        out,
        speech.mel.len() / 100,
        start.elapsed().as_secs_f32()
    );
    Ok(())
}
