//! A jump across BSPs is stored as two independent take-off rails with
//! the same scenario user-jump index. Their sector boundaries can differ.
//! Bind only the portions with corresponding positions on the other rail.
use super::*;

#[derive(Default)]
pub(super) struct Rails(BTreeMap<u16, Vec<Vec<Part>>>);

#[derive(Clone, Copy)]
struct Part {
    vertices: [u16; 2],
    sector: u16,
    flags: u16,
    span: [f32; 2],
}

impl Rails {
    /// Return the local hint IDs to remove from the regular chains.
    pub(super) fn read(&mut self, nav: &Struct, ns: usize, nv: usize) -> Result<Vec<bool>> {
        let hints = block(nav, "pathfinding_hints")?;
        let vertices = block(nav, "vertices")?;
        let sectors = block(nav, "sectors")?;
        let mut removed = vec![false; hints.len()];
        let mut seen = std::collections::BTreeSet::new();
        for (local, seam) in block(nav, "jump_seams")?.iter().enumerate() {
            let jump = int(seam, "user_jump_index")? as u16;
            let length = seam.float("rail_length").unwrap_or(0.);
            if jump == NONE || !seen.insert(jump) || !length.is_finite() || length <= 0. {
                return Err(invalid("invalid navigation jump rail"));
            }
            let mut parts = Vec::new();
            let mut start = 0.;
            for item in block(seam, "jump_hints")? {
                let id = int(item, "jump_index")? as u16;
                let i = index(id.into(), hints.len(), 0)? as usize;
                let h = &hints[i];
                let a = int(h, "hint_data_0")? as u32;
                let c = int(h, "hint_data_2")? as u32;
                let src = index(c >> 16, sectors.len(), 0)?;
                if removed[i]
                    || int(h, "hint_type")? != 1
                    || int(h, "hint_data_1")? as u32 != (0xffff_0000 | local as u32)
                    || int(h, "hint_data_3")? != 0xffff
                    || c & 4 == 0
                    || int(&sectors[src as usize], "path_finding_sector_flags")? & 4 != 0
                {
                    return Err(invalid("invalid navigation jump seam operands"));
                }
                let mut at = int(&sectors[src as usize], "hint_index")? as u16;
                for _ in 0..hints.len() {
                    if at == id || at == NONE {
                        break;
                    }
                    let row = &hints[index(at.into(), hints.len(), 0)? as usize];
                    at = int(row, "next_hint_index")? as u16;
                }
                if at != id {
                    return Err(invalid("unbound navigation jump seam"));
                }
                removed[i] = true;
                let ends = [
                    index(a & 0xffff, vertices.len(), nv)?,
                    index(a >> 16, vertices.len(), nv)?,
                ];
                let point = |v: u16| floats::<3>(&vertices[v as usize - nv], "point");
                let (p, q) = (point(ends[0])?, point(ends[1])?);
                let distance = (0..3)
                    .map(|axis| (p[axis] - q[axis]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                if !distance.is_finite() || distance <= 0. {
                    return Err(invalid("empty navigation jump segment"));
                }
                let end = start + distance / length;
                parts.push(Part {
                    vertices: ends,
                    sector: index(src.into(), sectors.len(), ns)?,
                    flags: c as u16 & !4,
                    span: [start, end],
                });
                start = end;
            }
            if (start - 1.).abs() > 0.001 || parts.is_empty() {
                return Err(invalid("incomplete navigation jump rail"));
            }
            parts.last_mut().unwrap().span[1] = 1.;
            self.0.entry(jump).or_default().push(parts);
        }
        Ok(removed)
    }

    pub(super) fn join(self, pf: &mut PathfindingData) -> Result<usize> {
        let mut absent = 0;
        for rails in self.0.values() {
            let [left, right] = rails.as_slice() else {
                if rails.len() != 1 {
                    return Err(invalid("ambiguous navigation jump seam"));
                }
                absent += 1;
                continue;
            };
            for a in left {
                for b in right {
                    let start = a.span[0].max(b.span[0]);
                    let end = a.span[1].min(b.span[1]);
                    if start >= end {
                        continue;
                    }
                    let src = a.clip(pf, start, end)?;
                    let dest = b.clip(pf, start, end)?;
                    src.connect(pf, dest)?;
                    dest.connect(pf, src)?;
                }
            }
        }
        Ok(absent)
    }
}

impl Part {
    fn clip(self, pf: &mut PathfindingData, start: f32, end: f32) -> Result<Self> {
        let mut vertices = self.vertices;
        for (i, t) in [start, end].into_iter().enumerate() {
            if self.span[i] == t {
                continue;
            }
            let f = (t - self.span[0]) / (self.span[1] - self.span[0]);
            let [a, b] = self.vertices.map(|id| pf.vertices[id as usize]);
            vertices[i] = index(0, 1, pf.vertices.len())?;
            pf.vertices
                .push(std::array::from_fn(|k| a[k] + f * (b[k] - a[k])));
        }
        Ok(Self {
            vertices,
            span: [start, end],
            ..self
        })
    }

    fn connect(self, pf: &mut PathfindingData, target: Self) -> Result<()> {
        let id =
            i16::try_from(pf.hints.len()).map_err(|_| invalid("navigation jump hint limit"))?;
        let head = &mut pf.sectors[self.sector as usize].hint;
        let pair = |[lo, hi]: [u16; 2]| u32::from(lo) | (u32::from(hi) << 16);
        let words = [
            pair(self.vertices),
            pair(target.vertices),
            pair([self.flags, target.sector]),
            u32::MAX,
        ];
        let identity = |i| Ok(i);
        pf.hints
            .push(hint(1, *head, words, identity, identity, |_| {
                Err(invalid("link in jump seam"))
            })?);
        *head = id as u16;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(sector: u16, vertices: [u16; 2], span: [f32; 2]) -> Part {
        Part {
            vertices,
            sector,
            flags: 0x7f00,
            span,
        }
    }

    #[test]
    fn unmatched_rail_stays_closed_and_split_landing_preserves_both_sectors() {
        let mut pf = super::super::tests::pair();
        let left = vec![part(0, [0, 1], [0., 1.])];
        let right = vec![part(1, [3, 4], [0., 0.25]), part(1, [4, 5], [0.25, 1.])];
        let mut rails = Rails::default();
        rails.0.insert(104, vec![left.clone()]);
        assert_eq!(rails.join(&mut pf).unwrap(), 1);
        assert!(pf.hints.is_empty());
        let mut rails = Rails::default();
        rails.0.insert(104, vec![left, right]);
        assert_eq!(rails.join(&mut pf).unwrap(), 0);
        assert_eq!(pf.hints.len(), 4);
        assert_eq!(pf.vertices[6], [0.25, 0., 0.]);
        assert_eq!(pf.vertices[7], pf.vertices[6]);
        for (i, row) in pf.hints.iter().enumerate() {
            let w = |n: usize| u16::from_le_bytes([row[n], row[n + 1]]);
            assert_eq!(w(0), 1);
            assert_eq!(w(2), if i < 2 { NONE } else { i as u16 - 2 });
            assert_eq!(w(12), 0x7f00);
            assert_eq!(w(14), 1 - i as u16 % 2);
            assert_eq!(&row[16..], &[0xff; 4]);
        }
        assert_eq!(pf.sectors[0].hint, 2);
        assert_eq!(pf.sectors[1].hint, 3);
    }

    #[test]
    #[ignore = "reads jump-seam pairs from the Halo 3 disc ($H3_ISO)"]
    fn disc_navigation_jump_rails() {
        use h3_map::{campaign, disc};
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let inventory = campaign::inventory(open().unwrap()).unwrap();
        for (stem, count) in [("070_waste", 14), ("100_citadel", 2)] {
            let entry = inventory.iter().find(|m| m.info.scenario == stem).unwrap();
            let mut set = disc::open_set(open, stem).unwrap();
            let mission = campaign::read_mission(&mut set.main, entry).unwrap();
            let mut rails = Rails::default();
            for bsp in &mission.bsps {
                let raw = set.main.read_typed(bsp.tag).unwrap();
                for nav in block(&raw.root, "pathfinding_data").unwrap() {
                    rails.read(nav, 0, 0).unwrap();
                }
            }
            assert_eq!(rails.0.len(), count);
            assert!(rails.0.values().all(|r| r.len() == 2));
            if stem == "070_waste" {
                let r = &rails.0[&104];
                assert_eq!(r[0][0].sector, 687);
                assert_eq!(r[1][0].sector, 5503);
                assert_eq!(r[0][0].flags, 0x7f00);
            }
        }
    }
}
