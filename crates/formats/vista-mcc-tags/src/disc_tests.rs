//! The owner's Halo 2 Vista maps through the whole of this crate: read
//! with `VistaMccSource`, laid out again with `to_vista_mcc_set`, and taken to the Xbox
//! layout and back with `convert`. Ignored: they need `H2_VISTA_MAPS`
//! (docs/formats/tags/vista-mcc-layouts.md, "Checked on the owner's maps").
use crate::convert::{to_vista_mcc, to_xbox};
use crate::lay::{VistaMccOptions, to_vista_mcc_set};
use crate::source::VistaMccSource;
use map::ResourceFile;
use vista_mcc_map::VistaMccMap;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use tags::repo::{Body, LooseTag, Origin, TagKey, TagSource};
use tags::schema::hex_fourcc;

const CACHES: [(&str, ResourceFile); 3] = [
    ("mainmenu.map", ResourceFile::MainMenu),
    ("shared.map", ResourceFile::Shared),
    ("single_player_shared.map", ResourceFile::SinglePlayerShared),
];

/// Every `.map` of `H2_VISTA_MAPS`, and the shared caches among them.
pub(crate) fn maps() -> (Vec<PathBuf>, Vec<(ResourceFile, VistaMccMap)>) {
    let dir = PathBuf::from(
        std::env::var_os("H2_VISTA_MAPS").expect("H2_VISTA_MAPS: a folder of Halo 2 Vista maps"),
    );
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no .map files in {}", dir.display());
    let caches = CACHES
        .iter()
        .filter_map(|(name, file)| VistaMccMap::open(dir.join(name)).ok().map(|m| (*file, m)))
        .collect();
    (paths, caches)
}

pub(crate) fn source<'m>(map: &'m VistaMccMap, caches: &'m [(ResourceFile, VistaMccMap)]) -> VistaMccSource<'m> {
    let mut src = VistaMccSource::new(map).unwrap();
    for (file, cache) in caches {
        src.set_cache(*file, cache);
    }
    src
}

/// Every own tag of the map.
fn own(src: &mut VistaMccSource<'_>) -> Vec<LooseTag> {
    src.keys()
        .iter()
        .map(|k| src.read(k).unwrap_or_else(|e| panic!("{k}: {e}")).unwrap())
        .collect()
}

/// `tag` with a shared cache's own resources as local ones: where they
/// sit in the file is the layout's, not the tag's. Losses are left out.
fn placeless(mut tag: LooseTag, own: ResourceFile) -> LooseTag {
    if let Body::Tree(t) = &mut tag.body {
        // A resource of a cache that was not given is a loss on the first
        // read and an empty field after it.
        t.losses.clear();
        for r in &mut t.raws {
            if matches!(r.origin, Origin::External { file, .. } if file == own) {
                r.origin = Origin::Local;
            }
        }
    }
    tag
}

/// Where two tags first differ, for a failure line.
fn difference(a: &LooseTag, b: &LooseTag) -> String {
    let (Some(x), Some(y)) = (a.tree(), b.tree()) else {
        return "one is an alias".into();
    };
    if x.nodes.len() != y.nodes.len() {
        return format!("{} nodes, then {}", x.nodes.len(), y.nodes.len());
    }
    for (i, (n, m)) in x.nodes.iter().zip(&y.nodes).enumerate() {
        if n.bytes.len() != m.bytes.len() {
            return format!("node {i}: {:#x} bytes, then {:#x}", n.bytes.len(), m.bytes.len());
        }
        if let Some(at) = n.bytes.iter().zip(&m.bytes).position(|(p, q)| p != q) {
            return format!("node {i} (element size {:#x}): byte {at:#x} differs", n.size);
        }
        if n.fields != m.fields {
            let at = n.fields.iter().zip(&m.fields).position(|(p, q)| p != q);
            return format!(
                "node {i}: fields differ ({} then {}, first at {:?}: {:?} then {:?})",
                n.fields.len(),
                m.fields.len(),
                at,
                at.map(|j| &n.fields[j]),
                at.map(|j| &m.fields[j]),
            );
        }
        if (n.count, n.size, n.align) != (m.count, m.size, m.align) {
            return format!(
                "node {i}: count, size, alignment {:?}, then {:?}",
                (n.count, n.size, n.align),
                (m.count, m.size, m.align)
            );
        }
    }
    if x.raws.len() != y.raws.len() {
        return format!("{} raws, then {}", x.raws.len(), y.raws.len());
    }
    for (i, (r, s)) in x.raws.iter().zip(&y.raws).enumerate() {
        if r != s {
            return format!("raw {i}: {:?} {:#x} bytes, then {:?} {:#x} bytes", r.origin, r.len, s.origin, s.len);
        }
    }
    if x.losses != y.losses {
        return format!("losses {:?}, then {:?}", x.losses, y.losses);
    }
    "something outside nodes, raws and losses".into()
}

/// A map read, laid out as a new image and read again gives the same tags:
/// trees, references, string ids and raw resources.
#[test]
#[ignore = "needs H2_VISTA_MAPS, a folder of Halo 2 Vista maps"]
fn the_owners_maps_lay_out_again_as_the_same_tags() {
    let (paths, caches) = maps();
    for path in &paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let map = VistaMccMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        let tags = own(&mut src);
        let key_of = |id: map::TagId| {
            let t = map.tag(id).unwrap();
            TagKey::new(t.group, map.name(id.index()).unwrap())
        };
        let shared: Vec<_> = map
            .tags()
            .filter(|t| map.is_shared(t))
            .map(|t| (key_of(t.id), t.id))
            .collect();
        let h = map.header();
        let own = match h.cache_type {
            map::CacheType::MainMenu => ResourceFile::MainMenu,
            map::CacheType::Shared => ResourceFile::Shared,
            map::CacheType::SinglePlayerShared => ResourceFile::SinglePlayerShared,
            _ => ResourceFile::Local,
        };
        let opts = VistaMccOptions {
            kind: map.kind(),
            cache_type: h.cache_type,
            name: h.name.clone(),
            scenario: key_of(map.scenario()),
            globals: key_of(map.globals()),
            created: h.created,
            strings: (0..map.string_count()).map(|i| map.string(i).map(str::to_owned)).collect(),
            shared,
        };
        let set = to_vista_mcc_set(&mut src, &tags, &opts).unwrap_or_else(|e| panic!("{stem}: {e}"));
        let image = set.build().unwrap_or_else(|e| panic!("{stem}: {e}"));
        let again = VistaMccMap::parse(image).unwrap_or_else(|e| panic!("{stem}: {e}"));
        again.validate_checksum().unwrap();
        let mut back = source(&again, &caches);
        // Per group: tags, tags that differ, the first that does.
        let mut groups: BTreeMap<String, (usize, usize, Option<String>)> = BTreeMap::new();
        for tag in &tags {
            let g = groups.entry(hex_fourcc(tag.key.group)).or_default();
            g.0 += 1;
            let same = match back.read(&tag.key) {
                Ok(Some(got)) => {
                    let (got, want) = (placeless(got, own), placeless(tag.clone(), own));
                    if got != want {
                        g.2.get_or_insert_with(|| format!("{}: {}", tag.key, difference(&want, &got)));
                    }
                    got == want
                }
                Ok(None) => false,
                Err(e) => {
                    g.2.get_or_insert_with(|| format!("{}: {e}", tag.key));
                    false
                }
            };
            if !same {
                g.1 += 1;
                g.2.get_or_insert_with(|| tag.key.to_string());
            }
        }
        println!(
            "{stem}: {} tags, {} shared; tag data {:#x} -> {:#x}, file {:#x} -> {:#x}",
            tags.len(),
            opts.shared.len(),
            h.tag_data_size,
            again.header().tag_data_size,
            map.bytes().len(),
            again.bytes().len(),
        );
        let differ: Vec<String> = groups
            .iter()
            .filter(|(_, v)| v.1 > 0)
            .map(|(g, v)| format!("{g}: {} of {} ({})", v.1, v.0, v.2.as_deref().unwrap_or("")))
            .collect();
        assert!(differ.is_empty(), "{stem}: tags that read back differently:\n{}", differ.join("\n"));
    }
}

/// Every own tag goes to the Xbox layout and back to Vista's. A group the
/// table replaces is refused both ways; the rest come back as they were,
/// less the bytes Vista added (which an Xbox tag has no place for).
#[test]
#[ignore = "needs H2_VISTA_MAPS, a folder of Halo 2 Vista maps"]
fn the_owners_tags_convert_to_the_xbox_layout_and_back() {
    let (paths, caches) = maps();
    // Per group: tags, refused, failed, back the same, back different, first note.
    let mut groups: BTreeMap<String, (usize, usize, usize, usize, usize, Option<String>)> = BTreeMap::new();
    for path in &paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let map = VistaMccMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        for tag in own(&mut src) {
            let g = groups.entry(hex_fourcc(tag.key.group)).or_default();
            g.0 += 1;
            let xbox = match to_xbox(&tag, map.kind()) {
                Ok(x) => x,
                Err(e) => {
                    let refused = e.to_string().contains("take the tag from the target");
                    if refused { g.1 += 1 } else { g.2 += 1 }
                    g.5.get_or_insert_with(|| format!("{stem}: {e}"));
                    continue;
                }
            };
            // The resources the conversion made, by the hash the tree names.
            let made: HashMap<[u8; 32], Vec<u8>> = xbox
                .tag
                .tree()
                .map(|t| t.raws.iter().map(|r| r.hash).zip(xbox.raws.iter().cloned()).collect())
                .unwrap_or_default();
            match to_vista_mcc(&xbox.tag, map.kind(), &mut |r| made.get(&r.hash).cloned()) {
                Ok(pc) if pc.tag == tag => g.3 += 1,
                Ok(pc) => {
                    g.4 += 1;
                    g.5.get_or_insert_with(|| format!("{stem}: {}: {}", tag.key, difference(&tag, &pc.tag)));
                }
                Err(e) => {
                    g.2 += 1;
                    g.5.get_or_insert_with(|| format!("{stem}: back: {e}"));
                }
            }
        }
    }
    println!("group  tags  refused  failed  same  differ  first note");
    for (group, (tags, refused, failed, same, differ, note)) in &groups {
        println!(
            "{group:<6} {tags:>5} {refused:>7} {failed:>7} {same:>5} {differ:>7}  {}",
            note.as_deref().unwrap_or("")
        );
    }
    let failed: Vec<&String> = groups.iter().filter(|(_, v)| v.2 > 0).map(|(g, _)| g).collect();
    assert!(failed.is_empty(), "groups with tags that fail to convert: {failed:?}");
}

/// How two trees compare with their raw resources left out: `0` the same,
/// `1` the same shape (every node's element size and count) with other
/// bytes or fields, `2` another shape.
fn likeness(a: &LooseTag, b: &LooseTag) -> usize {
    let (Some(x), Some(y)) = (a.tree(), b.tree()) else {
        return 2;
    };
    let shape = |t: &tags::repo::Tree| t.nodes.iter().map(|n| (n.size, n.count)).collect::<Vec<_>>();
    if shape(x) != shape(y) {
        return 2;
    }
    let same = x.nodes.iter().zip(&y.nodes).all(|(n, m)| {
        let plain = |n: &tags::repo::Node| {
            n.fields
                .iter()
                .filter(|(_, v)| !matches!(v, tags::repo::Value::Raw(_)))
                .cloned()
                .collect::<Vec<_>>()
        };
        n.bytes == m.bytes && plain(n) == plain(m)
    });
    usize::from(!same)
}

/// The owner's Vista maps against the Xbox tag store at `H2_TAGS`: which
/// shared tags the maps name are in the store, and how each own tag,
/// taken to the Xbox layout, compares with the store's tag of that name.
/// A measurement (docs/formats/tags/notes): it fails only on a tag that
/// does not convert.
#[test]
#[ignore = "needs H2_VISTA_MAPS and H2_TAGS, the Xbox tag store"]
fn the_owners_maps_against_the_xbox_tag_store() {
    use std::collections::BTreeSet;
    let store = std::env::var_os("H2_TAGS").expect("H2_TAGS: the Xbox tag store");
    let mut repo = tags::repo::TagRepo::open(PathBuf::from(store)).unwrap();
    let xbox: BTreeSet<TagKey> = repo.keys().into_iter().collect();
    assert!(!xbox.is_empty(), "the store holds no tags");
    let (paths, caches) = maps();
    for path in &paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let map = VistaMccMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        let tags = own(&mut src);
        let mine: BTreeSet<&TagKey> = tags.iter().map(|t| &t.key).collect();
        // Per group: shared tags named, of them in the store.
        let mut named: BTreeMap<String, (BTreeSet<TagKey>, usize)> = BTreeMap::new();
        // Per group: own tags, with a store tag of the name, same, same shape, other shape, refused.
        let mut pairs: BTreeMap<String, [usize; 6]> = BTreeMap::new();
        for tag in &tags {
            for node in tag.tree().map(|t| t.nodes.as_slice()).unwrap_or_default() {
                for (_, v) in &node.fields {
                    if let tags::repo::Value::Ref(k) = v
                        && !mine.contains(k)
                    {
                        named.entry(hex_fourcc(k.group)).or_default().0.insert(k.clone());
                    }
                }
            }
            let p = pairs.entry(hex_fourcc(tag.key.group)).or_default();
            p[0] += 1;
            if !xbox.contains(&tag.key) {
                continue;
            }
            p[1] += 1;
            let theirs = repo.read(&tag.key).unwrap().unwrap();
            match to_xbox(tag, map.kind()) {
                Ok(ours) => p[2 + likeness(&ours.tag, &theirs)] += 1,
                Err(e) if e.to_string().contains("take the tag from the target") => p[5] += 1,
                Err(e) => panic!("{stem}: {}: {e}", tag.key),
            }
        }
        println!("{stem}: shared tags named by own tags");
        println!("group  named  in the store");
        let (mut all, mut found) = (0, 0);
        for (group, (keys, have)) in &mut named {
            *have = keys.iter().filter(|k| xbox.contains(*k)).count();
            println!("{group:<6} {:>5} {have:>13}", keys.len());
            all += keys.len();
            found += *have;
        }
        println!("total  {all:>5} {found:>13}");
        println!("{stem}: own tags against the store's of the same name");
        println!("group   own  named  same  same shape  other shape  refused");
        let mut sum = [0usize; 6];
        for (group, p) in &pairs {
            println!("{group:<6} {:>4} {:>6} {:>5} {:>11} {:>12} {:>8}", p[0], p[1], p[2], p[3], p[4], p[5]);
            for (s, v) in sum.iter_mut().zip(p) {
                *s += v;
            }
        }
        println!("total  {:>4} {:>6} {:>5} {:>11} {:>12} {:>8}", sum[0], sum[1], sum[2], sum[3], sum[4], sum[5]);
    }
}

/// Groups whose every own tag must take its resources to the Xbox form.
const GEOMETRY_GROUPS: [&str; 4] = ["sbsp", "ltmp", "mode", "PRTM"];

/// Every own `bitm`, `mode`, `sbsp`, `ltmp`, `PRTM` and `DECR` to the Xbox
/// layout (`convert::to_xbox`), then its resources to the Xbox form
/// (`raws::to_xbox`). Prints per group the tags, the converted, the
/// resources made and the refused with the first reason; fails when a tag
/// of [`GEOMETRY_GROUPS`] is refused.
#[test]
#[ignore = "needs H2_VISTA_MAPS, a folder of Halo 2 Vista maps"]
fn the_owners_resources_convert_to_xbox() {
    let (paths, caches) = maps();
    // Per group: tags, converted, resources made, refused, first reason.
    let mut groups: BTreeMap<String, (usize, usize, usize, usize, Option<String>)> = BTreeMap::new();
    for path in &paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let map = VistaMccMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        for tag in own(&mut src) {
            if !crate::raws::converts(tag.key.group) {
                continue;
            }
            let g = groups.entry(hex_fourcc(tag.key.group)).or_default();
            g.0 += 1;
            let done = to_xbox(&tag, map.kind()).and_then(|x| {
                crate::raws::to_xbox(&x.tag, map.kind(), &mut |r| src.raw(r))
            });
            match done {
                Ok(r) => {
                    g.1 += 1;
                    g.2 += r.made.len();
                }
                Err(e) => {
                    g.3 += 1;
                    g.4.get_or_insert_with(|| format!("{stem}: {e}"));
                }
            }
        }
    }
    println!("group  tags  converted  made  refused  first reason");
    for (group, (tags, converted, made, refused, reason)) in &groups {
        println!(
            "{group:<6} {tags:>4} {converted:>10} {made:>5} {refused:>8}  {}",
            reason.as_deref().unwrap_or("")
        );
    }
    let refused: Vec<String> = groups
        .iter()
        .filter(|(g, v)| GEOMETRY_GROUPS.contains(&g.as_str()) && v.3 > 0)
        .map(|(g, v)| format!("{g}: {} of {} ({})", v.3, v.0, v.4.as_deref().unwrap_or("")))
        .collect();
    assert!(refused.is_empty(), "geometry the Xbox form refused:\n{}", refused.join("\n"));
}

/// Every own lightmap bitmap (the `bitm` an own `ltmp` names) to the Xbox
/// form with its pages made P8 through their palettes
/// (`raws::to_xbox_with_lightmap`), then back to Vista
/// (`raws::to_vista_mcc_with_palettes`). Prints per map the pages by how they
/// went and how their texels fit; fails when a page named with a palette
/// is not P8, or when a P8 page does not come back as its entries.
#[test]
#[ignore = "needs H2_VISTA_MAPS, a folder of Halo 2 Vista maps"]
fn the_owners_lightmap_pages_become_p8() {
    use crate::raws::{self, PageHow};
    let (paths, caches) = maps();
    let mut checked = 0;
    for path in &paths {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let map = VistaMccMap::open(path).unwrap();
        let mut src = source(&map, &caches);
        let ltmps: Vec<TagKey> = src.keys().into_iter().filter(|k| &k.group.0 == b"ltmp").collect();
        let mut lightmaps: BTreeMap<TagKey, raws::LightmapPages> = BTreeMap::new();
        for k in &ltmps {
            let tag = src.read(k).unwrap().unwrap();
            for (bitmap, pages) in raws::lightmap_pages(&tag).unwrap() {
                lightmaps.entry(bitmap).or_default().merge(pages);
            }
        }
        let (mut p8, mut colour, mut unnamed, mut unused) = (0, 0, 0, 0);
        let (mut texels, mut exact, mut translucent, mut max_error) = (0u64, 0u64, 0u64, 0u8);
        for (key, pages) in &lightmaps {
            let Some(tag) = src.read(key).unwrap() else { continue };
            let x = to_xbox(&tag, map.kind()).unwrap();
            let done = raws::to_xbox_with_lightmap(&x.tag, map.kind(), Some(pages), &mut |r| src.raw(r))
                .unwrap_or_else(|e| panic!("{stem}: {e}"));
            for page in &done.pages {
                match &page.how {
                    PageHow::Palette { fit, others, .. } => {
                        p8 += 1;
                        unused += usize::from(*others > 0);
                        texels += u64::from(fit.texels);
                        exact += u64::from(fit.exact);
                        translucent += u64::from(fit.translucent);
                        max_error = max_error.max(fit.max_error);
                    }
                    PageHow::Colour => colour += 1,
                    PageHow::Unnamed => unnamed += 1,
                }
            }
            // Back to Vista: a P8 page's texels are its palette's entries.
            let made: HashMap<[u8; 32], Vec<u8>> =
                done.made.iter().map(|(r, b)| (r.hash, b.clone())).collect();
            let single = raws::LightmapPages {
                palettes: pages.palettes.iter().map(|(p, v)| (*p, v[..1].to_vec())).collect(),
                colour: Default::default(),
            };
            let pc = raws::to_vista_mcc_with_palettes(&done.tag, map.kind(), None, Some(&single), &mut |r| {
                made.get(&r.hash).cloned().ok_or_else(|| tags::repo::Error::Invalid("not made".into()))
            })
            .unwrap_or_else(|e| panic!("{stem}: {key}: back to Vista: {e}"));
            for page in &done.pages {
                let PageHow::Palette { .. } = page.how else { continue };
                let entries = &single.palettes[&(page.image as u16)][0].colours;
                let t = pc.tag.tree().unwrap();
                let images = t.nodes[0].fields.iter().find_map(|(o, v)| match v {
                    tags::repo::Value::Block(n) if *o == 0x44 => Some(*n as usize),
                    _ => None,
                });
                let node = &t.nodes[images.unwrap()];
                let raw = node.fields.iter().find_map(|(o, v)| match v {
                    tags::repo::Value::Raw(r) if *o == page.image * 0x74 + 0x1c => Some(*r as usize),
                    _ => None,
                });
                let res = &t.raws[raw.unwrap()];
                let bytes = pc.made.iter().find(|(r, _)| r == res).map(|(_, b)| b).unwrap();
                let pixels = tags::vista_mcc_bitmap::unpack_vista(bytes).unwrap();
                assert!(
                    pixels.as_chunks::<4>().0.iter().all(|w| entries.contains(&u32::from_le_bytes(*w))),
                    "{stem}: {key} page {}: a texel back on Vista is not an entry of its palette",
                    page.image
                );
            }
            checked += 1;
        }
        println!(
            "{stem}: {} lightmap bitmaps; pages P8 {p8} (another palette named and unused {unused}), colour {colour}, \
             named by nothing {unnamed}; texels {texels}, exact {exact}, translucent {translucent}, largest colour error {max_error}",
            lightmaps.len()
        );
    }
    assert!(checked > 0, "no Vista lightmap bitmaps found");
}
