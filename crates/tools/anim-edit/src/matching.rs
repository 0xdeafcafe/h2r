//! Which bone of one skeleton is which of another's: by what the two are
//! called, and by where they stand in the body. A bone between two that are
//! known is known by its order between them, so it does not matter how the
//! arms are held at rest.

use std::collections::HashMap;

use tags::anim_sample::NodeDefault;

use crate::ik::{add, len, norm, scale, sub};
use crate::mirror::side_of;
use crate::skeleton::{parent_of, tree_order};
use crate::turn::{IDENTITY, hamilton, rotate, unit};
use crate::{AnimDoc, Node, NodeMapping};

/// How far apart two bones may stand from the bone they hang from, of the
/// body's height, and still be one.
const BESIDE: f32 = 0.06;
/// The same where nothing is known by name, from the ground.
const ALONE: f32 = 0.04;
/// Fewer bones than this known by name, and place alone is asked.
const FEW: usize = 3;
/// What a bone left out of a run costs, in the run's length.
const SKIP: f32 = 0.5;

/// A skeleton, and how it stands at rest.
#[derive(Clone, Copy, Debug)]
pub struct Skeleton<'a> {
    pub nodes: &'a [Node],
    pub rest: &'a [NodeDefault],
}

/// Why two bones are one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// They are called the same.
    Name,
    /// They stand at the same place in the body.
    Place,
    /// Somebody said so. A bone left out was too.
    Choice,
}

impl Why {
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Place => "place",
            Self::Choice => "choice",
        }
    }
}

/// A bone of the one, and which it is of the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub source: usize,
    pub target: Option<usize>,
    /// `None` while nothing is found for it.
    pub why: Option<Why>,
}

/// Where a bone is in the model: its turn, its place, and how much what
/// hangs from it is scaled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stand {
    pub turn: [f32; 4],
    pub at: [f32; 3],
    pub size: f32,
}

/// Every bone of `nodes` in the model, from its own turn, place and scale.
pub(crate) fn stands(nodes: &[Node], local: impl Fn(usize) -> Stand) -> Vec<Stand> {
    let mut out = vec![
        Stand {
            turn: IDENTITY,
            at: [0.0; 3],
            size: 1.0
        };
        nodes.len()
    ];
    for (i, _) in tree_order(nodes) {
        let own = local(i);
        out[i] = match parent_of(nodes, i) {
            Some(p) => {
                let on = out[p];
                Stand {
                    turn: unit(hamilton(on.turn, own.turn)),
                    at: add(on.at, rotate(on.turn, scale(own.at, on.size))),
                    size: on.size * own.size,
                }
            }
            None => own,
        };
    }
    out
}

impl Skeleton<'_> {
    pub(crate) fn at_rest(&self) -> Result<Vec<Stand>, String> {
        if self.nodes.len() != self.rest.len() {
            return Err(format!(
                "the skeleton has {} bones and {} at rest",
                self.nodes.len(),
                self.rest.len()
            ));
        }
        Ok(stands(self.nodes, |i| {
            let r = &self.rest[i];
            Stand {
                turn: unit(r.rotation),
                at: r.translation,
                size: r.scale,
            }
        }))
    }
}

/// The bones a clip moves, parents first: those that ask for a match.
pub fn moving(clip: &AnimDoc) -> Vec<usize> {
    let mut moves = vec![false; clip.nodes().len()];
    for (node, ..) in clip.channels() {
        moves[node] = true;
    }
    tree_order(clip.nodes())
        .into_iter()
        .map(|(i, _)| i)
        .filter(|&i| moves[i])
        .collect()
}

/// A bone's side, and what it is called without it and without what its
/// program writes before every name.
fn called(name: &str) -> Option<(Option<bool>, String)> {
    let name = name.rsplit(':').next().unwrap_or(name);
    let name = match name.get(..9) {
        Some(p) if p.eq_ignore_ascii_case("mixamorig") => &name[9..],
        _ => name,
    };
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| chars[b]);
        let next = chars.get(i + 1);
        let splits = before.is_some_and(|b| {
            (b.is_lowercase() && c.is_uppercase())
                || (b.is_uppercase() && c.is_uppercase() && next.is_some_and(|n| n.is_lowercase()))
                || b.is_ascii_digit() != c.is_ascii_digit()
        });
        if splits || !c.is_alphanumeric() {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
    }
    words.push(word);
    words.retain(|w| !w.is_empty());
    match words.first().map(String::as_str) {
        Some("bip") => {
            words.remove(0);
            if words
                .first()
                .is_some_and(|w| w.bytes().all(|b| b.is_ascii_digit()))
            {
                words.remove(0);
            }
        }
        Some("b" | "bone" | "def" | "jnt" | "joint") if words.len() > 1 => {
            words.remove(0);
        }
        _ => {}
    }
    let side = words
        .iter()
        .position(|w| side_of(w).is_some())
        .and_then(|i| side_of(&words.remove(i)));
    if words.len() > 1 && words[0] == "hand" && finger(&words[1]) {
        words.remove(0);
    }
    let joined: String = words
        .iter()
        .map(|w| {
            if w.bytes().all(|b| b == b'0') {
                "0"
            } else {
                w.trim_start_matches('0')
            }
        })
        .collect();
    (!joined.is_empty()).then_some((side, joined))
}

fn finger(word: &str) -> bool {
    [
        "thumb", "index", "middle", "ring", "pinky", "little", "finger",
    ]
    .contains(&word)
}

/// Whether a bone is called a finger.
pub fn is_finger(name: &str) -> bool {
    called(name)
        .is_some_and(|(_, words)| finger(words.trim_end_matches(|c: char| c.is_ascii_digit())))
}

/// One side of the matching: what is asked of it over and over.
struct Side<'a> {
    nodes: &'a [Node],
    names: Vec<Option<(Option<bool>, String)>>,
    /// Where each bone stands, turned to face as the other does.
    at: Vec<[f32; 3]>,
    /// The bones that take part.
    asked: Vec<bool>,
    order: Vec<usize>,
    sided: bool,
}

impl<'a> Side<'a> {
    fn new(of: Skeleton<'a>, asked: Vec<bool>) -> Result<Self, String> {
        let names: Vec<_> = of
            .nodes
            .iter()
            .map(|n| n.name.as_deref().and_then(called))
            .collect();
        let sided = names.iter().flatten().any(|(side, _)| side.is_some());
        let at = of.at_rest()?.iter().map(|s| s.at).collect();
        let order = tree_order(of.nodes).into_iter().map(|(i, _)| i).collect();
        Ok(Self {
            nodes: of.nodes,
            names,
            at,
            asked,
            order,
            sided,
        })
    }

    fn side(&self, i: usize) -> Option<bool> {
        self.names[i].as_ref().and_then(|(side, _)| *side)
    }

    /// The bones `i` hangs from, the nearest first.
    fn above(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(parent_of(self.nodes, i), |&p| parent_of(self.nodes, p))
            .take(self.nodes.len())
    }

    /// The bones each name is the only one to have.
    fn alone(&self, taken: &[bool]) -> HashMap<&(Option<bool>, String), usize> {
        let mut out: HashMap<_, Option<usize>> = HashMap::new();
        for (i, name) in self
            .names
            .iter()
            .enumerate()
            .filter(|(i, _)| self.asked[*i] && !taken[*i])
        {
            if let Some(name) = name {
                out.entry(name).and_modify(|n| *n = None).or_insert(Some(i));
            }
        }
        out.into_iter()
            .filter_map(|(name, i)| Some((name, i?)))
            .collect()
    }

    /// Lowest and highest, of the bones that take part.
    fn reach(&self) -> (f32, f32) {
        let up = |i: &usize| self.at[*i][2];
        let on = || (0..self.at.len()).filter(|&i| self.asked[i]);
        let low = on().map(|i| up(&i)).fold(f32::INFINITY, f32::min);
        let high = on().map(|i| up(&i)).fold(f32::NEG_INFINITY, f32::max);
        if low <= high { (low, high) } else { (0.0, 0.0) }
    }

    /// From its right to its left, along the ground.
    fn across(&self) -> Option<[f32; 3]> {
        let middle = |left: bool| {
            let on: Vec<_> = (0..self.at.len())
                .filter(|&i| self.asked[i] && self.side(i) == Some(left))
                .collect();
            let sum = on.iter().fold([0.0; 3], |sum, &i| add(sum, self.at[i]));
            (!on.is_empty()).then(|| scale(sum, 1.0 / on.len() as f32))
        };
        let [x, y, _] = sub(middle(true)?, middle(false)?);
        norm([x, y, 0.0])
    }
}

/// The turn about the vertical that makes `from` face as `to` does, to the
/// quarter: which hand is left tells.
fn facing(from: &Side<'_>, to: &Side<'_>) -> [f32; 4] {
    let (Some(a), Some(b)) = (from.across(), to.across()) else {
        return IDENTITY;
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    let turn = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
    let half = (turn / quarter).round() * quarter * 0.5;
    unit([0.0, 0.0, half.sin(), half.cos()])
}

/// The matching under way.
struct Pairs<'a> {
    from: Side<'a>,
    to: Side<'a>,
    /// Of each bone of `from`.
    of: Vec<Option<usize>>,
    why: Vec<Option<Why>>,
    taken: Vec<bool>,
}

impl Pairs<'_> {
    fn put(&mut self, source: usize, target: usize, why: Why) {
        self.of[source] = Some(target);
        self.why[source] = Some(why);
        self.taken[target] = true;
    }

    /// Whether nothing has been said of `source` yet.
    fn open(&self, source: usize) -> bool {
        self.from.asked[source] && self.why[source].is_none()
    }

    /// Whether the two may be one: a left is no right, and no middle.
    fn agree(&self, source: usize, target: usize) -> bool {
        !(self.from.sided && self.to.sided) || self.from.side(source) == self.to.side(target)
    }

    fn known(&self) -> Vec<(usize, usize)> {
        self.from
            .order
            .iter()
            .filter_map(|&s| Some((s, self.of[s]?)))
            .collect()
    }

    fn by_name(&mut self) {
        let done: Vec<bool> = self.why.iter().map(Option::is_some).collect();
        let found: Vec<_> = {
            let targets = self.to.alone(&self.taken);
            self.from
                .alone(&done)
                .into_iter()
                .filter_map(|(name, s)| Some((s, *targets.get(name)?)))
                .collect()
        };
        for (s, t) in found {
            self.put(s, t, Why::Name);
        }
    }

    /// The bone all the known ones hang from.
    fn trunk(&mut self) -> bool {
        let known = self.known();
        if known.len() < 2 {
            return false;
        }
        let shared = |side: &Side<'_>, of: &dyn Fn(&(usize, usize)) -> usize| {
            let line =
                |i: usize| -> Vec<usize> { std::iter::once(i).chain(side.above(i)).collect() };
            let mut all = known.iter().map(|pair| line(of(pair)));
            let first = all.next()?;
            let rest: Vec<_> = all.collect();
            first
                .into_iter()
                .find(|i| rest.iter().all(|line| line.contains(i)))
        };
        let (Some(s), Some(t)) = (shared(&self.from, &|p| p.0), shared(&self.to, &|p| p.1)) else {
            return false;
        };
        let fits = self.open(s) && !self.taken[t] && self.agree(s, t);
        if fits {
            self.put(s, t, Why::Place);
        }
        fits
    }

    /// The runs of bones between two that are known, in their order.
    fn between(&mut self) -> bool {
        let mut found = Vec::new();
        for (s, t) in self.known() {
            let up: Vec<usize> = self.from.above(s).collect();
            let stop = up.iter().position(|&a| self.of[a].is_some());
            let Some((stop, on)) = stop.and_then(|i| Some((i, self.of[up[i]]?))) else {
                continue;
            };
            let over: Vec<usize> = self.to.above(t).collect();
            let Some(to_stop) = over.iter().position(|&a| a == on) else {
                continue;
            };
            let (from, to) = (
                run(&self.from, s, &up[..=stop]),
                run(&self.to, t, &over[..=to_stop]),
            );
            let from: Vec<_> = from.into_iter().filter(|&(i, _)| self.open(i)).collect();
            let to: Vec<_> = to.into_iter().filter(|&(i, _)| !self.taken[i]).collect();
            found.extend(self.align(&from, &to));
        }
        let mut any = false;
        for (s, t) in found {
            if self.open(s) && !self.taken[t] {
                self.put(s, t, Why::Place);
                any = true;
            }
        }
        any
    }

    /// Pairs two runs, each bone with how far along it stands, so that they
    /// stand as near as they can and none crosses another.
    fn align(&self, from: &[(usize, f32)], to: &[(usize, f32)]) -> Vec<(usize, usize)> {
        let wide = to.len() + 1;
        let mut cost = vec![0.0_f32; (from.len() + 1) * wide];
        for i in 0..=from.len() {
            for j in 0..=to.len() {
                if i + j == 0 {
                    continue;
                }
                let mut best = f32::INFINITY;
                if i > 0 {
                    best = best.min(cost[(i - 1) * wide + j] + SKIP);
                }
                if j > 0 {
                    best = best.min(cost[i * wide + j - 1] + SKIP);
                }
                if i > 0 && j > 0 && self.agree(from[i - 1].0, to[j - 1].0) {
                    best = best
                        .min(cost[(i - 1) * wide + j - 1] + (from[i - 1].1 - to[j - 1].1).abs());
                }
                cost[i * wide + j] = best;
            }
        }
        let (mut i, mut j) = (from.len(), to.len());
        let mut out = Vec::new();
        while i > 0 && j > 0 {
            let here = cost[i * wide + j];
            if here == cost[(i - 1) * wide + j] + SKIP {
                i -= 1;
            } else if here == cost[i * wide + j - 1] + SKIP {
                j -= 1;
            } else {
                (i, j) = (i - 1, j - 1);
                out.push((from[i].0, to[j].0));
            }
        }
        out
    }

    /// The bones that hang from known ones, by where they stand from them.
    fn beside(&mut self, tall: [f32; 2]) -> bool {
        let mut near = Vec::new();
        for s in (0..self.of.len()).filter(|&s| self.open(s)) {
            let Some((up, on)) = self.from.above(s).find_map(|a| Some((a, self.of[a]?))) else {
                continue;
            };
            for t in self.under(on, s) {
                let away = len(sub(
                    offset(&self.from, s, up, tall[0]),
                    offset(&self.to, t, on, tall[1]),
                ));
                if away <= BESIDE {
                    near.push((away, s, t));
                }
            }
        }
        self.nearest(near)
    }

    /// The free bones below `on` that `s` may be, none known between.
    fn under(&self, on: usize, s: usize) -> Vec<usize> {
        let free = |t: &usize| !self.taken[*t] && self.agree(s, *t);
        let hangs = |t: &usize| self.to.above(*t).find(|&a| self.taken[a]) == Some(on);
        (0..self.to.nodes.len())
            .filter(free)
            .filter(hangs)
            .collect()
    }

    /// The bones that stand at one place on the ground each body stands on.
    fn standing(&mut self, tall: [f32; 2]) -> bool {
        let foot = |side: &Side<'_>| {
            let root = side
                .order
                .iter()
                .find(|&&i| side.asked[i])
                .map_or([0.0; 3], |&i| side.at[i]);
            [root[0], root[1], side.reach().0]
        };
        let (a, b) = (foot(&self.from), foot(&self.to));
        let mut near = Vec::new();
        for s in (0..self.of.len()).filter(|&s| self.open(s)) {
            let here = scale(sub(self.from.at[s], a), 1.0 / tall[0]);
            for t in (0..self.taken.len()).filter(|&t| !self.taken[t] && self.agree(s, t)) {
                let away = len(sub(here, scale(sub(self.to.at[t], b), 1.0 / tall[1])));
                if away <= ALONE {
                    near.push((away, s, t));
                }
            }
        }
        self.nearest(near)
    }

    /// Takes the nearest pairs first, each bone once.
    fn nearest(&mut self, mut near: Vec<(f32, usize, usize)>) -> bool {
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut any = false;
        for (_, s, t) in near {
            if self.open(s) && !self.taken[t] && self.fits_tree(s, t) {
                self.put(s, t, Why::Place);
                any = true;
            }
        }
        any
    }

    /// What `s` hangs from is what `t` hangs from, as far as is known.
    fn fits_tree(&self, s: usize, t: usize) -> bool {
        let up = self.from.above(s).find_map(|a| self.of[a]);
        up.is_none_or(|on| self.to.above(t).any(|a| a == on))
    }
}

/// Where `i` stands from `from`, in a body one tall.
fn offset(side: &Side<'_>, i: usize, from: usize, tall: f32) -> [f32; 3] {
    scale(sub(side.at[i], side.at[from]), 1.0 / tall)
}

/// The bones of `up` but its last, from the top down, each with how far
/// along the way to `end` it stands.
fn run(side: &Side<'_>, end: usize, up: &[usize]) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    let mut gone = 0.0;
    let mut last = up.last().copied().unwrap_or(end);
    for &i in up.iter().rev().skip(1) {
        gone += len(sub(side.at[i], side.at[last]));
        out.push((i, gone));
        last = i;
    }
    let long = (gone + len(sub(side.at[end], side.at[last]))).max(f32::EPSILON);
    out.into_iter().map(|(i, at)| (i, at / long)).collect()
}

/// What was found, and how the one stands to the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Matched {
    /// One for each bone asked for, in the order they were.
    pub rows: Vec<Match>,
    /// The turn that makes the first face as the second does.
    pub facing: [f32; 4],
}

impl Matched {
    pub fn pairs(&self) -> Vec<(usize, usize)> {
        self.rows
            .iter()
            .filter_map(|m| Some((m.source, m.target?)))
            .collect()
    }
}

/// Finds which bone of `to` each of `asked`, bones of `from`, is. `chosen`
/// goes before everything found, and may leave a bone out. No bone of `to`
/// is given twice.
pub fn match_bones(
    from: Skeleton<'_>,
    to: Skeleton<'_>,
    asked: &[usize],
    chosen: &[NodeMapping],
) -> Result<Matched, String> {
    let mut pairs = begin(from, to, asked, chosen)?;
    let facing = facing(&pairs.from, &pairs.to);
    for at in &mut pairs.from.at {
        *at = rotate(facing, *at);
    }
    let tall = tall(&pairs);
    pairs.by_name();
    if pairs.known().len() < FEW {
        pairs.standing(tall);
    }
    pairs.trunk();
    // Each bone found may tell of the next.
    while pairs.between() || pairs.beside(tall) {}
    let rows = asked
        .iter()
        .map(|&s| Match {
            source: s,
            target: pairs.of[s],
            why: pairs.why[s],
        })
        .collect();
    Ok(Matched { rows, facing })
}

fn begin<'a>(
    from: Skeleton<'a>,
    to: Skeleton<'a>,
    asked: &[usize],
    chosen: &[NodeMapping],
) -> Result<Pairs<'a>, String> {
    let mut takes = vec![false; from.nodes.len()];
    for &s in asked {
        *takes
            .get_mut(s)
            .ok_or_else(|| format!("the clip has no bone {s}"))? = true;
    }
    let mut pairs = Pairs {
        of: vec![None; from.nodes.len()],
        why: vec![None; from.nodes.len()],
        taken: vec![false; to.nodes.len()],
        from: Side::new(from, takes)?,
        to: Side::new(to, vec![true; to.nodes.len()])?,
    };
    for pair in chosen {
        let said = pairs
            .why
            .get(pair.source)
            .ok_or_else(|| format!("the clip has no bone {}", pair.source))?;
        if said.is_some() {
            return Err(format!("bone {} of the clip is given twice", pair.source));
        }
        match pair.target {
            Some(t) => {
                if *pairs
                    .taken
                    .get(t)
                    .ok_or_else(|| format!("the character has no bone {t}"))?
                {
                    return Err(format!("bone {t} of the character is given twice"));
                }
                pairs.put(pair.source, t, Why::Choice);
            }
            None => pairs.why[pair.source] = Some(Why::Choice),
        }
    }
    Ok(pairs)
}

fn tall(pairs: &Pairs<'_>) -> [f32; 2] {
    [&pairs.from, &pairs.to].map(|side| {
        let (low, high) = side.reach();
        (high - low).max(f32::EPSILON)
    })
}

/// The free bone of `to` nearest to where `bone` of `from` would be, for one
/// that was not found: what it might follow instead.
pub fn neighbour(
    from: Skeleton<'_>,
    to: Skeleton<'_>,
    matched: &Matched,
    bone: usize,
) -> Option<usize> {
    let asked: Vec<usize> = matched.rows.iter().map(|m| m.source).collect();
    let known: Vec<_> = matched
        .pairs()
        .into_iter()
        .map(|(s, t)| NodeMapping {
            source: s,
            target: Some(t),
        })
        .collect();
    let mut pairs = begin(from, to, &asked, &known).ok()?;
    for at in &mut pairs.from.at {
        *at = rotate(matched.facing, *at);
    }
    let tall = tall(&pairs);
    let (up, on) = pairs
        .from
        .above(bone)
        .find_map(|a| Some((a, pairs.of[a]?)))?;
    let here = offset(&pairs.from, bone, up, tall[0]);
    let away = |t: usize| len(sub(here, offset(&pairs.to, t, on, tall[1])));
    // Below a taken bone too: the next joint of the finger beside it.
    let free = |t: &usize| {
        !pairs.taken[*t] && pairs.agree(bone, *t) && pairs.to.above(*t).any(|a| a == on)
    };
    (0..to.nodes.len())
        .filter(free)
        .min_by(|a, b| away(*a).total_cmp(&away(*b)))
}

#[cfg(test)]
#[path = "matching_tests.rs"]
pub(crate) mod tests;
