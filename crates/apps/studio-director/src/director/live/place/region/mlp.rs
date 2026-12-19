//! A two-layer perceptron from a space's features to region controls:
//! tanh hidden layer, sigmoid outputs, fitted by Adam on squared error. It
//! gives controls for any point in feature space, so a transition between
//! two regions can blend their features and still get coherent controls.

use forge_shapes::noise::Stream;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct Mlp {
    pub inputs: usize,
    pub hidden: usize,
    pub outputs: usize,
    /// `hidden × inputs`, row per hidden unit.
    pub w1: Vec<f32>,
    pub b1: Vec<f32>,
    /// `outputs × hidden`, row per output.
    pub w2: Vec<f32>,
    pub b2: Vec<f32>,
}

fn sigmoid(v: f32) -> f32 {
    1. / (1. + (-v).exp())
}

impl Mlp {
    /// Small random weights from `seed`.
    pub fn new(inputs: usize, hidden: usize, outputs: usize, seed: u32) -> Self {
        let mut rng = Stream::new(seed);
        let mut init = |n: usize, fan: usize| (0..n).map(|_| rng.signed() / (fan as f32).sqrt()).collect::<Vec<_>>();
        Self {
            inputs,
            hidden,
            outputs,
            w1: init(hidden * inputs, inputs),
            b1: vec![0.; hidden],
            w2: init(outputs * hidden, hidden),
            b2: vec![0.; outputs],
        }
    }

    fn hidden_of(&self, x: &[f32]) -> Vec<f32> {
        (0..self.hidden)
            .map(|j| {
                let row = &self.w1[j * self.inputs..(j + 1) * self.inputs];
                (self.b1[j] + row.iter().zip(x).map(|(w, v)| w * v).sum::<f32>()).tanh()
            })
            .collect()
    }

    fn out_of(&self, a: &[f32]) -> Vec<f32> {
        (0..self.outputs)
            .map(|k| {
                let row = &self.w2[k * self.hidden..(k + 1) * self.hidden];
                sigmoid(self.b2[k] + row.iter().zip(a).map(|(w, v)| w * v).sum::<f32>())
            })
            .collect()
    }

    pub fn forward(&self, x: &[f32]) -> Vec<f32> {
        self.out_of(&self.hidden_of(x))
    }

    /// Mean squared error over `data`.
    pub fn error(&self, data: &[(Vec<f32>, Vec<f32>)]) -> f32 {
        let n = data.len().max(1) as f32;
        data.iter()
            .map(|(x, y)| self.forward(x).iter().zip(y).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / self.outputs as f32)
            .sum::<f32>()
            / n
    }

    /// Adam on `(input, target)` pairs, minibatches of 32, shuffled by
    /// `seed`. Returns the final mean squared error.
    pub fn train(&mut self, data: &[(Vec<f32>, Vec<f32>)], epochs: usize, rate: f32, seed: u32) -> f32 {
        if data.is_empty() {
            return 0.;
        }
        let sizes = [self.w1.len(), self.b1.len(), self.w2.len(), self.b2.len()];
        let total: usize = sizes.iter().sum();
        let (mut m, mut v) = (vec![0f32; total], vec![0f32; total]);
        let (b1c, b2c, eps) = (0.9f32, 0.999f32, 1e-8f32);
        let mut t = 0i32;
        let mut order: Vec<usize> = (0..data.len()).collect();
        let mut rng = Stream::new(seed);
        for _ in 0..epochs {
            for i in (1..order.len()).rev() {
                let j = (rng.next_u32() as usize) % (i + 1);
                order.swap(i, j);
            }
            for batch in order.chunks(32) {
                let mut g = vec![0f32; total];
                let (g1, rest) = g.split_at_mut(sizes[0]);
                let (gb1, rest) = rest.split_at_mut(sizes[1]);
                let (g2, gb2) = rest.split_at_mut(sizes[2]);
                for &n in batch {
                    let (x, y) = &data[n];
                    let a = self.hidden_of(x);
                    let o = self.out_of(&a);
                    let mut da = vec![0f32; self.hidden];
                    for k in 0..self.outputs {
                        let d = 2. * (o[k] - y[k]) / self.outputs as f32 * o[k] * (1. - o[k]);
                        gb2[k] += d;
                        for j in 0..self.hidden {
                            g2[k * self.hidden + j] += d * a[j];
                            da[j] += d * self.w2[k * self.hidden + j];
                        }
                    }
                    for j in 0..self.hidden {
                        let d = da[j] * (1. - a[j] * a[j]);
                        gb1[j] += d;
                        for i in 0..self.inputs {
                            g1[j * self.inputs + i] += d * x[i];
                        }
                    }
                }
                t += 1;
                let scale = 1. / batch.len() as f32;
                let params = self.w1.iter_mut().chain(&mut self.b1).chain(&mut self.w2).chain(&mut self.b2);
                for (k, p) in params.enumerate() {
                    let gk = g[k] * scale;
                    m[k] = b1c * m[k] + (1. - b1c) * gk;
                    v[k] = b2c * v[k] + (1. - b2c) * gk * gk;
                    let mh = m[k] / (1. - b1c.powi(t));
                    let vh = v[k] / (1. - b2c.powi(t));
                    *p -= rate * mh / (vh.sqrt() + eps);
                }
            }
        }
        self.error(data)
    }

    pub fn to_json(&self) -> Value {
        let r = |v: &[f32]| v.iter().map(|x| (f64::from(*x) * 1e5).round() / 1e5).collect::<Vec<_>>();
        json!({
            "inputs": self.inputs, "hidden": self.hidden, "outputs": self.outputs,
            "activation": ["tanh", "sigmoid"],
            "w1": r(&self.w1), "b1": r(&self.b1), "w2": r(&self.w2), "b2": r(&self.b2),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let n = |k: &str| v[k].as_u64().map(|x| x as usize);
        let f = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect::<Vec<_>>());
        let m = Self { inputs: n("inputs")?, hidden: n("hidden")?, outputs: n("outputs")?, w1: f("w1")?, b1: f("b1")?, w2: f("w2")?, b2: f("b2")? };
        (m.w1.len() == m.hidden * m.inputs && m.w2.len() == m.outputs * m.hidden && m.b1.len() == m.hidden && m.b2.len() == m.outputs)
            .then_some(m)
    }
}
