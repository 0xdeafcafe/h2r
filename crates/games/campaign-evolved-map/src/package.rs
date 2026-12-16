//! The Zen package inside an export bundle: the summary, name map, import
//! map, export map and export bundle entries of a cooked `.uasset`.
//!
//! A tag asset serializes as one UE5 Zen package. The summary is a fixed
//! run of offsets; the name map is a batch; the export map's 72-byte rows
//! name the tag object and give its serialized bytes' bounds (offset from
//! the end of the header). What the tag object itself contains is the
//! game's own serialization, not UE's: [`crate::Container`] hands the
//! bytes out and this module locates them.
//!
//! ```text
//! summary   u32 versioning flag, u32 header size, name (8), flags u32,
//!           cooked header size u32, then seven offsets: public export
//!           hashes, import map, export map, bundle entries, dependency
//!           bundle headers, dependency bundle entries, imported package
//!           names
//! names     i32 count, u32 byte count, u64 hash version, count x u64
//!           hashes, count x 2-byte headers, strings (no terminators)
//! imports   8-byte object indices: type in the top two bits (0 export,
//!           1 script import, 2 package import), the rest an index or a
//!           package reference
//! exports   72-byte rows: serial offset u64, serial size u64, name (8),
//!           outer, class, super, template indices, public export hash
//!           u64, flags u32, filter u8, pad
//! bundle    (local export u32, command u32) pairs
//! payload   the export's bytes at [header size + serial offset]
//! ```

use crate::Error;

/// A row of the export map: the tag object and where its bytes are.
#[derive(Debug, Clone)]
pub struct ExportEntry {
    /// The object's name from the name map.
    pub name: String,
    /// The `FName` number after the name (`_3` and so on).
    pub number: u32,
    /// The outer object's index, if any.
    pub outer: ObjectIndex,
    /// The class's index, if any.
    pub class: ObjectIndex,
    /// The super's index, if any.
    pub super_: ObjectIndex,
    /// The template's index, if any.
    pub template: ObjectIndex,
    /// The export's serialized size.
    pub serial_size: u64,
    /// The export's serialized offset from the end of the header.
    pub serial_offset: u64,
}

/// An import or object reference, one 8-byte object index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectIndex {
    /// The raw type-and-id word.
    pub raw: u64,
}

/// What an [`ObjectIndex`] points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectRef {
    /// Nothing.
    Null,
    /// An export of this package, by index.
    Export(u32),
    /// A script-path import's complete 62-bit hashed identity.
    ScriptImport(u64),
    /// An import of another package: the imported-package row and the
    /// imported public-export-hash row.
    PackageImport {
        /// The row in the imported-package list.
        package: u32,
        /// The row in the imported public-export-hash list.
        export_hash: u32,
    },
}

impl ObjectIndex {
    /// Reads the two words out of the raw index.
    pub fn resolve(&self) -> ObjectRef {
        if self.raw == u64::MAX {
            return ObjectRef::Null;
        }
        let ty = self.raw >> 62;
        let value = self.raw & ((1u64 << 62) - 1);
        match ty {
            0 => ObjectRef::Export(value as u32),
            1 => ObjectRef::ScriptImport(value),
            _ => ObjectRef::PackageImport {
                package: (value >> 32) as u32,
                export_hash: value as u32,
            },
        }
    }
}

/// A parsed Zen package.
#[derive(Debug)]
pub struct ZenPackage {
    /// The package's own name, from the summary.
    pub name: String,
    /// The name batch, in order; `FName` display indexes point here.
    pub names: Vec<String>,
    /// The import map.
    pub imports: Vec<ObjectIndex>,
    /// The imported public export hashes.
    pub export_hashes: Vec<u64>,
    /// The imported package ids, from the graph data.
    pub imported_package_ids: Vec<u64>,
    /// The export map: the tag objects.
    pub exports: Vec<ExportEntry>,
    /// The export bundle entries: `(local export, command)` pairs.
    pub bundle: Vec<(u32, u32)>,
    /// The header size: the export payload starts this far in.
    pub header_size: u32,
}

fn u32at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

impl ZenPackage {
    /// Parses a cooked package's bytes.
    pub fn read(b: &[u8]) -> Result<ZenPackage, Error> {
        if b.len() < 0x40 {
            return Err(Error::Truncated("package shorter than its summary"));
        }
        let has_versioning = u32at(b, 0);
        let header_size = u32at(b, 4);
        let name_index = u32at(b, 8);
        let name_number = u32at(b, 12);
        // 0x10: package flags; 0x14: cooked header size.
        let hashes_offset = u32at(b, 0x18) as usize;
        let import_offset = u32at(b, 0x1c) as usize;
        let export_offset = u32at(b, 0x20) as usize;
        let bundle_offset = u32at(b, 0x24) as usize;
        let dep_headers_offset = u32at(b, 0x28) as usize;
        let dep_entries_offset = u32at(b, 0x2c) as usize;
        let imported_names_offset = u32at(b, 0x30) as usize;
        if has_versioning != 0 {
            return Err(Error::Format("versioned packages are not supported"));
        }
        if header_size as usize > b.len() {
            return Err(Error::Truncated("package header past its bytes"));
        }

        // The name batch follows the summary.
        let mut p = 0x34usize;
        let count = u32at(b, p) as usize;
        p += 4;
        if count == 0 {
            return Err(Error::Format("package with no name batch"));
        }
        p += 4 + 8 + count * 8; // string byte count, hash version, hashes
        if p + count * 2 > b.len() {
            return Err(Error::Truncated("name batch past its bytes"));
        }
        let mut lens = Vec::with_capacity(count);
        for i in 0..count {
            let (d0, d1) = (b[p + i * 2], b[p + i * 2 + 1]);
            if d0 & 0x80 != 0 {
                return Err(Error::Format("UTF-16 names are not supported"));
            }
            lens.push((((d0 & 0x7f) as usize) << 8) | d1 as usize);
        }
        p += count * 2;
        let mut names = Vec::with_capacity(count);
        for len in &lens {
            if p + len > b.len() {
                return Err(Error::Truncated("name batch past its bytes"));
            }
            names.push(String::from_utf8_lossy(&b[p..p + len]).into_owned());
            p += len;
        }
        let name = |index: u32, number: u32| -> String {
            let base = names
                .get(index as usize)
                .cloned()
                .unwrap_or_else(|| format!("<name {index}>"));
            if number == 0 {
                base
            } else {
                format!("{base}_{}", number - 1)
            }
        };
        let package_name = name(name_index, name_number);

        // The maps, at the summary's offsets.
        let need = |from: usize, to: usize| -> Result<(), Error> {
            if from > to || to > b.len() {
                return Err(Error::Format("package map offsets disagree"));
            }
            Ok(())
        };
        need(hashes_offset, import_offset)?;
        need(import_offset, export_offset)?;
        need(export_offset, bundle_offset)?;
        need(dep_headers_offset, dep_entries_offset)?;
        need(dep_entries_offset, imported_names_offset)?;
        let export_hashes = (import_offset - hashes_offset) / 8;
        let import_count = (export_offset - import_offset) / 8;
        let export_count = (bundle_offset - export_offset) / 72;
        if export_count == 0 {
            return Err(Error::Format("package with no exports"));
        }
        let mut imports = Vec::with_capacity(import_count);
        for i in 0..import_count {
            imports.push(ObjectIndex { raw: u64at(b, import_offset + i * 8) });
        }
        let mut hashes = Vec::with_capacity(export_hashes);
        for i in 0..export_hashes {
            hashes.push(u64at(b, hashes_offset + i * 8));
        }
        let mut exports = Vec::with_capacity(export_count);
        for i in 0..export_count {
            let e = export_offset + i * 72;
            let obj_name = u32at(b, e + 16);
            let obj_number = u32at(b, e + 20);
            exports.push(ExportEntry {
                name: name(obj_name, obj_number),
                number: obj_number,
                outer: ObjectIndex { raw: u64at(b, e + 24) },
                class: ObjectIndex { raw: u64at(b, e + 32) },
                super_: ObjectIndex { raw: u64at(b, e + 40) },
                template: ObjectIndex { raw: u64at(b, e + 48) },
                serial_offset: u64at(b, e),
                serial_size: u64at(b, e + 8),
            });
        }

        // The bundle entries: pairs until the cell map (or the dependency
        // headers) starts.
        let bundle_end = dep_headers_offset.min(imported_names_offset);
        let bundle_count = (bundle_end - bundle_offset) / 8;
        let mut bundle = Vec::with_capacity(bundle_count);
        for i in 0..bundle_count {
            let e = bundle_offset + i * 8;
            bundle.push((u32at(b, e), u32at(b, e + 4)));
        }

        // The graph data: the imported package ids. The exact record shape
        // varies by cook; read the plain id list and stop at the bytes'
        // end rather than fail the package.
        let mut imported_package_ids = Vec::new();
        let mut q = imported_names_offset;
        if q + 4 <= b.len() {
            let package_count = u32at(b, q) as usize;
            q += 4;
            for _ in 0..package_count {
                if q + 8 > b.len() {
                    break;
                }
                imported_package_ids.push(u64at(b, q));
                q += 8;
            }
        }

        Ok(ZenPackage {
            name: package_name,
            names,
            imports,
            export_hashes: hashes,
            imported_package_ids,
            exports,
            bundle,
            header_size,
        })
    }

    /// An export's serialized bytes: the tag payload, still in the game's
    /// own serialization.
    pub fn export_payload<'a>(&self, package: &'a [u8], export: usize) -> Result<&'a [u8], Error> {
        let Some(entry) = self.exports.get(export) else {
            return Err(Error::Format("export index out of range"));
        };
        let start = self.header_size as u64 + entry.serial_offset;
        let end = start + entry.serial_size;
        if end > package.len() as u64 {
            return Err(Error::Truncated("export payload past the package"));
        }
        Ok(&package[start as usize..end as usize])
    }
}
