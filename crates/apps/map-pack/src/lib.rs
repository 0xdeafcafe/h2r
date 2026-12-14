//! Shared Map Pack disc reader and hard disk layout. The desktop caller
//! separately handles title updates, existing offers and the tag store.
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_common::safe_out::OutDir;
use content::patch_lvl;
use xiso::{Entry, Xiso};

pub const HALO2_TITLE: u32 = 0x4D53_0064;
/// Where the disc keeps its content packages, one directory per package.
const DLC_DIR: &str = "/demos/dlc/";
/// Where the disc keeps one signed copy of the update per base disc version.
const UPDATE_DIR: &str = "/demos/update/Updates/";
const UPDATE_STEM: &str = "default.xbe.";
/// FATX allows 42 bytes per name (docs/runtime/vfs/storage.md).
const FATX_NAME_MAX: usize = 42;
const CONTENT_META: &str = "contentmeta.xbx";
/// The name an installed package's metadata is written under.
const CONTENT_META_NAME: &str = "ContentMeta.xbx";
/// The map list entry 1.0 reads: written by us, never copied from the disc.
pub const PATCH_V2: &str = "patch.lvl";
/// The update's map list, one record per map in the disc package.
const PATCH_V3: &str = "patch_v3.lvl";
/// 0x2d400 bytes a record; a disc package holds a handful.
const PATCH_V3_MAX: u32 = 64 << 20;
/// ContentMeta.xbx is a header, names and a file table: about 1 KB on the
/// map pack. Anything far bigger is not one.
const CONTENT_META_MAX: u32 = 1 << 20;

/// One content package on the disc.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    /// The disc directory's name: 8 hex digits.
    pub dir: String,
    /// That name's value: the package number.
    pub number: u32,
    pub files: Vec<Entry>,
}

/// What the disc holds, found from its directory tree alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub packages: Vec<Package>,
    /// `default.xbe.NN` copies, by NN (the base disc's certificate version).
    pub updates: Vec<(u32, Entry)>,
}

impl Plan {
    pub fn from_entries(entries: &[Entry]) -> Result<Self> {
        let mut packages: Vec<Package> = Vec::new();
        let mut updates = Vec::new();
        for e in entries {
            let lower = e.path.to_ascii_lowercase();
            if let Some(rest) = lower.strip_prefix(DLC_DIR) {
                let parts: Vec<&str> = rest.split('/').collect();
                let dir = &e.path[DLC_DIR.len()..DLC_DIR.len() + parts[0].len()];
                let number = match u32::from_str_radix(dir, 16) {
                    Ok(n) if dir.len() == 8 => n,
                    // maps.png and the like sit beside the packages.
                    _ => continue,
                };
                match parts.as_slice() {
                    [_] if e.is_dir => packages.push(Package { dir: dir.to_string(), number, files: Vec::new() }),
                    [_, name] if !e.is_dir => {
                        check_fatx_name(name, &e.path)?;
                        let pkg = packages
                            .iter_mut()
                            .find(|p| p.dir == dir)
                            .with_context(|| format!("{} is outside a listed package", e.path))?;
                        pkg.files.push(e.clone());
                    }
                    _ => bail!("unexpected entry {} in a content package", e.path),
                }
            } else if let Some(rest) = lower.strip_prefix(&UPDATE_DIR.to_ascii_lowercase())
                && let Some(n) = rest.strip_prefix(UPDATE_STEM)
                && let (Ok(n), false) = (n.parse::<u32>(), e.is_dir)
            {
                updates.push((n, e.clone()));
            }
        }
        packages.retain(|p| !p.files.is_empty());
        if packages.is_empty() {
            bail!("no content packages under {DLC_DIR}: is this the Multiplayer Map Pack disc?");
        }
        for p in &packages {
            let has_meta = p.files.iter().any(is_content_meta);
            if !has_meta {
                bail!("package {} has no ContentMeta.xbx", p.dir);
            }
        }
        updates.sort_by_key(|(n, _)| *n);
        Ok(Self { packages, updates })
    }

    /// The update copy signed for a base disc with this certificate version.
    pub fn update_for(&self, base_version: u32) -> Option<&Entry> {
        self.updates.iter().find(|(n, _)| *n == base_version & 0xff).map(|(_, e)| e)
    }
}

pub fn file_name(file: &Entry) -> &str {
    file.path.rsplit('/').next().unwrap_or_default()
}

fn is_content_meta(file: &Entry) -> bool {
    file_name(file).eq_ignore_ascii_case(CONTENT_META)
}

pub fn is_named(file: &Entry, name: &str) -> bool {
    file_name(file).eq_ignore_ascii_case(name)
}

fn is_map(file: &Entry) -> bool {
    file_name(file).to_ascii_lowercase().ends_with(".map")
}

fn check_fatx_name(name: &str, path: &str) -> Result<()> {
    if name.is_empty() || name.len() > FATX_NAME_MAX || !name.is_ascii() {
        bail!("{path}: name is not a valid FATX name");
    }
    Ok(())
}

/// The offer ID of the package that carries record `index` (from 0) of disc
/// package `number`'s `patch_v3.lvl`: Halo 2's title ID in the high half,
/// `number << 8 | (index + 1)` in the low half. So disc package 1's two maps
/// are `4d53006400000101` and `...0102`, package 3's five are `...0301` to
/// `...0305`. Never the bare package number an older import used.
pub fn map_offer(number: u32, index: usize) -> Result<u64> {
    if number == 0 || number > 0x00ff_ffff || index >= 0xff {
        bail!("package {number:08x} record {index} has no offer ID in this scheme");
    }
    Ok(vfs::offer_id(HALO2_TITLE, number << 8 | (index as u32 + 1)))
}

/// One installed package: one map, served to 1.0 with its own `patch.lvl`.
#[derive(Debug, Clone, PartialEq)]
pub struct MapPackage {
    /// The disc package it comes from.
    pub source: String,
    pub offer: u64,
    /// The map file on the disc, installed under its own name.
    pub map: Entry,
    /// The record's map id: the map list slot it fills.
    pub map_id: u32,
    /// The disc's ContentMeta.xbx with this package's offer ID, signed.
    pub meta: Vec<u8>,
    /// Version 2, one record, made from the map's `patch_v3.lvl` record.
    pub patch_lvl: Vec<u8>,
    /// Other files carried over byte for byte (ContentImage.xbx).
    pub extras: Vec<Entry>,
}

/// Where the offer ID sits in a ContentMeta.xbx header (docs/formats/content/map-pack.md 7).
const META_OFFER: usize = 0x28;

/// A package's ContentMeta.xbx as this console's installer writes it, for
/// the package with `offer`: the disc's copy carries an all-zero signature
/// and XAPI refuses it until it is signed with the console's hard disk key
/// (`kernel::content`). The offer ID is inside the signed header, so it is
/// changed first. The file table and its digest stay as on the disc: 1.0
/// doesn't hash the package's files (docs/formats/content/map-pack.md 8.4).
fn content_meta_for(disc: &[u8], path: &str, offer: u64) -> Result<Vec<u8>> {
    let mut meta = disc.to_vec();
    let header = meta.get(0x18..0x1c).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    if header.is_some_and(|h| h >= META_OFFER + 8 && h <= meta.len()) {
        meta[META_OFFER..META_OFFER + 8].copy_from_slice(&offer.to_le_bytes());
    }
    kernel::content::sign(&mut meta, HALO2_TITLE).with_context(|| path.to_string())?;
    if header.is_none_or(|h| h < META_OFFER + 8) {
        bail!("{path}: the header is too short to hold an offer ID");
    }
    Ok(meta)
}

/// The packages to install: one per map, from each disc package's
/// `patch_v3.lvl`. Reads each package's ContentMeta.xbx and patch_v3.lvl and
/// checks everything before anything is written. The disc's own `patch.lvl`
/// (a Lockout record, docs/formats/content/map-pack.md 8.5) and `patch_v3.lvl` are never
/// installed.
pub fn layout<R: Read + Seek>(iso: &mut Xiso<R>, plan: &Plan) -> Result<Vec<MapPackage>> {
    let mut out: Vec<MapPackage> = Vec::new();
    for p in &plan.packages {
        let meta_entry = p.files.iter().find(|f| is_content_meta(f)).expect("checked by the plan");
        if meta_entry.size > CONTENT_META_MAX {
            bail!("{} is {} bytes, too big for a content header", meta_entry.path, meta_entry.size);
        }
        let disc_meta = iso.read(meta_entry)?;
        let Some(v3_entry) = p.files.iter().find(|f| is_named(f, PATCH_V3)) else {
            bail!("package {} has no {PATCH_V3}", p.dir);
        };
        if v3_entry.size > PATCH_V3_MAX {
            bail!("{} is {} bytes, too big for a map list", v3_entry.path, v3_entry.size);
        }
        let v3 = iso.read(v3_entry)?;
        let records = patch_lvl::v3_records(&v3).with_context(|| v3_entry.path.clone())?;
        let extras: Vec<Entry> = p
            .files
            .iter()
            .filter(|f| !is_content_meta(f) && !is_map(f) && !is_named(f, PATCH_V2) && !is_named(f, PATCH_V3))
            .cloned()
            .collect();
        let mut used = Vec::new();
        for (i, record) in records.iter().enumerate() {
            let name = patch_lvl::map_name(record).with_context(|| format!("{} record {i}", v3_entry.path))?;
            let file = format!("{name}.map");
            let Some(map) = p.files.iter().find(|f| is_named(f, &file)) else {
                bail!("{} record {i} names {file}, which package {} doesn't have", v3_entry.path, p.dir);
            };
            if used.contains(&map.path) {
                bail!("{} names {file} twice", v3_entry.path);
            }
            used.push(map.path.clone());
            // Made, then checked as 1.0 checks it.
            let lvl = patch_lvl::v2_from_v3(record)?;
            patch_lvl::validate_v2(&lvl)?;
            let map_id = patch_lvl::v2_map_id(&lvl);
            if let Some(other) = out.iter().find(|m| file_name(&m.map).eq_ignore_ascii_case(&file)) {
                bail!("{file} is already in package {}", other.source);
            }
            if let Some(other) = out.iter().find(|m| m.map_id == map_id) {
                bail!("{file} and {} share map id {map_id:#x}", other.map.path);
            }
            let offer = map_offer(p.number, i)?;
            out.push(MapPackage {
                source: p.dir.clone(),
                offer,
                map: map.clone(),
                map_id,
                meta: content_meta_for(&disc_meta, &meta_entry.path, offer)?,
                patch_lvl: lvl,
                extras: extras.clone(),
            });
        }
        if let Some(stray) = p.files.iter().find(|f| is_map(f) && !used.contains(&f.path)) {
            bail!("{} has no record in {}", stray.path, v3_entry.path);
        }
    }
    Ok(out)
}

/// Output path components, relative to the data root, for one file of the
/// package with `offer`. Matches `vfs::Config::content_dir`.
fn package_components(offer: u64, name: &str) -> Vec<String> {
    [
        "disk",
        "Partition1",
        "TDATA",
        &format!("{HALO2_TITLE:08X}"),
        vfs::CONTENT_DIR,
        &vfs::content_dir_name(offer),
        name,
    ]
    .map(str::to_string)
    .to_vec()
}

/// Write the validated packages using the same no-clobber rules for both
/// callers. A dry run only returns the planned paths.
pub fn write_offers<R: Read + Seek>(
    iso: &mut Xiso<R>,
    packages: &[MapPackage],
    out: &OutDir,
    data_root: &Path,
    dry_run: bool,
) -> Result<Vec<PathBuf>> {
    let at = |comps: &[String]| comps.iter().fold(data_root.to_path_buf(), |a, c| a.join(c));
    let mut written = Vec::new();
    for m in packages {
        let generated = [(CONTENT_META_NAME, &m.meta), (PATCH_V2, &m.patch_lvl)];
        for (name, bytes) in generated {
            let comps = package_components(m.offer, name);
            written.push(if dry_run { at(&comps) } else { out.write(&comps, bytes)? });
        }
        for f in std::iter::once(&m.map).chain(&m.extras) {
            let comps = package_components(m.offer, file_name(f));
            written.push(if dry_run {
                at(&comps)
            } else {
                out.write_with(&comps, |w| iso.copy_to(f, w).map(drop).map_err(|e| std::io::Error::other(e.to_string())))
                    .with_context(|| format!("writing {}", f.path))?
            });
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_ids_keep_the_title_and_never_reuse_a_package_number() {
        assert_eq!(map_offer(1, 0).unwrap(), 0x4D53_0064_0000_0101);
        assert_eq!(map_offer(3, 4).unwrap(), 0x4D53_0064_0000_0305);
        assert_eq!(map_offer(2, 1).unwrap() >> 32, u64::from(HALO2_TITLE));
        assert!(map_offer(0, 0).is_err());
        assert!(map_offer(1, 0xff).is_err());
        assert!(map_offer(0x0100_0000, 0).is_err());
        for n in 1..=3 {
            assert_ne!(map_offer(n, 0).unwrap(), vfs::offer_id(HALO2_TITLE, n));
        }
    }
}
