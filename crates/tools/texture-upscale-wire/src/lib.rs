//! One inference request at a time over Studio's private child pipes.
//! Each frame is a kind byte followed by a little-endian u32 payload length.
//! No path, tag, disc identifier or pack metadata is sent.
use std::io::{self, Read, Write};

pub const BIN: &str = "texture-upscale-run";
pub const WEIGHTS_BYTES: usize = 4_885_111;
pub const BORDER: u32 = 34;
const MAX_RGBA: usize = ((8192 + 8 * BORDER) as usize).pow(2) * 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Load = 1,
    Infer = 2,
    Cancel = 3,
    Loaded = 4,
    Progress = 5,
    Pixels = 6,
    Error = 7,
    Refused = 8,
}

impl Kind {
    fn accepts(self, len: usize) -> bool {
        match self {
            Self::Load => len == WEIGHTS_BYTES,
            Self::Infer => (Shape::HEADER..=Shape::HEADER + MAX_RGBA / 4).contains(&len),
            Self::Pixels => len <= MAX_RGBA,
            Self::Error | Self::Refused => len <= 16 * 1024,
            Self::Cancel | Self::Loaded | Self::Progress => len == 0,
        }
    }
}

pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn send(mut to: impl Write, kind: Kind, parts: &[&[u8]]) -> io::Result<()> {
    let len = parts.iter().map(|p| p.len()).sum::<usize>();
    if !kind.accepts(len) {
        return Err(invalid("Wrong inference frame size"));
    }
    let mut header = [kind as u8; 5];
    header[1..].copy_from_slice(&(len as u32).to_le_bytes());
    to.write_all(&header)?;
    for part in parts {
        to.write_all(part)?;
    }
    to.flush()
}

pub fn receive(mut from: impl Read) -> io::Result<Option<(Kind, usize)>> {
    let mut code = [0];
    match from.read_exact(&mut code) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let kind = match code[0] {
        1 => Kind::Load,
        2 => Kind::Infer,
        3 => Kind::Cancel,
        4 => Kind::Loaded,
        5 => Kind::Progress,
        6 => Kind::Pixels,
        7 => Kind::Error,
        8 => Kind::Refused,
        _ => return Err(invalid("Unknown inference frame")),
    };
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if !kind.accepts(len) {
        return Err(invalid("Wrong inference frame size"));
    }
    Ok(Some((kind, len)))
}

pub fn bytes(mut from: impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; len];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[derive(Clone, Copy)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
}

impl Shape {
    pub const HEADER: usize = 12;

    pub fn encode(self) -> [u8; Self::HEADER] {
        let mut header = [0; Self::HEADER];
        header[..4].copy_from_slice(&self.width.to_le_bytes());
        header[4..8].copy_from_slice(&self.height.to_le_bytes());
        header[8..].copy_from_slice(&self.scale.to_le_bytes());
        header
    }

    pub fn read(mut from: impl Read) -> io::Result<Self> {
        let mut n = || {
            let mut word = [0; 4];
            from.read_exact(&mut word)?;
            Ok::<_, io::Error>(u32::from_le_bytes(word))
        };
        Ok(Self {
            width: n()?,
            height: n()?,
            scale: n()?,
        })
    }

    /// The caller includes the filter's border around the original image.
    pub fn sizes(self) -> io::Result<(usize, usize)> {
        let Self {
            width,
            height,
            scale,
        } = self;
        if !matches!(scale, 2 | 4)
            || !(1..=8192 / scale + BORDER * 2).contains(&width)
            || !(1..=8192 / scale + BORDER * 2).contains(&height)
        {
            return Err(invalid("Wrong model input"));
        }
        let input = (width * height * 4) as usize;
        Ok((input, input * (scale * scale) as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_and_cancel_frames_round_trip() -> io::Result<()> {
        let shape = Shape {
            width: 3,
            height: 2,
            scale: 4,
        };
        let (input, output) = shape.sizes()?;
        assert_eq!((input, output), (24, 384));
        let mut pipe = Vec::new();
        send(&mut pipe, Kind::Infer, &[&shape.encode(), &[42; 24]])?;
        send(&mut pipe, Kind::Cancel, &[])?;
        let mut from = pipe.as_slice();
        assert_eq!(
            receive(&mut from)?,
            Some((Kind::Infer, Shape::HEADER + input))
        );
        assert_eq!(Shape::read(&mut from)?.sizes()?, (input, output));
        assert_eq!(bytes(&mut from, input)?, vec![42; 24]);
        assert_eq!(receive(&mut from)?, Some((Kind::Cancel, 0)));
        assert_eq!(receive(&mut from)?, None);
        Ok(())
    }

    #[test]
    fn refuses_oversized_or_truncated_frames() {
        assert!(receive([Kind::Pixels as u8, 255, 255, 255, 255].as_slice()).is_err());
        assert!(receive([Kind::Progress as u8, 0].as_slice()).is_err());
        assert!(send(Vec::new(), Kind::Cancel, &[b"unexpected"]).is_err());
        assert!(
            Shape {
                width: u32::MAX,
                height: 1,
                scale: 4
            }
            .sizes()
            .is_err()
        );
    }
}
