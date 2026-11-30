use crate::{Decoder, Error, Format, Result, Tables};
/// A complete finite permutation, with codec frame locations for diagnostics.
pub struct Decoded {
    pub pcm: Vec<i16>,
    pub codec_frames: u64,
    pub blocks: u64,
    pub nonzero_coefficients: u64,
    pub packets: usize,
    pub frame_boundaries: Vec<usize>,
    pub duration_100ns: u64,
}

/// A permutation's codec packets, split out of their ASF framing in order,
/// with the frame count their headers declare: what [`Decoder::push`] takes
/// one at a time. Splitting decodes nothing, so a stream can start at its
/// first packet; [`decode_asf`] decodes them all.
pub struct Packets {
    pub format: Format,
    pub packets: Vec<Vec<u8>>,
    pub declared_frames: u64,
    /// Play duration less preroll, from the ASF file header.
    pub duration_100ns: u64,
}

/// Split a concatenated ASF permutation into its codec packets.
pub fn asf_packets(data: &[u8]) -> Result<Packets> {
    let file = asf::Asf::parse(data)?;
    if file.streams.len() != 1 {
        return Err(Error::Unsupported("multiple ASF streams"));
    }
    let stream = &file.streams[0];
    stream.check_audio_spread()?;
    let format = Format::from_wave(
        stream
            .audio
            .as_ref()
            .ok_or(Error::Unsupported("non-audio stream"))?,
    )?;
    let mut reassembly = asf::Reassembler::new(stream.number, 1 << 20)?;
    let mut out = Packets {
        format,
        packets: Vec::new(),
        declared_frames: 0,
        duration_100ns: file
            .file
            .play_duration_100ns
            .saturating_sub(file.file.preroll_ms.saturating_mul(10000)),
    };
    for packet in file.packets() {
        for payload in packet?.payloads {
            if payload.stream != stream.number {
                return Err(Error::Invalid("unexpected stream"));
            }
            if let Some(o) = reassembly.push(&payload)? {
                if o.data.len() % usize::from(format.block_align) != 0 {
                    return Err(Error::Invalid("codec object alignment"));
                }
                for packet in o.data.chunks_exact(format.block_align.into()) {
                    out.declared_frames += u64::from(packet[0] & 15);
                    out.packets.push(packet.to_vec());
                }
            }
        }
    }
    reassembly.finish()?;
    Ok(out)
}

/// Decode a concatenated ASF permutation. max_samples bounds output allocation,
/// in interleaved samples, independently of untrusted duration metadata.
pub fn decode_asf(tables: &Tables, data: &[u8], max_samples: usize) -> Result<Decoded> {
    let split = asf_packets(data)?;
    let mut decoder = Decoder::new(tables, split.format)?;
    let mut result = Decoded {
        pcm: Vec::new(),
        codec_frames: 0,
        blocks: 0,
        nonzero_coefficients: 0,
        packets: 0,
        frame_boundaries: Vec::new(),
        duration_100ns: split.duration_100ns,
    };
    fn append(r: &mut Decoded, pcm: Vec<i16>, boundaries: &[usize], limit: usize) -> Result<()> {
        if pcm.len() > limit.saturating_sub(r.pcm.len()) {
            return Err(Error::Invalid("PCM output limit exceeded"));
        }
        let base = r.pcm.len() / 2;
        r.frame_boundaries
            .extend(boundaries.iter().map(|&b| base + b));
        r.pcm.extend(pcm);
        Ok(())
    }
    for packet in &split.packets {
        result.packets += 1;
        let pcm = decoder.push(packet)?;
        append(&mut result, pcm, &decoder.frame_boundaries, max_samples)?;
    }
    let pcm = decoder.finish()?;
    append(&mut result, pcm, &decoder.frame_boundaries, max_samples)?;
    if decoder.frames != split.declared_frames {
        return Err(Error::Invalid(
            "decoded frame count differs from packet headers",
        ));
    }
    result.codec_frames = decoder.frames;
    result.blocks = decoder.blocks;
    result.nonzero_coefficients = decoder.nonzero_coefficients;
    Ok(result)
}
