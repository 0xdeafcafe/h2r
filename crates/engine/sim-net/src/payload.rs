//! The compressed payloads the game sends and downloads: the saved game a
//! joining player receives, match statistics, the message of the day and
//! the matchmaking hoppers.
//!
//! A payload is the unpacked size, big-endian, then a zlib stream. Retail:
//! `0x1995a0` packs and `0x199740` unpacks.

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

/// Bytes of the size in front of the stream.
const SIZE: usize = 4;

/// Why a payload does not unpack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnpackError {
    /// Shorter than its size field.
    NoSize,
    /// The stream is damaged or stops early.
    Damaged,
    /// The stream holds more than the size it gives.
    TooLong,
}

/// A packed payload.
#[derive(Clone, Copy, Debug)]
pub struct Payload<'a>(&'a [u8]);

impl<'a> Payload<'a> {
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// Packs `data` at zlib `level` (0 to 9), or `None` when the result does not fit `capacity`.
    pub fn pack(data: &[u8], level: u32, capacity: usize) -> Option<Vec<u8>> {
        let size = u32::try_from(data.len()).ok()?;
        // A stream never needs more than this, so a large capacity costs nothing.
        let most = data.len() + data.len() / 1000 + 64;
        let mut packed = size.to_be_bytes().to_vec();
        packed.reserve_exact(capacity.checked_sub(SIZE)?.min(most));
        let status = Compress::new(Compression::new(level.min(9)), true)
            .compress_vec(data, &mut packed, FlushCompress::Finish)
            .ok()?;
        (status == Status::StreamEnd && packed.len() <= capacity).then_some(packed)
    }

    /// The unpacked size the payload gives.
    pub fn unpacked_size(&self) -> Option<u32> {
        self.0.first_chunk::<SIZE>().map(|size| u32::from_be_bytes(*size))
    }

    /// The data. Memory grows with what the stream holds, not with the size it claims.
    pub fn unpack(&self) -> Result<Vec<u8>, UnpackError> {
        const STEP: usize = 64 * 1024;
        let limit = self.unpacked_size().ok_or(UnpackError::NoSize)? as usize;
        let mut stream = Decompress::new(true);
        let mut data = Vec::new();
        loop {
            // One byte of room past the limit shows a stream that is too long.
            data.reserve(STEP.min(limit + 1 - data.len()));
            let (read, had) = (stream.total_in(), data.len());
            let rest = &self.0[SIZE + read as usize..];
            let status = stream
                .decompress_vec(rest, &mut data, FlushDecompress::None)
                .map_err(|_| UnpackError::Damaged)?;
            if data.len() > limit {
                return Err(UnpackError::TooLong);
            }
            if status == Status::StreamEnd {
                return Ok(data);
            }
            if stream.total_in() == read && data.len() == had {
                return Err(UnpackError::Damaged);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        (0..200_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8 & 0x3f).collect()
    }

    #[test]
    fn a_payload_unpacks_to_what_was_packed() {
        for data in [Vec::new(), b"halo".to_vec(), sample()] {
            let packed = Payload::pack(&data, 9, 1 << 20).unwrap();
            assert_eq!(Payload::new(&packed).unpacked_size(), Some(data.len() as u32));
            assert_eq!(Payload::new(&packed).unpack().unwrap(), data);
        }
    }

    #[test]
    fn a_payload_past_its_capacity_is_refused() {
        let packed = Payload::pack(&sample(), 9, 1 << 20).unwrap();
        assert!(Payload::pack(&sample(), 9, packed.len()).is_some());
        assert!(Payload::pack(&sample(), 9, packed.len() - 1).is_none());
        assert!(Payload::pack(&[], 9, 3).is_none());
    }

    #[test]
    fn a_bad_payload_is_named() {
        let mut packed = Payload::pack(&sample(), 9, 1 << 20).unwrap();
        assert_eq!(Payload::new(&packed[..3]).unpack(), Err(UnpackError::NoSize));
        assert_eq!(Payload::new(&packed[..packed.len() / 2]).unpack(), Err(UnpackError::Damaged));
        packed[..SIZE].copy_from_slice(&10u32.to_be_bytes());
        assert_eq!(Payload::new(&packed).unpack(), Err(UnpackError::TooLong));
    }
}
