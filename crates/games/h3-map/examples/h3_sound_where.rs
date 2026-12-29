//! Where the bytes of a map's stripped sounds are: for each sound whose
//! resource slot is blank there, what every other map of the disc (and of a
//! folder of `.map` files) has for it, and which pieces of any map's pages
//! are as long as its takes, with their owners.
//!
//! ```text
//! cargo run -p h3-map --example h3_sound_where -- disc/halo3.iso guardian [disc/h3x]
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek};

use h3_map::sound::{Gestalt, Sound};
use h3_map::{FourCc, H3Map, Result, disc};

/// One map's row of a sound.
struct Row {
    map: String,
    state: String,
    blank: bool,
    bytes: u64,
    shape: String,
}

/// A piece of a map's pages: whose it is, and how long.
struct Piece {
    map: String,
    segment: usize,
    owner: Option<String>,
    page: String,
}

#[derive(Default)]
struct Seen {
    rows: BTreeMap<String, Vec<Row>>,
    pieces: HashMap<u64, Vec<Piece>>,
    /// Every page of the shared files and maps: stored and full length, and
    /// whether any map's segment lies in it.
    pages: BTreeMap<(String, i32), (i32, i32, bool)>,
    /// What any map's segments cover of each of those pages.
    covered: HashMap<(String, i32), Vec<(i64, i64)>>,
}

fn shape(s: &Sound) -> String {
    let takes: Vec<String> = s
        .ranges
        .iter()
        .flat_map(|r| &r.permutations)
        .map(|p| format!("{}:{}", p.name, p.sample_size))
        .collect();
    format!("codec {:?}, takes {}", s.codec, takes.join(" "))
}

fn read<R: Read + Seek>(seen: &mut Seen, file: &str, map: &mut H3Map<R>) -> Result<()> {
    let sounds = map.tags_of_group(FourCc::new("snd!").expect("fourcc"));
    let (zone, play) = (map.zone()?, map.play()?);
    let len = |i: i16| usize::try_from(i).ok().and_then(|i| play.sizes.get(i)).map_or(0, |n| u64::from(*n));
    let mut owners: HashMap<usize, String> = HashMap::new();
    for e in &zone.resources {
        if let Ok(at) = usize::try_from(e.segment) {
            let name = map.tag_name(e.parent).unwrap_or("?").to_owned();
            owners.insert(at, name);
        }
    }
    let (mut unowned, mut used) = (0, HashSet::new());
    for (at, s) in play.segments.iter().enumerate() {
        used.extend([s.primary_page, s.secondary_page]);
        let long = len(s.size_indices[0]) + len(s.size_indices[1]);
        let owner = owners.get(&at).cloned();
        unowned += usize::from(owner.is_none());
        if long > 0 {
            let page = usize::try_from(s.primary_page).ok().and_then(|p| play.pages.get(p));
            let page = page.map_or("no first page".into(), |p| format!("{:?} at {:#x}+{:#x}", play.source(p), p.offset, s.primary_offset));
            seen.pieces.entry(long).or_default().push(Piece { map: file.into(), segment: at, owner, page });
        }
    }
    let source_of = |page: &h3_map::resource::Page| match play.source(page) {
        Ok(h3_map::resource::PageSource::Local) => file.to_owned(),
        Ok(h3_map::resource::PageSource::External(name)) => name,
        Err(why) => format!("? {why}"),
    };
    for s in &play.segments {
        for (page, offset, size) in [
            (s.primary_page, s.primary_offset, s.size_indices[0]),
            (s.secondary_page, s.secondary_offset, s.size_indices[1]),
        ] {
            let Some(page) = usize::try_from(page).ok().and_then(|p| play.pages.get(p)) else { continue };
            let from = i64::from(offset.max(0));
            // A piece with no length of its own runs to the next one.
            let to = if size < 0 { -1 } else { from + i64::try_from(len(size)).unwrap_or(0) };
            seen.covered.entry((source_of(page), page.offset)).or_default().push((from, to));
        }
    }
    for (at, page) in play.pages.iter().enumerate() {
        let source = match play.source(page) {
            Ok(h3_map::resource::PageSource::Local) => file.to_owned(),
            Ok(h3_map::resource::PageSource::External(name)) => name,
            Err(why) => format!("? {why}"),
        };
        let taken = used.contains(&(at as i16));
        let slot = seen.pages.entry((source, page.offset)).or_insert((page.stored_size, page.size, false));
        slot.2 |= taken;
    }
    let loose = (0..play.pages.len()).filter(|p| !used.contains(&(*p as i16))).count();
    println!(
        "{file}: {} sounds, {} resources ({} blank), {} segments ({unowned} with no owner), {} pages ({loose} no segment uses)",
        sounds.len(),
        zone.resources.len(),
        zone.resources.iter().filter(|e| e.is_empty()).count(),
        play.segments.len(),
        play.pages.len(),
    );
    if sounds.is_empty() {
        return Ok(());
    }
    let gestalt = Gestalt::read(map)?;
    for id in sounds {
        let Some(name) = map.tag_name(id).map(str::to_owned) else { continue };
        let sound = match map.read_typed(id).and_then(|tag| gestalt.sound(map, &tag, &name)) {
            Ok(sound) => sound,
            Err(why) => {
                let row = Row { map: file.into(), state: format!("NOT READ: {why}"), blank: false, bytes: 0, shape: String::new() };
                seen.rows.entry(name).or_default().push(row);
                continue;
            }
        };
        let at = (sound.resource & 0xffff) as usize;
        let (blank, state) = match zone.resources.get(at) {
            None => (true, format!("resource {at} past the table")),
            Some(e) if e.is_empty() => (true, format!("resource {at} blank, vacant {}", e.is_vacant())),
            Some(e) => match usize::try_from(e.segment).ok().and_then(|i| play.segments.get(i)) {
                None => (true, format!("resource {at} names no segment ({}), flags {}", e.segment, e.flags)),
                Some(s) => (
                    s.primary_page < 0 && s.secondary_page < 0,
                    format!(
                        "resource {at} type {} flags {} own {} pages {}/{} at {}/{} long {}/{}",
                        e.type_index,
                        e.flags,
                        e.parent == id,
                        s.primary_page,
                        s.secondary_page,
                        s.primary_offset,
                        s.secondary_offset,
                        len(s.size_indices[0]),
                        len(s.size_indices[1]),
                    ),
                ),
            },
        };
        let chunks = sound.ranges.iter().flat_map(|r| &r.permutations).flat_map(|p| &p.chunks);
        let bytes = chunks.map(|c| u64::from(c.offset) + u64::from(c.size)).max().unwrap_or(0);
        seen.rows.entry(name).or_default().push(Row { map: file.into(), state, blank, bytes, shape: shape(&sound) });
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [iso, wanted, folders @ ..] = args.as_slice() else {
        eprintln!("usage: h3_sound_where <iso> <map> [folder of .map files ...]");
        std::process::exit(2);
    };
    let open = || File::open(iso).map(BufReader::new);
    let mut seen = Seen::default();
    for (file, _) in disc::list_maps(open()?)? {
        if !file.to_ascii_lowercase().ends_with(".map") {
            continue;
        }
        let went = disc::open_map(open()?, &format!("maps/{file}")).and_then(|mut map| read(&mut seen, &file, &mut map));
        if let Err(why) = went {
            println!("{file}: NOT READ: {why}");
        }
    }
    for folder in folders {
        for file in std::fs::read_dir(folder)?.flatten().map(|e| e.path()) {
            if file.extension().is_none_or(|e| e != "map") {
                continue;
            }
            let name = format!("{folder}/{}", file.file_name().unwrap_or_default().to_string_lossy());
            let went = H3Map::open(BufReader::new(File::open(&file)?)).and_then(|mut map| read(&mut seen, &name, &mut map));
            if let Err(why) = went {
                println!("{name}: NOT READ: {why}");
            }
        }
    }
    let mut free: BTreeMap<&str, (usize, i64, i64)> = BTreeMap::new();
    for ((source, offset), (stored, size, taken)) in &seen.pages {
        if !taken && *stored > 0 {
            let slot = free.entry(source).or_default();
            *slot = (slot.0 + 1, slot.1 + i64::from(*stored), slot.2 + i64::from(*size));
            println!("free page: {source} at {offset:#x}, {stored} stored, {size} full");
        }
    }
    for (source, (n, stored, size)) in free {
        println!("FREE in {source}: {n} pages, {stored} bytes stored, {size} full");
    }
    let mut held: BTreeMap<&str, (i64, i64)> = BTreeMap::new();
    for ((source, offset), (stored, ..)) in &seen.pages {
        let slot = held.entry(source).or_default();
        *slot = (slot.0 + i64::from(*stored), slot.1.max(i64::from(*offset) + i64::from(*stored)));
    }
    for (source, (stored, end)) in held.iter().filter(|(s, _)| matches!(**s, "shared.map" | "campaign.map" | "mainmenu.map")) {
        println!("PAGES of {source}: {stored:#x} bytes, the last ends {end:#x} into its page data");
    }
    let (mut gaps, mut gap_bytes) = (BTreeMap::<i64, usize>::new(), 0);
    for (key, (_, size, _)) in &seen.pages {
        let mut parts = seen.covered.get(key).cloned().unwrap_or_default();
        parts.sort_unstable();
        parts.push((i64::from(*size), i64::from(*size)));
        let (mut end, mut open) = (0, false);
        for (from, to) in parts {
            if open {
                end = end.max(from);
            }
            open = to < 0 || (open && from == end && to <= from);
            if from - end >= 2048 {
                println!("gap: {} page {:#x}, {end:#x} to {from:#x} of {size:#x}", key.0, key.1);
                *gaps.entry(from - end).or_default() += 1;
                gap_bytes += from - end;
            }
            end = end.max(to);
        }
    }
    println!("GAPS of 2 KiB or more: {} in {} pages, {gap_bytes} bytes", gaps.values().sum::<usize>(), seen.pages.len());
    let mut whole: HashMap<&str, &str> = HashMap::new();
    for (name, rows) in &seen.rows {
        if let Some(r) = rows.iter().find(|r| !r.blank && !r.shape.is_empty()) {
            whole.insert(r.shape.as_str(), name);
        }
    }
    let nowhere: Vec<_> = seen.rows.iter().filter(|(_, rows)| rows.iter().all(|r| r.blank)).collect();
    println!("{} sounds, {} blank in every map", seen.rows.len(), nowhere.len());
    for (name, rows) in &nowhere {
        let twin = whole.get(rows[0].shape.as_str()).copied().unwrap_or("-");
        println!("NOWHERE {name}\t{} bytes\t{} maps\ttwin {twin}", rows[0].bytes, rows.len());
    }
    let wanted = format!("{wanted}.map");
    let (mut blank, mut elsewhere, mut other_shape, mut same_length) = (0, 0, 0, 0);
    for (name, rows) in &seen.rows {
        let Some(mine) = rows.iter().find(|r| r.map == wanted && r.blank) else { continue };
        blank += 1;
        let full: Vec<&Row> = rows.iter().filter(|r| !r.blank).collect();
        elsewhere += usize::from(full.iter().any(|r| r.shape == mine.shape));
        other_shape += usize::from(!full.is_empty() && full.iter().all(|r| r.shape != mine.shape));
        let pieces = seen.pieces.get(&mine.bytes).map_or(&[][..], Vec::as_slice);
        same_length += usize::from(full.is_empty() && !pieces.is_empty());
        println!("\n{name}: {} bytes, {}\n  here: {}", mine.bytes, mine.shape, mine.state);
        for r in rows.iter().filter(|r| r.map != wanted) {
            println!("  {}: {}{}", r.map, r.state, if r.shape == mine.shape { "" } else { " (other takes)" });
        }
        if full.is_empty() {
            for p in pieces.iter().take(8) {
                println!("  as long: {} segment {} of {} ({})", p.map, p.segment, p.owner.as_deref().unwrap_or("nobody"), p.page);
            }
        }
    }
    println!(
        "\n{wanted}: {blank} blank sounds; {elsewhere} are whole in another map, {other_shape} only with other takes; {same_length} of the rest have a piece as long somewhere"
    );
    Ok(())
}
