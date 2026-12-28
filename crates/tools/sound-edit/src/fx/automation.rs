//! Frame-based effect automation. Gain travels linearly in dB. Other stream
//! settings crossfade their outputs between points, so even switches, delay
//! lengths and filter settings travel without resetting a live processor.
use serde::{Deserialize, Serialize};

use super::Effect;
use super::run::{Processor, Stream};
use crate::envelope::gain_of;
use crate::pool::Pool;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectPoint {
    pub at: u64,
    pub effect: Effect,
}

pub(super) fn check(points: &[EffectPoint]) -> Result<(), String> {
    let Some(first) = points.first() else {
        return Err("Add a point to the effect line".into());
    };
    if points.len() > 32 {
        return Err("An effect line holds up to 32 points".into());
    }
    if points.windows(2).any(|p| p[0].at >= p[1].at) {
        return Err("Each effect point needs a later frame than the one before it".into());
    }
    for p in points {
        let effect = &p.effect;
        if effect.name() != first.effect.name()
            || matches!(
                effect,
                Effect::Automation { .. } | Effect::SampleEdit { .. }
            )
            || effect.is_whole()
        {
            return Err("Use settings of one block effect for every point".into());
        }
        effect.check()?;
    }
    Ok(())
}

#[derive(Clone)]
enum Mode {
    Gain(Vec<f64>),
    Streams {
        streams: Vec<Stream>,
        scratch: Vec<f32>,
        input: Vec<f32>,
        late: usize,
    },
}

#[derive(Clone)]
pub(super) struct Automation {
    at: u64,
    offset: u64,
    nodes: Vec<u64>,
    mode: Mode,
}

impl Automation {
    pub fn new(
        points: &[EffectPoint],
        offset: u64,
        rate: u32,
        pool: &Pool,
    ) -> Result<Self, String> {
        check(points)?;
        let nodes = points.iter().map(|p| p.at).collect();
        let mode = if points
            .iter()
            .all(|p| matches!(p.effect, Effect::Gain { .. }))
        {
            Mode::Gain(
                points
                    .iter()
                    .map(|p| match p.effect {
                        Effect::Gain { db } => db,
                        _ => unreachable!(),
                    })
                    .collect(),
            )
        } else {
            let streams = points
                .iter()
                .map(|p| Stream::new(std::slice::from_ref(&p.effect), rate, pool))
                .collect::<Result<Vec<_>, _>>()?;
            let late = streams[0].latency();
            if streams.iter().any(|s| s.latency() != late) {
                return Err("Effect points must use the same delay".into());
            }
            Mode::Streams {
                streams,
                scratch: Vec::new(),
                input: Vec::new(),
                late,
            }
        };
        Ok(Self {
            at: 0,
            offset,
            nodes,
            mode,
        })
    }
}

/// The adjacent points and the following point's share at one frame.
fn pair(nodes: &[u64], at: u64) -> (usize, usize, f64) {
    let right = nodes.partition_point(|&x| x <= at);
    if right == 0 {
        return (0, 0, 0.0);
    }
    let left = right - 1;
    if right == nodes.len() {
        return (left, left, 0.0);
    }
    (
        left,
        right,
        (at - nodes[left]) as f64 / (nodes[right] - nodes[left]) as f64,
    )
}

impl Processor for Automation {
    fn process(&mut self, buf: &mut [f32]) {
        let frames = buf.len() / 2;
        match &mut self.mode {
            Mode::Gain(values) => {
                for (i, frame) in buf.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let (a, b, t) =
                        pair(&self.nodes, self.offset.saturating_add(self.at + i as u64));
                    let gain = gain_of(values[a] + (values[b] - values[a]) * t);
                    *frame = frame.map(|s| (f64::from(s) * gain) as f32);
                }
            }
            Mode::Streams {
                streams,
                scratch,
                late,
                input,
            } => {
                // All states hear the same signal, including while their
                // contribution is zero. Mix only the adjacent weights.
                input.clear();
                input.extend_from_slice(buf);
                buf.fill(0.0);
                for (j, stream) in streams.iter_mut().enumerate() {
                    scratch.clear();
                    scratch.extend_from_slice(input);
                    stream.process(scratch);
                    for (i, (out, frame)) in buf
                        .as_chunks_mut::<2>()
                        .0
                        .iter_mut()
                        .zip(scratch.as_chunks::<2>().0)
                        .enumerate()
                    {
                        let at = (self.at + i as u64).saturating_sub(*late as u64);
                        let (a, b, t) = pair(&self.nodes, self.offset.saturating_add(at));
                        if j == a || j == b {
                            let weight = if j == a { 1.0 - t } else { t };
                            for side in 0..2 {
                                out[side] += (f64::from(frame[side]) * weight) as f32;
                            }
                        }
                    }
                }
            }
        }
        self.at += frames as u64;
    }

    fn latency(&self) -> usize {
        match &self.mode {
            Mode::Gain(_) => 0,
            Mode::Streams { late, .. } => *late,
        }
    }

    fn position(&mut self, at: u64) {
        self.at = at;
        if let Mode::Streams { streams, .. } = &mut self.mode {
            for stream in streams {
                stream.position(at);
            }
        }
    }
}
