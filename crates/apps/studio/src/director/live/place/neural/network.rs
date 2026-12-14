//! Pairwise logistic loss on a shared 7 → 8 tanh → 1 scorer. No output
//! bias: it cancels in a pair. All exported coefficients are f32 so they
//! survive JSON transport even through a reader that uses f64 numbers.

use super::{N, NORMALIZATION, Normalization, Vector};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SCHEMA: &str = "incursion-environment-tanh-v1";
const H: usize = 8;
pub(super) const SEED: u32 = 0x51ac_729d;
pub(super) const EPOCHS: usize = 64;

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0
    }

    fn weight(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 16_777_216. - 0.5
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Model {
    schema: String,
    normalization: Normalization,
    active: [bool; N],
    hidden: [Vector; H],
    bias: [f32; H],
    output: [f32; H],
}

impl Model {
    pub(super) fn new(active: [bool; N]) -> Self {
        let mut rng = Rng(SEED);
        Self {
            schema: SCHEMA.into(),
            normalization: NORMALIZATION,
            active,
            hidden: std::array::from_fn(|_| active.map(|on| if on { rng.weight() } else { 0. })),
            bias: std::array::from_fn(|_| rng.weight()),
            // Start with no preference between any two destinations.
            output: [0.; H],
        }
    }

    pub(super) fn parse(value: &Value) -> Result<Self, String> {
        if !value.is_object() || !value["normalization"].is_object() {
            return Err("expected an exported environment model object".into());
        }
        let m: Self = serde_json::from_value(value.clone()).map_err(|e| format!("model: {e}"))?;
        if m.schema != SCHEMA || m.normalization != NORMALIZATION || !m.active.contains(&true) {
            return Err("unsupported environment model schema, features or normalization".into());
        }
        if m.hidden
            .iter()
            .flatten()
            .chain(&m.bias)
            .chain(&m.output)
            .any(|w| !w.is_finite() || w.abs() > 1024.)
        {
            return Err("invalid environment model coefficient".into());
        }
        Ok(m)
    }

    fn forward(&self, x: Vector) -> ([f32; H], f32) {
        let mut h = self.bias;
        let mut score = 0.;
        for (k, value) in h.iter_mut().enumerate() {
            for (i, &v) in x.iter().enumerate() {
                if self.active[i] {
                    *value += self.hidden[k][i] * (2. * v - 1.);
                }
            }
            *value = value.tanh();
            score += self.output[k] * *value;
        }
        (h, score)
    }

    pub(super) fn score(&self, x: Vector) -> f32 {
        self.forward(x).1
    }

    pub(super) fn fit(&mut self, pairs: &mut [(Vector, Vector)]) {
        let mut rng = Rng(SEED ^ 0xab71_12ce);
        for epoch in 0..EPOCHS {
            for i in (1..pairs.len()).rev() {
                let j = ((u64::from(rng.next()) * (i as u64 + 1)) >> 32) as usize;
                pairs.swap(i, j);
            }
            let rate = 0.03 / (1. + epoch as f32 / 8.);
            for &(winner, loser) in pairs.iter() {
                let (a, high) = self.forward(winner);
                let (b, low) = self.forward(loser);
                let step = rate / (1. + (high - low).exp());
                for k in 0..H {
                    // Both derivatives use the same pre-update output weight.
                    let da = step * self.output[k] * (1. - a[k] * a[k]);
                    let db = step * self.output[k] * (1. - b[k] * b[k]);
                    self.output[k] += step * (a[k] - b[k]);
                    self.bias[k] += da - db;
                    for i in 0..N {
                        if self.active[i] {
                            self.hidden[k][i] +=
                                da * (2. * winner[i] - 1.) - db * (2. * loser[i] - 1.);
                        }
                    }
                }
            }
        }
    }

    pub(super) fn metrics(&self, pairs: &[(Vector, Vector)]) -> Value {
        let mut correct = 0usize;
        let mut ties = 0usize;
        let mut loss = 0.;
        for &(winner, loser) in pairs {
            let margin = f64::from(self.score(winner) - self.score(loser));
            correct += usize::from(margin > 0.);
            ties += usize::from(margin == 0.);
            loss += (-margin).max(0.) + (-margin.abs()).exp().ln_1p();
        }
        let n = pairs.len() as f64;
        json!({"pairs":pairs.len(), "correct":correct, "ties":ties,
            "accuracy":(n > 0.).then(|| correct as f64 / n),
            "log_loss":(n > 0.).then(|| loss/n)})
    }
}
