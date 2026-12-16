//! The legacy `.pak` files that ship beside the containers: a footer, a
//! small index and a full directory index of entry names.
//!
//! The per-level `pakchunk<N>-Windows.pak` files of the install are empty
//! stubs: mount `/`, no entries. The large `pakchunk<N>.pak` (N `1` to
//! `13`) hold Wwise `.wem` files, compressed with the footer's methods.
//!
//! ```text
//! footer (last 224 bytes, version 11)
//!   encryption key guid 16, encrypted u32, magic 0x5A6F12E1, version u32,
//!   index offset u64, index size u64, index hash 20, methods 5 x 32
//! index
//!   mount FString, entry count u32, path-hash seed u64,
//!   [path-hash index: flag u32, offset u64, size u64, hash 20],
//!   [full directory index: flag u32, offset u64, size u64, hash 20],
//!   encoded entries (u32 size + bytes), non-encoded entries
//! full directory index
//!   u32 directory count, then per directory: name FString, u32 file count,
//!   then per file: name FString, i32 offset into the encoded entries
//! encoded entry (at its offset in the encoded blob)
//!   u32 bits: compression bits 23..29, encrypted bit 22, block count bits
//!   6..22, 32-bit-size bits 29..31, block size shift bits 0..6;
//!   then offset, uncompressed, compressed (u32 or u64 by the flag bits),
//!   then u32 block sizes when the block count is over one
//! ```

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::Error;

const MAGIC: u32 = 0x5A6F_12E1;
const FOOTER_SIZE: usize = 224;

/// A `.pak` entry as the encoded blob records it.
#[derive(Debug, Clone)]
pub struct PakEntry {
    /// The entry's name, `/`-separated from the index root.
    pub name: String,
    /// The entry's data offset in the file.
    pub offset: u64,
    /// The compressed size.
    pub compressed: u64,
    /// The decompressed size.
    pub uncompressed: u64,
    /// The compression method name ("" stored).
    pub method: String,
    /// The compressed block size.
    pub block_size: u64,
    /// The serialized entry size: how far the data starts past `offset`.
    pub entry_size: u64,
    /// The block sizes, when the entry has more than one.
    pub block_sizes: Vec<u32>,
}

/// An opened `.pak`.
pub struct Pak {
    file: File,
    entries: Vec<PakEntry>,
    mount_point: String,
}

fn read_exact_at(file: &mut File, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
    use std::io::Seek;
    file.seek(std::io::SeekFrom::Start(offset))?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

fn fstring(bytes: &[u8], p: &mut usize) -> Result<String, Error> {
    if *p + 4 > bytes.len() {
        return Err(Error::Truncated("pak string past the end"));
    }
    let len = i32::from_le_bytes(bytes[*p..*p + 4].try_into().unwrap());
    *p += 4;
    if len <= 0 {
        return Err(Error::Format("empty or UTF-16 pak string"));
    }
    let len = len as usize - 1;
    if *p + len + 1 > bytes.len() {
        return Err(Error::Truncated("pak string past the end"));
    }
    let s = String::from_utf8_lossy(&bytes[*p..*p + len]).into_owned();
    *p += len + 1;
    Ok(s)
}

impl Pak {
    /// Opens a `.pak`, reads its footer and index and lists its entries.
    pub fn open(path: &Path) -> Result<Pak, Error> {
        let len = std::fs::metadata(path)?.len();
        if len < FOOTER_SIZE as u64 {
            return Err(Error::Truncated("pak shorter than its footer"));
        }
        let mut file = File::open(path)?;
        let footer = read_exact_at(&mut file, len - FOOTER_SIZE as u64, FOOTER_SIZE)?;
        let u32at = |o: usize| u32::from_le_bytes(footer[o..o + 4].try_into().unwrap());
        if u32at(20) != MAGIC {
            return Err(Error::Format("not a pak: bad magic"));
        }
        let version = u32at(24);
        if version != 11 {
            return Err(Error::Format("unsupported pak version"));
        }
        if u32at(16) != 0 {
            return Err(Error::Format("encrypted pak indexes are not supported"));
        }
        let index_offset = u64::from_le_bytes(footer[28..36].try_into().unwrap());
        let index_size = u64::from_le_bytes(footer[36..44].try_into().unwrap());
        let mut methods = Vec::with_capacity(5);
        for i in 0..5 {
            let e = &footer[64 + i * 32..64 + (i + 1) * 32];
            let end = e.iter().position(|&b| b == 0).unwrap_or(e.len());
            methods.push(String::from_utf8_lossy(&e[..end]).into_owned());
        }

        let index = read_exact_at(&mut file, index_offset, index_size as usize)?;
        let mut p = 0usize;
        let mount_point = fstring(&index, &mut p)?;
        let _entry_count = {
            if p + 4 > index.len() {
                return Err(Error::Truncated("pak entry count"));
            }
            let n = u32::from_le_bytes(index[p..p + 4].try_into().unwrap());
            p += 4;
            n
        };
        // Path-hash seed.
        p += 8;
        // The path-hash index and the full directory index: flag, then
        // offset, size and hash when set.
        let mut fdi = None;
        for _ in 0..2 {
            if p + 4 > index.len() {
                return Err(Error::Truncated("pak index table flags"));
            }
            let present = u32::from_le_bytes(index[p..p + 4].try_into().unwrap());
            p += 4;
            if present != 0 {
                if p + 36 > index.len() {
                    return Err(Error::Truncated("pak index table header"));
                }
                let off = u64::from_le_bytes(index[p..p + 8].try_into().unwrap());
                let size = u64::from_le_bytes(index[p + 8..p + 16].try_into().unwrap());
                p += 36;
                fdi = Some((off, size));
            }
        }
        if p + 4 > index.len() {
            return Err(Error::Truncated("encoded entries size"));
        }
        let encoded_size = u32::from_le_bytes(index[p..p + 4].try_into().unwrap()) as usize;
        p += 4;
        if p + encoded_size > index.len() {
            return Err(Error::Truncated("encoded entries"));
        }
        let encoded = &index[p..p + encoded_size];

        let mut entries = Vec::new();
        if let Some((off, size)) = fdi {
            let dir = read_exact_at(&mut file, off, size as usize)?;
            let mut q = 0usize;
            if q + 4 > dir.len() {
                return Err(Error::Truncated("pak directory count"));
            }
            let dir_count = u32::from_le_bytes(dir[q..q + 4].try_into().unwrap());
            q += 4;
            for _ in 0..dir_count {
                let dir_name = fstring(&dir, &mut q)?;
                if q + 4 > dir.len() {
                    return Err(Error::Truncated("pak file count"));
                }
                let file_count = u32::from_le_bytes(dir[q..q + 4].try_into().unwrap());
                q += 4;
                for _ in 0..file_count {
                    let file_name = fstring(&dir, &mut q)?;
                    if q + 4 > dir.len() {
                        return Err(Error::Truncated("pak file entry"));
                    }
                    let at = u32::from_le_bytes(dir[q..q + 4].try_into().unwrap());
                    q += 4;
                    let full = if dir_name == "/" || dir_name.is_empty() {
                        file_name.clone()
                    } else {
                        format!("{}/{}", dir_name.trim_end_matches('/'), file_name)
                    };
                    entries.push((full, at));
                }
            }
        }
        let mut parsed = Vec::with_capacity(entries.len());
        for (name, at) in entries {
            let e = read_encoded(encoded, at as usize, &methods)?;
            parsed.push(PakEntry { name, ..e });
        }

        Ok(Pak {
            file,
            entries: parsed,
            mount_point,
        })
    }

    /// The entries the directory index lists.
    pub fn entries(&self) -> &[PakEntry] {
        &self.entries
    }

    /// The index's mount point (`/` for the stub paks of this install).
    pub fn mount_point(&self) -> &str {
        &self.mount_point
    }

    /// Reads an entry's bytes decompressed.
    pub fn read_entry(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let index = self
            .entries
            .iter()
            .position(|e| e.name == name)
            .ok_or(Error::Format("no such pak entry"))?;
        let entry = self.entries[index].clone();
        if entry.method.is_empty() {
            return read_exact_at(
                &mut self.file,
                entry.offset + entry.entry_size,
                entry.uncompressed as usize,
            );
        }
        if entry.method != "Oodle" {
            return Err(Error::UnsupportedMethod(0));
        }
        // Blocks: the entry's data runs as stored block sizes after the
        // serialized entry; each decompresses to at most block_size.
        let mut out = Vec::with_capacity(entry.uncompressed as usize);
        let mut pos = entry.offset + entry.entry_size;
        let mut left = entry.uncompressed;
        let block_sizes = if entry.block_sizes.is_empty() {
            // One block: the whole compressed run follows the entry.
            vec![entry.compressed as u32]
        } else {
            entry.block_sizes.clone()
        };
        if entry.block_size == 0 && block_sizes.len() != 1 {
            return Err(Error::Format(
                "zero pak block size requires one compressed block",
            ));
        }
        for size in block_sizes {
            // Compact single-block entries omit the limit: the entire
            // declared uncompressed payload belongs to that block.
            let take = if entry.block_size == 0 {
                left
            } else {
                left.min(entry.block_size)
            };
            let buf = read_exact_at(&mut self.file, pos, size as usize)?;
            let decoded = crate::ucas::decode_oodle(&buf, take as usize)
                .map_err(|e| Error::Decode(e.to_string()))?;
            out.extend_from_slice(&decoded);
            left -= take;
            pos += size as u64;
        }
        if left != 0 {
            return Err(Error::Format("pak entry blocks do not cover it"));
        }
        Ok(out)
    }
}

/// Reads one entry from the encoded-entries blob at `at`.
fn read_encoded(encoded: &[u8], at: usize, methods: &[String]) -> Result<PakEntry, Error> {
    if at + 4 > encoded.len() {
        return Err(Error::Truncated("encoded entry header"));
    }
    let bits = u32::from_le_bytes(encoded[at..at + 4].try_into().unwrap());
    let mut p = at + 4;
    let compression = (bits >> 23) & 0x3f;
    let encrypted = bits & (1 << 22) != 0;
    if encrypted {
        return Err(Error::Format("encrypted pak entries are not supported"));
    }
    let block_count = (bits >> 6) & 0xffff;
    let mut block_size = bits & 0x3f;
    if block_size == 0x3f {
        if p + 4 > encoded.len() {
            return Err(Error::Truncated("encoded entry block size"));
        }
        block_size = u32::from_le_bytes(encoded[p..p + 4].try_into().unwrap());
        p += 4;
    } else {
        block_size <<= 11;
    }
    let var_int = |bit: u32, p: &mut usize| -> Result<u64, Error> {
        let four = bits & (1 << bit) != 0;
        let n = if four { 4 } else { 8 };
        if *p + n > encoded.len() {
            return Err(Error::Truncated("encoded entry field"));
        }
        let v = if four {
            u32::from_le_bytes(encoded[*p..*p + 4].try_into().unwrap()) as u64
        } else {
            u64::from_le_bytes(encoded[*p..*p + 8].try_into().unwrap())
        };
        *p += n;
        Ok(v)
    };
    let offset = var_int(31, &mut p)?;
    let uncompressed = var_int(30, &mut p)?;
    let compressed = if compression == 0 {
        uncompressed
    } else {
        var_int(29, &mut p)?
    };

    let mut block_sizes = Vec::new();
    if block_count > 1 {
        for _ in 0..block_count {
            if p + 4 > encoded.len() {
                return Err(Error::Truncated("encoded entry blocks"));
            }
            block_sizes.push(u32::from_le_bytes(encoded[p..p + 4].try_into().unwrap()));
            p += 4;
        }
    }

    // The serialized entry the data follows: what read skips over.
    let entry_size = serialized_entry_size(compression, block_count);

    Ok(PakEntry {
        name: String::new(),
        offset,
        compressed,
        uncompressed,
        method: if compression == 0 {
            String::new()
        } else {
            methods
                .get(compression as usize - 1)
                .cloned()
                .unwrap_or_default()
        },
        block_size: block_size as u64,
        entry_size,
        block_sizes,
    })
}

/// The size of the serialized (non-encoded) entry the data blocks follow:
/// offset, compressed, uncompressed (u64 each), compression u32, hash 20,
/// the blocks (u64 pair each) when compressed, the encrypted flag u8 and
/// the block size u32.
fn serialized_entry_size(compression: u32, block_count: u32) -> u64 {
    let mut n = 8 + 8 + 8 + 4 + 20;
    if compression != 0 {
        n += 4 + 16 * u64::from(block_count);
    }
    n + 1 + 4
}

#[cfg(test)]
mod single_block_tests {
    use super::*;

    #[test]
    fn zero_block_limit_reads_the_declared_single_payload() {
        let path =
            std::env::temp_dir().join(format!("evolved-pak-single-{}.bin", std::process::id()));
        let bytes = b"invented stored Oodle block";
        let payload = [&[0x4c, 0x06][..], bytes.as_slice()].concat();
        std::fs::write(&path, &payload).unwrap();
        let mut pak = Pak {
            file: File::open(&path).unwrap(),
            mount_point: String::new(),
            entries: vec![PakEntry {
                name: "single".into(),
                offset: 0,
                compressed: payload.len() as u64,
                uncompressed: bytes.len() as u64,
                method: "Oodle".into(),
                block_size: 0,
                entry_size: 0,
                block_sizes: Vec::new(),
            }],
        };
        assert_eq!(pak.read_entry("single").unwrap(), bytes);
        drop(pak);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn installed_project_config_can_read_implicit_single_blocks() {
        let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS") else {
            return;
        };
        let mut pak =
            Pak::open(&std::path::PathBuf::from(paks).join("pakchunk0-Windows.pak")).unwrap();
        let bytes = pak
            .read_entry("Meteorite/Config/DefaultEngine.ini")
            .unwrap();
        assert!(
            std::str::from_utf8(&bytes)
                .unwrap()
                .contains("GameMapsSettings")
        );
    }
}
