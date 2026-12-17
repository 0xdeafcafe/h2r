//! Distil an original procedural supervisor into a dense 31 → 32 → 22
//! network. Both layers learn. The targets express design intentions in
//! control space, not measurements of the geometry or player outcomes.

use super::{Design, Exit, Input, KINDS, Output, Stream, context, section, shape, strongest, vary};
use serde_json::{Value, json};

const TRAIN: usize = 384;
const VALIDATION: usize = 96;
const EPOCHS: usize = 16;
const WIDTH: usize = 32;
const SEED: u64 = 0x8e71_62fb;

pub(super) fn supervise(x: &Input) -> Output {
    let [
        high,
        drive,
        walk,
        yard,
        deck,
        back,
        span,
        bend,
        timing,
        rise,
        relief,
        cut,
        link,
        roof,
        old_span,
        old_bend,
        old_timing,
        old_rise,
        old_relief,
        old_cut,
        old_link,
        old_roof,
        freight,
        shore,
        landing,
        old_projection,
        old_position,
        old_aperture,
        projection,
        position,
        aperture,
    ] = *x;
    // Keep a useful driving fork and an earlier view from above. Returning
    // on foot favours a connection, with room for an open return too.
    let wander = 0.5 * (walk + back) + 0.25;
    let lookout = 0.6 * high + 0.4 * (deck - yard);
    // Both connected and divided forks remain possible on a first visit.
    let crossing = 0.95 * link + 0.72 * wander + 0.10 * yard - 0.8 * old_link;
    let shelter = 0.95 * roof + 0.62 * lookout - 0.3 * drive - 0.85 * old_roof;
    [
        0.2 + 0.62 * span + 0.62 * drive - 0.26 * high - 0.6 * old_span,
        0.65 * bend + 0.46 * wander + 0.18 * high - 0.7 * old_bend,
        0.75 * timing - 0.3 * drive + 0.2 * yard - 0.75 * old_timing,
        0.48 * rise + 0.96 * high + 0.15 * deck - 0.7 * old_rise,
        0.55 * relief + 0.48 * lookout + 0.22 * rise - 0.65 * old_relief,
        0.8 * cut + 0.25 * bend * high + 0.25 * back - 0.8 * old_cut,
        crossing,
        shelter,
        // Landscape scores reflect which edge the visit made interesting.
        0.48 * yard + 0.55 * relief + 0.34 * shelter - 1.4 * freight,
        0.36 * wander - 0.45 * high + 0.6 * cut - 1.4 * shore,
        0.58 * drive + 0.38 * high + 0.5 * span - 1.4 * landing,
        0.85 * cut - 0.4 * timing - 0.35 * old_cut,
        0.6 * bend + 0.36 * lookout - 0.35 * drive - 0.6 * old_bend,
        0.55 * span + 0.61 * drive - 0.32 * walk - 0.4 * old_span,
        0.58 * shelter + 0.38 * relief + 0.24 * back,
        // A voluntary stay can move the next goal, while a longer return
        // can support two linked stops or a choice of approaches.
        0.65 * (deck - yard) + 0.38 * high + 0.38 * rise - 0.35 * old_rise,
        0.36 * drive - 0.22 * back + 0.48 * timing - 0.35 * old_timing,
        0.52 * wander + 0.23 * (deck + yard) + 0.42 * link - 0.5 * old_link,
        0.42 * bend + 0.2 * back - 0.28 * drive - 0.46 * old_bend,
        // Walkers can discover a deeper overhang. A return favours light
        // further through the bend. Drivers and lookouts favour more sky.
        0.72 * projection + 0.4 * walk - 0.28 * drive - 0.85 * old_projection,
        0.8 * position + 0.46 * back - 0.23 * lookout - 0.88 * old_position,
        0.72 * aperture + 0.36 * drive + 0.52 * lookout - 0.84 * old_aperture,
    ]
}

type Example = (Input, Output);

// Match Evidence::signals. Movement varies continuously, but interests
// latch. North/south visits can also yield a return without a yard or deck.
fn observation(rng: &mut Stream) -> [f32; 6] {
    if rng.next() % 10 == 0 {
        return [0.5, 0.5, 0., 0., 0., 0.];
    }
    let high = match rng.next() % 6 {
        0 => 0.,
        1 => 1.,
        2 => 0.5,
        _ => (rng.signed() + 1.) * 0.5,
    };
    let travel = (rng.signed() + 1.) * 64. + 3.;
    let driving = match rng.next() % 4 {
        0 => 0.,
        1 => 1.,
        _ => (rng.signed() + 1.) * 0.5,
    };
    let walking = (travel * (1. - driving) / 32.).min(1.);
    let yard = rng.next() % 3 == 0;
    let deck = rng.next() % 3 == 0;
    let returned = rng.next() % 4 == 0;
    let bit = |v: bool| u8::from(v) as f32;
    [high, driving, walking, bit(yard), bit(deck), bit(returned)]
}

fn examples(seed: u64, count: usize) -> Vec<Example> {
    let mut rng = Stream(seed);
    (0..count)
        .map(|_| {
            let signals = observation(&mut rng);
            let mut history = [Design::default(); 3];
            let len = (rng.next() % 4) as usize;
            for design in &mut history[..len] {
                design.kind = KINDS[(rng.next() % 3) as usize];
                design.shape = Some(rng.next().to_le_bytes());
                if rng.next() % 2 == 0 {
                    let [a, b, c, ..] = rng.next().to_le_bytes();
                    design.section = Some([a, b, c]);
                } else {
                    design.exit = Exit::Pass;
                }
            }
            let mut x = context(signals, &history[..len]);
            vary(&mut x, &mut rng);
            (x, supervise(&x))
        })
        .collect()
}

#[test]
fn training_and_validation_match_latched_visits_and_continuous_travel() {
    for (seed, count) in [(SEED ^ 0x9571, TRAIN), (SEED ^ 0x1829, VALIDATION)] {
        let rows = examples(seed, count);
        for (x, _) in &rows {
            assert!(x[..3].iter().all(|v| (-1.0..=1.0).contains(v)));
            assert!(x[3..6].iter().all(|v| v.abs() == 1.));
        }
        for i in 0..3 {
            assert!(rows.iter().any(|(x, _)| x[i].abs() < 1. && x[i] != 0.));
        }
        for i in 3..6 {
            assert!(rows.iter().any(|(x, _)| x[i] == 1.));
            assert!(rows.iter().any(|(x, _)| x[i] == -1.));
        }
    }
}

pub(super) struct Policy {
    hidden: [Input; WIDTH],
    bias: [f32; WIDTH],
    readout: [[f32; WIDTH]; 22],
    offset: Output,
    pub(super) metrics: Value,
}

impl Policy {
    fn forward(&self, x: &Input) -> ([f32; WIDTH], Output) {
        let mut h = self.bias;
        for (z, weights) in h.iter_mut().zip(&self.hidden) {
            for (w, v) in weights.iter().zip(x) {
                *z += w * v;
            }
            *z = z.tanh();
        }
        let mut y = self.offset;
        for (out, weights) in y.iter_mut().zip(&self.readout) {
            for (w, v) in weights.iter().zip(&h) {
                *out += w * v;
            }
        }
        (h, y)
    }

    pub(super) fn predict(&self, x: &Input) -> Output {
        self.forward(x).1
    }

    // Squared error on continuous logits and soft categorical preferences.
    fn learn(&mut self, (x, target): &Example, rate: f32) {
        let (h, y) = self.forward(x);
        let mut gradient = [0.; WIDTH];
        for i in 0..y.len() {
            let step = rate * (target[i] - y[i]);
            self.offset[i] += step;
            for k in 0..WIDTH {
                gradient[k] += step * self.readout[i][k];
                self.readout[i][k] += step * h[k];
            }
        }
        for k in 0..WIDTH {
            let step = gradient[k] * (1. - h[k] * h[k]);
            self.bias[k] += step;
            for (weight, v) in self.hidden[k].iter_mut().zip(x) {
                *weight += step * v;
            }
        }
    }

    fn measure(&self, rows: &[Example]) -> Value {
        let mut errors = [0u32; 8];
        let mut section_errors = [0u32; 3];
        let mut correct = [0u32; 7];
        let classes = |y: &Output| {
            [
                strongest(&y[8..11]),
                usize::from(y[11] > 0.),
                usize::from(y[12] > 0.),
                usize::from(y[13] > 0.),
                usize::from(y[14] > 0.),
                usize::from(y[15] > 0.),
                strongest(&y[16..19]),
            ]
        };
        for (x, target) in rows {
            let y = self.predict(x);
            // Measure every predicted logit independently of whether
            // the exit classifier elects to construct a tunnel.
            for (error, (a, b)) in section_errors
                .iter_mut()
                .zip(section(&y).into_iter().zip(section(target)))
            {
                *error += u32::from(a.abs_diff(b));
            }
            for (error, (a, b)) in errors
                .iter_mut()
                .zip(shape(&y).into_iter().zip(shape(target)))
            {
                *error += u32::from(a.abs_diff(b));
            }
            for (hits, (a, b)) in correct
                .iter_mut()
                .zip(classes(&y).into_iter().zip(classes(target)))
            {
                *hits += u32::from(a == b);
            }
        }
        let n = rows.len() as f32;
        json!({
            "rows":rows.len(),
            "control_mae_bytes":errors.iter().sum::<u32>() as f32 / (8. * n),
            "per_control_mae_bytes":errors.map(|v| v as f32 / n),
            "section_mae_bytes":section_errors.iter().sum::<u32>() as f32 / (3. * n),
            "per_section_mae_bytes":section_errors.map(|v| v as f32 / n),
            "head_accuracy":correct.iter().sum::<u32>() as f32 / (7. * n),
            "per_head_accuracy":correct.map(|v| v as f32 / n),
        })
    }
}

pub(super) fn train() -> Policy {
    let mut rng = Stream(SEED);
    let mut model = Policy {
        hidden: std::array::from_fn(|_| std::array::from_fn(|_| rng.signed() * 0.2)),
        bias: [0.; WIDTH],
        readout: std::array::from_fn(|_| std::array::from_fn(|_| rng.signed() * 0.2)),
        offset: [0.; 22],
        metrics: Value::Null,
    };
    let mut rows = examples(SEED ^ 0x9571, TRAIN);
    let held = examples(SEED ^ 0x1829, VALIDATION);
    let initial = model.measure(&held);
    for epoch in 0..EPOCHS {
        for i in (1..rows.len()).rev() {
            rows.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        let rate = 0.018 / (1. + epoch as f32 * 0.18);
        for row in &rows {
            model.learn(row, rate);
        }
    }
    model.metrics = json!({
        "supervision":"procedural_control_targets", "seed":SEED, "epochs":EPOCHS,
        "layers":[31, WIDTH, 22], "heads":["kind","side","approach","scale","exit","objective","sequence"],
        "section_controls":["projection","skylight_position","aperture_width"],
        "initial_held_out":initial, "train":model.measure(&rows), "held_out":model.measure(&held),
    });
    model
}
