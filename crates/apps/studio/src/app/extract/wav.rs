//! WAV and FLAC files of decoded PCM: sound-edit's RIFF writer
//! (`sound_edit::Wave::to_wav`), and a FLAC writer of verbatim frames
//! (lossless and uncompressed: every reader takes it).

/// A RIFF WAVE file of interleaved 16-bit PCM with `channels` channels.
pub fn wav(pcm: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    ::sound_edit::Wave { channels: channels.max(1), rate, pcm: pcm.to_vec() }.to_wav()
}

/// FLAC's CRC-8 (polynomial 0x07) of a frame header.
fn crc8(bytes: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

/// FLAC's CRC-16 (polynomial 0x8005) of a frame.
fn crc16(bytes: &[u8]) -> u16 {
    let mut c = 0u16;
    for &b in bytes {
        c ^= u16::from(b) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
        }
    }
    c
}

/// FLAC's UTF-8-like coding of a frame number.
fn utf8_number(n: u64, out: &mut Vec<u8>) {
    if n < 0x80 {
        out.push(n as u8);
        return;
    }
    let mut bytes = Vec::new();
    let mut v = n;
    let mut room = 6; // bits the lead byte holds after its marker
    loop {
        bytes.push(0x80 | (v & 0x3f) as u8);
        v >>= 6;
        if v < (1 << (room - 1)) {
            break;
        }
        room -= 1;
    }
    let lead_marker: u8 = !(0xffu8 >> (bytes.len() + 1));
    out.push(lead_marker | v as u8);
    out.extend(bytes.iter().rev());
}

/// Frames per FLAC frame.
const BLOCK: usize = 4096;

/// A FLAC file of interleaved 16-bit PCM: a STREAMINFO block, then
/// verbatim frames of [`BLOCK`] frames each.
pub fn flac(pcm: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    let ch = usize::from(channels.clamp(1, 8));
    let frames = pcm.len() / ch;
    let mut out = b"fLaC".to_vec();
    // STREAMINFO, the last metadata block.
    out.push(0x80);
    out.extend_from_slice(&[0, 0, 34]);
    let block = BLOCK.min(frames.max(16)) as u16;
    out.extend_from_slice(&block.to_be_bytes());
    out.extend_from_slice(&block.to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // frame sizes unknown
    // 20 bits rate, 3 bits channels-1, 5 bits bps-1, 36 bits total samples.
    let info: u64 = (u64::from(rate & 0xfffff) << 44)
        | (((ch as u64 - 1) & 7) << 41)
        | ((15u64) << 36)
        | (frames as u64 & 0xf_ffff_ffff);
    out.extend_from_slice(&info.to_be_bytes());
    out.extend_from_slice(&[0u8; 16]); // MD5 unset
    for (n, chunk) in pcm.chunks(BLOCK * ch).enumerate() {
        let len = chunk.len() / ch;
        if len == 0 {
            break;
        }
        let start = out.len();
        out.extend_from_slice(&[0xff, 0xf8]);
        // Block size 0111 (16-bit value follows), rate 0000 (STREAMINFO).
        out.push(0x70);
        // Channels independent, bps 100 (16), reserved 0.
        out.push(((ch as u8 - 1) << 4) | 0b1000);
        utf8_number(n as u64, &mut out);
        out.extend_from_slice(&((len - 1) as u16).to_be_bytes());
        let c = crc8(&out[start..]);
        out.push(c);
        // One verbatim subframe per channel: header 0 000001 0, samples.
        for c in 0..ch {
            out.push(0b0000_0010);
            for f in 0..len {
                out.extend_from_slice(&chunk[f * ch + c].to_be_bytes());
            }
        }
        let c = crc16(&out[start..]);
        out.extend_from_slice(&c.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stereo_wav_reads_back_through_the_games_reader() {
        let pcm: Vec<i16> = (0..200).map(|i| (i * 37 % 1000) as i16 - 500).collect();
        let bytes = wav(&pcm, 2, 22050);
        let c = boot::medal_announcer::parse_wav(&bytes).unwrap();
        assert_eq!((c.channels, c.rate, c.data.len()), (2, 22050, 400));
    }

    #[test]
    fn a_flac_has_its_streaminfo_and_one_frame_per_block() {
        let pcm = vec![7i16; 2 * 5000];
        let bytes = flac(&pcm, 2, 44100);
        assert_eq!(&bytes[..4], b"fLaC");
        // Two frames: 4096 and 904 frames, each 4 header bytes, one or two
        // number bytes, 2 size bytes, CRC-8, 2 verbatim subframes, CRC-16.
        let frame = |len: usize, number: usize| 4 + number + 2 + 1 + 2 * (1 + 2 * len) + 2;
        assert_eq!(bytes.len(), 4 + 4 + 34 + frame(4096, 1) + frame(904, 1));
        let total = u64::from_be_bytes(bytes[18..26].try_into().unwrap()) & 0xf_ffff_ffff;
        assert_eq!(total, 5000);
    }

    #[test]
    fn frame_numbers_take_the_utf8_coding() {
        let mut v = Vec::new();
        utf8_number(0x7f, &mut v);
        assert_eq!(v, [0x7f]);
        v.clear();
        utf8_number(0x80, &mut v);
        assert_eq!(v, [0xc2, 0x80]);
        v.clear();
        utf8_number(0x800, &mut v);
        assert_eq!(v, [0xe0, 0xa0, 0x80]);
    }
}
