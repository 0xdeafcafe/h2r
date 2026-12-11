//! The zstd frame a `.h2lm` bundle and a `.h2lb` live bounce are written in
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "On disk"): the
//! format's own bytes, compressed whole. A reader takes a file in a frame
//! or bare, by its first four bytes, so a file written bare still reads.
use std::io::{self, Read};

/// The first four bytes of a zstd frame.
pub const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
/// zstd's level: `.h2lm` shrinks 2.5 to 5 times and `.h2lb` about 1.6, at
/// well under a second a BSP.
const LEVEL: i32 = 3;

/// `raw` in a zstd frame.
pub fn pack(raw: &[u8]) -> io::Result<Vec<u8>> {
    zstd::bulk::compress(raw, LEVEL)
}

/// The format's bytes of a file: `file` unpacked if it is a zstd frame, else
/// `file` as it is.
pub fn unpack(file: Vec<u8>) -> io::Result<Vec<u8>> {
    if file.starts_with(&ZSTD_MAGIC) {
        zstd::stream::decode_all(file.as_slice())
    } else {
        Ok(file)
    }
}

/// A reader of the format's bytes over `inner`, which may be a zstd frame or
/// bare: for reading a file's head without the whole of it.
pub fn reader<R: Read + 'static>(mut inner: R) -> io::Result<Box<dyn Read>> {
    let mut head = Vec::with_capacity(ZSTD_MAGIC.len());
    (&mut inner).take(ZSTD_MAGIC.len() as u64).read_to_end(&mut head)?;
    let packed = head == ZSTD_MAGIC;
    let whole = io::Cursor::new(head).chain(inner);
    Ok(if packed { Box::new(zstd::stream::read::Decoder::new(whole)?) } else { Box::new(whole) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_file_unpacks_and_a_bare_one_reads_as_it_is() {
        let raw: Vec<u8> = (0..100_000u32).flat_map(|i| (i % 251).to_le_bytes()).collect();
        let packed = pack(&raw).unwrap();
        assert!(packed.starts_with(&ZSTD_MAGIC));
        assert!(packed.len() * 4 < raw.len(), "{} of {}", packed.len(), raw.len());
        assert_eq!(unpack(packed.clone()).unwrap(), raw);
        assert_eq!(unpack(raw.clone()).unwrap(), raw);

        let mut head = [0u8; 16];
        reader(io::Cursor::new(packed)).unwrap().read_exact(&mut head).unwrap();
        assert_eq!(head, raw[..16]);
        reader(io::Cursor::new(raw.clone())).unwrap().read_exact(&mut head).unwrap();
        assert_eq!(head, raw[..16]);
        let mut all = Vec::new();
        reader(io::Cursor::new(b"ab".to_vec())).unwrap().read_to_end(&mut all).unwrap();
        assert_eq!(all, b"ab");
    }
}
