//! MCC's whole-file compression: the header is stored as it is, the rest
//! in chunks of [`CHUNK`] bytes, each a zlib stream or stored raw, with a
//! table of (size, file offset) after the last chunk.
use crate::header::{FLAG_COMPRESSED, MCC, word};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use map::{Error, Result};

/// Bytes of the uncompressed image a chunk holds.
pub const CHUNK: usize = 0x4_0000;
const CHUNK_SIZE_AT: usize = 0x308;
const DATA_AT: usize = 0x30c;
const TABLE_AT: usize = 0x310;
const COUNT_AT: usize = 0x314;
const FLAGS_AT: usize = 0x1c;
const ALIGN: usize = 0x80;
/// An image larger than this is refused (the raw offsets are 30 bits).
const MAX_IMAGE: usize = 1 << 30;

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Inflate a compressed MCC file into its image: the header with the
/// compressed flag cleared, then every chunk. The image's length must be
/// the header's file size.
pub fn decompress(file: &[u8]) -> Result<Vec<u8>> {
    let header = MCC.size;
    if file.len() < header {
        return Err(Error::Invalid("header length"));
    }
    let size = word(file, MCC.file_size) as usize;
    let chunk = word(file, CHUNK_SIZE_AT) as usize;
    let (table, count) = (word(file, TABLE_AT) as usize, word(file, COUNT_AT) as usize);
    if size < header || size > MAX_IMAGE || chunk == 0 || chunk > MAX_IMAGE {
        return Err(Error::Invalid("compressed image size"));
    }
    let table_end = count.checked_mul(8).and_then(|n| n.checked_add(table));
    if table_end.is_none_or(|end| end > file.len()) || count > (size - header).div_ceil(chunk) {
        return Err(Error::Invalid("compression chunk table"));
    }
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&file[..header]);
    let flags = u16::from_le_bytes([out[FLAGS_AT], out[FLAGS_AT + 1]]) & !FLAG_COMPRESSED;
    out[FLAGS_AT..FLAGS_AT + 2].copy_from_slice(&flags.to_le_bytes());
    for i in 0..count {
        let stored = word(file, table + 8 * i) as i32;
        let at = word(file, table + 8 * i + 4) as usize;
        let len = stored.unsigned_abs() as usize;
        let bytes = at
            .checked_add(len)
            .and_then(|end| file.get(at..end))
            .ok_or(Error::Invalid("compression chunk range"))?;
        let room = chunk.min(size - out.len().min(size));
        if stored < 0 {
            if len > room {
                return Err(Error::Invalid("compression chunk length"));
            }
            out.extend_from_slice(bytes);
            continue;
        }
        // A zlib stream; some files end theirs without the checksum, so
        // the deflate data is read alone and the trailer left unread.
        let deflate = bytes.get(2..).ok_or(Error::Invalid("compression chunk header"))?;
        let start = out.len();
        out.resize(start + room, 0);
        let mut z = Decompress::new(false);
        let status = z
            .decompress(deflate, &mut out[start..], FlushDecompress::Finish)
            .map_err(|_| Error::Invalid("compression chunk data"))?;
        let made = z.total_out() as usize;
        if status != Status::StreamEnd && made != room {
            return Err(Error::Invalid("compression chunk ends early"));
        }
        out.truncate(start + made);
    }
    if out.len() != size {
        return Err(Error::Invalid("decompressed length is not the header's file size"));
    }
    Ok(out)
}

/// Store an uncompressed MCC image compressed. A chunk that does not
/// shrink is stored raw. The streams are valid zlib, not the retail
/// tool's bytes.
pub fn compress(image: &[u8]) -> Result<Vec<u8>> {
    let header = MCC.size;
    if image.len() < header || image.len() > MAX_IMAGE || word(image, MCC.file_size) as usize != image.len() {
        return Err(Error::Invalid("image length is not the header's file size"));
    }
    let mut out = image[..header].to_vec();
    let mut table = Vec::new();
    let mut scratch = vec![0u8; CHUNK + 0x400];
    for chunk in image[header..].chunks(CHUNK) {
        let mut z = Compress::new(Compression::best(), true);
        let status = z
            .compress(chunk, &mut scratch, FlushCompress::Finish)
            .map_err(|_| Error::Invalid("compression failed"))?;
        let packed = z.total_out() as usize;
        let at = out.len() as u32;
        if status == Status::StreamEnd && packed < chunk.len() {
            out.extend_from_slice(&scratch[..packed]);
            table.extend_from_slice(&(packed as i32).to_le_bytes());
        } else {
            out.extend_from_slice(chunk);
            table.extend_from_slice(&(-(chunk.len() as i32)).to_le_bytes());
        }
        table.extend_from_slice(&at.to_le_bytes());
        out.resize(out.len().next_multiple_of(ALIGN), 0);
    }
    let table_at = out.len() as u32;
    let count = (table.len() / 8) as u32;
    out.extend_from_slice(&table);
    out.resize(out.len().next_multiple_of(ALIGN), 0);
    let flags = u16::from_le_bytes([out[FLAGS_AT], out[FLAGS_AT + 1]]) | FLAG_COMPRESSED;
    out[FLAGS_AT..FLAGS_AT + 2].copy_from_slice(&flags.to_le_bytes());
    put(&mut out, CHUNK_SIZE_AT, CHUNK as u32);
    put(&mut out, DATA_AT, header as u32);
    put(&mut out, TABLE_AT, table_at);
    put(&mut out, COUNT_AT, count);
    Ok(out)
}
