//! The guest's object list as rows (`0x00132220` with its per-object test
//! `0x00133050`; docs/rewrites/native-render/world/native-visibility.md, "Objects"): what the
//! guest writes besides the handles [`super::objects::object_set`] lists.
//! Per row the flags (clip sides, first and second side, wholly inside,
//! the sky's skip, the forced sky pass) and the cluster clip mask, then
//! the mask words and the object stamps. The main view's light candidates
//! are [`crate::lights::gather::gather`] over a world whose
//! [`crate::lights::gather::LightWorld::stamped`] lists the lights already
//! stamped this pass.
//!
//! Pure data: [`RowWorld`] and [`RowView`] hold what the render bridge
//! reads of the guest and [`object_rows`] is the walk. The bridge
//! publishes the result to the guest's lists.
//!
//! Unlike [`super::objects::object_set`] the walk is the guest's own:
//! rows in the guest's append order, a repeated object only adds to its
//! row, and anything the guest would not do (a reused slot, a stamped
//! slot, an unmapped body) declines.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::Decline;
use super::flood::Reached;
use super::objects::{Clip, KEPT_TYPE, ObjectInfo, view_flags};

/// Row flag bits (the list's `+8` column).
pub mod row_flags {
    /// The sky pass listed the object (`0x00132220`'s second walk).
    pub const FORCE: u16 = 0x200;
    /// The object's cluster shows the sky.
    pub const SKIP: u16 = 0x400;
    /// Wholly inside the clip: it needs no clip mask.
    pub const INSIDE: u16 = 0x800;
    pub const FIRST_SIDE: u16 = 0x1000;
    pub const SECOND_SIDE: u16 = 0x2000;
    pub const POSITIVE: u16 = 0x4000;
    pub const NEGATIVE: u16 = 0x8000;
}

/// A row with no clip mask.
pub const NO_MASK: u16 = u16::MAX;
/// Object slots the guest's stamps cover.
pub const MAX_OBJECT_INDEX: u32 = 2048;
/// Clip masks the guest has room for, and the clusters one reaches.
pub const MASK_LIMIT: u16 = 512;
pub const MASK_ORDINALS: u32 = 128;

/// What the walk reads of one object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowObject {
    /// The sphere the view clips (the first for the main view, the second
    /// for a light's) and the type byte.
    pub info: ObjectInfo,
    /// Body `+6` bit 0: the object is not drawn on the second side.
    pub one_sided: bool,
    /// Body `+7` bit `0x80`: a partly clipped object takes a clip mask.
    pub clip_mask: bool,
}

/// The references, objects and sky the walk reads. Rust-owned: the bridge
/// reads it once per view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowWorld {
    /// Per cluster, the handles of its two reference partitions, in list
    /// order.
    pub refs: HashMap<u16, [Vec<u32>; 2]>,
    pub objects: HashMap<u32, RowObject>,
    /// The slots of objects whose stamp already holds this pass's epoch.
    pub stamped: HashSet<u32>,
    /// The clusters that show the sky.
    pub sky_clusters: HashSet<u16>,
    /// The sky cluster whose objects are added unclipped.
    pub sky: Option<u16>,
}

/// The view's inputs to the walk.
#[derive(Clone, Debug, PartialEq)]
pub struct RowView {
    /// Kind 0, the main view.
    pub main_view: bool,
    /// Visibility struct `+0x2a60`.
    pub flags: u32,
    /// The object list's capacity: it holds one fewer.
    pub capacity: usize,
    /// The image's small-sphere radius, under which a portal-clipped object
    /// of the main view needs no mask.
    pub small_sphere: f32,
    /// The clip plane (normal and offset, `+0x2a88` and `+0x2a94`), read
    /// when flag `0x200` is set.
    pub plane: Option<([f32; 3], f32)>,
    /// The masks in use (`+0xa5e`) and mask 0's four words (`+0xa60`).
    pub masks_used: u16,
    pub mask_zero: [u32; 4],
    /// The handles of the list this view restricts itself to (flag 1), the
    /// prior view's.
    pub restrict_to: Option<Vec<u32>>,
}

/// One row, as the guest's list columns hold it (the extra column is 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub handle: u32,
    pub flags: u16,
    pub mask: u16,
}

/// What the guest's walk leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectRows {
    pub rows: Vec<Row>,
    /// The slots to stamp with the epoch, in append order.
    pub stamps: Vec<u32>,
    /// The masks in use afterwards.
    pub masks_used: u16,
    /// The mask words written, by (mask, word), ascending.
    pub mask_words: BTreeMap<(u16, u8), u32>,
}

struct Masks {
    used: u16,
    zero: [u32; 4],
    words: BTreeMap<(u16, u8), u32>,
}

impl Masks {
    /// `0x00132220`'s mask include: the bit of `ordinal` in `mask`. The sky
    /// pass's ordinal and a mask's fifth word alias the neighbours in the
    /// guest: those decline.
    fn include(&mut self, mask: u16, ordinal: u32) -> Result<(), Decline> {
        if mask >= MASK_LIMIT || ordinal >= MASK_ORDINALS {
            return Err(Decline::Mode);
        }
        let word = (ordinal / 32) as u8;
        // Every mask a row holds was cleared by its allocation here, but
        // mask 0 after the masks ran out.
        let initial = if mask == 0 { self.zero[usize::from(word)] } else { 0 };
        *self.words.entry((mask, word)).or_insert(initial) |= 1 << (ordinal % 32);
        Ok(())
    }

    fn allocate(&mut self, ordinal: u32) -> Result<u16, Decline> {
        if self.used == MASK_LIMIT {
            return Ok(0);
        }
        let mask = self.used;
        self.used += 1;
        for word in 0..4 {
            self.words.insert((mask, word), 0);
        }
        self.include(mask, ordinal)?;
        Ok(mask)
    }
}

struct Walk<'a> {
    world: &'a RowWorld,
    view: &'a RowView,
    clip: &'a Clip,
    rows: Vec<Row>,
    current: HashMap<u32, usize>,
    stamps: Vec<u32>,
    masks: Masks,
}

impl Walk<'_> {
    fn object(&self, handle: u32) -> Result<&RowObject, Decline> {
        self.world.objects.get(&handle).ok_or_else(|| Decline::layout())
    }

    /// `0x00133050` for one reference.
    fn add(&mut self, cluster: u16, ordinal: u32, handle: u32, skip: bool, force: bool) -> Result<(), Decline> {
        let index = handle & 0xffff;
        if index >= MAX_OBJECT_INDEX {
            return Err(Decline::layout());
        }
        if let Some(&i) = self.current.get(&index) {
            if self.rows[i].handle != handle {
                return Err(Decline::layout());
            }
            let mask = self.rows[i].mask;
            if self.rows[i].flags & row_flags::INSIDE == 0 && mask != NO_MASK {
                self.masks.include(mask, ordinal)?;
            }
            self.rows[i].flags |= if skip { row_flags::SKIP } else { 0 } | if force { row_flags::FORCE } else { 0 };
            return Ok(());
        }
        if self.world.stamped.contains(&index) {
            return Err(Decline::layout());
        }
        let object = *self.object(handle)?;
        let ObjectInfo { centre, radius, .. } = object.info;
        let view = self.view;
        let visibility = self.clip.classify(cluster, centre, radius, force);
        if visibility == 0 && view.flags & view_flags::ADMIT_ALL == 0 {
            return Ok(());
        }
        let inside = visibility == 2
            || (matches!(self.clip, Clip::Frusta(_))
                && visibility != 0
                && view.main_view
                && view.small_sphere >= radius);
        let first_side = visibility == 0
            || view.flags & 1 == 0
            || view.restrict_to.as_ref().is_none_or(|list| list.contains(&handle));
        let second_side = first_side && (view.main_view || !object.one_sided);
        let (positive, negative) = clip_sides(view, centre, radius);
        let flags = (u16::from(negative) * row_flags::NEGATIVE)
            | (u16::from(positive) * row_flags::POSITIVE)
            | (u16::from(second_side) * row_flags::SECOND_SIDE)
            | (u16::from(first_side) * row_flags::FIRST_SIDE)
            | (u16::from(inside) * row_flags::INSIDE)
            | (u16::from(skip) * row_flags::SKIP)
            | (u16::from(force) * row_flags::FORCE);
        let mask = if !inside && object.clip_mask { self.masks.allocate(ordinal)? } else { NO_MASK };
        // The guest may allocate a clip mask even after the list fills.
        if self.rows.len() + 1 < view.capacity {
            self.current.insert(index, self.rows.len());
            self.rows.push(Row { handle, flags, mask });
            self.stamps.push(index);
        }
        Ok(())
    }
}

/// Which sides of the view's clip plane the sphere reaches.
fn clip_sides(view: &RowView, centre: [f32; 3], radius: f32) -> (bool, bool) {
    let Some((normal, offset)) = view.plane.filter(|_| view.flags & 0x200 != 0) else {
        return (true, true);
    };
    let d = ((normal[2] * centre[2] + normal[1] * centre[1]) + normal[0] * centre[0]) - offset;
    if radius < d.abs() { (d > 0.0, d < 0.0) } else { (true, true) }
}

/// The rows the guest's walk lists for the view, over `reached`'s clusters
/// in the order they were reached (their ordinals) under `clip`.
pub fn object_rows(world: &RowWorld, view: &RowView, reached: &Reached, clip: &Clip) -> Result<ObjectRows, Decline> {
    if view.masks_used > MASK_LIMIT {
        return Err(Decline::layout());
    }
    let mut walk = Walk {
        world,
        view,
        clip,
        rows: Vec::new(),
        current: HashMap::new(),
        stamps: Vec::new(),
        masks: Masks { used: view.masks_used, zero: view.mask_zero, words: BTreeMap::new() },
    };
    if view.flags & view_flags::NO_OBJECTS == 0 && !reached.clusters.is_empty() {
        for (ordinal, &cluster) in reached.clusters.iter().enumerate() {
            let ordinal = ordinal as u32;
            let [first, second] = world.refs.get(&cluster).ok_or(Decline::field("cluster object references"))?;
            let sky = world.sky_clusters.contains(&cluster);
            for &handle in first {
                if view.flags & view_flags::FIRST_PARTITION_TYPE == 0 || walk.object(handle)?.info.kind == KEPT_TYPE {
                    walk.add(cluster, ordinal, handle, sky, false)?;
                }
            }
            for &handle in second {
                walk.add(cluster, ordinal, handle, sky, false)?;
            }
        }
        if let Some(sky) = world.sky {
            let [first, second] = world.refs.get(&sky).ok_or(Decline::field("cluster object references"))?;
            for &handle in first.iter().chain(second) {
                walk.add(sky, u32::MAX, handle, false, true)?;
            }
        }
    }
    Ok(ObjectRows {
        rows: walk.rows,
        stamps: walk.stamps,
        masks_used: walk.masks.used,
        mask_words: walk.masks.words,
    })
}

#[cfg(test)]
mod tests;
