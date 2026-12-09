//! The spill's bytes: every byte the mmap path serves for a rewritten
//! multiplayer map and a rewritten campaign map equals what the in-memory
//! path serves. The maps are built by the real builder with the sections
//! the 03a_oldmombasa break read as zero -- the scenario's script syntax
//! data (raw pointer `+0x1a8`), its script strings (`+0x1b0`) and the BSP
//! regions the BSP tag's data references point at -- and a real package
//! is applied first, as at boot. The campaign map is served as an overlay
//! over those sections (the package rewrite's shape); the multiplayer
//! map as whole rewritten bytes (the rewritten map image's shape,
//! mainmenu with its cards in it). The spill was reverted unproven
//! (8867ef4cd8, 52fecd8118); the zero reads were later traced to stale
//! kept N: slots. This test holds the spill to byte equality so it cannot
//! paper over such a region again. No disc bytes.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use content::package::{Lock, Manifest, Package};
use content::patch::{Overlay, Source};
use content_hash::Sha256;
use map::build::{Block, BspField, FixupKind, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, TagId, TagQuery};
use vfs::{
    ATTR_DIRECTORY, ATTR_READONLY, Backend, BasicInfo, Chain, DirectoryEntry, Error, FileSource,
    HostFile, Metadata, Result, Rewrite, RewriteBackend, Rewritten, VolumeInfo,
};
use workspace::{Loaded, PackageRewrite};

const KIB: usize = 1024;
const MP_PATH: &str = "maps\\shaped_mp.map";
const CAMPAIGN_PATH: &str = "maps\\03a_shaped.map";

/// Distinctive bytes no zero page or stale copy can pass for: `seed`
/// varies per section.
fn pattern(seed: u32, len: usize) -> Vec<u8> {
    (0..len as u32)
        .map(|i| (i.wrapping_mul(0x9e37_79b9) ^ seed.rotate_left(11) >> 7) as u8)
        .collect()
}

/// The scenario's script syntax data and strings, and the BSP tag's two
/// data regions: over 1 MiB together, so a rewrite that replaces them all
/// crosses the spill threshold.
struct Sections {
    syntax: Vec<u8>,
    strings: Vec<u8>,
    bsp_a: Vec<u8>,
    bsp_b: Vec<u8>,
}

impl Sections {
    fn new(seed: u32) -> Self {
        Self {
            syntax: pattern(seed, 400 * KIB),
            strings: pattern(seed ^ 0x11, 128 * KIB),
            bsp_a: pattern(seed ^ 0x22, 384 * KIB),
            bsp_b: pattern(seed ^ 0x33, 256 * KIB),
        }
    }
    /// Another set of the same lengths, sharing no byte with this one.
    fn replacement(&self) -> Self {
        Self::new((self.syntax[0] as u32) ^ 0x9d5a_6300)
    }
    /// The four blobs, in the fixed order [`section_offsets`] resolves.
    fn all(&self) -> [&[u8]; 4] {
        [&self.syntax, &self.strings, &self.bsp_a, &self.bsp_b]
    }
    fn names() -> [&'static str; 4] {
        [
            "the scenario's script syntax data",
            "the scenario's script strings",
            "the BSP tag's first data region",
            "the BSP tag's second data region",
        ]
    }
}

/// A map with a scenario that points at its script syntax and strings and
/// carries a BSP descriptor, both over raw regions the builder places.
fn shaped_map(cache: CacheType, name: &str, s: &Sections) -> Vec<u8> {
    let scenario_path = format!("invented\\scenarios\\{name}\\{name}");
    let mut set = TagSet::new(cache, name, &scenario_path);
    for g in [b"matg", b"scnr", b"sbsp"] {
        set.add_group(FourCC(*g), None, None);
    }
    set.globals = set
        .add_tag(
            FourCC(*b"matg"),
            "globals\\globals",
            TagPayload::Built(Block::zeroed(0x40)),
        )
        .unwrap();
    let syntax = set.add_raw(s.syntax.clone(), 0x1000);
    let strings = set.add_raw(s.strings.clone(), 0x1000);
    let bsp_a = set.add_raw(s.bsp_a.clone(), 0x1000);
    let bsp_b = set.add_raw(s.bsp_b.clone(), 0x1000);
    // The BSP tag: two data regions at the retail BspHeader's references.
    let mut bsp = Block::zeroed(0x23c);
    bsp.raw(0x54, RawRef::Local(bsp_a));
    bsp.raw(0xe4, RawRef::Local(bsp_b));
    let sbsp = set
        .add_tag(
            FourCC(*b"sbsp"),
            &format!("{scenario_path}_0"),
            TagPayload::Built(bsp),
        )
        .unwrap();
    let section = set.add_bsp(sbsp, None);
    // The scenario: raw pointers at the retail offsets the game reads
    // (`tags::schema`'s ScenarioHeader), and the BSP descriptor block
    // (`+0x210`, stride `0x44`: file offset, size, address, datums).
    let mut descriptor = Block::zeroed(0x44);
    descriptor
        .fixup(
            0,
            FixupKind::Bsp {
                section,
                field: BspField::FileOffset,
            },
        )
        .fixup(
            4,
            FixupKind::Bsp {
                section,
                field: BspField::Size,
            },
        )
        .fixup(
            8,
            FixupKind::Bsp {
                section,
                field: BspField::Address,
            },
        )
        .tag_id(0x14, sbsp)
        .tag_id(0x1c, TagId::NULL);
    let mut scnr = Block::zeroed(0x3e0);
    scnr.raw(0x1a8, RawRef::Local(syntax));
    scnr.raw(0x1b0, RawRef::Local(strings));
    scnr.block(0x210, 1, descriptor);
    set.scenario = set
        .add_tag(FourCC(*b"scnr"), &scenario_path, TagPayload::Built(scnr))
        .unwrap();
    set.build().unwrap().0
}

/// A package that adds a damage tag to every map, as the set does at boot.
fn adds_tag() -> Loaded {
    let text = "[package]\nformat = 1\nid = \"dmg\"\nname = \"dmg\"\n\
        [[item]]\nkind = \"tag\"\nsource = \"dmg_spill.jpt!.yaml\"\ntag = 'invented\\dmg\\spill'\nmaps = \"all\"\n";
    let manifest = Manifest::from_toml(text).unwrap();
    let files: BTreeMap<String, Vec<u8>> = [(
        "dmg_spill.jpt!.yaml".to_owned(),
        b"fields:\n  damage_lower_bound: 7.0\n".to_vec(),
    )]
    .into();
    let lock = Lock::new(
        files
            .iter()
            .map(|(n, b)| (n.clone(), Sha256::of(b)))
            .collect(),
    );
    Loaded {
        package: Package::new(manifest, lock).unwrap(),
        files,
    }
}

/// A disc of whole files on the host, each served as the region of its
/// file, so an overlay over one has an identity and can be spilled.
struct Files {
    entries: Vec<(String, PathBuf, u64, File)>,
}

impl Files {
    /// Writes `files` under `root` and serves them by their paths.
    fn write(root: &Path, files: &[(&str, Vec<u8>)]) -> Self {
        std::fs::create_dir_all(root).unwrap();
        let entries = files
            .iter()
            .map(|(path, bytes)| {
                let path_lc = path.to_ascii_lowercase();
                let file = root.join(path_lc.replace('\\', "_"));
                std::fs::write(&file, bytes).unwrap();
                let len = bytes.len() as u64;
                let handle = File::options().read(true).open(&file).unwrap();
                (path_lc, file, len, handle)
            })
            .collect();
        Self { entries }
    }

    fn find(&self, path: &str) -> Option<&(String, PathBuf, u64, File)> {
        let path = path.to_ascii_lowercase();
        self.entries.iter().find(|(p, ..)| *p == path)
    }

    fn at(&self, path: &str) -> Option<usize> {
        let path = path.to_ascii_lowercase();
        self.entries.iter().position(|(p, ..)| *p == path)
    }
}

fn meta(len: u64, dir: bool) -> Metadata {
    Metadata {
        basic: BasicInfo {
            attributes: ATTR_READONLY | if dir { ATTR_DIRECTORY } else { 0 },
            ..Default::default()
        },
        end_of_file: len,
        allocation_size: len,
    }
}

impl Backend for Files {
    fn read_only(&self) -> bool {
        true
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        if path.is_empty() || path.eq_ignore_ascii_case("maps") {
            return Ok(meta(0, true));
        }
        self.find(path)
            .map(|(_, _, len, _)| meta(*len, false))
            .ok_or(Error::ObjectNameNotFound)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let i = self.at(path).ok_or(Error::ObjectNameNotFound)?;
        let (_, _, len, handle) = &mut self.entries[i];
        let n = len.saturating_sub(offset).min(buffer.len() as u64) as usize;
        handle.seek(SeekFrom::Start(offset)).map_err(Error::from)?;
        handle.read_exact(&mut buffer[..n]).map_err(Error::from)?;
        Ok(n)
    }
    fn read_directory(&mut self, _: &str) -> Result<Vec<DirectoryEntry>> {
        Ok(Vec::new())
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        Err(Error::NotSupported)
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        let (_, file, len, _) = self.find(path)?;
        Some(HostFile {
            generation: None,
            path: file.clone(),
            offset: 0,
            len: *len,
        })
    }
}

/// Where the four sections sit in the file the bytes `map_bytes` make:
/// resolved the way the game reads them, from the scenario tag's raw
/// pointers (`+0x1a8`, `+0x1b0`) and the BSP tag's data references
/// (`+0x54`, `+0xe4`), in [`Sections::all`]'s fixed order.
fn section_offsets(map_bytes: &[u8]) -> Vec<(u64, usize)> {
    let mut map = Map::from_reader(std::io::Cursor::new(map_bytes)).unwrap();
    let scnr = map
        .read_tag_bytes(TagQuery::Id(map.scenario().expect("the scenario tag").id))
        .unwrap();
    assert!(
        scnr.len() >= 0x218,
        "the scenario is laid out with its blocks"
    );
    let word = |at: usize| u32::from_le_bytes(scnr[at..at + 4].try_into().unwrap()) as u64;
    let sbsp = map
        .tags()
        .iter()
        .find(|t| t.group == FourCC(*b"sbsp"))
        .expect("the BSP tag");
    let bsp_bytes = map.read_tag_bytes(TagQuery::Id(sbsp.id)).unwrap();
    let bsp_word = |at: usize| u32::from_le_bytes(bsp_bytes[at..at + 4].try_into().unwrap()) as u64;
    // The scenario carries one BSP descriptor.
    assert_eq!(word(0x210), 1, "the scenario's BSP descriptor block");
    vec![
        (word(0x1a8), 400 * KIB),
        (word(0x1b0), 128 * KIB),
        (bsp_word(0x54), 384 * KIB),
        (bsp_word(0xe4), 256 * KIB),
    ]
}

/// Rewrites exactly the scenario's script syntax data, script strings and
/// the BSP tag's data regions in place: the sections that read as zero in
/// the break, over a megabyte together so the overlay spills.
struct OverSections {
    original: Sections,
    replacement: Sections,
}

impl Rewrite for OverSections {
    fn wants(&self, path: &str) -> bool {
        path.eq_ignore_ascii_case(CAMPAIGN_PATH)
    }
    fn rewrite(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
        unreachable!("the backend asks for the streamed rewrite")
    }
    fn rewrite_streamed(
        &mut self,
        _: &str,
        source: &mut dyn Source,
    ) -> std::io::Result<Option<Rewritten>> {
        let original = source.read_all()?;
        let mut overlay = Overlay::new(original.len() as u64);
        let was = self.original.all();
        let now = self.replacement.all();
        let ats = section_offsets(&original);
        assert_eq!(ats.len(), was.len(), "the four sections resolve");
        for i in 0..ats.len() {
            let (at, len) = ats[i];
            assert_eq!(was[i].len(), len);
            assert_eq!(
                &original[at as usize..at as usize + len],
                was[i],
                "the original section sits where its pointer says"
            );
            overlay.write(at, now[i]);
        }
        Ok(Some(Rewritten::Over(overlay)))
    }
}

/// Rewrites the whole file, as the rewritten map image is served whole
/// (mainmenu with its cards in it).
struct Whole;

impl Rewrite for Whole {
    fn wants(&self, path: &str) -> bool {
        path.eq_ignore_ascii_case(MP_PATH)
    }
    fn rewrite(&mut self, _: &str, original: &[u8]) -> Option<Vec<u8>> {
        Some(original.to_ascii_uppercase())
    }
}

/// Reads every byte `b` serves for `path`, first in 1 MiB windows, then
/// again in windows that stride page boundaries, and reads past the end.
fn walk_every_byte(b: &mut impl Backend, path: &str) -> Vec<u8> {
    let len = b.stat(path).unwrap().end_of_file as usize;
    let mut out = vec![0u8; len];
    for w in [1 << 20, 4097, 4095] {
        let mut at = 0usize;
        while at < len {
            let end = (at + w).min(len);
            let mut buf = vec![0xeeu8; end - at];
            let mut done = 0;
            while done < buf.len() {
                match b
                    .read_at(path, (at + done) as u64, &mut buf[done..])
                    .unwrap()
                {
                    0 => panic!("a {w}-byte window at {at} ended early"),
                    n => done += n,
                }
            }
            out[at..end].copy_from_slice(&buf);
            at = end;
        }
    }
    let mut eof = [0u8; 8];
    assert_eq!(b.read_at(path, len as u64, &mut eof).unwrap(), 0);
    assert_eq!(b.read_at(path, u64::MAX, &mut eof).unwrap(), 0);
    out
}

/// Reads a `FileSource`'s whole region.
fn read_source(source: FileSource) -> Vec<u8> {
    match source {
        FileSource::Host(h) => {
            let mut f = File::open(&h.path).unwrap();
            f.seek(SeekFrom::Start(h.offset)).unwrap();
            let mut out = vec![0u8; h.len as usize];
            f.read_exact(&mut out).unwrap();
            out
        }
        FileSource::Memory(bytes) => bytes.to_vec(),
        _ => panic!("the source is not whole bytes"),
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("h2-spill-bytes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_mapped_spill_serves_the_same_bytes_as_the_heap_for_maps_and_packages() {
    let root = temp_dir("disc");
    let spill = temp_dir("spill");
    let mp_sections = Sections::new(0x5700);
    let campaign_sections = Sections::new(0x6300);
    let mp = shaped_map(CacheType::Multiplayer, "shaped_mp", &mp_sections);
    let campaign = shaped_map(CacheType::Campaign, "03a_shaped", &campaign_sections);
    assert!(
        mp.len() > 1024 * KIB,
        "the map image crosses the spill threshold"
    );
    let disc = || {
        Files::write(
            &root,
            &[(MP_PATH, mp.clone()), (CAMPAIGN_PATH, campaign.clone())],
        )
    };
    // Both paths over the same disc: the in-memory one the revert served,
    // and the spill one. The campaign map takes the package as an overlay
    // over its sections; the multiplayer map's whole bytes are rewritten.
    let campaign_rewrite = || {
        Chain(
            PackageRewrite::new(vec![adds_tag()]),
            OverSections {
                original: Sections::new(0x6300),
                replacement: campaign_sections.replacement(),
            },
        )
    };
    let mp_rewrite = || Chain(PackageRewrite::new(vec![adds_tag()]), Whole);
    let mut held_campaign = RewriteBackend::new(disc(), campaign_rewrite());
    let mut held_mp = RewriteBackend::new(disc(), mp_rewrite());
    let mut spilled_campaign =
        RewriteBackend::new(disc(), campaign_rewrite()).with_spill_dir(&spill);
    let mut spilled_mp = RewriteBackend::new(disc(), mp_rewrite()).with_spill_dir(&spill);

    // The campaign map: an overlay over the sections, mapped from the spill.
    let want = walk_every_byte(&mut held_campaign, CAMPAIGN_PATH);
    assert!(want.len() > 1024 * KIB);
    let campaign_got = walk_every_byte(&mut spilled_campaign, CAMPAIGN_PATH);
    assert_eq!(
        campaign_got, want,
        "every byte of the mapped overlay equals the held one"
    );
    // The sections the break read as zero carry their rewritten bytes, at
    // the offsets the served map's own pointers resolve to.
    let replacement = campaign_sections.replacement();
    let now = replacement.all();
    let names = Sections::names();
    let ats = section_offsets(&campaign_got);
    for i in 0..ats.len() {
        let (at, len) = ats[i];
        assert_eq!(
            &campaign_got[at as usize..at as usize + len],
            now[i],
            "{} reads through the mapping, not as zero",
            names[i]
        );
    }
    // The spill engaged: the file source is the spill file, byte for byte.
    let source = spilled_campaign.file_source(CAMPAIGN_PATH).unwrap();
    match &source {
        FileSource::Host(h) => {
            assert!(
                h.path.starts_with(&spill),
                "the host file is in the spill dir"
            );
            assert_eq!((h.offset, h.len as usize), (0, want.len()));
        }
        _ => panic!("a mapped overlay is a host file, not {:?}", source),
    }
    assert_eq!(read_source(source), want);
    assert_eq!(
        spilled_campaign.identity(CAMPAIGN_PATH),
        held_campaign.identity(CAMPAIGN_PATH)
    );

    // The multiplayer map: whole rewritten bytes, mapped from the spill.
    let want = walk_every_byte(&mut held_mp, MP_PATH);
    let got = walk_every_byte(&mut spilled_mp, MP_PATH);
    assert_eq!(
        got, want,
        "every byte of the mapped map image equals the held one"
    );
    let source = spilled_mp.file_source(MP_PATH).unwrap();
    match &source {
        FileSource::Host(h) => assert!(h.path.starts_with(&spill)),
        _ => panic!("a mapped whole file is a host file, not {:?}", source),
    }
    assert_eq!(read_source(source), want);
    assert_eq!(spilled_mp.identity(MP_PATH), held_mp.identity(MP_PATH));

    // A later backend, as the next boot, finds the spill files there.
    let mut again = RewriteBackend::new(disc(), campaign_rewrite()).with_spill_dir(&spill);
    assert_eq!(walk_every_byte(&mut again, CAMPAIGN_PATH), campaign_got);

    drop((held_campaign, held_mp, spilled_campaign, spilled_mp, again));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&spill);
}
