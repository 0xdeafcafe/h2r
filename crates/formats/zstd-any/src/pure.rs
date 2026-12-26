//! The `zstd` crate's calls over `ruzstd`, in pure Rust.
//!
//! - Frames are written at `ruzstd`'s one compressing level, about the C
//!   library's level 1, whatever level is asked for, and always carry a
//!   checksum.
//! - A frame's checksum is checked when it has one, as the C library does
//!   (`ruzstd` reads it and leaves the comparison to its caller).

use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use std::io::{self, Read};

fn invalid(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

fn too_small() -> io::Error {
    io::Error::other("Destination buffer is too small")
}

/// Starts the next frame of `input` on `decoder`, passing over skippable
/// ones. False when a skippable frame was the last.
fn next_frame(decoder: &mut FrameDecoder, input: &mut impl io::BufRead) -> io::Result<bool> {
    loop {
        match decoder.reset(&mut *input) {
            Ok(()) => return Ok(true),
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                length,
                ..
            })) => {
                let length = u64::from(length);
                if io::copy(&mut (&mut *input).take(length), &mut io::sink())? != length {
                    return Err(invalid("a skippable zstd frame is cut short"));
                }
                if input.fill_buf()?.is_empty() {
                    return Ok(false);
                }
            }
            Err(e) => return Err(invalid(e)),
        }
    }
}

/// The finished frame's checksum against its contents, once every byte of
/// it has been read out of `decoder`.
fn check(decoder: &FrameDecoder) -> io::Result<()> {
    match decoder.get_checksum_from_data() {
        Some(want) if decoder.get_calculated_checksum() != Some(want) => {
            Err(invalid("a zstd frame's checksum does not match"))
        }
        _ => Ok(()),
    }
}

/// Whole frames in memory.
pub mod bulk {
    use super::{Read, check, invalid, io, next_frame, stream, too_small};
    use super::{CompressionLevel, FrameDecoder, compress_to_vec};
    use crate::pure::zstd_safe::{CParameter, WriteBuf};
    use std::marker::PhantomData;

    /// `data` in one frame.
    pub fn compress(data: &[u8], _level: i32) -> io::Result<Vec<u8>> {
        Ok(compress_to_vec(data, CompressionLevel::Fastest))
    }

    /// Every frame of `data`, refused past `capacity` bytes.
    pub fn decompress(data: &[u8], capacity: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        stream::read::Decoder::with_buffer(data)?
            .take(capacity as u64 + 1)
            .read_to_end(&mut out)?;
        if out.len() > capacity {
            return Err(too_small());
        }
        Ok(out)
    }

    /// Every frame of `source` into `destination`; the bytes written.
    pub fn decompress_to_buffer<C: WriteBuf + ?Sized>(
        source: &[u8],
        destination: &mut C,
    ) -> io::Result<usize> {
        Decompressor::new()?.decompress_to_buffer(source, destination)
    }

    /// Compresses one buffer after another.
    pub struct Compressor<'a>(PhantomData<&'a ()>);

    impl Compressor<'static> {
        pub fn new(_level: i32) -> io::Result<Self> {
            Ok(Self(PhantomData))
        }
    }

    impl Compressor<'_> {
        /// A frame here always has its checksum, so asking for none is refused.
        pub fn set_parameter(&mut self, parameter: CParameter) -> io::Result<()> {
            match parameter {
                CParameter::ChecksumFlag(true) => Ok(()),
                CParameter::ChecksumFlag(false) => Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "a zstd frame written here always has a checksum",
                )),
            }
        }

        pub fn compress(&mut self, data: &[u8]) -> io::Result<Vec<u8>> {
            compress(data, 0)
        }

        /// `source` in one frame at the start of `destination`; its length.
        pub fn compress_to_buffer<C: WriteBuf + ?Sized>(
            &mut self,
            source: &[u8],
            destination: &mut C,
        ) -> io::Result<usize> {
            let frame = compress(source, 0)?;
            destination.write(|out| {
                out.get_mut(..frame.len())
                    .ok_or_else(too_small)?
                    .copy_from_slice(&frame);
                Ok(frame.len())
            })
        }
    }

    /// Inflates one buffer after another.
    pub struct Decompressor<'a> {
        decoder: FrameDecoder,
        dictionary: PhantomData<&'a ()>,
    }

    impl Decompressor<'static> {
        pub fn new() -> io::Result<Self> {
            Ok(Self { decoder: FrameDecoder::new(), dictionary: PhantomData })
        }
    }

    impl Decompressor<'_> {
        /// Every frame of `source` into `destination`; the bytes written.
        pub fn decompress_to_buffer<C: WriteBuf + ?Sized>(
            &mut self,
            mut source: &[u8],
            destination: &mut C,
        ) -> io::Result<usize> {
            let decoder = &mut self.decoder;
            destination.write(|out| {
                let mut at = 0;
                while !source.is_empty() && next_frame(decoder, &mut source)? {
                    loop {
                        let strategy = super::BlockDecodingStrategy::UptoBytes(1 << 20);
                        decoder.decode_blocks(&mut source, strategy).map_err(invalid)?;
                        at += decoder.read(&mut out[at..])?;
                        if decoder.can_collect() != 0 {
                            return Err(too_small());
                        }
                        if decoder.is_finished() {
                            break;
                        }
                    }
                    check(decoder)?;
                }
                Ok(at)
            })
        }

        pub fn decompress(&mut self, data: &[u8], capacity: usize) -> io::Result<Vec<u8>> {
            decompress(data, capacity)
        }
    }
}

/// Frames read and written as streams.
pub mod stream {
    use super::{CompressionLevel, Read, compress_to_vec, io};

    pub use read::Decoder;
    pub use write::Encoder;

    /// Every frame of `source`.
    pub fn decode_all<R: Read>(source: R) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        Decoder::new(source)?.read_to_end(&mut out)?;
        Ok(out)
    }

    /// `source` in one frame.
    pub fn encode_all<R: Read>(mut source: R, _level: i32) -> io::Result<Vec<u8>> {
        // Read here: `ruzstd` panics on a source that fails.
        let mut raw = Vec::new();
        source.read_to_end(&mut raw)?;
        Ok(compress_to_vec(&raw[..], CompressionLevel::Fastest))
    }

    pub mod read {
        use super::super::{BlockDecodingStrategy, FrameDecoder, check, invalid, next_frame};
        use std::io::{self, BufRead, BufReader, Read};
        use std::marker::PhantomData;

        /// Where the decoder is in its input.
        enum At {
            /// Before a frame's header.
            Start,
            /// Inside a frame.
            Frame,
            /// Past the last frame it reads.
            End,
        }

        /// A reader of the bytes in `reader`'s frames, one after another.
        pub struct Decoder<'a, R: BufRead> {
            reader: R,
            decoder: FrameDecoder,
            at: At,
            single: bool,
            dictionary: PhantomData<&'a ()>,
        }

        impl<R: Read> Decoder<'static, BufReader<R>> {
            pub fn new(reader: R) -> io::Result<Self> {
                Self::with_buffer(BufReader::new(reader))
            }
        }

        impl<R: BufRead> Decoder<'static, R> {
            pub fn with_buffer(reader: R) -> io::Result<Self> {
                Ok(Self {
                    reader,
                    decoder: FrameDecoder::new(),
                    at: At::Start,
                    single: false,
                    dictionary: PhantomData,
                })
            }
        }

        impl<R: BufRead> Decoder<'_, R> {
            /// Stop after the first frame, leaving the rest of the input.
            #[must_use]
            pub fn single_frame(mut self) -> Self {
                self.single = true;
                self
            }

            /// Refuse a frame whose window is over `2^log_distance` bytes.
            pub fn window_log_max(&mut self, log_distance: u32) -> io::Result<()> {
                let window = 1u64
                    .checked_shl(log_distance)
                    .ok_or_else(|| invalid("a zstd window too large"))?;
                self.decoder.set_max_window_size(window);
                Ok(())
            }

            pub fn get_ref(&self) -> &R {
                &self.reader
            }

            pub fn get_mut(&mut self) -> &mut R {
                &mut self.reader
            }

            /// The input, past what was read of it.
            pub fn finish(self) -> R {
                self.reader
            }
        }

        impl<R: BufRead> Read for Decoder<'_, R> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if buf.is_empty() {
                    return Ok(0);
                }
                loop {
                    match self.at {
                        At::End => return Ok(0),
                        At::Start => {
                            self.at = if next_frame(&mut self.decoder, &mut self.reader)? {
                                At::Frame
                            } else {
                                At::End
                            };
                        }
                        At::Frame if self.decoder.can_collect() > 0 => {
                            return self.decoder.read(buf);
                        }
                        At::Frame if self.decoder.is_finished() => {
                            check(&self.decoder)?;
                            self.at = if self.single || self.reader.fill_buf()?.is_empty() {
                                At::End
                            } else {
                                At::Start
                            };
                        }
                        At::Frame => {
                            self.decoder
                                .decode_blocks(&mut self.reader, BlockDecodingStrategy::UptoBlocks(1))
                                .map_err(invalid)?;
                        }
                    }
                }
            }
        }
    }

    pub mod write {
        use super::super::{CompressionLevel, compress_to_vec};
        use std::io::{self, Write};
        use std::marker::PhantomData;

        /// One frame into `writer`, written whole by [`Encoder::finish`].
        pub struct Encoder<'a, W: Write> {
            writer: W,
            raw: Vec<u8>,
            pledged: Option<u64>,
            dictionary: PhantomData<&'a ()>,
        }

        impl<W: Write> Encoder<'static, W> {
            pub fn new(writer: W, _level: i32) -> io::Result<Self> {
                Ok(Self { writer, raw: Vec::new(), pledged: None, dictionary: PhantomData })
            }
        }

        impl<W: Write> Encoder<'_, W> {
            /// A frame here always has its checksum, so asking for none is refused.
            pub fn include_checksum(&mut self, include: bool) -> io::Result<()> {
                if include {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "a zstd frame written here always has a checksum",
                    ))
                }
            }

            /// The length that will be written, held to by [`Encoder::finish`].
            pub fn set_pledged_src_size(&mut self, size: Option<u64>) -> io::Result<()> {
                self.pledged = size;
                Ok(())
            }

            pub fn finish(mut self) -> io::Result<W> {
                if self.pledged.is_some_and(|n| n != self.raw.len() as u64) {
                    return Err(io::Error::other("Src size is incorrect"));
                }
                let frame = compress_to_vec(&self.raw[..], CompressionLevel::Fastest);
                self.writer.write_all(&frame)?;
                Ok(self.writer)
            }
        }

        impl<W: Write> Write for Encoder<'_, W> {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.raw.extend_from_slice(buf);
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
    }
}

/// The names of `zstd::zstd_safe` our formats use.
pub mod zstd_safe {
    use std::io;

    /// A compression setting.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CParameter {
        ChecksumFlag(bool),
    }

    /// A buffer written from its start: a slice, or a `Vec`'s whole
    /// capacity, whose length becomes what was written.
    pub trait WriteBuf {
        fn write(&mut self, f: impl FnOnce(&mut [u8]) -> io::Result<usize>) -> io::Result<usize>;
    }

    impl WriteBuf for [u8] {
        fn write(&mut self, f: impl FnOnce(&mut [u8]) -> io::Result<usize>) -> io::Result<usize> {
            f(self)
        }
    }

    impl WriteBuf for Vec<u8> {
        fn write(&mut self, f: impl FnOnce(&mut [u8]) -> io::Result<usize>) -> io::Result<usize> {
            self.resize(self.capacity(), 0);
            let written = f(self);
            self.truncate(*written.as_ref().unwrap_or(&0));
            written
        }
    }
}

#[cfg(test)]
mod tests;
