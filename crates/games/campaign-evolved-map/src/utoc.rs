//! The `.utoc` table of contents: header, chunk table, compressed blocks,
//! method names, directory index and per-chunk hashes.
//!
//! The layout is the UE5 IoStore toc, version 8 (`ReplaceIoChunkHashWithIoHash`):
//!
//! ```text
//! 0x00  magic "-==--==--==--==-"
//! 0x10  version 8, header size 144
//! 0x18  chunk count N, block count B
//! 0x20  block entry size 12
//! 0x24  method name count M, name length 32, block size 0x10000
//! 0x30  directory index size, partition count (1)
//! 0x38  container id, key guid, flags, seed count S, partition size
//! then  chunk ids N x 12        [id u64 LE][index u16][pad u8][type u8]
//!       offset/length N x 10    [offset BE5][length BE5] into the block domain
//!       perfect-hash seeds S x i32
//!       blocks B x 12            [offset LE5][csize LE3][usize LE3][method u8]
//!       method names M x 32      zero-padded ASCII ("Oodle")
//!       directory index (when indexed)
//!       chunk hashes N x 24      [SHA-1][flags u8][pad 3]
//! ```
//!
//! Block *k* holds uncompressed `[k * 0x10000, k * 0x10000 + usize)`, and a
//! chunk's blocks start at `offset / 0x10000` and run until its length is
//! covered; the domain is sparse. The seeds exist for the runtime's perfect
//! hash over package ids and are not needed once the directory index is read.

use crate::Error;
use crate::Package;
use crate::directory::read_directory;

/// The toc magic, `-==--==--==--==-`.
pub const MAGIC: [u8; 16] = [
    0x2D, 0x3D, 0x3D, 0x2D, 0x2D, 0x3D, 0x3D, 0x2D, 0x2D, 0x3D, 0x3D, 0x2D, 0x2D, 0x3D, 0x3D,
    0x2D,
];

/// The chunk types Campaign Evolved stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkKind {
    /// An export bundle: a package's serialized exports.
    ExportBundle,
    /// A bulk-data tail (`uexp`'s `ubulk`).
    Bulk,
    /// Optional content loaded on demand.
    Optional,
    /// The container header chunk (`nCoI`).
    ContainerHeader,
    /// The global container's loader chunk.
    LoaderGlobal,
    /// Any other chunk type; the bytes read the same.
    Other(u8),
}

impl ChunkKind {
    fn from_byte(b: u8) -> ChunkKind {
        match b {
            1 => ChunkKind::ExportBundle,
            2 => ChunkKind::Bulk,
            3 => ChunkKind::Optional,
            5 => ChunkKind::LoaderGlobal,
            6 => ChunkKind::ContainerHeader,
            other => ChunkKind::Other(other),
        }
    }
}

/// A chunk the toc lists: its 12-byte id and its place in the block-indexed
/// uncompressed domain.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// The chunk's first 8 id bytes, little-endian (the package id for
    /// export bundles).
    pub id: u64,
    /// The chunk index within its package (always 0 here).
    pub index: u16,
    /// What the chunk holds.
    pub kind: ChunkKind,
    /// The chunk's offset in the block-indexed uncompressed domain.
    pub offset: u64,
    /// The chunk's decompressed length.
    pub length: u64,
}

/// One compressed block of the `.ucas`: a run of stored or `Oodle` bytes.
#[derive(Debug, Clone)]
pub struct Block {
    /// The block's offset in the `.ucas` file.
    pub offset: u64,
    /// The stored size.
    pub csize: u64,
    /// The decompressed size.
    pub usize_: u64,
    /// The compression method: 0 stored, `n` the toc's method name `n - 1`.
    pub method: u32,
}

/// The fixed header every `.utoc` starts with.
#[derive(Debug)]
pub struct ContainerHeader {
    /// The toc format version; 8 for Campaign Evolved.
    pub version: u32,
    /// The number of chunks, blocks and method names.
    pub chunk_count: u32,
    /// The number of compressed blocks.
    pub block_count: u32,
    /// The compression method names, in method-index order (index 0 is
    /// stored, name `i` is method `i + 1`).
    pub method_names: Vec<String>,
    /// The uncompressed block size (0x10000).
    pub block_size: u64,
    /// The container flags: bit 0 compressed, bit 3 indexed.
    pub flags: u8,
    /// The container id, or [`None`] for the global container.
    pub container_id_checked: Option<u64>,
    /// The number of perfect-hash seeds that follow the offset table.
    pub seed_count: u32,
}

/// A parsed `.utoc`.
#[derive(Debug)]
pub struct Toc {
    /// The fixed header.
    pub header: ContainerHeader,
    /// The chunks, in toc order; the directory index's user data points here.
    pub chunks: Vec<Chunk>,
    /// The compressed blocks; block `k` covers uncompressed
    /// `[k * 0x10000, k * 0x10000 + usize)`.
    pub blocks: Vec<Block>,
    /// The directory index's mount point (empty when not indexed).
    pub mount_point: String,
    /// The files the directory index lists.
    pub packages: Vec<crate::Package>,
}

impl Toc {
    /// Whether the container's blocks name a compression method.
    pub fn compressed(&self) -> bool {
        self.header.flags & 1 != 0
    }

    /// Reads and validates a toc from its bytes.
    pub fn read(bytes: &[u8]) -> Result<Toc, Error> {
        if bytes.len() < 0x90 {
            return Err(Error::Truncated("toc shorter than its header"));
        }
        if bytes[0..16] != MAGIC {
            return Err(Error::Format("not a utoc: bad magic"));
        }
        let u32at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        let version = u32at(0x10);
        if version != 8 {
            return Err(Error::Format("unsupported utoc version"));
        }
        if u32at(0x14) != 0x90 {
            return Err(Error::Format("unsupported utoc header size"));
        }
        let chunk_count = u32at(0x18);
        let block_count = u32at(0x1c);
        if u32at(0x20) != 12 {
            return Err(Error::Format("unsupported block entry size"));
        }
        let method_count = u32at(0x24) as usize;
        let name_length = u32at(0x28) as usize;
        let block_size = u64::from(u32at(0x2c));
        let dir_size = u32at(0x30) as usize;
        let partition_count = u32at(0x34);
        if partition_count != 1 {
            return Err(Error::Format("partitioned containers are not supported"));
        }
        let container_id = u64::from_le_bytes(bytes[0x38..0x40].try_into().unwrap());
        let flags = bytes[0x50];
        let seed_count = u32at(0x54);
        if block_size != 0x10000 {
            return Err(Error::Format("unsupported block size"));
        }

        // The tables, in order, after the header.
        let mut p = 0x90usize;
        let need = |p: &mut usize, n: usize, what: &'static str| -> Result<(), Error> {
            if p.checked_add(n).map_or(true, |end| end > bytes.len()) {
                return Err(Error::Truncated(what));
            }
            Ok(())
        };

        need(&mut p, chunk_count as usize * 12, "chunk ids")?;
        let mut chunks = Vec::with_capacity(chunk_count as usize);
        for i in 0..chunk_count as usize {
            let e = &bytes[p + i * 12..p + i * 12 + 12];
            chunks.push(Chunk {
                id: u64::from_le_bytes(e[0..8].try_into().unwrap()),
                index: u16::from_le_bytes(e[8..10].try_into().unwrap()),
                kind: ChunkKind::from_byte(e[11]),
                offset: 0,
                length: 0,
            });
        }
        p += chunk_count as usize * 12;

        // Offset and length: two big-endian 5-byte fields per chunk.
        need(&mut p, chunk_count as usize * 10, "chunk offsets")?;
        for (i, chunk) in chunks.iter_mut().enumerate() {
            let e = &bytes[p + i * 10..p + i * 10 + 10];
            chunk.offset = be5(&e[0..5]);
            chunk.length = be5(&e[5..10]);
            if chunk.offset % block_size != 0 {
                return Err(Error::Format("chunk offset is not block aligned"));
            }
        }
        p += chunk_count as usize * 10;

        // Perfect-hash seeds: skipped; the directory index replaces them.
        need(&mut p, seed_count as usize * 4, "perfect-hash seeds")?;
        p += seed_count as usize * 4;

        need(&mut p, block_count as usize * 12, "compressed blocks")?;
        let mut blocks = Vec::with_capacity(block_count as usize);
        for i in 0..block_count as usize {
            let e = &bytes[p + i * 12..p + i * 12 + 12];
            blocks.push(Block {
                offset: le5(&e[0..5]),
                csize: le3(&e[5..8]),
                usize_: le3(&e[8..11]),
                method: u32::from(e[11]),
            });
        }
        p += block_count as usize * 12;

        need(&mut p, method_count * name_length, "method names")?;
        let mut method_names = Vec::with_capacity(method_count);
        for i in 0..method_count {
            let e = &bytes[p + i * name_length..p + (i + 1) * name_length];
            let end = e.iter().position(|&b| b == 0).unwrap_or(e.len());
            method_names.push(String::from_utf8_lossy(&e[..end]).into_owned());
        }
        p += method_count * name_length;

        // The directory index, when the container is indexed; a container
        // may set the flag and still carry none (the shared pool,
        // `pakchunk0`).
        let (mount_point, packages) = if flags & 8 != 0 && dir_size > 0 {
            need(&mut p, dir_size, "directory index")?;
            let dir = read_directory(&bytes[p..p + dir_size])?;
            p += dir_size;
            dir
        } else {
            (String::new(), Vec::new())
        };
        let packages = packages
            .into_iter()
            .map(|(name, chunk)| Package {
                name,
                chunk,
                size: chunks[chunk as usize].length,
            })
            .collect();

        // What follows (per-chunk hashes) is not read; the accounting check
        // makes sure nothing in between was misread.
        let hash_bytes = bytes.len() - p;
        if hash_bytes != chunk_count as usize * 24 {
            return Err(Error::Format(
                "toc tables do not add up to the file size",
            ));
        }

        for name in &method_names {
            if name != "Oodle" {
                return Err(Error::UnsupportedMethod(0));
            }
        }

        Ok(Toc {
            header: ContainerHeader {
                version,
                chunk_count,
                block_count,
                method_names,
                block_size,
                flags,
                container_id_checked: (container_id != u64::MAX).then_some(container_id),
                seed_count,
            },
            chunks,
            blocks,
            mount_point,
            packages,
        })
    }
}

fn be5(b: &[u8]) -> u64 {
    (u64::from(b[0]) << 32) | (u64::from(b[1]) << 24) | (u64::from(b[2]) << 16)
        | (u64::from(b[3]) << 8)
        | u64::from(b[4])
}

fn le5(b: &[u8]) -> u64 {
    u64::from(b[0]) | (u64::from(b[1]) << 8) | (u64::from(b[2]) << 16)
        | (u64::from(b[3]) << 24)
        | (u64::from(b[4]) << 32)
}

fn le3(b: &[u8]) -> u64 {
    u64::from(b[0]) | (u64::from(b[1]) << 8) | (u64::from(b[2]) << 16)
}
