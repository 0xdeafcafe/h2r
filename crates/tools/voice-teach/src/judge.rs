//! Which lines are fit to learn a voice from. Everything here is measured or
//! read of the line, against the voice's other lines: a reason is a guess
//! worth a listen, and a person's tick goes over it.

/// What is measured of a line's sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heard {
    /// How far what is heard between the words is under them, in dB. Far
    /// under where nothing is heard between them.
    pub rests_db: f32,
    /// The middle pitch of what is voiced, in Hz; 0 with nothing voiced.
    pub pitch: f32,
    /// The share of what is voiced at each pitch, in [`STEPS`] steps of a
    /// sixth from [`LOWEST`].
    pub spread: [f32; STEPS],
}

/// A line to be judged.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spoken<'a> {
    /// Its words; `None` when nobody has written them down.
    pub text: Option<&'a str>,
    /// It was listened to, and nothing was heard.
    pub silent: bool,
    pub ms: u64,
    pub lufs: f64,
    /// `None` until its sound was read.
    pub heard: Option<Heard>,
}

/// Why a line is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoWords,
    Nothing,
    WrongWords,
    TwoPeople,
    SomebodyElse,
    Loud,
    Noise,
}

impl Why {
    pub fn id(self) -> &'static str {
        match self {
            Why::NoWords => "no words",
            Why::Nothing => "nothing heard",
            Why::WrongWords => "wrong words",
            Why::TwoPeople => "two people",
            Why::SomebodyElse => "somebody else",
            Why::Loud => "loud",
            Why::Noise => "noise",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Why::NoWords => "Nobody wrote down the words",
            Why::Nothing => "Nothing to hear in it",
            Why::WrongWords => "The words do not fit its length",
            Why::TwoPeople => "Two people talk",
            Why::SomebodyElse => "Sounds like somebody else",
            Why::Loud => "Much louder than the rest",
            Why::Noise => "Loud noise behind it",
        }
    }

    /// A tick can't go over it: there is nothing to learn from.
    pub fn shut(self) -> bool {
        matches!(self, Why::NoWords | Why::Nothing)
    }
}

/// The lowest pitch that is looked for, and how many steps of a sixth above
/// it there are: 60 to 440 Hz.
pub const LOWEST: f32 = 60.0;
pub const STEPS: usize = 12;
const STEP: f32 = 1.18;

/// Speech is looked at 8,000 times a second, which holds any pitch.
const RATE: usize = 8_000;
const FRAME: usize = RATE / 25;
const HOP: usize = RATE / 50;

/// Over the voice's middle loudness by this, it is a shout.
const LOUD_LU: f64 = 8.0;
/// Rests less than this under the speech are not quiet.
const NOISE_DB: f32 = 14.0;
/// A line shorter than this may have no rest in it.
const RESTS_MS: u64 = 2_500;
/// Letters a second: more can't be said, and fewer means words are missing.
const FAST: f64 = 25.0;
const SLOW: f64 = 1.5;
/// The share of a line that has to be between words before it is judged by it.
const BETWEEN: f32 = 0.06;
/// What a line with nothing between its words has.
const QUIET_DB: f32 = 90.0;
/// Steps of pitch from the voice's own that are another person's.
const FAR: usize = 3;

fn step_of(hz: f32) -> usize {
    ((hz / LOWEST).max(1.0).ln() / STEP.ln()).round().min(STEPS as f32 - 1.0) as usize
}

/// The pitch of a frame, where it is voiced.
fn pitch(frame: &[f32]) -> Option<f32> {
    let (short, long) = (RATE / 440, (RATE as f32 / LOWEST) as usize);
    let half = frame.len() - long;
    let energy = |at: usize| frame[at..at + half].iter().map(|x| x * x).sum::<f32>();
    let first = energy(0);
    if first < 1e-5 * half as f32 {
        return None;
    }
    let like: Vec<f32> = (short..=long)
        .map(|lag| {
            let same: f32 = frame[..half].iter().zip(&frame[lag..lag + half]).map(|(a, b)| a * b).sum();
            same / (first * energy(lag)).sqrt().max(1e-9)
        })
        .collect();
    let best = like.iter().copied().fold(0.0, f32::max);
    if best < 0.6 {
        return None;
    }
    // The first peak that is nearly the best: a later one is its octave.
    let at = (1..like.len() - 1).find(|&i| like[i] >= 0.88 * best && like[i] >= like[i - 1] && like[i] >= like[i + 1])?;
    Some(RATE as f32 / (short + at) as f32)
}

/// Measures a line's sound, one channel at `rate`.
pub fn measure(pcm: &[i16], rate: u32) -> Heard {
    let by = (rate as usize / RATE).max(1);
    let rate = rate as usize / by;
    // The mean of each few samples is filter enough for a pitch.
    let low: Vec<f32> =
        pcm.chunks(by).map(|c| c.iter().map(|s| f32::from(*s)).sum::<f32>() / (c.len() as f32 * 32_768.0)).collect();
    let mut levels = Vec::new();
    let mut between = Vec::new();
    let mut pitches = Vec::new();
    let mut at = 0;
    while at + FRAME <= low.len() {
        let frame = &low[at..at + FRAME];
        let power = frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32;
        let level = 10.0 * power.max(1e-10).log10();
        levels.push(level);
        match pitch(frame) {
            Some(hz) => pitches.push(hz * rate as f32 / RATE as f32),
            None => between.push(level),
        }
        at += HOP;
    }
    if levels.is_empty() {
        return Heard::default();
    }
    let share = |of: &mut Vec<f32>, at: f32| {
        of.sort_by(f32::total_cmp);
        of[((of.len() - 1) as f32 * at) as usize]
    };
    // An s or a t has no pitch either: the quieter half is what is behind.
    let rests_db = if between.len() as f32 >= BETWEEN * levels.len() as f32 {
        share(&mut levels, 0.9) - share(&mut between, 0.3)
    } else {
        QUIET_DB
    };
    let mut spread = [0.0; STEPS];
    for hz in &pitches {
        spread[step_of(*hz)] += 1.0 / pitches.len() as f32;
    }
    pitches.sort_by(f32::total_cmp);
    Heard {
        rests_db,
        pitch: pitches.get(pitches.len() / 2).copied().unwrap_or(0.0),
        spread,
    }
}

fn middle(mut of: Vec<f64>) -> Option<f64> {
    of.sort_by(f64::total_cmp);
    of.get(of.len() / 2).copied()
}

/// Somebody else's name before their words, after the first ones:
/// `Hold on. Johnson: No.`
fn another_speaks(text: &str) -> bool {
    let ends = |s: &str| s.trim_end().ends_with(['.', '!', '?', '"']);
    let mut words = text.split_whitespace().peekable();
    let mut before = String::new();
    while let Some(w) = words.next() {
        let name = w.strip_suffix(':').is_some_and(|n| n.chars().next().is_some_and(char::is_uppercase));
        if (name && ends(&before)) || (w == "-" && ends(&before) && words.peek().is_some()) {
            return true;
        }
        before = w.to_owned();
    }
    false
}

/// Why each of a voice's lines is left out; `None` for one to learn from.
pub fn judge(lines: &[Spoken<'_>]) -> Vec<Option<Why>> {
    let loud = middle(lines.iter().map(|l| l.lufs).filter(|l| l.is_finite()).collect());
    let own = middle(lines.iter().filter_map(|l| l.heard).filter(|h| h.pitch > 0.0).map(|h| f64::from(h.pitch)).collect())
        .map(|hz| step_of(hz as f32));
    lines.iter().map(|l| why(l, loud, own)).collect()
}

fn why(l: &Spoken<'_>, loud: Option<f64>, own: Option<usize>) -> Option<Why> {
    if l.silent {
        return Some(Why::Nothing);
    }
    let Some(text) = l.text.map(str::trim).filter(|t| !t.is_empty()) else { return Some(Why::NoWords) };
    let letters = text.chars().filter(|c| c.is_alphanumeric()).count() as f64;
    let each = letters / (l.ms.max(1) as f64 / 1000.0);
    if each > FAST || (each < SLOW && l.ms >= RESTS_MS) {
        return Some(Why::WrongWords);
    }
    if another_speaks(text) {
        return Some(Why::TwoPeople);
    }
    if loud.is_some_and(|m| l.lufs > m + LOUD_LU) {
        return Some(Why::Loud);
    }
    let h = l.heard?;
    if let Some(own) = own.filter(|_| h.pitch > 0.0) {
        let far: f32 = h.spread.iter().enumerate().filter(|(i, _)| i.abs_diff(own) >= FAR).map(|(_, s)| s).sum();
        if far > 0.8 {
            return Some(Why::SomebodyElse);
        }
        if far > 0.35 {
            return Some(Why::TwoPeople);
        }
    }
    (l.ms >= RESTS_MS && h.rests_db < NOISE_DB).then_some(Why::Noise)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u32 = 24_000;

    /// Speech of a kind: a buzz at `hz`, with a rest each half second.
    fn talk(hz: f32, seconds: f32, noise: f32) -> Vec<i16> {
        let mut seed = 1u32;
        (0..(AT as f32 * seconds) as usize)
            .map(|i| {
                let t = i as f32 / AT as f32;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = (seed >> 16) as f32 / 32_768.0 - 1.0;
                let voice: f32 = (1..8).map(|k| (std::f32::consts::TAU * hz * k as f32 * t).sin() / k as f32).sum();
                let on = if t.fract() * 2.0 % 1.0 < 0.75 { 1.0 } else { 0.0 };
                ((voice * on * 0.15 + hiss * noise) * 32_000.0) as i16
            })
            .collect()
    }

    fn line(text: &str, pcm: &[i16]) -> (String, u64, Heard) {
        (text.to_owned(), pcm.len() as u64 * 1000 / u64::from(AT), measure(pcm, AT))
    }

    fn judged(lines: &[(String, u64, Heard)]) -> Vec<Option<Why>> {
        let of: Vec<_> = lines
            .iter()
            .map(|(t, ms, h)| Spoken { text: Some(t), ms: *ms, lufs: -20.0, heard: Some(*h), ..Spoken::default() })
            .collect();
        judge(&of)
    }

    #[test]
    fn a_pitch_is_heard_and_not_its_octave() {
        for hz in [100.0, 150.0, 210.0, 300.0] {
            let h = measure(&talk(hz, 2.0, 0.0), AT);
            assert!((h.pitch / hz - 1.0).abs() < 0.05, "{hz}: {}", h.pitch);
            assert!(h.rests_db > 40.0, "{}", h.rests_db);
        }
        assert_eq!(measure(&[], AT), Heard::default());
        assert_eq!(measure(&[0; 24_000], AT).pitch, 0.0);
    }

    #[test]
    fn noise_and_another_voice_are_left_out() {
        let words = "Hold on, something is moving down there.";
        let mut lines: Vec<_> = (0..5).map(|_| line(words, &talk(210.0, 4.0, 0.0))).collect();
        lines.push(line(words, &talk(210.0, 4.0, 0.12)));
        lines.push(line(words, &talk(100.0, 4.0, 0.0)));
        let mut both = talk(210.0, 2.0, 0.0);
        both.extend(talk(100.0, 2.0, 0.0));
        lines.push(line(words, &both));
        let why = judged(&lines);
        assert!(why[..5].iter().all(Option::is_none), "{why:?}");
        assert_eq!(why[5..], [Some(Why::Noise), Some(Why::SomebodyElse), Some(Why::TwoPeople)]);
    }

    #[test]
    fn words_are_checked_against_the_length_and_for_a_second_name() {
        let say = |text: &'static str, ms, lufs| Spoken { text: Some(text), ms, lufs, ..Spoken::default() };
        let lines = [
            say("Wait here.", 1_000, -20.0),
            say("Hold on, Chief. I am coming.", 2_000, -21.0),
            say("There is a way out through the lower levels, but it floods twice a day.", 1_000, -20.0),
            say("No.", 6_000, -20.0),
            say("Open it. Johnson: Not yet.", 3_000, -20.0),
            say("Listen: something is there.", 2_500, -20.0),
            say("Get down!", 1_000, -9.0),
            Spoken { ms: 1_000, lufs: -20.0, ..Spoken::default() },
            Spoken { silent: true, ms: 1_000, lufs: -20.0, ..Spoken::default() },
        ];
        use Why::*;
        assert_eq!(
            judge(&lines),
            [None, None, Some(WrongWords), Some(WrongWords), Some(TwoPeople), None, Some(Loud), Some(NoWords), Some(Nothing)]
        );
        assert!(judge(&[]).is_empty());
    }
}
