//! The ZIP members a release import reads: stored and deflated ones, ZIP64
//! included, so the usual release needs no archive tool. Another compression
//! method is libarchive's to read ([`Zip::native`]).
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use flate2::Crc;
use flate2::bufread::DeflateDecoder;

const END: usize = 22;
const LOCATOR: usize = 20;
const ENTRY: usize = 46;
const LOCAL: usize = 30;
const MAX_DIRECTORY: u64 = 64 << 20;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

pub(super) struct Zip {
    file: File,
    members: Vec<Member>,
}

struct Member {
    name: String,
    encrypted: bool,
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    /// Where its local header is.
    at: u64,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    let v = b
        .get(at..at + 2)
        .context("the ZIP directory is cut short")?;
    Ok(u16::from_le_bytes(v.try_into()?))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let v = b
        .get(at..at + 4)
        .context("the ZIP directory is cut short")?;
    Ok(u32::from_le_bytes(v.try_into()?))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64> {
    let v = b
        .get(at..at + 8)
        .context("the ZIP directory is cut short")?;
    Ok(u64::from_le_bytes(v.try_into()?))
}

fn bytes_at(mut file: &File, at: u64, len: usize) -> Result<Vec<u8>> {
    let mut out = vec![0; len];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut out).context("the ZIP is cut short")?;
    Ok(out)
}

/// Where the directory is and how long: its offset and its bytes.
fn directory(file: &File) -> Result<(u64, u64)> {
    let len = file.metadata()?.len();
    // The end record is last but for a comment of up to 65535 bytes.
    let tail_len = len.min((LOCATOR + END + usize::from(u16::MAX)) as u64);
    let tail = bytes_at(file, len - tail_len, tail_len as usize)?;
    let end = (0..(tail.len() + 1).saturating_sub(END))
        .rev()
        .find(|&i| {
            tail[i..].starts_with(b"PK\x05\x06")
                && u16_at(&tail, i + 20).is_ok_and(|n| i + END + usize::from(n) <= tail.len())
        })
        .context("not a ZIP, or one cut short: it has no end record")?;
    let (size, at) = (u32_at(&tail, end + 12)?, u32_at(&tail, end + 16)?);
    let locator = end.checked_sub(LOCATOR).map(|i| &tail[i..end]);
    match locator.filter(|l| l.starts_with(b"PK\x06\x07")) {
        // ZIP64: the wide end record has the real figures.
        Some(locator) => {
            let wide = bytes_at(file, u64_at(locator, 8)?, 56)?;
            ensure!(
                wide.starts_with(b"PK\x06\x06"),
                "the ZIP64 end record is damaged"
            );
            Ok((u64_at(&wide, 48)?, u64_at(&wide, 40)?))
        }
        None => Ok((at.into(), size.into())),
    }
}

/// The sizes and offset an entry's 32-bit fields give, or its ZIP64 field
/// for each that is all ones.
fn wide(extra: &[u8], fields: [u32; 3]) -> Result<[u64; 3]> {
    let mut out = fields.map(u64::from);
    if !fields.contains(&u32::MAX) {
        return Ok(out);
    }
    let mut at = 0;
    while at + 4 <= extra.len() {
        let len = usize::from(u16_at(extra, at + 2)?);
        let body = extra
            .get(at + 4..at + 4 + len)
            .context("a ZIP member's extra field is cut short")?;
        if u16_at(extra, at)? == 1 {
            let mut from = 0;
            for (value, _) in out
                .iter_mut()
                .zip(fields)
                .filter(|(_, narrow)| *narrow == u32::MAX)
            {
                *value = u64_at(body, from)?;
                from += 8;
            }
            break;
        }
        at += 4 + len;
    }
    Ok(out)
}

impl Zip {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let (at, len) = directory(&file)?;
        ensure!(
            len <= MAX_DIRECTORY,
            "the ZIP directory is over {} MiB",
            MAX_DIRECTORY >> 20
        );
        let dir = bytes_at(&file, at, len as usize)?;
        let mut members = Vec::new();
        let mut rest = dir.as_slice();
        while rest.starts_with(b"PK\x01\x02") {
            let name_len = usize::from(u16_at(rest, 28)?);
            let extra_len = usize::from(u16_at(rest, 30)?);
            let comment_len = usize::from(u16_at(rest, 32)?);
            let extra_at = ENTRY + name_len;
            let next = extra_at + extra_len + comment_len;
            ensure!(next <= rest.len(), "the ZIP directory is cut short");
            let name = std::str::from_utf8(&rest[ENTRY..extra_at])
                .context("archive member names must be UTF-8")?;
            // The size, the packed size, the offset: the ZIP64 field's order.
            let [size, packed, at] = wide(
                &rest[extra_at..extra_at + extra_len],
                [u32_at(rest, 24)?, u32_at(rest, 20)?, u32_at(rest, 42)?],
            )?;
            members.push(Member {
                name: name.to_owned(),
                encrypted: u16_at(rest, 8)? & 1 != 0,
                method: u16_at(rest, 10)?,
                crc: u32_at(rest, 16)?,
                packed,
                size,
                at,
            });
            rest = &rest[next..];
        }
        ensure!(
            rest.is_empty() || rest.starts_with(b"PK\x05\x05"),
            "the ZIP directory is damaged"
        );
        Ok(Self { file, members })
    }

    /// Whether every member is stored or deflated.
    pub(super) fn native(&self) -> bool {
        self.members
            .iter()
            .all(|m| matches!(m.method, STORED | DEFLATED))
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(|m| m.name.as_str())
    }

    /// The bytes of the member `name`. The read that meets their end fails
    /// when they are not the size or the checksum the directory gives.
    pub(super) fn read(&self, name: &str) -> Result<impl Read + '_> {
        let m = self
            .members
            .iter()
            .find(|m| m.name == name)
            .context("no such ZIP member")?;
        if m.encrypted {
            bail!("the ZIP is encrypted; extract it and import its folder");
        }
        let head = bytes_at(&self.file, m.at, LOCAL)?;
        ensure!(
            head.starts_with(b"PK\x03\x04"),
            "the ZIP member's header is damaged"
        );
        let skip = LOCAL as u64 + u64::from(u16_at(&head, 26)?) + u64::from(u16_at(&head, 28)?);
        let mut file = &self.file;
        file.seek(SeekFrom::Start(m.at + skip))?;
        let packed = BufReader::with_capacity(1 << 16, file.take(m.packed));
        let bytes: Box<dyn Read + '_> = match m.method {
            STORED => Box::new(packed),
            DEFLATED => Box::new(DeflateDecoder::new(packed)),
            other => bail!("ZIP compression method {other} is not read here"),
        };
        Ok(Checked {
            bytes,
            crc: Crc::new(),
            read: 0,
            want: (m.size, m.crc),
        })
    }
}

struct Checked<R> {
    bytes: R,
    crc: Crc,
    read: u64,
    want: (u64, u32),
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.bytes.read(buf)?;
        self.crc.update(&buf[..n]);
        self.read += n as u64;
        if n == 0 && !buf.is_empty() && (self.read, self.crc.sum()) != self.want {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the ZIP member is damaged",
            ));
        }
        Ok(n)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::live_pack_import::Scratch;
    use std::fs;
    use std::io::Write;

    /// A ZIP of `members`, each a name, its bytes and whether to deflate
    /// them; with ZIP64 fields when `zip64`.
    pub(crate) fn zip(members: &[(&str, &[u8], bool)], zip64: bool) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::<u8>::new(), Vec::<u8>::new());
        for (name, bytes, deflate) in members {
            let mut crc = Crc::new();
            crc.update(bytes);
            let packed = if *deflate {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(bytes).unwrap();
                e.finish().unwrap()
            } else {
                bytes.to_vec()
            };
            let method = if *deflate { DEFLATED } else { STORED };
            let at = out.len();
            // Version, flags, method, time, date; then the checksum.
            let mut common = [45u16, 0x800, method, 0, 0].map(u16::to_le_bytes).concat();
            common.extend(crc.sum().to_le_bytes());
            let narrow = |v: usize| if zip64 { u32::MAX } else { v as u32 }.to_le_bytes();

            out.extend(b"PK\x03\x04");
            out.extend(&common);
            out.extend((packed.len() as u32).to_le_bytes());
            out.extend((bytes.len() as u32).to_le_bytes());
            // The local header's extra field is its own, not the directory's.
            out.extend([name.len() as u16, 4].map(u16::to_le_bytes).concat());
            out.extend(name.as_bytes());
            out.extend([0x7777u16, 0].map(u16::to_le_bytes).concat());
            out.extend(&packed);

            let mut extra = [0x7777u16, 2, 0].map(u16::to_le_bytes).concat();
            if zip64 {
                extra.extend([1u16, 24].map(u16::to_le_bytes).concat());
                extra.extend(
                    [bytes.len(), packed.len(), at]
                        .map(|v| (v as u64).to_le_bytes())
                        .concat(),
                );
            }
            dir.extend(b"PK\x01\x02\x2d\x00");
            dir.extend(&common);
            dir.extend(narrow(packed.len()));
            dir.extend(narrow(bytes.len()));
            // Lengths of the name, extra field and comment; disk, attributes.
            dir.extend(
                [name.len() as u16, extra.len() as u16, 0, 0, 0, 0, 0]
                    .map(u16::to_le_bytes)
                    .concat(),
            );
            dir.extend(narrow(at));
            dir.extend(name.as_bytes());
            dir.extend(extra);
        }
        let (at, count) = (out.len() as u64, members.len() as u64);
        out.extend(&dir);
        if zip64 {
            let end = out.len() as u64;
            out.extend(b"PK\x06\x06");
            // Its length, two versions and a disk, the directory's disk.
            out.extend([44u64, 45 | 45 << 16].map(u64::to_le_bytes).concat());
            out.extend(0u32.to_le_bytes());
            out.extend(
                [count, count, dir.len() as u64, at]
                    .map(u64::to_le_bytes)
                    .concat(),
            );
            out.extend(b"PK\x06\x07\0\0\0\0");
            out.extend(end.to_le_bytes());
            out.extend(1u32.to_le_bytes());
        }
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([count as u16; 2].map(u16::to_le_bytes).concat());
        let narrow = |v: u64| if zip64 { u32::MAX } else { v as u32 }.to_le_bytes();
        out.extend(narrow(dir.len() as u64));
        out.extend(narrow(at));
        out.extend(7u16.to_le_bytes());
        out.extend(b"comment");
        out
    }

    fn all(zip: &Zip, name: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        zip.read(name)?.read_to_end(&mut out)?;
        Ok(out)
    }

    #[test]
    fn stored_and_deflated_members_read_back_with_and_without_zip64() {
        let dir = Scratch::new().unwrap();
        let path = dir.0.join("a.zip");
        let long = b"the same again ".repeat(9000);
        for zip64 in [false, true] {
            fs::write(
                &path,
                zip(
                    &[
                        ("a/one.map", b"stored", false),
                        ("two", &long, true),
                        ("none", b"", false),
                    ],
                    zip64,
                ),
            )
            .unwrap();
            let z = Zip::open(&path).unwrap();
            assert!(z.native());
            assert_eq!(z.names().collect::<Vec<_>>(), ["a/one.map", "two", "none"]);
            assert_eq!(all(&z, "a/one.map").unwrap(), b"stored");
            assert_eq!(all(&z, "two").unwrap(), long);
            assert_eq!(all(&z, "none").unwrap(), b"");
        }
    }

    #[test]
    fn a_damaged_or_cut_zip_is_refused() {
        let dir = Scratch::new().unwrap();
        let path = dir.0.join("a.zip");
        let good = zip(&[("one", b"stored", false)], false);
        let mut bad = good.clone();
        let at = bad.windows(6).position(|w| w == b"stored").unwrap();
        bad[at] ^= 1;
        fs::write(&path, &bad).unwrap();
        assert!(
            format!("{:#}", all(&Zip::open(&path).unwrap(), "one").unwrap_err())
                .contains("damaged")
        );
        fs::write(&path, &good[..good.len() - 20]).unwrap();
        assert!(Zip::open(&path).is_err());
        fs::write(&path, b"").unwrap();
        assert!(Zip::open(&path).is_err());
    }
}
