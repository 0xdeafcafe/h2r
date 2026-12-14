//! A local proposal model for unseen destinations. The solver still owns
//! feasibility. Neither the teacher nor a text model runs during inference.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! supplied article guidance only (no approved cards).

mod fit;

use super::super::{
    gate::{Plan, Sequence, Zone},
    place::{Approach, Design, Exit, Kind, MAX_INDEX, Scale, Side},
};
use serde_json::{Value, json};
use std::sync::OnceLock;

// Six observations, eight independent latent coordinates, eight recent
// controls and three recency-weighted landscape frequencies.
type Input = [f32; 25];
// Eight shape logits, three landscape scores, side, approach, scale, exit,
// objective and three sequence scores.
type Output = [f32; 19];
const KINDS: [Kind; 3] = [Kind::Freight, Kind::Shore, Kind::Landing];
const SEQUENCES: [Sequence; 3] = [Sequence::Single, Sequence::Relay, Sequence::Either];

struct Stream(u64);

impl Stream {
    // SplitMix64. Draws are isolated by request, independent of call order.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn signed(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 8_388_608. - 1.
    }
}

fn context(signals: [f32; 6], history: &[Design]) -> Input {
    let mut x = [0.; 25];
    x[..6].copy_from_slice(&signals.map(|s| 2. * s - 1.));
    // Preserve a stronger imprint of the last place without dropping the
    // older ones. A legacy design has no measured shape to feed back.
    for design in history {
        for value in &mut x[14..] {
            *value *= 0.45;
        }
        if let Some(shape) = design.shape {
            for (dst, byte) in x[14..22].iter_mut().zip(shape) {
                *dst += 0.55 * (f32::from(byte) / 127.5 - 1.);
            }
        }
        for (dst, kind) in x[22..].iter_mut().zip(KINDS) {
            *dst += 0.55 * (if design.kind == kind { 1. } else { -0.5 });
        }
    }
    x
}

fn strongest(scores: &[f32]) -> usize {
    (1..scores.len()).fold(0, |best, i| if scores[i] > scores[best] { i } else { best })
}

fn shape(y: &Output) -> [u8; 8] {
    std::array::from_fn(|i| ((1. + y[i].tanh()) * 127.5).round() as u8)
}

fn decode(y: &Output) -> Plan {
    let objective = if y[15] > 0. { Zone::Deck } else { Zone::Yard };
    Plan {
        design: Design {
            shape: Some(shape(y)),
            kind: KINDS[strongest(&y[8..11])],
            side: if y[11] > 0. { Side::North } else { Side::South },
            approach: if y[12] > 0. {
                Approach::Switchback
            } else {
                Approach::Split
            },
            scale: if y[13] > 0. {
                Scale::Wide
            } else {
                Scale::Compact
            },
            exit: if y[14] > 0. { Exit::Tunnel } else { Exit::Pass },
        },
        objective,
        sequence: SEQUENCES[strongest(&y[16..19])],
        // Required by the wire contract even in traversal. No arrivals.
        squad_size: 1,
        target: objective,
    }
}

// Compare all prior places on the axes the new slot actually builds.
// The terminal court omits the exit. Mirroring and kind alone earn no credit.
fn layout(d: &Design, slot: u32) -> (Option<(bool, u8)>, Approach, Option<Exit>) {
    let fork = d.shape.map(|s| (s[6] >= 128, (s[7] / 85).min(2)));
    (fork, d.approach, (slot != MAX_INDEX).then_some(d.exit))
}

fn novelty(d: &Design, history: &[Design], slot: u32) -> (usize, Option<f32>) {
    let key = layout(d, slot);
    let repeats = history
        .iter()
        .filter(|old| layout(old, slot) == key)
        .count();
    let nearest = history
        .iter()
        .filter_map(|old| {
            let (x, y) = (d.shape?, old.shape?);
            Some(
                x.iter()
                    .zip(y)
                    .map(|(&u, v)| f32::from(u.abs_diff(v)))
                    .sum::<f32>()
                    / (8. * 255.),
            )
        })
        .reduce(f32::min);
    (repeats, nearest)
}

fn prefer(a: &(usize, Option<f32>), b: &(usize, Option<f32>)) -> std::cmp::Ordering {
    // Fewest repetitions wins outright. Continuous variation only breaks ties.
    b.0.cmp(&a.0)
        .then_with(|| a.1.unwrap_or_default().total_cmp(&b.1.unwrap_or_default()))
}

pub(in crate::director::live) fn propose(
    seed: u32,
    slot: u32,
    signals: [f32; 6],
    history: &[Design],
    attempt: u32,
) -> (Plan, Value) {
    static FIT: OnceLock<fit::Policy> = OnceLock::new();
    let policy = FIT.get_or_init(fit::train);
    let mut x = context(signals, history);
    let mut rng = Stream((u64::from(seed) << 32) | (u64::from(slot) << 8) | u64::from(attempt));
    // Fresh latent draws for solver retries. No slot number enters a head.
    // Keep the most distinct whole proposal, never splice together heads
    // from different draws or force a cadence of open and covered spaces.
    let draws = if history.is_empty() { 1 } else { 24 };
    let mut draw = |_| {
        for value in &mut x[6..14] {
            *value = rng.signed();
        }
        let y = policy.predict(&x);
        let plan = decode(&y);
        let rank = novelty(&plan.design, history, slot);
        (plan, y, rank)
    };
    let (plan, scores, (repeats, distance)) = (0..draws)
        .map(&mut draw)
        .max_by(|a, b| prefer(&a.2, &b.2))
        .unwrap();
    let receipt = json!({
        "schema":"incursion-proposal-v1", "seed":seed, "slot":slot, "attempt":attempt,
        "signals":signals, "history_len":history.len(), "draws":draws,
        "layout_repeats":repeats, "nearest_separation":distance, "controls":plan.design.shape,
        "head_scores":scores, "metrics":policy.metrics,
    });
    (plan, receipt)
}

#[cfg(test)]
mod tests;
