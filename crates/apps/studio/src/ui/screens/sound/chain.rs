//! The effects of a clip, a track or the whole sound, one under another:
//! each can be turned off, changed and taken away, and stays that way until
//! it is.

use sound_edit::envelope::gain_of;
use sound_edit::fx::presets::Voice;
use sound_edit::fx::{Band, BandShape, Chain, Effect, RoomKind, SourceRange};

use super::{EVEN, Held, ask, edit};
use crate::app::mixes::{Edit, EffectOp, Whose};
use crate::ui::kit::layout::{self, Len};
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

/// The steepnesses a cut of the lows or the highs has, dB an octave.
const SLOPES: [u32; 4] = [12, 24, 36, 48];
const SLOPE_WORDS: [&str; 4] = ["Gentle", "Steeper", "Steep", "Very steep"];
const REMOVE_W: f32 = size::VALUE_ROW_INLINE;

/// What an effect is called, and what it does.
pub(super) fn words(effect: &Effect) -> (&'static str, &'static str) {
    match effect {
        Effect::Gain { .. } => ("Volume", "Louder or quieter"),
        Effect::NormalisePeak { .. } => ("Even out", "Brings its loudest point to a level"),
        Effect::NormaliseLoudness { .. } => ("Loudness", "Brings how loud it is on the whole to a level"),
        Effect::Eq { .. } => ("EQ", "Turns the lows, the middle and the highs up or down"),
        Effect::HighPass { .. } => ("Cut the lows", "Takes out what is under a pitch: rumble, wind"),
        Effect::LowPass { .. } => ("Cut the highs", "Takes out what is over a pitch, as a wall does"),
        Effect::Compressor { .. } => ("Hold it even", "Turns the loud parts down, so the quiet ones stand out"),
        Effect::Limiter { .. } => ("Hold the loudest", "Lets nothing be louder than a level"),
        Effect::Echo { .. } => ("Echo", "Says it again, quieter each time"),
        Effect::Reverb { .. } => ("Room", "Puts it in a room, with the game's own sound of one"),
        Effect::Drive { .. } => ("Overload", "Rough, as through a small speaker"),
        Effect::Pitch { .. } => ("Pitch", "Higher or lower, and as long as it was"),
        Effect::Speed { .. } => ("Longer or shorter", "Faster or slower, at the same pitch"),
        Effect::Reverse => ("Backwards", "Plays it from its end"),
        Effect::ClickRemoval { .. } => ("Remove clicks and pops", "Repairs short spikes between otherwise similar samples"),
        Effect::HumRemoval { .. } => ("Remove hum", "Removes the mains frequency and its harmonics"),
        Effect::Deesser { .. } => ("De-esser", "Tames loud high frequencies in speech"),
        Effect::NoiseGate { .. } => ("Noise gate", "Closes when the input gets quiet"),
        Effect::Chorus { .. } => ("Chorus", "Layers short, slowly varying delays"),
        Effect::Flanger { .. } => ("Flanger", "Sweeps a short delay with feedback"),
        Effect::Phaser { .. } => ("Phaser", "Sweeps the phase of a copy of the sound"),
        Effect::Tremolo { .. } => ("Tremolo", "Modulates the volume"),
        Effect::Wah { .. } => ("Wah", "Sweeps a resonant filter"),
        Effect::StereoWidth { .. } => ("Stereo width", "Changes how wide the left and right sound"),
        Effect::Mono => ("Mono", "Combines left and right"),
        Effect::DcOffsetRemoval => ("Remove DC offset", "Centres the waveform around zero"),
        Effect::Invert => ("Invert polarity", "Flips the waveform around zero"),
        Effect::Vocoder { .. } => ("Vocoder", "Shapes a synthetic carrier with the input"),
        Effect::Room { space, .. } => (match space {
            RoomKind::Small => "Small room",
            RoomKind::Large => "Large room",
            RoomKind::Cave => "Cave",
            RoomKind::Corridor => "Corridor",
        }, "Adds reflections and a reverb tail"),
        Effect::Paulstretch { .. } => ("Paulstretch", "Stretches the sound into overlapping spectral windows"),
        Effect::SlidingStretch { .. } => ("Sliding stretch", "Changes pitch and speed along the clip"),
        Effect::SampleEdit { .. } => ("Sample edit", "Applies the pencil or spectrogram change"),
        Effect::Automation { .. } => ("Effect line", "Changes the effect between the points of its line"),
        Effect::NoiseRemoval { .. } => ("Take out noise", "Takes out a steady noise, learnt where it is heard alone"),
    }
}

/// Each effect as it is added.
fn starts(rate: u32) -> [Effect; 13] {
    let band = |shape, hz: f64| Band { shape, hz: hz.max(10.0), gain_db: 0.0, q: 0.7 };
    let high = (f64::from(rate) * 0.45).clamp(20.0, 10_000.0);
    [
        Effect::Eq { bands: vec![
            band(BandShape::LowShelf, high * 0.01),
            band(BandShape::Peak, high * 0.04),
            band(BandShape::Peak, high * 0.14),
            band(BandShape::Peak, high * 0.45),
            band(BandShape::HighShelf, high),
        ] },
        Effect::HighPass { hz: 120.0, slope: 24 },
        Effect::LowPass { hz: 4_000.0, slope: 24 },
        Effect::Compressor { threshold_db: -18.0, ratio: 3.0, attack_ms: 10.0, release_ms: 120.0, knee_db: 6.0, makeup_db: 0.0 },
        Effect::Limiter { ceiling_dbfs: EVEN, release_ms: 80.0 },
        Effect::NormaliseLoudness { lufs: -18.0, ceiling_dbfs: EVEN },
        Effect::NormalisePeak { dbfs: EVEN },
        Effect::Echo { delay_ms: 250.0, feedback: 0.35, mix: 0.35 },
        Effect::Reverb { decay_s: 1.2, pre_delay_ms: 10.0, damping: 0.5, mix: 0.25 },
        Effect::Drive { db: 9.0, mix: 0.5 },
        Effect::Pitch { semitones: 2.0 },
        Effect::Speed { factor: 1.25 },
        Effect::Reverse,
    ]
}

/// One number of an effect.
struct Dial<'a> {
    id: &'static str,
    name: &'static str,
    does: &'static str,
    value: &'a mut f64,
    ends: [f32; 2],
    places: usize,
    unit: &'static str,
    /// What the field shows for 1 of the document's.
    times: f64,
}

fn dial<'a>(id: &'static str, name: &'static str, does: &'static str, value: &'a mut f64, ends: [f32; 2], places: usize, unit: &'static str) -> Dial<'a> {
    Dial { id, name, does, value, ends, places, unit, times: 1.0 }
}

fn part<'a>(id: &'static str, name: &'static str, does: &'static str, value: &'a mut f64) -> Dial<'a> {
    Dial { times: 100.0, ..dial(id, name, does, value, [0.0, 100.0], 0, "%") }
}

/// The numbers of `effect`, to be changed in place.
fn dials(effect: &mut Effect) -> Vec<Dial<'_>> {
    const LEVEL: [f32; 2] = [-60.0, 0.0];
    match effect {
        Effect::Gain { db } => vec![dial("by", "By", "How much louder or quieter", db, [-60.0, 24.0], 1, "dB")],
        Effect::NormalisePeak { dbfs } => vec![dial("to", "To", "0 is the most a file can hold", dbfs, LEVEL, 1, "dB")],
        Effect::NormaliseLoudness { lufs, ceiling_dbfs } => vec![
            dial("to", "To", "How loud it is on the whole", lufs, [-70.0, 0.0], 1, "LUFS"),
            dial("under", "Loudest at most", "No point of it goes over this", ceiling_dbfs, LEVEL, 1, "dB"),
        ],
        Effect::Eq { bands } => bands
            .iter_mut()
            .enumerate()
            .flat_map(|(n, b)| {
                let (name, ids) = match (b.shape, n) {
                    (BandShape::LowShelf, _) => ("Lows", ["low-by", "low-hz"]),
                    (BandShape::HighShelf, _) => ("Highs", ["high-by", "high-hz"]),
                    (BandShape::Peak, 0) => ("Middle", ["peak-by", "peak-hz"]),
                    (BandShape::Peak, 1) => ("Middle", ["mid-by", "mid-hz"]),
                    (BandShape::Peak, 2) => ("Middle", ["next-by", "next-hz"]),
                    (BandShape::Peak, _) => ("Middle", ["upper-by", "upper-hz"]),
                };
                [dial(ids[0], name, "How much louder or quieter these are", &mut b.gain_db, [-24.0, 24.0], 1, "dB"), dial(ids[1], "At", "The pitch it is from, or round", &mut b.hz, [20.0, 20_000.0], 0, "Hz")]
            })
            .collect(),
        Effect::HighPass { hz, .. } => vec![dial("hz", "Under", "What is lower than this goes", hz, [20.0, 8_000.0], 0, "Hz")],
        Effect::LowPass { hz, .. } => vec![dial("hz", "Over", "What is higher than this goes", hz, [100.0, 20_000.0], 0, "Hz")],
        Effect::Compressor { threshold_db, ratio, attack_ms, release_ms, makeup_db, .. } => vec![
            dial("over", "Over", "What is louder than this is turned down", threshold_db, LEVEL, 1, "dB"),
            dial("ratio", "To one part in", "How much of what is over is left", ratio, [1.0, 20.0], 1, ""),
            dial("attack", "Takes hold in", "How soon it turns a loud part down", attack_ms, [0.0, 200.0], 0, "ms"),
            dial("release", "Lets go in", "How soon it is back as it was", release_ms, [0.0, 1_000.0], 0, "ms"),
            dial("makeup", "Then louder by", "Makes up for what it took", makeup_db, [0.0, 24.0], 1, "dB"),
        ],
        Effect::Limiter { ceiling_dbfs, release_ms } => vec![
            dial("under", "At most", "0 is the most a file can hold", ceiling_dbfs, LEVEL, 1, "dB"),
            dial("release", "Lets go in", "How soon it is back as it was", release_ms, [0.0, 1_000.0], 0, "ms"),
        ],
        Effect::Echo { delay_ms, feedback, mix } => vec![
            dial("delay", "Apart", "The time from one to the next", delay_ms, [1.0, 2_000.0], 0, "ms"),
            Dial { ends: [0.0, 95.0], ..part("feedback", "Each is", "How loud each is to the one before", feedback) },
            part("mix", "Heard", "How much of the echo is heard", mix),
        ],
        Effect::Reverb { decay_s, pre_delay_ms, damping, mix } => vec![
            dial("decay", "Rings for", "How long it takes to die away", decay_s, [0.1, 10.0], 1, "s"),
            dial("before", "Begins after", "How far off the walls are", pre_delay_ms, [0.0, 300.0], 0, "ms"),
            part("damping", "Soft walls", "How much sooner the highs die than the lows", damping),
            part("mix", "Heard", "How much of the room is heard", mix),
        ],
        Effect::Drive { db, mix } => vec![dial("by", "By", "How far it is overloaded", db, [0.0, 40.0], 1, "dB"), part("mix", "Heard", "How much of it is heard", mix)],
        Effect::Pitch { semitones } => vec![dial("by", "By", "Twelve are an octave", semitones, [-24.0, 24.0], 1, "semitones")],
        // Shown as its length: longer is slower.
        Effect::Speed { factor } => vec![dial("times", "Times as fast", "2 is half as long", factor, [0.25, 4.0], 2, "")],
        Effect::ClickRemoval { threshold } => vec![Dial { ends: [0.1, 100.0], ..part("threshold", "Threshold", "How far a spike must stand out to be repaired", threshold) }],
        Effect::Deesser { hz, threshold_db, reduction_db } => vec![
            dial("hz", "Crossover", "Where the high band starts", hz, [500.0, 12_000.0], 0, "Hz"),
            dial("threshold", "Threshold", "How loud the high band can be", threshold_db, LEVEL, 1, "dB"),
            dial("reduction", "Reduction", "How far the high band can be turned down", reduction_db, [0.0, 48.0], 1, "dB"),
        ],
        Effect::NoiseGate { threshold_db, attack_ms, release_ms } => vec![
            dial("threshold", "Threshold", "How loud the input needs to be", threshold_db, [-96.0, 0.0], 1, "dB"),
            dial("attack", "Opens in", "How quickly the gate opens", attack_ms, [0.1, 200.0], 1, "ms"),
            dial("release", "Closes in", "How quickly the gate closes", release_ms, [1.0, 1000.0], 0, "ms"),
        ],
        Effect::Chorus { rate_hz, depth, mix }
        | Effect::Phaser { rate_hz, depth, mix }
        | Effect::Wah { rate_hz, depth, mix } => vec![
            dial("rate", "Rate", "Modulation cycles each second", rate_hz, [0.02, 30.0], 2, "Hz"),
            part("depth", "Depth", "How far the modulation goes", depth),
            part("mix", "Heard", "How much of the effect is heard", mix),
        ],
        Effect::Flanger { rate_hz, depth, feedback, mix } => vec![
            dial("rate", "Rate", "Modulation cycles each second", rate_hz, [0.02, 30.0], 2, "Hz"),
            part("depth", "Depth", "How far the delay moves", depth),
            Dial { ends: [-85.0, 85.0], ..part("feedback", "Feedback", "How much of the delay feeds back into itself", feedback) },
            part("mix", "Heard", "How much of the effect is heard", mix),
        ],
        Effect::Tremolo { rate_hz, depth } => vec![
            dial("rate", "Rate", "Modulation cycles each second", rate_hz, [0.02, 30.0], 2, "Hz"),
            part("depth", "Depth", "How far the volume falls", depth),
        ],
        Effect::StereoWidth { width } => vec![
            dial("width", "Width", "Zero is mono and one is the original stereo width", width, [0.0, 2.0], 2, ""),
        ],
        Effect::Vocoder { carrier_hz, mix } => vec![
            dial("carrier", "Carrier", "The pitch of the synthetic carrier", carrier_hz, [40.0, 1000.0], 0, "Hz"),
            part("mix", "Heard", "How much of the effect is heard", mix),
        ],
        Effect::Room { mix, .. } => vec![part("mix", "Heard", "How much of the effect is heard", mix)],
        Effect::Paulstretch { ratio, window_ms, .. } => vec![
            dial("ratio", "Length", "The new length as a multiple of the original", ratio, [1.0, 20.0], 2, "×"),
            dial("window", "Window", "How much sound the effect analyses at a time", window_ms, [20.0, 1500.0], 0, "ms"),
        ],
        Effect::SlidingStretch { start_speed, end_speed, start_semitones, end_semitones } => vec![
            dial("start-speed", "Start speed", "Speed at the beginning", start_speed, [0.25, 4.0], 2, "×"),
            dial("end-speed", "End speed", "Speed at the end", end_speed, [0.25, 4.0], 2, "×"),
            dial("start-pitch", "Start pitch", "Pitch change at the beginning", start_semitones, [-24.0, 24.0], 1, "semitones"),
            dial("end-pitch", "End pitch", "Pitch change at the end", end_semitones, [-24.0, 24.0], 1, "semitones"),
        ],
        Effect::Reverse | Effect::HumRemoval { .. } | Effect::Mono | Effect::DcOffsetRemoval
        | Effect::Invert | Effect::SampleEdit { .. } | Effect::Automation { .. } => Vec::new(),
        Effect::NoiseRemoval { reduce_db, sensitivity_db, .. } => vec![
            dial("by", "Down by", "How far the noise is turned down", reduce_db, [0.0, 40.0], 0, "dB"),
            dial("over", "Keep over", "How far over the noise a sound must be to stay", sensitivity_db, [0.0, 24.0], 0, "dB"),
        ],
    }
}

/// How steep a cut is.
fn slope(effect: &mut Effect) -> Option<&mut u32> {
    match effect {
        Effect::HighPass { slope, .. } | Effect::LowPass { slope, .. } => Some(slope),
        _ => None,
    }
}

/// The effects `chain` of `whose`, as rows, and a button that adds one.
/// `noise` is where a noise is heard alone, or why there is none.
pub(super) fn draw(cx: &mut Cx<'_, '_>, id: u64, whose: Whose, chain: &Chain, noise: Result<SourceRange, &str>, held: &mut Held) {
    let ui = cx.ui;
    let on = |op: EffectOp| Edit::Effect { on: whose, op };
    let key = match whose {
        Whose::Clip(_) => "clip",
        Whose::Track(_) => "track",
        Whose::Mix => "mix",
    };
    for (slot_index, slot) in chain.slots.iter().enumerate() {
        let (name, does) = words(&slot.effect);
        let at = format!("sound-fx-{key}-{slot_index}");
        let tip = Tip::new(name, does);
        let mut lit = slot.on;
        let mut gone = false;
        land::property(ui, &at, tip, None, |w| {
            layout::across(ui, [w, size::FIELD], &[Len::REST, Len::Is(REMOVE_W)], space::FIELD, |n, cell| {
                if n == 0 {
                    if button::toggle(ui, &format!("{at}-on"), &Tip::new(if lit { "On" } else { "Off" }, does), &mut lit, false, None) {
                        ask(cx, id, on(EffectOp::Set { index: slot_index, effect: None, on: Some(lit) }));
                    }
                } else {
                    gone = Button::new(&format!("{at}-gone"), "Remove", "Takes it away").width(cell.width()).beside_field().show(ui);
                }
            });
        });
        if gone {
            ask(cx, id, on(EffectOp::Remove(slot_index)));
            return;
        }
        if slot.on {
            parameters(cx, id, whose, slot_index, &slot.effect, held);
        }
    }
    let list = format!("##sound-fx-{key}-list");
    land::acts(ui, |w| {
        if Button::new(&format!("sound-fx-{key}-add"), "Add an effect", "Heard after those that are there").icon(Icon::Add).width(w).show(ui) {
            menu::open_below(ui, &list, false);
        }
        if let Some(_list) = menu::popup(ui, &list) {
            add(cx, id, whose, noise);
        }
    });
}

pub(super) fn parameters(cx: &mut Cx<'_, '_>, id: u64, whose: Whose, slot_index: usize, effect: &Effect, held: &mut Held) {
    let ui = cx.ui;
    let at = format!("sound-fx-{whose:?}-{slot_index}");
    let mut now = effect.clone();
    let mut changed = false;
    for (n, d) in dials(&mut now).into_iter().enumerate() {
        let mut shown = (*d.value * d.times) as f32;
        let field = format!("{at}-{}-{n}", d.id);
        let tip = Tip::new(d.name, d.does);
        if land::number(ui, &field, tip, shown, &mut shown, |f| f.ends(d.ends).step((d.ends[1] - d.ends[0]) / 400.0, d.places).unit(d.unit)) {
            *d.value = f64::from(shown) / d.times;
            changed = true;
        }
    }
    if let Some(slope) = slope(&mut now) {
        let tip = Tip::new("How steep", "How soon past it nothing is left");
        let was = SLOPES.iter().position(|s| s == slope).unwrap_or(0);
        let mut picked = None;
        let field = format!("{at}-slope");
        land::property(ui, &field, tip, None, |w| picked = Combo::new(&field, tip, SLOPE_WORDS[was], w).choose(ui, &SLOPE_WORDS, was));
        if let Some(to) = picked {
            *slope = SLOPES[to];
            changed = true;
        }
    }
    if changed {
        let op = EffectOp::Set { index: slot_index, effect: Some(now), on: None };
        cx.actions.push(edit(id, Edit::Effect { on: whose, op }, Some(held.run())));
    }
}

/// The rows that add an effect.
pub(super) fn add(cx: &mut Cx<'_, '_>, id: u64, whose: Whose, noise: Result<SourceRange, &str>) {
    let ui = cx.ui;
    let clip = matches!(whose, Whose::Clip(_));
    let one = |effect| Edit::Effect { on: whose, op: EffectOp::Add { effect, at: None } };
    let rate = cx.app.mixes.get(id).map(|mix| mix.rate()).unwrap_or_default();
    for effect in starts(rate) {
        let (name, does) = words(&effect);
        // On a track they would play when the picture says otherwise.
        let moves = matches!(effect, Effect::Speed { .. } | Effect::Reverse);
        let off = (moves && !clip).then_some("Pick a clip for this one: a track's clips would not be heard where they show");
        if MenuRow::new(&format!("sound-fx-{}", effect.name()), name).does(does).off(off).show(ui) {
            ask(cx, id, one(effect));
        }
    }
    let sample = noise.as_ref().ok().cloned();
    if MenuRow::new("sound-fx-noise", "Take out noise").does("Learns the noise in the stretch that is picked").off(noise.err()).show(ui)
        && let Some(sample) = sample
    {
        ask(cx, id, one(Effect::NoiseRemoval { sample, reduce_db: 18.0, sensitivity_db: 6.0, smooth_bins: 3 }));
    }
    menu::rule(ui);
    for voice in Voice::ALL {
        let (name, does) = match voice {
            Voice::Radio => ("Over a radio", "Narrow, squashed and a little rough"),
            Voice::Helmet => ("From inside a helmet", "Dull, close and ringing"),
        };
        if MenuRow::new(&format!("sound-fx-{}", voice.name()), name).does(does).icon(Icon::Headset).show(ui) {
            ask(cx, id, Edit::Effect { on: whose, op: EffectOp::Lay(voice.chain()) });
        }
    }
}

/// Bring the whole sound's loudest point under what a file can hold.
pub(super) fn even(cx: &mut Cx<'_, '_>, id: u64) {
    let Ok(mix) = cx.app.mixes.get(id) else { return };
    let project = mix.project();
    // The volume after the effects counts too.
    let effect = Effect::NormalisePeak { dbfs: (EVEN - project.gain_db).min(0.0) };
    let last = project.effects.slots.len().checked_sub(1).filter(|n| matches!(project.effects.slots[*n].effect, Effect::NormalisePeak { .. }));
    let op = match last {
        Some(index) => EffectOp::Set { index, effect: Some(effect), on: Some(true) },
        None => EffectOp::Add { effect, at: None },
    };
    ask(cx, id, Edit::Effect { on: Whose::Mix, op });
}

/// How much of a sound is heard at gain `heard`, in words.
pub(super) fn says_heard(heard: f64) -> String {
    match heard {
        h if h <= gain_of(-60.0) => "Not heard".into(),
        h if h >= 1.0 => "At its loudest".into(),
        h => format!("{:.0} dB quieter", -20.0 * h.log10()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_starts_as_one_that_plays_and_inside_its_fields() {
        for mut effect in starts(48_000) {
            effect.check().unwrap();
            assert!(!words(&effect).0.is_empty());
            let mut ids = std::collections::BTreeSet::new();
            for d in dials(&mut effect) {
                let shown = (*d.value * d.times) as f32;
                assert!((d.ends[0]..=d.ends[1]).contains(&shown), "{} {shown}", d.name);
                assert!(ids.insert(d.id), "{} twice", d.id);
            }
        }
    }

    #[test]
    fn the_ends_of_every_field_are_ones_the_sound_takes() {
        for effect in starts(48_000) {
            let count = dials(&mut effect.clone()).len();
            for n in 0..count {
                for end in 0..2 {
                    let mut e = effect.clone();
                    let mut all = dials(&mut e);
                    *all[n].value = f64::from(all[n].ends[end]) / all[n].times;
                    drop(all);
                    e.check().unwrap();
                }
            }
        }
    }

    #[test]
    fn how_much_is_heard_is_in_words() {
        assert_eq!([0.0, 0.5, 1.0].map(says_heard), ["Not heard", "6 dB quieter", "At its loudest"]);
    }
}
