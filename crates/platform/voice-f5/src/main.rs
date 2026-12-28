//! Standalone offline runner. The host owns file paths and device selection.
use anyhow::{Result, bail, ensure};
use burn::tensor::backend::Backend;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use voice_f5::{Line, Model, audio, samples::Samples, serve, teach::Teach, train};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        #[cfg(feature = "wgpu")]
        Some("wgpu") => run::<burn::backend::Wgpu>(&args[1..]),
        #[cfg(feature = "cpu")]
        Some("cpu") => run::<burn::backend::NdArray>(&args[1..]),
        #[cfg(feature = "cuda")]
        Some("cuda") => run::<burn::backend::Cuda>(&args[1..]),
        Some("serve") => {
            let [dir] = &args[1..] else {
                bail!("expected serve BUNDLE")
            };
            fastest(Job::Serve(dir.into()))
        }
        Some("teach") => fastest(Job::Teach(Teach::of(&args[1..])?)),
        Some("samples") => fastest(Job::Samples(Samples::of(&args[1..])?)),
        _ => bail!(
            "expected teach, samples or serve, or a compiled backend (cpu, wgpu or cuda) followed by the bundle and command"
        ),
    }
}
/// What picks its device by itself.
enum Job {
    Serve(PathBuf),
    Teach(Teach),
    Samples(Samples),
}
/// Does `job` on the fastest device this was built for.
#[allow(clippy::needless_return)]
fn fastest(job: Job) -> Result<()> {
    #[cfg(feature = "cuda")]
    return do_on::<burn::backend::Cuda>(job, "cuda");
    #[cfg(all(feature = "wgpu", not(feature = "cuda")))]
    return do_on::<burn::backend::Wgpu>(job, "wgpu");
    #[cfg(all(feature = "cpu", not(any(feature = "wgpu", feature = "cuda"))))]
    return do_on::<burn::backend::NdArray>(job, "cpu");
    #[cfg(not(any(feature = "cpu", feature = "wgpu", feature = "cuda")))]
    {
        drop(job);
        bail!("this was built for no device")
    }
}
#[cfg(any(feature = "cpu", feature = "wgpu", feature = "cuda"))]
fn do_on<B: Backend>(job: Job, on: &'static str) -> Result<()> {
    let device = B::Device::default();
    let mut say = |line: &str| println!("{line}");
    match job {
        Job::Teach(ask) => voice_f5::teach::run::<B>(&ask, device, on, &mut say),
        Job::Samples(ask) => voice_f5::samples::run::<B>(&ask, device, on, &mut say),
        Job::Serve(dir) => {
            let input = std::io::BufReader::new(std::io::stdin());
            // Whoever asked is gone once its end closes, and so is any use
            // for what is being made.
            serve::run::<B>(&dir, device, on, input, std::io::stdout(), || {
                std::process::exit(0)
            })
        }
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
        let fit = train::Fit {
            manifest: Path::new(manifest),
            steps: steps.parse()?,
            lr: lr.parse()?,
            seed: seed.parse()?,
            out: Path::new(out),
            strict: true,
            going: None,
            every: None,
        };
        let start = Instant::now();
        return model.train(&fit, &mut |event| match event {
            train::Event::Read { clips, .. } => eprint!("clips={clips} "),
            train::Event::Begin { probe, .. } => eprintln!("initial_probe={probe:.6}"),
            train::Event::Step { step, loss } => {
                if step == 1 || step % 10 == 0 || step == fit.steps {
                    eprintln!(
                        "step={step} loss={loss:.6} seconds={:.2}",
                        start.elapsed().as_secs_f32()
                    );
                }
            }
            train::Event::End { probe } => eprintln!(
                "final_probe={probe:.6} seconds={:.2}",
                start.elapsed().as_secs_f32()
            ),
        });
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
        &Line {
            prompt,
            text,
            steps,
            seed,
            speed: 1.,
            initial: noise.as_deref(),
        },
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
