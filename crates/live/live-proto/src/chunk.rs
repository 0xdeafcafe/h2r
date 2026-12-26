//! Recorded frame chunks (docs/live/web/replay-fidelity.md, "Recording: chunks
//! in the blob store"; docs/live/live-server/api/live-api.md, "Frame chunks").
//!
//! The server records a game's frames as immutable chunks of about
//! [`CHUNK_TICKS`] game ticks (ten seconds): every frame the live stream
//! sent in that span, packed as one stream (a keyframe, then deltas;
//! [`crate::pack`]) and coded whole. Each chunk is one blob; its
//! [`ChunkMeta`] goes in the log as a server-signed `FrameChunk` event, so
//! the game's chunk list is its index and a seek is one index read plus one
//! chunk fetch.
//!
//! New chunks are runs (codec 2): a key and then one range-coded stream of
//! deltas. Codecs 0 and 1 hold a container of packed records of any
//! version, and recordings made with them are read for good.
//!
//! ```text
//! magic     "H2CK"
//! format    u8, 1
//! codec     u8: 0 stored, 1 raw deflate (RFC 1951), 2 runs
//! raw len   LEB128: the container's length before the codec; the runs'
//! frames    LEB128
//! from tick LEB128: the first frame's
//! to tick   LEB128: the last frame's
//! body      the codec's bytes of a container (crate::pack::push_record),
//!           or runs (crate::pack::RunWriter)
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::game::Frame;
use crate::pack;

/// The `FrameChunk` event type (stream `game-<id>`, written by the server).
pub const FRAME_CHUNK: &str = "FrameChunk";

/// A chunk spans the game ticks of one aligned window this long (ten
/// seconds at 30 ticks a second): a frame whose tick is in the next window
/// starts a new chunk. Ten seconds bounds a seek to one chunk and decoding
/// at most 150 frames.
pub const CHUNK_TICKS: u64 = 300;

/// The deflate level codec 1 chunks were written with.
const DEFLATE_LEVEL: u32 = 6;

/// The most bytes a chunk inflates to: well past any ten seconds of
/// frames, and a bound on what a hostile blob can make a reader allocate.
pub const MAX_RAW: usize = 16 << 20;

/// The most frames a chunk of runs says it has: a frame where nothing
/// changes costs almost nothing, so the bytes do not bound them.
pub const MAX_FRAMES: u64 = 1 << 16;

const MAGIC: &[u8; 4] = b"H2CK";
const FORMAT: u8 = 1;

/// How a chunk's body is coded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    /// A container of packed records.
    Stored,
    /// One in raw deflate: the browser's `DecompressionStream("deflate-raw")`.
    Deflate,
    /// Runs of version 9 ([`pack::RunWriter`]), which deflate does not
    /// make smaller.
    Runs,
}

impl Codec {
    fn byte(self) -> u8 {
        match self {
            Codec::Stored => 0,
            Codec::Deflate => 1,
            Codec::Runs => 2,
        }
    }

    fn of(b: u8) -> Option<Self> {
        match b {
            0 => Some(Codec::Stored),
            1 => Some(Codec::Deflate),
            2 => Some(Codec::Runs),
            _ => None,
        }
    }
}

/// A chunk's entry in the game's index: the `FrameChunk` event's data.
/// Everything a reader needs to pick chunks without opening them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkMeta {
    /// The first and last frame's game tick.
    pub from_tick: u64,
    pub to_tick: u64,
    pub frames: u32,
    /// The blob's length and SHA-256 (hex): the signature on the event
    /// covers the hash, so the chunk is verifiable.
    pub bytes: u64,
    pub sha256: String,
    pub codec: Codec,
    /// The container's length before the codec, or the runs' own.
    pub raw_bytes: u64,
    /// The packed frame versions inside, ascending: a reader that knows
    /// none of them need not fetch the chunk.
    pub versions: Vec<u8>,
    /// Every player index any frame lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub players: Vec<u32>,
    /// Frames that carry a `cut` (a campaign revert or restart): their
    /// ticks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<u64>,
    /// Hits and players' shots across the frames.
    #[serde(default)]
    pub hits: u32,
    #[serde(default)]
    pub shots: u32,
}

/// A finished chunk: the blob and its index entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub meta: ChunkMeta,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChunkError {
    #[error("not a frame chunk")]
    Magic,
    #[error("frame chunk format {0} is not supported")]
    Format(u8),
    #[error("frame chunk codec {0} is not supported")]
    Codec(u8),
    #[error("frame chunk ends early")]
    Short,
    #[error("frame chunk: {0}")]
    Bad(&'static str),
    #[error("{0}")]
    Pack(#[from] pack::PackError),
}

type Result<T> = std::result::Result<T, ChunkError>;

/// The chunk being filled.
struct Open {
    game_id: String,
    runs: pack::RunWriter,
    from_tick: u64,
    to_tick: u64,
    frames: u32,
    players: BTreeSet<u32>,
    cuts: Vec<u64>,
    hits: u32,
    shots: u32,
}

/// Cuts one game's frames into chunks as they arrive. No timer: a chunk
/// closes when a frame lands in the next window ([`ChunkWriter::push`]) or
/// when the game ends ([`ChunkWriter::finish`]).
pub struct ChunkWriter {
    span: u64,
    open: Option<Open>,
}

impl Default for ChunkWriter {
    fn default() -> Self {
        Self::new(CHUNK_TICKS)
    }
}

impl ChunkWriter {
    /// Chunks of `span` ticks (at least 1).
    pub fn new(span: u64) -> Self {
        ChunkWriter {
            span: span.max(1),
            open: None,
        }
    }

    /// Whether frames are waiting for [`ChunkWriter::finish`].
    pub fn is_empty(&self) -> bool {
        self.open.is_none()
    }

    /// Whether `frame` would be the first of a chunk: nothing is open, or
    /// it closes the open one.
    pub fn starts_chunk(&self, frame: &Frame) -> bool {
        self.open.as_ref().is_none_or(|o| self.closes(o, frame))
    }

    fn closes(&self, o: &Open, frame: &Frame) -> bool {
        frame.tick / self.span != o.from_tick / self.span
            || frame.tick < o.to_tick
            || frame.game_id != o.game_id
    }

    /// Adds a frame. Returns the chunk it closed, if it is the first of a
    /// new window (or of another game, or its tick went back). A frame
    /// that does not pack is skipped, as the live stream skips it.
    pub fn push(&mut self, frame: &Frame) -> Option<Chunk> {
        self.push_with_machine_baseline(frame, None, false)
    }

    /// Supplies the current travel for any key the runs need, including an
    /// unexpected one when a string table fills up. `reset` asks for a key.
    pub fn push_with_machine_baseline(
        &mut self,
        frame: &Frame,
        baseline: Option<&BTreeMap<u16, crate::game::MachinePosition>>,
        reset: bool,
    ) -> Option<Chunk> {
        let closes = self.open.as_ref().is_some_and(|o| self.closes(o, frame));
        let done = if closes { self.finish() } else { None };
        let open = self.open.get_or_insert_with(|| Open {
            game_id: frame.game_id.clone(),
            runs: pack::RunWriter::default(),
            from_tick: frame.tick,
            to_tick: frame.tick,
            frames: 0,
            players: BTreeSet::new(),
            cuts: Vec::new(),
            hits: 0,
            shots: 0,
        });
        match open.runs.push(frame, baseline, reset) {
            Ok(()) => {
                if open.frames == 0 {
                    open.from_tick = frame.tick;
                }
                open.to_tick = frame.tick;
                open.frames += 1;
                open.players.extend(frame.players.iter().map(|p| p.index));
                if frame.cut.is_some() {
                    open.cuts.push(frame.tick);
                }
                open.hits = open.hits.saturating_add(frame.hits.len() as u32);
                let shots: u32 = frame.players.iter().filter_map(|p| p.shots).sum();
                open.shots = open.shots.saturating_add(shots);
            }
            Err(_) => {
                if open.frames == 0 {
                    self.open = None;
                }
            }
        }
        done
    }

    /// Closes the open chunk, if it holds a frame.
    pub fn finish(&mut self) -> Option<Chunk> {
        let o = self.open.take()?;
        if o.frames == 0 {
            return None;
        }
        let body = o.runs.finish();
        let bytes = blob(
            Codec::Runs,
            body.len(),
            u64::from(o.frames),
            o.from_tick,
            o.to_tick,
            &body,
        );
        let meta = ChunkMeta {
            from_tick: o.from_tick,
            to_tick: o.to_tick,
            frames: o.frames,
            bytes: bytes.len() as u64,
            sha256: crate::sign::hex(&Sha256::digest(&bytes)),
            codec: Codec::Runs,
            raw_bytes: body.len() as u64,
            versions: vec![pack::LIVE_VERSION],
            players: o.players.into_iter().collect(),
            cuts: o.cuts,
            hits: o.hits,
            shots: o.shots,
        };
        Some(Chunk { meta, bytes })
    }
}

/// A chunk: the header, then the coded body.
fn blob(codec: Codec, raw: usize, frames: u64, from: u64, to: u64, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(body.len() + 32);
    bytes.extend_from_slice(MAGIC);
    bytes.push(FORMAT);
    bytes.push(codec.byte());
    for v in [raw as u64, frames, from, to] {
        leb128(&mut bytes, v);
    }
    bytes.extend_from_slice(body);
    bytes
}

/// Raw deflate; `None` only if the encoder fails (it does not on a `Vec`).
fn deflate(raw: &[u8]) -> Option<Vec<u8>> {
    let mut z = flate2::write::DeflateEncoder::new(
        Vec::with_capacity(raw.len() / 2),
        flate2::Compression::new(DEFLATE_LEVEL),
    );
    z.write_all(raw).ok()?;
    z.finish().ok()
}

fn leb128(out: &mut Vec<u8>, mut n: u64) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn read_leb128(bytes: &mut &[u8]) -> Result<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (&b, rest) = bytes.split_first().ok_or(ChunkError::Short)?;
        *bytes = rest;
        n |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(n);
        }
    }
    Err(ChunkError::Bad("length too long"))
}

/// A chunk's header, read without inflating its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub codec: Codec,
    pub raw_bytes: u64,
    pub frames: u64,
    pub from_tick: u64,
    pub to_tick: u64,
}

/// The header and the coded body.
pub fn header(bytes: &[u8]) -> Result<(Header, &[u8])> {
    let rest = bytes.strip_prefix(MAGIC).ok_or(ChunkError::Magic)?;
    let (&format, rest) = rest.split_first().ok_or(ChunkError::Short)?;
    if format != FORMAT {
        return Err(ChunkError::Format(format));
    }
    let (&codec, mut rest) = rest.split_first().ok_or(ChunkError::Short)?;
    let codec = Codec::of(codec).ok_or(ChunkError::Codec(codec))?;
    let raw_bytes = read_leb128(&mut rest)?;
    let frames = read_leb128(&mut rest)?;
    let from_tick = read_leb128(&mut rest)?;
    let to_tick = read_leb128(&mut rest)?;
    if raw_bytes > MAX_RAW as u64 {
        return Err(ChunkError::Bad("too large"));
    }
    Ok((
        Header {
            codec,
            raw_bytes,
            frames,
            from_tick,
            to_tick,
        },
        rest,
    ))
}

/// Every frame in the chunk, in order, with what its packed form says of
/// it. A chunk of any codec reads, whatever wrote it.
pub fn decoded(bytes: &[u8]) -> Result<Vec<pack::Decoded>> {
    let (h, body) = header(bytes)?;
    let raw = match h.codec {
        Codec::Runs => {
            if body.len() as u64 != h.raw_bytes {
                return Err(ChunkError::Bad("length does not match"));
            }
            if h.frames > MAX_FRAMES {
                return Err(ChunkError::Bad("too large"));
            }
            return Ok(pack::read_runs(body, h.frames)?);
        }
        Codec::Stored => body.to_vec(),
        Codec::Deflate => {
            let mut raw = Vec::with_capacity(h.raw_bytes as usize);
            flate2::read::DeflateDecoder::new(body)
                .take(h.raw_bytes + 1)
                .read_to_end(&mut raw)
                .map_err(|_| ChunkError::Bad("deflate"))?;
            raw
        }
    };
    if raw.len() as u64 != h.raw_bytes {
        return Err(ChunkError::Bad("length does not match"));
    }
    let mut d = pack::Decoder::new();
    pack::records(&raw).map(|r| Ok(d.decode(r?)?)).collect()
}

/// Every frame in the chunk, in order.
pub fn frames(bytes: &[u8]) -> Result<Vec<Frame>> {
    Ok(decoded(bytes)?.into_iter().map(|d| d.frame).collect())
}

/// A chunk as older servers wrote them, of an existing container (records
/// packed as one stream), for tests and the golden vectors.
#[doc(hidden)]
pub fn seal(container: &[u8], frames: u64, from_tick: u64, to_tick: u64, codec: Codec) -> Vec<u8> {
    let body = match codec {
        Codec::Deflate => deflate(container).expect("deflates"),
        _ => container.to_vec(),
    };
    blob(codec, container.len(), frames, from_tick, to_tick, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples;

    fn chunks(frames: &[Frame]) -> Vec<Chunk> {
        let mut w = ChunkWriter::default();
        let mut out: Vec<Chunk> = frames.iter().filter_map(|f| w.push(f)).collect();
        out.extend(w.finish());
        out
    }

    fn quantized(frames: &[Frame]) -> Vec<Frame> {
        frames.iter().map(|f| pack::quantize(f).unwrap()).collect()
    }

    #[test]
    fn chunks_hold_every_frame_in_order_and_cut_on_aligned_windows() {
        let frames = samples::multiplayer(450);
        let got = chunks(&frames);
        // Ticks 9000..9898 at 2 a frame: windows 9000, 9300, 9600.
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].meta.from_tick, 9000);
        assert_eq!(got[0].meta.to_tick, 9298);
        assert_eq!(got[0].meta.frames, 150);
        assert_eq!(got[2].meta.to_tick, 9898);
        let mut decoded = Vec::new();
        for c in &got {
            assert_eq!(c.meta.bytes, c.bytes.len() as u64);
            assert_eq!(c.meta.sha256, crate::sign::hex(&Sha256::digest(&c.bytes)));
            assert_eq!(c.meta.versions, vec![pack::LIVE_VERSION]);
            assert_eq!(c.meta.codec, Codec::Runs);
            assert_eq!(c.meta.players, (0..16).collect::<Vec<u32>>());
            let (h, _) = header(&c.bytes).unwrap();
            assert_eq!((h.from_tick, h.to_tick), (c.meta.from_tick, c.meta.to_tick));
            assert_eq!(h.frames, u64::from(c.meta.frames));
            decoded.extend(super::frames(&c.bytes).unwrap());
        }
        assert_eq!(decoded, quantized(&frames));
    }

    #[test]
    fn a_tick_going_back_or_another_game_closes_the_chunk() {
        let mut frames = samples::multiplayer(6);
        frames[3].tick = frames[1].tick;
        frames[5].game_id = "0".repeat(32);
        let got = chunks(&frames);
        assert_eq!(
            got.iter().map(|c| c.meta.frames).collect::<Vec<_>>(),
            vec![3, 2, 1]
        );
    }

    #[test]
    fn cuts_hits_and_shots_are_counted() {
        let mut frames = samples::campaign(20);
        frames[7].cut = Some(12);
        let got = chunks(&frames);
        let all: Vec<u64> = got.iter().flat_map(|c| c.meta.cuts.clone()).collect();
        assert_eq!(all, vec![frames[7].tick]);
        let hits: u32 = frames.iter().map(|f| f.hits.len() as u32).sum();
        assert_eq!(got.iter().map(|c| c.meta.hits).sum::<u32>(), hits);
    }

    #[test]
    fn bad_chunks_are_refused() {
        let good = chunks(&samples::multiplayer(4)).remove(0).bytes;
        assert_eq!(frames(b"nope").unwrap_err(), ChunkError::Magic);
        let mut format = good.clone();
        format[4] = 9;
        assert_eq!(frames(&format).unwrap_err(), ChunkError::Format(9));
        let mut codec = good.clone();
        codec[5] = 7;
        assert_eq!(frames(&codec).unwrap_err(), ChunkError::Codec(7));
        assert!(frames(&good[..good.len() - 3]).is_err());
        // A header that claims more than MAX_RAW.
        let mut huge = b"H2CK\x01\x01".to_vec();
        leb128(&mut huge, MAX_RAW as u64 + 1);
        huge.extend_from_slice(&[1, 0, 0]);
        assert_eq!(frames(&huge).unwrap_err(), ChunkError::Bad("too large"));
        // Runs that say they hold more frames than a chunk can.
        let (_, body) = header(&good).unwrap();
        let many = blob(Codec::Runs, body.len(), MAX_FRAMES + 1, 1, 2, body);
        assert_eq!(frames(&many).unwrap_err(), ChunkError::Bad("too large"));
        let short = blob(Codec::Runs, body.len() + 1, 4, 1, 2, body);
        assert!(matches!(frames(&short), Err(ChunkError::Bad(_))));
    }

    /// `src` as one packed stream of `version`.
    fn container(src: &[Frame], version: u8) -> Vec<u8> {
        let mut e = pack::Encoder::with_version(0, u64::MAX, version).unwrap();
        let mut out = Vec::new();
        for f in src {
            pack::push_record(&mut out, &e.encode(f).unwrap().0);
        }
        out
    }

    #[test]
    fn chunks_of_the_older_codecs_read_too() {
        let src = samples::multiplayer(5);
        let (from, to) = (src[0].tick, src[4].tick);
        for version in 7..=pack::LIVE_VERSION {
            let raw = container(&src, version);
            for codec in [Codec::Stored, Codec::Deflate] {
                let bytes = seal(&raw, 5, from, to, codec);
                assert_eq!(header(&bytes).unwrap().0.codec, codec);
                assert_eq!(frames(&bytes).unwrap(), quantized(&src));
            }
        }
    }

    /// The golden chunk `web/test/fixtures/pack/v9-chunk.bin`: the TypeScript
    /// reader must read it into `v9-chunk.json`'s frames.
    /// `H2_UPDATE_GOLDEN=1` writes them.
    #[test]
    fn golden_chunk_matches_the_writer() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../web/test/fixtures/pack");
        let mut src = samples::multiplayer_30hz(20, 0.02);
        // Two runs: the second starts at a cut.
        src[12].cut = Some(40);
        let got = chunks(&src).remove(0);
        let json = serde_json::to_string_pretty(&frames(&got.bytes).unwrap()).unwrap() + "\n";
        if std::env::var_os("H2_UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("v9-chunk.bin"), &got.bytes).unwrap();
            std::fs::write(dir.join("v9-chunk.json"), &json).unwrap();
        }
        assert_eq!(
            std::fs::read(dir.join("v9-chunk.bin")).ok().as_deref(),
            Some(&got.bytes[..]),
            "v9-chunk.bin is stale: run with H2_UPDATE_GOLDEN=1"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("v9-chunk.json")).ok(),
            Some(json),
            "v9-chunk.json is stale"
        );
    }

    /// Chunks as they were recorded: the TypeScript tests read the same files.
    #[test]
    fn chunks_of_older_versions_still_decode() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../web/test/fixtures/pack");
        for name in ["v6-chunk", "v7-chunk"] {
            let bin = std::fs::read(dir.join(format!("{name}.bin"))).unwrap();
            let json = std::fs::read(dir.join(format!("{name}.json"))).unwrap();
            let expected: Vec<Frame> = serde_json::from_slice(&json).unwrap();
            assert_eq!(frames(&bin).unwrap(), expected, "{name}");
        }
    }

    /// Bytes a minute of play stored as chunks against the budgets of
    /// docs/live/web/replay-fidelity-spectator.md ("Compression"), beside
    /// the same frames in the older codec, and the time to encode and decode
    /// a chunk. `cargo test -p live-proto --release
    /// chunk::tests::chunk_sizes_per_minute -- --nocapture` prints them.
    #[test]
    fn chunk_sizes_per_minute() {
        use std::time::Instant;
        // 15 frames a second: 900 a minute; three minutes. The jitter is
        // what a real player's odd tick strays from the curve, in units.
        for (name, frames, budget, held) in [
            ("16 players, 15 Hz", samples::multiplayer(2700), 100.0, true),
            (
                "16 players, 30 Hz",
                samples::multiplayer_30hz(2700, 0.0),
                100.0,
                true,
            ),
            (
                "16 players, 30 Hz, 5 mm",
                samples::multiplayer_30hz(2700, 0.005),
                100.0,
                false,
            ),
            (
                "16 players, 30 Hz, 2 cm",
                samples::multiplayer_30hz(2700, 0.02),
                100.0,
                false,
            ),
            ("campaign, 60 actors", samples::campaign(2700), 120.0, false),
        ] {
            let kb = |bytes: usize| bytes as f64 / 3.0 / 1000.0;
            let each = |start: Instant, n: usize| start.elapsed().as_secs_f64() * 1e6 / n as f64;
            let start = Instant::now();
            let got = chunks(&frames);
            let encode_us = each(start, got.len());
            let stored = kb(got.iter().map(|c| c.bytes.len()).sum());
            let start = Instant::now();
            let read: Vec<Frame> = got
                .iter()
                .flat_map(|c| super::frames(&c.bytes).unwrap())
                .collect();
            let decode_us = each(start, got.len());
            assert_eq!(read, quantized(&frames), "{name}");

            let mut older = Vec::new();
            for version in [7, pack::LIVE_VERSION] {
                let raw = frames
                    .chunk_by(|a, b| a.tick / CHUNK_TICKS == b.tick / CHUNK_TICKS)
                    .map(|f| container(f, version));
                older.push(kb(raw
                    .map(|c| deflate(&c).unwrap().len().min(c.len()))
                    .sum()));
            }
            println!(
                "{name}: {stored:.1} KB/min against {budget:.0} ({:.2}x); older codec {:.1} on v7, \
                 {:.1} on v9; {} chunks, encode {encode_us:.0} us, decode {decode_us:.0} us each",
                stored / budget,
                older[0],
                older[1],
                got.len(),
            );
            assert!(stored < older[1], "{name}: {stored} KB/min");
            assert!(!held || stored <= budget, "{name}: {stored} KB/min");
        }
    }
}
