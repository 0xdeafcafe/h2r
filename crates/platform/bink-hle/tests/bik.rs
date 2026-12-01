//! The `.bik` source (src/bik.rs): a made-up container's header always,
//! and the retail disc's movies when the disc is here (`H2_ISO`,
//! `H2_DISC` or `disc/halo2.iso` above the crate; the test passes with a
//! note when there is none). The disc is read in place; nothing of it is
//! copied or kept.

use bink_hle::{BikOpener, BikSource, BinkHle, FirstOf, MovieOpenError, MovieSource, ReadSeek, SyntheticDecoder};
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// A Bink 1 container with `frames` frames of `w` x `h`, one stereo
/// 44.1 kHz track, and each frame's packet an empty sound block and
/// `video` bytes.
fn container(sig: &[u8; 4], frames: u32, w: u32, h: u32, video: usize) -> Vec<u8> {
    let tracks = 1u32;
    let head = 44 + tracks as usize * 12 + (frames as usize + 1) * 4;
    let packet = 4 + video;
    let size = head + frames as usize * packet;
    let mut b = Vec::new();
    b.extend(sig);
    b.extend((size as u32 - 8).to_le_bytes());
    b.extend(frames.to_le_bytes());
    b.extend((packet as u32).to_le_bytes());
    b.extend(frames.to_le_bytes());
    for v in [w, h, 30000, 1001, 0, tracks] {
        b.extend(v.to_le_bytes());
    }
    b.extend(0u32.to_le_bytes()); // max audio packet
    b.extend(44100u16.to_le_bytes());
    b.extend(0x2000u16.to_le_bytes()); // stereo, RDFT
    b.extend(0u32.to_le_bytes()); // track id
    for i in 0..=frames {
        let at = (head + i as usize * packet) as u32;
        b.extend((if i == 0 { at | 1 } else { at }).to_le_bytes());
    }
    assert_eq!(b.len(), head);
    for _ in 0..frames {
        b.extend(0u32.to_le_bytes());
        b.extend(std::iter::repeat_n(0u8, video));
    }
    b
}

fn bytes(data: Vec<u8>) -> BikOpener {
    let data: Arc<[u8]> = data.into();
    Arc::new(move || Ok(Box::new(Cursor::new(Arc::clone(&data))) as Box<dyn ReadSeek>))
}

#[test]
fn a_bik_header_opens_without_reading_a_frame() {
    let source = BikSource::new().with("INTRO_60", bytes(container(b"BIKi", 3, 32, 16, 8)));
    assert_eq!(source.names(), ["intro_60"]);
    assert_eq!(source.to_string(), "1 from the disc: intro_60");
    let mut s = source.try_open("Intro_60").expect("the header parses");
    let info = s.info();
    assert_eq!((info.width, info.height, info.frames), (32, 16, 3));
    assert_eq!((info.fps_num, info.fps_den), (30000, 1001));
    let audio = s.audio_info().expect("the track");
    assert_eq!((audio.sample_rate, audio.channels), (44100, 2));
    // An empty sound block holds no samples: the track ends.
    let mut pcm = [0i16; 64];
    assert_eq!(s.read_audio(&mut pcm), 0);
    assert!(s.rewind_audio());
    // Out of range, or the wrong buffer: nothing.
    let mut px = vec![7u8; 32 * 16 * 4];
    assert!(!s.decode(3, &mut px));
    assert!(!s.decode(0, &mut px[..8]));
    assert!(px.iter().all(|&b| b == 7));
    assert!(matches!(source.try_open("credits_60"), Err(MovieOpenError::Unavailable)));
}

#[test]
fn a_truncated_or_foreign_header_is_refused() {
    let whole = container(b"BIKi", 3, 32, 16, 8);
    for cut in [0, 3, 20, 50] {
        let source = BikSource::new().with("m", bytes(whole[..cut].to_vec()));
        assert!(matches!(source.try_open("m"), Err(MovieOpenError::Decoder(_))), "cut at {cut}");
    }
    // Bink 2 is another codec.
    let source = BikSource::new().with("m", bytes(container(b"KB2g", 3, 32, 16, 8)));
    assert!(matches!(source.try_open("m"), Err(MovieOpenError::Decoder(_))));
    // An opener that fails is a decoder error, not a panic.
    let source = BikSource::new().with("m", Arc::new(|| Err(io::Error::other("gone"))));
    assert!(matches!(source.try_open("m"), Err(MovieOpenError::Decoder(_))));
}

#[test]
fn the_disc_comes_first_and_a_transcode_after() {
    let disc: Arc<dyn MovieSource> = Arc::new(BikSource::new().with("intro_60", bytes(container(b"BIKi", 2, 32, 16, 8))));
    let info = bink_hle::StreamInfo { width: 8, height: 8, frames: 9, fps_num: 30, fps_den: 1 };
    struct Any(SyntheticDecoder);
    impl MovieSource for Any {
        fn open(&self, _name: &str) -> Option<Box<dyn bink_hle::MovieStream>> {
            bink_hle::MovieDecoder::open(&self.0, Path::new("-"))
        }
    }
    let other: Arc<dyn MovieSource> = Arc::new(Any(SyntheticDecoder { info, audio: None }));
    let both = FirstOf(vec![disc, other]);
    assert_eq!(both.try_open("intro_60").unwrap().info().frames, 2);
    assert_eq!(both.try_open("credits_60").unwrap().info().frames, 9);
}

// --- The retail disc -----------------------------------------------------

/// `$H2_ISO`, else `$H2_DISC` (the disc tier's), else the first
/// `disc/halo2.iso` above this crate.
fn iso() -> Option<PathBuf> {
    for var in ["H2_ISO", "H2_DISC"] {
        if let Some(p) = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_file()) {
            return Some(p);
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|d| d.join("disc/halo2.iso"))
        .find(|p| p.is_file())
}

/// Bytes read through every reader an opener made, and the reads.
#[derive(Clone, Default)]
struct Counted(Arc<AtomicU64>, Arc<AtomicU64>);

struct CountingReader<R> {
    inner: R,
    read: Counted,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.0.fetch_add(n as u64, Ordering::Relaxed);
        self.read.1.fetch_add(1, Ordering::Relaxed);
        Ok(n)
    }
}

impl<R: Seek> Seek for CountingReader<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

/// Movie `name`'s place in the image: (offset, length).
fn extent(iso: &Path, name: &str) -> (u64, u64) {
    let mut x = xiso::Xiso::open(io::BufReader::new(std::fs::File::open(iso).unwrap())).unwrap();
    let e = x.find(&format!("/bink/{name}.bik")).unwrap();
    (x.partition_offset() + u64::from(e.sector) * xiso::SECTOR, u64::from(e.size))
}

fn counted_source(iso: &Path, name: &str, count: &Counted) -> BikSource {
    let (offset, len) = extent(iso, name);
    let (path, count) = (iso.to_path_buf(), count.clone());
    BikSource::new().with(
        name,
        Arc::new(move || {
            let file = std::fs::File::open(&path)?;
            let region = bink_hle::Region::new(file, offset, len);
            Ok(Box::new(CountingReader { inner: region, read: count.clone() }) as Box<dyn ReadSeek>)
        }),
    )
}

/// What ten seconds of a movie read, as the player reads it: each frame's
/// picture, and the sound kept half a second ahead in 10 ms packets
/// (`playback.rs`, `Slot::feed`). Each read here is one `read_at` of the
/// browser's disc reader unless its block cache has the bytes
/// (docs/runtime/web-runtime/web-content.md, "The disc and the host
/// readers"). On the retail disc: 816 reads for 300 frames of either
/// movie (82 a second), 634 KiB a second of `intro_60` and 1039 of
/// `attract_60`; opening them reads the frame index in 570 and 3602
/// reads.
#[test]
fn retail_playback_reads_a_packet_a_frame_and_the_sound_twice() {
    let Some(iso) = iso() else {
        eprintln!("SKIPPED: no disc (set H2_ISO)");
        return;
    };
    for name in ["intro_60", "attract_60"] {
        let read = Counted::default();
        let mut s = counted_source(&iso, name, &read).try_open(name).unwrap();
        let info = s.info();
        let (opened_bytes, opened_reads) = (read.0.load(Ordering::Relaxed), read.1.load(Ordering::Relaxed));
        let frames = 300u32;
        let mut px = vec![0u8; (info.width * info.height * 4) as usize];
        let mut pcm = vec![0i16; 441 * 2];
        let mut queued = 0u64;
        let t = std::time::Instant::now();
        for i in 0..frames {
            assert!(s.decode(i, &mut px), "{name}: frame {i}");
            let played = u64::from(i) * 44100 * u64::from(info.fps_den) / u64::from(info.fps_num);
            while queued < played + 44100 / 2 {
                let n = s.read_audio(&mut pcm);
                assert!(n > 0, "{name}: sound at frame {i}");
                queued += n as u64;
            }
        }
        let spent = t.elapsed();
        let bytes = read.0.load(Ordering::Relaxed) - opened_bytes;
        let reads = read.1.load(Ordering::Relaxed) - opened_reads;
        let seconds = f64::from(frames) * f64::from(info.fps_den) / f64::from(info.fps_num);
        eprintln!(
            "{name}: {frames} frames ({seconds:.1} s): {reads} reads ({:.0}/s), {} KiB ({:.0} KiB/s); open {opened_reads} reads; decode {:.2} ms a frame",
            reads as f64 / seconds,
            bytes / 1024,
            bytes as f64 / 1024.0 / seconds,
            spent.as_secs_f64() * 1000.0 / f64::from(frames),
        );
        // One read for each picture's packet, two for each sound packet
        // (its length, then its bytes).
        assert!(reads <= u64::from(frames) * 3 + 60, "{name}: {reads} reads for {frames} frames");
    }
}

#[test]
fn retail_movies_decode_from_the_disc_a_frame_at_a_time() {
    let Some(iso) = iso() else {
        eprintln!("SKIPPED: no disc (set H2_ISO)");
        return;
    };
    for name in ["intro_60", "attract_60"] {
        let (_, len) = extent(&iso, name);
        let read = Counted::default();
        let source = counted_source(&iso, name, &read);
        let mut s = source.try_open(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let info = s.info();
        eprintln!("{name}: {len} bytes, {info:?}, sound {:?}", s.audio_info());
        assert_eq!((info.width, info.height), (640, 480), "{name}");
        // 29.97 fps: the header says 2997/100.
        assert_eq!((info.fps_num, info.fps_den), (2997, 100), "{name}");
        assert!(info.frames > 300, "{name}: {} frames", info.frames);
        let audio = s.audio_info().expect("a sound track");
        assert_eq!((audio.sample_rate, audio.channels), (44100, 2), "{name}");

        let mut first = vec![0u8; 640 * 480 * 4];
        let mut px = vec![0u8; 640 * 480 * 4];
        assert!(s.decode(0, &mut first), "{name}: frame 0");
        let t = std::time::Instant::now();
        let mut differs = false;
        for i in 1..=30 {
            assert!(s.decode(i, &mut px), "{name}: frame {i}");
            differs |= px != first;
        }
        eprintln!("{name}: frames 1..=30 in {:?}", t.elapsed());
        assert!(px.chunks_exact(4).all(|p| p[3] == 0xff), "{name}: opaque");
        let lit = px.chunks_exact(4).filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8).count();
        eprintln!("{name}: frame 30 has {lit} lit pixels of {}", 640 * 480);
        assert!(differs, "{name}: the picture moves");

        // A second of sound comes out, not silence.
        let mut pcm = vec![0i16; 44100 * 2];
        let mut got = 0;
        while got < 44100 {
            let n = s.read_audio(&mut pcm[got * 2..]);
            if n == 0 {
                break;
            }
            got += n;
        }
        assert_eq!(got, 44100, "{name}: a second of sound");
        let loud = pcm.iter().filter(|v| v.unsigned_abs() > 64).count();
        eprintln!("{name}: {loud} of {} samples above -54 dB", pcm.len());
        assert!(loud > 1000, "{name}: the sound is not silence");

        // Streamed: the header, 31 frames and a second of sound, not the
        // movie.
        let bytes = read.0.load(Ordering::Relaxed);
        eprintln!("{name}: {bytes} of {len} bytes read");
        assert!(bytes < len / 4, "{name}: read {bytes} of {len}");

        // Dropped frames: a jump ahead decodes on from the last key frame.
        assert!(s.decode(300, &mut px), "{name}: frame 300");

        // A rewind decodes the same picture again, and the sound restarts.
        assert!(s.decode(0, &mut px), "{name}: frame 0 again");
        assert!(px == first, "{name}: frame 0 is the same after a rewind");
        assert!(s.rewind_audio());
        let mut again = vec![0i16; 4410 * 2];
        assert_eq!(s.read_audio(&mut again), 4410);
        assert_eq!(again[..], pcm[..4410 * 2], "{name}: the sound restarts at its start");
    }

    // The player opens it as BinkOpen would, through a disc region.
    let (offset, len) = extent(&iso, "attract_60");
    let source = BikSource::new().with_region("attract_60", &iso, offset, len);
    let hle = BinkHle::new(Some(Arc::new(source)));
    hle.prepare("d:\\bink\\attract_60.bik").expect("the attract movie's first frame");
}
