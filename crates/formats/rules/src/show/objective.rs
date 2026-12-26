//! One team's objective HUD for the clients: the state `objective`,
//! `objective_mark`, `meter` and `countdown` set
//! ([`crate::vm::Objective`]), as one cue a team.
//!
//! The payload is a head (the team in the low 4 bits, then a bit each for a
//! line, a gauge and a clock), the marks' kinds (2 bits each, 0 for none),
//! then what is there: the line's index (`u16`), each mark's zone number
//! (`u16`, [`zone_number`]), the gauge's two numbers and the ticks left on
//! the clock.

use super::{CueError, Reader, zone_number, zone_of};
use crate::ty::MAX_TEAMS;
use crate::vm::{MAX_OBJECTIVE_MARKS, MarkKind, Objective};

const TEXT: u8 = 1 << 4;
const METER: u8 = 1 << 5;
const CLOCK: u8 = 1 << 6;

/// A team's objective as it stands when the cue is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectiveCue {
    pub team: u8,
    /// The state with its clock left out: a client counts `left` from its
    /// own tick.
    pub shown: Objective,
    /// Ticks left on the clock; none when no clock runs.
    pub left: Option<u32>,
}

impl ObjectiveCue {
    /// `o` as `team`'s cue at `tick`. A mark over anything but a zone has no
    /// word on the wire and is left out.
    pub fn of(team: u8, o: &Objective, tick: u32) -> ObjectiveCue {
        let mut marks = [None; MAX_OBJECTIVE_MARKS];
        for (to, mark) in marks.iter_mut().zip(o.marked().filter(|&(zone, _)| zone_number(zone).is_some())) {
            *to = Some(mark);
        }
        ObjectiveCue { team, shown: Objective { marks, ends: None, ..*o }, left: o.left(tick) }
    }

    /// The state on a client at its own tick `now`.
    pub fn at(&self, now: u32) -> Objective {
        Objective { ends: self.left.map(|left| now.saturating_add(left)), ..self.shown }
    }

    pub(super) fn encode(&self) -> Result<Vec<u8>, CueError> {
        if usize::from(self.team) >= MAX_TEAMS {
            return Err(CueError::BadTeam(self.team));
        }
        let o = &self.shown;
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        let mut kinds = 0;
        let mut zones = Vec::with_capacity(2 * MAX_OBJECTIVE_MARKS);
        for (i, (zone, kind)) in o.marked().enumerate() {
            kinds |= kind.code() << (2 * i);
            zones.extend(zone_number(zone).ok_or(CueError::BadZone(zone))?.to_le_bytes());
        }
        let head = self.team | bit(o.text.is_some(), TEXT) | bit(o.meter.is_some(), METER);
        let mut out = vec![head | bit(self.left.is_some(), CLOCK), kinds];
        out.extend(o.text.iter().flat_map(|t| t.to_le_bytes()));
        out.extend(zones);
        if let Some((value, of)) = o.meter {
            out.extend(value.to_le_bytes());
            out.extend(of.to_le_bytes());
        }
        out.extend(self.left.iter().flat_map(|t| t.to_le_bytes()));
        Ok(out)
    }

    /// Reads [`ObjectiveCue::encode`]'s bytes, the line checked against the
    /// blob's string table.
    pub(super) fn decode(bytes: &[u8], strings: &[String]) -> Result<ObjectiveCue, CueError> {
        let mut r = Reader(bytes);
        let (head, mut kinds) = (r.u8()?, r.u8()?);
        let team = head & 0xf;
        if usize::from(team) >= MAX_TEAMS {
            return Err(CueError::BadTeam(team));
        }
        let mut shown = Objective::default();
        if head & TEXT != 0 {
            let text = r.u16()?;
            if usize::from(text) >= strings.len() {
                return Err(CueError::BadText(text));
            }
            shown.text = Some(text);
        }
        for i in 0..MAX_OBJECTIVE_MARKS {
            let Some(kind) = MarkKind::from_code(i32::from(kinds & 3)) else { break };
            kinds >>= 2;
            let number = r.u16()?;
            if number >= 0x1000 {
                return Err(CueError::BadObjective);
            }
            let zone = zone_of(number);
            if shown.marked().any(|(z, _)| z == zone) {
                return Err(CueError::DuplicateWall(zone));
            }
            shown.marks[i] = Some((zone, kind));
        }
        if kinds != 0 || head >> 7 != 0 {
            return Err(CueError::BadObjective);
        }
        if head & METER != 0 {
            let (value, of) = (r.i32()?, r.i32()?);
            if of <= 0 || !(0..=of).contains(&value) {
                return Err(CueError::BadObjective);
            }
            shown.meter = Some((value, of));
        }
        let left = if head & CLOCK != 0 { Some(r.i32()? as u32) } else { None };
        if !r.0.is_empty() {
            return Err(CueError::TrailingBytes);
        }
        Ok(ObjectiveCue { team, shown, left })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Cue, MAX_CUE_BYTES, OBJECTIVE, VOLUME_BASE, ZONE_BASE};
    use super::*;

    fn full() -> Objective {
        let mut o = Objective { text: Some(1), meter: Some((10, 40)), ends: Some(900), ..Objective::default() };
        for (i, mark) in o.marks.iter_mut().enumerate() {
            let kind = if i == 1 { MarkKind::Defend } else { MarkKind::Attack };
            *mark = Some((ZONE_BASE | (7 + i as u32), kind));
        }
        o
    }

    fn strings() -> Vec<String> {
        vec!["unused".into(), "Hold the gate".into()]
    }

    /// The largest fits a cue, and a client has the host's line, marks and
    /// gauge with a clock that ends as far ahead of its own tick.
    #[test]
    fn a_teams_objective_is_the_same_on_a_client() {
        let sent = ObjectiveCue::of(3, &full(), 600);
        assert_eq!(sent.left, Some(300));
        let cue = Cue::Objective(sent);
        let bytes = cue.encode().unwrap();
        assert!(bytes.len() <= MAX_CUE_BYTES, "{} bytes", bytes.len());
        assert_eq!(cue.kind(), OBJECTIVE);
        assert_eq!(Cue::decode(OBJECTIVE, &bytes, &strings()), Ok(cue));
        assert_eq!(sent.at(612), Objective { ends: Some(912), ..full() });
        // Nothing set is a cue too: it clears the team's HUD.
        let none = Cue::Objective(ObjectiveCue::of(3, &Objective::default(), 600));
        assert_eq!(Cue::decode(OBJECTIVE, &none.encode().unwrap(), &strings()), Ok(none));
    }

    #[test]
    fn a_mark_that_is_no_zone_is_left_out() {
        let mut o = Objective::default();
        o.marks[0] = Some((0x4001_0002, MarkKind::Attack));
        o.marks[1] = Some((ZONE_BASE | 2, MarkKind::Defend));
        o.marks[2] = Some((VOLUME_BASE | 2, MarkKind::Attack));
        let sent = ObjectiveCue::of(0, &o, 0);
        let zones = [(ZONE_BASE | 2, MarkKind::Defend), (VOLUME_BASE | 2, MarkKind::Attack)];
        assert_eq!(sent.shown.marked().collect::<Vec<_>>(), zones);
        let cue = Cue::Objective(sent);
        assert_eq!(Cue::decode(OBJECTIVE, &cue.encode().unwrap(), &[]), Ok(cue));
    }

    #[test]
    fn what_no_host_sends_is_refused() {
        let bytes = Cue::Objective(ObjectiveCue::of(3, &full(), 600)).encode().unwrap();
        let read = |b: &[u8]| Cue::decode(OBJECTIVE, b, &strings()).unwrap_err();
        for cut in 0..bytes.len() {
            assert_eq!(read(&bytes[..cut]), CueError::Truncated, "cut at {cut}");
        }
        assert_eq!(read(&[&bytes[..], &[0]].concat()), CueError::TrailingBytes);
        assert_eq!(read(&[9, 0]), CueError::BadTeam(9));
        assert_eq!(read(&[1 << 7, 0]), CueError::BadObjective, "an unknown bit");
        assert_eq!(read(&[0, 0b100]), CueError::BadObjective, "a mark after a gap");
        assert_eq!(read(&[TEXT, 0, 2, 0]), CueError::BadText(2));
        assert_eq!(read(&[0, 0b101, 7, 0, 7, 0]), CueError::DuplicateWall(ZONE_BASE | 7));
        assert_eq!(read(&[0, 1, 0, 0x10]), CueError::BadObjective, "a zone past the last");
        assert_eq!(read(&[METER, 0, 5, 0, 0, 0, 4, 0, 0, 0]), CueError::BadObjective, "over its whole");
    }
}
