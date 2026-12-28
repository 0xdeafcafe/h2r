//! **Match the sound**: a mouth that runs behind its sound is moved to where
//! the sound is, by as far as the two are apart ([`sound_edit::lag`]). The
//! line in front is moved by [`super::Act::MatchSound`]; the lines picked in
//! the list are moved one a frame, each by its own distance, and are one step
//! of Undo ([`super::super::together`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use map::TagId;
use sound_edit::lag;

use super::super::art_reads::is_reading;
use super::super::audition::wave_of;
use super::super::{App, frame};
use super::{Sheet, Showing, Take, leaf, refused, secs};

/// Why there is nothing to move.
pub(crate) const MATCHES: &str = "The mouth and the sound already match";
const LABEL: &str = "match the mouths to their sound";

/// `0.37 s earlier`.
pub(crate) fn moved(by: i32) -> String {
    format!("{:.2} s {}", secs(f64::from(by.unsigned_abs())), if by < 0 { "later" } else { "earlier" })
}

/// Lines whose mouths are being moved, and what came of those that were.
#[derive(Default)]
pub(super) struct Matching {
    /// The next is the last.
    left: Vec<TagId>,
    /// The first step made: the others go with it.
    first: Option<u64>,
    /// How far each line went.
    moved: Vec<i32>,
    already: usize,
    failed: Vec<(String, String)>,
}

impl Matching {
    fn said(&self) -> Result<String, String> {
        let mut parts = Vec::new();
        if let (Some(least), Some(most)) = (self.moved.iter().min(), self.moved.iter().max()) {
            let far = if least == most { moved(*most) } else { format!("{} to {}", moved(*least), moved(*most)) };
            parts.push(format!("Moved {}, {far}", frame::plural(self.moved.len(), "mouth", "mouths")));
        }
        if self.already > 0 {
            parts.push(format!("{} already matched", frame::plural(self.already, "line", "lines")));
        }
        if let Some((name, why)) = self.failed.first() {
            let more = self.failed.len() - 1;
            let beside = if more == 0 { String::new() } else { format!(", and {more} more") };
            parts.push(format!("{name} was left as it is: {why}{beside}"));
        }
        let said = parts.join(". ");
        if self.moved.is_empty() { Err(said) } else { Ok(said) }
    }
}

/// What was done to a line.
enum Did {
    Moved { by: i32, steps: Vec<u64> },
    Matched,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// How many ticks the mouth in front is behind its sound, or why that
    /// cannot be told. Worked out once for a curve.
    pub(crate) fn lips_behind(&mut self, s: &Showing) -> Result<i32, String> {
        if let Some((id, take, curve, behind)) = &self.lips.behind
            && (*id, *take) == (s.id, s.take)
            && *curve == s.curve
        {
            return behind.clone();
        }
        let clip = match self.sound_clip(s.id, s.take.0, s.take.1).map_err(refused) {
            Ok(clip) => clip,
            Err(why) => return Err(why),
        };
        let behind = lag::behind(&wave_of(&clip), &s.curve);
        self.lips.behind = Some((s.id, s.take, s.curve.clone(), behind.clone()));
        behind
    }

    /// Whether picked lines are still being moved.
    pub(crate) fn lips_matching(&self) -> bool {
        self.lips.matching.is_some()
    }

    /// Move the mouth of each of `lines` to its sound: a line a call of
    /// [`Self::lips_match_step`].
    pub(crate) fn lips_match(&mut self, lines: &BTreeSet<TagId>) {
        self.lips.let_go();
        self.lips.keys.clear();
        self.lips.matching = Some(Matching { left: lines.iter().rev().copied().collect(), ..Matching::default() });
    }

    /// The next of those lines. Whether one is left; a line that is still on
    /// its way from the disc is asked for again.
    pub(crate) fn lips_match_step(&mut self) -> bool {
        let Some(mut all) = self.lips.matching.take() else { return false };
        // Undone while they went: the rest stay as they are.
        if all.first.is_some_and(|step| !self.sound_mouth_made(step)) {
            return false;
        }
        let Some(&id) = all.left.last() else {
            self.lips.said = Some(all.said());
            return false;
        };
        let front = self.lips_sound();
        let did = self.lips_match_line(id);
        // The page draws the one in front from what is loaded.
        if let Some(front) = front.filter(|front| *front != id) {
            let _here = self.sound_info(front);
        }
        match did {
            Err(why) if is_reading(&why) => {
                self.lips.matching = Some(all);
                return true;
            }
            Err(why) => {
                let name = self.shown_tags().tag(id).map(|t| leaf(&t.name).to_owned()).unwrap_or_default();
                all.failed.push((name, why));
            }
            Ok(Did::Matched) => all.already += 1,
            Ok(Did::Moved { by, steps }) => {
                all.moved.push(by);
                for step in steps {
                    let first = *all.first.get_or_insert(step);
                    self.together.add(first, step, LABEL);
                }
            }
        }
        all.left.pop();
        self.lips.matching = Some(all);
        true
    }

    /// Move every mouth sound `id` has to its sound.
    fn lips_match_line(&mut self, id: TagId) -> Result<Did, String> {
        // All is worked out before any is moved, so that a take that is on
        // its way leaves the line whole.
        let mut to_move = Vec::new();
        let mut why = None;
        let takes = self.lips_takes(id)?;
        for &(range, permutation) in &takes {
            let Some(curve) = self.sound_mouth(id, range, permutation).map_err(refused)?.filter(|c| c.iter().any(|open| *open != 0)) else { continue };
            let clip = self.sound_clip(id, range, permutation).map_err(refused)?;
            match lag::behind(&wave_of(&clip), &curve) {
                Ok(by) => {
                    self.sound_mouth_open(id, range, permutation).map_err(refused)?;
                    to_move.push(((range, permutation), curve, by));
                }
                Err(e) => why = Some(e),
            }
        }
        if to_move.is_empty() {
            return Err(why.unwrap_or_else(|| "It has no mouth".to_owned()));
        }
        let (mut most, mut steps) = (0, Vec::new());
        for (take, curve, by) in to_move.into_iter().filter(|(.., by)| *by != 0) {
            self.lips_move_take(id, take, &curve, by)?;
            steps.extend(self.sound_mouth_step(id));
            if by.abs() > i32::abs(most) {
                most = by;
            }
        }
        Ok(if steps.is_empty() { Did::Matched } else { Did::Moved { by: most, steps } })
    }

    fn lips_move_take(&mut self, id: TagId, (range, permutation): Take, curve: &[u8], by: i32) -> Result<(), String> {
        // The sheet goes along when it is this curve's: its keys stay keys.
        let own = self.mouth_sheet(id, range, permutation).filter(|s| s.curve().is_ok_and(|c| c == curve));
        let sheet = own.map(|s| {
            let mut sheet = Sheet::clone(&s);
            sheet.earlier(by).map(|()| sheet)
        });
        let sheet = sheet.transpose()?;
        let curve = match &sheet {
            Some(sheet) => sheet.curve()?,
            None => lag::earlier(curve, by),
        };
        self.sound_mouth_put(id, range, permutation, &curve, sheet.map(Arc::new), None).map(|_| ()).map_err(refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_of_many_lines_is_said_in_words() {
        assert_eq!((moved(11), moved(-6)), ("0.37 s earlier".to_owned(), "0.20 s later".to_owned()));
        let all = Matching { moved: vec![11, 12, 11], already: 1, failed: vec![("x05_0010_mir".into(), "It has no mouth".into())], ..Matching::default() };
        assert_eq!(all.said().unwrap(), "Moved 3 mouths, 0.37 s earlier to 0.40 s earlier. 1 line already matched. x05_0010_mir was left as it is: It has no mouth");
        let none = Matching { already: 2, ..Matching::default() };
        assert_eq!(none.said().unwrap_err(), "2 lines already matched");
    }
}
