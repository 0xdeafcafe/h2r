//! The headset's sound: `GET /audio` on the pose server streams the
//! game's final mixed output as raw PCM
//! (docs/extensions/game/vr-head-look.md, "Sound").
//!
//! Boot hands [`feed`] every block DirectSound's output renders
//! (`dsound::Output::tap_samples`): interleaved stereo `f32` at the
//! mixer's rate, after the mix and before the device, so desktop playback
//! is untouched. With a client attached the feed pushes the block into a
//! lock-free ring (`audio::sink`); with none it does nothing. The serving
//! thread wakes on each block and writes what the ring holds as one
//! frame, converted to `s16le`:
//!
//! | bytes | field |
//! |---|---|
//! | 4 | `seq`, u32 LE, rising by one a frame (wrapping) |
//! | 4 | `frames`, u32 LE, stereo frames that follow |
//! | `4 * frames` | s16le interleaved L R |
//!
//! The response head carries the format (`x-h2-rate`, `x-h2-channels`,
//! `x-h2-format`) and the body is not chunked. A block is 256 frames
//! (about 5 ms at 48 kHz), so a frame is a block or a few. A ring past
//! [`MAX_QUEUE_MS`] (a stalled client) drops its oldest audio down to
//! [`KEEP_MS`] before the next frame: the headset hears the present, late
//! audio is not queued up. The headset keeps its own jitter buffer
//! (ship/platform/quest/app/src/main/cpp/audio_buf.c) and smooths the rest,
//! so this cap is only a backstop above its own limit. The header's rate
//! is the rate of the tapped blocks (`Output::tap_rate`). A change of the mixer's rate ends the
//! connection; the client reconnects and reads the new rate.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use audio::sink::{Consumer, Producer, ring_with};

/// Channels on the wire.
pub const CHANNELS: usize = 2;
/// The ring holds this much audio, ms.
pub const RING_MS: u32 = 250;
/// A ring past this much audio drops down to [`KEEP_MS`], ms.
pub const MAX_QUEUE_MS: u32 = 150;
/// What a drop leaves, ms.
pub const KEEP_MS: u32 = 60;
/// A frame carries at most this much audio, ms.
pub const MAX_FRAME_MS: u32 = 20;
/// Bytes of a frame's header.
pub const HEADER: usize = 8;
/// How long the serving thread waits on the feed before it looks at
/// its ticket and the rate again.
const WAIT: Duration = Duration::from_millis(500);
/// How long a connection waits for the first block to know the rate.
const RATE_WAIT: Duration = Duration::from_secs(3);

/// The `/audio` response head for a stream at `rate`.
pub fn head(rate: u32) -> String {
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\n\
         x-h2-format: s16le\r\nx-h2-channels: {CHANNELS}\r\nx-h2-rate: {rate}\r\n\
         cache-control: no-store\r\nconnection: close\r\n\r\n"
    )
}

/// The mixer's rate as the feed last saw it; 0 before the first block.
static RATE: AtomicU32 = AtomicU32::new(0);
/// The rate the ring was built for.
static RING_RATE: AtomicU32 = AtomicU32::new(0);
/// Clients attached: the feed fills the ring only while one is.
static CLIENTS: AtomicU32 = AtomicU32::new(0);
/// The newest client's ticket; an older connection ends.
static TICKET: AtomicU64 = AtomicU64::new(0);
static PROD: Mutex<Option<Producer>> = Mutex::new(None);
static CONS: Mutex<Option<Consumer>> = Mutex::new(None);
/// Blocks fed, so a waiting server sees a new one.
static BLOCKS: Mutex<u64> = Mutex::new(0);
static BLOCK_READY: Condvar = Condvar::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Frames in `ms` at `rate`.
pub fn frames_of(rate: u32, ms: u32) -> usize {
    (u64::from(rate) * u64::from(ms) / 1000) as usize
}

/// One sample as s16, clamped to full scale; NaN is silence.
pub fn s16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// The tap's entry: one block of interleaved stereo `f32` at `rate`.
/// Cheap and non-blocking beyond uncontended locks; keeps nothing while
/// no client is attached.
pub fn feed(pcm: &[f32], rate: u32) {
    if rate == 0 {
        return;
    }
    RATE.store(rate, Ordering::Relaxed);
    if CLIENTS.load(Ordering::Acquire) == 0 {
        return;
    }
    {
        let mut prod = lock(&PROD);
        if prod.is_none() || RING_RATE.load(Ordering::Relaxed) != rate {
            // A first block, or a new rate: a new ring, its consumer
            // handed to the server.
            let (p, c) = ring_with(frames_of(rate, RING_MS), CHANNELS);
            *prod = Some(p);
            *lock(&CONS) = Some(c);
            RING_RATE.store(rate, Ordering::Relaxed);
        }
        if let Some(p) = prod.as_mut() {
            p.write(pcm);
        }
    }
    *lock(&BLOCKS) += 1;
    BLOCK_READY.notify_all();
}

/// Appends one frame to `out` from `cons`: at most [`MAX_FRAME_MS`] of
/// what is queued at `rate`, after dropping the stale past
/// [`MAX_QUEUE_MS`]. `seq` numbers the frame and rises. Returns the
/// frames written (0: nothing queued, `out` untouched).
pub fn take_frame(cons: &mut Consumer, rate: u32, seq: &mut u32, out: &mut Vec<u8>) -> usize {
    let mut scratch = Vec::new();
    let mut queued = cons.queued_frames();
    if queued > frames_of(rate, MAX_QUEUE_MS) {
        let drop = queued - frames_of(rate, KEEP_MS);
        scratch.resize(drop * CHANNELS, 0.0);
        cons.read(&mut scratch);
        queued -= drop;
    }
    let n = queued.min(frames_of(rate, MAX_FRAME_MS));
    if n == 0 {
        return 0;
    }
    scratch.clear();
    scratch.resize(n * CHANNELS, 0.0);
    cons.read(&mut scratch);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&(n as u32).to_le_bytes());
    out.extend(scratch.iter().flat_map(|&v| s16(v).to_le_bytes()));
    *seq = seq.wrapping_add(1);
    n
}

/// Serves one `/audio` connection until the client goes, a newer one
/// takes over, or the rate changes.
/// Ends every audio stream: each sees a newer ticket at its next block.
pub fn end_streams() {
    TICKET.fetch_add(1, Ordering::SeqCst);
}

pub fn serve(stream: &mut TcpStream) {
    let ticket = TICKET.fetch_add(1, Ordering::SeqCst) + 1;
    CLIENTS.fetch_add(1, Ordering::AcqRel);
    run(stream, ticket);
    CLIENTS.fetch_sub(1, Ordering::AcqRel);
}

fn wait_block(seen: &mut u64, timeout: Duration) {
    let guard = lock(&BLOCKS);
    let (guard, _) = BLOCK_READY
        .wait_timeout_while(guard, timeout, |n| *n == *seen)
        .unwrap_or_else(|e| e.into_inner());
    *seen = *guard;
}

fn run(stream: &mut TcpStream, ticket: u64) {
    // The old ring's audio is stale; start from the present.
    *lock(&PROD) = None;
    *lock(&CONS) = None;
    let mut seen = *lock(&BLOCKS);
    // The first block gives the rate (and builds the ring).
    let mut waited = Duration::ZERO;
    while lock(&CONS).is_none() {
        if waited >= RATE_WAIT || TICKET.load(Ordering::SeqCst) != ticket {
            let body = b"no audio output is running";
            let head = format!(
                "HTTP/1.1 503 Service Unavailable\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            _ = stream.write_all(head.as_bytes());
            _ = stream.write_all(body);
            return;
        }
        wait_block(&mut seen, Duration::from_millis(100));
        waited += Duration::from_millis(100);
    }
    let rate = RING_RATE.load(Ordering::Relaxed);
    if stream.write_all(head(rate).as_bytes()).and_then(|()| stream.flush()).is_err() {
        return;
    }
    let (mut seq, mut out) = (0u32, Vec::new());
    loop {
        if TICKET.load(Ordering::SeqCst) != ticket || RATE.load(Ordering::Relaxed) != rate {
            return;
        }
        out.clear();
        let wrote = match lock(&CONS).as_mut() {
            Some(cons) => take_frame(cons, rate, &mut seq, &mut out),
            None => return,
        };
        if wrote == 0 {
            wait_block(&mut seen, WAIT);
            continue;
        }
        if stream.write_all(&out).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;

    /// The statics are process-wide: one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    fn parse(bytes: &[u8]) -> Vec<(u32, Vec<i16>)> {
        let mut frames = Vec::new();
        let mut at = 0;
        while at + HEADER <= bytes.len() {
            let seq = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            let n = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
            at += HEADER;
            if at + n * 4 > bytes.len() {
                break; // a frame still arriving
            }
            let pcm = bytes[at..at + n * 4]
                .chunks(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            at += n * 4;
            frames.push((seq, pcm));
        }
        frames
    }

    #[test]
    fn a_frame_is_a_header_and_s16_pcm_with_a_rising_sequence() {
        let (mut p, mut c) = ring_with(4800, CHANNELS);
        p.write(&[0.0, 1.0, -1.0, 0.5, 2.0, -2.0]);
        let (mut seq, mut out) = (7, Vec::new());
        assert_eq!(take_frame(&mut c, 48_000, &mut seq, &mut out), 3);
        assert_eq!(seq, 8);
        let frames = parse(&out);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0, 7);
        assert_eq!(frames[0].1, vec![0, 32767, -32767, 16384, 32767, -32767]);
        // Nothing queued: nothing written, the sequence stays.
        out.clear();
        assert_eq!(take_frame(&mut c, 48_000, &mut seq, &mut out), 0);
        assert!(out.is_empty() && seq == 8);
    }

    #[test]
    fn a_frame_is_capped_and_a_stalled_ring_drops_its_oldest_audio() {
        let (mut p, mut c) = ring_with(48_000, CHANNELS);
        // 200 ms queued: past MAX_QUEUE_MS, so it drops to KEEP_MS, newest kept.
        let block: Vec<f32> = (0..9600).flat_map(|i| [i as f32 / 16000.0; 2]).collect();
        p.write(&block);
        let (mut seq, mut out) = (0, Vec::new());
        let n = take_frame(&mut c, 48_000, &mut seq, &mut out);
        // The frame is still at most MAX_FRAME_MS, taken from the kept tail.
        assert_eq!(n, frames_of(48_000, MAX_FRAME_MS));
        let keep = frames_of(48_000, KEEP_MS);
        let first = parse(&out)[0].1[0];
        assert_eq!(first, s16((9600 - keep) as f32 / 16000.0), "the newest {keep} frames are kept");
        // Drain the kept rest so the next check starts empty.
        while take_frame(&mut c, 48_000, &mut seq, &mut out) > 0 {}
        // Under the cap a frame is at most MAX_FRAME_MS.
        p.write(&vec![0.1; frames_of(48_000, 50) * 2]);
        out.clear();
        assert_eq!(take_frame(&mut c, 48_000, &mut seq, &mut out), frames_of(48_000, MAX_FRAME_MS));
    }

    #[test]
    fn s16_clamps_to_full_scale_and_silences_nan() {
        assert_eq!(s16(1.0), 32767);
        assert_eq!(s16(-1.0), -32767);
        assert_eq!(s16(5.0), 32767);
        assert_eq!(s16(-5.0), -32767);
        assert_eq!(s16(f32::INFINITY), 32767);
        assert_eq!(s16(f32::NEG_INFINITY), -32767);
        assert_eq!(s16(f32::NAN), 0);
        assert_eq!(s16(0.0), 0);
    }

    #[test]
    fn the_head_names_the_format() {
        let h = head(44_100);
        assert!(h.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(h.contains("x-h2-rate: 44100\r\n") && h.contains("x-h2-channels: 2\r\n"));
        assert!(h.contains("x-h2-format: s16le\r\n") && h.ends_with("\r\n\r\n"));
    }

    #[test]
    fn the_route_streams_what_the_feed_taps_and_nothing_with_no_client() {
        let _one = lock(&ONE);
        // No client: the feed keeps nothing.
        feed(&[0.5; 512], 48_000);
        assert!(lock(&PROD).is_none());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            serve(&mut s);
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let feeder = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                feed(&[0.25; 512], 48_000);
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        while got.len() < 4000 {
            let n = client.read(&mut buf).unwrap();
            assert!(n > 0, "closed early");
            got.extend_from_slice(&buf[..n]);
        }
        let split = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let head_text = String::from_utf8_lossy(&got[..split]).to_string();
        assert!(head_text.contains("x-h2-rate: 48000"), "{head_text}");
        let frames = parse(&got[split..]);
        assert!(!frames.is_empty());
        assert_eq!(frames[0].0, 0);
        for pair in frames.windows(2) {
            assert_eq!(pair[1].0, pair[0].0 + 1, "sequence rises by one");
        }
        assert!(frames.iter().flat_map(|f| &f.1).all(|&v| v == s16(0.25)));
        // The client goes: the next write fails and the server returns.
        drop(client);
        server.join().unwrap();
        stop.store(true, Ordering::Relaxed);
        feeder.join().unwrap();
        assert_eq!(CLIENTS.load(Ordering::Acquire), 0);
    }

    /// Connects a client, feeds `rate` blocks, returns the response head.
    fn head_for(rate: u32) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            serve(&mut s);
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let feeder = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                feed(&[0.25; 512], rate);
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let mut got = Vec::new();
        let mut buf = [0u8; 1024];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = client.read(&mut buf).unwrap();
            assert!(n > 0, "closed early");
            got.extend_from_slice(&buf[..n]);
        }
        drop(client);
        server.join().unwrap();
        stop.store(true, Ordering::Relaxed);
        feeder.join().unwrap();
        String::from_utf8_lossy(&got).to_string()
    }

    #[test]
    fn the_rate_in_the_head_is_the_rate_the_tap_fed() {
        let _one = lock(&ONE);
        for rate in [44_100, 48_000] {
            let h = head_for(rate);
            assert!(h.contains(&format!("x-h2-rate: {rate}\r\n")), "{rate}: {h}");
        }
    }
}
