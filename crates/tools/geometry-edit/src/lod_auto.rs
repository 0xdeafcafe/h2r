//! **Use for lower LODs** with `auto` (docs/tools/mesh-edit/modeling.md,
//! "Retopology, unwrap and LODs"; docs/tools/mesh-edit/modeling-targets.md,
//! "Render models"): the sections a model section's lower levels of
//! detail name are filled with the section simplified
//! (`MeshOp::Simplify`), one ratio per level, nearest level first.
//!
//! A filled section keeps its own source to export against (it saves as
//! a grown write over its block) and takes the high section's skins
//! through both node maps. Its op log is the high section's log followed
//! by the simplify: replayed on the high section's import (and the node
//! maps), it gives the filled mesh. All the levels are one undo step.
//!
//! A face goes to the lower section's part of the same kind and material
//! ([`Parts`]). One it has no such part for brings the high section's, so
//! a plainer copy that left the glass out can wear it.

use std::collections::BTreeSet;

use tags::bytes::u16_at;

use super::*;
use crate::skin::{CENTROID_NODES, CENTROID_WEIGHTS, PART_BONES};

/// The ratios `auto` uses when none are given: each level half the one
/// above it.
pub const DEFAULT_LOD_RATIOS: [f32; 5] = [0.5, 0.25, 0.125, 0.0625, 0.03125];

/// One lower level of detail `auto` filled.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoLod {
    pub target: Target,
    pub ratio: f32,
    pub faces: usize,
}

/// The sections the lower levels of `section` name, nearest first: in
/// each permutation whose highest level naming `section` is `k`, each
/// level below `k` naming another section, that section once at its
/// nearest distance from `k` (ties by index).
pub(crate) fn lower_sections(lods: &[[i16; 6]], section: i16) -> Vec<i16> {
    let mut best: Vec<(usize, i16)> = Vec::new();
    for l in lods {
        let Some(k) = l.iter().rposition(|&x| x == section) else { continue };
        for j in (0..k).rev() {
            let x = l[j];
            if x < 0 || x == section {
                continue;
            }
            let d = k - j;
            match best.iter_mut().find(|e| e.1 == x) {
                Some(e) => e.0 = e.0.min(d),
                None => best.push((d, x)),
            }
        }
    }
    best.sort_unstable();
    best.into_iter().map(|(_, x)| x).collect()
}

/// The ratio of the `rank`th lower section (0 the nearest): `ratios[rank]`,
/// and past the list's end the last one halved for each level further.
pub fn lod_ratio(ratios: &[f32], rank: usize) -> f32 {
    match ratios.get(rank) {
        Some(&r) => r,
        None => {
            let last = ratios.last().copied().unwrap_or(DEFAULT_LOD_RATIOS[0]);
            last * 0.5f32.powi((rank + 1).saturating_sub(ratios.len()) as i32)
        }
    }
}

/// Section-local node `n` of a section with node map `from` in a section
/// with node map `to` (an empty map is the identity); `None` when `to`
/// does not hold that model node.
pub(crate) fn node_between(from: &[u8], to: &[u8], n: u8) -> Option<u8> {
    let model_node = if from.is_empty() { n } else { *from.get(usize::from(n))? };
    if to.is_empty() {
        return Some(model_node);
    }
    to.iter().position(|&g| g == model_node).and_then(|i| u8::try_from(i).ok())
}

/// The bones `to` with the ones of `from` that `used` names and it lacks at
/// the end, so what its own places name stays.
fn widened(from: &[u8], to: &[u8], used: &BTreeSet<u8>) -> Vec<u8> {
    let mut out = to.to_vec();
    for bone in used.iter().filter_map(|&n| from.get(usize::from(n)).copied()) {
        if !out.contains(&bone) {
            out.push(bone);
        }
    }
    out
}

/// The parts of a lower section as a fill finds and adds to them.
struct Parts {
    /// Its own, then the ones brought.
    all: Vec<Vec<u8>>,
    own: usize,
}

impl Parts {
    /// The part for a face of the high section's part `from`, wearing
    /// `material`: the first of the same kind that wears it, else `from`
    /// itself, brought. `bone` says where the high section's bones are here.
    fn place(&mut self, from: &[u8], material: u16, bone: impl Fn(u8) -> Option<u8>) -> u16 {
        let kind = u16_at(from, 0);
        let found = self.all.iter().position(|p| u16_at(p, 0) == kind && u16_at(p, 4) == material);
        let at = found.unwrap_or_else(|| {
            let mut part = from.to_vec();
            part[4..6].copy_from_slice(&material.to_le_bytes());
            // Its subparts are the high section's: it is written with one of
            // its own.
            part[0xa..0xe].fill(0);
            if let Some(own) = self.all.first() {
                part[PART_BONES] = own[PART_BONES];
            }
            // What its middle follows only orders glass, so a bone that no
            // vertex here follows can be the first.
            for n in &mut part[CENTROID_NODES..CENTROID_WEIGHTS] {
                *n = bone(*n).unwrap_or(0);
            }
            self.all.push(part);
            self.all.len() - 1
        });
        at as u16
    }
}

fn simplify_ops(ratio: f32) -> [MeshOp; 3] {
    [
        MeshOp::Mode { mode: mesh_edit::SelectMode::Face },
        MeshOp::SelectAll,
        MeshOp::Simplify { ratio: Some(ratio), faces: None },
    ]
}

impl GeometrySession {
    /// The parts `t` was given from its near level, after its own.
    pub(super) fn brought_parts(&self, t: Target) -> &[Vec<u8>] {
        self.state.parts.iter().find(|p| p.0 == t).map_or(&[], |p| p.1.as_slice())
    }

    /// The parts of section `t` in its file.
    fn own_parts(&self, t: Target) -> Vec<Vec<u8>> {
        let Some(Source::Model { model, section, .. }) = self.find(t).map(|o| &o.source) else {
            return Vec::new();
        };
        let source = model.sections.get(*section).and_then(Option::as_ref);
        source.map(|src| crate::skin::parts(src).map(<[u8]>::to_vec).collect()).unwrap_or_default()
    }

    /// The model sections the lower levels of open model section `t`
    /// name, nearest first, as targets: what [`Self::auto_lower_lods`]
    /// fills. The caller opens them first.
    pub fn lower_lod_targets(&self, t: Target) -> Result<Vec<Target>, Error> {
        if t.kind != TargetKind::ModeSection {
            return Err(Error::Refused {
                target: t.id(),
                reason: "only a model section has levels of detail".into(),
            });
        }
        let Some(Source::Model { model, section, .. }) = self.find(t).map(|o| &o.source) else {
            return Err(Error::NotOpen(t.id()));
        };
        let lods: Vec<[i16; 6]> = model.lods.iter().map(|(_, l)| *l).collect();
        let lower = lower_sections(&lods, *section as i16);
        if lower.is_empty() {
            return Err(Error::Refused {
                target: t.id(),
                reason: "no lower level of detail of its permutations names another section".into(),
            });
        }
        Ok(lower
            .into_iter()
            .map(|x| Target::new(TargetKind::ModeSection, t.tag, x as u32))
            .collect())
    }

    /// **Use for lower LODs**, `auto`: each section of
    /// [`Self::lower_lod_targets`] (all open) becomes `t`'s current mesh
    /// simplified to its [`lod_ratio`] of `ratios`. One undo step; `t`
    /// stops being used for its lower levels itself. Refused whole,
    /// naming the section, when a ratio is out of range, a section is not
    /// open, or a lower section would follow more bones than the game draws
    /// one with. A bone or a part a lower section lacks is added to its own.
    pub fn auto_lower_lods(&mut self, t: Target, ratios: &[f32]) -> Result<Vec<AutoLod>, Error> {
        if ratios.is_empty() || ratios.iter().any(|&r| !(r > 0.0 && r <= 1.0)) {
            return Err(Error::Refused {
                target: t.id(),
                reason: "each ratio is above 0 and at most 1".into(),
            });
        }
        let lower = self.lower_lod_targets(t)?;
        let Some(Source::Model { model, section, .. }) = self.find(t).map(|o| &o.source) else {
            return Err(Error::NotOpen(t.id()));
        };
        let (model, section) = (model.clone(), *section);
        let weighted = self.ops(t).iter().any(MeshOp::writes_weights);
        let high = Mesh::clone(self.mesh(t).ok_or_else(|| Error::NotOpen(t.id()))?);
        let high_parts = [self.own_parts(t), self.brought_parts(t).to_vec()].concat();
        let mut made = Vec::with_capacity(lower.len());
        for (rank, &x) in lower.iter().enumerate() {
            let Some(current) = self.mesh(x) else {
                return Err(Error::NotOpen(x.id()));
            };
            let ratio = lod_ratio(ratios, rank);
            let refused = |reason: String| Error::Refused { target: x.id(), reason };
            let mut simple = high.clone();
            for op in simplify_ops(ratio) {
                simple
                    .apply(&op)
                    .map_err(|e| refused(format!("simplifying {t} to {ratio}: {e}")))?;
            }
            let none: &[u8] = &[];
            let from = model.node_maps.get(section).map_or(none, Vec::as_slice);
            let to = model.node_maps.get(x.index as usize).map_or(none, Vec::as_slice);
            // The higher section may follow bones the lower one lacks, its
            // own or ones its weights were given here: the lower one's save
            // writes it a map with them.
            let used: BTreeSet<u8> = simple
                .vert_ids()
                .filter_map(|v| simple.skin(v))
                .flat_map(|s| s.shares().map(|x| x.0).collect::<Vec<_>>())
                .collect();
            let grown = weighted || used.iter().any(|&n| node_between(from, to, n).is_none());
            let (from, to) = if grown {
                let from = self.section_bones(t)?.to_vec();
                let to = widened(&from, &self.section_bones(x)?, &used);
                (from, to)
            } else {
                (from.to_vec(), to.to_vec())
            };
            let mut lod = current
                .with_geometry_of(&simple, |n| node_between(&from, &to, n))
                .map_err(|e| refused(e.to_string()))?;
            let own = self.own_parts(x);
            let mut parts = Parts { own: own.len(), all: own };
            lod.renumber_groups(|group, material| match high_parts.get(usize::from(group)) {
                Some(part) => parts.place(part, material, |n| used.contains(&n).then(|| node_between(&from, &to, n)).flatten()),
                None => group,
            });
            let brought = parts.all.split_off(parts.own);
            if grown {
                self.check_bones_of(x, &lod, &to)?;
            }
            made.push((x, ratio, lod, grown.then_some(to), brought));
        }
        let before = self.state.clone();
        self.record(before, None, "make the lower LODs");
        let mut out = Vec::with_capacity(made.len());
        for (x, ratio, lod, to, brought) in made {
            self.state.parts.retain(|p| p.0 != x);
            if !brought.is_empty() {
                self.state.parts.push((x, Arc::new(brought)));
            }
            if let Some(to) = to {
                self.put_bones(x, to);
            }
            let mut log = self.ops(t).to_vec();
            log.extend(simplify_ops(ratio));
            let faces = lod.face_count();
            let entry = (x, Arc::new(lod), Arc::new(log));
            match self.state.edits.iter_mut().find(|e| e.0 == x) {
                Some(e) => *e = entry,
                None => self.state.edits.push(entry),
            }
            out.push(AutoLod { target: x, ratio, faces });
        }
        self.state.lower_lods.retain(|&x| x != t);
        self.rev += 1;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lower_sections_are_the_levels_below_nearest_first() {
        // Two permutations: section 5 at the top level of one, at level 3
        // of the other; -1 and the section itself are skipped.
        let lods = [[0, 1, 2, 3, 4, 5], [-1, 7, 2, 5, 5, -1], [9, 9, 9, 9, 9, 9]];
        assert_eq!(lower_sections(&lods, 5), vec![4, 2, 3, 7, 1, 0]);
        assert_eq!(lower_sections(&lods, 9), Vec::<i16>::new());
        assert_eq!(lower_sections(&lods, 0), Vec::<i16>::new(), "nothing below the lowest level");
    }

    #[test]
    fn ratios_run_out_by_halving() {
        let r = [0.5, 0.2];
        assert_eq!(lod_ratio(&r, 0), 0.5);
        assert_eq!(lod_ratio(&r, 1), 0.2);
        assert_eq!(lod_ratio(&r, 2), 0.1);
        assert_eq!(lod_ratio(&r, 3), 0.05);
        assert_eq!(lod_ratio(&DEFAULT_LOD_RATIOS, 4), 0.03125);
    }

    #[test]
    fn nodes_pass_through_both_node_maps() {
        assert_eq!(node_between(&[], &[], 3), Some(3));
        assert_eq!(node_between(&[4, 9], &[], 1), Some(9));
        assert_eq!(node_between(&[4, 9], &[9, 4], 0), Some(1));
        assert_eq!(node_between(&[], &[2, 3], 3), Some(1));
        assert_eq!(node_between(&[4, 9], &[4], 1), None, "model node 9 is not in the lower section");
        assert_eq!(node_between(&[4], &[4], 2), None, "past the high section's map");
    }

    #[test]
    fn a_lower_section_takes_the_bones_it_lacks() {
        // A hull on its frame and an axle; the plainer copy knew the frame.
        let (from, to) = ([4, 9, 12], [2, 4]);
        let wide = widened(&from, &to, &BTreeSet::from([0, 1]));
        assert_eq!(wide, [2, 4, 9], "its own keep their places, and a bone nothing follows stays out");
        assert_eq!(node_between(&from, &wide, 1), Some(2));
        assert_eq!(widened(&from, &wide, &BTreeSet::from([0, 1])), wide);
    }

    #[test]
    fn a_face_goes_to_the_part_that_draws_the_same() {
        use crate::grow::tests::part;
        let glass = |material| {
            let mut p = part(3, 0xb, material);
            p[0] = 4;
            p[CENTROID_NODES] = 1;
            p
        };
        let mut parts = Parts { all: vec![part(6, 0xb, 2), part(3, 0xb, 0)], own: 2 };
        let bone = |n: u8| (n == 1).then_some(5);
        assert_eq!(parts.place(&part(3, 0xb, 0), 0, bone), 1, "its own of that material, wherever it is");
        assert_eq!(parts.place(&glass(2), 2, bone), 2, "another kind of the same material is another part");
        assert_eq!(parts.place(&glass(2), 2, bone), 2, "brought once");
        assert_eq!(parts.all.len(), 3);
        let brought = &parts.all[2];
        assert_eq!((u16_at(brought, 0), u16_at(brought, 4), u16_at(brought, 0xc)), (4, 2, 0));
        assert_eq!(brought[CENTROID_NODES..CENTROID_WEIGHTS], [5, 0, 0, 0]);
    }
}
