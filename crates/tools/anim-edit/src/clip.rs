//! Edits of a whole clip (docs/tools/anim-edit/animation-documents.md,
//! "Clips"): time, loops, left for right and planted feet. A list of them
//! is one undo step, all or none. Curves come from `key-curves`; the keys
//! that come out are the clip's own, right at every frame ([`crate::fit`]).

use std::sync::Arc;

use key_curves::{Curve, Ease};
use serde::{Deserialize, Serialize};
use tags::anim_keys::{Kind, lerp};
use tags::anim_sample::NodeDefault;

use crate::fit::fit;
use crate::foot::{self, Contact};
use crate::layers::{How, dense, key_at, remap};
use crate::mirror::{mirror_tracks, opposite};
use crate::rig::{self, Goal, Limit, Stretch};
use crate::skeleton::parent_of;
use crate::turn::{IDENTITY, conj, hamilton};
use crate::{AnimDoc, Key, Node};

/// A bone, by index or by name in any case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Bone {
    Number(usize),
    Name(String),
}

impl Bone {
    pub fn find(&self, nodes: &[Node]) -> Result<usize, String> {
        let found = match self {
            Self::Number(n) => (*n < nodes.len()).then_some(*n),
            Self::Name(want) => nodes.iter().position(|n| {
                n.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(want))
            }),
        };
        found.ok_or_else(|| match self {
            Self::Number(n) => format!("no bone {n} of {}", nodes.len()),
            Self::Name(name) => format!("no bone named {name:?}"),
        })
    }
}

/// A foot on the ground from one frame to another, both included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Planted {
    pub foot: Bone,
    pub from: usize,
    pub to: usize,
}

/// One edit. Frames count from 0, and a stretch takes in both its ends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClipEdit {
    /// `frames` more after `at` that hold its pose.
    Insert { at: usize, frames: usize },
    /// Take frames out and close the gap.
    Cut { from: usize, to: usize },
    /// Keep these frames alone.
    Trim { from: usize, to: usize },
    /// Play a stretch, or the whole clip, in `frames` frames.
    Retime {
        frames: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<usize>,
    },
    /// Play by a curve: at each new frame, the old frame to show. It is as
    /// long as its last key.
    Warp { map: Curve<f64> },
    /// Play backwards.
    Reverse {},
    /// Bring the last `over` frames round to the first frame's pose. With
    /// `travel`, a root keeps how far it has walked.
    Loop {
        over: usize,
        #[serde(default)]
        travel: bool,
    },
    /// Left for right. Needs the model's rest.
    Mirror {},
    /// Hold feet still on the ground and bend the legs to them. Needs the
    /// model's rest. `planted` says when; none given are found
    /// ([`foot::contacts`]), of `feet` alone where those are named.
    /// `travel` is how far the game moves the model a frame while the clip
    /// walks on the spot. Over `ease` frames each side the foot comes to
    /// its place and leaves it.
    FootLock {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        planted: Vec<Planted>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        feet: Vec<Bone>,
        #[serde(default)]
        travel: [f32; 3],
        #[serde(default = "three")]
        ease: usize,
    },
    /// Bring `bone` to a point, or `weight` of the way, by turning the
    /// bones above it from `start` down: a hand's or a foot's whole limb
    /// without one. `at` is in the model, or from the bone `on` and turning
    /// with it, so a hand stays on what another bone holds. The bend goes
    /// toward `pole`. `bone` keeps its own turn. Needs the model's rest.
    Reach {
        bone: Bone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Bone>,
        #[serde(default)]
        at: [f32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<Bone>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pole: Option<[f32; 3]>,
        #[serde(default = "one")]
        weight: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<usize>,
        #[serde(default = "three")]
        ease: usize,
    },
    /// Hold `bone` to the bone `of`, as the two are at `from`, until `to`,
    /// whatever its own parent does. It goes back over `ease` frames.
    /// Needs the model's rest.
    Follow {
        bone: Bone,
        of: Bone,
        from: usize,
        to: usize,
        #[serde(default = "three")]
        ease: usize,
    },
    /// How far a joint turns, or freely without a `limit`. It changes no
    /// key: a reach and a foot lock stay inside it.
    Limit {
        bone: Bone,
        #[serde(default)]
        limit: Option<Limit>,
    },
    /// Bring the joints that turn past their limits back to them. Needs the
    /// model's rest.
    KeepLimits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<usize>,
    },
}

impl ClipEdit {
    /// Whether it needs a [`Body`].
    pub fn needs_body(&self) -> bool {
        matches!(
            self,
            Self::Mirror {}
                | Self::FootLock { .. }
                | Self::Reach { .. }
                | Self::Follow { .. }
                | Self::KeepLimits { .. }
        )
    }
}

fn one() -> f32 {
    1.0
}

fn three() -> usize {
    3
}

/// The skeleton a clip is worn on.
#[derive(Clone, Copy, Debug)]
pub struct Body<'a> {
    /// The model's rest, in the clip's bone order.
    pub rest: &'a [NodeDefault],
    /// The clip's values are changes from rest.
    pub overlay: bool,
}

/// What a list of edits did.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub changed: bool,
    /// A line for each edit.
    pub words: Vec<String>,
    /// For each frame, the frame before the edits it shows. A stretched
    /// clip's fall between two.
    pub source: Vec<f64>,
    /// The frames feet were held for.
    pub contacts: Vec<Contact>,
}

impl Outcome {
    /// Where the pose that was at `frame` is, or `None` when it was cut.
    pub fn frame_of(&self, frame: usize) -> Option<usize> {
        let want = frame as f64;
        let away = |f: usize| (self.source[f] - want).abs();
        let best = (0..self.source.len()).min_by(|a, b| away(*a).total_cmp(&away(*b)))?;
        let beside = [best.checked_sub(1), Some(best + 1)].into_iter().flatten();
        let steps = beside.filter_map(|f| Some((self.source.get(f)? - self.source[best]).abs()));
        let step = steps
            .filter(|s| *s > 0.0)
            .min_by(f64::total_cmp)
            .unwrap_or(1.0);
        (away(best) <= step.max(1.0) / 2.0).then_some(best)
    }
}

impl AnimDoc {
    /// Run `edits` in order as one undo step. The first that can't be done
    /// says why, and then nothing changes. `body` is for the edits that
    /// need the model.
    pub fn edit(&mut self, edits: &[ClipEdit], body: Option<&Body>) -> Result<Outcome, String> {
        if body.is_some_and(|b| b.rest.len() != self.nodes.len()) {
            return Err("the model's skeleton is not the clip's".into());
        }
        let mut work = self.duplicate(self.name.clone())?;
        let mut done = Outcome {
            changed: false,
            words: Vec::new(),
            source: (0..self.frames).map(|f| f as f64).collect(),
            contacts: Vec::new(),
        };
        for (i, edit) in edits.iter().enumerate() {
            let words = work
                .run(edit, body, &mut done)
                .map_err(|why| match edits.len() {
                    1 => why,
                    _ => format!("edit {i}: {why}"),
                })?;
            done.words.push(words);
        }
        done.changed = work.state() != self.state();
        if done.changed {
            self.step(&match done.words.as_slice() {
                [one] => one.clone(),
                many => format!("{} clip edits", many.len()),
            });
            self.set_state(work.state());
        }
        Ok(done)
    }

    fn run(
        &mut self,
        edit: &ClipEdit,
        body: Option<&Body>,
        done: &mut Outcome,
    ) -> Result<String, String> {
        let last = self.frames - 1;
        let stretch = |from: usize, to: usize| {
            if from > to || to > last {
                return Err(format!(
                    "frames {from} to {to} are not in the clip's 0 to {last}"
                ));
            }
            Ok(())
        };
        let body = || body.ok_or("this needs the model the clip is worn on");
        let flat = |what: &str| {
            if self.layers.is_empty() {
                Ok(())
            } else {
                Err(format!("flatten the layers before a {what}"))
            }
        };
        let through = |from: usize, to: usize| (from..=to).map(|f| f as f64);
        Ok(match *edit {
            ClipEdit::Insert { at, frames } => {
                stretch(at, at)?;
                let held = std::iter::repeat_n(at as f64, frames.min(i16::MAX as usize + 1));
                self.play(
                    through(0, at)
                        .chain(held)
                        .chain((at + 1..=last).map(|f| f as f64))
                        .collect(),
                    done,
                )?;
                format!("Hold frame {at} for {frames} more")
            }
            ClipEdit::Cut { from, to } => {
                stretch(from, to)?;
                if from == 0 && to == last {
                    return Err("that is the whole clip".into());
                }
                self.play(
                    (0..=last)
                        .filter(|f| !(from..=to).contains(f))
                        .map(|f| f as f64)
                        .collect(),
                    done,
                )?;
                format!("Cut frames {from} to {to}")
            }
            ClipEdit::Trim { from, to } => {
                stretch(from, to)?;
                self.play(through(from, to).collect(), done)?;
                format!("Trim to frames {from} to {to}")
            }
            ClipEdit::Retime { frames, from, to } => {
                let (from, to) = (from.unwrap_or(0), to.unwrap_or(last));
                stretch(from, to)?;
                if !(1..=i16::MAX as usize).contains(&frames) {
                    return Err(format!("a stretch takes 1 to {} frames", i16::MAX));
                }
                let step = (to - from) as f64 / (frames - 1).max(1) as f64;
                let slow = (0..frames).map(|i| {
                    if i + 1 == frames && i > 0 {
                        to as f64
                    } else {
                        from as f64 + step * i as f64
                    }
                });
                let before = (0..from).map(|f| f as f64);
                self.play(
                    before
                        .chain(slow)
                        .chain((to + 1..=last).map(|f| f as f64))
                        .collect(),
                    done,
                )?;
                format!("Retime frames {from} to {to} to {frames}")
            }
            ClipEdit::Warp { ref map } => {
                let (from, to) = map.span();
                if from < 0.0 || to > f64::from(i16::MAX) {
                    return Err(format!("a clip's frames are 0 to {}", i16::MAX));
                }
                let frames = to.round() as usize + 1;
                self.play(
                    (0..frames)
                        .map(|f| map.at(f as f64).clamp(0.0, last as f64))
                        .collect(),
                    done,
                )?;
                format!("Play by a curve of {} keys", map.keys().len())
            }
            ClipEdit::Reverse {} => {
                self.play((0..=last).rev().map(|f| f as f64).collect(), done)?;
                "Play backwards".into()
            }
            ClipEdit::Loop { over, travel } => {
                flat("loop")?;
                if over == 0 || over > last {
                    return Err(format!("a loop comes round over 1 to {last} frames"));
                }
                self.close_loop(over, travel)?;
                format!("Loop over the last {over} frames")
            }
            ClipEdit::Mirror {} => {
                let body = body()?;
                self.tracks = mirror_tracks(&self.nodes, body.rest, body.overlay, &self.tracks);
                let mut layers = self.layers.to_vec();
                for layer in &mut layers {
                    let overlay = body.overlay || layer.how == How::Add;
                    layer.tracks = mirror_tracks(&self.nodes, body.rest, overlay, &layer.tracks);
                    for node in layer.nodes.iter_mut().flatten() {
                        *node = opposite(&self.nodes, *node).unwrap_or(*node);
                    }
                }
                self.layers = Arc::new(layers);
                "Mirror".into()
            }
            ClipEdit::FootLock {
                ref planted,
                ref feet,
                travel,
                ease,
            } => {
                let body = body()?;
                flat("foot lock")?;
                if !travel.iter().all(|v| v.is_finite()) {
                    return Err("the travel must be finite".into());
                }
                let mut contacts = Vec::with_capacity(planted.len());
                for p in planted {
                    stretch(p.from, p.to)?;
                    contacts.push(Contact {
                        foot: p.foot.find(&self.nodes)?,
                        from: p.from,
                        to: p.to,
                    });
                }
                if contacts.is_empty() {
                    let feet = feet
                        .iter()
                        .map(|b| b.find(&self.nodes))
                        .collect::<Result<Vec<_>, _>>()?;
                    contacts = foot::contacts(self, body, travel)?;
                    contacts.retain(|c| feet.is_empty() || feet.contains(&c.foot));
                }
                if contacts.is_empty() {
                    return Err("no foot stays on the ground: say when with \"planted\"".into());
                }
                foot::lock(self, body, &contacts, travel, ease)?;
                done.contacts = contacts;
                format!("Lock {} footfalls", done.contacts.len())
            }
            ClipEdit::Reach {
                ref bone,
                ref start,
                at,
                ref on,
                pole,
                weight,
                from,
                to,
                ease,
            } => {
                let body = body()?;
                flat("reach")?;
                let (from, to) = (from.unwrap_or(0), to.unwrap_or(last));
                stretch(from, to)?;
                if !at.iter().chain(pole.iter().flatten()).all(|v| v.is_finite()) {
                    return Err("the point and the pole must be finite".into());
                }
                if !(weight > 0.0 && weight <= 1.0) {
                    return Err("the weight is above 0 and at most 1".into());
                }
                let find = |b: &Option<Bone>| b.as_ref().map(|b| b.find(&self.nodes)).transpose();
                let end = bone.find(&self.nodes)?;
                let chain = rig::chain(&self.nodes, find(start)?, end)?;
                let goal = Goal { at, on: find(on)? };
                let left = rig::reach(self, body, &chain, goal, pole, weight, Stretch { from, to, ease })?;
                let name = self.bone_name(end);
                let short = if left > 1e-3 {
                    format!(", {left:.3} short at most")
                } else {
                    String::new()
                };
                format!("Reach with {name} over frames {from} to {to}{short}")
            }
            ClipEdit::Follow {
                ref bone,
                ref of,
                from,
                to,
                ease,
            } => {
                let body = body()?;
                flat("follow")?;
                stretch(from, to)?;
                let (bone, of) = (bone.find(&self.nodes)?, of.find(&self.nodes)?);
                rig::follow(self, body, bone, of, Stretch { from, to, ease })?;
                let (bone, of) = (self.bone_name(bone), self.bone_name(of));
                format!("{bone} follows {of} over frames {from} to {to}")
            }
            ClipEdit::Limit { ref bone, limit } => {
                let bone = bone.find(&self.nodes)?;
                let name = self.bone_name(bone);
                let limits = Arc::make_mut(&mut self.limits);
                match limit {
                    Some(limit) => {
                        limit.check()?;
                        limits.insert(bone, limit);
                        format!("Limit {name}")
                    }
                    None => {
                        limits.remove(&bone);
                        format!("Free {name}")
                    }
                }
            }
            ClipEdit::KeepLimits { from, to } => {
                let body = body()?;
                flat("limit")?;
                let (from, to) = (from.unwrap_or(0), to.unwrap_or(last));
                stretch(from, to)?;
                if self.limits.is_empty() {
                    return Err("no joint has a limit".into());
                }
                let moved = rig::keep_limits(self, body, from, to)?;
                format!("Bring {} joints inside their limits", moved.len())
            }
        })
    }

    fn bone_name(&self, bone: usize) -> String {
        let name = self.nodes[bone].name.clone();
        name.unwrap_or_else(|| format!("bone {bone}"))
    }

    /// Show the time `source[f]` at each frame `f`.
    fn play(&mut self, source: Vec<f64>, done: &mut Outcome) -> Result<(), String> {
        if !(1..=i16::MAX as usize).contains(&source.len()) {
            return Err(format!("a clip has 1 to {} frames", i16::MAX));
        }
        if source.len() == self.frames && source.iter().enumerate().all(|(f, t)| *t == f as f64) {
            return Ok(());
        }
        self.tracks = remap(&self.tracks, &source);
        let mut layers = self.layers.to_vec();
        layers.iter_mut().for_each(|l| l.remap(&source));
        self.layers = Arc::new(layers);
        self.frames = source.len();
        // Through the edits before this one.
        done.source = source
            .iter()
            .map(|t| {
                let (a, b) = (t.floor(), t.ceil());
                let at = |f: f64| done.source[f as usize];
                at(a) + (at(b) - at(a)) * (t - a)
            })
            .collect();
        done.contacts.clear();
        Ok(())
    }

    fn close_loop(&mut self, over: usize, travel: bool) -> Result<(), String> {
        let last = self.frames - 1;
        let start = last - over;
        let ramp = ease_over(start as f64, last as f64)?;
        let nodes = &self.nodes;
        for (&(node, kind), keys) in &mut self.tracks {
            let mut want = dense(kind, keys, self.frames, |f| f as f64);
            let (first, end) = (want[0], want[last]);
            let kept = if travel && kind == Kind::Translation && parent_of(nodes, node).is_none() {
                2
            } else {
                0
            };
            let round = hamilton(conj(end), first);
            for (f, v) in want.iter_mut().enumerate().skip(start) {
                let w = ramp.at(f as f64);
                *v = match kind {
                    Kind::Rotation => hamilton(*v, lerp(kind, IDENTITY, round, w)),
                    _ => std::array::from_fn(|k| {
                        if k < kept {
                            v[k]
                        } else {
                            v[k] + w * (first[k] - end[k])
                        }
                    }),
                };
            }
            // The keys before the blend stay as they are.
            let mut like: Vec<Key> = keys.iter().filter(|k| k.frame != start).copied().collect();
            let t = start as f64;
            like.insert(
                like.partition_point(|k| k.frame < start),
                key_at(kind, keys, start, t, t, 1.0),
            );
            *keys = Arc::new(fit(kind, &like, &want));
        }
        Ok(())
    }
}

/// From 0 to 1, slow at both ends.
pub(crate) fn ease_over(from: f64, to: f64) -> Result<Curve<f32>, String> {
    let keys = vec![
        key_curves::Key::eased(from, 0.0, Ease::EaseInOut),
        key_curves::Key::new(to, 1.0),
    ];
    Curve::new(keys).map_err(|err| err.to_string())
}
