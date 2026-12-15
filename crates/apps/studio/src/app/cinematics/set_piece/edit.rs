//! The timeline's source edits beyond a shot's length
//! (docs/apps/studio/cinematics.md, "The timeline panel"): a shot's cut style and
//! travel, a call moved to another tick, and a call put in at a tick (a
//! take's `recording_play` cue). Each gives the source with the one change,
//! as [`super::retime`] does; the editor compiles it.
//!
//! A tick on the script's own sequence is a place in its text: the
//! literal `(sleep N)` that covers it, split in two when the tick falls
//! inside it. Only the script's own sequence is edited: a call in a branch
//! or an argument, a tick after an untimed wait, and a tick inside a
//! counted sleep of an expression (`(sleep (camera_time))`, which has no
//! number to split), are refused.

use hs::cinematic::{self, Track};

use super::{COUNTED, Refused, SetPiece, Shot, indent, symbol};

/// How a shot's camera gets to its point. The game eases every timed
/// `camera_set`; the style names how the travel sits in the shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutStyle {
    /// No travel: the camera is at the point on the shot's first tick.
    Cut,
    /// The travel ends inside the shot: the camera eases in, then holds.
    Ease,
    /// The travel lasts the shot or longer: the camera is still moving
    /// when the next shot starts (the main menu's flythrough).
    Travel,
    /// `camera_set_animation*`, or a travel the source does not give as a
    /// number.
    Other,
}

impl CutStyle {
    pub const EDITABLE: [CutStyle; 3] = [CutStyle::Cut, CutStyle::Ease, CutStyle::Travel];

    pub fn name(self) -> &'static str {
        match self {
            CutStyle::Cut => "cut",
            CutStyle::Ease => "ease",
            CutStyle::Travel => "travel",
            CutStyle::Other => "other",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::EDITABLE.into_iter().find(|s| s.name().eq_ignore_ascii_case(name))
    }

    /// The style of `shot`.
    pub fn of(shot: &Shot) -> Self {
        match shot.travel {
            None => CutStyle::Other,
            Some(0) => CutStyle::Cut,
            Some(t) if t < shot.ticks => CutStyle::Ease,
            Some(_) => CutStyle::Travel,
        }
    }

    /// The travel a shot of `ticks` gets for this style, keeping `now`
    /// where it already is one of the style.
    pub fn travel(self, ticks: u32, now: Option<u32>) -> Option<u32> {
        match self {
            CutStyle::Cut => Some(0),
            CutStyle::Ease => match now {
                Some(t) if t > 0 && t < ticks => Some(t),
                _ => Some((ticks / 2).max(1)),
            },
            CutStyle::Travel => match now {
                Some(t) if t >= ticks && t > 0 => Some(t),
                _ => Some(ticks.max(1)),
            },
            CutStyle::Other => None,
        }
    }
}

/// The span of argument `arg` of the call at `span`.
fn arg_span(source: &str, span: (usize, usize), arg: usize) -> Option<(usize, usize)> {
    let forms = cinematic::parse(source.get(span.0..span.1)?).ok()?;
    let (_, args) = forms.first()?.call()?;
    let (a, b) = args.get(arg)?.span();
    Some((span.0 + a, span.0 + b))
}

/// The source with shot `shot`'s `camera_set` travelling `travel` ticks
/// (its second argument rewritten). Refused for a shot that is not a
/// `camera_set` or `camera_set_relative` with a travel argument.
pub fn set_travel(source: &str, piece: &SetPiece, shot: usize, travel: u32) -> Result<String, Refused> {
    let s = piece
        .shots
        .get(shot)
        .ok_or_else(|| format!("no shot {shot} (the cutscene has {})", piece.shots.len()))?;
    if s.travel.is_none() {
        return Err(format!(
            "shot {shot} is a {}: it has no travel to set (only camera_set and camera_set_relative do)",
            s.call
        ));
    }
    let at = arg_span(source, s.span, 1)
        .ok_or_else(|| format!("shot {shot}'s camera call has no travel argument to rewrite"))?;
    let mut out = source.to_owned();
    out.replace_range(at.0..at.1, &travel.to_string());
    Ok(out)
}

/// The source with shot `shot` in cut style `style`
/// ([`CutStyle::travel`]).
pub fn set_style(source: &str, piece: &SetPiece, shot: usize, style: CutStyle) -> Result<String, Refused> {
    let s = piece
        .shots
        .get(shot)
        .ok_or_else(|| format!("no shot {shot} (the cutscene has {})", piece.shots.len()))?;
    let travel = style
        .travel(s.ticks, s.travel)
        .ok_or_else(|| "a shot's style is cut, ease or travel".to_owned())?;
    if Some(travel) == s.travel {
        return Ok(source.to_owned());
    }
    set_travel(source, piece, shot, travel)
}

/// The byte span of the whole `(sleep N)` form whose `N` is at `n`.
fn sleep_form(source: &str, n: (usize, usize)) -> Option<(usize, usize)> {
    let open = source[..n.0].rfind('(')?;
    let close = n.1 + source[n.1..].find(')')? + 1;
    Some((open, close))
}

/// The first untimed wait on the script's own sequence at or before
/// `tick`, if any: a later place has no known time.
fn open_before(piece: &SetPiece, tick: u32) -> Option<u32> {
    piece
        .calls
        .iter()
        .filter(|c| c.top && c.track == Track::Wait.name() && c.tick <= tick)
        .map(|c| c.tick)
        .next()
}

/// The counted sleep of an expression on the script's own sequence that
/// `tick` falls inside, if any: its start and end ticks.
fn inside_counted(piece: &SetPiece, tick: u32) -> Option<(u32, u32)> {
    piece
        .calls
        .iter()
        .filter(|c| c.top && c.track == COUNTED)
        .map(|c| (c.tick, c.tick.saturating_add(c.ticks.unwrap_or(0))))
        .find(|&(start, end)| start < tick && tick < end)
}

/// The source with `text` (a statement) put on the script's own sequence
/// at `tick`: before the literal sleep that starts there, inside the one
/// that covers it (split in two), or after the last statement, with a
/// sleep to reach the tick when it is past the end.
pub fn insert_at(source: &str, piece: &SetPiece, tick: u32, text: &str) -> Result<String, Refused> {
    if let Some(at) = open_before(piece, tick) {
        return Err(format!(
            "tick {tick} is after the untimed wait at {at}: its time in the script is not known"
        ));
    }
    if let Some((start, end)) = inside_counted(piece, tick) {
        return Err(format!(
            "tick {tick} is inside the sleep on an expression from {start} to {end}: it has no number to split"
        ));
    }
    let mut sleeps: Vec<_> = piece.sleeps.iter().filter(|s| s.top).collect();
    sleeps.sort_by_key(|s| (s.tick, s.span.0));
    let mut out = source.to_owned();
    if let Some(s) = sleeps.iter().find(|s| s.tick + s.ticks > tick || (s.tick == tick && s.ticks == 0)) {
        let (open, close) = sleep_form(source, s.span).ok_or("a sleep does not close")?;
        let pad = indent(source, open).to_owned();
        if s.tick >= tick {
            out.insert_str(open, &format!("{text}\n{pad}"));
        } else {
            let a = tick - s.tick;
            let b = s.ticks - a;
            out.replace_range(open..close, &format!("(sleep {a})\n{pad}{text}\n{pad}(sleep {b})"));
        }
        return Ok(out);
    }
    // Past the last literal sleep: after the last statement on the
    // script's own sequence.
    let counted = piece
        .calls
        .iter()
        .filter(|c| c.top && c.track == COUNTED)
        .map(|c| c.tick.saturating_add(c.ticks.unwrap_or(0)));
    let end_tick = sleeps.iter().map(|s| s.tick + s.ticks).chain(counted).max().unwrap_or(0);
    let last_sleep = sleeps.last().and_then(|s| sleep_form(source, s.span)).map(|f| f.1);
    let last_call = piece.calls.iter().filter(|c| c.top).map(|c| c.span.1).max();
    let at = match (last_sleep, last_call) {
        (Some(a), Some(b)) => a.max(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => return Err("the script has no statement to put the call after".into()),
    };
    let pad = indent(source, piece.calls.iter().find(|c| c.top).map_or(at, |c| c.span.0)).to_owned();
    let gap = tick.saturating_sub(end_tick);
    let lead = if gap > 0 { format!("\n{pad}(sleep {gap})") } else { String::new() };
    out.insert_str(at, &format!("{lead}\n{pad}{text}"));
    Ok(out)
}

/// The source without the statement at `span`, with its line when the
/// line holds nothing else.
fn remove(source: &str, span: (usize, usize)) -> String {
    let (mut a, mut b) = span;
    let line_start = source[..a].rfind('\n').map_or(0, |i| i + 1);
    let line_end = source[b..].find('\n').map_or(source.len(), |i| b + i);
    if source[line_start..a].trim().is_empty() && source[b..line_end].trim().is_empty() {
        a = line_start.saturating_sub(1).min(line_start);
        if line_start == 0 {
            b = (line_end + 1).min(source.len());
        } else {
            b = line_end;
        }
    }
    let mut out = source.to_owned();
    out.replace_range(a..b, "");
    out
}

/// The source with the call at `span` moved to `tick` on the script's own
/// sequence. `reread` reads a source as a set piece again (the script's
/// name and which names are scripts are the caller's). Refused for a call
/// that is not a statement on the script's own sequence.
pub fn move_call(
    source: &str,
    piece: &SetPiece,
    span: (usize, usize),
    tick: u32,
    reread: &dyn Fn(&str) -> Result<SetPiece, String>,
) -> Result<String, Refused> {
    let c = piece
        .calls
        .iter()
        .find(|c| c.span == span)
        .ok_or_else(|| format!("no call at bytes {}..{} of the script", span.0, span.1))?;
    if !c.top {
        return Err(format!(
            "({} ...) is in a branch or an argument: only a call on the script's own sequence moves",
            c.call
        ));
    }
    if c.tick == tick {
        return Ok(source.to_owned());
    }
    let text = source[span.0..span.1].to_owned();
    let without = remove(source, span);
    let again = reread(&without)?;
    insert_at(&without, &again, tick, &text)
}

/// The statement that plays `recording` on `actor`.
pub fn recording_cue(actor: &str, recording: &str) -> Result<String, Refused> {
    let actor = symbol(actor).map_err(|_| format!("{actor:?} is not an object name a script can hold"))?;
    let recording =
        symbol(recording).map_err(|_| format!("{recording:?} is not a recording name a script can hold"))?;
    Ok(format!("(recording_play {actor} {recording})"))
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
