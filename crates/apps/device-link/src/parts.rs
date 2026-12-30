//! A file as blocks of a fixed size, each known by its hash. Two versions of
//! a map differ in a few of them, so only those go over, and a copy that
//! stopped goes on with the ones it lacks.

use std::io::{self, Read};

use content_hash::Hasher;
/// The SHA-256 of a block, or of a file's blocks ([`of_blocks`]).
pub use content_hash::Sha256 as Id;

/// Small enough that a changed tag sends little, large enough that a disc's
/// file is named in a few thousand of them.
pub const BLOCK: u64 = 1 << 20;

/// Set in the length that is sent before a block whose bytes are packed.
pub const PACKED: u32 = 1 << 31;

/// How hard a block is packed: quicker than any network it goes over.
const LEVEL: i32 = 3;

/// `bytes` packed, unless that saves nothing: a film is packed already.
pub fn pack(bytes: &[u8]) -> Option<Vec<u8>> {
    let packed = zstd::bulk::compress(bytes, LEVEL).ok()?;
    (packed.len() < bytes.len()).then_some(packed)
}

/// The block that `bytes` were packed from.
pub fn unpack(bytes: &[u8]) -> io::Result<Vec<u8>> {
    zstd::bulk::decompress(bytes, BLOCK as usize)
}

/// A file's id: its size and its blocks' hashes, hashed. It is known without
/// reading the file again once the blocks are.
pub fn of_blocks(size: u64, blocks: &[Id]) -> Id {
    let mut hash = Hasher::default();
    hash.update(b"h2 blocks 1\0");
    hash.update(&size.to_le_bytes());
    for block in blocks {
        hash.update(&block.0);
    }
    hash.finish()
}

pub fn count(size: u64) -> u64 {
    size.div_ceil(BLOCK)
}

/// The length of block `n` of a file of `size` bytes.
pub fn len(size: u64, n: u64) -> u64 {
    size.saturating_sub(n * BLOCK).min(BLOCK)
}

/// The blocks of what `from` gives, and how much that was. `told` hears how
/// much of it was read, and ends it by answering false.
pub fn cut(mut from: impl Read, mut told: impl FnMut(u64) -> bool) -> io::Result<(u64, Vec<Id>)> {
    let mut block = vec![0; BLOCK as usize];
    let (mut size, mut blocks) = (0, Vec::new());
    loop {
        let mut filled = 0;
        while filled < block.len() {
            match from.read(&mut block[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if filled == 0 {
            return Ok((size, blocks));
        }
        blocks.push(Id::of(&block[..filled]));
        size += filled as u64;
        if !told(size) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_its_blocks_and_the_last_is_short() {
        let bytes: Vec<u8> = (0..BLOCK as usize * 2 + 5).map(|i| (i / 7) as u8).collect();
        let mut told = Vec::new();
        let (size, blocks) = cut(&bytes[..], |n| {
            told.push(n);
            true
        })
        .unwrap();
        assert_eq!(
            (size, blocks.len() as u64),
            (bytes.len() as u64, count(size))
        );
        assert_eq!(told, [BLOCK, BLOCK * 2, size]);
        assert_eq!((len(size, 0), len(size, 2), len(size, 3)), (BLOCK, 5, 0));
        assert_eq!(blocks[2], Id::of(&bytes[BLOCK as usize * 2..]));
        assert_eq!(count(0), 0);
        assert!(cut(&bytes[..], |_| false).is_err(), "it can be stopped");
    }

    #[test]
    fn a_block_is_packed_only_where_that_is_smaller() {
        let tags: Vec<u8> = (0..BLOCK as usize).map(|i| (i / 900) as u8).collect();
        let packed = pack(&tags).expect("tags repeat themselves");
        assert!(packed.len() < tags.len() / 10);
        assert_eq!(unpack(&packed).unwrap(), tags);
        let mut film = Vec::new();
        while film.len() < BLOCK as usize {
            let more = Id::of(&film.len().to_le_bytes());
            film.extend_from_slice(&more.0);
        }
        assert_eq!(pack(&film), None);
        assert!(unpack(&film).is_err());
        let long = zstd::bulk::compress(&vec![0; BLOCK as usize + 1], LEVEL).unwrap();
        assert!(unpack(&long).is_err(), "no block is longer");
    }

    #[test]
    fn one_byte_changes_its_block_and_the_file() {
        let mut bytes = vec![1; BLOCK as usize * 3];
        let (size, before) = cut(&bytes[..], |_| true).unwrap();
        bytes[BLOCK as usize + 9] = 2;
        let (_, after) = cut(&bytes[..], |_| true).unwrap();
        let changed: Vec<_> = (0..3).filter(|i| before[*i] != after[*i]).collect();
        assert_eq!(changed, [1]);
        assert_ne!(of_blocks(size, &before), of_blocks(size, &after));
        assert_ne!(
            of_blocks(size, &before),
            of_blocks(size - 1, &before),
            "the size counts"
        );
    }

    #[test]
    fn an_id_is_read_as_it_is_written() {
        let id = Id::of(b"a block");
        let text = serde_json::to_string(&id).unwrap();
        assert_eq!(text.len(), 66);
        assert_eq!(serde_json::from_str::<Id>(&text).unwrap(), id);
        assert!(serde_json::from_str::<Id>("\"12\"").is_err());
    }
}
