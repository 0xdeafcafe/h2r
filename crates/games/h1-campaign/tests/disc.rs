//! The retail Halo 2 base maps and the Halo 1 levels the campaign converter
//! reads, from the owner's discs (`$H1_ISO`, `$H2_DISC`). Nothing is
//! written to disk; counts go to stdout.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::fs::File;
use std::io::{BufReader, Cursor};

use map::{FourCC, Map, TagId};

fn disc(var: &str, name: &str) -> String {
    std::env::var(var)
        .unwrap_or_else(|_| format!("{}/../../../disc/{name}", env!("CARGO_MANIFEST_DIR")))
}

fn h1_iso() -> xiso::Xiso<BufReader<File>> {
    xiso::Xiso::open(BufReader::new(
        File::open(disc("H1_ISO", "halo1.iso")).unwrap(),
    ))
    .unwrap()
}

fn h1_level(name: &str) -> h1_map::H1Map {
    let mut iso = h1_iso();
    let d = h1_map::disc::Disc::open(&mut iso).unwrap();
    let e = d.map(name).unwrap().clone();
    h1_map::H1Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap().with_bump_palette(d.bump_palette.clone().ok())
}

fn h2_iso() -> xiso::Xiso<BufReader<File>> {
    xiso::Xiso::open(BufReader::new(
        File::open(disc("H2_DISC", "halo2.iso")).unwrap(),
    ))
    .unwrap()
}

fn h2_bytes(name: &str) -> Vec<u8> {
    let mut iso = h2_iso();
    let e = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.path.ends_with(&format!("/{name}.map")))
        .unwrap();
    iso.read(&e).unwrap()
}

fn h2_map(name: &str) -> Map<Cursor<Vec<u8>>> {
    Map::from_reader(Cursor::new(h2_bytes(name))).unwrap()
}

/// Every tag reference in the tree of `root` at `address`: (offset path,
/// group as stored, datum).
fn tag_refs(
    s: &tags::schema::Struct,
    address: u32,
    count: u32,
    mem: &tags::schema::Memory,
    out: &mut Vec<(u32, FourCC, TagId)>,
    depth: usize,
) {
    if depth > 12 || count == 0 {
        return;
    }
    let Some(bytes) = mem.slice(address, s.size * count) else {
        return;
    };
    let bytes = bytes.to_vec();
    for i in 0..count {
        let e = (i * s.size) as usize;
        for (&at, f) in &s.fields {
            let w = |o: usize| u32::from_le_bytes(bytes[e + o..e + o + 4].try_into().unwrap());
            match f {
                tags::schema::Field::TagRef => {
                    let g = FourCC(w(at as usize).to_be_bytes());
                    out.push((address + e as u32 + at, g, TagId(w(at as usize + 4))));
                }
                tags::schema::Field::Block(child) => {
                    let n = w(at as usize);
                    let a = w(at as usize + 4);
                    if n > 0 && n < 100_000 {
                        tag_refs(child, a, n, mem, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Groups whose tags are objects: their references are followed.
const OBJECT_GROUPS: [&[u8; 4]; 12] = [
    b"bipd", b"vehi", b"weap", b"eqip", b"garb", b"proj", b"scen", b"mach", b"ctrl", b"ssce",
    b"bloc", b"crea",
];

/// Per group, the root block fields (`tags::schema` offsets) that hold at
/// least one element on every retail tag of that group (groups with at
/// least 20 tags: 05a's five skies all have a bitmap layer, but 21 of the
/// disc's 91 have none). The engine indexes some such blocks without a count
/// check (a30's second fault: `mode +0x34` section groups, read at
/// `0x0013767a`), so a converted tag that leaves one empty is suspect.
type Filled = std::collections::HashMap<FourCC, std::collections::BTreeSet<u32>>;

fn map_memory(m: &mut Map<Cursor<Vec<u8>>>) -> tags::schema::Memory {
    let space = m.metadata_space().unwrap();
    let meta = m
        .read_file_range(space.file_offset, u64::from(space.size))
        .unwrap();
    tags::schema::Memory::from_regions(
        vec![(space.virtual_base, meta)],
        vec![(space.virtual_base, space.virtual_base + space.size)],
    )
}

fn root_blocks(st: &tags::schema::Struct) -> impl Iterator<Item = u32> + '_ {
    st.fields
        .iter()
        .filter(|(_, f)| matches!(f, tags::schema::Field::Block(_)))
        .map(|(at, _)| *at)
}

fn count_at(mem: &tags::schema::Memory, a: u32) -> u32 {
    mem.slice(a, 4)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

/// [`Filled`] from a retail map.
fn filled_profile(m: &mut Map<Cursor<Vec<u8>>>) -> Filled {
    let mem = map_memory(m);
    let schema = tags::schema::Schema::builtin();
    let mut seen: std::collections::HashMap<FourCC, (usize, std::collections::BTreeSet<u32>)> =
        Default::default();
    for t in m.tags() {
        let (Some(loc), Some(st)) = (t.location, schema.groups.get(&t.group)) else {
            continue;
        };
        let full: std::collections::BTreeSet<u32> = root_blocks(st)
            .filter(|at| count_at(&mem, loc.address + at) > 0)
            .collect();
        let e = seen.entry(t.group).or_insert_with(|| (0, full.clone()));
        e.0 += 1;
        e.1 = e.1.intersection(&full).copied().collect();
    }
    seen.into_iter()
        .filter(|(_, (n, s))| *n >= 20 && !s.is_empty())
        .map(|(g, (_, s))| (g, s))
        .collect()
}

/// Root blocks the base map's retail tags always fill but other retail
/// maps leave empty somewhere, so empty is a retail state: `vehi +0x1c8`,
/// the seats (06a_sentinelwalls has three vehicles with none; a10's Halo
/// ring and b30's falling box, built from the `vehi` definition, have
/// none in Halo 1 either).
const RETAIL_MAY_LEAVE_EMPTY: &[(FourCC, u32)] = &[(FourCC(*b"vehi"), 0x1c8)];

/// Root blocks of the tag `id` that every retail tag of its group fills
/// and this one leaves empty.
fn empty_where_retail_fills(
    m: &Map<Cursor<Vec<u8>>>,
    mem: &tags::schema::Memory,
    filled: &Filled,
    id: TagId,
) -> Vec<String> {
    let Ok(t) = m.tag(id) else { return Vec::new() };
    let (Some(loc), Some(want)) = (t.location, filled.get(&t.group)) else {
        return Vec::new();
    };
    want.iter()
        .filter(|at| !RETAIL_MAY_LEAVE_EMPTY.contains(&(t.group, **at)))
        .filter(|at| count_at(mem, loc.address + **at) == 0)
        .map(|at| {
            format!(
                "{} {}: block +{at:#x} is empty; every retail {} fills it",
                t.group,
                t.name.as_deref().unwrap_or("?"),
                t.group
            )
        })
        .collect()
}

/// The object sweep over a built map: from `roots` (palette entries and
/// AI characters), every object, `hlmt` and `char` reachable through tag
/// references is checked, and each reference it holds must name a tag of
/// its group (or a descendant) whose data is present. On each `hlmt`, the
/// node count must cover the render model's nodes and the physics model's
/// rigid-body nodes: `object_new` sizes an object's node matrices by the
/// `hlmt` count (at least one), and the model, graph and physics write one
/// per their node (a30's first crash: converted `hlmt`s had none).
/// Every tag reached, and every tag one of them names, is also checked
/// against `filled` (root blocks retail always fills).
/// Returns (tags checked, problems).
fn object_sweep(
    m: &Map<Cursor<Vec<u8>>>,
    mem: &tags::schema::Memory,
    roots: &[TagId],
    filled: &Filled,
) -> (usize, Vec<String>) {
    let mut shape_checked = std::collections::HashSet::new();
    let schema = tags::schema::Schema::builtin();
    let word = |a: u32| {
        mem.slice(a, 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let half = |a: u32| {
        mem.slice(a, 2)
            .map(|b| i16::from_le_bytes(b.try_into().unwrap()))
    };
    let descends = |g: FourCC, of: FourCC| {
        g == of
            || m.groups()
                .iter()
                .any(|x| x.class == g && (x.parent == Some(of) || x.grandparent == Some(of)))
    };
    let unloaded = |g: FourCC| g == FourCC(*b"sbsp") || g == FourCC(*b"ltmp");
    let follow = |g: FourCC| {
        OBJECT_GROUPS.iter().any(|o| g.0 == **o) || [*b"hlmt", *b"char", *b"sky "].contains(&g.0)
    };
    let mut queue: Vec<TagId> = roots
        .iter()
        .copied()
        .filter(|t| *t != TagId::NULL)
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut bad = Vec::new();
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(t) = m.tag(id) else {
            bad.push(format!("{id:?} names no tag"));
            continue;
        };
        let label = format!("{} {}", t.group, t.name.as_deref().unwrap_or("?"));
        let Some(loc) = t.location else {
            bad.push(format!("{label}: no data"));
            continue;
        };
        let Some(st) = schema.groups.get(&t.group) else {
            continue;
        };
        if shape_checked.insert(id) {
            bad.extend(empty_where_retail_fills(m, mem, filled, id));
        }
        let mut refs = Vec::new();
        tag_refs(st, loc.address, 1, mem, &mut refs, 0);
        for (at, g, r) in refs {
            if r == TagId::NULL || g.0 == [0xff; 4] {
                continue;
            }
            if shape_checked.insert(r) {
                bad.extend(empty_where_retail_fills(m, mem, filled, r));
            }
            match m.tag(r) {
                Err(_) => bad.push(format!(
                    "{label} +{:#x}: {g} {r:?} names no tag",
                    at - loc.address
                )),
                Ok(rt) if !descends(rt.group, g) => bad.push(format!(
                    "{label} +{:#x}: {g} names a {}",
                    at - loc.address,
                    rt.group
                )),
                Ok(rt) if rt.location.is_none() && !unloaded(rt.group) => bad.push(format!(
                    "{label} +{:#x}: {} {} has no data",
                    at - loc.address,
                    rt.group,
                    rt.name.as_deref().unwrap_or("?")
                )),
                Ok(rt) if follow(rt.group) => queue.push(r),
                Ok(_) => {}
            }
        }
        if t.group == FourCC(*b"hlmt") {
            let a = loc.address;
            let nodes = word(a + 0x78).unwrap_or(0);
            let mode = TagId(word(a + 4).unwrap_or(u32::MAX));
            if let Some(ml) = m.tag(mode).ok().and_then(|t| t.location) {
                let mn = word(ml.address + 0x48).unwrap_or(0);
                if nodes < mn.max(1) {
                    bad.push(format!("{label}: {nodes} nodes, its render model has {mn}"));
                }
            }
            let phmo = TagId(word(a + 0x24).unwrap_or(u32::MAX));
            if let Some(pl) = m.tag(phmo).ok().and_then(|t| t.location) {
                let n = word(pl.address + 0x38).unwrap_or(0);
                let at = word(pl.address + 0x3c).unwrap_or(0);
                let top = (0..n)
                    .filter_map(|i| half(at + i * 0x90))
                    .max()
                    .unwrap_or(-1);
                if i64::from(top) >= i64::from(nodes.max(1)) {
                    bad.push(format!(
                        "{label}: physics rigid bodies reach node {top}, the hlmt has {nodes}"
                    ));
                }
            }
        }
    }
    (seen.len(), bad)
}

/// Every object palette entry of the scenario at `addr` (`bytes` its
/// root), by `tags::object::OBJECT_TYPES`.
fn palette_roots(bytes: &[u8], addr: u32, mem: &tags::schema::Memory) -> Vec<TagId> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let _ = addr;
    let mut out = Vec::new();
    for ty in tags::object::OBJECT_TYPES {
        let Some((_, pal, _)) = ty.placement else {
            continue;
        };
        let n = word(bytes, pal as usize);
        let a = word(bytes, pal as usize + 4);
        if let Some(p) = mem.slice(a, n * 0x28) {
            out.extend((0..n as usize).map(|i| TagId(word(p, i * 0x28 + 4))));
        }
    }
    out
}

/// The sweep over a whole map: its scenario's palettes, skies and AI characters,
/// checked against `filled` (from the retail base).
fn sweep_map(m: &mut Map<Cursor<Vec<u8>>>, filled: &Filled) -> (usize, Vec<String>) {
    let scnr = m.scenario().unwrap().clone();
    let addr = scnr.location.unwrap().address;
    let mem = map_memory(m);
    let bytes = m.read_tag_bytes(scnr.id).unwrap();
    let mut roots = palette_roots(&bytes, addr, &mem);
    // The skies (`scnr +0x8`, a reference each): their models are converted too.
    let skies = count_at(&mem, addr + 8);
    let at = count_at(&mem, addr + 0xc);
    roots.extend((0..skies).map(|i| TagId(count_at(&mem, at + 8 * i + 4))));
    let view = tags::geometry::TagView::new(&bytes, addr);
    if let Ok(ai) = h1_campaign::ai::h2::ScenarioAi::read(&view) {
        roots.extend(ai.character_palette.iter().copied());
    }
    object_sweep(m, &mem, &roots, filled)
}

/// Placement scales (`+0x20`, f32) of the weapons, equipment and vehicles
/// placed, by bit pattern: (zeros, ones, others). Zero is retail's usual
/// value (05a: 528 of 634 placements, all types), so a converted zero
/// is not a defect.
fn placement_scales(m: &mut Map<Cursor<Vec<u8>>>) -> Vec<(&'static str, [usize; 3])> {
    let scnr = m.scenario().unwrap().clone();
    let mem = map_memory(m);
    let root = scnr.location.unwrap().address;
    let mut out = Vec::new();
    for ty in tags::object::OBJECT_TYPES {
        let Some((at, _, stride)) = ty.placement else {
            continue;
        };
        let n = count_at(&mem, root + u32::from(at));
        let a = count_at(&mem, root + u32::from(at) + 4);
        let mut c = [0; 3];
        for i in 0..n {
            c[match count_at(&mem, a + i * u32::from(stride) + 0x20) {
                0 => 0,
                0x3f80_0000 => 1,
                _ => 2,
            }] += 1;
        }
        if n > 0 {
            out.push((ty.group, c));
        }
    }
    out
}

#[test]
#[ignore = "reads disc/halo2.iso"]
fn object_sweep_is_clean_on_the_retail_base() {
    let mut base = h2_map(h1_campaign::BASE);
    let filled = filled_profile(&mut base);
    let (n, bad) = sweep_map(&mut base, &filled);
    println!("{}: {n} tags swept", h1_campaign::BASE);
    println!(
        "placement scales (0, 1, other): {:?}",
        placement_scales(&mut base)
    );
    assert!(bad.is_empty(), "{bad:#?}");
    if let Ok(path) = std::env::var("H1_SWEEP_MAP") {
        let mut m = Map::from_reader(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
        let (n, bad) = sweep_map(&mut m, &filled);
        println!("{path}: {n} tags swept, {} problems", bad.len());
        println!(
            "placement scales (0, 1, other): {:?}",
            placement_scales(&mut m)
        );
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn h1_trigger_volumes_read() {
    let h1 = h1_level("a30");
    let vols = h1_campaign::scenario::trigger_volumes(&h1).unwrap();
    println!("a30 trigger volumes: {}", vols.len());
    for v in vols.iter().take(5) {
        println!("  {v:?}");
    }
    assert!(!vols.is_empty());
    assert!(
        vols.iter().all(
            |v| !v.name.is_empty() && v.name.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        )
    );
    let unit = |v: [f32; 3]| ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() - 1.0).abs() < 1e-3;
    for v in &vols {
        assert!(unit(v.forward) && unit(v.up), "{v:?}");
        assert!(v.extents.iter().all(|e| e.is_finite()), "{v:?}");
    }
}

/// Every Halo 1 level's converted scripts only ask the retail interpreter
/// for casts and builtins it has (`hs::Scenario::unrunnable`, checked clean
/// on every retail scenario by `hs`'s `casts_disc`). b30's first fault was a
/// string literal where Halo 2 wants a `unit_seat_mapping`: the cast table
/// has no entry, and the interpreter called address 0. `$H1_LEVELS` (comma
/// separated) limits the levels.
#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn retail_ai_control_hooks_match_spawn_follow_and_uncover_paths() {
    let mut source = h1_iso();
    let entry = source.find("/default.xbe").unwrap();
    let source = source.read(&entry).unwrap();
    let source = xbe::Xbe::parse(&source).unwrap();
    let mut target = h2_iso();
    let entry = target.find("default.xbe").unwrap();
    let target = target.read(&entry).unwrap();
    let target = xbe::Xbe::parse(&target).unwrap();
    let call = |image: &xbe::Xbe<'_>, at: u32, expected| {
        let bytes = image.bytes_at(at, 5).unwrap();
        assert_eq!(bytes[0], 0xe8);
        let displacement = u32::from_le_bytes(bytes[1..].try_into().unwrap());
        assert_eq!(at.wrapping_add(5).wrapping_add(displacement), expected);
    };
    call(&source, 0x001415af, 0x0013b270);
    call(&source, 0x0013e381, 0x0013b270);
    call(&source, 0x0013bd1f, 0x0013b500);
    call(&source, 0x0013eb01, 0x0013e280);
    call(&source, 0x0013eb0d, 0x0013c910);
    call(&target, 0x001c7813, 0x00200930);
    assert_eq!(&target.bytes_at(0x00200957, 5).unwrap()[1..], &0xc760u32.to_le_bytes());
    assert_eq!(&target.bytes_at(0x0020098a, 5).unwrap()[1..], &0x163cu32.to_le_bytes());
    call(&target, 0x002016ab, 0x002039d0);
    call(&target, 0x00201912, 0x00203780);
    call(&target, 0x00274d61, 0x001a80e0);
    let uncover = target.read_u32(0x0046eeb8 + 35 * 4).unwrap();
    assert_eq!(uncover, 0x0047e908);
    assert_eq!(target.read_u32(uncover + 0x10).unwrap(), 0x001b84a0);
    assert_eq!(target.read_u32(uncover + 0x18).unwrap(), 0x001b8540);
    assert_eq!(target.read_u32(uncover + 0x40).unwrap(), 0x001b85a0);
    assert_eq!(target.read_u32(uncover + 0x44).unwrap(), 0x001b89d0);
    assert_eq!(target.read_u32(uncover + 0x48).unwrap(), 0x001b8ae0);
    call(&source, 0x001674be, 0x00165720);
    call(&source, 0x0016573b, 0x0016e070);
    call(&target, 0x001b2134, 0x002605d0);
    call(&target, 0x001b2190, 0x002626b0);
    let presearch = target.read_u32(0x0046eeb8 + 28 * 4).unwrap();
    assert_eq!(target.read_u32(presearch + 0x10).unwrap(), 0x001b44d0);
}

#[test]
#[ignore = "reads disc/halo1.iso and disc/halo2.iso"]
fn retail_uncover_and_combat_timer_contact_rules() {
    let mut source = h1_iso();
    let source_entry = source.find("/default.xbe").unwrap();
    let source = source.read(&source_entry).unwrap();
    let source = xbe::Xbe::parse(&source).unwrap();
    let mut target = h2_iso();
    let target_entry = target.find("default.xbe").unwrap();
    let target = target.read(&target_entry).unwrap();
    let target = xbe::Xbe::parse(&target).unwrap();

    // Actor-defined time and damage operands and the two inclusive thresholds.
    assert_eq!(&source.bytes_at(0x163c96, 6).unwrap()[2..], &0x2d8u32.to_le_bytes());
    assert_eq!(&source.bytes_at(0x163ce6, 6).unwrap()[2..], &0x324u32.to_le_bytes());
    assert_eq!(source.bytes_at(0x163cdf, 4).unwrap(), [0x3b, 0xc1, 0x7d, 2]);
    assert_eq!(source.bytes_at(0x163d07, 5).unwrap(), [0xf6, 0xc4, 5, 0x7a, 2]);
    assert_eq!(source.read_u32(0x1f0aa8).unwrap(), 30.0f32.to_bits());
    assert_eq!(source.read_u32(0x1f0ca0).unwrap(), (1.0f32 / 60.0).to_bits());
    assert_eq!(source.bytes_at(0x966e6, 3).unwrap(), [0x83, 0xf8, 60]);

    // Only the focused prop contributes awareness. Encounter timers use the
    // actor's own mode and baseline. An actor in combat 5 releases its squad.
    assert_eq!(source.bytes_at(0x1507e9, 6).unwrap(), [0x8b, 0x82, 0x70, 2, 0, 0]);
    assert_eq!(source.bytes_at(0x152e76, 10).unwrap(),
        [0xc7, 0x86, 0x6c, 2, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(source.bytes_at(0x150943, 7).unwrap(), [0x66, 0x83, 0x79, 0x32, 0, 0x7e, 0x22]);
    let combat: Vec<_> = source.bytes_at(0x1f025c, 24).unwrap().chunks_exact(2)
        .map(|word| u16::from_le_bytes(word.try_into().unwrap())).collect();
    assert_eq!(combat, [0, 0, 0, 1, 2, 2, 3, 4, 5, 5, 7, 7]);
    assert_eq!(source.bytes_at(0x13db0c, 16).unwrap(),
        [0x66, 0x83, 0x7d, 0x6a, 3, 0x75, 0x0e, 0x66, 0x8b, 0x45, 0x6e, 0x66, 0x3b, 0x45, 0x72, 0x7e]);
    assert_eq!(source.bytes_at(0x167bff, 5).unwrap(), [0x66, 0x83, 0x7e, 0x6e, 5]);

    // Native H2 focus assignment, recognition timestamp and damage packet.
    assert_eq!(target.bytes_at(0x267798, 6).unwrap(), [0x89, 0xbe, 0x38, 3, 0, 0]);
    assert_eq!(target.bytes_at(0x1e3531, 5).unwrap(), [0xe8, 0x0a, 0x31, 8, 0]);
    assert_eq!(target.bytes_at(0x200d11, 3).unwrap(), [0x8b, 0x48, 0x10]);
    assert_eq!(target.bytes_at(0x265006, 3).unwrap(), [0x89, 0x4d, 0x10]);
    assert_eq!(target.bytes_at(0x0d7cfc, 2).unwrap(), [0xf3, 0xab]);
    assert_eq!(target.bytes_at(0x0d8e5e, 5).unwrap(), [0xf3, 0x0f, 0x11, 0x4f, 0x28]);
    assert_eq!(target.bytes_at(0x0d9013, 3).unwrap(), [0xc2, 0x0c, 0]);
}

#[test]
#[ignore = "reads H2_DISC"]
fn migration_speech_events_use_retail_order_patterns() {
    let mut map = h2_map(h1_campaign::base_for("a50"));
    let tag = map.tags().iter().find(|tag| tag.group == FourCC(*b"adlg")).unwrap().clone();
    let bytes = map.read_tag_bytes(tag.id).unwrap();
    let base = tag.location.unwrap().address;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let patterns = (word(0xc) - base) as usize;
    let index = (word(0x20) - base) as usize;
    for (event, pattern, name) in [
        (111, 138, "newordr_advance"),
        (114, 144, "newordr_retreat"),
    ] {
        let range = word(index + event * 4);
        assert_eq!(range & 0xffff, pattern);
        assert!(range >> 16 > 0);
        let string = word(patterns + pattern as usize * 0x40 + 4) as u16;
        assert_eq!(map.strings()[usize::from(string)].as_deref(), Some(name));
    }
}

