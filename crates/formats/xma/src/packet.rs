//! XMA2 packets: the 32-bit header and the frames that run through them.
//!
//! ```text
//! packet (2048 bytes)
//! +-----------------------------+----------------------------------------+
//! | header, 32 bits (big end.)  | payload, 2044 bytes of frame bits      |
//! |  6 frame count              |  [tail of the frame from the previous  |
//! | 15 first frame bit offset   |   packet][frame][frame]...[head of a   |
//! |  3 metadata                 |   frame that continues in the stream's |
//! |  8 packet skip count        |   next packet]                         |
//! +-----------------------------+----------------------------------------+
//! ```
//!
//! A frame starts with its own 15-bit length in bits, length field
//! included. Frames run on from one packet of a stream into the stream's
//! next packet; the skip count says how many packets of other streams sit
//! between the two.

use crate::bits::{BitReader, BitWriter};
use crate::frame::FRAME_LENGTH_BITS;
use crate::{Error, Result};

pub const PACKET_BYTES: usize = 2048;
pub const HEADER_BYTES: usize = 4;
const PAYLOAD_BITS: usize = (PACKET_BYTES - HEADER_BYTES) * 8;
/// A frame length of all ones marks the end of a packet's frames.
const END_MARKER: u32 = 0x7FFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    /// Frames that start in this packet.
    pub frame_count: u8,
    /// Bit offset in the payload of the first frame that starts here; the
    /// bits before it finish the frame carried over from the previous packet.
    pub first_frame_bit: u16,
    pub metadata: u8,
    /// Packets of other streams between this one and this stream's next.
    pub skip: u8,
}

impl PacketHeader {
    pub fn parse(packet: &[u8]) -> Result<Self> {
        let b: [u8; 4] = packet
            .get(..HEADER_BYTES)
            .and_then(|s| s.try_into().ok())
            .ok_or(Error::Truncated { bit: 0 })?;
        let w = u32::from_be_bytes(b);
        Ok(Self {
            frame_count: (w >> 26) as u8,
            first_frame_bit: ((w >> 11) & 0x7FFF) as u16,
            metadata: ((w >> 8) & 7) as u8,
            skip: (w & 0xFF) as u8,
        })
    }

    pub fn to_bytes(self) -> [u8; 4] {
        let w = u32::from(self.frame_count & 0x3F) << 26
            | u32::from(self.first_frame_bit & 0x7FFF) << 11
            | u32::from(self.metadata & 7) << 8
            | u32::from(self.skip);
        w.to_be_bytes()
    }
}

/// One whole frame's bits, length field first.
pub(crate) struct FrameBits {
    pub data: Vec<u8>,
    pub bits: usize,
}

/// Cuts one stream's packets into whole frames.
#[derive(Default)]
pub(crate) struct FrameSplitter {
    partial: Option<BitWriter>,
}

impl FrameSplitter {
    #[cfg(test)]
    pub fn has_partial(&self) -> bool {
        self.partial.is_some()
    }

    pub fn push(&mut self, packet: &[u8], frames: &mut Vec<FrameBits>) -> Result<PacketHeader> {
        if packet.len() != PACKET_BYTES {
            return Err(Error::PacketSize(packet.len()));
        }
        let h = PacketHeader::parse(packet)?;
        let payload = &packet[HEADER_BYTES..];
        let first = usize::from(h.first_frame_bit);
        if h.frame_count > 0 && first >= PAYLOAD_BITS {
            return Err(Error::PacketSync { expected: first, found: PAYLOAD_BITS });
        }
        // Bits before the first new frame belong to the carried-over one.
        let carried = if h.frame_count > 0 { first } else { PAYLOAD_BITS };
        let mut pos = 0;
        if let Some(mut part) = self.partial.take() {
            if part.len() < FRAME_LENGTH_BITS as usize {
                let n = (FRAME_LENGTH_BITS as usize - part.len()).min(carried);
                part.push(payload, 0, n);
                pos = n;
            }
            if part.len() < FRAME_LENGTH_BITS as usize {
                self.partial = Some(part);
                return Ok(h);
            }
            let len = BitReader::new(part.bytes(), FRAME_LENGTH_BITS as usize)
                .read(FRAME_LENGTH_BITS)? as usize;
            let need = len.checked_sub(part.len()).ok_or(Error::FrameLength {
                declared: len,
                available: part.len(),
            })?;
            if pos + need <= carried {
                part.push(payload, pos, need);
                pos += need;
                let (data, bits) = part.into_parts();
                frames.push(FrameBits { data, bits });
                if h.frame_count > 0 && pos != first {
                    return Err(Error::PacketSync { expected: first, found: pos });
                }
            } else if h.frame_count == 0 {
                part.push(payload, pos, PAYLOAD_BITS - pos);
                self.partial = Some(part);
                return Ok(h);
            } else {
                return Err(Error::PacketSync { expected: first, found: pos + need });
            }
        }
        // With no frame carried over, bits before the first frame belong to a
        // frame whose start is not in this buffer (a stream cut out of a longer
        // one, as Halo 3 cuts a permutation's chunks): they are skipped, as
        // the first frame offset says, rather than refused.

        pos = first;
        let mut r = BitReader::new(payload, PAYLOAD_BITS);
        for i in 0..h.frame_count {
            let left = PAYLOAD_BITS - pos;
            if left < FRAME_LENGTH_BITS as usize {
                let mut part = BitWriter::default();
                part.push(payload, pos, left);
                self.partial = Some(part);
                break;
            }
            r.skip(pos - r.position())?;
            let len = r.peek(FRAME_LENGTH_BITS);
            if len == END_MARKER {
                break;
            }
            let len = len as usize;
            if len <= FRAME_LENGTH_BITS as usize {
                return Err(Error::FrameLength { declared: len, available: left });
            }
            let mut part = BitWriter::default();
            if len <= left {
                part.push(payload, pos, len);
                let (data, bits) = part.into_parts();
                frames.push(FrameBits { data, bits });
                pos += len;
            } else {
                if i + 1 != h.frame_count {
                    return Err(Error::PacketSync { expected: pos + len, found: PAYLOAD_BITS });
                }
                part.push(payload, pos, left);
                self.partial = Some(part);
                break;
            }
        }
        Ok(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_fields() {
        let h = PacketHeader::parse(&[0b0011_1100, 0b0001_0100, 0b0111_0001, 0x05]).unwrap();
        assert_eq!(
            h,
            PacketHeader { frame_count: 15, first_frame_bit: 0b000_0010_1000_1110, metadata: 1, skip: 5 }
        );
        assert_eq!(h.to_bytes(), [0b0011_1100, 0b0001_0100, 0b0111_0001, 0x05]);
        assert!(PacketHeader::parse(&[1, 2]).is_err());
    }

    /// Lays frames of the given bit lengths end to end into packets; each
    /// frame's body bits after the length field are a counter pattern.
    fn pack(lens: &[usize]) -> (Vec<u8>, Vec<Vec<u8>>) {
        let mut stream = BitWriter::default();
        let mut starts = Vec::new();
        let mut want = Vec::new();
        for (n, &len) in lens.iter().enumerate() {
            starts.push(stream.len());
            let mut f = BitWriter::default();
            f.push_value(len as u32, 15);
            for i in 15..len {
                f.push_value(((i + n) % 3 == 0) as u32, 1);
            }
            let (bytes, bits) = f.into_parts();
            stream.push(&bytes, 0, bits);
            want.push(bytes);
        }
        let (bytes, total) = stream.into_parts();
        let mut out = Vec::new();
        let packets = total.div_ceil(PAYLOAD_BITS);
        for p in 0..packets {
            let lo = p * PAYLOAD_BITS;
            let hi = lo + PAYLOAD_BITS;
            let in_packet: Vec<usize> = starts.iter().copied().filter(|&s| s >= lo && s < hi).collect();
            let h = PacketHeader {
                frame_count: in_packet.len() as u8,
                first_frame_bit: in_packet.first().map_or(0, |&s| (s - lo) as u16),
                metadata: 1,
                skip: 0,
            };
            let mut pk = BitWriter::default();
            pk.push(&h.to_bytes(), 0, 32);
            let n = (total.min(hi)).saturating_sub(lo);
            pk.push(&bytes, lo, n);
            let (mut b, _) = pk.into_parts();
            b.resize(PACKET_BYTES, 0);
            out.extend(b);
        }
        (out, want)
    }

    #[test]
    fn splits_frames_across_packets() {
        // Frame lengths that put a frame boundary, a frame length field and
        // a frame body across packet edges.
        let mut lens = vec![1500usize; 10];
        lens.push(16352 - 15000 - 7); // ends 7 bits before the packet end
        lens.extend([3000, 2900, 16000, 800]);
        let (data, want) = pack(&lens);
        let mut s = FrameSplitter::default();
        let mut got = Vec::new();
        for p in data.chunks(PACKET_BYTES) {
            s.push(p, &mut got).unwrap();
        }
        assert!(!s.has_partial());
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(&want) {
            assert_eq!(&g.data, w);
        }
    }

    #[test]
    fn rejects_a_first_frame_offset_that_disagrees() {
        let (mut data, _) = pack(&[1500; 12]);
        // Packet 1's first frame offset one bit off.
        let h = PacketHeader::parse(&data[PACKET_BYTES..]).unwrap();
        let bad = PacketHeader { first_frame_bit: h.first_frame_bit + 1, ..h };
        data[PACKET_BYTES..PACKET_BYTES + 4].copy_from_slice(&bad.to_bytes());
        let mut s = FrameSplitter::default();
        let mut got = Vec::new();
        s.push(&data[..PACKET_BYTES], &mut got).unwrap();
        assert!(matches!(
            s.push(&data[PACKET_BYTES..2 * PACKET_BYTES], &mut got),
            Err(Error::PacketSync { .. })
        ));
    }

    #[test]
    fn skips_the_orphan_tail_of_a_stream_cut_mid_frame() {
        // A stream whose first packet starts with the tail of a frame whose
        // start is not in the buffer: the frames after it still come out.
        // Frames of 1500 bits start at 0, 1500, ...; the 12th (index 11)
        // is the first to start in packet 1.
        let (data, want) = pack(&[1500; 12]);
        let h = PacketHeader::parse(&data[PACKET_BYTES..]).unwrap();
        assert!(h.first_frame_bit > 0);
        let mut s = FrameSplitter::default();
        let mut got = Vec::new();
        s.push(&data[PACKET_BYTES..2 * PACKET_BYTES], &mut got).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data, want[11]);
    }
}
