//! Bounds checks on the file-backed parts of a native executable. Reading
//! only headers keeps this cheap even in a build with debug information.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

pub(super) fn check(file: &mut File) -> io::Result<()> {
    let len = file.metadata()?.len();
    let mut image = Image {
        file,
        start: 0,
        len,
    };
    let valid = if cfg!(target_os = "macos") {
        image.mach()
    } else if cfg!(windows) {
        image.pe()
    } else {
        image.elf()
    };
    valid.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the executable is incomplete or has an invalid header",
        )
    })
}

struct Image<'a> {
    file: &'a mut File,
    start: u64,
    len: u64,
}

impl Image<'_> {
    fn has(&self, at: u64, size: u64) -> bool {
        at <= self.len && size <= self.len - at
    }

    fn read<const N: usize>(&mut self, at: u64) -> Option<[u8; N]> {
        self.has(at, N as u64).then_some(())?;
        let mut bytes = [0; N];
        self.file.seek(SeekFrom::Start(self.start + at)).ok()?;
        self.file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    fn elf(&mut self) -> Option<()> {
        let header = self.read::<64>(0)?;
        if &header[..7] != b"\x7fELF\x02\x01\x01"
            || !matches!(le16(&header, 16), 2 | 3)
            || le16(&header, 52) != 64
        {
            return None;
        }
        let programs = le64(&header, 32);
        let count = u64::from(le16(&header, 56));
        if programs < 64 || le16(&header, 54) != 56 || !self.has(programs, count * 56) {
            return None;
        }
        let mut code = false;
        for i in 0..count {
            let program = self.read::<56>(programs + i * 56)?;
            let len = le64(&program, 32);
            if len > 0 && !self.has(le64(&program, 8), len) {
                return None;
            }
            code |= le32(&program, 0) == 1 && le32(&program, 4) & 1 != 0 && len > 0;
        }
        let sections = le64(&header, 40);
        let count = u64::from(le16(&header, 60));
        if sections != 0 || count != 0 {
            if le16(&header, 58) != 64 || count == 0 || !self.has(sections, count * 64) {
                return None;
            }
            for i in 0..count {
                let section = self.read::<64>(sections + i * 64)?;
                let len = le64(&section, 32);
                // SHT_NOBITS has a memory size but no bytes in the file.
                if le32(&section, 4) != 8 && len > 0 && !self.has(le64(&section, 24), len) {
                    return None;
                }
            }
        }
        code.then_some(())
    }

    fn mach(&mut self) -> Option<()> {
        let header = self.read::<8>(0)?;
        if !matches!(&header[..4], b"\xca\xfe\xba\xbe" | b"\xca\xfe\xba\xbf") {
            return self.mach_slice();
        }
        let fat64 = header[3] == 0xbf;
        let width = if fat64 { 32 } else { 20 };
        let count = u64::from(be32(&header, 4));
        if !(1..=16).contains(&count) || !self.has(8, count * width) {
            return None;
        }
        for i in 0..count {
            let arch = 8 + i * width;
            let (start, len) = if fat64 {
                let arch = self.read::<32>(arch)?;
                (be64(&arch, 8), be64(&arch, 16))
            } else {
                let arch = self.read::<20>(arch)?;
                (u64::from(be32(&arch, 8)), u64::from(be32(&arch, 12)))
            };
            if start < 8 + count * width || !self.has(start, len) {
                return None;
            }
            Image {
                file: self.file,
                start,
                len,
            }
            .mach_slice()?;
        }
        Some(())
    }

    fn mach_slice(&mut self) -> Option<()> {
        let header = self.read::<32>(0)?;
        if &header[..4] != b"\xcf\xfa\xed\xfe" || le32(&header, 12) != 2 {
            return None;
        }
        let count = u64::from(le32(&header, 16));
        let end = 32 + u64::from(le32(&header, 20));
        if end > self.len || count > (end - 32) / 8 {
            return None;
        }
        let mut at = 32;
        let mut code = false;
        for _ in 0..count {
            let command = self.read::<8>(at)?;
            let size = u64::from(le32(&command, 4));
            if size < 8 || at + size > end {
                return None;
            }
            if le32(&command, 0) == 0x19 {
                // LC_SEGMENT_64 includes __LINKEDIT (symbol tables and
                // code signature) as well as the executable segments.
                if size < 72 {
                    return None;
                }
                let segment = self.read::<72>(at)?;
                let len = le64(&segment, 48);
                if len > 0 && !self.has(le64(&segment, 40), len) {
                    return None;
                }
                code |= le32(&segment, 60) & 4 != 0 && len > 0;
            }
            at += size;
        }
        (code && at == end).then_some(())
    }

    fn pe(&mut self) -> Option<()> {
        let dos = self.read::<64>(0)?;
        if &dos[..2] != b"MZ" {
            return None;
        }
        let at = u64::from(le32(&dos, 60));
        let coff = self.read::<24>(at)?;
        const EXECUTABLE_IMAGE: u16 = 0x0002;
        const DLL: u16 = 0x2000;
        if &coff[..4] != b"PE\0\0" || le16(&coff, 22) & (EXECUTABLE_IMAGE | DLL) != EXECUTABLE_IMAGE
        {
            return None;
        }
        let optional = at + 24;
        let size = u64::from(le16(&coff, 20));
        let layout = self.read::<112>(optional)?;
        if le16(&layout, 0) != 0x20b || size < 112 || !self.has(optional, size) {
            return None;
        }
        if !self.has(0, u64::from(le32(&layout, 60))) {
            return None;
        }
        let directories = u64::from(le32(&layout, 108));
        if 112 + directories * 8 > size {
            return None;
        }
        if directories > 4 {
            // The certificate directory names a file offset, not an RVA.
            let certificate = self.read::<8>(optional + 112 + 4 * 8)?;
            if !self.has(
                u64::from(le32(&certificate, 0)),
                u64::from(le32(&certificate, 4)),
            ) {
                return None;
            }
        }
        let sections = optional + size;
        let count = u64::from(le16(&coff, 6));
        if !self.has(sections, count * 40) {
            return None;
        }
        let mut code = false;
        for i in 0..count {
            let section = self.read::<40>(sections + i * 40)?;
            let len = u64::from(le32(&section, 16));
            if len > 0 && !self.has(u64::from(le32(&section, 20)), len) {
                return None;
            }
            code |= le32(&section, 36) & 0x2000_0000 != 0 && len > 0;
        }
        let symbols = u64::from(le32(&coff, 8));
        if symbols != 0 {
            let strings = symbols + u64::from(le32(&coff, 12)) * 18;
            let len = u64::from(le32(&self.read::<4>(strings)?, 0));
            if len < 4 || !self.has(strings, len) {
                return None;
            }
        }
        code.then_some(())
    }
}

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn le64(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn be64(bytes: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn refuses_a_cut(bytes: &[u8], check: fn(&mut Image<'_>) -> Option<()>) {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        let len = bytes.len() as u64;
        assert!(
            check(&mut Image {
                file: &mut file,
                start: 0,
                len
            })
            .is_some()
        );
        file.set_len(len - 20).unwrap();
        assert!(
            check(&mut Image {
                file: &mut file,
                start: 0,
                len: len - 20
            })
            .is_none()
        );
    }

    #[test]
    fn a_truncated_elf_fails_even_with_a_complete_header() {
        let mut bytes = [0; 160];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        for (at, value) in [(16, 3_u16), (52, 64), (54, 56), (56, 1)] {
            bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        for (at, value) in [(64, 1_u32), (68, 5)] {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        for (at, value) in [(32, 64_u64), (72, 120), (96, 40)] {
            bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        refuses_a_cut(&bytes, |image| image.elf());
    }

    #[test]
    fn a_truncated_mach_o_segment_fails() {
        let mut bytes = [0; 160];
        bytes[..4].copy_from_slice(b"\xcf\xfa\xed\xfe");
        for (at, value) in [
            (12, 2_u32),
            (16, 1),
            (20, 72),
            (32, 0x19),
            (36, 72),
            (92, 4),
        ] {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[80..88].copy_from_slice(&160_u64.to_le_bytes());
        refuses_a_cut(&bytes, |image| image.mach());
    }

    #[test]
    fn a_truncated_pe_section_fails() {
        let mut bytes = [0; 280];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[64..68].copy_from_slice(b"PE\0\0");
        for (at, value) in [(70, 1_u16), (84, 112), (86, 2), (88, 0x20b)] {
            bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        for (at, value) in [
            (60, 64_u32),
            (148, 240),
            (216, 40),
            (220, 240),
            (236, 0x2000_0000),
        ] {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        refuses_a_cut(&bytes, |image| image.pe());
    }
}
