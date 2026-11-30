//! The disc's own Bink movies, decoded in Rust (docs/platform/bink-hle/bink-hle.md,
//! "Decoders").
//!
//! [`BikSource`] names each movie with the way to open its `.bik` file: a
//! region of a host file (the disc image, or a file of an extracted game
//! folder) or any other reader (the browser's disc). [`BikStream`] reads it
//! a frame at a time: the container's header and frame index once at open,
//! then each frame's packet as it is decoded, so nothing holds the whole
//! movie and the first picture comes from the first packet. The picture
//! and the sound read the file through two readers, so the sound can run
//! half a second ahead of the picture without either seeking the other's.
//!
//! The decoder is `infinitier_bik_decoder` (Bink 1: `BIKb`, `f`, `g`, `h`,
//! `i`, `k`), pure Rust with no unsafe code, licensed GPL-3.0-or-later: a
//! binary built with this module is GPL-3.0-or-later as distributed.

use crate::MovieOpenError;
use crate::source::{AudioInfo, MovieSource, MovieStream, StreamInfo};
use infinitier_bik_decoder::{AudioDecoder, AudioTrack, BikHeader, VideoDecoder, VideoFrame, parse_header};
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

/// A seekable reader a stream can own.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// Opens a fresh reader over one `.bik` file, its offsets from the file's
/// start. Called once for the picture and once for the sound of each open.
pub type BikOpener = Arc<dyn Fn() -> io::Result<Box<dyn ReadSeek>> + Send + Sync>;

/// The disc's movies by engine name (`intro_60`), decoded from their
/// `.bik` files.
#[derive(Clone, Default)]
pub struct BikSource {
    movies: Vec<(String, BikOpener)>,
}

impl BikSource {
    pub fn new() -> Self {
        Self::default()
    }

    /// Movie `name` (any case) is read through `open`.
    pub fn with(mut self, name: impl AsRef<str>, open: BikOpener) -> Self {
        let name = name.as_ref().to_ascii_lowercase();
        self.movies.retain(|(n, _)| *n != name);
        self.movies.push((name, open));
        self
    }

    /// Movie `name` is `len` bytes at `offset` of the host file `path`: a
    /// file inside a disc image, or a whole file (`offset` 0).
    pub fn with_region(self, name: impl AsRef<str>, path: impl Into<PathBuf>, offset: u64, len: u64) -> Self {
        let path = path.into();
        self.with(
            name,
            Arc::new(move || {
                let file = std::fs::File::open(&path)?;
                Ok(Box::new(Region::new(file, offset, len)) as Box<dyn ReadSeek>)
            }),
        )
    }

    /// The movies it has, in the order they were added.
    pub fn names(&self) -> Vec<String> {
        self.movies.iter().map(|(n, _)| n.clone()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.movies.is_empty()
    }

    pub fn has(&self, name: &str) -> bool {
        self.opener(name).is_some()
    }

    fn opener(&self, name: &str) -> Option<&BikOpener> {
        self.movies
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, o)| o)
    }
}

/// `3 from the disc: intro_60, attract_60, credits_60`, for the log line.
impl fmt::Display for BikSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} from the disc: {}", self.movies.len(), self.names().join(", "))
    }
}

impl fmt::Debug for BikSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BikSource").field("movies", &self.names()).finish()
    }
}

impl MovieSource for BikSource {
    fn open(&self, name: &str) -> Option<Box<dyn MovieStream>> {
        self.try_open(name).ok()
    }

    fn try_open(&self, name: &str) -> Result<Box<dyn MovieStream>, MovieOpenError> {
        let open = self.opener(name).ok_or(MovieOpenError::Unavailable)?;
        Ok(Box::new(BikStream::open(Arc::clone(open))?))
    }
}

/// `len` bytes at `start` of `inner` as a reader of their own.
pub struct Region<R> {
    inner: R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<R> Region<R> {
    pub fn new(inner: R, start: u64, len: u64) -> Self {
        Self { inner, start, len, pos: 0 }
    }
}

impl<R: Read + Seek> Read for Region<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.len.saturating_sub(self.pos).min(buf.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let n = self.inner.read(&mut buf[..n])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R> Seek for Region<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

/// One open `.bik`: its header, the picture's decoder and reader, and the
/// sound's.
pub struct BikStream {
    open: BikOpener,
    reader: Box<dyn ReadSeek>,
    header: Arc<BikHeader>,
    video: VideoDecoder,
    /// The 0-based frame the picture's decoder decodes next.
    next: u32,
    packet: Vec<u8>,
    /// `BIKk` is full-range YUV; earlier versions are video range (FFmpeg's
    /// `bink.c`, `color_range`).
    full_range: bool,
    audio: Option<Sound>,
}

/// The first sound track, read packet by packet on its own reader.
struct Sound {
    reader: Box<dyn ReadSeek>,
    track: AudioTrack,
    decoder: AudioDecoder,
    info: AudioInfo,
    /// The frame whose sound packet is decoded next.
    next: usize,
    /// Decoded samples not yet handed out, from `at`.
    pending: Vec<i16>,
    at: usize,
    packet: Vec<u8>,
}

fn decoder_error(e: impl fmt::Display) -> MovieOpenError {
    MovieOpenError::Decoder(format!("bik: {e}"))
}

impl BikStream {
    /// Read the header and frame index through a reader from `open`, and
    /// open a second reader for the sound when the movie has a track.
    /// Nothing else is read until a frame is asked for.
    pub fn open(open: BikOpener) -> Result<Self, MovieOpenError> {
        let mut reader = open().map_err(decoder_error)?;
        let header = parse_header(&mut reader).map_err(decoder_error)?;
        let video = VideoDecoder::new(&header).map_err(decoder_error)?;
        // A track this decoder cannot read leaves the movie silent.
        let audio = header.audio_tracks.first().and_then(|&track| {
            let decoder = AudioDecoder::new(&track).ok()?;
            let reader = open().ok()?;
            Some(Sound {
                reader,
                track,
                info: AudioInfo {
                    sample_rate: u32::from(track.sample_rate),
                    channels: track.flags.channels(),
                },
                decoder,
                next: 0,
                pending: Vec::new(),
                at: 0,
                packet: Vec::new(),
            })
        });
        Ok(Self {
            open,
            reader,
            full_range: header.signature[3] == b'k',
            header: Arc::new(header),
            video,
            next: 0,
            packet: Vec::new(),
            audio,
        })
    }

    /// The parsed container header (version, frame index, tracks).
    pub fn header(&self) -> &BikHeader {
        &self.header
    }

    /// Opens another stream of the same file.
    pub fn reopen(&self) -> Result<Self, MovieOpenError> {
        Self::open(Arc::clone(&self.open))
    }

    /// The last key frame at or before `index` (frame 0 when none is marked).
    fn key_at_or_before(&self, index: u32) -> u32 {
        (0..=index)
            .rev()
            .find(|&i| self.header.frames.get(i as usize).is_some_and(|f| f.keyframe))
            .unwrap_or(0)
    }

    /// Start the picture's decoder over at frame `at` (a key frame).
    fn restart_video(&mut self, at: u32) -> bool {
        match VideoDecoder::new(&self.header) {
            Ok(v) => {
                self.video = v;
                self.next = at;
                true
            }
            Err(_) => false,
        }
    }

    /// Decode frame `self.next`; the picture goes to `bgra` when given.
    fn decode_next(&mut self, bgra: Option<&mut [u8]>) -> Result<(), ()> {
        let entry = *self.header.frames.get(self.next as usize).ok_or(())?;
        self.packet.resize(entry.size as usize, 0);
        self.reader.seek(SeekFrom::Start(u64::from(entry.pos))).map_err(drop)?;
        self.reader.read_exact(&mut self.packet).map_err(drop)?;
        let video = video_part(&self.packet, self.header.audio_tracks.len()).ok_or(())?;
        let frame = self.video.decode_frame(video).map_err(drop)?;
        if let Some(out) = bgra {
            yuv_to_bgra(frame, self.header.width as usize, self.header.height as usize, self.full_range, out);
        }
        self.next += 1;
        Ok(())
    }
}

/// The video bitstream of a frame's packet: after each track's
/// `u32 length` and that many bytes of sound.
fn video_part(packet: &[u8], tracks: usize) -> Option<&[u8]> {
    let mut at = 0usize;
    for _ in 0..tracks {
        let len = u32::from_le_bytes(packet.get(at..at + 4)?.try_into().ok()?) as usize;
        at = at.checked_add(4)?.checked_add(len)?;
    }
    packet.get(at..)
}

/// Bink's 4:2:0 picture as BGRA (`BINKSURFACE32`), BT.601, video or full
/// range; each chroma sample covers a 2x2 block, as the player's does.
fn yuv_to_bgra(frame: &VideoFrame, w: usize, h: usize, full: bool, out: &mut [u8]) {
    // 8.8 fixed point.
    let (ys, yo, rv, gu, gv, bu) = if full {
        (256, 0, 359, 88, 183, 454)
    } else {
        (298, 16, 409, 100, 208, 516)
    };
    let clamp = |v: i32| (v >> 8).clamp(0, 255) as u8;
    for row in 0..h {
        let y_row = &frame.y.data[row * frame.y.stride..][..w];
        let c = row / 2;
        let u_row = &frame.u.data[c * frame.u.stride..];
        let v_row = &frame.v.data[c * frame.v.stride..];
        let dst = &mut out[row * w * 4..][..w * 4];
        for (col, px) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let y = (i32::from(y_row[col]) - yo) * ys + 128;
            let u = i32::from(u_row[col / 2]) - 128;
            let v = i32::from(v_row[col / 2]) - 128;
            *px = [clamp(y + bu * u), clamp(y - gu * u - gv * v), clamp(y + rv * v), 0xff];
        }
    }
}

impl MovieStream for BikStream {
    fn info(&self) -> StreamInfo {
        StreamInfo {
            width: self.header.width,
            height: self.header.height,
            frames: self.header.frames.len() as u32,
            fps_num: self.header.fps_num,
            fps_den: self.header.fps_den,
        }
    }

    /// Frames depend on the ones before, so a request decodes forward from
    /// where the decoder is, or from the last key frame when that is nearer
    /// (a rewind, a loop, or frames dropped past a key frame). Only the
    /// asked-for frame is converted to BGRA.
    fn decode(&mut self, index: u32, bgra: &mut [u8]) -> bool {
        let (w, h) = (self.header.width as usize, self.header.height as usize);
        if index as usize >= self.header.frames.len() || bgra.len() != w * h * 4 {
            return false;
        }
        let key = self.key_at_or_before(index);
        if (index < self.next || key > self.next) && !self.restart_video(key) {
            return false;
        }
        while self.next < index {
            if self.decode_next(None).is_err() {
                // Start over from a key frame next time.
                self.next = u32::MAX;
                return false;
            }
        }
        if self.decode_next(Some(bgra)).is_err() {
            self.next = u32::MAX;
            return false;
        }
        true
    }

    fn audio_info(&self) -> Option<AudioInfo> {
        self.audio.as_ref().map(|s| s.info)
    }

    fn read_audio(&mut self, pcm: &mut [i16]) -> usize {
        let Some(s) = self.audio.as_mut() else {
            return 0;
        };
        let ch = usize::from(s.info.channels.max(1));
        let want = pcm.len() / ch * ch;
        let mut done = 0;
        while done < want {
            if s.at < s.pending.len() {
                let n = (s.pending.len() - s.at).min(want - done);
                pcm[done..done + n].copy_from_slice(&s.pending[s.at..s.at + n]);
                s.at += n;
                done += n;
                continue;
            }
            match s.decode_packet(&self.header) {
                Some(true) => {}
                Some(false) => continue,
                None => break,
            }
        }
        done / ch
    }

    fn rewind_audio(&mut self) -> bool {
        let Some(s) = self.audio.as_mut() else {
            return false;
        };
        let Ok(decoder) = AudioDecoder::new(&s.track) else {
            return false;
        };
        s.decoder = decoder;
        s.next = 0;
        s.pending.clear();
        s.at = 0;
        true
    }
}

impl Sound {
    /// Decode the next frame's packet of the first track into `pending`:
    /// `Some(true)` when it held samples, `Some(false)` when it held none,
    /// `None` at the end of the movie or on an error.
    fn decode_packet(&mut self, header: &BikHeader) -> Option<bool> {
        let entry = *header.frames.get(self.next)?;
        self.next += 1;
        self.reader.seek(SeekFrom::Start(u64::from(entry.pos))).ok()?;
        let mut len = [0u8; 4];
        self.reader.read_exact(&mut len).ok()?;
        let len = u32::from_le_bytes(len);
        if len > entry.size.saturating_sub(4) {
            return None;
        }
        self.packet.resize(len as usize, 0);
        self.reader.read_exact(&mut self.packet).ok()?;
        let samples = self.decoder.decode_packet(&self.packet).ok()?;
        // Whole frames only.
        let ch = usize::from(self.info.channels.max(1));
        self.pending = samples;
        self.pending.truncate(self.pending.len() / ch * ch);
        self.at = 0;
        Some(!self.pending.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_reads_and_seeks_within_its_bytes() {
        let bytes: Vec<u8> = (0..100).collect();
        let mut r = Region::new(io::Cursor::new(bytes), 10, 20);
        let mut buf = [0u8; 8];
        assert_eq!(r.read(&mut buf).unwrap(), 8);
        assert_eq!(buf, [10, 11, 12, 13, 14, 15, 16, 17]);
        r.seek(SeekFrom::End(-4)).unwrap();
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, [26, 27, 28, 29]);
        assert!(r.seek(SeekFrom::Current(-100)).is_err());
    }

    #[test]
    fn the_video_follows_every_tracks_sound() {
        let mut p = Vec::new();
        p.extend(2u32.to_le_bytes());
        p.extend([1, 2]);
        p.extend(0u32.to_le_bytes());
        p.extend([9, 9, 9]);
        assert_eq!(video_part(&p, 2), Some(&[9u8, 9, 9][..]));
        assert_eq!(video_part(&p, 0), Some(&p[..]));
        assert_eq!(video_part(&p[..5], 2), None);
    }

    #[test]
    fn video_range_black_and_white_are_black_and_white() {
        let mut f = VideoFrame::new(2, 2, false);
        f.y.data[0] = 16;
        f.y.data[1] = 235;
        f.y.data[f.y.stride] = 16;
        f.y.data[f.y.stride + 1] = 235;
        f.u.data[0] = 128;
        f.v.data[0] = 128;
        let mut out = [0u8; 16];
        yuv_to_bgra(&f, 2, 2, false, &mut out);
        assert_eq!(out[..8], [0, 0, 0, 255, 255, 255, 255, 255]);
        // Full range: 16 stays dark grey.
        yuv_to_bgra(&f, 2, 2, true, &mut out);
        assert_eq!(out[..4], [16, 16, 16, 255]);
        // Pure red in video range (BT.601 Y 81, U 90, V 240) is BGRA red.
        f.y.data[0] = 81;
        f.u.data[0] = 90;
        f.v.data[0] = 240;
        yuv_to_bgra(&f, 2, 2, false, &mut out);
        let [b, g, r, a] = [out[0], out[1], out[2], out[3]];
        assert!(r >= 250 && g <= 5 && b <= 5 && a == 255, "{:?}", [b, g, r, a]);
    }
}
