//! Shots and titles as tracks.

use key_curves::Ease;

use crate::doc::{Cinematic, Shot};
use crate::timeline::{Camera, Clip, Fade, Kind, RATE, Stand, Timeline, TitleCard, Track, What};

/// The whole ticks nearest a time in seconds.
fn ticks(seconds: f32) -> u32 {
    (f64::from(seconds) * f64::from(RATE)).round() as u32
}

impl Cinematic {
    /// The timeline: the document's own, or its shots and titles as tracks.
    /// Points and flags stay where they are, and the clips name them.
    pub fn to_timeline(&self) -> Timeline {
        if let Some(t) = &self.timeline {
            return t.clone();
        }
        let mut line = Timeline::new();
        if !self.shots.is_empty() {
            let id = line.new_id();
            let mut track = Track::new(id, "Camera", Kind::Camera);
            let mut at = 0;
            for shot in &self.shots {
                let (name, stand, travel) = match shot {
                    Shot::Cut { point, travel, .. } => (
                        point.clone(),
                        Stand::Point {
                            point: point.clone(),
                        },
                        *travel,
                    ),
                    Shot::Animation {
                        source,
                        anchor,
                        keys,
                    } => (
                        source.clone(),
                        Stand::Recorded {
                            source: source.clone(),
                            anchor: anchor.clone(),
                            keys: keys.clone(),
                        },
                        0,
                    ),
                };
                let what = What::Camera(Camera::new(stand));
                let mut clip = Clip::new(line.new_id(), &name, at, shot.ticks(), what);
                if travel > 0 {
                    // The game eases a timed `camera_set`.
                    clip.fade_in = Fade {
                        ticks: travel,
                        ease: Ease::EaseInOut,
                    };
                }
                track.clips.push(clip);
                at += shot.ticks();
            }
            line.main.tracks.push(track);
        }
        if !self.titles.is_empty() {
            let id = line.new_id();
            let mut track = Track::new(id, "Titles", Kind::Title);
            for t in &self.titles {
                let [come, up, go] = t.seconds.map(ticks);
                let what = What::Title(TitleCard {
                    title: t.name.clone(),
                    text: t.text.clone(),
                });
                let mut clip = Clip::new(
                    line.new_id(),
                    &t.name,
                    t.tick,
                    (come + up + go).max(1),
                    what,
                );
                clip.fade_in.ticks = come;
                clip.fade_out.ticks = go;
                track.clips.push(clip);
            }
            track.clips.sort_by_key(|c| c.at);
            line.main.tracks.push(track);
        }
        // A title can outlast the last shot, and the cinematic doesn't.
        if line.main.content_end() != self.ticks() {
            line.main.length = Some(self.ticks());
        }
        line
    }

    /// Holds `timeline` in place of its shots and titles.
    pub fn with_timeline(&self, timeline: Timeline) -> Self {
        Self {
            titles: Vec::new(),
            shots: Vec::new(),
            timeline: Some(timeline),
            ..self.clone()
        }
    }
}
