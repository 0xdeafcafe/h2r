//! Pure-Rust XMA2 decoder (Xbox 360 audio) to interleaved PCM.
//!
//! XMA2 data is a run of 2048-byte packets ([`packet`]). Each packet holds
//! the bits of 512-sample frames coded the WMA Pro way ([`frame`]): per
//! channel a tiling into 128 to 512-sample subframes, scale factors,
//! vector and run-level coded coefficients, mid/side stereo, an inverse
//! MDCT and sine-window overlap. A stream carries one or two channels;
//! more channels are several streams whose packets interleave.
//!
//! [`decode`] takes a whole buffer; [`Decoder`] takes packets one at a time.
//! See docs/formats/xma/xma.md.

mod bits;
pub mod frame;
mod huffman;
pub mod packet;
mod tables;
mod transform;

pub use frame::{FRAME_SAMPLES, Trim};
pub use packet::{PACKET_BYTES, PacketHeader};

use frame::FrameDecoder;
use packet::{FrameBits, FrameSplitter};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("bitstream ends early (bit {bit})")]
    Truncated { bit: usize },
    #[error("invalid prefix code at bit {bit}")]
    BadCode { bit: usize },
    #[error("frame length {declared} bits, but {available} bits")]
    FrameLength { declared: usize, available: usize },
    #[error("packet frame offset says bit {expected}, frames give bit {found}")]
    PacketSync { expected: usize, found: usize },
    #[error("packet of {0} bytes (packets are 2048)")]
    PacketSize(usize),
    #[error("packet {0} belongs to no stream and carries frames")]
    PacketOrder(usize),
    #[error("data is not a whole number of packets ({0} bytes)")]
    Length(usize),
    #[error("{0} channels (1 to 16 supported)")]
    Channels(u16),
    #[error("bad subframe tiling")]
    Tiling,
    #[error("bad scale factor coding")]
    ScaleFactors,
    #[error("bad coefficient coding")]
    Coefficients,
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

/// What the container says about an XMA2 buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// Total channels; streams are stereo pairs, the last one mono when odd.
    pub channels: u16,
    pub sample_rate: u32,
}

impl Format {
    /// Channel count of each stream.
    pub fn streams(&self) -> Vec<usize> {
        let n = usize::from(self.channels);
        (0..n.div_ceil(2)).map(|s| if 2 * s + 1 == n { 1 } else { 2 }).collect()
    }
}

/// Decoded audio, interleaved, nominally in [-1, 1].
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub channels: u16,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl Pcm {
    /// Samples per channel.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    pub fn to_i16(&self) -> Vec<i16> {
        self.samples.iter().map(|&s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16).collect()
    }

    /// A 16-bit PCM WAV file.
    pub fn to_wav(&self) -> Vec<u8> {
        let data: Vec<u8> = self.to_i16().iter().flat_map(|s| s.to_le_bytes()).collect();
        let ch = self.channels;
        let mut w = Vec::with_capacity(44 + data.len());
        w.extend(b"RIFF");
        w.extend(&(36 + data.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(&16u32.to_le_bytes());
        w.extend(&1u16.to_le_bytes());
        w.extend(&ch.to_le_bytes());
        w.extend(&self.sample_rate.to_le_bytes());
        w.extend(&(self.sample_rate * u32::from(ch) * 2).to_le_bytes());
        w.extend(&(ch * 2).to_le_bytes());
        w.extend(&16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(&(data.len() as u32).to_le_bytes());
        w.extend(data);
        w
    }
}

/// Decodes a whole XMA2 buffer (a whole number of packets).
pub fn decode(data: &[u8], format: &Format) -> Result<Pcm> {
    decode_with_start(data, format, None)
}

/// Decode whole packets with the container's playback start in the first
/// frame of each stream. Only the initial start trim is replaced. All
/// subsequent trims, including the final padding, follow the bitstream.
pub fn decode_with_start(data: &[u8], format: &Format, start: Option<u16>) -> Result<Pcm> {
    if start.is_some_and(|n| usize::from(n) > FRAME_SAMPLES) {
        return Err(Error::Unsupported("playback start outside the first frame"));
    }
    if data.len() % PACKET_BYTES != 0 {
        return Err(Error::Length(data.len()));
    }
    let mut d = Decoder::new(format)?;
    for stream in &mut d.streams {
        stream.initial_start = start;
    }
    for p in data.chunks(PACKET_BYTES) {
        d.push_packet(p)?;
    }
    Ok(d.finish())
}

struct Stream {
    splitter: FrameSplitter,
    frames: FrameDecoder,
    /// This stream's samples not yet interleaved with the others.
    pcm: Vec<f32>,
    next_packet: usize,
    initial_start: Option<u16>,
}

/// Packet-at-a-time decoding.
pub struct Decoder {
    format: Format,
    streams: Vec<Stream>,
    packets: usize,
    frames: usize,
    trims: Vec<Trim>,
    out: Vec<f32>,
    scratch: Vec<FrameBits>,
}

impl Decoder {
    pub fn new(format: &Format) -> Result<Self> {
        if !(1..=16).contains(&format.channels) {
            return Err(Error::Channels(format.channels));
        }
        let streams = format
            .streams()
            .into_iter()
            .enumerate()
            .map(|(i, ch)| {
                Ok(Stream {
                    splitter: FrameSplitter::default(),
                    frames: FrameDecoder::new(ch, format.sample_rate)?,
                    pcm: Vec::new(),
                    next_packet: i,
                    initial_start: None,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            format: *format,
            streams,
            packets: 0,
            frames: 0,
            trims: Vec::new(),
            out: Vec::new(),
            scratch: Vec::new(),
        })
    }

    /// Feeds the next 2048-byte packet of the buffer.
    pub fn push_packet(&mut self, packet: &[u8]) -> Result<PacketHeader> {
        let index = self.packets;
        self.packets += 1;
        let Some(s) = self.streams.iter().position(|s| s.next_packet == index) else {
            // Interleaved streams pad the end of a block with packets no
            // stream's skip count reaches; they carry no frames.
            let h = PacketHeader::parse(packet)?;
            if packet.len() != PACKET_BYTES || h.frame_count != 0 {
                return Err(Error::PacketOrder(index));
            }
            return Ok(h);
        };
        let stream = &mut self.streams[s];
        self.scratch.clear();
        let h = stream.splitter.push(packet, &mut self.scratch)?;
        stream.next_packet = index + 1 + usize::from(h.skip);
        for f in &self.scratch {
            let at = stream.pcm.len();
            let trim = stream.frames.decode(&f.data, f.bits, &mut stream.pcm)?;
            // The frame's own trim: warm-up samples at the stream's start,
            // padding at its end.
            let ch = stream.frames.channels();
            let start = stream.initial_start.take().unwrap_or(trim.start);
            let start = usize::from(start).min(FRAME_SAMPLES) * ch;
            stream.pcm.drain(at..at + start);
            let end = (usize::from(trim.end) * ch).min(stream.pcm.len() - at);
            stream.pcm.truncate(stream.pcm.len() - end);
            if s == 0 {
                self.frames += 1;
                if trim != Trim::default() {
                    self.trims.push(trim);
                }
            }
        }
        self.interleave();
        Ok(h)
    }

    /// Frames decoded so far (first stream).
    pub fn frames_decoded(&self) -> usize {
        self.frames
    }

    /// Non-zero trim fields seen in frame headers, in order.
    pub fn trims(&self) -> &[Trim] {
        &self.trims
    }

    /// Takes the samples decoded so far, interleaved over all channels.
    pub fn take_samples(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }

    pub fn finish(mut self) -> Pcm {
        self.interleave();
        Pcm { channels: self.format.channels, sample_rate: self.format.sample_rate, samples: self.out }
    }

    /// Moves whole sample frames that every stream has produced to `out`.
    fn interleave(&mut self) {
        if self.streams.len() == 1 {
            self.out.append(&mut self.streams[0].pcm);
            return;
        }
        let ready = self
            .streams
            .iter()
            .map(|s| s.pcm.len() / s.frames.channels())
            .min()
            .unwrap_or(0);
        for i in 0..ready {
            for s in &self.streams {
                let ch = s.frames.channels();
                self.out.extend_from_slice(&s.pcm[i * ch..(i + 1) * ch]);
            }
        }
        for s in &mut self.streams {
            let ch = s.frames.channels();
            s.pcm.drain(..ready * ch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unclaimed_padding_packet_is_skipped() {
        // Two streams: packet 0 (stream 0) skips 2, packet 1 (stream 1)
        // skips 2, so packet 2 is no one's; it must carry no frames.
        let pk = |skip: u8, frames: u8| {
            let mut p = vec![0u8; PACKET_BYTES];
            let h = PacketHeader { frame_count: frames, first_frame_bit: 0x7FFF, metadata: 0, skip };
            p[..4].copy_from_slice(&h.to_bytes());
            p
        };
        let format = Format { channels: 4, sample_rate: 44_100 };
        let mut d = Decoder::new(&format).unwrap();
        d.push_packet(&pk(2, 0)).unwrap();
        d.push_packet(&pk(2, 0)).unwrap();
        d.push_packet(&vec![0u8; PACKET_BYTES]).unwrap();
        d.push_packet(&pk(0, 0)).unwrap(); // stream 0 again
        let mut d = Decoder::new(&format).unwrap();
        d.push_packet(&pk(2, 0)).unwrap();
        d.push_packet(&pk(2, 0)).unwrap();
        assert_eq!(d.push_packet(&pk(0, 1)), Err(Error::PacketOrder(2)));
    }
}
