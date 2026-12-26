//! Negotiated live records, versions 8 and 9. Every key holds a complete v7
//! key, which seeds the prediction columns. Probability tables always start
//! from the same priors.
//!
//! Version 9 is version 8 with one more section after a frame's lists
//! ([`extras`]): a key puts its v7 key's length before it and the section
//! after it, a delta carries the section on its own range stream.
use super::*;
mod columns;
mod extras;
mod literals;
mod projection;
mod range;
mod run;
use columns::{History, META, Symbols};
use extras::Extras;
use literals::*;
use range::{ByteReader, ByteWriter, Coder, Tables, Tape};
pub use run::{RunWriter, read_runs};

#[derive(Default)]
pub(super) struct Stream {
    history: History,
    tables: Tables,
    /// The version 9 section's state; a version 8 stream has none.
    extras: Option<extras::State>,
}
struct Seed;
impl Symbols for Seed {
    const WRITING: bool = true;
    fn bit(&mut self, _: usize, value: bool) -> bool {
        value
    }
    fn uint(&mut self, _: usize, value: u64) -> u64 {
        value
    }
    fn literal(&mut self, value: u8) -> u8 {
        value
    }
}

impl Stream {
    fn new(version: u8) -> Self {
        Self {
            extras: (version == LIVE_VERSION).then(Default::default),
            ..Self::default()
        }
    }

    /// Starts from a key's v7 frame, whose lists it gives back.
    fn seed(&mut self, frame: &Frame, seq: u64) -> Result<Lists> {
        let lists = Lists::of(frame)?;
        self.history.write_frame(&mut Seed, frame, &lists, 0)?;
        self.history.tick = frame.tick;
        self.history.seq = seq + 1;
        Ok(lists)
    }
}

/// `frame` as version 9 carries it, given its version 7 form.
pub(super) fn quantize_extras(frame: &Frame, quantized: &mut Frame) -> Result<()> {
    Extras::of(frame)?.put(quantized);
    Ok(())
}

pub(super) struct Writer {
    version: u8,
    stream: Stream,
    projection: projection::Projection,
}

impl Writer {
    pub(super) fn new(version: u8) -> Self {
        Self {
            version,
            stream: Stream::new(version),
            projection: Default::default(),
        }
    }

    /// As new, for the same version.
    pub(super) fn reset(&mut self) {
        *self = Self::new(self.version);
    }

    /// Whether `f` cannot be a delta on the frame before it.
    fn starts_over(&self, f: &Frame) -> bool {
        let h = &self.stream.history;
        f.cut.is_some()
            || f.tick < h.tick
            || f.game_id != h.meta.0
            || h.strings.len() >= MAX_STRINGS
    }

    /// Codes `f` as a delta on the frame before it, with its tick step on
    /// the same stream when `step` says so.
    fn delta<'a>(
        &mut self,
        engine: ByteWriter<'a>,
        f: &Frame,
        values: &Extras,
        step: bool,
    ) -> Result<ByteWriter<'a>> {
        let (src, held, _) = self.projection.get(f)?;
        let h = &mut self.stream.history;
        let dt = f.tick - h.tick;
        h.held_lists = held;
        let mut r = Tape {
            engine,
            t: &mut self.stream.tables,
        };
        if step {
            r.uint(extras::STEP, dt);
        }
        h.write_frame(&mut r, f, src, dt)?;
        if let Some(state) = &mut self.stream.extras {
            state.code(&mut r, &src.lists, dt, Some(values))?;
        }
        h.tick = f.tick;
        Ok(r.engine)
    }

    pub(super) fn encode(
        &mut self,
        f: &Frame,
        sid: u64,
        seq: u64,
        force: bool,
        baseline: Option<&BTreeMap<u16, MachinePosition>>,
    ) -> Result<(Vec<u8>, bool)> {
        let key = force || seq == 0 || self.starts_over(f);
        let extras = Extras::of(f)?;
        let mut bytes = Vec::with_capacity(128);
        bytes.push(self.version | (u8::from(key) << 4) | ((sid.min(7) as u8) << 5));
        if sid >= 7 {
            put(&mut bytes, sid - 7);
        }
        put(&mut bytes, seq);
        if key {
            let (key_bytes, _) = Encoder::new(0, 1).encode_with_machine_baseline(f, baseline)?;
            let canonical = decode_keyframe(&key_bytes)?;
            let mut stream = Stream::new(self.version);
            let lists = stream.seed(&canonical, seq)?;
            self.projection.get(f)?;
            if stream.extras.is_some() {
                put(&mut bytes, key_bytes.len() as u64);
            }
            bytes.extend_from_slice(&key_bytes);
            if let Some(state) = &mut stream.extras {
                let mut r = Tape {
                    engine: ByteWriter::new(&mut bytes),
                    t: &mut stream.tables,
                };
                state.code(&mut r, &lists.lists, 0, Some(&extras))?;
                r.engine.finish();
            }
            self.stream = stream;
        } else {
            put(&mut bytes, f.tick - self.stream.history.tick);
            self.delta(ByteWriter::new(&mut bytes), f, &extras, false)?
                .finish();
            self.stream.history.seq = seq + 1;
        }
        Ok((bytes, key))
    }
}

pub(super) fn decode(decoder: &mut Decoder, mut data: &[u8]) -> Result<Decoded> {
    let (&head, rest) = data.split_first().ok_or(PackError::Short)?;
    data = rest;
    let version = head & 15;
    let key = head & 16 != 0;
    let sid = match head >> 5 {
        7 => take(&mut data)?
            .checked_add(7)
            .ok_or(PackError::Bad("v8 stream id overflow"))?,
        v => u64::from(v),
    };
    let seq = take(&mut data)?;
    if seq == u64::MAX {
        return Err(PackError::Bad("v8 sequence overflow"));
    }
    if key
        && !decoder.streams.contains_key(&sid)
        && !decoder.causal.contains_key(&sid)
        && decoder.streams.len() + decoder.causal.len() >= MAX_STREAMS
    {
        return Err(PackError::Bad("too many streams"));
    }
    let (frame, state) = if key {
        let mut section: &[u8] = &[];
        if version == LIVE_VERSION {
            let n = bounded(take(&mut data)?, data.len())?;
            (data, section) = data.split_at_checked(n).ok_or(PackError::Short)?;
        }
        if data.first().map(|b| b & 31) != Some(0x17) {
            return Err(PackError::Bad("expected embedded v7 key"));
        }
        let mut d = Decoder::new().decode(data)?;
        if d.sid != 0 || d.seq != 0 {
            return Err(PackError::Bad("invalid embedded key header"));
        }
        let mut state = Stream::new(version);
        let lists = state.seed(&d.frame, seq)?;
        if let Some(extras) = &mut state.extras {
            let mut r = Tape {
                engine: ByteReader::new(section)?,
                t: &mut state.tables,
            };
            extras
                .code(&mut r, &lists.lists, 0, None)?
                .put(&mut d.frame);
            r.engine.finished()?;
        }
        (d.frame, state)
    } else {
        let mut state = decoder
            .causal
            .remove(&sid)
            .ok_or(PackError::Gap { sid, seq })?;
        if state.history.seq != seq || state.extras.is_some() != (version == LIVE_VERSION) {
            return Err(PackError::Gap { sid, seq });
        }
        let dt = take(&mut data)?;
        let mut r = Tape {
            engine: ByteReader::new(data)?,
            t: &mut state.tables,
        };
        let (mut f, lists) = state.history.read_frame(&mut r, dt, seq)?;
        if let Some(extras) = &mut state.extras {
            extras.code(&mut r, &lists, dt, None)?.put(&mut f);
        }
        r.engine.finished()?;
        (f, state)
    };
    decoder.streams.remove(&sid);
    decoder.causal.insert(sid, state);
    Ok(Decoded {
        sid,
        seq,
        keyframe: key,
        machine_baseline: key,
        frame,
    })
}
