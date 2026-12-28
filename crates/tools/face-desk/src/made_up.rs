//! A face made of numbers, for the tests, the proof walks and the pictures of
//! the page. It is nobody's.

use mocap::Source;
use mocap::face::{Audio, FaceFrame, FaceTake, Landmarks, Observation, Point, Region};
use sound_edit::Wave;

/// Pictures a second.
pub const RATE: f64 = 30.0;
/// Seconds before the take: resting, the mouth wide open, and ready.
pub const COUNT: f64 = 3.0;
/// When it turns away, in seconds of the take.
pub const AWAY: [f64; 2] = [1.3, 1.7];
/// When it blinks.
const BLINK: [f64; 2] = [0.8, 1.0];
const SOUND: u32 = 16_000;
const ASPECT: f32 = 4.0 / 3.0;

/// What a made-up face does.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// 0 to 1.
    pub open: f32,
    /// -1 to 1.
    pub brows: f32,
    pub blink: f32,
    /// Radians to its left.
    pub yaw: f32,
}

/// The look `at` seconds after the first picture. The count is first.
pub fn look(at: f64) -> Look {
    let within = |[from, to]: [f64; 2], at: f64| (from..to).contains(&at);
    match at {
        at if at < 1.0 => Look::default(),
        at if at < 2.0 => Look { open: 1.0, ..Look::default() },
        at if at < COUNT => Look::default(),
        at => {
            let at = at - COUNT;
            Look {
                open: spoken(at),
                brows: (0.6 * (at * 2.0).sin()) as f32,
                blink: f32::from(u8::from(within(BLINK, at))),
                yaw: if within(AWAY, at) { 1.1 } else { 0.05 },
            }
        }
    }
}

/// How open a mouth is that says three syllables a second.
fn spoken(at: f64) -> f32 {
    (0.8 * (at * 3.0 * std::f64::consts::PI).sin().max(0.0)) as f32
}

/// A ring of points about `centre`, `size` wide and high.
fn ring(centre: [f32; 2], size: [f32; 2], points: usize) -> Vec<[f32; 2]> {
    let one = |i: usize| {
        let turn = i as f32 / points as f32 * std::f32::consts::TAU;
        [centre[0] + 0.5 * size[0] * turn.cos(), centre[1] + 0.5 * size[1] * turn.sin()]
    };
    (0..points).map(one).collect()
}

/// `look` at `time`. Its left is on the picture's right.
pub fn face(time: f64, look: Look) -> FaceFrame {
    // Eyes are one unit apart, X to the picture's right and Y down.
    const UNIT: f32 = 0.16;
    let bounds = [0.5 - UNIT * 1.1 / ASPECT, 0.24, UNIT * 2.2 / ASPECT, 0.52];
    let region = |points: Vec<[f32; 2]>, confidence: f32| Region {
        points: points
            .into_iter()
            .map(|p| {
                let picture = [0.5 + p[0] * UNIT / ASPECT, 0.4 + p[1] * UNIT];
                Point { picture, face: [0, 1].map(|k| (picture[k] - bounds[k]) / bounds[k + 2]) }
            })
            .collect(),
        confidence,
        precision: Vec::new(),
    };
    let away = look.yaw.abs() > 0.6;
    let lips = if away { 0.2 } else { 0.95 };
    let gap = 0.02 + 0.42 * look.open;
    let eye = 0.15 * (1.0 - 0.9 * look.blink);
    let side = |s: f32| region(ring([0.5 * s, 0.0], [0.42, eye], 8), 0.95);
    let brow = |s: f32| region((0..6).map(|i| [0.5 * s + 0.09 * (i as f32 - 2.5), -0.32 - 0.1 * look.brows]).collect(), 0.95);
    let pupil = |s: f32| region(vec![[0.5 * s, 0.0]], 0.95);
    let inner = ring([0.0, 1.15 + 0.5 * gap], [0.5, gap], 12);
    let outer = ring([0.0, 1.15 + 0.5 * gap], [0.78, gap + 0.24], 16);
    let contour: Vec<_> = (0..17).map(|i| i as f32 / 16.0 * std::f32::consts::PI).map(|a| [1.05 * a.cos(), 0.1 + (1.9 + 0.3 * look.open) * a.sin()]).collect();
    let points = Landmarks {
        all: region(Vec::new(), 0.95),
        contour: region(contour, 0.95),
        inner_lips: region(inner, lips),
        outer_lips: region(outer, lips),
        eyes: [side(1.0), side(-1.0)],
        brows: [brow(1.0), brow(-1.0)],
        pupils: [pupil(1.0), pupil(-1.0)],
        nose: region(vec![[-0.18, 0.62], [0.0, 0.7], [0.18, 0.62]], 0.95),
        nose_crest: region(vec![[0.0, 0.0], [0.0, 0.3], [0.0, 0.55]], 0.95),
        median_line: Region::default(),
    };
    FaceFrame { time, bounds, aspect: ASPECT, angles: [Some(0.0), Some(look.yaw), Some(0.0)], points }
}

/// A picture of `face`: flat colours, `size` texels of RGBA.
pub fn picture(face: &FaceFrame, size: [u32; 2]) -> Vec<u8> {
    let [w, h] = size.map(|v| v as f32);
    let [left, top, wide, high] = face.bounds;
    let lips: Vec<_> = face.points.inner_lips.points.iter().map(|p| p.picture).collect();
    let edge = |k: usize, pick: fn(f32, f32) -> f32, from: f32| lips.iter().map(|p| p[k]).fold(from, pick);
    let mouth = [edge(0, f32::min, 1.0), edge(1, f32::min, 1.0), edge(0, f32::max, 0.0), edge(1, f32::max, 0.0)];
    let mut out = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let p = [(x as f32 + 0.5) / w, (y as f32 + 0.5) / h];
            let from = [(p[0] - left - 0.5 * wide) / (0.5 * wide), (p[1] - top - 0.5 * high) / (0.5 * high)];
            let in_mouth = p[0] >= mouth[0] && p[0] <= mouth[2] && p[1] >= mouth[1] && p[1] <= mouth[3];
            let texel = match from[0] * from[0] + from[1] * from[1] <= 1.0 {
                true if in_mouth => [84, 36, 40, 255],
                true => [186, 140, 116, 255],
                false => [66, 74, 84, 255],
            };
            out.extend_from_slice(&texel);
        }
    }
    out
}

/// A hum as loud as `loud` says of each second of it.
pub fn voice(rate: u32, seconds: f64, loud: impl Fn(f64) -> f32) -> Wave {
    let one = |i: usize| {
        let t = i as f64 / f64::from(rate);
        let hum: f64 = (1..=8).map(|n| (t * 130.0 * f64::from(n) * std::f64::consts::TAU).sin() / f64::from(n)).sum();
        (hum * 0.35 * f64::from(loud(t)) * 32767.0).clamp(-32768.0, 32767.0) as i16
    };
    Wave { channels: 1, rate, pcm: (0..(seconds * f64::from(rate)) as usize).map(one).collect() }
}

/// What the camera and the microphone say, in order: the count, `seconds` of
/// a line, and `quiet` seconds after it.
pub fn heard(seconds: f64, quiet: f64) -> Vec<(Observation, Audio)> {
    let end = COUNT + seconds;
    let pcm = voice(SOUND, end + quiet, |t| if (COUNT..end).contains(&t) { spoken(t - COUNT) } else { 0.0 }).pcm;
    let each = SOUND as usize / RATE as usize;
    let one = |n: usize| {
        let time = n as f64 / RATE;
        let look = if time < end { look(time) } else { Look::default() };
        let sound = &pcm[(n * each).min(pcm.len())..((n + 1) * each).min(pcm.len())];
        let audio = Audio { time: (n * each) as f64 / f64::from(SOUND), rate: SOUND, pcm: sound.to_vec() };
        (Observation { time, duration: None, face: Some(face(time, look)) }, audio)
    };
    (0..((end + quiet) * RATE).round() as usize).map(one).collect()
}

/// A whole take of `seconds`, with the time its line starts and ends.
pub fn take(seconds: f64) -> (FaceTake, f64, f64) {
    let (observations, audio) = heard(seconds, 0.0).into_iter().unzip();
    (FaceTake { source: Source::File("made up".to_owned()), observations, audio }, COUNT, COUNT + seconds)
}
