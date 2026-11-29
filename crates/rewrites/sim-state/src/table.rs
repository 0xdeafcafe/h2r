//! The object views over the table itself (docs/engine/sim-world-design.md,
//! slice O2): the same answers as [`crate::objects`] and [`crate::object`],
//! read from [`sim_objects::ObjectRecord`]s through
//! [`sim_objects::ObjectCore`] accessors instead of through guest memory.
//! No `PoolMem`, no address and no fault: a body shorter than the core is a
//! named panic (`ObjectRecord::core`), as it is a table that disagrees with
//! itself.
//!
//! Like the guest views these hold borrows for the call and cache nothing.

use guest_layout::Datum;
use guest_layout::object::NODE_MATRIX_SIZE;
use sim_objects::{ObjectCore, ObjectRecord, ObjectTable, ProjectilePart};

use crate::{NodeMatrix, ObjectFlags, ObjectId, ObjectKind, Sphere, Transform, Vitality};

/// Every live object, in slot order.
pub fn table_objects(table: &ObjectTable) -> impl Iterator<Item = TableObject<'_>> {
    table.iter().map(move |(h, rec)| TableObject { table, id: ObjectId(h.raw()), rec })
}

/// The live object `id` names, `None` for a stale or absent id.
pub fn table_object(table: &ObjectTable, id: ObjectId) -> Option<TableObject<'_>> {
    table.by_raw(id.0).map(|rec| TableObject { table, id, rec })
}

/// One live object, read from its record.
#[derive(Clone, Copy)]
pub struct TableObject<'a> {
    table: &'a ObjectTable,
    id: ObjectId,
    rec: &'a ObjectRecord,
}

impl<'a> TableObject<'a> {
    pub fn id(&self) -> ObjectId {
        self.id
    }

    /// The header type byte, including values outside the known type table.
    pub fn kind_byte(&self) -> u8 {
        self.rec.kind
    }

    /// The kind, `None` for a value outside the type table.
    pub fn kind(&self) -> Option<ObjectKind> {
        ObjectKind::from_u8(self.rec.kind)
    }

    pub fn flag_bits(&self) -> u8 {
        self.rec.flags
    }

    pub fn flags(&self) -> ObjectFlags {
        ObjectFlags::from_bits(self.rec.flags)
    }

    /// The index in this kind's scenario placement block.
    pub fn placement(&self) -> Option<u16> {
        u16::try_from(self.rec.field(ObjectCore::PLACEMENT_INDEX)).ok()
    }

    /// The definition tag.
    pub fn definition(&self) -> Datum {
        self.rec.field(ObjectCore::DEFINITION)
    }

    /// The object it is attached to.
    pub fn parent(&self) -> Option<ObjectId> {
        self.rec.field(ObjectCore::PARENT).get().map(ObjectId)
    }

    /// Its attached children: first child, then siblings. Stops at a
    /// handle that does not resolve, and after as many children as the
    /// pool has slots, so a corrupt cycle ends.
    pub fn children(&self) -> impl Iterator<Item = TableObject<'a>> + 'a {
        let table = self.table;
        let mut next = Some(self.rec.field(ObjectCore::FIRST_CHILD));
        let mut left = 1u32 << 16;
        std::iter::from_fn(move || {
            if left == 0 {
                return None;
            }
            left -= 1;
            let child = table_object(table, ObjectId(next.take()?.get()?))?;
            next = Some(child.rec.field(ObjectCore::NEXT_SIBLING));
            Some(child)
        })
    }

    pub fn transform(&self) -> Transform {
        Transform {
            position: self.rec.field(ObjectCore::POSITION),
            forward: self.rec.field(ObjectCore::FORWARD),
            up: self.rec.field(ObjectCore::UP),
            scale: self.rec.field(ObjectCore::SCALE),
        }
    }

    /// A projectile's own part of the body (slice K6). Panics for a body
    /// shorter than a projectile's, as [`ObjectRecord::projectile`] does.
    pub fn projectile(&self) -> ProjectilePart {
        self.rec.projectile()
    }

    /// World units a second.
    pub fn velocity(&self) -> [f32; 3] {
        self.rec.field(ObjectCore::VELOCITY)
    }

    pub fn bounding_sphere(&self) -> Sphere {
        Sphere {
            center: self.rec.field(ObjectCore::BOUND_CENTER),
            radius: self.rec.field(ObjectCore::BOUND_RADIUS),
        }
    }

    /// The second sphere, the one a view of kind not 0 tests.
    pub fn dynamic_sphere(&self) -> Sphere {
        Sphere {
            center: self.rec.field(ObjectCore::DYNAMIC_CENTER),
            radius: self.rec.field(ObjectCore::DYNAMIC_RADIUS),
        }
    }

    /// The type byte the body repeats.
    pub fn body_kind(&self) -> u8 {
        self.rec.field(ObjectCore::BODY_KIND)
    }

    pub fn vitality(&self) -> Vitality {
        Vitality {
            body: self.rec.field(ObjectCore::HEALTH),
            shield: self.rec.field(ObjectCore::SHIELD),
            flags: self.rec.field(ObjectCore::DAMAGE_FLAGS),
        }
    }

    /// The node matrices: where they start in the body and how many, `None`
    /// when it has none.
    fn node_block(&self) -> Option<(usize, usize)> {
        let size = u32::from(self.rec.field(ObjectCore::NODES_SIZE));
        let offset = self.rec.field(ObjectCore::NODES_OFFSET);
        (offset > 0 && size >= NODE_MATRIX_SIZE).then(|| (offset as usize, (size / NODE_MATRIX_SIZE) as usize))
    }

    pub fn node_count(&self) -> usize {
        self.node_block().map_or(0, |(_, n)| n)
    }

    /// Copy the node matrices into `out`, as many as fit, and return how
    /// many the object has. A block that runs past the body is a named
    /// panic: the table's body is `body_size` bytes and the offsets are its
    /// own.
    pub fn nodes(&self, out: &mut [NodeMatrix]) -> usize {
        let Some((at, n)) = self.node_block() else {
            return 0;
        };
        for (i, slot) in out.iter_mut().take(n).enumerate() {
            let from = at + i * NODE_MATRIX_SIZE as usize;
            let bytes = self.rec.body.get(from..from + NODE_MATRIX_SIZE as usize).unwrap_or_else(|| {
                panic!(
                    "TableObject::nodes: node {i} at body+{from:#x} is outside the {:#x}-byte body of {:08x}",
                    self.rec.body.len(),
                    self.id.0
                )
            });
            let mut m = [0f32; 13];
            for (v, w) in m.iter_mut().zip(bytes.chunks_exact(4)) {
                *v = f32::from_le_bytes(w.try_into().expect("four bytes"));
            }
            *slot = NodeMatrix(m);
        }
        n
    }

    /// Copy the active render permutation for each model region: the block
    /// holds ten bytes per region, the selections in its first column, as
    /// [`crate::ObjectView::region_permutations`].
    pub fn region_permutations(&self, out: &mut [u8]) -> usize {
        let count = usize::from(self.rec.field(ObjectCore::REGIONS_SIZE)) / 10;
        let offset = self.rec.field(ObjectCore::REGIONS_OFFSET);
        if offset <= 0 || count == 0 {
            return 0;
        }
        let n = count.min(out.len());
        let at = offset as usize;
        let src = self.rec.body.get(at..at + n).unwrap_or_else(|| {
            panic!(
                "TableObject::region_permutations: {n} regions at body+{at:#x} are outside the {:#x}-byte body of {:08x}",
                self.rec.body.len(),
                self.id.0
            )
        });
        out[..n].copy_from_slice(src);
        n
    }
}
