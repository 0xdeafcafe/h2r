//! A screenshot's size and its `h2:` text chunks, read from the PNG's
//! chunks without decoding a pixel, and written by inserting `tEXt`
//! chunks after the header (docs/apps/studio/films.md, "What a
//! screenshot carries").

use std::io::{Read as _, Seek, SeekFrom};
use std::path::Path;

/// The map file stem the picture was taken on.
pub const MAP: &str = "h2:map";
/// The camera: `x,y,z,yaw,pitch,fov` (world units, radians, degrees).
pub const CAMERA: &str = "h2:camera";
/// The game tick shown.
pub const TICK: &str = "h2:tick";
/// The film it was taken from, as a path.
pub const FILM: &str = "h2:film";

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// What [`read`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub width: u32,
    pub height: u32,
    /// Every `tEXt` chunk before the image data: keyword and text.
    pub texts: Vec<(String, String)>,
}

/// The header and the text chunks of the PNG at `path`. Only the chunks
/// before the first `IDAT` are read, plus their headers to step over.
pub fn read(path: &Path) -> std::io::Result<Read> {
    let mut f = std::fs::File::open(path)?;
    let mut sig = [0u8; 8];
    f.read_exact(&mut sig)?;
    if sig != SIGNATURE {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not a PNG"));
    }
    let mut out = Read::default();
    loop {
        let mut head = [0u8; 8];
        if f.read_exact(&mut head).is_err() {
            break;
        }
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let kind = [head[4], head[5], head[6], head[7]];
        match &kind {
            b"IHDR" => {
                let mut body = [0u8; 8];
                f.read_exact(&mut body)?;
                out.width = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                out.height = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                f.seek(SeekFrom::Current(len as i64 - 8 + 4))?;
            }
            b"tEXt" if len <= 64 * 1024 => {
                let mut body = vec![0u8; len as usize];
                f.read_exact(&mut body)?;
                f.seek(SeekFrom::Current(4))?;
                if let Some(nul) = body.iter().position(|b| *b == 0) {
                    // tEXt is Latin-1.
                    let latin = |b: &[u8]| b.iter().map(|&c| c as char).collect::<String>();
                    out.texts.push((latin(&body[..nul]), latin(&body[nul + 1..])));
                }
            }
            b"IDAT" | b"IEND" => break,
            _ => {
                f.seek(SeekFrom::Current(len as i64 + 4))?;
            }
        }
    }
    if out.width == 0 || out.height == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a PNG with no header"));
    }
    Ok(out)
}

/// `bytes` with `texts` as `tEXt` chunks after the header, replacing any
/// chunk of the same keyword. Text outside Latin-1 is refused.
pub fn with_texts(bytes: &[u8], texts: &[(String, String)]) -> Result<Vec<u8>, String> {
    if bytes.len() < 33 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return Err("not a PNG".into());
    }
    let mut chunks = Vec::new();
    for (key, text) in texts {
        if key.is_empty() || key.len() > 79 || !key.bytes().all(|b| (32..=126).contains(&b)) {
            return Err(format!("{key:?} is not a PNG keyword"));
        }
        if text.chars().any(|c| c as u32 > 0xff || c == '\0') {
            return Err(format!("{key}: the text is not Latin-1"));
        }
        let mut body = key.as_bytes().to_vec();
        body.push(0);
        body.extend(text.chars().map(|c| c as u8));
        chunks.push(chunk(b"tEXt", &body));
    }
    let ihdr_end = 8 + 12 + u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let mut out = Vec::with_capacity(bytes.len() + chunks.iter().map(Vec::len).sum::<usize>());
    out.extend_from_slice(&bytes[..ihdr_end]);
    for c in &chunks {
        out.extend_from_slice(c);
    }
    // The rest, without the old chunks of the keywords written.
    let mut at = ihdr_end;
    while at + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        let end = (at + 12 + len).min(bytes.len());
        let kind = &bytes[at + 4..at + 8];
        let replaced = kind == b"tEXt" && {
            let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
            let key = body.split(|b| *b == 0).next().unwrap_or(&[]);
            texts.iter().any(|(k, _)| k.as_bytes() == key)
        };
        if !replaced {
            out.extend_from_slice(&bytes[at..end]);
        }
        at = end;
    }
    Ok(out)
}

/// Write `texts` into the PNG at `path` in place (through a file beside it).
pub fn write(path: &Path, texts: &[(String, String)]) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let out = with_texts(&bytes, texts)?;
    let temp = path.with_extension("png.meta");
    std::fs::write(&temp, out).map_err(|e| format!("{}: {e}", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 12);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let mut crc = Crc::default();
    crc.add(kind);
    crc.add(body);
    out.extend_from_slice(&crc.done().to_be_bytes());
    out
}

/// CRC-32 (ISO 3309), as PNG chunks end with.
struct Crc(u32);

impl Default for Crc {
    fn default() -> Self {
        Crc(0xffff_ffff)
    }
}

impl Crc {
    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes {
            let mut c = (self.0 ^ u32::from(b)) & 0xff;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            self.0 = c ^ (self.0 >> 8);
        }
    }
    fn done(self) -> u32 {
        self.0 ^ 0xffff_ffff
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_is_png_s() {
        // The IEND chunk's CRC every PNG ends with.
        let mut c = Crc::default();
        c.add(b"IEND");
        assert_eq!(c.done(), 0xae42_6082);
    }
}
