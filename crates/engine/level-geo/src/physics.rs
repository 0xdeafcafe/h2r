//! Physics keys into a wide structure's collidable surfaces
//! (docs/engine/wide-geometry.md, "Physics keys").
//!
//! A level key is three type bits over 29 (`key >> 29`; docs/formats/mopp/mopp.md,
//! "Keys"). Retail packs a structure surface into 16 of them (type 1) and
//! an instance's surface into 13 (type 5); a wide level's surface fits
//! neither. A wide structure keys each of its collidables as type 7, the
//! low 29 bits its index in [`StructureGeo`]. [`pack`] and [`unpack`] are
//! the one place the key is made and read.
//!
//! The collidables are numbered in one order ([`order`]), which the program
//! that emits the keys and the store that answers them both follow: every
//! surface of the structure BSP in index order, then each placement of
//! the structure in index order, every surface of its definition's BSP in
//! index order.

use crate::ids::{Narrow, PlacementId, SurfaceId, check};

/// The key type of a wide collidable.
pub const KEY_TYPE: u32 = 7;
/// Where the type sits in a key.
pub const TYPE_SHIFT: u32 = 29;
/// The largest collidable index a key holds: 29 bits.
pub const MAX_INDEX: u32 = (1 << TYPE_SHIFT) - 1;

/// A key's type, `key >> 29`.
pub const fn key_type(key: u32) -> u32 {
    key >> TYPE_SHIFT
}

/// Collidable `index` as a type 7 key; an index past [`MAX_INDEX`] is the
/// named gap `geo: physics key: collidable <index>`.
pub fn pack(index: u32) -> Result<u32, Narrow> {
    check("physics key", "collidable", index.into(), MAX_INDEX.into())?;
    Ok(KEY_TYPE << TYPE_SHIFT | index)
}

/// The collidable index of a type 7 key; none for any other type.
pub const fn unpack(key: u32) -> Option<u32> {
    if key_type(key) == KEY_TYPE {
        Some(key & MAX_INDEX)
    } else {
        None
    }
}

/// One collidable surface of a wide structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collidable {
    /// The BSP the surface is in: its index in the structure's collision
    /// block (0 the structure's, `1 + d` definition `d`'s).
    pub bsp: u32,
    /// The placement the surface stands under; [`PlacementId::NONE`] for a
    /// surface of the structure BSP.
    pub placement: PlacementId,
    pub surface: SurfaceId,
}

/// The collidables of a structure in key order: `structure` surfaces of
/// BSP 0, then for each placement in index order the surfaces of the BSP
/// it names, `(bsp, surfaces)`. A placement that names no BSP passes 0
/// surfaces and keys nothing.
pub fn order(structure: u32, placements: &[(u32, u32)]) -> impl Iterator<Item = Collidable> + '_ {
    let own = (0..structure).map(|s| Collidable {
        bsp: 0,
        placement: PlacementId::NONE,
        surface: SurfaceId::new(s),
    });
    let placed = placements.iter().enumerate().flat_map(|(p, &(bsp, surfaces))| {
        (0..surfaces).map(move |s| Collidable {
            bsp,
            placement: PlacementId::new(p as u32),
            surface: SurfaceId::new(s),
        })
    });
    own.chain(placed)
}

/// The pane a breakable collidable belongs to, as retail's key filter
/// `0x001ef3e0` hands it to the pane test `0x00184000`: the surface's
/// breakable index (its `u8`, `+5` of a guest surface) and the instance it
/// stands under, `u32::MAX` for the structure, else the placement. The
/// pane is whole while its bit in the guest's per-structure mask is set
/// (docs/engine/wide-geometry.md, "Glass").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pane {
    pub breakable: u8,
    pub instance: u32,
}

/// A wide structure's collidables with the convex polygon of each, in the
/// level's space, as the polygon builder `0x001edd00` would write its ring
/// (`x, y, z` bits, the surface's winding, a placement's transform
/// applied), the material row the polygon carries, and the breakable index
/// of each surface with the breakable flag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StructureGeo {
    collidables: Vec<Collidable>,
    materials: Vec<u16>,
    /// Collidable `i`'s breakable index: some for a surface with the
    /// breakable flag.
    breakables: Vec<Option<u8>>,
    /// Collidable `i`'s ring is `points[starts[i]..starts[i + 1]]`.
    starts: Vec<u32>,
    points: Vec<[u32; 3]>,
}

impl StructureGeo {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `collidable` with its `ring` and `material` and returns its
    /// key. An index past [`MAX_INDEX`], or more ring points than a `u32`
    /// counts, is refused by name and nothing is added. A surface with no
    /// ring is kept, so the indices stay in [`order`]; its polygon is empty.
    pub fn push(&mut self, collidable: Collidable, ring: &[[u32; 3]], material: u16) -> Result<u32, Narrow> {
        self.push_pane(collidable, ring, material, None)
    }

    /// [`StructureGeo::push`] for a surface that may be a pane: `breakable`
    /// is the surface's breakable index when it has the breakable flag.
    pub fn push_pane(
        &mut self,
        collidable: Collidable,
        ring: &[[u32; 3]],
        material: u16,
        breakable: Option<u8>,
    ) -> Result<u32, Narrow> {
        let index = u32::try_from(self.collidables.len()).unwrap_or(u32::MAX);
        let key = pack(index)?;
        if self.starts.is_empty() {
            self.starts.push(0);
        }
        let end = self.points.len() as u64 + ring.len() as u64;
        check("physics key", "ring points", end, u32::MAX.into())?;
        self.points.extend_from_slice(ring);
        self.starts.push(end as u32);
        self.collidables.push(collidable);
        self.materials.push(material);
        self.breakables.push(breakable);
        Ok(key)
    }

    /// The pane collidable `index` belongs to; none for a surface without
    /// the breakable flag or an index past the last.
    pub fn pane(&self, index: u32) -> Option<Pane> {
        let breakable = (*self.breakables.get(index as usize)?)?;
        let placement = self.collidables.get(index as usize)?.placement;
        Some(Pane {
            breakable,
            instance: if placement.is_none() { u32::MAX } else { placement.get() },
        })
    }

    pub fn len(&self) -> usize {
        self.collidables.len()
    }

    pub fn is_empty(&self) -> bool {
        self.collidables.is_empty()
    }

    /// The collidable with this index.
    pub fn collidable(&self, index: u32) -> Option<&Collidable> {
        self.collidables.get(index as usize)
    }

    /// The material row of collidable `index`.
    pub fn material(&self, index: u32) -> Option<u16> {
        self.materials.get(index as usize).copied()
    }

    /// The ring of collidable `index`; empty for a surface with none.
    pub fn ring(&self, index: u32) -> Option<&[[u32; 3]]> {
        let i = index as usize;
        let (&start, &end) = (self.starts.get(i)?, self.starts.get(i + 1)?);
        self.points.get(start as usize..end as usize)
    }

    /// The polygon a type 7 `key` names: its ring and material. None for
    /// another type, an index past the last collidable, or a surface with
    /// no ring.
    pub fn polygon(&self, key: u32) -> Option<(&[[u32; 3]], u16)> {
        let index = unpack(key)?;
        let ring = self.ring(index)?;
        if ring.is_empty() {
            return None;
        }
        Some((ring, self.material(index)?))
    }

    /// Every collidable with a polygon, by key, for the writer of the
    /// program that emits the keys.
    pub fn keyed_polygons(&self) -> impl Iterator<Item = (u32, &[[u32; 3]])> + '_ {
        (0..self.collidables.len() as u32).filter_map(|i| {
            let ring = self.ring(i)?;
            (!ring.is_empty()).then_some((KEY_TYPE << TYPE_SHIFT | i, ring))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_packs_and_unpacks_at_its_bounds() {
        for index in [0, 1, 0xfffe, 0xffff, 0x1_0000, 0x1_0001, MAX_INDEX - 1, MAX_INDEX] {
            let key = pack(index).unwrap();
            assert_eq!(key_type(key), KEY_TYPE, "{index:#x}");
            assert_eq!(unpack(key), Some(index), "{index:#x}");
        }
        assert_eq!(pack(0), Ok(0xe000_0000));
        assert_eq!(pack(0xffff), Ok(0xe000_ffff));
        // Past 16 bits the index runs into the field a retail key keeps for
        // a part (`key >> 16 & 0x1fff`); a type 7 key has no such field.
        assert_eq!(pack(0x1_0000), Ok(0xe001_0000));
        assert_eq!(pack(MAX_INDEX), Ok(u32::MAX));
    }

    #[test]
    fn an_index_past_29_bits_is_refused_by_name() {
        for index in [MAX_INDEX + 1, 0x4000_0000, u32::MAX] {
            let e = pack(index).unwrap_err();
            assert_eq!((e.record, e.field, e.value), ("physics key", "collidable", u64::from(index)));
        }
        assert_eq!(pack(1 << 29).unwrap_err().to_string(), "geo: physics key: collidable 536870912");
    }

    #[test]
    fn keys_of_types_0_to_6_are_not_collidables() {
        for key in [0, 0x0000_ffff, 0x2000_0001, 0x4001_0002, 0x6000_0003, 0x8000_0004, 0xa003_0005, 0xc001_0005, 0xd000_0001, 0xdfff_ffff] {
            assert_ne!(key_type(key), KEY_TYPE, "{key:#010x}");
            assert_eq!(unpack(key), None, "{key:#010x}");
        }
        assert_eq!(unpack(0xe000_0000), Some(0));
        assert_eq!(unpack(0xffff_ffff), Some(MAX_INDEX));
    }

    #[test]
    fn the_order_is_the_structure_then_each_placement() {
        let got: Vec<_> = order(2, &[(3, 1), (1, 0), (2, 2)]).collect();
        let c = |bsp, placement: u32, surface| Collidable {
            bsp,
            placement: if placement == u32::MAX { PlacementId::NONE } else { PlacementId::new(placement) },
            surface: SurfaceId::new(surface),
        };
        assert_eq!(
            got,
            [c(0, u32::MAX, 0), c(0, u32::MAX, 1), c(3, 0, 0), c(2, 2, 0), c(2, 2, 1)]
        );
    }

    #[test]
    fn the_store_answers_a_key_with_its_ring_and_material() {
        let mut geo = StructureGeo::new();
        let mut all = order(3, &[]);
        let square = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]];
        assert_eq!(geo.push(all.next().unwrap(), &square, 4), Ok(0xe000_0000));
        assert_eq!(geo.push(all.next().unwrap(), &[], 5), Ok(0xe000_0001));
        assert_eq!(geo.push(all.next().unwrap(), &square[..3], 6), Ok(0xe000_0002));
        assert_eq!(geo.len(), 3);
        assert_eq!(geo.polygon(0xe000_0000), Some((&square[..], 4)));
        assert_eq!(geo.polygon(0xe000_0001), None, "no ring");
        assert_eq!(geo.ring(1), Some(&[][..]));
        assert_eq!(geo.polygon(0xe000_0002), Some((&square[..3], 6)));
        assert_eq!(geo.polygon(0xe000_0003), None, "past the last");
        assert_eq!(geo.polygon(0x2000_0000), None, "a type 1 key");
        let keys: Vec<u32> = geo.keyed_polygons().map(|(k, _)| k).collect();
        assert_eq!(keys, [0xe000_0000, 0xe000_0002]);
    }

    #[test]
    fn a_pane_names_its_breakable_index_and_instance() {
        let mut geo = StructureGeo::new();
        let mut all = order(2, &[(1, 1)]);
        let square = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]];
        geo.push(all.next().unwrap(), &square, 4).unwrap();
        geo.push_pane(all.next().unwrap(), &square, 4, Some(7)).unwrap();
        geo.push_pane(all.next().unwrap(), &square, 4, Some(0)).unwrap();
        assert_eq!(geo.pane(0), None, "not breakable");
        assert_eq!(geo.pane(1), Some(Pane { breakable: 7, instance: u32::MAX }), "the structure's");
        assert_eq!(geo.pane(2), Some(Pane { breakable: 0, instance: 0 }), "placement 0's");
        assert_eq!(geo.pane(3), None, "past the last");
    }
}
