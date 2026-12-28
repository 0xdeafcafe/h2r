//! What is wrong with a clip, in words, with the frame it is at and what
//! puts it right: a foot that slides, a joint past its limit, a jump where
//! the clip goes round, a moment outside it, a clip too big to save. The
//! Clip screen's Check and `anim.check` say the same.

use std::sync::Arc;

use anim_edit::graph::{CHANGE_POINTS, EVENTS, Event, What};
use anim_edit::{AnimDoc, Body, Bone, ClipEdit, ClipKind, Node};
use serde::Serialize;

use super::bench::{self, Act, Showing};
use super::{AnimError, node_label};
use crate::app::App;
use crate::app::art_reads::is_reading;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// It cannot be saved, or a part of it never plays.
    Problem,
    /// It will be seen.
    Warning,
    /// Only seen when the clip is used a certain way.
    Note,
}

/// One thing found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub level: Level,
    /// `the left foot slides at 41`.
    pub words: String,
    /// What it means, a sentence.
    pub more: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<usize>,
    /// What puts it right, for `clip.do`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Act>,
}

/// What was found in a clip, and what it takes on the disc.
#[derive(Clone, Debug, Default)]
pub struct Findings {
    pub list: Vec<Found>,
    /// Its keys as Save writes them, in bytes.
    pub size: Option<usize>,
}

/// The clip the last [`Findings`] were of: its document, its revision and
/// the model.
pub(super) type Of = (u64, u64, Option<String>);

/// A foot this far under the ground is seen, in world units: 6 cm.
const UNDER: f32 = 0.02;
/// A joint this far past its limit is seen, in degrees.
const PAST: f32 = 1.0;
/// The ends of a clip may differ by this much before going round jumps:
/// degrees, and world units.
const JUMP: (f32, f32) = (10.0, 0.05);

/// A bone as a person says it: `the left foot`, or its own name.
pub(crate) fn part_words(nodes: &[Node], node: usize) -> String {
    let name = node_label(nodes, node);
    let low = name.to_ascii_lowercase();
    let side = match () {
        () if low.contains("left") || low.starts_with("l_") || low.contains(" l ") => "left ",
        () if low.contains("right") || low.starts_with("r_") || low.contains(" r ") => "right ",
        () => return name,
    };
    let part = ["foot", "hand", "toe"].into_iter().find(|p| low.contains(p));
    part.map_or(name, |part| format!("the {side}{part}"))
}

/// `left foot`, for a moment of the graph's own.
pub(crate) fn event_words(event: i16) -> String {
    match usize::try_from(event).ok().and_then(|n| EVENTS.get(n)) {
        Some(&"primary_key") => "key moment 1".to_owned(),
        Some(&"secondary_key") => "key moment 2".to_owned(),
        Some(name) => name.replace('_', " "),
        None => match CHANGE_POINTS.iter().position(|point| *point == event) {
            Some(n) => format!("change point {}", char::from(b'A' + n as u8)),
            None => format!("moment {event}"),
        },
    }
}

/// The moments outside a clip of `frames`.
fn outside(events: &[Event], frames: usize) -> Vec<Found> {
    let last = frames.saturating_sub(1);
    let out = events.iter().filter(|e| !usize::try_from(e.frame).is_ok_and(|f| f <= last));
    out.map(|e| {
        let what = match &e.what {
            What::Frame(n) => event_words(*n),
            What::Sound { .. } => "a sound".to_owned(),
            What::Effect(_) => "an effect".to_owned(),
        };
        Found {
            level: Level::Problem,
            words: format!("{what} is at {}, outside the clip", e.frame),
            more: format!("The clip ends at {last}, so it never comes."),
            frame: Some(last),
            node: None,
            fix: Some(Act::MoveMoment { list: e.what.list(), index: e.index, frame: last }),
        }
    })
    .collect()
}

/// Where the clip jumps as it goes round: the bone that jumps most.
fn seam(doc: &AnimDoc, check: &anim_edit::Check) -> Option<Found> {
    let frames = doc.frames();
    let far = |n: &anim_edit::NodeCheck| (n.rotation.to_degrees() / JUMP.0).max(n.translation / JUMP.1);
    let worst = check.loop_seam.iter().max_by(|a, b| far(a).total_cmp(&far(b))).filter(|n| frames > 2 && far(n) > 1.0)?;
    let who = part_words(doc.nodes(), worst.node);
    let by = if worst.rotation.to_degrees() / JUMP.0 >= worst.translation / JUMP.1 {
        format!("{:.0} degrees", worst.rotation.to_degrees())
    } else {
        format!("{:.2} units", worst.translation)
    };
    Some(Found {
        level: Level::Note,
        words: format!("{who} jumps {by} where it goes round"),
        more: "Its last frame is not where its first one starts. That only shows when the clip repeats.".to_owned(),
        frame: Some(frames - 1),
        node: Some(worst.node),
        fix: Some(Act::Edit { edit: ClipEdit::Loop { over: (frames / 4).clamp(1, 8), travel: true } }),
    })
}

fn kind_of(name: &str) -> ClipKind {
    match name {
        "overlay" => ClipKind::Overlay,
        "replacement" => ClipKind::Replacement,
        _ => ClipKind::Base,
    }
}

impl App {
    /// What is wrong with document `doc` worn by `model`, the worst first.
    pub(crate) fn anim_found(&mut self, doc: u64, model: Option<&str>) -> Result<Findings, AnimError> {
        let tag = self.anim_doc_tag(doc)?;
        let clip = self.anim_doc_clip(doc)?;
        let kind = kind_of(self.anim_doc_info(doc)?.kind);
        let overlay = kind == ClipKind::Overlay;
        let rest = self.anim_rest(doc, model)?.map(|r| r.1);
        // A clip of the graph whose movement does not read is checked as
        // one that stays in place.
        let steps = clip.and_then(|i| self.anim_movement(tag, i).ok()).unwrap_or_default();
        let travel = bench::travel(&steps);
        let check = self.anim_check(doc, model)?;
        let events = clip.and_then(|i| Some(self.anim_graph(tag).ok()?.clips.get(i)?.events.clone())).unwrap_or_default();
        let doc = self.anim_doc(doc)?;
        let mut list = outside(&events, doc.frames());
        let size = match anim_edit::encode(doc, kind) {
            Ok(made) => Some(made.bytes.len()),
            Err(why) => {
                list.push(Found { level: Level::Problem, words: "it is too big to save".to_owned(), more: why, frame: None, node: None, fix: Some(Act::Fewer {}) });
                None
            }
        };
        if let Some(rest) = &rest {
            let body = Body { rest, overlay };
            if !overlay {
                for s in anim_edit::slides(doc, &body, travel).map_err(AnimError::Refused)? {
                    let feet = vec![Bone::Number(s.foot)];
                    list.push(Found {
                        level: Level::Warning,
                        words: format!("{} slides at {}", part_words(doc.nodes(), s.foot), s.frame),
                        more: format!("It moves {:.2} units while it is on the ground.", s.by),
                        frame: Some(s.frame),
                        node: Some(s.foot),
                        fix: Some(Act::Edit { edit: ClipEdit::FootLock { planted: Vec::new(), feet, travel, ease: 3 } }),
                    });
                }
                let mut under: Vec<&anim_edit::FootContact> = Vec::new();
                for c in check.feet_below_ground.iter().filter(|c| c.z < -UNDER) {
                    match under.iter_mut().find(|u| u.node == c.node) {
                        Some(worst) if c.z < worst.z => *worst = c,
                        Some(_) => {}
                        None => under.push(c),
                    }
                }
                list.extend(under.into_iter().map(|c| Found {
                    level: Level::Warning,
                    words: format!("{} goes into the ground at {}", part_words(doc.nodes(), c.node), c.frame),
                    more: format!("It is {:.2} units under where he stands.", -c.z),
                    frame: Some(c.frame),
                    node: Some(c.node),
                    fix: None,
                }));
            }
            for p in anim_edit::past_limits(doc, &body).map_err(AnimError::Refused)?.into_iter().filter(|p| p.by > PAST) {
                list.push(Found {
                    level: Level::Warning,
                    words: format!("{} bends past its limit at {}", part_words(doc.nodes(), p.bone), p.frame),
                    more: format!("It is {:.0} degrees further than it goes.", p.by),
                    frame: Some(p.frame),
                    node: Some(p.bone),
                    fix: Some(Act::Edit { edit: ClipEdit::KeepLimits { from: None, to: None } }),
                });
            }
        }
        if !overlay && anim_edit::feet_not_followed(doc) {
            list.push(Found {
                level: Level::Note,
                words: "nothing says when its feet slide".to_owned(),
                more: "Its feet are not under a calf and a thigh, so they can't be followed. Look at them as it plays.".to_owned(),
                frame: None,
                node: None,
                fix: None,
            });
        }
        if !overlay {
            list.extend(seam(doc, &check));
        }
        list.sort_by_key(|f| (f.level, f.frame));
        Ok(Findings { list, size })
    }

    /// What is wrong with the clip shown. While an edit goes on, what was
    /// wrong as it began.
    pub(crate) fn clip_found(&mut self, s: &Showing) -> Result<Arc<Findings>, String> {
        let Some(id) = s.doc else { return Ok(Arc::default()) };
        let revision = self.anim_doc(id).map_err(|e| e.to_string())?.revision();
        let of: Of = (id, revision, s.model.clone());
        let busy = self.anim.bench.busy();
        if let Some((was, found)) = &self.anim.bench.found
            && (*was == of || (busy && was.0 == id))
        {
            return found.clone();
        }
        let found = self.anim_found(id, s.model.as_deref()).map(Arc::new).map_err(|e| e.to_string());
        if !found.as_ref().is_err_and(|why| is_reading(why)) {
            self.anim.bench.found = Some((of, found.clone()));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::anim_keys::Kind;

    fn body(names: &[&str]) -> Vec<Node> {
        names.iter().enumerate().map(|(i, n)| Node { name: Some((*n).to_owned()), parent: i as i16 - 1 }).collect()
    }

    #[test]
    fn a_foot_is_called_what_a_person_calls_it() {
        let nodes = body(&["pelvis", "l_foot", "right_hand", "l_thigh"]);
        assert_eq!(part_words(&nodes, 1), "the left foot");
        assert_eq!(part_words(&nodes, 2), "the right hand");
        assert_eq!(part_words(&nodes, 0), "pelvis");
        assert_eq!(part_words(&nodes, 3), "l_thigh", "no word for it but its own");
    }

    #[test]
    fn a_moment_past_the_end_is_brought_back_inside() {
        let at = |frame, index| Event { frame, what: What::Frame(2), index };
        let found = outside(&[at(4, 0), at(12, 1), at(-1, 2)], 10);
        let words: Vec<&str> = found.iter().map(|f| f.words.as_str()).collect();
        assert_eq!(words, ["left foot is at 12, outside the clip", "left foot is at -1, outside the clip"]);
        let list = What::Frame(2).list();
        assert_eq!(found[0].fix, Some(Act::MoveMoment { list, index: 1, frame: 9 }));
    }

    #[test]
    fn the_bone_that_jumps_most_is_named_where_the_clip_goes_round() {
        let mut doc = AnimDoc::new("invented".to_owned(), 12, body(&["pelvis", "l_foot"])).unwrap();
        assert_eq!(seam(&doc, &doc.check(None, false).unwrap()), None, "nothing moves");
        for (frame, x) in [(0, 0.0), (11, 0.4)] {
            doc.set_key_during_gesture(1, Kind::Translation, frame, [x, 0.0, 0.0, 0.0], None, None).unwrap();
        }
        let found = seam(&doc, &doc.check(None, false).unwrap()).unwrap();
        assert_eq!(found.words, "the left foot jumps 0.40 units where it goes round");
        assert_eq!((found.level, found.frame, found.node), (Level::Note, Some(11), Some(1)));
    }
}
