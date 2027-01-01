//! The full member in its home slot owns every source component. Other
//! slots share entire components reachable from terrain or authored hints.
//! Never break a sector ring or turn an interior link into a boundary.
use super::*;

// An existing H2 index may not use the sentinel. BSP2D node indices have
// a separate 31-bit address space, so keep the local maps in usize.
pub(super) struct Rows {
    ids: Option<Vec<usize>>,
    pub len: usize,
}

impl Rows {
    fn all(len: usize) -> Self {
        Self { ids: None, len }
    }

    fn select(keep: impl Iterator<Item = bool>) -> Self {
        let mut len = 0;
        let ids = keep
            .map(|v| {
                if !v {
                    return usize::MAX;
                }
                len += 1;
                len - 1
            })
            .collect();
        Self {
            ids: Some(ids),
            len,
        }
    }

    pub fn kept(&self, i: usize) -> bool {
        self.ids.as_ref().is_none_or(|ids| ids[i] != usize::MAX)
    }

    fn local(&self, i: u32) -> Result<u32> {
        let result = match &self.ids {
            Some(ids) => ids.get(i as usize).copied().unwrap_or(usize::MAX),
            None => i as usize,
        };
        if result >= self.len {
            return Err(invalid(format!(
                "navigation reference {i} outside the {} of {} rows kept",
                self.len,
                self.ids.as_ref().map_or(self.len, Vec::len)
            )));
        }
        Ok(result as u32)
    }

    pub fn rebase(&self, i: u32, base: usize) -> Result<u16> {
        index(self.local(i)?, self.len, base)
    }

    pub fn optional(&self, i: u16, base: usize) -> Result<u16> {
        if i == NONE {
            Ok(NONE)
        } else {
            self.rebase(i.into(), base)
        }
    }
}

pub(super) struct Projection {
    pub sectors: Rows,
    pub links: Rows,
    pub nodes: Rows,
}

impl Projection {
    pub fn reference(&self, raw: u32, pf: &PathfindingData) -> Result<Ref> {
        let local = match Ref(raw).target() {
            RefTarget::None => Ref::NONE,
            RefTarget::Sector(i) => Ref::sector(self.sectors.local(i)?),
            RefTarget::Node(i) => Ref::node(self.nodes.local(i)?),
        };
        reference(local.0, self.sectors.len, self.nodes.len, pf)
    }

    pub fn read(nav: &Struct, whole: bool) -> Result<Self> {
        let sectors = block(nav, "sectors")?;
        let links = block(nav, "links")?;
        let nodes = block(nav, "bsp2d_nodes")?;
        let ns = sectors.len();
        let nl = links.len();
        // Rails carry original sector IDs into the cross-member join.
        if whole || !block(nav, "jump_seams")?.is_empty() {
            return Ok(Self {
                sectors: Rows::all(ns),
                links: Rows::all(nl),
                nodes: Rows::all(nodes.len()),
            });
        }
        if ns > NONE as usize || nl > NONE as usize {
            return Err(invalid("navigation member exceeds local index space"));
        }
        let sector = |i| index(i, ns, 0).map(usize::from);
        let link = |i| index(i, nl, 0).map(|v| ns + usize::from(v));
        let mut groups = Groups::new(ns + nl);
        for (i, s) in sectors.iter().enumerate() {
            if int(s, "first_link")? != -1 {
                groups.union(i, link(int(s, "first_link")? as u32)?);
            }
            if int(s, "hint_index")? as u16 != NONE {
                groups.pin(i);
            }
        }
        for (i, l) in links.iter().enumerate() {
            for key in ["left_sector", "right_sector"] {
                let id = int(l, key)? as u16;
                if id != NONE {
                    groups.union(ns + i, sector(id.into())?);
                }
            }
            for key in ["forward_link", "reverse_link"] {
                let id = int(l, key)? as u16;
                if id != NONE {
                    groups.union(ns + i, link(id.into())?);
                }
            }
            if int(l, "hint_index")? as u16 != NONE {
                groups.pin(ns + i);
            }
        }
        // Keep both ends of each directed hint, even if ordinary links
        // alone couldn't reach the far end. Door and seam owners are
        // pinned above, before the usual source validation and welding.
        for h in block(nav, "pathfinding_hints")? {
            match int(h, "hint_type")? {
                0 => groups.pin(link(int(h, "hint_data_0")? as u32)?),
                1 | 6 => groups.pin(sector((int(h, "hint_data_2")? as u32) >> 16)?),
                5 => groups.pin(sector(int(h, "hint_data_0")? as u16 as u32)?),
                _ => {}
            }
        }
        // Keep all terrain trees and the standalone XY projection even
        // in a partial slot. Object-only projections have no H2 root.
        let mut used = vec![false; nodes.len()];
        let mut stack = Vec::new();
        for row in block(nav, "bsp2d_refs")?
            .iter()
            .chain(block(nav, "auxiliary_bsp2d_refs")?)
        {
            stack.push(int(row, "node_ref_or_sector_ref")? as u32);
            while let Some(raw) = stack.pop() {
                match Ref(raw).target() {
                    RefTarget::None => {}
                    RefTarget::Sector(i) => groups.pin(sector(i)?),
                    RefTarget::Node(i) => {
                        let node = nodes
                            .get(i as usize)
                            .ok_or_else(|| invalid("navigation 2D reference out of bounds"))?;
                        if !std::mem::replace(&mut used[i as usize], true) {
                            stack.push(int(node, "left_child")? as u32);
                            stack.push(int(node, "right_child")? as u32);
                        }
                    }
                }
            }
        }
        Ok(Self {
            sectors: Rows::select((0..ns).map(|i| groups.pinned(i))),
            links: Rows::select((ns..ns + nl).map(|i| groups.pinned(i))),
            nodes: Rows::select(used.into_iter()),
        })
    }
}

struct Groups {
    parents: Vec<usize>,
    pinned: Vec<bool>,
}

impl Groups {
    fn new(n: usize) -> Self {
        Self {
            parents: (0..n).collect(),
            pinned: vec![false; n],
        }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parents[i] != i {
            self.parents[i] = self.parents[self.parents[i]];
            i = self.parents[i];
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        let (lo, hi) = (a.min(b), a.max(b));
        self.parents[hi] = lo;
        self.pinned[lo] = self.pinned[lo] || self.pinned[hi];
    }

    fn pin(&mut self, i: usize) {
        let root = self.root(i);
        self.pinned[root] = true;
    }

    fn pinned(&mut self, i: usize) -> bool {
        let root = self.root(i);
        self.pinned[root]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_entire_anchored_components_in_source_order() {
        let mut groups = Groups::new(7);
        groups.union(0, 3);
        groups.union(1, 4);
        groups.union(2, 5);
        groups.pin(5);
        groups.union(4, 6);
        groups.union(6, 5);
        let rows = Rows::select((0..7).map(|i| groups.pinned(i)));
        assert_eq!(rows.len, 5);
        assert_eq!(rows.rebase(1, 7).unwrap(), 7);
        assert_eq!(rows.rebase(6, 7).unwrap(), 11);
        assert_eq!(rows.optional(NONE, 7).unwrap(), NONE);
        for i in [0, 3, 7] {
            assert!(rows.rebase(i, 7).is_err());
        }
        assert!(rows.rebase(6, NONE as usize - 4).is_err());
    }
}
