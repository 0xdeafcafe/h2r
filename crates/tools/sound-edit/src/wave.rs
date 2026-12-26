//! Samples and the WAV file they come from and go to.
use audio::meter::{self, Levels};

/// 16-bit PCM, interleaved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wave {
    /// 1 or 2.
    pub channels: u16,
    /// Frames per second.
    pub rate: u32,
    pub pcm: Vec<i16>,
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn half(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

/// The chunk of a WAV file called `id`.
fn chunk<'a>(bytes: &'a [u8], id: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let len = word(bytes, at + 4)? as usize;
        let body = &bytes[at + 8..];
        if &bytes[at..at + 4] == id {
            return Some(&body[..len.min(body.len())]);
        }
        at = at.saturating_add(8).saturating_add(len).saturating_add(len & 1);
    }
    None
}

/// A WAV file of whole numbers or fractions of any width as 16 bits; `None`
/// for one that is something else, or empty.
fn wide(bytes: &[u8]) -> Option<Wave> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return None;
    }
    let fmt = chunk(bytes, b"fmt ")?;
    // `WAVE_FORMAT_EXTENSIBLE` has the format as the first of its GUID.
    let tag = match half(fmt, 0)? {
        0xfffe => half(fmt, 24)?,
        tag => tag,
    };
    let (channels, rate, bits) = (usize::from(half(fmt, 2)?), word(fmt, 4)?, half(fmt, 14)?);
    let sample: fn(&[u8]) -> f32 = match (tag, bits) {
        (1, 8) => |b| (f32::from(b[0]) - 128.0) / 128.0,
        (1, 16) => |b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0,
        (1, 24) => |b| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2147483648.0,
        (1, 32) => |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2147483648.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => return None,
    };
    let width = usize::from(bits / 8);
    if channels == 0 || rate == 0 {
        return None;
    }
    let pcm16 = |v: f32| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
    let frames = chunk(bytes, b"data")?.chunks_exact(width * channels);
    let mut pcm = Vec::with_capacity(frames.len() * channels.min(2));
    for frame in frames {
        let sides = frame.chunks_exact(width).map(sample);
        if channels > 2 {
            pcm.push(pcm16(sides.sum::<f32>() / channels as f32));
        } else {
            pcm.extend(sides.map(pcm16));
        }
    }
    let channels = if channels == 2 { 2 } else { 1 };
    (!pcm.is_empty()).then_some(Wave { channels, rate, pcm })
}

impl Wave {
    pub fn frames(&self) -> usize {
        self.pcm.len() / usize::from(self.channels.max(1))
    }

    pub fn duration_ms(&self) -> u64 {
        self.frames() as u64 * 1000 / u64::from(self.rate.max(1))
    }

    /// The meter's levels of these samples.
    pub fn levels(&self) -> Levels {
        meter::measure(&self.pcm, self.channels, self.rate)
    }

    /// `bins` columns of (lowest, highest) sample over all channels.
    pub fn peaks(&self, bins: usize) -> Vec<[i16; 2]> {
        let n = self.pcm.len();
        if bins == 0 || n == 0 {
            return Vec::new();
        }
        (0..bins)
            .map(|b| {
                let (from, to) = (b * n / bins, ((b + 1) * n / bins).max(b * n / bins + 1));
                let part = &self.pcm[from..to.min(n)];
                [
                    part.iter().copied().min().unwrap_or(0),
                    part.iter().copied().max().unwrap_or(0),
                ]
            })
            .collect()
    }

    /// A WAV or FLAC file of one or two channels ([`crate::flac`]), by its
    /// first bytes, or why it is neither.
    pub fn from_audio(bytes: &[u8]) -> Result<Wave, String> {
        if crate::flac::is_flac(bytes) {
            crate::flac::decode(bytes)
        } else {
            Self::from_wav(bytes)
        }
    }

    /// [`Wave::from_audio`], and WAV files the build does not take as they
    /// are: 8, 24 and 32 bit whole numbers and 32 bit fractions, brought to
    /// 16 bits, and more than two channels, mixed to one.
    pub fn import(bytes: &[u8]) -> Result<Wave, String> {
        Self::from_audio(bytes).or_else(|why| wide(bytes).ok_or(why))
    }

    /// The samples as 16-bit PCM at `rate` Hz, by linear interpolation
    /// (the same rate is a copy). For previews and the editor's
    /// waveforms; the build resamples with its own filter.
    pub fn resampled(&self, rate: u32) -> Wave {
        if rate == self.rate || rate == 0 || self.rate == 0 {
            return self.clone();
        }
        let src: Vec<f32> = self.pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
        let out = audio::resample::resample_linear(&src, usize::from(self.channels.max(1)), self.rate, rate);
        Wave {
            channels: self.channels,
            rate,
            pcm: out
                .iter()
                .map(|v| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
                .collect(),
        }
    }

    /// A 16-bit PCM WAV of one or two channels, or why it is not one.
    pub fn from_wav(bytes: &[u8]) -> Result<Wave, String> {
        if bytes.starts_with(b"version https://git-lfs") {
            return Err("a Git LFS pointer: run `git lfs pull`".into());
        }
        if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
            return Err("not a RIFF WAVE file".into());
        }
        let (mut fmt, mut data) = (None, None);
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let id = &bytes[at..at + 4];
            let len = word(bytes, at + 4).ok_or("a chunk with no length")? as usize;
            let body = at + 8;
            match id {
                b"fmt " => fmt = Some(body),
                b"data" => data = Some((body, len.min(bytes.len().saturating_sub(body)))),
                _ => {}
            }
            at = body.saturating_add(len).saturating_add(len & 1);
        }
        let f = fmt.ok_or("no fmt chunk")?;
        let short = "a short fmt chunk";
        let (tag, channels, rate, bits) = (
            half(bytes, f).ok_or(short)?,
            half(bytes, f + 2).ok_or(short)?,
            word(bytes, f + 4).ok_or(short)?,
            half(bytes, f + 14).ok_or(short)?,
        );
        if tag != 1 || bits != 16 {
            return Err(format!("format {tag}, {bits} bits: a clip is 16-bit PCM"));
        }
        if !(1..=2).contains(&channels) || rate == 0 {
            return Err(format!("{channels} channels at {rate} Hz"));
        }
        let (start, len) = data.ok_or("no data chunk")?;
        let width = 2 * usize::from(channels);
        let frames = len / width;
        if frames == 0 {
            return Err("the clip is empty".into());
        }
        Ok(Wave {
            channels,
            rate,
            pcm: bytes[start..start + frames * width]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect(),
        })
    }

    /// The samples as a RIFF WAVE file.
    pub fn to_wav(&self) -> Vec<u8> {
        let data = (self.pcm.len() * 2) as u32;
        let width = u32::from(self.channels) * 2;
        let mut b = Vec::with_capacity(44 + self.pcm.len() * 2);
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&self.channels.to_le_bytes());
        b.extend_from_slice(&self.rate.to_le_bytes());
        b.extend_from_slice(&(self.rate * width).to_le_bytes());
        b.extend_from_slice(&(width as u16).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data.to_le_bytes());
        for s in &self.pcm {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b
    }
}

#[cfg(test)]
#[path = "wave_tests.rs"]
mod tests;
