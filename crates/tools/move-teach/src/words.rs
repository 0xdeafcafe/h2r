//! The numbers written on the way a thing goes, and the keys that work
//! right now.

use crate::{Footing, V3};

const LETTERS: [&str; 3] = ["X", "Y", "Z"];
/// What a move along X, Y and Z is called, and a turn about each.
const WAYS: [&str; 3] = ["Forward", "Sideways", "Up"];
const TURNS: [&str; 3] = ["Roll", "Tip", "Turn"];
/// What a size along X, Y and Z is called.
const SIZES: [&str; 3] = ["Length", "Width", "Height"];

/// What a move has done, as the number and what follows it: the signed
/// distance along `axis`, or the length of a free move.
pub fn moved(axis: Option<usize>, by: V3) -> (String, String) {
    match axis {
        Some(a) => (format!("{:+.2}", by[a.min(2)]), format!("units along {}", LETTERS[a.min(2)])),
        None => (format!("{:.2}", by.iter().map(|v| v * v).sum::<f32>().sqrt()), "units".into()),
    }
}

/// What a turn about `axis` has done.
pub fn turned(axis: usize, degrees: f32) -> (String, String) {
    let whole = (degrees - degrees.round()).abs() < 0.05;
    let number = if whole { format!("{:+.0}°", degrees) } else { format!("{degrees:+.1}°") };
    (number, TURNS[axis.min(2)].to_lowercase())
}

/// What a change of size has done: how many times what it was, and of what.
pub fn sized(axis: Option<usize>, times: f32) -> (String, String) {
    let of = axis.map_or("size", |a| SIZES[a.min(2)]);
    (format!("×{times:.2}"), of.to_lowercase())
}

/// One key as the strip shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub cap: String,
    pub word: String,
    /// Held down, or what the run is kept to.
    pub lit: bool,
    /// The axis whose colour it wears.
    pub axis: Option<usize>,
}

fn key(cap: &str, word: impl Into<String>) -> Key {
    Key { cap: cap.into(), word: word.into(), lit: false, axis: None }
}

/// The strip: what is going on and its keys, in groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub title: Option<&'static str>,
    pub groups: Vec<Vec<Key>>,
}

/// A run that keys began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Move,
    Turn,
    Size,
}

/// What is going on with the selection.
#[derive(Clone, Copy, Debug)]
pub enum State<'a> {
    /// Nothing held. `axes` when X, Y and Z would begin a run now.
    Idle { axes: Option<Run> },
    /// A run from the keys. `step` is the snap step when the run has one,
    /// and `fine` that Shift is holding it off. `feet` is what it does about
    /// the ground, for one that can.
    Running { run: Run, axis: Option<usize>, typed: &'a str, step: Option<f32>, fine: bool, feet: Option<Feet> },
    /// A handle held with the mouse. `step` is the snap step and whether
    /// the bar has it on, `flipped` while Ctrl or Cmd turns
    /// that round, and `feet` as a run's.
    Held { run: Run, axis: Option<usize>, step: Option<(f32, bool)>, flipped: bool, feet: Option<Feet> },
}

/// What a move does about the ground, and whether it can be turned to a slope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feet {
    pub on: Footing,
    pub tilts: bool,
}

fn feet_keys(feet: Option<Feet>) -> Vec<Key> {
    let Some(Feet { on, tilts }) = feet else { return Vec::new() };
    let ground = Key { lit: on.ground, ..key("F", "On the ground") };
    let slope = Key { lit: on.matches(), ..key("N", "Match the slope") };
    [Some(ground), tilts.then_some(slope)].into_iter().flatten().collect()
}

fn words(run: Run) -> [&'static str; 3] {
    match run {
        Run::Move => WAYS,
        Run::Turn => TURNS,
        Run::Size => SIZES,
    }
}

fn axis_keys(run: Run, on: Option<usize>) -> Vec<Key> {
    let words = words(run);
    (0..3).map(|a| Key { lit: on == Some(a), axis: Some(a), ..key(LETTERS[a], words[a]) }).collect()
}

fn steps(run: Run, step: f32) -> String {
    match run {
        Run::Turn => format!("{step}° steps"),
        _ => format!("{step} unit steps"),
    }
}

fn title(run: Run) -> &'static str {
    match run {
        Run::Move => "Move",
        Run::Turn => "Turn",
        Run::Size => "Size",
    }
}

/// The keys that work in `state`, and only those.
pub fn keys(state: State<'_>) -> Keys {
    match state {
        State::Idle { axes } => {
            let mut groups = vec![vec![key("G", "Move"), key("R", "Turn")]];
            if let Some(run) = axes.filter(|r| *r != Run::Size) {
                groups.push(axis_keys(run, None));
            }
            Keys { title: None, groups }
        }
        State::Running { run, axis, typed, step, fine, feet } => {
            let mut groups = Vec::new();
            if run != Run::Size {
                groups.push(axis_keys(run, axis));
            }
            groups.extend(Some(feet_keys(feet)).filter(|keys| !keys.is_empty()));
            let mut rest = Vec::new();
            if let Some(step) = step {
                rest.push(Key { lit: fine, ..key("⇧", format!("No {}", steps(run, step))) });
            }
            rest.push(Key { lit: !typed.is_empty(), ..key("0-9", if typed.is_empty() { "Type it" } else { typed }) });
            rest.push(key("↩", "Keep"));
            rest.push(key("Esc", "Put back"));
            groups.push(rest);
            Keys { title: Some(title(run)), groups }
        }
        State::Held { run, axis, step, flipped, feet } => {
            let mut held = Vec::new();
            if let Some(a) = axis {
                let words = words(run);
                held.push(Key { lit: true, axis: Some(a), ..key(LETTERS[a.min(2)], words[a.min(2)]) });
            }
            let mut rest = Vec::new();
            if let Some((step, on)) = step {
                let word = steps(run, step);
                let word = if on { format!("No {word}") } else { word };
                rest.push(Key { lit: flipped, ..key("⌘", word) });
            }
            rest.push(key("Esc", "Put back"));
            let groups = [held, feet_keys(feet), rest].into_iter().filter(|g| !g.is_empty()).collect();
            Keys { title: Some(title(run)), groups }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(k: &Keys) -> Vec<&str> {
        k.groups.iter().flatten().map(|k| k.cap.as_str()).collect()
    }

    #[test]
    fn the_numbers_read_as_drawn() {
        assert_eq!(moved(Some(0), [1.25, 0.0, 0.0]), ("+1.25".into(), "units along X".into()));
        assert_eq!(moved(None, [3.0, 4.0, 0.0]), ("5.00".into(), "units".into()));
        assert_eq!(turned(2, 45.0), ("+45°".into(), "turn".into()));
        assert_eq!(turned(0, -7.5), ("-7.5°".into(), "roll".into()));
        assert_eq!(sized(Some(2), 1.5), ("×1.50".into(), "height".into()));
        assert_eq!(sized(None, 0.25), ("×0.25".into(), "size".into()));
    }

    #[test]
    fn the_strip_shows_only_keys_that_work() {
        assert_eq!(caps(&keys(State::Idle { axes: None })), ["G", "R"]);
        assert_eq!(caps(&keys(State::Idle { axes: Some(Run::Move) })), ["G", "R", "X", "Y", "Z"]);
        let run = State::Running { run: Run::Turn, axis: Some(2), typed: "", step: Some(15.0), fine: false, feet: None };
        let k = keys(run);
        assert_eq!(caps(&k), ["X", "Y", "Z", "⇧", "0-9", "↩", "Esc"]);
        assert!(k.groups[0][2].lit && k.groups[0][2].word == "Turn");
        assert_eq!(k.groups[1][0].word, "No 15° steps");
        let held = keys(State::Held { run: Run::Move, axis: None, step: None, flipped: false, feet: Some(Feet { on: Footing { ground: true, slope: false }, tilts: true }) });
        assert_eq!(caps(&held), ["F", "N", "Esc"]);
        assert!(held.groups[0][0].lit && !held.groups[0][1].lit);
        let flag = keys(State::Held { run: Run::Move, axis: Some(1), step: None, flipped: false, feet: Some(Feet { on: Footing::default(), tilts: false }) });
        assert_eq!(caps(&flag), ["Y", "F", "Esc"], "what only faces a way has no slope to match");
    }
}
