//! Pick between overlapping takes while preserving their sources.
use serde::{Deserialize, Serialize};

use crate::envelope::{Fade, Shape};
use crate::project::Project;

/// Part of a take to hear, in project frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompPart {
    pub clip: u64,
    pub from: u64,
    pub to: u64,
}

/// Choose each part's take on their common track. Other takes in each part
/// are muted. No clip or envelope outside the parts is moved or muted.
pub fn comp(project: &mut Project, parts: &[CompPart]) -> Result<Vec<u64>, String> {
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
            let rate = next.rate;
            let part = next.clip_mut(id)?;
            part.mute = !use_this;
            if use_this {
                // Short fades at a source change avoid a step in the sample
                // values. A fade the user set on the end takes precedence.
                let fade = Fade {
                    len: (u64::from(rate) * 3 / 1000).min((to - from) / 2),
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
