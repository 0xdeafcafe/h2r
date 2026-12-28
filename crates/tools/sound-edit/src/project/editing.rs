//! Labels and timeline changes that operate on several clips at once.
use std::collections::BTreeSet;
use std::ops::Range;

use super::{Edge, Mark, On, Project, Ripple, Selection, scale};
use crate::fx::{Chain, Effect};
use crate::pool::Audio;

impl Project {
    /// Set a label's text and ends together. Equal ends are a point label.
    pub fn set_label(
        &mut self,
        id: Option<u64>,
        from: u64,
        to: u64,
        text: &str,
    ) -> Result<u64, String> {
        if from > to {
            return Err("the label ends before it starts".into());
        }
        let Some(id) = id else {
            return Ok(self.add_label(from, to, text));
        };
        let mark = self.mark_mut(id)?;
        mark.from = from;
        mark.to = to;
        text.clone_into(&mut mark.text);
        self.tidy();
        Ok(id)
    }

    /// The pieces named by the labels, in timeline order. A point starts a
    /// piece ending at the next distinct label start, or the end of the mix.
    /// An empty list selects every label.
    pub fn label_spans(&self, ids: &[u64]) -> Result<Vec<(Mark, Range<u64>)>, String> {
        let ids: BTreeSet<_> = ids.iter().copied().collect();
        if let Some(id) = ids
            .iter()
            .find(|&&id| !self.marks.iter().any(|m| m.id == id))
        {
            return Err(format!("no label {id}"));
        }
        let end = self.end();
        let mut labels: Vec<_> = self.marks.iter().collect();
        labels.sort_by_key(|m| (m.from, m.to, m.id));
        let mut next = end;
        let mut at = end;
        let mut spans = Vec::new();
        for mark in labels.into_iter().rev() {
            if mark.from < at {
                next = at;
                at = mark.from;
            }
            if !ids.is_empty() && !ids.contains(&mark.id) {
                continue;
            }
            let to = if mark.from == mark.to { next } else { mark.to };
            if mark.from >= to || to > end {
                return Err(format!(
                    "label {:?} is outside the sound or empty",
                    mark.text
                ));
            }
            spans.push((mark.clone(), mark.from..to));
        }
        if spans.is_empty() {
            return Err("there are no labels to export".into());
        }
        spans.reverse();
        Ok(spans)
    }

    /// Copies `on` after itself `copies` times, on its own tracks.
    pub fn repeat_audio(
        &mut self,
        on: &On,
        copies: usize,
        ripple: Ripple,
    ) -> Result<Vec<u64>, String> {
        if !(1..=1000).contains(&copies) {
            return Err("repeat makes 1 to 1000 copies".into());
        }
        let sel = match on {
            On::Range(sel) => sel.clone(),
            On::Clips(ids) => self.span_of(ids)?,
        };
        let rows = self.rows_of(&sel)?;
        let held = self.copy_on(on)?;
        let count = held.rows().iter().map(Vec::len).sum::<usize>();
        if count == 0 {
            return Err("there is no sound to repeat".into());
        }
        if count.saturating_mul(copies) > 100_000 {
            return Err("a single repeat can make up to 100,000 clips".into());
        }
        let len = held.frames();
        let extra = len
            .checked_mul(copies as u64)
            .ok_or("the repeated sound is too long")?;
        let timeline = self
            .end()
            .max(sel.to)
            .max(self.marks.iter().map(|m| m.to).max().unwrap_or(0))
            .max(self.loop_points.map_or(0, |l| l.to));
        timeline
            .checked_add(extra)
            .ok_or("the repeated sound is too long")?;

        let labels = if self
            .tracks
            .iter()
            .enumerate()
            .all(|(i, t)| t.clips.is_empty() || rows.contains(&i))
        {
            self.marks
                .iter()
                .filter(|m| sel.from <= m.from && m.from < sel.to && m.to <= sel.to)
                .cloned()
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if ripple != Ripple::Off {
            self.split_tracks(&sel.tracks, sel.to)?;
            self.open(&rows, sel.to, extra, ripple);
        }

        let mut made = Vec::with_capacity(count * copies);
        for copy in 0..copies {
            let at = sel.to + copy as u64 * len;
            for (&row, clips) in rows.iter().zip(held.rows()) {
                for clip in clips {
                    let mut clip = clip.clone();
                    clip.id = self.id();
                    clip.at += at;
                    made.push(clip.id);
                    self.tracks[row].clips.push(clip);
                }
            }
            for mark in &labels {
                let id = self.id();
                self.marks.push(Mark {
                    id,
                    from: at + (mark.from - sel.from),
                    to: at + (mark.to - sel.from),
                    text: mark.text.clone(),
                });
            }
        }
        self.tidy();
        Ok(made)
    }

    /// Align the chosen heads or tails at `at` without changing lengths.
    pub fn align_clips(&mut self, clips: &[u64], edge: Edge, at: u64) -> Result<(), String> {
        if clips.is_empty() {
            return Err("pick clips to align".into());
        }
        let placements = clips
            .iter()
            .map(|&id| {
                let frames = self.clip(id)?.frames();
                let start = match edge {
                    Edge::Start => Some(at),
                    Edge::End => at.checked_sub(frames),
                };
                let start = start.ok_or("a clip would start before the sound")?;
                start
                    .checked_add(frames)
                    .ok_or("a clip would end outside the timeline")?;
                Ok((id, start))
            })
            .collect::<Result<Vec<_>, String>>()?;
        self.move_labels_with_clips(|id, previous| {
            placements
                .iter()
                .find(|&&(clip, _)| clip == id)
                .map_or(0, |&(_, next)| i128::from(next) - i128::from(previous))
        });
        for (id, start) in placements {
            self.clip_mut(id)?.at = start;
        }
        self.tidy();
        Ok(())
    }

    /// Split the clips on `tracks` at both edges of each quiet stretch.
    /// What was quiet stays, as separate editable clips.
    pub fn split_at_quiet(
        &mut self,
        selection: &Selection,
        quiet: &[Range<u64>],
    ) -> Result<(), String> {
        self.rows_of(selection)?;
        let edges: BTreeSet<_> = quiet
            .iter()
            .flat_map(|span| [span.start, span.end])
            .filter(|&edge| selection.from < edge && edge < selection.to)
            .collect();
        for edge in edges {
            self.split_tracks(&selection.tracks, edge)?;
        }
        Ok(())
    }

    /// Leave `keep` frames in each quiet stretch at most. Work back from
    /// the end so earlier coordinates stay valid as time closes up.
    pub fn shorten_quiet(
        &mut self,
        selection: &Selection,
        quiet: &[Range<u64>],
        keep: u64,
    ) -> Result<(), String> {
        self.rows_of(selection)?;
        let mut previous = selection.from;
        for span in quiet {
            if span.start < previous || span.start >= span.end || span.end > selection.to {
                return Err("quiet stretches must be inside the selection in time order".into());
            }
            previous = span.end;
        }
        for span in quiet
            .iter()
            .rev()
            .filter(|span| span.end - span.start > keep)
        {
            let from = span.start + keep / 2;
            let to = span.end - (keep - keep / 2);
            let take = Selection {
                from,
                to,
                tracks: selection.tracks.clone(),
            };
            self.delete(&take, Ripple::Tracks)?;
        }
        Ok(())
    }
}

/// A run of whole frames with every channel at or below `threshold_db`.
/// Keep the scanner across blocks so a long quiet stretch is found once.
pub struct QuietScan {
    limit: f32,
    minimum: u64,
    at: u64,
    start: Option<u64>,
    found: Vec<Range<u64>>,
}

impl QuietScan {
    pub fn new(from: u64, threshold_db: f64, minimum: u64) -> Result<Self, String> {
        if !(-120.0..=0.0).contains(&threshold_db) || minimum == 0 {
            return Err("silence needs a level from -120 to 0 dB and a positive length".into());
        }
        Ok(Self {
            limit: 10.0f64.powf(threshold_db / 20.0) as f32,
            minimum,
            at: from,
            start: None,
            found: Vec::new(),
        })
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) {
        for [left, right] in frames {
            if left.abs().max(right.abs()) <= self.limit {
                self.start.get_or_insert(self.at);
            } else {
                self.close();
            }
            self.at += 1;
        }
    }

    fn close(&mut self) {
        if let Some(start) = self
            .start
            .take()
            .filter(|&start| self.at - start >= self.minimum)
        {
            self.found.push(start..self.at);
        }
    }

    pub fn finish(mut self) -> Vec<Range<u64>> {
        self.close();
        self.found
    }
}

/// Find a zero crossing in either direction. A stereo cut prefers where
/// both sides are close to zero, avoiding cancellation in the channel sum.
pub fn zero_crossing(audio: &Audio, at: usize, reach: usize) -> usize {
    let from = at.saturating_sub(reach).max(1);
    let to = at
        .saturating_add(reach)
        .min(audio.frames().saturating_sub(1));
    let crossing = |a: f32, b: f32| a != b && (a <= 0.0 && b >= 0.0 || a >= 0.0 && b <= 0.0);
    (from..=to)
        .filter_map(|i| {
            let [l0, r0] = audio.frame(i - 1);
            let [l1, r1] = audio.frame(i);
            (crossing(l0, l1) || crossing(r0, r1))
                .then_some((i, (l0.abs() + l1.abs()).max(r0.abs() + r1.abs())))
        })
        .min_by(|(a, x), (b, y)| {
            x.total_cmp(y)
                .then_with(|| a.abs_diff(at).cmp(&b.abs_diff(at)))
        })
        .map_or(at, |(i, _)| i)
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;

impl Project {
    /// Move labels only where every clip they touch is moving by the same
    /// amount. A label shared with a stationary or differently moved clip
    /// stays at its project time.
    pub(super) fn move_labels_with_clips(&mut self, delta: impl Fn(u64, u64) -> i128) {
        for mark in &mut self.marks {
            let touches = |clip: &&super::Clip| {
                if mark.from == mark.to {
                    clip.at <= mark.from && mark.from <= clip.end()
                } else {
                    clip.at < mark.to && mark.from < clip.end()
                }
            };
            let mut offsets = self
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .filter(touches)
                .map(|c| delta(c.id, c.at));
            if let Some(first) = offsets.next()
                && first != 0
                && offsets.all(|other| other == first)
            {
                let shift =
                    |at: u64| (i128::from(at) + first).clamp(0, i128::from(u64::MAX)) as u64;
                mark.from = shift(mark.from);
                mark.to = shift(mark.to);
            }
        }
    }

    /// A stretch moves labels through it and what comes after it, when
    /// there is only one track with sound to which they can belong.
    pub(super) fn stretch_labels(&mut self, row: usize, start: u64, was: u64, now: u64) {
        if self
            .tracks
            .iter()
            .enumerate()
            .any(|(i, t)| i != row && !t.clips.is_empty())
        {
            return;
        }
        let place = |at: u64| {
            if at >= was {
                now.saturating_add(at - was)
            } else if at > start {
                start + scale(at - start, now - start, was - start)
            } else {
                at
            }
        };
        for mark in &mut self.marks {
            mark.from = place(mark.from);
            mark.to = place(mark.to);
        }
    }
}

/// Keep time-local edits aligned when a clip is trimmed or split.
pub(super) fn part_effects(chain: &Chain, source_frames: u64, from: u64, to: u64) -> Chain {
    if !chain.slots.iter().any(|s| {
        matches!(
            &s.effect,
            Effect::SampleEdit { .. } | Effect::Automation { .. }
        )
    }) {
        return chain.clone();
    }

    let mut frames = source_frames;
    let lengths: Vec<_> = chain
        .slots
        .iter()
        .map(|slot| {
            let before = frames;
            if slot.on {
                // Use the same length calculation as the mixer.
                frames = Chain {
                    slots: vec![slot.clone()],
                }
                .frames(frames);
            }
            (before, frames)
        })
        .collect();
    if from == 0 && to == frames {
        return chain.clone();
    }

    let mut a = from;
    let mut b = to;
    let mut output = Vec::with_capacity(chain.slots.len());
    for (slot, (before, after)) in chain.slots.iter().zip(lengths).rev() {
        let mut slot = slot.clone();
        if let Effect::SampleEdit { edit } = &mut slot.effect {
            let Some(part) = edit.part(a, b) else {
                continue;
            };
            *edit = part;
        } else if let Effect::Automation { offset, .. } = &mut slot.effect {
            *offset = offset.saturating_add(a);
        } else if slot.on {
            if slot.effect == Effect::Reverse {
                (a, b) = (after.saturating_sub(b), after.saturating_sub(a));
            } else if before != after {
                (a, b) = (scale(a, before, after), scale(b, before, after));
            }
        }
        output.push(slot);
    }
    output.reverse();
    Chain { slots: output }
}
