//! Runs: a recorded chunk's form of a version 9 stream
//! ([`crate::chunk::Codec::Runs`]). The live wire ends its range coder at
//! each frame, because each frame travels alone. A recording is read whole,
//! so a run codes all its deltas on one stream and spends nothing between
//! them.
//!
//! ```text
//! key length      LEB128
//! key             a version 9 key record of stream 0
//! deltas          LEB128: the frames after the key
//! stream length   LEB128, 0 without deltas
//! stream          one range payload: each delta's tick step, then what a
//!                 version 9 delta codes
//! ```
//!
//! Runs follow each other to the chunk's end. A new one starts where a live
//! stream sends a key.
use super::*;

struct Open {
    writer: Writer,
    key: Vec<u8>,
    deltas: u64,
    stream: Vec<u8>,
    coder: Coder,
}

impl Open {
    fn start(frame: &Frame, baseline: Option<&BTreeMap<u16, MachinePosition>>) -> Result<Self> {
        let mut writer = Writer::new(LIVE_VERSION);
        let (key, _) = writer.encode(frame, 0, 0, true, baseline)?;
        Ok(Self {
            writer,
            key,
            deltas: 0,
            stream: Vec::new(),
            coder: Coder::default(),
        })
    }

    /// Adds a frame, or leaves the stream as it was. The models are spoilt
    /// by a failure, so the run ends there.
    fn delta(&mut self, frame: &Frame) -> Result<()> {
        let values = Extras::of(frame)?;
        let written = self.stream.len();
        let engine = ByteWriter::resume(&mut self.stream, self.coder);
        let coder = self
            .writer
            .delta(engine, frame, &values, true)
            .map(ByteWriter::pause);
        match coder {
            Ok(coder) => {
                self.coder = coder;
                self.deltas += 1;
                Ok(())
            }
            Err(e) => {
                self.stream.truncate(written);
                Err(e)
            }
        }
    }
}

/// Writes a chunk's frames as runs.
#[derive(Default)]
pub struct RunWriter {
    done: Vec<u8>,
    open: Option<Open>,
}

impl RunWriter {
    /// Adds a frame; `reset` starts a new run with it. A key repeats
    /// `baseline`, the current machine travel. A frame that does not pack
    /// is an error and leaves the frames before it as they were.
    pub fn push(
        &mut self,
        frame: &Frame,
        baseline: Option<&BTreeMap<u16, MachinePosition>>,
        reset: bool,
    ) -> Result<()> {
        check_frame(frame)?;
        check_ticks(frame)?;
        if let Some(open) = &mut self.open
            && !reset
            && !open.writer.starts_over(frame)
        {
            let result = open.delta(frame);
            if result.is_err() {
                self.close();
            }
            return result;
        }
        let open = Open::start(frame, baseline)?;
        self.close();
        self.open = Some(open);
        Ok(())
    }

    fn close(&mut self) {
        let Some(mut run) = self.open.take() else {
            return;
        };
        if run.deltas > 0 {
            ByteWriter::resume(&mut run.stream, run.coder).finish();
        }
        put(&mut self.done, run.key.len() as u64);
        self.done.extend_from_slice(&run.key);
        put(&mut self.done, run.deltas);
        put(&mut self.done, run.stream.len() as u64);
        self.done.extend_from_slice(&run.stream);
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.close();
        self.done
    }
}

fn piece<'a>(data: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = bounded(take(data)?, data.len())?;
    let (piece, rest) = data.split_at_checked(n).ok_or(PackError::Short)?;
    *data = rest;
    Ok(piece)
}

/// Every frame of a chunk's runs, which hold `frames` of them.
pub fn read_runs(mut data: &[u8], frames: u64) -> Result<Vec<Decoded>> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let key = piece(&mut data)?;
        if key.first() != Some(&(LIVE_VERSION | 16)) {
            return Err(PackError::Bad("run key"));
        }
        let mut decoder = Decoder::new();
        out.push(decoder.decode(key)?);
        let deltas = take(&mut data)?;
        let stream = piece(&mut data)?;
        // Checked before the loop: held frames cost less than a byte each.
        if (out.len() as u64)
            .checked_add(deltas)
            .is_none_or(|n| n > frames)
        {
            return Err(PackError::Bad("run length"));
        }
        if deltas == 0 {
            if stream.is_empty() {
                continue;
            }
            return Err(PackError::Bad("run without frames"));
        }
        let mut state = decoder.causal.remove(&0).ok_or(PackError::Bad("run key"))?;
        let mut r = Tape {
            engine: ByteReader::new(stream)?,
            t: &mut state.tables,
        };
        for n in 0..deltas {
            let dt = r.uint(extras::STEP, 0);
            let seq = n + 1;
            let (mut frame, lists) = state.history.read_frame(&mut r, dt, seq)?;
            if let Some(values) = &mut state.extras {
                values.code(&mut r, &lists, dt, None)?.put(&mut frame);
            }
            r.engine.check()?;
            out.push(Decoded {
                sid: 0,
                seq,
                keyframe: false,
                machine_baseline: false,
                frame,
            });
        }
        r.engine.finished()?;
    }
    if out.len() as u64 != frames {
        return Err(PackError::Bad("run length"));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
