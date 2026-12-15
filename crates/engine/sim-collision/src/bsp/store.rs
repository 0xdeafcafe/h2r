//! Immutable, content-addressed BSP columns. Guest addresses and the watch
//! generation belong to the caller. Only guest indices and decoded values
//! cross a process boundary.
//!
//! [`Layout`] and [`Primary`] are also the `wgeo` collision block's
//! (`super::wide`): the same columns in the same order and alignment,
//! named by the same [`MAGIC`].
use super::{Bsp, Consts, HEADER_WORDS, Leaf, Node, Node2d, Ref, RingEdge, Surface, block, ring};
use crate::store::{Column, atomic_write};
use memmap2::MmapOptions;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

// Small objects cost more to map and index on disk than to decode privately.
pub(super) const MIN_BYTES: u64 = 64 << 10;
/// The decoded layout's name: a change to any column's record bumps it.
pub(super) const MAGIC: &[u8; 8] = b"H2BSP002";
const HEADER: usize = 96;
/// Every column starts on a multiple of this many bytes.
pub(super) const ALIGN: usize = 32;

/// `count` records of `bytes` each from `next` rounded up to [`ALIGN`];
/// `next` moves past them. `None` when the end overflows.
pub(super) fn span(next: &mut usize, count: u32, bytes: usize) -> Option<Range<usize>> {
    let start = next.checked_next_multiple_of(ALIGN)?;
    *next = start.checked_add((count as usize).checked_mul(bytes)?)?;
    Some(start..*next)
}

/// Where each column lies: the primary columns from the layout's start,
/// then the optional ring edges and packed groups from `primary_len`
/// (their ranges are from there).
pub(super) struct Layout {
    pub(super) primary: [Range<usize>; 7],
    pub(super) edges: Range<usize>,
    pub(super) groups: Range<usize>,
    pub(super) primary_len: usize,
    pub(super) optional_len: usize,
}

impl Layout {
    fn overhead(&self) -> usize {
        self.primary_len - self.primary.iter().map(Range::len).sum::<usize>()
    }

    fn fits(&self, room: u64) -> bool {
        self.overhead() as u64 + self.optional_len as u64 <= room
    }

    fn new(header: &[u32; HEADER_WORDS], edges: u32, groups: u32) -> Option<Self> {
        let count = |i: usize| header[2 * i];
        Self::at(
            HEADER,
            [
                count(block::NODES),
                count(block::PLANES),
                count(block::LEAVES),
                count(block::REFS),
                count(block::NODES_2D),
                count(block::SURFACES),
            ],
            edges,
            groups,
        )
    }

    /// The columns from byte `start`, for `counts` nodes, planes, leaves,
    /// references, 2D nodes and surfaces, `edges` ring edges and `groups`
    /// packed groups.
    pub(super) fn at(start: usize, counts: [u32; 6], edges: u32, groups: u32) -> Option<Self> {
        let [nodes, planes, leaves, refs, nodes_2d, surfaces] = counts;
        let mut primary = start;
        let ranges = [
            span(&mut primary, nodes, size_of::<Node>())?,
            span(&mut primary, planes, 16)?,
            span(&mut primary, planes, 1)?,
            span(&mut primary, leaves, size_of::<Leaf>())?,
            span(&mut primary, refs, size_of::<Ref>())?,
            span(&mut primary, nodes_2d, size_of::<Node2d>())?,
            span(&mut primary, surfaces, size_of::<Surface>())?,
        ];
        let mut optional = 0;
        Some(Self {
            primary: ranges,
            edges: span(&mut optional, edges, size_of::<RingEdge>())?,
            groups: span(&mut optional, groups, size_of::<ring::EdgeGroup>())?,
            primary_len: primary.checked_next_multiple_of(ALIGN)?,
            optional_len: optional,
        })
    }
}

/// The seven primary columns, borrowed, in [`Layout::primary`]'s order.
pub(super) struct Primary<'a> {
    pub(super) nodes: &'a [Node],
    pub(super) planes: &'a [[u32; 4]],
    pub(super) axis: &'a [u8],
    pub(super) leaves: &'a [Leaf],
    pub(super) refs: &'a [Ref],
    pub(super) nodes_2d: &'a [Node2d],
    pub(super) surfaces: &'a [Surface],
}

impl<'a> Primary<'a> {
    /// A decoded BSP's columns.
    pub(super) fn of(bsp: &'a Bsp) -> Self {
        Self {
            nodes: &bsp.nodes,
            planes: &bsp.planes,
            axis: &bsp.axis,
            leaves: &bsp.leaves,
            refs: &bsp.refs,
            nodes_2d: &bsp.nodes_2d,
            surfaces: &bsp.surfaces,
        }
    }

    /// Each column's bytes, in order.
    pub(super) fn bytes(&self) -> [&'a [u8]; 7] {
        [
            bytemuck::cast_slice(self.nodes),
            bytemuck::cast_slice(self.planes),
            self.axis,
            bytemuck::cast_slice(self.leaves),
            bytemuck::cast_slice(self.refs),
            bytemuck::cast_slice(self.nodes_2d),
            bytemuck::cast_slice(self.surfaces),
        ]
    }
}

pub(super) struct Key {
    path: PathBuf,
    digest: [u8; 32],
}

impl Key {
    pub(super) fn new(dir: &Path, raw: &[Vec<u8>; 8], consts: &Consts) -> Self {
        let mut hash = Sha256::new();
        hash.update(MAGIC);
        hash.update([u8::from(sim_core::det::host_fast_env())]);
        hash.update(consts.zero.to_le_bytes());
        for value in consts.projection.iter().flatten() {
            hash.update(value.to_le_bytes());
        }
        for block in raw {
            hash.update((block.len() as u64).to_le_bytes());
            hash.update(block);
        }
        let digest = hash.finalize();
        Self {
            path: dir.join(format!("{digest:x}.bsp")),
            digest: digest.into(),
        }
    }

    pub(super) fn open(
        &self,
        addr: u32,
        header: [u32; HEADER_WORDS],
        consts: &Consts,
        hash: u64,
        ring_limit: u64,
    ) -> Option<Bsp> {
        use std::io::Read;
        let mut file = File::open(&self.path).ok()?;
        let mut head = [0; HEADER];
        file.read_exact(&mut head).ok()?;
        if head[..8] != MAGIC[..] || head[8..40] != self.digest || head[80..] != [0; 16] {
            return None;
        }
        let edges = super::word(&head, 40);
        let groups = super::word(&head, 44);
        let layout = Layout::new(&header, edges, groups)?;
        if !layout.fits(ring_limit) {
            return None;
        }
        if file.metadata().ok()?.len()
            != layout.primary_len.checked_add(layout.optional_len)? as u64
        {
            return None;
        }
        // Writers publish new inodes by rename and never modify a published
        // inode. The optional mapping can be released while kernels retain
        // references to the essential columns.
        let primary =
            Arc::new(unsafe { MmapOptions::new().len(layout.primary_len).map(&file).ok()? });
        let optional = if layout.optional_len == 0 {
            None
        } else {
            Some(Arc::new(unsafe {
                MmapOptions::new()
                    .offset(layout.primary_len as u64)
                    .len(layout.optional_len)
                    .map(&file)
                    .ok()?
            }))
        };
        let mut verifier = Sha256::new();
        verifier.update(&head[..48]);
        verifier.update(&primary[HEADER..]);
        if let Some(bytes) = &optional {
            verifier.update(&bytes[..]);
        }
        if verifier.finalize()[..] != head[48..80] {
            return None;
        }
        let mapped_overhead = layout.overhead();
        let mapped_padding = layout.optional_len - layout.edges.len() - layout.groups.len();
        let (edges, packed) = match optional {
            Some(bytes) => (
                Column::mapped(&bytes, layout.edges)?,
                Column::mapped(&bytes, layout.groups)?,
            ),
            None => (Vec::new().into(), Vec::new().into()),
        };
        let [nodes, planes, axis, leaves, refs, nodes_2d, surfaces] = layout.primary;
        Some(Bsp {
            addr,
            header,
            origin: super::Origin::Guest,
            hash,
            fingerprint: consts.fingerprint(hash),
            mapped_overhead,
            nodes: Column::mapped(&primary, nodes)?,
            planes: Column::mapped(&primary, planes)?,
            axis: Column::mapped(&primary, axis)?,
            leaves: Column::mapped(&primary, leaves)?,
            refs: Column::mapped(&primary, refs)?,
            nodes_2d: Column::mapped(&primary, nodes_2d)?,
            surfaces: Column::mapped(&primary, surfaces)?,
            projection: consts.projection.map(super::projection_axes),
            ring: RwLock::new(Some(ring::Rings {
                edges,
                packed,
                complete: true,
                mapped_padding,
            })),
        })
    }

    pub(super) fn publish(&self, bsp: &Bsp, ring_limit: u64) -> io::Result<()> {
        let held = bsp.ring.read().unwrap_or_else(|err| err.into_inner());
        let rings = held
            .as_ref()
            .filter(|r| r.complete)
            .ok_or_else(|| io::Error::other("partial ring cache"))?;
        let edges = u32::try_from(rings.edges.len()).map_err(io::Error::other)?;
        let groups = u32::try_from(rings.packed.len()).map_err(io::Error::other)?;
        let layout = Layout::new(&bsp.header, edges, groups)
            .ok_or_else(|| io::Error::other("column size"))?;
        if !layout.fits(ring_limit) {
            return Err(io::Error::other("mapped columns exceed budget"));
        }
        let mut bytes = vec![0; layout.primary_len + layout.optional_len];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..40].copy_from_slice(&self.digest);
        bytes[40..44].copy_from_slice(&edges.to_le_bytes());
        bytes[44..48].copy_from_slice(&groups.to_le_bytes());
        for (range, src) in layout.primary.into_iter().zip(Primary::of(bsp).bytes()) {
            bytes[range].copy_from_slice(src);
        }
        let optional = &mut bytes[layout.primary_len..];
        optional[layout.edges].copy_from_slice(bytemuck::cast_slice(&rings.edges));
        optional[layout.groups].copy_from_slice(bytemuck::cast_slice(&rings.packed));
        let mut checksum = Sha256::new();
        checksum.update(&bytes[..48]);
        checksum.update(&bytes[HEADER..]);
        bytes[48..80].copy_from_slice(&checksum.finalize());
        drop(held);
        atomic_write(&self.path, &bytes)
    }
}

#[cfg(all(test, target_endian = "little"))]
mod tests {
    use super::*;
    use crate::synth::{self, Builder, CONSTS, Image, Rng};
    use std::fs;

    fn fixture(at: u32, b: &Builder) -> Image {
        let mut image = Image::new(at, b.size() as usize);
        b.write(at, |addr, bytes| image.put(addr, bytes));
        image
    }

    fn read(image: &Image, dir: Option<&Path>, room: u64) -> Bsp {
        let at = image.base;
        Bsp::decode_cached(
            image,
            at,
            Bsp::read_header(image, at).unwrap(),
            &CONSTS,
            room,
            dir,
        )
        .unwrap()
    }

    #[test]
    fn mapped_columns_rebind_guest_addresses_and_repair_damaged_files() {
        let scratch = crate::store::TestDir::new();
        let dir = scratch.path();
        let mut rng = Rng(0x53e27d591);
        let mut b = synth::random(&mut rng, 4);
        b.planes.resize(4096, [1.0, 2.0, 3.0, 4.0]); // enough data to share
        let first = fixture(0x1000, &b);
        let moved = fixture(0x1_0000, &b);
        let room = crate::world::MAP_BUDGET;
        let lazy = read(&moved, None, room);
        let original = read(&first, Some(dir), room);
        let shared = read(&moved, Some(dir), room);
        assert!(original.nodes.is_mapped());
        assert!(shared.nodes.is_mapped());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
        assert_ne!(original.plane_addr(0), shared.plane_addr(0));
        assert_ne!(original.source_hash(), shared.source_hash());
        assert_eq!(shared.plane_addr(0), lazy.plane_addr(0));
        assert_eq!(&*shared.nodes, &*lazy.nodes);
        assert_eq!(&*shared.planes, &*lazy.planes);
        assert_eq!(&*shared.axis, &*lazy.axis);
        assert_eq!(&*shared.leaves, &*lazy.leaves);
        assert_eq!(&*shared.refs, &*lazy.refs);
        assert_eq!(&*shared.nodes_2d, &*lazy.nodes_2d);
        assert_eq!(&*shared.surfaces, &*lazy.surfaces);
        for index in 0..shared.surfaces.len() as u32 {
            assert_eq!(
                shared.read_surface_ring(&moved, index),
                lazy.read_surface_ring(&moved, index)
            );
        }
        for _ in 0..64 {
            let point = std::array::from_fn(|_| rng.eighths(16).to_bits());
            assert_eq!(shared.point_to_leaf(0, point), lazy.point_to_leaf(0, point));
        }
        assert!(read(&moved, Some(dir), 0).scalar_rings());
        let first_plane = original.planes[0];
        drop(original);
        drop(shared);
        let path = fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
        let valid = fs::read(&path).unwrap();
        for damage in [0, 8, 40, 48, HEADER, valid.len() - 1] {
            let mut bad = valid.clone();
            bad[damage] ^= 0x80;
            atomic_write(&path, &bad).unwrap();
            let fresh = read(&moved, Some(dir), room);
            assert_eq!(fs::read(&path).unwrap(), valid, "repaired byte {damage}");
            assert_eq!(&*fresh.surfaces, &*lazy.surfaces);
        }
        atomic_write(&path, &valid[..12]).unwrap();
        assert_eq!(&*read(&moved, Some(dir), room).planes, &*lazy.planes);
        assert_eq!(fs::read(&path).unwrap(), valid);
        b.planes[0][3] = 713.0;
        let edited = fixture(first.base, &b);
        let changed = read(&edited, Some(dir), room);
        assert_ne!(changed.planes[0], first_plane);
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
    }
}
