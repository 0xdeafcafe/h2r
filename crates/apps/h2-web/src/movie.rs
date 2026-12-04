//! The intro movie (docs/apps/h2-web/web-play.md, "The intro movie"): the disc's
//! own Bink file, decoded a frame at a time for the page to play on the
//! room's TV while the game comes up.
//!
//! The decoder is `infinitier_bik_decoder` (GPL-3.0-or-later), a pure-Rust
//! port of FFmpeg's Bink v1 video and audio decoders. It reads the file's
//! header and frame index once, then one packet per frame through the
//! reader, so the page's disc is read a frame at a time and the file is
//! never held whole.

use infinitier_bik_decoder::{BikOutputFormat, BikPixels, BikStreamingDecoder};
use serde::Serialize;
use std::io::{self, Read, Seek, SeekFrom};

/// Where the disc keeps the intro (`d:\bink\intro_60.bik`, the path the
/// game's own player asks for; crates/platform/bink-hle).
pub const INTRO: &str = "/bink/intro_60.bik";

/// `len` bytes of `inner` from `base`, read as a file of their own.
pub struct Region<R> {
    inner: R,
    base: u64,
    len: u64,
    pos: u64,
}

impl<R> Region<R> {
    pub fn new(inner: R, base: u64, len: u64) -> Self {
        Self { inner, base, len, pos: 0 }
    }
}

impl<R: Read + Seek> Read for Region<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min((self.len - self.pos) as usize);
        self.inner.seek(SeekFrom::Start(self.base + self.pos))?;
        let got = self.inner.read(&mut buf[..want])?;
        self.pos += got as u64;
        Ok(got)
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

/// What the page needs to play a movie: its picture's size, its rate
/// (`fps_num / fps_den` frames a second), how many frames, and its sound
/// (0 channels when it has none).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub frames: u32,
    pub sample_rate: u32,
    pub channels: u32,
}

/// An open movie: one frame decoded per [`Movie::step`].
pub struct Movie<R: Read + Seek> {
    decoder: BikStreamingDecoder<R>,
    info: Info,
    /// The last frame's picture, RGBA8, `width * height * 4` bytes.
    pixels: Vec<u8>,
    /// The sound the last frame carried: interleaved signed 16-bit samples.
    audio: Vec<i16>,
}

impl<R: Read + Seek> Movie<R> {
    /// Open the Bink file `reader` (its first byte is the file's).
    pub fn open(reader: R, name: &str) -> Result<Self, String> {
        let decoder = BikStreamingDecoder::new(reader, name)
            .map_err(|e| format!("{name}: {e}"))?
            .with_output_format(BikOutputFormat::Rgba);
        let h = decoder.header();
        let track = h.audio_tracks.first();
        let info = Info {
            width: h.width,
            height: h.height,
            fps_num: h.fps_num.max(1),
            fps_den: h.fps_den.max(1),
            frames: h.frame_count,
            sample_rate: track.map_or(0, |t| u32::from(t.sample_rate)),
            channels: track.map_or(0, |t| u32::from(t.flags.channels())),
        };
        Ok(Self { decoder, info, pixels: Vec::new(), audio: Vec::new() })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// Decode the next frame into [`Movie::pixels`] and [`Movie::audio`];
    /// false once every frame has been.
    pub fn step(&mut self) -> Result<bool, String> {
        let Some(frame) = self.decoder.next_frame().map_err(|e| e.to_string())? else {
            self.pixels = Vec::new();
            self.audio = Vec::new();
            return Ok(false);
        };
        self.pixels = match frame.video.pixels {
            BikPixels::Rgba(p) => p,
            BikPixels::Yuv(_) => return Err("the decoder gave YUV, not RGBA".into()),
        };
        self.audio = frame.audio.into_iter().flat_map(|c| c.samples).collect();
        Ok(true)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn audio(&self) -> &[i16] {
        &self.audio
    }
}

/// Open the movie at `path` inside the disc image `image`.
pub fn open_in_iso<R: Read + Seek + Clone>(image: R, path: &str) -> Result<Movie<Region<R>>, String> {
    let (base, len) = crate::report::iso_file(image.clone(), path)?;
    Movie::open(Region::new(image, base, len), path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::path::PathBuf;

    #[test]
    fn a_region_reads_and_seeks_only_its_bytes() {
        let mut r = Region::new(Cursor::new(b"..hello..".to_vec()), 2, 5);
        let mut s = String::new();
        r.read_to_string(&mut s).unwrap();
        assert_eq!(s, "hello");
        assert_eq!(r.seek(SeekFrom::End(-2)).unwrap(), 3);
        let mut two = [0; 4];
        assert_eq!(r.read(&mut two).unwrap(), 2);
        assert_eq!(&two[..2], b"lo");
        assert!(r.seek(SeekFrom::Current(-9)).is_err());
    }

    #[test]
    fn a_file_that_is_not_bink_is_refused() {
        assert!(Movie::open(Cursor::new(b"not a movie at all, not at all".to_vec()), "x.bik").is_err());
    }

    /// The local disc: `H2_ISO`, else `disc/halo2.iso` in the checkout
    /// this tree is part of (a worktree's own root has none).
    fn local_disc() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("H2_ISO") {
            return Some(PathBuf::from(p));
        }
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join("disc/halo2.iso")).find(|p| p.is_file())
    }

    /// A shared reader of the disc, as the page's handle is: each clone
    /// seeks on its own.
    #[derive(Clone)]
    struct Disc(std::sync::Arc<std::sync::Mutex<std::fs::File>>, u64);

    impl Read for Disc {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut f = self.0.lock().map_err(|_| io::Error::other("poisoned"))?;
            f.seek(SeekFrom::Start(self.1))?;
            let n = f.read(buf)?;
            self.1 += n as u64;
            Ok(n)
        }
    }

    impl Seek for Disc {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            let len = self.0.lock().map_err(|_| io::Error::other("poisoned"))?.metadata()?.len();
            self.1 = match to {
                SeekFrom::Start(n) => n,
                SeekFrom::End(d) => len.checked_add_signed(d).ok_or_else(|| io::Error::other("before the start"))?,
                SeekFrom::Current(d) => self.1.checked_add_signed(d).ok_or_else(|| io::Error::other("before the start"))?,
            };
            Ok(self.1)
        }
    }

    /// The retail intro opens and decodes: its first frames carry a whole
    /// picture and its sound. Skips without a local disc. Nothing read
    /// from the disc is kept.
    #[test]
    fn the_retail_intro_decodes_frame_by_frame() {
        let Some(path) = local_disc() else {
            eprintln!("skipped: no local disc (H2_ISO or disc/halo2.iso)");
            return;
        };
        let disc = Disc(std::sync::Arc::new(std::sync::Mutex::new(std::fs::File::open(&path).unwrap())), 0);
        let mut movie = open_in_iso(disc, INTRO).unwrap();
        let info = movie.info().clone();
        eprintln!("{INTRO}: {info:?}");
        assert!(info.width > 0 && info.height > 0 && info.frames > 0);
        let fps = f64::from(info.fps_num) / f64::from(info.fps_den);
        assert!((10.0..=120.0).contains(&fps), "{fps} fps");
        let mut samples = 0;
        for _ in 0..30 {
            assert!(movie.step().unwrap());
            assert_eq!(movie.pixels().len(), (info.width * info.height * 4) as usize);
            samples += movie.audio().len();
        }
        if info.channels > 0 {
            assert!(samples > 0, "a second of the intro carried no sound");
            assert_eq!(samples % info.channels as usize, 0);
        }
    }
}
