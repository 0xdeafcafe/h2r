//! `h2 h1 info|tags` and `h2 import halo1`: the Halo 1 (Combat Evolved)
//! disc and its cache files, step 1 of the campaigns work
//! (docs/games/h1/campaign/campaign.md, docs/games/h1/assets/map-format.md).
//!
//! The import puts the disc's and Custom Edition maps into the tag store
//! ([`crate::h1_store_import`]).
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_help::Help;
use h1_map::disc::{self, Disc};
use h1_map::{Group, H1Map, HEADER_LEN};
use xiso::{Entry, Xiso};

use crate::safe_out::OutDir;

static HELP: Help = Help {
    name: "h2 h1",
    usage: &[
        "h2 h1 info ISO|MAP [MAP]",
        "h2 h1 tags ISO|MAP [MAP] [--group G]",
        "h2 h1 bitmap ISO|MAP [MAP] TAG --out DIR [--mips] [--force]",
        "h2 h1 sound ISO|MAP [MAP] TAG --out DIR [--force]",
        "h2 h1 store status|errors [--data DIR]",
        "h2 h1 cards [OPTIONS]",
    ],
    summary: "Look inside the Halo 1 disc and its cache files.",
    commands: &[
        ("info", "a disc's title and each map's header; or a map's header, tag index and tag counts"),
        ("tags", "every tag of a map, or one group's: ID, group, data range, name"),
        ("bitmap", "decode one bitmap tag to PNGs, one per image, cube face and volume slice"),
        ("sound", "decode one sound tag's permutations to 16-bit PCM WAV files"),
        ("store", "what the tag store holds of Halo 1 (`h2 h1 store --help`)"),
        ("cards", "render each level's menu picture (`h2 h1 cards --help`)"),
    ],
    options: &[
        ("--group <G>", "tags: only this tag group, such as scnr"),
        ("--out <DIR>", "bitmap, sound: where to write the files (required)"),
        ("--mips", "bitmap: also write every mip level"),
        ("--force", "bitmap, sound: replace files that already exist"),
    ],
    sections: &[(
        "ARGUMENTS",
        &[
            ("ISO|MAP", "a Halo 1 disc, or a .map file"),
            ("MAP", "a map name on the disc, such as a30"),
            ("TAG", "a tag's path, as `h2 h1 tags --group bitm` prints it (snd! for sound)"),
        ],
    )],
    examples: &[
        "h2 h1 info disc/halo1.iso",
        "h2 h1 tags disc/halo1.iso a30 --group bitm",
        "h2 h1 tags disc/halo1.iso a30 --group snd!",
        "h2 h1 store status",
    ],
    see: &[
        "docs/games/h1/assets/map-format.md",
        "docs/games/h1/assets/bitmaps.md",
        "docs/games/h1/assets/sounds.md",
        "docs/games/h1/asset-store.md",
    ],
};

static HELP_IMPORT: Help = Help {
    name: "h2 import halo1",
    usage: &["h2 import halo1 [HALO1_ISO] [OPTIONS]"],
    summary: "Import Halo: Combat Evolved into the tag store.",
    commands: &[],
    options: &[
        ("--ce <DIR>", "a folder of Custom Edition maps (version 609); repeatable"),
        ("--data <DIR>", "the data root, as for `h2 play`"),
        ("--disc <ISO>", "the Halo 2 disc it builds on (default: $H2_DISC, else beside the Halo 1 disc, else disc/halo2.iso)"),
        ("--only <LEVEL>", "import only this level, such as a30; repeatable"),
        ("--force", "convert every source again, even one already imported"),
        ("--dry-run", "say what would be imported; write nothing"),
        ("--no-halo2-check", "import without Halo 2 extracted into the store (no level is then listed)"),
        ("--no-cards", "do not render the levels' menu pictures afterwards"),
        ("--verify-memo", "convert memoised items anyway; name each difference, exit non-zero on one"),
    ],
    sections: &[
        (
            "ARGUMENTS",
            &[("HALO1_ISO", "the Halo 1 disc (default: disc/halo1.iso; may be absent with --ce)")],
        ),
        (
            "SOURCES",
            &[
                ("disc", "its maps: campaign in level order, then multiplayer by name"),
                ("--ce", "default: h1pc/ then h1pcce/ beside the Halo 2 disc, those that exist"),
                ("official levels", "dangercanyon, deathisland, gephyrophobia, icefields, infinity, timberland: need bitmaps.map and sounds.map"),
                ("community maps", "need every resource map their tags use; a missing one is named"),
            ],
        ),
        (
            "ENVIRONMENT",
            &[
                ("H2_DISC", "the Halo 2 disc"),
                ("H2_HALO1=0", "`h2 play`, `h2 run` and `h2 serve` skip this import (like --no-halo1)"),
            ],
        ),
        ("EXIT STATUS", &[("0", "every level imported and listed"), ("1", "a level is not listed, or a step failed")]),
    ],
    examples: &[
        "h2 import halo1",
        "h2 import halo1 --only a30 --dry-run",
        "h2 import halo1 --ce ~/halo/ce-maps --force",
    ],
    see: &["docs/games/h1/asset-store.md"],
};

/// The error for a failed parse: an unknown flag gets the closest
/// suggestion, anything else the usage line.
pub(crate) fn parse_failed(help: &Help, e: String) -> anyhow::Error {
    match e.strip_prefix("unknown option ") {
        Some(flag) => help.unknown(flag),
        None => help.error(e),
    }
}

/// A compressed Halo 1 map is tens of MB; refuse to buffer anything absurd.
const MAP_MAX: u32 = 512 << 20;

pub fn run(args: Vec<String>) -> Result<()> {
    let Some((sub, rest)) = args.split_first() else {
        return Err(HELP.error("expected a command"));
    };
    if matches!(sub.as_str(), "info" | "tags" | "bitmap" | "sound") && rest.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    match sub.as_str() {
        "info" => info(rest),
        "tags" => tags(rest),
        "bitmap" => bitmap(rest),
        "sound" => sound(rest),
        "store" => crate::h1_store_import::run_store(rest),
        "cards" => crate::h1_cards::run(rest),
        "-h" | "--help" => HELP.exit(),
        other => Err(HELP.error(format!("unknown h1 command {other}"))),
    }
}

/// `h2 import <what>`: `halo1` or `halo3`.
pub fn run_import(args: Vec<String>) -> Result<()> {
    match args.split_first() {
        Some((what, rest)) if what == "halo1" => import(rest),
        Some((what, rest)) if what == "halo3" => crate::h3_store_import::run(rest),
        Some((what, _)) if what != "-h" && what != "--help" => {
            bail!(
                "unknown import {what}: `h2 import halo1`, `h2 import halo3`, or `h2 import-mappack` for the map pack"
            )
        }
        _ => HELP_IMPORT.exit(),
    }
}

/// The positional arguments and `--group` of `h1 info|tags`.
#[derive(Debug, PartialEq)]
pub struct ViewArgs {
    pub path: PathBuf,
    pub map: Option<String>,
    pub group: Option<Group>,
}

pub fn parse_view(args: &[String], allow_group: bool) -> Result<ViewArgs, String> {
    let (mut path, mut map, mut group) = (None, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--group" if allow_group => {
                let g = it.next().ok_or("--group needs a group, such as scnr")?;
                group = Some(Group::parse(g).ok_or_else(|| format!("{g} is not a tag group"))?);
            }
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ if path.is_none() => path = Some(PathBuf::from(a)),
            _ if map.is_none() => map = Some(a.clone()),
            _ => return Err(format!("unexpected argument {a}")),
        }
    }
    Ok(ViewArgs {
        path: path.ok_or("missing the disc or map")?,
        map,
        group,
    })
}

/// What `h1 info|tags` was pointed at.
enum Source {
    Disc(Disc, Xiso<BufReader<File>>),
    Map(String, H1Map),
}

fn open_source(path: &Path, map: Option<&str>) -> Result<Source> {
    crate::safe_out::protect(path);
    let f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let Ok(mut iso) = Xiso::open(BufReader::new(f)) else {
        if map.is_some() {
            bail!(
                "{} is not a disc image, so it takes no map name",
                path.display()
            );
        }
        let f = File::open(path)?;
        let m =
            H1Map::from_reader(BufReader::new(f)).with_context(|| path.display().to_string())?;
        return Ok(Source::Map(path.display().to_string(), m));
    };
    let d = Disc::open(&mut iso)?;
    match map {
        None => Ok(Source::Disc(d, iso)),
        Some(name) => {
            let e = d
                .map(name)
                .with_context(|| format!("no map {name} on the disc"))?
                .clone();
            // `h1 bitmap` shows a P8 bump map's normals through the
            // disc's palette.
            Ok(Source::Map(
                disc::file_name(&e).to_string(),
                read_map(&mut iso, &e)?.with_bump_palette(d.bump_palette.clone().ok()),
            ))
        }
    }
}

fn read_map<R: Read + Seek>(iso: &mut Xiso<R>, e: &Entry) -> Result<H1Map> {
    if e.size > MAP_MAX {
        bail!("{} is {} bytes, too big for a map", e.path, e.size);
    }
    let bytes = iso.read(e)?;
    H1Map::from_reader(Cursor::new(bytes)).with_context(|| e.path.clone())
}

/// The uncompressed header of a map on the disc, without inflating it.
fn read_header<R: Read + Seek>(iso: &mut Xiso<R>, e: &Entry) -> Result<h1_map::Header> {
    if (e.size as usize) < HEADER_LEN {
        bail!("{} is {} bytes, shorter than a map header", e.path, e.size);
    }
    let head = iso.read(&Entry {
        size: HEADER_LEN as u32,
        ..e.clone()
    })?;
    h1_map::parse_header(&head).with_context(|| e.path.clone())
}

fn info(args: &[String]) -> Result<()> {
    let a = parse_view(args, false).map_err(|e| parse_failed(&HELP, e))?;
    match open_source(&a.path, a.map.as_deref())? {
        Source::Disc(d, mut iso) => {
            println!(
                "title {:08X} {:?} version {:#x}",
                d.title_id, d.title_name, d.version
            );
            println!("{} maps under {}", d.maps.len(), disc::MAPS_DIR);
            for e in &d.maps {
                let h = read_header(&mut iso, e)?;
                println!(
                    "  {:<20} {:>10} bytes, {:#010x} inflated  {:<11} {} {}",
                    disc::file_name(e),
                    e.size,
                    h.file_length,
                    h.cache_type.to_string(),
                    h.build,
                    h.name
                );
            }
        }
        Source::Map(name, m) => print_map(&name, &m)?,
    }
    Ok(())
}

fn print_map(name: &str, m: &H1Map) -> Result<()> {
    let h = m.header();
    let i = m.index();
    println!("{name}: {} ({}), build {}", h.name, h.cache_type, h.build);
    println!(
        "  version {}  inflated {:#x}  tag data {:#x}+{:#x}  checksum {:#010x}  [0x0c] {:#x}",
        h.version, h.file_length, h.index_offset, h.metadata_size, h.checksum, h.field_0c
    );
    println!(
        "  tag index: {} tags at {:#010x}, base {:#010x}, scenario {} {}, checksum {:#010x}, header {:#x} bytes",
        i.tag_count,
        i.tag_array_address,
        m.metadata_base(),
        i.scenario,
        m.scenario().name,
        i.checksum,
        i.len
    );
    println!(
        "  model data: {} parts, vertices {:#010x}, indices {:#010x}",
        i.model_part_count(),
        i.vertex_data(),
        i.index_data()
    );
    if let Some(p) = m.protection() {
        println!("  {}", p.line());
    }
    match m.structure_bsps() {
        Ok(bsps) => {
            for b in bsps {
                println!(
                    "  bsp {:#010x}+{:#x} at {:#010x}  {}",
                    b.file_offset, b.size, b.address, b.name
                );
            }
        }
        Err(e) => println!("  structure BSPs: {e}"),
    }
    println!("  tags by group:");
    for (g, n) in m.group_counts() {
        println!("    {g}  {n}");
    }
    Ok(())
}

fn tags(args: &[String]) -> Result<()> {
    let a = parse_view(args, true).map_err(|e| parse_failed(&HELP, e))?;
    let m = match open_source(&a.path, a.map.as_deref())? {
        Source::Map(_, m) => m,
        Source::Disc(d, _) => {
            let names: Vec<&str> = d.maps.iter().map(disc::map_stem).collect();
            bail!("name a map on the disc: {}", names.join(", "))
        }
    };
    for t in m
        .tags()
        .iter()
        .filter(|t| a.group.is_none_or(|g| t.group == g))
    {
        let data = match (&t.data, t.external) {
            (_, true) => format!("external {:#x}", t.data_address),
            (Some(r), _) => format!("{:#010x}+{:#x}", r.start, r.len()),
            (None, _) => format!("@{:#010x}", t.data_address),
        };
        println!("{}  {}  {:<24} {}", t.id, t.group, data, t.name);
    }
    Ok(())
}

/// The arguments of `h1 bitmap`.
#[derive(Debug, PartialEq)]
pub struct BitmapArgs {
    pub path: PathBuf,
    pub map: Option<String>,
    pub tag: String,
    pub out: PathBuf,
    pub mips: bool,
    pub force: bool,
}

pub fn parse_bitmap(args: &[String]) -> Result<BitmapArgs, String> {
    let (mut pos, mut out, mut mips, mut force) = (Vec::new(), None, false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out needs a directory")?)),
            "--mips" => mips = true,
            "--force" => force = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => pos.push(a.clone()),
        }
    }
    let (path, map, tag) = match &pos[..] {
        [p, t] => (p, None, t),
        [p, m, t] => (p, Some(m.clone()), t),
        [] | [_] => return Err("missing the disc or map, and the bitmap's tag path".into()),
        _ => return Err(format!("unexpected argument {}", pos[3])),
    };
    Ok(BitmapArgs {
        path: PathBuf::from(path),
        map,
        tag: tag.clone(),
        out: out.ok_or("--out is needed")?,
        mips,
        force,
    })
}

fn bitmap(args: &[String]) -> Result<()> {
    use h1_assets::bitmaps::BitmapExt;
    use h1_map::bitmap::{BITM, Bitmap};
    let a = parse_bitmap(args).map_err(|e| parse_failed(&HELP, e))?;
    let m = match open_source(&a.path, a.map.as_deref())? {
        Source::Map(_, m) => m,
        Source::Disc(..) => bail!("name a map on the disc, then the bitmap"),
    };
    let tag = m
        .find(BITM, &a.tag)
        .with_context(|| format!("no bitm {} (see h2 h1 tags --group bitm)", a.tag))?;
    let bm = Bitmap::read(&m, tag)?;
    let out = OutDir::new_strict(&a.out, a.force)?.protecting(&a.path);
    let stem = h1_assets::models::short_name(&tag.name).replace(' ', "_");
    println!(
        "{}: {} image(s), {} sequence(s), usage {}",
        tag.name,
        bm.images.len(),
        bm.sequences.len(),
        bm.usage
    );
    for (i, img) in bm.images.iter().enumerate() {
        println!(
            "  #{i}: {:?} {:?} {}x{}x{}, {} mip(s) below, flags {:#x}, pixels {:#x}+{:#x}",
            img.format,
            img.kind,
            img.width,
            img.height,
            img.depth,
            img.mip_count,
            img.flags,
            img.pixel_offset,
            img.pixel_size
        );
        let levels = match bm.decode_levels(&m, i) {
            Ok(l) => l,
            Err(e) => {
                println!("     not decoded: {e}");
                continue;
            }
        };
        let faces = levels.iter().map(|l| l.face).max().unwrap_or(0) + 1;
        for l in levels.iter().filter(|l| a.mips || l.level == 0) {
            let slice = (l.width * l.height * 4) as usize;
            for z in 0..l.depth as usize {
                let mut name = format!("{stem}_img{i}");
                if faces > 1 {
                    name += &format!("_face{}", l.face);
                }
                if l.depth > 1 {
                    name += &format!("_z{z}");
                }
                if a.mips {
                    name += &format!("_mip{}", l.level);
                }
                let mut png = Vec::new();
                assets::png::write_rgba(
                    &mut png,
                    l.width,
                    l.height,
                    &l.rgba[z * slice..(z + 1) * slice],
                )?;
                let p = out.write(&[name + ".png"], &png)?;
                println!("     {}", p.display());
            }
        }
    }
    Ok(())
}

/// The arguments of `h1 sound`: those of `h1 bitmap`, without `--mips`.
pub fn parse_sound(args: &[String]) -> Result<BitmapArgs, String> {
    if args.iter().any(|a| a == "--mips") {
        return Err("unknown option --mips".into());
    }
    parse_bitmap(args).map_err(|e| e.replace("bitmap", "sound"))
}

fn sound(args: &[String]) -> Result<()> {
    use h1_assets::sounds::h1::{SND, Sound};
    let a = parse_sound(args).map_err(|e| parse_failed(&HELP, e))?;
    let m = match open_source(&a.path, a.map.as_deref())? {
        Source::Map(_, m) => m,
        Source::Disc(..) => bail!("name a map on the disc, then the sound"),
    };
    let tag = m
        .find(SND, &a.tag)
        .with_context(|| format!("no snd! {} (see h2 h1 tags --group snd!)", a.tag))?;
    let s = Sound::read(&m, tag)?;
    let out = OutDir::new_strict(&a.out, a.force)?.protecting(&a.path);
    let stem = h1_assets::models::short_name(&tag.name).replace(' ', "_");
    let class = h1_assets::sounds::class::H1_NAMES
        .get(usize::from(s.class))
        .copied()
        .flatten()
        .unwrap_or("?");
    println!(
        "{}: class {} ({}), {} Hz, {} channel(s), {:?}, {} pitch range(s)",
        tag.name,
        s.class,
        class,
        s.hz()?,
        s.channels()?,
        s.compression,
        s.pitch_ranges.len()
    );
    for (r, p, pcm) in h1_assets::sounds::decode_all(&s, m.bytes())? {
        let range = &s.pitch_ranges[r];
        let path = out.write(&[format!("{stem}.r{r}p{p}.wav")], &pcm.wav())?;
        println!(
            "  {}/{}: {:.3} s -> {}",
            range.name,
            range.permutations[p].name,
            pcm.seconds(),
            path.display()
        );
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub struct ImportArgs {
    pub iso: PathBuf,
    pub data: Option<PathBuf>,
    pub disc: Option<PathBuf>,
    pub force: bool,
    pub dry_run: bool,
    /// Custom Edition folders (`--ce`).
    pub ce: Vec<PathBuf>,
    /// Levels to import (`--only`); none is all.
    pub only: Vec<String>,
    /// Import without Halo 2 extracted into the store.
    pub no_halo2_check: bool,
    /// Skip rendering the levels' menu pictures (`--no-cards`).
    pub no_cards: bool,
    /// Convert memo hits anyway and compare (`--verify-memo`).
    pub verify_memo: bool,
}

pub fn parse_import(args: &[String], default_iso: PathBuf) -> Result<ImportArgs, String> {
    let mut a = ImportArgs {
        iso: default_iso,
        data: None,
        disc: None,
        force: false,
        dry_run: false,
        ce: Vec::new(),
        only: Vec::new(),
        no_halo2_check: false,
        no_cards: false,
        verify_memo: false,
    };
    let mut iso = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--data" => a.data = Some(PathBuf::from(it.next().ok_or("--data needs a directory")?)),
            "--disc" => {
                a.disc = Some(PathBuf::from(
                    it.next().ok_or("--disc needs the Halo 2 disc")?,
                ))
            }
            "--force" => a.force = true,
            "--dry-run" => a.dry_run = true,
            "--ce" => a.ce.push(PathBuf::from(
                it.next().ok_or("--ce needs a folder of Custom Edition maps")?,
            )),
            "--only" => a.only.push(it.next().ok_or("--only needs a level, such as a30")?.clone()),
            "--no-halo2-check" => a.no_halo2_check = true,
            "--no-cards" => a.no_cards = true,
            "--verify-memo" => a.verify_memo = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ if iso.is_none() => iso = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg}")),
        }
    }
    if let Some(i) = iso {
        a.iso = i;
    }
    Ok(a)
}

/// The Halo 2 disc an import builds on: `--disc`, else `$H2_DISC`, else
/// `halo2.iso` beside the Halo 1 disc, else the repo's `disc/halo2.iso`.
pub fn import_h2_disc(a: &ImportArgs, env: Option<PathBuf>, repo_disc: PathBuf) -> PathBuf {
    if let Some(d) = a.disc.clone().or(env) {
        return d;
    }
    let beside = a.iso.with_file_name("halo2.iso");
    if beside.is_file() { beside } else { repo_disc }
}

fn import(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP_IMPORT.exit();
    }
    let default_iso = crate::repo_root().join("disc").join("halo1.iso");
    let a = parse_import(args, default_iso).map_err(|e| parse_failed(&HELP_IMPORT, e))?;
    let data = a
        .data
        .clone()
        .unwrap_or_else(content::store::default_data_root);
    import_store(&a, &data)
}

/// The Custom Edition folders `h2 import halo1` reads without `--ce`, those
/// that exist beside the Halo 2 disc: `h1pc` (Halo PC's own levels with
/// their resource maps) then `h1pcce` (community maps, each folder's maps
/// reading only its own resource maps).
pub fn default_ce_dirs(h2_disc: &Path) -> Vec<PathBuf> {
    let Some(beside) = h2_disc.parent() else {
        return Vec::new();
    };
    ["h1pc", "h1pcce"]
        .iter()
        .map(|d| beside.join(d))
        .filter(|d| d.is_dir())
        .collect()
}

/// `h2 import halo1` into the tag store ([`crate::h1_store_import`]).
fn import_store(a: &ImportArgs, data: &Path) -> Result<()> {
    let h2 = import_h2_disc(
        a,
        std::env::var_os("H2_DISC").map(PathBuf::from),
        crate::repo_root().join("disc").join("halo2.iso"),
    );
    let ce = if a.ce.is_empty() { default_ce_dirs(&h2) } else { a.ce.clone() };
    let sum = crate::h1_store_import::import(
        &crate::h1_store_import::Request {
            iso: Some(&a.iso),
            ce: &ce,
            data,
            h2_disc: &h2,
            force: a.force,
            only: &a.only,
            need_halo2: !a.no_halo2_check,
            dry_run: a.dry_run,
            verify_memo: a.verify_memo,
        },
        &mut |s| println!("{s}"),
    )?;
    println!(
        "{} level(s) listed, {} not listed; store {}",
        sum.entered(),
        sum.refused(),
        content::store::tags_root(data).display()
    );
    // Each listed level's menu picture, rendered from its card camera
    // (docs/games/h1/level-cards.md).
    if !a.dry_run && !a.no_cards && sum.entered() > 0 {
        let only: Vec<String> = a.only.iter().map(|l| l.to_ascii_lowercase()).collect();
        let cards = crate::h1_cards::render(data, &only, None, Some(&h2), &mut |s| println!("  card {s}"))?;
        println!("{} card(s) rendered", cards.rendered);
        // A card that did not render is said where it failed; the import's
        // levels are in place, so it does not fail the import.
        if !cards.failed.is_empty() {
            let names: Vec<&str> = cards.failed.iter().map(|(l, _)| l.as_str()).collect();
            println!("{} card(s) did not render: {} (`h2 h1 cards --only <level>` retries one)", cards.failed.len(), names.join(", "));
        }
    }
    if a.verify_memo {
        let checked: usize = sum
            .sources
            .iter()
            .map(|s| s.stages.assets.memo.checked + s.stages.objects.memo.checked)
            .sum();
        for m in &sum.memo_mismatches {
            println!("memo mismatch: {m}");
        }
        println!(
            "memo verify: {checked} hit(s) converted and compared, {} mismatched",
            sum.memo_mismatches.len()
        );
        if !sum.memo_mismatches.is_empty() {
            bail!("{} memo hit(s) put something other than the memo holds", sum.memo_mismatches.len());
        }
    }
    if sum.refused() > 0 {
        bail!(
            "{} level(s) not listed; `h2 h1 store errors` names why. The other levels are in place",
            sum.refused()
        );
    }
    Ok(())
}

/// A Halo 2 map's bytes from the disc.
pub fn read_h2_map(disc: &Path, name: &str) -> Result<Vec<u8>> {
    crate::safe_out::protect(disc);
    let f = File::open(disc).with_context(|| format!("opening {}", disc.display()))?;
    let mut iso = Xiso::open(BufReader::new(f))?;
    let e = iso
        .entries()?
        .into_iter()
        .find(|e| {
            e.path
                .rsplit(['/', '\\'])
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case(&format!("{name}.map")))
        })
        .with_context(|| format!("no {name}.map on {}", disc.display()))?;
    Ok(iso.read(&e)?)
}

/// The first step of a multiplayer level's conversion: `h1` (whose file's
/// SHA-256 is `sha`) onto `base`, its objects Halo 1's, converted and added
/// as new tags (docs/games/h1/multiplayer/multiplayer.md, "Halo 1 sandbox").
pub fn prepare_mp<R: Read + Seek>(
    h1: &H1Map,
    sha: content_hash::Sha256,
    base: &mut map::Map<R>,
    base_name: &str,
) -> Result<h1_convert::convert::Prepared> {
    let templates = h1_objects::base::Base::read(base)
        .with_context(|| format!("reading {base_name}'s object templates"))?;
    let mut objects = h1_objects::sandbox::Objects::new(h1, &templates);
    Ok(h1_convert::convert::halo1::prepare_halo1(h1, sha, base, &mut objects)?)
}

/// The scripts layer's tables: Halo 1's XBE (from the Halo 1 disc), Halo
/// 2's, and every Halo 2 scenario. `None` when the source is a bare map.
pub fn campaign_scripting(h1: &Path, h2: &Path) -> Result<Option<h1_campaign::Scripting>> {
    let f = File::open(h1)?;
    let Ok(mut iso) = Xiso::open(BufReader::new(f)) else {
        return Ok(None);
    };
    let e = iso
        .find("/default.xbe")
        .context("no default.xbe on the Halo 1 disc")?;
    let h1_xbe = iso.read(&e)?;
    let mut iso = Xiso::open(BufReader::new(File::open(h2)?))?;
    let e = iso
        .find("default.xbe")
        .context("no default.xbe on the Halo 2 disc")?;
    let h2_xbe = iso.read(&e)?;
    let mut scenarios = Vec::new();
    for e in iso
        .entries()?
        .into_iter()
        .filter(|e| !e.is_dir && e.path.ends_with(".map"))
    {
        let mut m = map::Map::from_reader(Cursor::new(iso.read(&e)?))?;
        scenarios.push(hs::Scenario::read(&mut m)?);
    }
    Ok(Some(h1_campaign::Scripting::new(
        &h1_xbe, &h2_xbe, &scenarios,
    )?))
}

/// The campaign conversion's layers: everything, scripts when the Halo 1
/// disc's XBE gave them, and all the sounds they reference.
pub fn campaign_options(scripts: Option<&h1_campaign::Scripting>) -> h1_campaign::Options<'_> {
    h1_campaign::Options {
        scripts,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!([super::HELP, super::HELP_IMPORT], &[]);
    }


    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn parses_bitmap_arguments() {
        let a = parse_bitmap(&s(&[
            "h1.iso",
            "a30",
            "levels\\a30\\a30_a",
            "--out",
            "o",
            "--mips",
        ]))
        .unwrap();
        assert_eq!(
            (a.map.as_deref(), a.tag.as_str(), a.mips, a.force),
            (Some("a30"), "levels\\a30\\a30_a", true, false)
        );
        let a = parse_bitmap(&s(&["x.map", "t", "--out", "o", "--force"])).unwrap();
        assert_eq!((a.map, a.tag.as_str(), a.force), (None, "t", true));
        assert!(
            parse_bitmap(&s(&["x.map", "t"])).is_err(),
            "--out is needed"
        );
        assert!(
            parse_bitmap(&s(&["x.map", "--out", "o"])).is_err(),
            "a tag is needed"
        );
        assert!(parse_bitmap(&s(&["a", "b", "c", "d", "--out", "o"])).is_err());
        assert!(parse_bitmap(&s(&["a", "b", "--out", "o", "--bogus"])).is_err());
    }

    #[test]
    fn parses_sound_arguments() {
        let a = parse_sound(&s(&["h1.iso", "a30", "sound\\x", "--out", "o"])).unwrap();
        assert_eq!(
            (a.map.as_deref(), a.tag.as_str()),
            (Some("a30"), "sound\\x")
        );
        assert!(parse_sound(&s(&["x.map", "t", "--out", "o", "--mips"])).is_err());
        assert!(
            parse_sound(&s(&["x.map", "--out", "o"]))
                .unwrap_err()
                .contains("sound")
        );
    }

    #[test]
    fn parses_view_arguments() {
        let a = parse_view(&s(&["x.iso", "a30", "--group", "hmt"]), true).unwrap();
        assert_eq!(a.path, PathBuf::from("x.iso"));
        assert_eq!(a.map.as_deref(), Some("a30"));
        assert_eq!(a.group, Group::parse("hmt "));
        assert!(parse_view(&s(&["x.iso", "--group", "scnr"]), false).is_err());
        assert!(parse_view(&s(&["x.iso", "--group", "toolong"]), true).is_err());
        assert!(parse_view(&s(&[]), false).is_err());
        assert!(parse_view(&s(&["a", "b", "c"]), false).is_err());
    }

    #[test]
    fn parses_import_arguments() {
        let d = PathBuf::from("disc/halo1.iso");
        let a = parse_import(&s(&["--data", "/x", "--force"]), d.clone()).unwrap();
        assert_eq!(
            a,
            ImportArgs {
                iso: d.clone(),
                data: Some("/x".into()),
                disc: None,
                force: true,
                dry_run: false,
                ce: Vec::new(),
                only: Vec::new(),
                no_halo2_check: false,
                no_cards: false,
                verify_memo: false,
            }
        );
        let a = parse_import(
            &s(&["--ce", "a", "--ce", "b", "--only", "a30", "--no-halo2-check"]),
            d.clone(),
        )
        .unwrap();
        assert_eq!(a.ce, [PathBuf::from("a"), PathBuf::from("b")]);
        assert_eq!(a.only, ["a30"]);
        assert!(a.no_halo2_check);
        assert!(parse_import(&s(&["--maps"]), d.clone()).is_err(), "the per-map import is gone");
        assert!(parse_import(&s(&["--ce"]), d.clone()).is_err());
        assert!(parse_import(&s(&["--only"]), d.clone()).is_err());
        let a = parse_import(&s(&["--disc", "h2.iso"]), d.clone()).unwrap();
        assert_eq!(a.disc, Some(PathBuf::from("h2.iso")));
        assert!(parse_import(&s(&["--disc"]), d.clone()).is_err());
        let a = parse_import(&s(&["my.iso", "--dry-run"]), d.clone()).unwrap();
        assert_eq!((a.iso, a.dry_run), (PathBuf::from("my.iso"), true));
        assert!(parse_import(&s(&["--data"]), d.clone()).is_err());
        assert!(parse_import(&s(&["a.iso", "b.iso"]), d).is_err());
    }
}
