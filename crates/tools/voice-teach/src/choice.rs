//! What a person chose for a voice: the ticks that go over what was judged,
//! the lines it says at each point, and how long it learns. Kept beside the
//! voice's lines as `teach.json`.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::judge::Why;

/// The file, in the voice's folder.
pub const FILE: &str = "teach.json";

/// What it says at each point until something else is typed: a plain line, a
/// question and a shout.
pub const SAY: [&str; 3] =
    ["Hold on, Chief. Something is moving down there.", "Which one of them has the key?", "Get down! Get down now!"];

/// How often it is heard, unless a person says.
pub const EVERY: u64 = 200;
/// What the lengths can be.
pub const STEPS: std::ops::RangeInclusive<u64> = 50..=5_000;
pub const EVERIES: std::ops::RangeInclusive<u64> = 50..=1_000;
/// The longest line it says, in letters.
pub const LONGEST: usize = 200;

/// The steps for so many lines: about once over them, 400 or 600, which is
/// two or three points to hear.
pub fn steps_for(lines: usize) -> u64 {
    if lines <= 400 { 400 } else { 600 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    /// By a line's id: ticked, or not. A line that is not here is as judged.
    pub ticks: BTreeMap<String, bool>,
    pub say: [String; 3],
    pub steps: Option<u64>,
    pub every: Option<u64>,
}

impl Default for Choices {
    fn default() -> Self {
        Choices { ticks: BTreeMap::new(), say: SAY.map(str::to_owned), steps: None, every: None }
    }
}

/// The lines that are ticked, of all there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    pub lines: usize,
    pub of: usize,
    pub ms: u64,
}

impl Choices {
    /// Reads what [`Choices::text`] wrote. What is left out is the default.
    pub fn read(text: &str) -> Result<Choices, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut c = Choices::default();
        let ticks = v["ticks"].as_object().into_iter().flatten();
        c.ticks = ticks.filter_map(|(id, on)| Some((id.clone(), on.as_bool()?))).collect();
        for (to, from) in c.say.iter_mut().zip(v["say"].as_array().into_iter().flatten()) {
            if let Some(line) = from.as_str().filter(|l| say_fits(l).is_ok()) {
                *to = line.to_owned();
            }
        }
        c.steps = v["steps"].as_u64().filter(|n| STEPS.contains(n));
        c.every = v["every"].as_u64().filter(|n| EVERIES.contains(n));
        Ok(c)
    }

    pub fn text(&self) -> String {
        json!({"ticks": self.ticks, "say": self.say, "steps": self.steps, "every": self.every}).to_string()
    }

    /// Whether the line `id` is learnt from.
    pub fn on(&self, id: &str, why: Option<Why>) -> bool {
        match why {
            Some(w) if w.shut() => false,
            _ => self.ticks.get(id).copied().unwrap_or(why.is_none()),
        }
    }

    /// Ticks the line `id` or not. What was judged of it is not written down.
    pub fn tick(&mut self, id: &str, why: Option<Why>, on: bool) -> Result<(), String> {
        if let Some(w) = why.filter(|w| on && w.shut()) {
            return Err(format!("{}, so there is nothing to learn from", w.words()));
        }
        if on == why.is_none() {
            self.ticks.remove(id);
        } else {
            self.ticks.insert(id.to_owned(), on);
        }
        Ok(())
    }

    /// Counts what is ticked of `lines`: a line's id, how it was judged and
    /// how long it is.
    pub fn ready<'a>(&self, lines: impl IntoIterator<Item = (&'a str, Option<Why>, u64)>) -> Ready {
        lines.into_iter().fold(Ready::default(), |mut r, (id, why, ms)| {
            r.of += 1;
            if self.on(id, why) {
                r.lines += 1;
                r.ms += ms;
            }
            r
        })
    }

    pub fn steps(&self, lines: usize) -> u64 {
        self.steps.unwrap_or_else(|| steps_for(lines))
    }

    /// How often it is heard: never more than once over the whole of it.
    pub fn every(&self, lines: usize) -> u64 {
        self.every.unwrap_or(EVERY).min(self.steps(lines))
    }
}

/// Whether `line` can be one of those it says each time.
pub fn say_fits(line: &str) -> Result<(), String> {
    let line = line.trim();
    match line.chars().count() {
        0 => Err("Type a line for it to say".into()),
        n if n > LONGEST => Err(format!("That is {n} letters. {LONGEST} is the most")),
        _ if line.starts_with('#') || line.contains(['\n', '\r']) => Err("One line, which does not begin with #".into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_goes_over_what_was_judged_but_not_over_a_line_with_no_words() {
        let mut c = Choices::default();
        assert!(c.on("a", None) && !c.on("b", Some(Why::Noise)));
        c.tick("a", None, false).unwrap();
        c.tick("b", Some(Why::Noise), true).unwrap();
        assert!(!c.on("a", None) && c.on("b", Some(Why::Noise)));
        assert!(c.tick("c", Some(Why::NoWords), true).unwrap_err().contains("nothing to learn from"));
        let lines = [("a", None, 2_000), ("b", Some(Why::Noise), 3_000), ("c", Some(Why::NoWords), 9_000)];
        assert_eq!(c.ready(lines), Ready { lines: 1, of: 3, ms: 3_000 });
        // As judged again, nothing is written down of them.
        c.tick("a", None, true).unwrap();
        c.tick("b", Some(Why::Noise), false).unwrap();
        assert!(c.ticks.is_empty());
    }

    #[test]
    fn what_was_chosen_is_read_back_and_nonsense_is_not() {
        let mut c = Choices { steps: Some(800), every: Some(100), ..Choices::default() };
        c.say[1] = "Is it open?".into();
        c.tick("a", None, false).unwrap();
        assert_eq!(Choices::read(&c.text()).unwrap(), c);
        assert_eq!(Choices::read("{}").unwrap(), Choices::default());
        let odd = Choices::read(r##"{"steps": 7, "every": 9999, "say": ["", "# no", 4], "ticks": {"a": 1}}"##).unwrap();
        assert_eq!(odd, Choices::default());
        assert!(Choices::read("no").is_err());
    }

    #[test]
    fn it_is_heard_at_least_twice_and_never_past_its_end() {
        let c = Choices::default();
        assert_eq!((c.steps(40), c.steps(900), c.every(40)), (400, 600, 200));
        let short = Choices { steps: Some(100), ..Choices::default() };
        assert_eq!(short.every(40), 100);
        assert!(say_fits("Hold on.").is_ok() && say_fits(" ").is_err() && say_fits(&"a".repeat(201)).is_err());
    }
}
