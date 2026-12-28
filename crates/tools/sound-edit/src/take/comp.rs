//! Pick between overlapping takes while preserving their sources.
use serde::{Deserialize, Serialize};

use crate::envelope::{Fade, Shape};
use crate::pool::Pool;
use crate::project::{Clip, Project, Ripple};

/// Part of a take to hear, in project frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompPart {
    pub clip: u64,
    pub from: u64,
    pub to: u64,
}

/// Placing a comp keeps the relative timing of its chosen parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompSettings {
    pub join_frames: u64,
    pub quiet_joins: bool,
    pub match_loudness: bool,
    /// The destination track and the first part's frame, if either changes.
    pub place: Option<(u64, u64)>,
    /// Drop muted alternatives under the chosen parts when this is set.
    pub discard_unused: bool,
}

/// Select, join and place the parts as one change.
pub fn place_comp(project: &mut Project, source: &Pool, parts: &[CompPart], settings: CompSettings) -> Result<Vec<u64>, String> {
    let mut next = project.clone();
    let mut parts = parts.to_vec();
    parts.sort_unstable_by_key(|part| part.from);
    if settings.quiet_joins {
        quiet_joins(&next, source, &mut parts)?;
    }
    let chosen = comp_with(&mut next, &parts, settings.join_frames)?;
    for pair in chosen.windows(2) {
        let (left, right) = (next.clip(pair[0])?, next.clip(pair[1])?);
        if left.end() == right.at {
            let join = settings.join_frames.min(left.frames() / 2).min(right.frames() / 2);
            if join > 0 {
                if left.fade_out.is_none() {
                    next.clip_mut(pair[0])?.fade_out = Fade::new(join, Shape::Smooth);
                }
                if next.clip(pair[1])?.fade_in.is_none() {
                    next.clip_mut(pair[1])?.fade_in = Fade::new(join, Shape::Smooth);
                }
            }
        }
    }
    if settings.match_loudness && chosen.len() > 1 {
        match_loudness(&mut next, source, &chosen)?;
    }
    if settings.discard_unused {
        let track = next.tracks.iter_mut().find(|track| track.clips.iter().any(|clip| clip.id == chosen[0]))
            .ok_or("The comp needs a track")?;
        track.clips.retain(|clip| !clip.take || !clip.mute || !parts.iter().any(|part| clip.at < part.to && part.from < clip.end()));
        next.drop_unused_sources();
    }
    if let Some((track, at)) = settings.place {
        let origin = next.tracks.iter().position(|t| t.clips.iter().any(|clip| clip.id == chosen[0]))
            .ok_or("The comp needs a source track")?;
        let target = next.tracks.iter().position(|t| t.id == track).ok_or("Choose a destination track")?;
        let delta = i128::from(at) - i128::from(next.clip(chosen[0])?.at);
        let by = i64::try_from(delta).map_err(|_| "The comp would move too far along the timeline")?;
        next.move_clips(&chosen, by, target as i64 - origin as i64, Ripple::Off)?;
    }
    *project = next;
    Ok(chosen)
}

fn quiet_joins(project: &Project, pool: &Pool, parts: &mut [CompPart]) -> Result<(), String> {
    let radius = u64::from(project.rate) / 125;
    for index in 1..parts.len() {
        let (left, right) = (parts[index - 1], parts[index]);
        if left.to != right.from || left.clip == right.clip || left.from >= left.to || right.from >= right.to {
            continue;
        }
        let (l, r) = (project.clip(left.clip)?, project.clip(right.clip)?);
        let (Some(a), Some(b)) = (pool.get(&l.source), pool.get(&r.source)) else {
            return Err("The sources are still being read".into());
        };
        let min = right.from.saturating_sub(radius).max(left.from.saturating_add(1)).max(l.at.saturating_add(1)).max(r.at);
        let max = right.from.saturating_add(radius).min(right.to.saturating_sub(1)).min(l.end()).min(r.end().saturating_sub(1));
        let position = |clip: &Clip, frame: u64| clip.from.saturating_add(frame.saturating_sub(clip.at)) as usize;
        let energy = |frame: u64| a.frame(position(l, frame - 1)).into_iter().chain(b.frame(position(r, frame))).map(|s| s * s).sum::<f32>();
        if let Some(join) = (min..=max).min_by(|&a, &b| energy(a).total_cmp(&energy(b)).then_with(|| a.abs_diff(right.from).cmp(&b.abs_diff(right.from)))) {
            parts[index - 1].to = join;
            parts[index].from = join;
        }
    }
    Ok(())
}

fn match_loudness(project: &mut Project, pool: &Pool, chosen: &[u64]) -> Result<(), String> {
    use audio::meter::{SILENCE_DB, measure_f32};
    let mut levels = Vec::with_capacity(chosen.len());
    for &id in chosen {
        let clip = project.clip(id)?;
        let sound = pool.get(&clip.source).ok_or("The sources are still being read")?;
        let channels = sound.channels();
        let range = clip.from as usize * channels..(clip.from + clip.len) as usize * channels;
        let samples = sound.samples().get(range).ok_or("A part goes outside its take")?;
        let level = measure_f32(samples, channels as u16, sound.rate());
        if level.lufs <= SILENCE_DB {
            return Err("A chosen part is too quiet to match its loudness".into());
        }
        levels.push(level.lufs + clip.gain_db);
    }
    // Keep headroom by bringing the other parts down to the quietest one.
    let quietest = levels.iter().copied().fold(f64::INFINITY, f64::min);
    for (&id, loudness) in chosen.iter().zip(levels) {
        project.clip_mut(id)?.gain_db += quietest - loudness;
    }
    Ok(())
}

/// Choose each part's take on their common track. Other takes in each part
/// are muted. No clip or envelope outside the parts is moved or muted.
pub fn comp(project: &mut Project, parts: &[CompPart]) -> Result<Vec<u64>, String> {
    let frames = u64::from(project.rate) * 3 / 1000;
    comp_with(project, parts, frames)
}

/// Choose the parts and fade the selected edges over at most `join_frames`.
pub fn comp_with(
    project: &mut Project,
    parts: &[CompPart],
    join_frames: u64,
) -> Result<Vec<u64>, String> {
    if !(1..=128).contains(&parts.len()) {
        return Err("choose from one to 128 parts for the comp".into());
    }
    let mut parts = parts.to_vec();
    parts.sort_by_key(|part| part.from);
    if parts.windows(2).any(|p| p[0].to > p[1].from) {
        return Err("the parts of a comp cannot overlap".into());
    }
    let track = project
        .tracks
        .iter()
        .find(|t| t.clips.iter().any(|c| c.id == parts[0].clip && c.take))
        .ok_or("choose a recorded take for each part")?;
    for part in &parts {
        let clip = track
            .clips
            .iter()
            .find(|c| c.id == part.clip && c.take)
            .ok_or("all the takes for a comp must be on the same track")?;
        if part.from >= part.to || part.from < clip.at || part.to > clip.end() {
            return Err(format!(
                "the part from {} to {} is outside take {}",
                part.from, part.to, part.clip
            ));
        }
    }
    let track = track.id;
    let mut next = project.clone();
    let mut chosen = vec![0; parts.len()];
    let originals: Vec<_> = next
        .track(track)?
        .clips
        .iter()
        .filter(|c| c.take)
        .cloned()
        .collect();
    for original in originals {
        let mut id = original.id;
        for (i, pick) in parts.iter().enumerate() {
            let from = pick.from.max(original.at);
            let to = pick.to.min(original.end());
            if from >= to {
                continue;
            }
            if original.frames() != original.len {
                return Err(
                    "a take with a different speed must be rendered before it can be comped".into(),
                );
            }
            if next.clip(id)?.at < from {
                id = next.split(id, from)?;
            }
            let after = if next.clip(id)?.end() > to {
                Some(next.split(id, to)?)
            } else {
                None
            };
            let use_this = original.id == pick.clip;
            let part = next.clip_mut(id)?;
            part.mute = !use_this;
            if use_this {
                // Short fades at a source change avoid a step in the sample
                // values. A fade the user set on the end takes precedence.
                let fade = Fade {
                    len: join_frames.min((to - from) / 2),
                    shape: Shape::Smooth,
                };
                if from > original.at && part.fade_in.is_none() {
                    part.fade_in = fade;
                }
                if to < original.end() && part.fade_out.is_none() {
                    part.fade_out = fade;
                }
                chosen[i] = id;
            }
            let Some(after) = after else { break };
            id = after;
        }
    }
    *project = next;
    Ok(chosen)
}

/// Split the clips under a punch at the edges of the recorded part and
/// make the covered pieces takes. Once the new take is in place those
/// pieces are muted and can be picked again like any other take.
pub fn punch(project: &mut Project, track: u64, from: u64, to: u64) -> Result<(), String> {
    let ids = punch_clips(project, track, from, to)?;
    for mut id in ids {
        if project.clip(id)?.at < from {
            id = project.split(id, from)?;
        }
        if project.clip(id)?.end() > to {
            project.split(id, to)?;
        }
        project.clip_mut(id)?.take = true;
    }
    Ok(())
}

/// The clips a punch would cover, checked before the microphone records it.
pub fn punch_clips(project: &Project, track: u64, from: u64, to: u64) -> Result<Vec<u64>, String> {
    if from >= to {
        return Err("the punch must end after it starts".into());
    }
    project
        .track(track)?
        .clips
        .iter()
        .filter(|c| c.at < to && c.end() > from)
        .map(|c| {
            if c.frames() != c.len {
                Err(
                    "a clip with a different speed must be rendered before recording over it"
                        .into(),
                )
            } else {
                Ok(c.id)
            }
        })
        .collect()
}
