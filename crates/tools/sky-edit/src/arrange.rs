//! What is done to layers in their list, one or many at a time: put in
//! another order, hidden, named, copied and taken away. Each answers the
//! changes ([`Op`]) that do it, none when it is so already. A place in the
//! order counts from the furthest.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::doc::{Layer, Op, Sky};
use crate::{Result, bad};

/// Layers copied, as text between levels and between windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    /// The furthest first.
    pub sky_layers: Vec<Layer>,
}

impl Clip {
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `None` for text that is no layers.
    pub fn read(text: &str) -> Option<Clip> {
        let clip: Clip = serde_json::from_str(text.trim()).ok()?;
        (!clip.sky_layers.is_empty()).then_some(clip)
    }
}

/// What a layer's name was before a number was put after it.
fn stem(id: &str) -> &str {
    match id.rsplit_once('-') {
        Some((stem, number)) if !stem.is_empty() && number.parse::<u32>().is_ok() => stem,
        _ => id,
    }
}

impl Sky {
    /// The places of `ids`, the furthest first. Refused when one is not there.
    fn places(&self, ids: &[String]) -> Result<Vec<usize>> {
        let at = |id: &String| self.layers.iter().position(|l| &l.id == id);
        let places: Result<BTreeSet<usize>> =
            ids.iter().map(|id| at(id).ok_or_else(|| bad("sky", format!("it has no layer called {id:?}")))).collect();
        Ok(places?.into_iter().collect())
    }

    /// Each one place nearer, or further off. Those at the end stay there.
    pub fn stepped(&self, ids: &[String], nearer: bool) -> Result<Vec<Op>> {
        let mut places = self.places(ids)?;
        // The first to go has room before it.
        if nearer {
            places.reverse();
        }
        let mut end = if nearer { self.layers.len() } else { 0 };
        let mut ops = Vec::new();
        for at in places {
            if nearer && at + 1 < end {
                end = at + 1;
                ops.push(self.order(at, at + 1));
            } else if !nearer && at > end {
                end = at;
                ops.push(self.order(at, at - 1));
            } else {
                end = if nearer { at } else { at + 1 };
            }
        }
        Ok(ops)
    }

    /// Together before the layer at `gap`, in the order they have: 0 is behind
    /// all, and as many as there are layers before all.
    pub fn carried(&self, ids: &[String], gap: usize) -> Result<Vec<Op>> {
        let places = self.places(ids)?;
        let gap = gap.min(self.layers.len());
        let below = places.iter().filter(|at| **at < gap).count();
        let first = gap - below;
        let (low, high) = places.split_at(below);
        // Each goes to its last place at once: those from under the gap from
        // the nearest on, then those from over it from the furthest on.
        let low = low.iter().enumerate().rev().map(|(n, at)| (*at, first + n));
        let high = high.iter().enumerate().map(|(n, at)| (*at, gap + n));
        Ok(low.chain(high).filter(|(at, to)| at != to).map(|(at, to)| self.order(at, to)).collect())
    }

    fn order(&self, at: usize, to: usize) -> Op {
        Op::Order { id: self.layers[at].id.clone(), to }
    }

    /// Hidden, or shown again.
    pub fn hidden(&self, ids: &[String], hidden: bool) -> Result<Vec<Op>> {
        Ok(self.places(ids)?.into_iter().filter_map(|at| self.hide(at, hidden)).collect())
    }

    fn hide(&self, at: usize, hidden: bool) -> Option<Op> {
        let layer = &self.layers[at];
        (layer.hidden != hidden).then(|| Op::PutLayer { layer: Layer { hidden, ..layer.clone() }, at: None })
    }

    /// These shown and all others hidden. When it is so already, all shown.
    pub fn alone(&self, ids: &[String]) -> Result<Vec<Op>> {
        let places = self.places(ids)?;
        let only: Vec<Op> = (0..self.layers.len()).filter_map(|at| self.hide(at, !places.contains(&at))).collect();
        Ok(if only.is_empty() { self.all_shown() } else { only })
    }

    pub fn all_shown(&self) -> Vec<Op> {
        (0..self.layers.len()).filter_map(|at| self.hide(at, false)).collect()
    }

    /// Taken away.
    pub fn without(&self, ids: &[String]) -> Result<Vec<Op>> {
        Ok(self.places(ids)?.into_iter().map(|at| Op::Remove { id: self.layers[at].id.clone() }).collect())
    }

    /// The layer `id` called `name`, as near as a layer can be. Refused when
    /// another one has that name.
    pub fn renamed(&self, id: &str, name: &str) -> Result<(Vec<Op>, String)> {
        let at = self.places(&[id.to_owned()])?[0];
        let name = crate::doc::plain(name);
        if name == id {
            return Ok((Vec::new(), name));
        }
        if name.is_empty() {
            return Err(bad(id, "a name has letters or digits"));
        }
        if self.free_id(&name) != name {
            return Err(bad(id, format!("{name} is the name of another part of the sky")));
        }
        let layer = Layer { id: name.clone(), ..self.layers[at].clone() };
        Ok((vec![Op::Remove { id: id.to_owned() }, Op::PutLayer { layer, at: Some(at) }], name))
    }

    /// Copies of `ids` to take elsewhere.
    pub fn copied(&self, ids: &[String]) -> Result<Clip> {
        let sky_layers = self.places(ids)?.into_iter().map(|at| self.layers[at].clone()).collect();
        Ok(Clip { sky_layers })
    }

    /// `layers` put in together before the layer at `gap`, those whose name is
    /// taken under a new one. The changes, and the names they have.
    pub fn pasted(&self, layers: &[Layer], gap: usize) -> Result<(Vec<Op>, Vec<String>)> {
        let each = layers.iter().enumerate().map(|(n, layer)| (layer, gap.min(self.layers.len()) + n));
        self.with_new(each)
    }

    /// Each of `ids` again, right before itself.
    pub fn doubled(&self, ids: &[String]) -> Result<(Vec<Op>, Vec<String>)> {
        let places = self.places(ids)?;
        self.with_new(places.into_iter().enumerate().map(|(n, at)| (&self.layers[at], at + n + 1)))
    }

    fn with_new<'a>(&self, layers: impl Iterator<Item = (&'a Layer, usize)>) -> Result<(Vec<Op>, Vec<String>)> {
        let mut next = self.clone();
        let (mut ops, mut ids) = (Vec::new(), Vec::new());
        for (layer, at) in layers {
            let id = if next.free_id(&layer.id) == layer.id { layer.id.clone() } else { next.new_id(stem(&layer.id)) };
            let layer = Layer { id: id.clone(), ..layer.clone() };
            next.layers.insert(at.min(next.layers.len()), layer.clone());
            ops.push(Op::PutLayer { layer, at: Some(at) });
            ids.push(id);
        }
        next.check()?;
        Ok((ops, ids))
    }
}
