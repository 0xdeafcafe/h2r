//! The `.ucas` chunk store: reads a chunk's blocks and decompresses them.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::Error;
use crate::utoc::Toc;

/// An opened `.ucas` file. Reads are by block; the file handle stays open
/// for the container's life.
#[derive(Debug)]
pub struct Ucas {
    file: File,
    len: u64,
    compressed: bool,
}

impl Ucas {
    /// Opens the `.ucas` next to a `.utoc`.
    pub fn open(path: &Path, compressed: bool) -> Result<Ucas, Error> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Ucas { file, len, compressed })
    }

    /// The file's length.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the backing file contains no bytes.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Reads a chunk decompressed: walks the blocks that cover the chunk's
    /// range in the block-indexed uncompressed domain.
    pub fn read_chunk(&mut self, toc: &Toc, index: usize) -> Result<Vec<u8>, Error> {
        let Some(chunk) = toc.chunks.get(index) else {
            return Err(Error::Format("chunk index out of range"));
        };
        let block_size = toc.header.block_size;
        let start = chunk.offset;
        let end = chunk.offset + chunk.length;
        let mut out = Vec::with_capacity(chunk.length as usize);
        let mut block_i = (start / block_size) as usize;
        let mut pos = start;
        while pos < end {
            let Some(block) = toc.blocks.get(block_i) else {
                return Err(Error::Format("chunk runs past the block list"));
            };
            let block_start = block_i as u64 * block_size;
            let block_end = block_start + block.usize_;
            // The overlap of what the chunk still wants and what this block
            // holds.
            let from = pos.max(block_start);
            let to = end.min(block_end);
            if from < to {
                let buf = self.read_block(toc, block_i)?;
                let skip = (from - block_start) as usize;
                let take = (to - from) as usize;
                if skip + take > buf.len() {
                    return Err(Error::Format("block shorter than its recorded size"));
                }
                out.extend_from_slice(&buf[skip..skip + take]);
                pos = to;
            } else if block_end <= pos {
                // An empty or already-passed block; advance the slot.
                if block.usize_ == 0 {
                    block_i += 1;
                    continue;
                }
                return Err(Error::Format("block does not cover its slot"));
            }
            block_i += 1;
        }
        if out.len() as u64 != chunk.length {
            return Err(Error::Format("chunk decoded to the wrong size"));
        }
        Ok(out)
    }

    /// Reads at most the first `limit` decompressed bytes of a chunk.
    pub fn read_chunk_prefix(&mut self, toc: &Toc, index: usize, limit: usize) -> Result<Vec<u8>, Error> {
        let Some(chunk) = toc.chunks.get(index) else { return Err(Error::Format("chunk index out of range")); };
        let wanted = chunk.length.min(limit as u64);
        let end = chunk.offset + wanted;
        let block_size = toc.header.block_size;
        let mut out = Vec::with_capacity(wanted as usize);
        let mut block_i = (chunk.offset / block_size) as usize;
        let mut pos = chunk.offset;
        while pos < end {
            let Some(block) = toc.blocks.get(block_i) else { return Err(Error::Format("chunk runs past the block list")); };
            let block_start = block_i as u64 * block_size;
            let block_end = block_start + block.usize_;
            let from = pos.max(block_start);
            let to = end.min(block_end);
            if from < to {
                let bytes = self.read_block(toc, block_i)?;
                let skip = (from - block_start) as usize;
                let take = (to - from) as usize;
                if skip + take > bytes.len() { return Err(Error::Format("block shorter than its recorded size")); }
                out.extend_from_slice(&bytes[skip..skip + take]);
                pos = to;
            } else if block_end <= pos {
                if block.usize_ == 0 { block_i += 1; continue; }
                return Err(Error::Format("block does not cover its slot"));
            }
            block_i += 1;
        }
        if out.len() as u64 != wanted { return Err(Error::Format("chunk prefix decoded to the wrong size")); }
        Ok(out)
    }

    /// Reads one block's bytes decompressed.
    fn read_block(&mut self, toc: &Toc, index: usize) -> Result<Vec<u8>, Error> {
        use std::io::Seek;
        let block = &toc.blocks[index];
        let end = block.offset + block.csize;
        if end > self.len {
            return Err(Error::Truncated("block runs past the ucas file"));
        }
        let mut buf = vec![0u8; block.csize as usize];
        self.file
            .seek(std::io::SeekFrom::Start(block.offset))
            .map_err(Error::Io)?;
        self.file.read_exact(&mut buf)?;
        if block.method == 0 {
            if block.csize != block.usize_ {
                return Err(Error::Format("stored block sizes disagree"));
            }
            return Ok(buf);
        }
        if !self.compressed {
            return Err(Error::Format("compressed block in an uncompressed container"));
        }
        decode_oodle(&buf, block.usize_ as usize).map_err(|e| Error::Decode(e.to_string()))
    }
}

/// Decodes one `Oodle` block: a Kraken-family stream whose decompressed size
/// the block entry records.
pub fn decode_oodle(src: &[u8], size: usize) -> Result<Vec<u8>, lztans::Error> {
    let mut out = vec![0u8; size];
    lztans::decode(src, &mut out)?;
    Ok(out)
}
