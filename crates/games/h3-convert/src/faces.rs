//! The shapes a Halo 3 face makes as it speaks, for Halo 2
//! (docs/games/h3/animation.md, "Faces"). A character that can talk stands on
//! a graph of its own, `lipsync`, with three clips:
//!
//! | Clip | Frames |
//! |---|---|
//! | `facial_animation_base` | the resting face, in play |
//! | `facial_animation_cinematic_base` | the resting mouth, in a film, whose clips move the eyes and brows |
//! | `facial_animation_overlay` | changes to the resting face: none, two looks, a blink, then a phoneme each, and the same again for the moods |
//!
//! In play Halo 2 finds the same two things in a speaker's graph by name, the
//! resting face and a frame for each track of a line's facial sequence
//! ([`Faces::clips`]). In a film nobody is a unit, so the words are laid over
//! the clips the film plays ([`speak`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h3_map::TagId as H3Id;
use h3_map::mouth::{HZ, Mouth, PHONEMES};
use h3_map::resource::MapSet;
use tags::anim_keys::Kind;
use tags::anim_sample::{NodeTransform, Pose};

use crate::animation::{self, Animation, Clip, GraphNode, Stream};
use crate::structure::block;
use crate::{Result, invalid, model};

const BASE: &str = "facial_animation_base";
const FILM_BASE: &str = "facial_animation_cinematic_base";
const OVERLAY: &str = "facial_animation_overlay";
/// The overlay's frame of the first phoneme, and of a blink.
const FIRST_PHONEME: usize = 4;
const BLINK: usize = 3;
/// What Halo 2 calls the resting face and the phonemes (`0x10dbc0`).
const RESTS: &str = "mouth_closed";
const SPEAKS: &str = "phonemes";
/// How far the curve opens the jaw of a face with no poses, in radians: as
/// far as the widest of the poses there are. It turns down about its own z.
const JAW_OPEN: f32 = 0.14;
/// Less of a shape than this is none.
const NONE: f32 = 1e-4;
const KINDS: [Kind; 3] = [Kind::Rotation, Kind::Translation, Kind::Scale];

/// A channel: a bone, and which of [`KINDS`].
type Channel = (usize, usize);

/// A character's face, on the bones of the graph it was found in.
#[derive(Debug, Clone, PartialEq)]
pub struct Faces {
    pub bones: Vec<String>,
    /// The resting face, one frame.
    pub base: Clip,
    /// The resting mouth in a film, one frame.
    pub film: Clip,
    /// The change each phoneme is, then none, then a blink: Halo 2 blinks
    /// with the 17th.
    pub phonemes: Clip,
}

/// A line over a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Spoken {
    /// The tick of the clip it starts at, before the first for one that an
    /// earlier shot began.
    pub tick: i32,
    pub mouth: Mouth,
}

/// What is said over the clips of films, by graph and clip.
pub type Said = BTreeMap<(H3Id, String), Vec<Spoken>>;

fn channels(clip: &Clip) -> BTreeSet<Channel> {
    let streams = [&clip.static_stream, &clip.animated_stream].into_iter().flatten();
    streams.flat_map(|s| (0..KINDS.len()).flat_map(move |k| s.channels[k].iter().map(move |&n| (n, k)))).collect()
}

/// Whether a channel of an overlay changes nothing.
fn is_still(kind: usize, v: [f32; 4]) -> bool {
    match KINDS[kind] {
        Kind::Rotation => v[..3].iter().all(|x| x.abs() < 1e-4),
        Kind::Translation => v[..3].iter().all(|x| x.abs() < 1e-6),
        Kind::Scale => (v[0] - 1.0).abs() < 1e-4,
    }
}

/// The frames `frames` of `clip` as a clip, with the channels `keep` wants.
fn picked(clip: &Clip, frames: &[usize], keep: impl Fn(usize, &[[f32; 4]]) -> bool) -> Clip {
    let mut out = Stream { codec: 3, ..Stream::default() };
    for (node, kind) in channels(clip) {
        let all: Option<Vec<_>> = frames.iter().map(|&f| clip.value(node, KINDS[kind], f)).collect();
        let Some(all) = all.filter(|all| keep(kind, all)) else { continue };
        out.channels[kind].push(node);
        out.values[kind].push(all);
    }
    Clip { frames: frames.len(), nodes: clip.nodes, animated_stream: Some(out), ..Clip::default() }
}

impl Faces {
    /// The face in the three clips, on `bones`. `None` without an overlay.
    pub fn of(bones: Vec<String>, base: Option<Clip>, film: Option<Clip>, overlay: Option<Clip>) -> Result<Option<Self>> {
        let (Some(overlay), Some(base)) = (overlay, base.or_else(|| film.clone())) else { return Ok(None) };
        if overlay.frames < FIRST_PHONEME + PHONEMES {
            return Err(invalid(format!("a face has {} poses, short of its phonemes", overlay.frames)));
        }
        let film = film.unwrap_or_else(|| base.clone());
        let frames: Vec<usize> = (FIRST_PHONEME..FIRST_PHONEME + PHONEMES).chain([0, BLINK]).collect();
        Ok(Some(Self {
            bones,
            base: picked(&base, &[0], |_, _| true),
            film: picked(&film, &[0], |_, _| true),
            phonemes: picked(&overlay, &frames, |kind, all| !all.iter().all(|v| is_still(kind, *v))),
        }))
    }

    /// `clip` on other bones, by their names.
    fn on<'a>(&self, clip: &Clip, bones: impl Iterator<Item = &'a str> + Clone) -> Clip {
        let to: Vec<_> = self.bones.iter().map(|b| bones.clone().position(|n| n == b)).collect();
        animation::remap_clip(clip, &to, bones.count()).0
    }

    /// The two clips a speaker's graph has in Halo 2, on the bones `nodes`.
    pub fn clips(&self, nodes: &[GraphNode], node_list_checksum: u32) -> Vec<Animation> {
        let bones = nodes.iter().map(|n| n.name.as_str());
        let made = [(RESTS, 2, &self.base), (SPEAKS, 1, &self.phonemes)].map(|(name, kind, clip)| Animation {
            name: name.into(),
            weight: 0.0,
            loop_frame: 0,
            playback: 0,
            screen: None,
            kind,
            frame_info: 0,
            node_list_checksum,
            parent: -1,
            next: -1,
            frame_events: Vec::new(),
            sound_events: Vec::new(),
            clip: self.on(clip, bones.clone()),
        });
        if made.iter().any(|a| channels(&a.clip).is_empty()) {
            return Vec::new();
        }
        made.into()
    }
}

/// The face of whoever moves by the graph `graph`: its own, or that of a
/// graph it stands on. `None` for one that has none.
pub fn read<R: Read + Seek>(set: &mut MapSet<R>, graph: H3Id) -> Result<Option<Faces>> {
    let Some(id) = find(set, graph, &mut BTreeSet::new())? else { return Ok(None) };
    let (bones, clips) = animation::read_clips(set, id, [BASE, FILM_BASE, OVERLAY])?;
    let [base, film, overlay] = clips;
    Faces::of(bones, base, film, overlay)
}

/// The first graph with an overlay, from `id` up.
fn find<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, seen: &mut BTreeSet<u32>) -> Result<Option<H3Id>> {
    if !seen.insert(id.0) {
        return Ok(None);
    }
    let root = set.main.read_typed(id)?.root;
    let named = |a: &h3_map::tag::Struct| a.int("name").and_then(|name| set.main.string_id(name as u32)) == Some(OVERLAY);
    if block(&root, "animations")?.iter().any(named) {
        return Ok(Some(id));
    }
    let listed = block(&root, "inheritance_list")?.iter().filter_map(|e| e.tag_ref("inherited_graph"));
    let above: Vec<H3Id> = listed.chain(root.tag_ref("parent_animation_graph")).map(|r| r.datum).collect();
    for id in above.into_iter().filter(|id| !id.is_none()) {
        if let Some(found) = find(set, id, seen)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// One frame of an overlay, as a change to a pose.
fn change(clip: &Clip, frame: usize) -> Pose {
    let mut nodes = vec![NodeTransform::default(); clip.nodes];
    for (node, kind) in channels(clip) {
        let Some(v) = clip.value(node, KINDS[kind], frame) else { continue };
        put(&mut nodes[node], kind, v);
    }
    Pose { nodes }
}

fn put(node: &mut NodeTransform, kind: usize, v: [f32; 4]) {
    match KINDS[kind] {
        Kind::Rotation => (node.rotation, node.has_rotation) = (v, true),
        Kind::Translation => (node.translation, node.has_translation) = ([v[0], v[1], v[2]], true),
        Kind::Scale => (node.scale, node.has_scale) = (v[0], true),
    }
}

fn held(node: &NodeTransform, kind: usize) -> [f32; 4] {
    match KINDS[kind] {
        Kind::Rotation => node.rotation,
        Kind::Translation => [node.translation[0], node.translation[1], node.translation[2], 0.0],
        Kind::Scale => [node.scale, 0.0, 0.0, 0.0],
    }
}

/// `from` taken `much` of the way to `to`, a turn the short way round.
fn toward(kind: usize, from: [f32; 4], to: [f32; 4], much: f32) -> [f32; 4] {
    let is_turn = KINDS[kind] == Kind::Rotation;
    let dot: f32 = (0..4).map(|i| from[i] * to[i]).sum();
    let side = if is_turn && dot < 0.0 { -1.0 } else { 1.0 };
    let v: [f32; 4] = std::array::from_fn(|i| from[i] + (to[i] * side - from[i]) * much);
    if !is_turn {
        return v;
    }
    let length = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if length > 1e-6 { v.map(|x| x / length) } else { from }
}

/// Gives `node`'s channel a value a frame, in place of what it had.
fn replace(clip: &mut Clip, (node, kind): Channel, values: Vec<[f32; 4]>) {
    if let Some(s) = &mut clip.static_stream
        && let Some(at) = s.channels[kind].iter().position(|&n| n == node)
    {
        s.channels[kind].remove(at);
        s.values[kind].remove(at);
    }
    let s = clip.animated_stream.get_or_insert_with(|| Stream { codec: 3, ..Stream::default() });
    let at = s.channels[kind].partition_point(|&n| n < node);
    if s.channels[kind].get(at) == Some(&node) {
        s.values[kind][at] = values;
        return;
    }
    s.channels[kind].insert(at, node);
    s.values[kind].insert(at, values);
}

/// Lays what is said over a film's clip, which is on the bones `bones`. While
/// a line lasts the mouth comes to its rest and makes the line's shapes from
/// there. Without a face, or for a line with a curve alone, the jaw opens by
/// the curve.
pub fn speak(faces: Option<&Faces>, clip: &mut Clip, bones: &[model::Node], said: &[Spoken]) -> Result<()> {
    let fitted = faces.map(|f| {
        let on = |clip: &Clip| f.on(clip, bones.iter().map(|n| n.name.as_str()));
        (on(&f.film), on(&f.phonemes))
    });
    let shapes: Vec<Pose> = fitted.iter().flat_map(|(_, p)| (0..PHONEMES).map(|f| change(p, f))).collect();
    let jaws: Vec<usize> = (0..bones.len()).filter(|&n| bones[n].name.contains("jaw")).collect();
    let mut opened = Pose { nodes: vec![NodeTransform::default(); bones.len()] };
    for &jaw in &jaws {
        let (sin, cos) = (JAW_OPEN / 2.0).sin_cos();
        put(&mut opened.nodes[jaw], 0, [0.0, 0.0, -sin, cos]);
    }
    let rests: Vec<(Channel, [f32; 4])> = fitted
        .iter()
        .flat_map(|(film, _)| channels(film).into_iter().filter_map(move |c| Some((c, film.value(c.0, KINDS[c.1], 0)?))))
        .collect();
    let mut all: BTreeSet<Channel> = jaws.iter().map(|&jaw| (jaw, 0)).collect();
    all.extend(fitted.iter().flat_map(|(film, phonemes)| channels(film).into_iter().chain(channels(phonemes))));
    if all.is_empty() || all.iter().any(|c| c.0 >= clip.nodes) {
        return Ok(());
    }

    let mut frames: BTreeMap<Channel, Vec<[f32; 4]>> = all.iter().map(|c| (*c, Vec::with_capacity(clip.frames))).collect();
    let mut is_moved: BTreeSet<Channel> = BTreeSet::new();
    for frame in 0..clip.frames {
        let mut pose = Pose { nodes: vec![NodeTransform::default(); bones.len()] };
        for &(node, kind) in &all {
            let rest = match KINDS[kind] {
                Kind::Rotation => bones[node].rotation,
                Kind::Translation => [bones[node].translation[0], bones[node].translation[1], bones[node].translation[2], 0.0],
                Kind::Scale => [1.0, 0.0, 0.0, 0.0],
            };
            put(&mut pose.nodes[node], kind, clip.value(node, KINDS[kind], frame).unwrap_or(rest));
        }
        let before = pose.clone();
        for line in said {
            let seconds = (frame as i32 - line.tick) as f32 / HZ;
            line_over(&mut pose, line, seconds, &rests, &shapes, &opened)?;
        }
        for (&(node, kind), values) in &mut frames {
            let mut v = held(&pose.nodes[node], kind);
            let was = held(&before.nodes[node], kind);
            if v.iter().zip(was).any(|(a, b)| (a - b).abs() > 1e-6) {
                is_moved.insert((node, kind));
            }
            // Two frames blend the short way round only on one side.
            let last = values.last().copied().unwrap_or(v);
            if KINDS[kind] == Kind::Rotation && (0..4).map(|i| last[i] * v[i]).sum::<f32>() < 0.0 {
                v = v.map(|x| -x);
            }
            values.push(v);
        }
    }
    for (channel, values) in frames {
        if is_moved.contains(&channel) {
            replace(clip, channel, values);
        }
    }
    Ok(())
}

/// What one line does to a pose, `seconds` after it starts.
fn line_over(
    pose: &mut Pose,
    line: &Spoken,
    seconds: f32,
    rests: &[(Channel, [f32; 4])],
    shapes: &[Pose],
    opened: &Pose,
) -> Result<()> {
    let over = |e: tags::Error| invalid(format!("a face: {e}"));
    let Some(face) = line.mouth.face.as_ref().filter(|_| !shapes.is_empty()) else {
        let open = line.mouth.open(seconds);
        return if open > 0.0 { pose.add_overlay(opened, open).map_err(over) } else { Ok(()) };
    };
    let much = face.speaks(seconds);
    if much <= 0.0 {
        return Ok(());
    }
    for &((node, kind), rest) in rests {
        let node = &mut pose.nodes[node];
        put(node, kind, toward(kind, held(node, kind), rest, much));
    }
    for (shape, weight) in shapes.iter().zip(face.shapes(seconds)) {
        if weight * much > NONE {
            pose.add_overlay(shape, weight * much).map_err(over)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "faces_tests.rs"]
mod tests;
