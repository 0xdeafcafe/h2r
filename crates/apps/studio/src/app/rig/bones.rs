//! Edits of a character's bones (`rig.bones`, the Rig screen's Bones): one
//! added, named, moved, given another parent or taken out, and which one a
//! part follows whole. A list of them is one undo step.
//!
//! The game keeps the skeleton in as many as six lists, which it reads by
//! place: the render model's and the model's, with where each bone rests;
//! the animation graph's, whose clips each say how many bones they are for;
//! the collision model's, the physics model's and the damage's. An edit
//! writes them all, for every model that shares any of them. A new bone
//! goes at the end, so the numbers the clips, the vertices and the markers
//! name stay as they are.

use std::collections::BTreeMap;

use scenario_edit::native_view::invert;
use scenario_edit::native_view::preview::Matrix;

#[cfg(feature = "native")]
use super::super::anim::AnimError;
use super::super::pose_ik;
use super::super::tag_doc::{Access, TagWrite};
use super::*;
use anim_edit::turn::{conj, hamilton, rotate, unit};

/// The most bones a skeleton has: a clip counts them in a byte.
pub const MOST_BONES: usize = 255;
/// How many a clip keeps in one word of its bits.
const WORD: usize = 32;
/// The longest name.
const NAME: usize = 31;

const SECTIONS: (u32, usize) = (0x24, 0x5c);
/// A version's section at each distance, the nearest first.
const DETAILS: [usize; 6] = [0xe, 0xc, 0xa, 8, 6, 4];
/// Where a bone has where it rests: words to its end ([`rest_words`]).
const REST: usize = 0xc;
const BLENDS: (u32, usize) = (0x34, 0xc);
const CLIPS: (u32, usize) = (0x2c, 0x6c);
const PARENTS: (u32, usize) = (0x4c, 0x20);
/// Where a clip has how many bones it is for, and where a model has its
/// damage and that the damage's bones.
const CLIP_BONES: usize = 0x13;
const DAMAGE: (u32, usize) = (0x60, 0xf8);
const DAMAGE_BONES: u32 = 0xc4;
/// The graph's bits for the bones of the left arm and of the right.
const ARMS: [u32; 2] = [0x5c, 0x7c];
/// The groups of a graph's bone that say what it is a bone of: the main or
/// second model, and the left arm.
const KIND_OF_BONE: u16 = 0b10_0011;

/// How a tag keeps its copy of the skeleton: its list `nodes`, at `at`,
/// and where in an entry the links are.
#[derive(Debug, PartialEq, Eq)]
struct List {
    group: [u8; 4],
    at: (u32, usize),
    parent: (&'static str, usize),
    child: (&'static str, usize),
    next: (&'static str, usize),
    /// Has where the bone rests.
    rest: bool,
    what: &'static str,
}

const MODE: List = List {
    group: *b"mode",
    at: NODES,
    parent: ("parent_index", 4),
    child: ("first_child_index", 6),
    next: ("next_sibling_index", 8),
    rest: true,
    what: "body",
};
const HLMT: List = List { group: *b"hlmt", at: (0x78, 0x5c), what: "model", ..MODE };
const JMAD: List = List {
    group: *b"jmad",
    at: (0xc, 0x20),
    parent: ("parent", 8),
    child: ("first_child", 6),
    next: ("next_sibling", 4),
    rest: false,
    what: "clips",
};
const COLL: List = List {
    group: *b"coll",
    at: (0x2c, 0xc),
    parent: ("parent_node", 6),
    child: ("first_child_node", 10),
    next: ("next_sibling_node", 8),
    rest: false,
    what: "collision",
};
const PHMO: List = List {
    group: *b"phmo",
    at: (0xc8, 0xc),
    parent: ("parent", 6),
    child: ("first_child", 10),
    next: ("next_sibling", 8),
    rest: false,
    what: "physics",
};

fn list_of(group: FourCC) -> Option<&'static List> {
    [&MODE, &HLMT, &JMAD, &COLL, &PHMO].into_iter().find(|l| l.group == group.0)
}

/// One edit of a model's bones. A bone is its name or its number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum BoneEdit {
    /// A bone under `parent`, `at` and `turn` from it.
    Add {
        name: String,
        parent: anim_edit::Bone,
        #[serde(default)]
        at: [f32; 3],
        #[serde(default = "no_turn")]
        turn: [f32; 4],
    },
    Rename { bone: anim_edit::Bone, name: String },
    /// Where it rests, from its parent. What is under it goes with it, and
    /// no vertex moves.
    Move {
        bone: anim_edit::Bone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<[f32; 4]>,
    },
    /// Give it another parent and leave it where it is.
    Link { bone: anim_edit::Bone, parent: anim_edit::Bone },
    /// The part a section draws follows `bone` whole.
    Follow { section: usize, bone: anim_edit::Bone },
    /// Take out the last bone, which this project added.
    Remove { bone: anim_edit::Bone },
}

/// A bone at rest, from its parent.
#[derive(Clone, Debug, PartialEq)]
pub struct RestBone {
    pub name: Option<String>,
    pub parent: i16,
    pub at: [f32; 3],
    pub turn: [f32; 4],
}

/// A part that follows one bone whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WholePart {
    pub section: usize,
    /// Its region and version.
    pub name: String,
    pub bone: usize,
}

/// What the Bones of the Rig screen tell of a body.
#[derive(Clone, Debug)]
pub struct BoneFacts {
    pub rest: Vec<RestBone>,
    /// How many its file has.
    pub own: usize,
    /// How many more there is room for, or why none.
    pub room: Result<usize, String>,
    /// The models that change with it, by name.
    pub models: Vec<String>,
    pub parts: Vec<WholePart>,
}

impl BoneFacts {
    /// Why bone `n` can't be taken out, as far as that is known without a
    /// look through the clips.
    pub fn stays(&self, n: usize) -> Option<String> {
        spare(&self.rest, self.own, n).err()
    }

    /// The bones `bone` can hang from.
    pub fn hangs(&self, bone: usize) -> Vec<usize> {
        if self.rest.get(bone).is_none_or(|b| b.parent < 0) {
            return Vec::new();
        }
        let below = under(&self.rest, bone);
        (0..self.rest.len()).filter(|n| !below.contains(n)).collect()
    }

    /// A name no bone has yet.
    pub fn free_name(&self) -> String {
        let taken = |name: &str| good_name(&self.rest, name, None).is_err();
        std::iter::once("new_bone".to_owned())
            .chain((2..=MOST_BONES + 1).map(|n| format!("new_bone_{n}")))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }
}

/// Whether nothing in the skeleton itself keeps bone `n`, of which the
/// file has the first `own`.
fn spare(rest: &[RestBone], own: usize, n: usize) -> Result<(), String> {
    let name = rest.get(n).and_then(|b| b.name.clone()).unwrap_or_else(|| "the bone".into());
    if n < own {
        return Err(format!("{name} came with the character: clips and vertices know it by its number"));
    }
    if n + 1 != rest.len() {
        return Err(format!("{name} has a bone added after it: only the last one can go"));
    }
    match rest.iter().find(|b| usize::try_from(b.parent) == Ok(n)) {
        Some(b) => Err(format!("{} is under {name}", b.name.as_deref().unwrap_or("a bone"))),
        None => Ok(()),
    }
}

/// One bone's links in one list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Links {
    parent: i16,
    child: i16,
    next: i16,
}

fn half(b: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([b[at], b[at + 1]])
}

fn links(list: &List, b: &[u8]) -> Links {
    Links {
        parent: half(b, list.parent.1),
        child: half(b, list.child.1),
        next: half(b, list.next.1),
    }
}

/// What to write to put `bone` last under `parent`: the field, whose, and
/// the new link.
fn hang(rows: &[Links], bone: usize, parent: usize) -> Result<(bool, usize), String> {
    let mut at = rows.get(parent).ok_or("the parent is not in every list")?.child;
    if at < 0 {
        return Ok((true, parent));
    }
    for _ in 0..rows.len() {
        let here = usize::try_from(at).ok().filter(|&i| i < rows.len() && i != bone);
        let here = here.ok_or("the bones' links go round")?;
        if rows[here].next < 0 {
            return Ok((false, here));
        }
        at = rows[here].next;
    }
    Err("the bones' links go round".into())
}

/// Who leads to `bone` now, a parent (true) or the bone before it.
fn before(rows: &[Links], bone: usize) -> Option<(bool, usize)> {
    let to = i16::try_from(bone).ok()?;
    let by = |f: fn(&Links) -> i16| rows.iter().position(|r| f(r) == to);
    by(|r| r.child).map(|i| (true, i)).or_else(|| by(|r| r.next).map(|i| (false, i)))
}

/// Where each bone stands in the model.
fn stand(rest: &[RestBone]) -> Vec<([f32; 4], [f32; 3])> {
    let local: Vec<_> = rest.iter().map(|b| (b.turn, b.at)).collect();
    pose_ik::world(&plain(rest), &local)
}

fn plain(rest: &[RestBone]) -> Vec<Node> {
    rest.iter().map(|b| Node { name: b.name.clone(), parent: b.parent }).collect()
}

/// The way back from where a bone stands, as the model keeps it.
fn undone(&(turn, at): &([f32; 4], [f32; 3])) -> Matrix {
    let axis = |v| rotate(turn, v);
    invert(&Matrix {
        scale: 1.0,
        forward: axis([1.0, 0.0, 0.0]),
        left: axis([0.0, 1.0, 0.0]),
        up: axis([0.0, 0.0, 1.0]),
        position: at,
    })
}

/// Where a bone rests, as the lists that have it keep it: its place, turn
/// and scale from its parent, the way back from where it stands, and in the
/// body how far its parent is.
fn rest_words(b: &RestBone, back: &Matrix) -> [f32; 21] {
    let far = if b.parent < 0 { 0.0 } else { b.at.iter().map(|v| v * v).sum::<f32>().sqrt() };
    let mut out = [0.0; 21];
    let words = b.at.iter().chain(&b.turn).chain([&1.0]);
    let words = words.chain(&back.forward).chain(&back.left).chain(&back.up).chain(&back.position).chain([&far]);
    out.iter_mut().zip(words).for_each(|(to, v)| *to = *v);
    out
}

/// `bone` and what is under it.
fn under(rest: &[RestBone], bone: usize) -> Vec<usize> {
    let nodes = plain(rest);
    let below = |i: usize| {
        let mut at = Some(i);
        for _ in 0..=nodes.len() {
            match at {
                Some(n) if n == bone => return true,
                Some(n) => at = anim_edit::skeleton::parent_of(&nodes, n),
                None => return false,
            }
        }
        false
    };
    (0..nodes.len()).filter(|&i| below(i)).collect()
}

/// A bone's name as the game can keep it.
fn good_name(rest: &[RestBone], name: &str, own: Option<usize>) -> Result<(), String> {
    if name.is_empty() {
        return Err("a bone needs a name".into());
    }
    if name.len() > NAME || !name.chars().all(|c| c.is_ascii_graphic() || c == ' ') || name.trim() != name {
        return Err(format!("{name:?}: a bone's name is up to {NAME} plain letters"));
    }
    let taken = rest.iter().enumerate().any(|(i, b)| {
        Some(i) != own && b.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name))
    });
    if taken { Err(format!("there is a bone {name} already")) } else { Ok(()) }
}

fn good_turn(turn: [f32; 4]) -> Result<[f32; 4], String> {
    let size = turn.iter().map(|v| v * v).sum::<f32>();
    if size.is_finite() && size > 1e-6 {
        Ok(unit(turn))
    } else {
        Err("a turn is a quaternion with a length".into())
    }
}

fn good_place(at: [f32; 3]) -> Result<[f32; 3], String> {
    if at.iter().all(|v| v.is_finite()) {
        Ok(at)
    } else {
        Err("a bone's place must be finite".into())
    }
}

/// How many clips `n` is, in words.
fn clips(n: usize) -> String {
    if n == 1 { "1 clip".into() } else { format!("{n} clips") }
}

fn some_of(names: &[String]) -> String {
    const SHOWN: usize = 3;
    let shown = names[..names.len().min(SHOWN)].join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The undo step's name.
fn label(edits: &[BoneEdit], rest: &[RestBone]) -> String {
    let [one] = edits else {
        return format!("{} bone edits", edits.len());
    };
    let name = |b: &anim_edit::Bone| {
        let found = b.find(&plain(rest)).ok().and_then(|i| rest[i].name.clone());
        found.unwrap_or_else(|| "bone".into())
    };
    match one {
        BoneEdit::Add { name, .. } => format!("Add bone {name}"),
        BoneEdit::Rename { bone, .. } => format!("Rename {}", name(bone)),
        BoneEdit::Move { bone, .. } => format!("Move bone {}", name(bone)),
        BoneEdit::Link { bone, .. } => format!("Link {}", name(bone)),
        BoneEdit::Follow { bone, .. } => format!("Follow {}", name(bone)),
        BoneEdit::Remove { bone } => format!("Remove bone {}", name(bone)),
    }
}

/// The tags that keep one skeleton.
type Kin = BTreeMap<TagId, &'static List>;

impl App {
    fn list_root(&self, tag: TagId, list: &List) -> Result<u32, String> {
        let t = self.shown_tags().tag(tag).ok_or("no such tag")?;
        match t.access {
            Access::Edit => Ok(t.address),
            Access::Read(why) | Access::None(why) => {
                Err(format!("the {} it uses, {}, cannot be edited: {why}", list.what, t.name))
            }
        }
    }

    fn list_links(&self, tag: TagId, list: &List) -> Result<Vec<Links>, String> {
        let root = self.list_root(tag, list)?;
        let rows = self.entries(tag, root + list.at.0, list.at.1)?;
        Ok(rows.iter().map(|(_, b)| links(list, b)).collect())
    }

    /// The bones of the render model `mode` at rest, with their unsaved
    /// edits.
    pub fn rest_bones(&self, mode: TagId) -> Result<Vec<RestBone>, String> {
        let root = self.model_root(mode)?;
        let rows = self.entries(mode, root + NODES.0, NODES.1)?;
        let one = |(_, b): &(u32, Vec<u8>)| RestBone {
            name: self.shown_tags().string(u32_of(b, 0)).map(str::to_owned),
            parent: half(b, 4),
            at: floats(b, 0xc),
            turn: floats(b, 0x18),
        };
        Ok(rows.iter().map(one).collect())
    }

    /// The tags that keep the skeleton of the render model `mode`: what
    /// names it, and what that names. Collision and physics with another
    /// number of bones are another's, borrowed, and are left out.
    fn bone_kin(&self, mode: TagId, bones: usize) -> Result<Kin, String> {
        let doc = self.shown_tags();
        let mut uses: Vec<(TagId, Vec<(TagId, &'static List)>)> = Vec::new();
        for t in doc.tags().iter().filter(|t| t.group.0 == HLMT.group) {
            let Some(b) = doc.read(t.id, t.address, 0x28).filter(|b| b.len() == 0x28) else {
                continue;
            };
            let mut named = Vec::new();
            for (at, list) in [(4, &MODE), (0xc, &COLL), (0x14, &JMAD), (0x24, &PHMO)] {
                let id = TagId(u32_of(&b, at));
                let is = doc.tag(id).and_then(|t| list_of(t.group)).is_some_and(|l| l == list);
                let own = list == &MODE || list == &JMAD
                    || self.list_links(id, list).is_ok_and(|l| l.len() == bones);
                if is && own {
                    named.push((id, list));
                }
            }
            uses.push((t.id, named));
        }
        let mut kin = Kin::from([(mode, &MODE)]);
        loop {
            let was = kin.len();
            for (hlmt, named) in &uses {
                if kin.contains_key(hlmt) || named.iter().any(|(id, _)| kin.contains_key(id)) {
                    kin.insert(*hlmt, &HLMT);
                    kin.extend(named.iter().copied());
                }
            }
            if kin.len() == was {
                break;
            }
        }
        for (&tag, list) in &kin {
            let has = self.list_links(tag, list)?.len();
            if has != bones {
                let name = doc.tag(tag).map_or_else(String::new, |t| t.name.clone());
                return Err(format!("the {} of {name} has {has} bones and the body has {bones}", list.what));
            }
        }
        Ok(kin)
    }

    /// Why the bones of the render model `mode` cannot be moved.
    pub(crate) fn bones_fixed(&self, mode: TagId) -> Option<String> {
        self.rest_bones(mode).and_then(|rest| self.bone_kin(mode, rest.len())).err()
    }

    fn bone_link(&mut self, tag: TagId, bone: usize, field: &str, to: Option<usize>) -> Result<(), String> {
        let to = to.map_or(-1, |n| n as i64);
        self.rig_field(tag, &format!("nodes[{bone}].{field}"), &json!(to))
    }

    /// Put `bone` last under `parent` in one list, or take it out from
    /// where it hangs.
    fn hang_bone(&mut self, tag: TagId, list: &'static List, bone: usize, parent: Option<usize>) -> Result<(), String> {
        let rows = self.list_links(tag, list)?;
        let field = |first: bool| if first { list.child.0 } else { list.next.0 };
        match parent {
            Some(parent) => {
                let (first, by) = hang(&rows, bone, parent)?;
                self.bone_link(tag, bone, list.parent.0, Some(parent))?;
                self.bone_link(tag, by, field(first), Some(bone))
            }
            None => {
                if let Some((first, by)) = before(&rows, bone) {
                    self.bone_link(tag, by, field(first), usize::try_from(rows[bone].next).ok())?;
                }
                self.bone_link(tag, bone, list.next.0, None)
            }
        }
    }

    /// Where these bones rest, and the way back from it, in each list that
    /// has it. A drag writes a whole limb each frame, so they go as words.
    fn write_rest(&mut self, kin: &Kin, rest: &[RestBone], bones: &[usize]) -> Result<(), String> {
        let stands = stand(rest);
        for (&tag, &list) in kin.iter().filter(|(_, l)| l.rest) {
            let root = self.list_root(tag, list)?;
            let rows = self.entries(tag, root + list.at.0, list.at.1)?;
            let mut words = Vec::new();
            for &i in bones {
                let (at, was) = rows.get(i).ok_or("the bones changed")?;
                let now = rest_words(&rest[i], &undone(&stands[i]));
                let has = (list.at.1 - REST) / 4;
                for (k, value) in now.into_iter().take(has).enumerate() {
                    let (off, word) = (REST + 4 * k, value.to_le_bytes());
                    if was[off..off + 4] != word {
                        words.push((at + off as u32, word));
                    }
                }
            }
            self.shown_tags_mut().write_words(tag, "bones at rest".into(), words)?;
        }
        Ok(())
    }

    /// Say in each clip of `graph` that it is for `bones`.
    fn clip_bones(&mut self, graph: TagId, bones: usize) -> Result<(), String> {
        let root = self.list_root(graph, &JMAD)?;
        let word = CLIP_BONES & !3;
        let words = self
            .entries(graph, root + CLIPS.0, CLIPS.1)?
            .iter()
            .map(|(at, b)| {
                let mut w = [b[word], b[word + 1], b[word + 2], b[word + 3]];
                w[CLIP_BONES - word] = bones as u8;
                (at + word as u32, w)
            })
            .collect();
        self.shown_tags_mut().write_words(graph, "clips' bones".into(), words)
    }

    /// Put bone `n` in the arms of `graph` its bone `like` is in, or with
    /// none in neither.
    fn arm_bits(&mut self, graph: TagId, n: usize, like: Option<usize>) -> Result<(), String> {
        let root = self.list_root(graph, &JMAD)?;
        let mut words = Vec::new();
        for arm in ARMS {
            let read = |bone: usize| {
                let at = root + arm + 4 * (bone / WORD) as u32;
                let b = self.shown_tags().read(graph, at, 4).filter(|b| b.len() == 4);
                b.map(|b| (at, u32_of(&b, 0))).ok_or("the graph's arms cannot be read")
            };
            let on = match like {
                Some(bone) => (read(bone)?.1 >> (bone % WORD)) & 1,
                None => 0,
            };
            let (at, was) = read(n)?;
            let now = (was & !(1 << (n % WORD))) | (on << (n % WORD));
            if now != was {
                words.push((at, now.to_le_bytes()));
            }
        }
        self.shown_tags_mut().write_words(graph, "arms".into(), words)
    }

    /// The graphs that take clips from one of `kin`'s, each with which of
    /// its parents that is and the address of its entry.
    fn graphs_under(&self, kin: &Kin) -> Vec<(TagId, usize, u32)> {
        let doc = self.shown_tags();
        let mut out = Vec::new();
        for t in doc.tags().iter().filter(|t| t.group.0 == JMAD.group) {
            for (k, (at, b)) in self.entries(t.id, t.address + PARENTS.0, PARENTS.1).unwrap_or_default().iter().enumerate() {
                if kin.get(&TagId(u32_of(b, 4))) == Some(&&JMAD) {
                    out.push((t.id, k, *at));
                }
            }
        }
        out
    }

    /// The damage's own list of the bones, when it has them all.
    fn damage_bones(&self, hlmt: TagId, bones: usize) -> Result<Option<Vec<(u32, Vec<u8>)>>, String> {
        let root = self.list_root(hlmt, &HLMT)?;
        let Some((at, _)) = self.entries(hlmt, root + DAMAGE.0, DAMAGE.1)?.into_iter().next() else {
            return Ok(None);
        };
        let rows = self.entries(hlmt, at + DAMAGE_BONES, 0x10)?;
        Ok((rows.len() == bones).then_some(rows))
    }

    /// How many more bones a skeleton of `n` has room for, one at least.
    fn bone_room(&self, mode: TagId, kin: &Kin, n: usize) -> Result<usize, String> {
        if n >= MOST_BONES {
            return Err(format!("the skeleton has {MOST_BONES} bones, the most a clip can count"));
        }
        let root = self.model_root(mode)?;
        let blends = self.entries(mode, root + BLENDS.0, BLENDS.1)?;
        if blends.iter().any(|(_, b)| u32_of(b, 4) != 0) {
            return Err("the body has mixes of bones, numbered after the bones: one more would shift them all".into());
        }
        let mut held = 0;
        for (&graph, _) in kin.iter().filter(|(_, l)| **l == &JMAD) {
            let root = self.list_root(graph, &JMAD)?;
            held += self.entries(graph, root + CLIPS.0, CLIPS.1)?.len();
        }
        if held == 0 {
            return Ok(MOST_BONES - n);
        }
        if n % WORD == 0 {
            return Err(format!(
                "his clips keep {WORD} bones to a word and all {n} are taken: one more means writing all {} again, which ick cannot do",
                clips(held)
            ));
        }
        Ok((WORD - n % WORD).min(MOST_BONES - n))
    }

    fn add_bone(&mut self, mode: TagId, kin: &Kin, rest: &mut Vec<RestBone>, new: RestBone) -> Result<(), String> {
        let n = rest.len();
        let parent = usize::try_from(new.parent).map_err(|_| "a new bone needs a parent")?;
        self.bone_room(mode, kin, n)?;
        let graphs: Vec<TagId> = kin.iter().filter(|(_, l)| **l == &JMAD).map(|(&t, _)| t).collect();
        let under = self.graphs_under(kin);
        for (&tag, &list) in kin {
            let at = self.rig_list(tag, "nodes", BlockOp::Add)?;
            if at.map(|i| i as usize) != Some(n) {
                return Err(format!("the {}'s bones did not take one at the end", list.what));
            }
            self.rig_field(tag, &format!("nodes[{n}].name"), &json!(new.name))?;
            for field in [list.child.0, list.next.0] {
                self.bone_link(tag, n, field, None)?;
            }
            self.hang_bone(tag, list, n, Some(parent))?;
        }
        self.rig_field(mode, &format!("nodes[{n}].import_node_index"), &json!(-1))?;
        rest.push(new);
        self.write_rest(kin, rest, &[n])?;
        for (&hlmt, _) in kin.iter().filter(|(_, l)| **l == &HLMT) {
            if let Some(rows) = self.damage_bones(hlmt, n)? {
                self.rig_list(hlmt, "new_damage_info[0].nodes", BlockOp::Add)?;
                let part = half(&rows[parent].1, 0);
                self.rig_field(hlmt, &format!("new_damage_info[0].nodes[{n}].runtime_damage_part"), &json!(part))?;
            }
        }
        for &graph in &graphs {
            self.clip_bones(graph, n + 1)?;
            self.arm_bits(graph, n, Some(parent))?;
            let root = self.list_root(graph, &JMAD)?;
            let rows = self.entries(graph, root + JMAD.at.0, JMAD.at.1)?;
            let kind = half(&rows[parent].1, 0xa) as u16 & KIND_OF_BONE;
            self.shown_tags_mut().write(TagWrite {
                tag: graph,
                address: rows[n].0 + 0xa,
                bytes: kind.to_le_bytes().to_vec(),
                label: "model_flags".into(),
                merge: None,
            })?;
        }
        // A graph that takes these clips says which of its own bones each
        // is for.
        for (graph, k, at) in under {
            let map = format!("inheritance[{k}].node_map");
            let bits = format!("inheritance[{k}].node_map_flags");
            if self.entries(graph, at + 8, 2)?.len() != n {
                continue;
            }
            let own = kin.contains_key(&graph);
            self.rig_list(graph, &map, BlockOp::Add)?;
            self.bone_map(graph, &format!("{map}[{n}].local_node_index"), own.then_some(n))?;
            if n % WORD == 0 {
                self.rig_list(graph, &bits, BlockOp::Add)?;
            }
            self.map_bit(graph, k, n, own)?;
        }
        Ok(())
    }

    fn bone_map(&mut self, graph: TagId, path: &str, to: Option<usize>) -> Result<(), String> {
        self.rig_field(graph, path, &json!(to.map_or(-1, |n| n as i64)))
    }

    /// Whether `graph` has a bone for bone `n` of its `k`th parent, in the
    /// bits it keeps of that.
    fn map_bit(&mut self, graph: TagId, k: usize, n: usize, on: bool) -> Result<(), String> {
        let root = self.list_root(graph, &JMAD)?;
        let parents = self.entries(graph, root + PARENTS.0, PARENTS.1)?;
        let (at, _) = parents.get(k).ok_or("the graph's parents changed")?;
        let words = self.entries(graph, at + 0x10, 4)?;
        let Some((at, b)) = words.get(n / WORD) else {
            return Ok(());
        };
        let was = u32_of(b, 0);
        let bit = 1u32 << (n % WORD);
        let now = if on { was | bit } else { was & !bit };
        self.shown_tags_mut().write_words(graph, "local_node_mask".into(), vec![(*at, now.to_le_bytes())])
    }

    /// How many bones the file has.
    fn own_bones(&self, mode: TagId) -> Result<usize, String> {
        let root = self.model_root(mode)?;
        Ok(self.shown_tags().read_disc(mode, root + NODES.0, 4).filter(|b| b.len() == 4).map_or(0, |b| u32_of(&b, 0) as usize))
    }

    /// Why bone `n` cannot be taken out.
    fn bone_held(&mut self, mode: TagId, kin: &Kin, rest: &[RestBone], n: usize) -> Result<(), String> {
        spare(rest, self.own_bones(mode)?, n)?;
        let name = rest[n].name.clone().unwrap_or_default();
        let root = self.model_root(mode)?;
        let on = |m: &Marker| usize::from(m.bone) == n;
        let mut held: Vec<String> = self.model_markers(mode)?.into_iter().filter(on).map(|m| m.name).collect();
        held.dedup();
        if !held.is_empty() {
            return Err(format!("{name} has the markers {}", some_of(&held)));
        }
        let parts = self.entries(mode, root + SECTIONS.0, SECTIONS.1)?;
        if let Some(i) = parts.iter().position(|(_, b)| usize::try_from(half(b, 0x2c)) == Ok(n)) {
            return Err(format!("section {i} follows {name}"));
        }
        let session = &self.modeling.session;
        for t in session.open_targets().into_iter().filter(|t| t.tag == mode) {
            let uses = session.rig_read(t).is_ok_and(|r| r.bones.iter().any(|b| usize::from(b.bone) == n));
            if uses {
                return Err(format!("the skin of {} follows {name}", session.name(t).unwrap_or("a part")));
            }
        }
        #[cfg(feature = "native")]
        for (&graph, _) in kin.iter().filter(|(_, l)| **l == &JMAD) {
            let used = self.anim_moving(graph, n).map_err(|e: AnimError| e.to_string())?;
            if !used.is_empty() {
                return Err(format!("{} it: {}", if used.len() == 1 { "1 clip uses".into() } else { format!("{} clips use", used.len()) }, some_of(&used)));
            }
        }
        // The Rig screen, which takes bones out, is h2studio's.
        #[cfg(not(feature = "native"))]
        if kin.values().any(|l| *l == &JMAD) {
            return Err(format!("only h2studio reads which clips move {name}"));
        }
        Ok(())
    }

    fn remove_bone(&mut self, mode: TagId, kin: &Kin, rest: &mut Vec<RestBone>, n: usize) -> Result<(), String> {
        self.bone_held(mode, kin, rest, n)?;
        for (graph, k, at) in self.graphs_under(kin) {
            if self.entries(graph, at + 8, 2)?.len() == n + 1 {
                self.map_bit(graph, k, n, false)?;
                self.rig_list(graph, &format!("inheritance[{k}].node_map"), BlockOp::Remove(n as u32))?;
            }
        }
        for (&tag, &list) in kin {
            if list == &HLMT && self.damage_bones(tag, n + 1)?.is_some() {
                self.rig_list(tag, "new_damage_info[0].nodes", BlockOp::Remove(n as u32))?;
            }
            self.hang_bone(tag, list, n, None)?;
            self.rig_list(tag, "nodes", BlockOp::Remove(n as u32))?;
            if list == &JMAD {
                self.clip_bones(tag, n)?;
                self.arm_bits(tag, n, None)?;
            }
        }
        rest.pop();
        Ok(())
    }

    fn run_bone_edit(&mut self, mode: TagId, edit: &BoneEdit) -> Result<String, String> {
        let mut rest = self.rest_bones(mode)?;
        let kin = self.bone_kin(mode, rest.len())?;
        let find = |rest: &[RestBone], b: &anim_edit::Bone| b.find(&plain(rest));
        let named = |rest: &[RestBone], i: usize| rest[i].name.clone().unwrap_or_else(|| format!("bone {i}"));
        match edit {
            BoneEdit::Add { name, parent, at, turn } => {
                good_name(&rest, name, None)?;
                let parent = find(&rest, parent)?;
                let new = RestBone {
                    name: Some(name.clone()),
                    parent: parent as i16,
                    at: good_place(*at)?,
                    turn: good_turn(*turn)?,
                };
                self.add_bone(mode, &kin, &mut rest, new)?;
                Ok(format!("Add {name} under {}", named(&rest, parent)))
            }
            BoneEdit::Rename { bone, name } => {
                let i = find(&rest, bone)?;
                good_name(&rest, name, Some(i))?;
                for &tag in kin.keys() {
                    self.rig_field(tag, &format!("nodes[{i}].name"), &json!(name))?;
                }
                Ok(format!("Rename {} to {name}", named(&rest, i)))
            }
            BoneEdit::Move { bone, at, turn } => {
                let i = find(&rest, bone)?;
                rest[i].at = good_place(at.unwrap_or(rest[i].at))?;
                rest[i].turn = good_turn(turn.unwrap_or(rest[i].turn))?;
                let below = under(&rest, i);
                self.write_rest(&kin, &rest, &below)?;
                Ok(format!("Move {}", named(&rest, i)))
            }
            BoneEdit::Link { bone, parent } => {
                let (i, to) = (find(&rest, bone)?, find(&rest, parent)?);
                if rest[i].parent < 0 {
                    return Err(format!("{} is the root: what is under it hangs from it", named(&rest, i)));
                }
                if under(&rest, i).contains(&to) {
                    return Err(format!("{} is under {}", named(&rest, to), named(&rest, i)));
                }
                if usize::try_from(rest[i].parent) == Ok(to) {
                    return Err(format!("{} is under {} already", named(&rest, i), named(&rest, to)));
                }
                let stands = stand(&rest);
                let ((turn, at), (up, from)) = (stands[i], stands[to]);
                rest[i].turn = unit(hamilton(conj(up), turn));
                rest[i].at = rotate(conj(up), std::array::from_fn(|k| at[k] - from[k]));
                rest[i].parent = to as i16;
                for (&tag, &list) in &kin {
                    self.hang_bone(tag, list, i, None)?;
                    self.hang_bone(tag, list, i, Some(to))?;
                }
                self.write_rest(&kin, &rest, &[i])?;
                Ok(format!("Link {} to {}", named(&rest, i), named(&rest, to)))
            }
            BoneEdit::Follow { section, bone } => {
                let i = find(&rest, bone)?;
                let root = self.model_root(mode)?;
                let parts = self.entries(mode, root + SECTIONS.0, SECTIONS.1)?;
                let (_, part) = parts.get(*section).ok_or_else(|| format!("no section {section} of {}", parts.len()))?;
                if half(part, 0x2c) < 0 {
                    return Err(format!("section {section}'s vertices follow bones of their own: weight them (rig.bind, rig.paint)"));
                }
                self.rig_field(mode, &format!("sections[{section}].rigid_node_index"), &json!(i))?;
                Ok(format!("Section {section} follows {}", named(&rest, i)))
            }
            BoneEdit::Remove { bone } => {
                let i = find(&rest, bone)?;
                let name = named(&rest, i);
                self.remove_bone(mode, &kin, &mut rest, i)?;
                Ok(format!("Remove {name}"))
            }
        }
    }

    /// Run `edits` on the bones of the render model `mode` as one undo
    /// step, all or none: what each did, in words. `since` is the step
    /// count before a drag these go on with, which stays one step.
    pub fn edit_bones(&mut self, mode: TagId, edits: &[BoneEdit], since: Option<usize>) -> Result<Vec<String>, String> {
        if edits.is_empty() {
            return Err("no edit was given".into());
        }
        let label = label(edits, &self.rest_bones(mode)?);
        let mut done = Vec::new();
        self.tag_step(label.clone(), |app| {
            for (i, edit) in edits.iter().enumerate() {
                let words = app.run_bone_edit(mode, edit).map_err(|e| match edits.len() {
                    1 => e,
                    _ => format!("edit {i}: {e}"),
                })?;
                done.push(words);
            }
            Ok(())
        })?;
        if let Some(mark) = since.filter(|m| self.shown_tags().undo_len() > m + 1) {
            self.shown_tags_mut().squash(mark, label);
        }
        self.weights_follow(mode);
        Ok(done)
    }

    /// The render model of `tag`: itself, or the one an object or a model
    /// is drawn with.
    pub(crate) fn body_named(&self, tag: TagId) -> Result<TagId, String> {
        if self.shown_tags().tag(tag).is_some_and(|t| t.group.0 == MODE.group) {
            return Ok(tag);
        }
        let mut map = self.open_shown_map()?;
        let ctx = tags::object::Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
        Ok(super::super::model_view::resolve_in(self.shown_tags(), &ctx, tag)?.mode)
    }

    /// The weights' tool sees the bones as they are by now.
    pub(crate) fn weights_follow(&mut self, mode: TagId) {
        if let Ok(bones) = self.model_bones(mode) {
            self.modeling.session.set_bones(mode, bones);
        }
    }

    /// The models that change with this one's bones, by name: those that
    /// share its body or clips.
    pub fn bone_sharers(&self, mode: TagId) -> Result<Vec<String>, String> {
        Ok(self.models_of(&self.bone_kin(mode, self.rest_bones(mode)?.len())?))
    }

    fn models_of(&self, kin: &Kin) -> Vec<String> {
        let doc = self.shown_tags();
        let models = kin.iter().filter(|(_, l)| **l == &HLMT);
        models.filter_map(|(&t, _)| doc.tag(t)).map(|t| t.name.clone()).collect()
    }

    /// What the Rig screen's Bones show of the render model `mode`.
    pub fn bone_facts(&self, mode: TagId) -> Result<BoneFacts, String> {
        let rest = self.rest_bones(mode)?;
        let kin = self.bone_kin(mode, rest.len())?;
        Ok(BoneFacts {
            own: self.own_bones(mode)?,
            room: self.bone_room(mode, &kin, rest.len()),
            models: self.models_of(&kin),
            parts: self.whole_parts(mode)?,
            rest,
        })
    }

    /// The parts that follow one bone whole, named by the first region and
    /// version that wears them, the finest first.
    fn whole_parts(&self, mode: TagId) -> Result<Vec<WholePart>, String> {
        let root = self.model_root(mode)?;
        let mut names = BTreeMap::new();
        let string = |b: &[u8]| self.shown_tags().string(u32_of(b, 0)).unwrap_or("part").to_owned();
        for (at, region) in self.entries(mode, root + REGIONS.0, REGIONS.1)? {
            for (_, version) in self.entries(mode, at + PERMUTATIONS.0, PERMUTATIONS.1)? {
                let sections = DETAILS.map(|at| usize::try_from(half(&version, at)).ok());
                let finest = sections.iter().flatten().next().copied();
                for section in sections.into_iter().flatten() {
                    let far = if Some(section) == finest { "" } else { ", from afar" };
                    names.entry(section).or_insert_with(|| format!("{}, {}{far}", string(&region), string(&version)));
                }
            }
        }
        let parts = self.entries(mode, root + SECTIONS.0, SECTIONS.1)?;
        let whole = parts.iter().enumerate().filter_map(|(section, (_, b))| {
            let bone = usize::try_from(half(b, 0x2c)).ok()?;
            let name = names.remove(&section).unwrap_or_else(|| format!("part {section}"));
            Some(WholePart { section, name, bone })
        });
        Ok(whole.collect())
    }

    /// The way back from where each of `mode`'s bones rests, in order.
    pub(crate) fn bones_undone(&self, mode: TagId) -> Result<(Vec<RestBone>, Vec<Matrix>), String> {
        let rest = self.rest_bones(mode)?;
        let back = stand(&rest).iter().map(undone).collect();
        Ok((rest, back))
    }
}

#[cfg(test)]
#[path = "bones_tests.rs"]
mod tests;
