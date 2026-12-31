//! Finds what is wrong with teaching, on one batch that stays the same.
//! [`slopes`] holds what Burn says a weight does to each loss against what
//! the loss does when the weight is moved. [`overfit`] teaches the batch and
//! nothing else, with the losses asked for: each has to fall.
use super::*;

/// The losses of the voice there are to choose from.
const EACH: [&str; 4] = ["mel", "apart", "unlike", "fooled"];

struct Bench<B: AutodiffBackend> {
    voice: Side<B>,
    against: Side<B>,
    ready: Ready<B>,
    hears: spectrum::Judge<B>,
    /// What the voice makes as it is. The judges are held to it.
    sound: Tensor<B, 3>,
}
impl<B: AutodiffBackend> Bench<B> {
    fn load(base: &Path, lesson: &Path, most: usize, device: &B::Device) -> Result<Self> {
        let lines = lines(lesson)?;
        let frames: Vec<usize> = lines.iter().map(Line::frames).collect();
        let sizes: Vec<Vec<f32>> = lines.iter().map(|l| spectrum::sizes(&l.wave)).collect();
        let mut batch = round(&frames, 1).swap_remove(0);
        batch.frames = batch.frames.min(most);
        let (mut all, _) = load(base)?;
        let mut bench = Self {
            sound: Tensor::empty([1, 1, 1], device),
            voice: Side::take(&mut all, "voice.", device),
            against: Side::take(&mut all, "against.", device),
            ready: Ready::new(&lines, &sizes, &batch, &mut Chance(9), device),
            hears: spectrum::Judge::new(device),
        };
        bench.listen(device)?;
        Ok(bench)
    }
    /// Takes down what the voice makes by now: as numbers, so that none of
    /// what made it is kept.
    fn listen(&mut self, device: &B::Device) -> Result<()> {
        let made = self.ready.make(&self.voice.still())?.sound;
        let shape = made.dims();
        let made = TensorData::new(numbers(made.inner().flatten::<1>(0, 2))?, shape);
        self.sound = Tensor::from_data(made, device);
        B::memory_cleanup(device);
        Ok(())
    }
    /// One loss, with `voice` in place of the voice's weights.
    fn loss(&self, which: &str, voice: &Leaves<B>, against: &Leaves<B>) -> Result<Tensor<B, 1>> {
        let judges = || judge::Against::load(against);
        if which == "against" {
            let judges = judges()?;
            return Ok(judge::caught(
                &judges.apply(&self.ready.wave),
                &judges.apply(&self.sound),
            ));
        }
        let made = self.ready.make(voice)?;
        Ok(match which {
            "mel" => self.ready.mel(&self.hears, made.sound),
            "apart" => made.apart,
            "fooled" => judge::fooled(&judges()?.apply(&made.sound)),
            "unlike" => {
                let judges = judges()?;
                judge::unlike(&judges.apply(&self.ready.wave), &judges.apply(&made.sound))
            }
            _ => anyhow::bail!("{which} is not one of {EACH:?} or against"),
        })
    }
}

/// The kind of layer a weight is in: its name without the numbers. A judge's
/// keeps which layer it is, and whether it is in the judge of the whole sound
/// or in one of the eight that take every so many samples.
fn kind(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("discriminators.") {
        return match rest.split_once('.') {
            Some(("0", layer)) => format!("whole.{layer}"),
            Some((_, layer)) => format!("every.{layer}"),
            None => rest.to_owned(),
        };
    }
    let keep = |p: &&str| p.parse::<u32>().is_err();
    let kind: Vec<&str> = name.split('.').filter(keep).collect();
    kind.join(".")
}

fn one(x: Tensor<impl Backend, 1>) -> Result<f64> {
    Ok(f64::from(numbers(x)?[0]))
}

/// For each kind of layer: how steep Burn says the loss is along its own
/// slope, and how steep it is over a long step and over one a tenth as long.
/// The slope is right if the short step gives what Burn says. If only the
/// long one is off, the loss bends. `only` is a part of the names wanted.
pub fn slopes<B: AutodiffBackend>(
    base: &Path,
    lesson: &Path,
    most: usize,
    which: &str,
    only: &str,
    device: &B::Device,
    on: &mut dyn FnMut(String),
) -> Result<()> {
    let bench = Bench::<B>::load(base, lesson, most, device)?;
    let judged = which == "against";
    let side = if judged { &bench.against } else { &bench.voice };
    let whole = bench.loss(which, &bench.voice.leaves, &bench.against.leaves)?;
    let at = one(whole.clone().inner())?;
    let grads = whole.backward();
    on(format!("{which} is {at:.5}"));
    let mut kinds: BTreeMap<String, Vec<(String, Tensor<B::InnerBackend, 1>)>> = BTreeMap::new();
    let mut none = 0;
    for (name, (_, leaf)) in &side.leaves {
        match leaf.grad(&grads) {
            Some(g) => kinds.entry(kind(name)).or_default().push((name.clone(), g)),
            None => none += 1,
        }
    }
    on(format!(
        "{none} tensors have no slope, as nothing is made with them"
    ));
    for (kind, all) in kinds {
        if !kind.contains(only) {
            continue;
        }
        let mut long = 0.;
        for (_, g) in &all {
            long += one((g.clone() * g.clone()).sum())?;
        }
        let long = long.sqrt();
        if long == 0. {
            on(format!("{kind}: flat"));
            continue;
        }
        let moved = |by: f64| -> Result<f64> {
            let mut leaves = side.still();
            for (name, g) in &all {
                let (_, x) = leaves.get_mut(name).expect("one of them");
                *x = x.clone() + Tensor::from_inner(g.clone()) * (by / long);
            }
            let loss = if judged {
                bench.loss(which, &bench.voice.leaves, &leaves)?
            } else {
                bench.loss(which, &leaves, &bench.against.still())?
            };
            let loss = one(loss.inner())?;
            // Burn keeps the room a run took until it is told.
            B::memory_cleanup(device);
            Ok(loss)
        };
        // As far as moves the loss by a two hundredth, and by a tenth of that.
        let steep = |part: f64| -> Result<f64> {
            let far = part * at / long;
            Ok((moved(far)? - moved(-far)?) / (2. * far) / long)
        };
        on(format!(
            "{:7.4} {:7.4}  {kind}: said to be {long:.5}, {} tensors",
            steep(0.005)?,
            steep(0.0005)?,
            all.len()
        ));
    }
    Ok(())
}

/// Teaches one batch over and over with the losses of `which`, and tells
/// each. With `against` the judges learn as well.
#[expect(clippy::too_many_arguments, reason = "a command's own")]
pub fn overfit<B: AutodiffBackend>(
    base: &Path,
    lesson: &Path,
    most: usize,
    which: &[&str],
    steps: usize,
    rate: f64,
    device: &B::Device,
    on: &mut dyn FnMut(String),
) -> Result<()> {
    let mut bench = Bench::<B>::load(base, lesson, most, device)?;
    for step in 1..=steps {
        let began = Instant::now();
        let mut told = Vec::new();
        if which.contains(&"against") {
            bench.listen(device)?;
            let loss = bench.loss("against", &bench.voice.leaves, &bench.against.leaves)?;
            told.push(format!("against {:.3}", one(loss.clone().inner())?));
            bench.against.learn(&loss.backward(), step, rate);
        }
        let still = bench.against.still();
        let mut whole: Option<Tensor<B, 1>> = None;
        for what in which.iter().filter(|w| **w != "against") {
            let loss = bench.loss(what, &bench.voice.leaves, &still)?;
            told.push(format!("{what} {:.3}", one(loss.clone().inner())?));
            whole = Some(match whole {
                Some(w) => w + loss,
                None => loss,
            });
        }
        if let Some(whole) = whole {
            bench.voice.learn(&whole.backward(), step, rate);
        }
        on(format!(
            "{step}\t{}\t{:.2} s",
            told.join("\t"),
            began.elapsed().as_secs_f32()
        ));
    }
    Ok(())
}
