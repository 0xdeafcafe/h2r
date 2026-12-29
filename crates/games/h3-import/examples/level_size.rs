//! What each imported level's map would hold, and what of it is waste:
//! `workspace::level_sandbox::size` in words. Read only, and a level over
//! the limit is measured like any other.
//!
//! ```text
//! cargo run --release -p h3-import --example level_size -- <data folder> [--sandbox halo3] [level ...]
//! ```
//!
//! No level named is every campaign level of Halo 3 in the store. A level's
//! own sandbox is the default. The game's packages are not in the numbers.
//!
//! - `kind`: the raw resources by what they are;
//! - `folder`, `first`: the same by the folder of the tag they are for, and
//!   by what the scenario or the globals name on the way to it;
//! - `tag`: the largest tags, with how many name each and the nearest one;
//! - `twice`: whole resources held again, and 2 KiB runs held again;
//! - `wide`: each structure's wide geometry (`wgeo`), what of it another
//!   structure of the level holds too, and the level's by array;
//! - `picture`: the bitmaps by the groups of the tags that name them, and
//!   whether the level's texture packs hold them too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use content_hash::Sha256;
use h1_store::key::Game;
use h1_store::{LevelEntry, LevelKind};
use h3_tags::shader::map_key;
use level_geo::{GeoLimits, WideSection, wgeo};
use level_packs::texture_pack;
use map::FourCC;
use workspace::level_sandbox::size::{Piece, Size, measure};
use workspace::level_sandbox::{NATIVE, level_ref, target_of};
use workspace::sandbox::{Resolved, checkout_dirs, read_dirs, resolve_in};

/// How many rows of a list are printed.
const ROWS: usize = 30;

fn main() -> Result<(), String> {
    tags::defs::install(tag_defs_data::FILES);
    h2_game::register();
    h1_game::register();
    h3_game::register();

    let mut args = std::env::args().skip(1);
    let data = PathBuf::from(args.next().ok_or("give the data folder, then the levels")?);
    let mut sandbox = NATIVE.to_owned();
    let mut levels = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--sandbox" {
            sandbox = args.next().ok_or("--sandbox needs a name")?;
            continue;
        }
        levels.push(arg);
    }
    let store = content::store::tags_root(&data);
    if levels.is_empty() {
        levels = LevelEntry::list_in(Game::Halo3, &store)
            .into_iter()
            .filter(|level| level.kind == LevelKind::Campaign)
            .map(|level| format!("halo3/{}", level.stem))
            .collect();
    }
    let dirs = checkout_dirs(Path::new(env!("CARGO_MANIFEST_DIR"))).ok_or("the checkout has no sandbox files")?;
    let set = resolve_in(read_dirs(&dirs)?, &store)?;

    let mut summary = Vec::new();
    for level in &levels {
        summary.push(match one(&data, &store, &set, level, &sandbox) {
            Ok(line) => line,
            Err(why) => format!("{level}: NOT MEASURED: {why}"),
        });
    }
    println!("\n== all ==");
    for line in summary {
        println!("{line}");
    }
    Ok(())
}

/// Prints one level, and answers its line of the summary.
fn one(data: &Path, store: &Path, set: &Resolved, stem: &str, sandbox: &str) -> Result<String, String> {
    let level = level_ref(store, stem)?;
    let target = target_of(sandbox, &level, set)?;
    let size = measure(store, set, &level, &target)?;
    let line = total(stem, &target, &size);
    println!("\n== {line} ==");
    rest(&size);

    let namers = namers(&size);
    kinds(&size, &namers);
    owned(&size, "folder", |at| Some(folder(&size, at)));
    let ways = size.ways();
    owned(&size, "first", |at| ways[at].map(|way| size.tags[way.first].key.to_string()));
    tags(&size, &namers, |at| ways[at].map(|way| size.tags[way.by].key.to_string()));
    twice(&size);
    wide(&size)?;
    pictures(&size, &namers, &packed(data, &level.name)?);
    beside(data, &level.name);
    Ok(line)
}

fn total(stem: &str, target: &str, size: &Size) -> String {
    let total = size.laid.total;
    let verdict = match size.limit {
        Some(limit) if total > limit => format!("OVER by {}", mib(total - limit)),
        Some(limit) => format!("{} left", mib(limit - total)),
        None => "no limit of its own".to_owned(),
    };
    format!("{stem} under {target}: {} ({total} bytes), {verdict}; local resources {}", mib(total), mib(size.local()))
}

/// What is not a raw resource, and the tag memory.
fn rest(size: &Size) {
    let laid = &size.laid;
    let structures: u64 = laid.structures.iter().sum();
    let gaps = laid.raw_end - size.local();
    let tables = laid.total - laid.raw_end - structures - laid.metadata;
    println!(
        "rest: {} structure(s) {}, metadata {}, gaps between resources {}, index and names {}",
        laid.structures.len(),
        mib(structures),
        mib(laid.metadata),
        mib(gaps),
        mib(tables)
    );
    let over = if laid.memory > laid.memory_limit { ": OVER" } else { "" };
    println!("tag memory: {:#x} of {:#x}{over}", laid.memory, laid.memory_limit);
}

/// The groups of the tags that name each tag, with how many do.
struct Namers {
    groups: BTreeSet<String>,
    count: usize,
}

fn namers(size: &Size) -> Vec<Namers> {
    let mut all: Vec<Namers> = size.tags.iter().map(|_| Namers { groups: BTreeSet::new(), count: 0 }).collect();
    for tag in &size.tags {
        for &named in &tag.names {
            all[named].groups.insert(tag.key.group.to_string());
            all[named].count += 1;
        }
    }
    all
}

/// What a resource is, in a word.
fn kind(size: &Size, namers: &[Namers], piece: &Piece) -> String {
    if piece.low_detail {
        return "low-detail pictures".to_owned();
    }
    let Some(&owner) = piece.owners.first() else { return "named by nothing".to_owned() };
    let group = size.tags[owner].key.group;
    if group == FourCC(*b"bitm") && namers[owner].groups.contains("ltmp") {
        return "bitm, lightmap pages".to_owned();
    }
    group.to_string()
}

/// Bytes and how many, summed by a name.
#[derive(Default)]
struct Sums(BTreeMap<String, (u64, usize)>);

impl Sums {
    fn add(&mut self, name: String, bytes: u64) {
        let sum = self.0.entry(name).or_default();
        sum.0 += bytes;
        sum.1 += 1;
    }

    /// The largest first, under `heading`.
    fn print(self, heading: &str) {
        let mut rows: Vec<_> = self.0.into_iter().collect();
        rows.sort_by_key(|(_, (bytes, _))| std::cmp::Reverse(*bytes));
        let more = rows.split_off(rows.len().min(ROWS));
        for (name, (bytes, count)) in rows {
            println!("{heading}: {:>10}  {count:>6}  {name}", mib(bytes));
        }
        if more.is_empty() {
            return;
        }
        let bytes = more.iter().map(|(_, (bytes, _))| bytes).sum();
        println!("{heading}: {:>10}  in {} more", mib(bytes), more.len());
    }
}

fn kinds(size: &Size, namers: &[Namers]) {
    let mut sums = Sums::default();
    let mut metadata = Sums::default();
    for piece in &size.pieces {
        sums.add(kind(size, namers, piece), piece.bytes);
    }
    for tag in &size.tags {
        metadata.add(tag.key.group.to_string(), tag.metadata);
    }
    sums.print("kind");
    metadata.print("metadata");
}

/// The resources summed by a name of the tag each is for.
fn owned(size: &Size, heading: &str, name: impl Fn(usize) -> Option<String>) {
    let mut sums = Sums::default();
    for piece in &size.pieces {
        let name = piece.owners.first().and_then(|&owner| name(owner));
        sums.add(name.unwrap_or_else(|| "nothing".to_owned()), piece.bytes);
    }
    sums.print(heading);
}

/// A tag's group and the first four parts of its folder.
fn folder(size: &Size, at: usize) -> String {
    let key = &size.tags[at].key;
    let parts: Vec<&str> = key.path.split('\\').collect();
    let folders = &parts[..parts.len().saturating_sub(1).min(4)];
    format!("{}:{}", key.group, folders.join("\\"))
}

/// The bytes of the resources each tag is the first owner of.
fn bytes_of_tags(size: &Size) -> Vec<u64> {
    let mut bytes = vec![0; size.tags.len()];
    for piece in &size.pieces {
        if let Some(&owner) = piece.owners.first() {
            bytes[owner] += piece.bytes;
        }
    }
    bytes
}

fn tags(size: &Size, namers: &[Namers], by: impl Fn(usize) -> Option<String>) {
    let bytes = bytes_of_tags(size);
    let mut order: Vec<usize> = (0..size.tags.len()).collect();
    order.sort_by_key(|&at| std::cmp::Reverse(bytes[at]));
    for at in order.into_iter().take(ROWS) {
        let by = by(at).unwrap_or_else(|| "a root of the build".to_owned());
        println!("tag: {:>10}  {}  (named by {}, nearest {by})", mib(bytes[at]), size.tags[at].key, namers[at].count);
    }
}

fn twice(size: &Size) {
    let mut seen: HashMap<_, usize> = HashMap::new();
    let mut again = Sums::default();
    for (at, piece) in size.pieces.iter().enumerate() {
        let first = *seen.entry(piece.hash).or_insert(at);
        if first == at || piece.bytes == 0 {
            continue;
        }
        again.add(format!("{} is {}", owner(size, piece), owner(size, &size.pieces[first])), piece.bytes);
    }
    let bytes: u64 = again.0.values().map(|(bytes, _)| bytes).sum();
    println!("twice: whole resources {}", mib(bytes));
    again.print("twice");

    let mut runs = Sums::default();
    for piece in size.pieces.iter().filter(|p| p.repeated > 0) {
        let group = piece.owners.first().map_or_else(|| "nothing".to_owned(), |&at| size.tags[at].key.group.to_string());
        runs.add(group, piece.repeated);
    }
    runs.print("runs of 2 KiB held again");
}

fn owner(size: &Size, piece: &Piece) -> String {
    piece.owners.first().map_or_else(|| "nothing's".to_owned(), |&at| size.tags[at].key.to_string())
}

/// One array of a render section: what it is, its bytes and their hash.
struct Array {
    name: &'static str,
    bytes: u64,
    hash: Sha256,
}

/// The arrays of `section`, each with bytes.
fn arrays(section: &WideSection) -> Vec<Array> {
    let indices: Vec<u8> = section.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let streams = section.streams.iter().map(|s| (stream(s.type_id), s.data.as_slice()));
    std::iter::once(("indices", indices.as_slice()))
        .chain(streams)
        .filter(|(_, bytes)| !bytes.is_empty())
        .map(|(name, bytes)| Array { name, bytes: bytes.len() as u64, hash: Sha256::of(bytes) })
        .collect()
}

fn stream(type_id: u8) -> &'static str {
    match type_id {
        0x01 => "positions",
        0x18 => "texture coordinates",
        0x1b => "normals and tangents",
        0x1f => "lightmap coordinates",
        0x30 => "light at the vertices",
        _ => "another stream",
    }
}

/// Each structure's render sections, and which of their arrays the level
/// holds for more than one structure.
fn wide(size: &Size) -> Result<(), String> {
    let limits = GeoLimits { section_vertices: u32::MAX, section_indices: u32::MAX, section_parts: u32::MAX, ..GeoLimits::RETAIL };
    let mut structures = Vec::new();
    let mut holders: HashMap<Sha256, usize> = HashMap::new();
    for piece in size.pieces.iter().filter(|p| !p.held.is_empty()) {
        let name = owner(size, piece);
        let sections = wgeo::decode_render(&piece.held, &limits).map_err(|e| format!("{name}: {e}"))?;
        let arrays: Vec<Array> = sections.iter().flat_map(arrays).collect();
        for hash in arrays.iter().map(|a| a.hash).collect::<HashSet<_>>() {
            *holders.entry(hash).or_default() += 1;
        }
        let triangles: usize = sections.iter().map(|s| s.indices.len() / 3).sum();
        let vertices: u64 = sections.iter().map(|s| u64::from(s.vertex_count)).sum();
        let drawn = sections.iter().filter(|s| !s.indices.is_empty()).count();
        let counts = format!(
            "{drawn} of {} sections drawn, {triangles} triangles, {vertices} vertices, {:.1} bytes a triangle",
            sections.len(),
            piece.bytes as f64 / triangles.max(1) as f64
        );
        structures.push((name, piece.bytes, counts, arrays));
    }
    let mut all = Sums::default();
    let mut once = Sums::default();
    let mut seen = HashSet::new();
    for (name, bytes, counts, arrays) in &structures {
        let elsewhere: u64 = arrays.iter().filter(|a| holders[&a.hash] > 1).map(|a| a.bytes).sum();
        println!("wide: {:>10}  {name}: {counts}, {} in another structure too", mib(*bytes), mib(elsewhere));
        for array in arrays {
            all.add(array.name.to_owned(), array.bytes);
            if seen.insert(array.hash) {
                once.add(array.name.to_owned(), array.bytes);
            }
        }
    }
    all.print("wide, as written");
    once.print("wide, each array once");
    Ok(())
}

/// The keys of every picture in the texture packs of level `name`, its
/// structures' and those they were joined from.
fn packed(data: &Path, name: &str) -> Result<HashSet<u64>, String> {
    let mut keys = HashSet::new();
    for folder in folders(&data.join(texture_pack::DIRECTORY), name) {
        let file = folder.join(texture_pack::FILE);
        let Ok(index) = std::fs::read(&file) else { continue };
        let (_, entries) = texture_pack::parse_index(&index).map_err(|e| format!("{}: {e}", file.display()))?;
        keys.extend(entries.iter().map(|entry| entry.key));
    }
    Ok(keys)
}

/// `<under>/<name>-bsp<N>` and `<under>/<name>-source-bsp<N>`.
fn folders(under: &Path, name: &str) -> Vec<PathBuf> {
    let own = [format!("{name}-bsp"), format!("{name}-source-bsp")];
    let entries = std::fs::read_dir(under).into_iter().flatten().flatten();
    entries
        .filter(|entry| own.iter().any(|own| entry.file_name().to_string_lossy().starts_with(own)))
        .map(|entry| entry.path())
        .collect()
}

/// The bitmaps by who names them and whether a texture pack has them.
fn pictures(size: &Size, namers: &[Namers], packed: &HashSet<u64>) {
    let bytes = bytes_of_tags(size);
    let mut sums = Sums::default();
    let mut both = 0;
    for (at, tag) in size.tags.iter().enumerate().filter(|(_, tag)| tag.key.group == FourCC(*b"bitm")) {
        let path = tag.key.path.strip_prefix("halo3\\").unwrap_or(&tag.key.path);
        let in_pack = packed.contains(&map_key(path));
        if in_pack {
            both += bytes[at];
        }
        let groups: Vec<&str> = namers[at].groups.iter().map(String::as_str).collect();
        let held = if in_pack { "in a texture pack too" } else { "in the map alone" };
        sums.add(format!("{held}, named by {}", groups.join(" ")), bytes[at]);
    }
    println!("picture: {} is in a texture pack too ({} pictures in the packs)", mib(both), packed.len());
    sums.print("picture");
}

/// The files beside the map that hold its light.
fn beside(data: &Path, name: &str) {
    let folders = folders(&data.join("lightmaps"), name);
    let files = folders.iter().flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten());
    let bytes: u64 = files.filter_map(|file| Some(file.metadata().ok()?.len())).sum();
    println!("beside the map: {} lightmap folder(s), {}", folders.len(), mib(bytes));
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / f64::from(1 << 20))
}
