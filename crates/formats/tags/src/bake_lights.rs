//! The light state a lightmap bake depends on, as the state hash takes it
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install";
//! `level_packs::lightmap_recipe::state_hash`).
//!
//! [`read`] reads the map as it is loaded, patches applied, into named
//! parts of plain values: each of the scenario's skies with each light's
//! yaw, pitch and parameter block, each light fixture placement, and each
//! `ligh` a fixture places with its shape, colour and intensity fields and
//! function data. A tag is named by its path, never by its datum, and no
//! pointer is in a part, so a map whose tags were laid out anew reads the
//! same parts. `h2 lighting lightmaps` and the game's loader both call it,
//! so a bundle the CLI bakes matches the game's BSP when their lights do.
//!
//! The skies and fixtures are the scenario's, every BSP's: a light of
//! another BSP changing makes this BSP's bundle stale too.
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use map::{FourCC, Map, TagId};

use crate::effects::light::{LIGHT_SIZE, Light};
use crate::effects::{self, Ctx, Rec};
use crate::lighting::{Atmosphere, Sky};
use crate::{Error, Result};

/// The scenario root bytes read: through the light fixture palette.
const SCENARIO_HEAD: usize = 0xf8;
/// The scenario's `skies` block (stride 8, a tag reference each).
const SKIES: usize = 0x8;
/// The scenario's light fixture placements (stride 0x6c) and their palette
/// (stride 0x28, a `ligh` reference at +0); the offsets
/// `h2 lighting`'s lamp reader takes (docs/formats/tags/effects.md).
const FIXTURES: usize = 0xe8;
const FIXTURE_STRIDE: usize = 0x6c;
const PALETTE: usize = 0xf0;
const PALETTE_STRIDE: usize = 0x28;
/// The `ligh` root's value ranges: everything but its tag references
/// (+0x78, +0x90, +0x9c, +0xdc) and block headers (+0xc4, +0xcc, +0xd4).
const LIGHT_VALUES: [(usize, usize); 4] = [(0, 0x78), (0x80, 0x90), (0x98, 0x9c), (0xa4, 0xc4)];

/// How the part of a tag that does not read starts.
const UNREADABLE: &str = "unreadable: ";

/// One named part of the light state: what it is and its bytes.
pub type Part = (String, Vec<u8>);

fn name_of<R: Read + Seek>(map: &Map<R>, id: TagId) -> String {
    if id == TagId::NULL {
        return "none".into();
    }
    map.tag(id)
        .ok()
        .and_then(|t| t.name.clone())
        .unwrap_or_else(|| format!("unnamed {:#010x}", id.0))
}

fn sky_part(sky: &Sky) -> Vec<u8> {
    let mut out = Vec::new();
    // The custom bake takes the diffuse sky from this colour.
    for channel in sky.fallback_rgb {
        out.extend(channel.to_le_bytes());
    }
    out.extend((sky.lights.len() as u32).to_le_bytes());
    for light in &sky.lights {
        for v in light.yaw_pitch {
            out.extend(v.to_bits().to_le_bytes());
        }
        out.extend((light.parameters.len() as u32).to_le_bytes());
        out.extend(&light.parameters);
    }
    out
}

fn light_part(light: &Light) -> Vec<u8> {
    let mut out = Vec::new();
    for (from, to) in LIGHT_VALUES {
        out.extend(light.raw.get(from..to.min(LIGHT_SIZE)).unwrap_or_default());
    }
    for block in [&light.functions_c4, &light.functions_cc, &light.functions_d4] {
        out.extend((block.len() as u32).to_le_bytes());
        for f in block {
            out.extend((f.len() as u32).to_le_bytes());
            out.extend(f);
        }
    }
    out
}

/// The `ligh` record a `ligh <path>` part was made from, its references and
/// block headers zero: what an editor reads a light's shape from without the
/// tag. `None` for a part that says why the tag did not read.
pub fn light_record(part: &[u8]) -> Option<[u8; LIGHT_SIZE]> {
    if part.starts_with(UNREADABLE.as_bytes()) {
        return None;
    }
    let mut out = [0; LIGHT_SIZE];
    let mut at = 0;
    for (from, to) in LIGHT_VALUES {
        let len = to.min(LIGHT_SIZE) - from;
        out[from..from + len].copy_from_slice(part.get(at..at + len)?);
        at += len;
    }
    Some(out)
}

/// The map's light state, in the map's order: `sky[i] <path>` for each of
/// the scenario's skies, `fixture[i] <ligh path>` for each light fixture
/// placement (its row's bytes), then `ligh <path>` for each `ligh` the
/// fixtures place, by path. A sky or `ligh` that does not read is a part
/// naming the error, so the state still differs from one that reads.
pub fn read<R: Read + Seek>(map: &mut Map<R>) -> Result<Vec<Part>> {
    let address = map
        .scenario()
        .and_then(|s| s.location)
        .ok_or(Error::Invalid("no scenario"))?
        .address;
    let (skies, rows, palette) = {
        let mut ctx = Ctx::new(map);
        let head = ctx.mem.read(address, SCENARIO_HEAD)?;
        let head = Rec(&head);
        let skies = ctx.block(head.block(SKIES), 8)?;
        let rows = ctx.block(head.block(FIXTURES), FIXTURE_STRIDE)?;
        let palette = ctx.block(head.block(PALETTE), PALETTE_STRIDE)?;
        (skies, rows, palette)
    };
    let mut parts = Vec::new();
    for (i, entry) in skies.iter().enumerate() {
        let id = Rec(entry).tag_ref(0).id;
        let name = name_of(map, id);
        let bytes = if id == TagId::NULL {
            Vec::new()
        } else {
            match Atmosphere::read(map, id) {
                Ok(Atmosphere::Sky(sky)) => sky_part(&sky),
                Ok(_) => b"not a sky".to_vec(),
                Err(e) => format!("{UNREADABLE}{e}").into_bytes(),
            }
        };
        parts.push((format!("sky[{i}] {name}"), bytes));
    }
    let definitions: Vec<TagId> = palette
        .iter()
        .map(|e| {
            let r = Rec(e).tag_ref(0);
            if r.is_null() || r.group != FourCC(*b"ligh") { TagId::NULL } else { r.id }
        })
        .collect();
    let mut placed: BTreeMap<String, TagId> = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        let slot = usize::try_from(Rec(row).i16(0)).ok();
        let id = slot.and_then(|s| definitions.get(s).copied()).unwrap_or(TagId::NULL);
        let name = name_of(map, id);
        if id != TagId::NULL {
            placed.insert(name.clone(), id);
        }
        parts.push((format!("fixture[{i}] {name}"), row.clone()));
    }
    for (name, id) in placed {
        let bytes = match effects::read::<Light, R>(map, id) {
            Ok(light) => light_part(&light),
            Err(e) => format!("{UNREADABLE}{e}").into_bytes(),
        };
        parts.push((format!("ligh {name}"), bytes));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(raw_byte: u8) -> Light {
        let mut raw = vec![0u8; LIGHT_SIZE];
        raw[0x58] = raw_byte;
        // A reference's datum: not part of the state.
        raw[0x7c] = 0x55;
        Light {
            flags: 0,
            kind: effects::light::LightKind::Sphere,
            radius: 0.0,
            specular_radius: 0.0,
            near_width: 0.0,
            height_stretch: 0.0,
            field_of_view: 0.0,
            falloff_distance: 0.0,
            cutoff_distance: 0.0,
            interpolation: 0,
            specular_colour: [[0.0; 3]; 2],
            diffuse_colour: [[0.0; 3]; 2],
            brightness: [0.0; 2],
            duration: 0.0,
            duration_falloff: 0,
            bitmap: Rec(&[0xff; 8]).tag_ref(0),
            lens_flare: Rec(&[0xff; 8]).tag_ref(0),
            mgs2: Rec(&[0xff; 8]).tag_ref(0),
            shader: Rec(&[0xff; 8]).tag_ref(0),
            functions_c4: Vec::new(),
            functions_cc: Vec::new(),
            functions_d4: Vec::new(),
            raw,
        }
    }

    #[test]
    fn a_lights_record_comes_back_from_its_part_without_its_references() {
        let mut from = light(1);
        for (i, b) in from.raw.iter_mut().enumerate() {
            *b = i as u8 | 1;
        }
        from.functions_c4.push(vec![1, 2]);
        let back = light_record(&light_part(&from)).unwrap();
        for (i, (b, was)) in back.iter().zip(&from.raw).enumerate() {
            let held = LIGHT_VALUES.iter().any(|(a, z)| (*a..*z).contains(&i));
            assert_eq!(*b, if held { *was } else { 0 }, "+{i:#x}");
        }
        assert_eq!(light_record(&[0; 8]), None, "too short to be one");
        assert_eq!(light_record(format!("{UNREADABLE}{}", "why ".repeat(80)).as_bytes()), None);
    }

    #[test]
    fn a_lights_part_holds_its_values_and_not_its_references() {
        let a = light(1);
        let mut moved = a.clone();
        moved.raw[0x7c] = 0x66;
        moved.raw[0xc8] = 0x10;
        assert_eq!(light_part(&a), light_part(&moved), "a datum or block address moved");
        assert_ne!(light_part(&a), light_part(&light(2)), "a colour changed");
        let mut f = a.clone();
        f.functions_c4.push(vec![1, 2]);
        assert_ne!(light_part(&a), light_part(&f));
    }
}

/// The header word a map keeps its checksum in.
const HEADER_CHECKSUM: usize = 0x2d0;

/// The header range a map keeps its map name in (32 bytes, NUL padded).
const HEADER_NAME: std::ops::Range<usize> = 0x198..0x1b8;

/// The checksum a lightmap bundle names a map by: the native map's header
/// checksum, as the store kept the header (`<data_root>/tags/maps/<file>.header`),
/// whatever sandbox the image in hand was built for. A sandbox image is
/// rebuilt from the store and carries its own checksum, which is its
/// identity for a netgame's map match and a film's; a bundle is the level's
/// own lighting and takes the native one, so a bake under one sandbox and a
/// game under a mix take the same bundle. `map` is the name the map's
/// header holds. The store files a header by the name the game serves the
/// level as, which for a converted level is not that name
/// (`halo3_guardian.header` holds the map named `guardian`): when no file is
/// named `map`, the one header whose own name is `map` stands for it. Where
/// the store holds no header for `map`, or two files claim the name with
/// different checksums, it is `served`, the checksum of the image in hand.
/// The BSP's structure checksum is read as it is and a mix must not change
/// it (unverified). `h2 lighting lightmaps`, Studio's background bake and a
/// map's sharing take it here. Whatever draws a map takes
/// [`native_map_checksum`].
pub fn own_map_checksum(data_root: &Path, map: &str, served: u32) -> u32 {
    stored_map_checksum(data_root, map).unwrap_or(served)
}

/// [`own_map_checksum`], with a Play copy taken for the level it was made
/// from ([`stand_for`]): its edits are not saved, so no bake names its
/// checksum. The game's loader and Studio's level view take it here.
pub fn native_map_checksum(data_root: &Path, map: &str, served: u32) -> u32 {
    stored_map_checksum(data_root, map).or_else(|| stands_for(data_root, map, served)).unwrap_or(served)
}

/// The checksum of the native map `map` as the store has it, if it does.
fn stored_map_checksum(data_root: &Path, map: &str) -> Option<u32> {
    let dir = data_root.join("tags").join("maps");
    let word = |h: &[u8]| h.get(HEADER_CHECKSUM..HEADER_CHECKSUM + 4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
    if let Some(sum) = hostfs::read(dir.join(format!("{}.header", map.to_ascii_lowercase()))).ok().and_then(|h| word(&h)) {
        return Some(sum);
    }
    let mut found: Option<u32> = None;
    for entry in hostfs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "header") {
            continue;
        }
        let Ok(h) = hostfs::read(&path) else { continue };
        let Some(name) = h.get(HEADER_NAME) else { continue };
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        if !name[..end].eq_ignore_ascii_case(map.as_bytes()) {
            continue;
        }
        match (found, word(&h)) {
            (_, None) => {}
            (None, Some(sum)) => found = Some(sum),
            (Some(a), Some(b)) if a == b => {}
            // Two different maps claim the name: no guess.
            (Some(_), Some(_)) => return None,
        }
    }
    found
}

/// The directory under the data root that says which level each Play copy
/// was made from, beside the bundles the note is for.
const PLAY_COPIES: &str = "lightmaps/play-copies";

/// A Play copy that is lit as the level it was made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayCopy {
    /// The checksum in the copy's header.
    pub served: u32,
    /// The checksum the level's bundles name.
    pub of: u32,
    /// The name both headers hold.
    pub map: String,
    /// The copy's file.
    pub file: PathBuf,
}

impl PlayCopy {
    /// The note `path` holds; none for a file that is no note, or whose
    /// copy is gone.
    fn read(path: &Path) -> Option<Self> {
        let served = u32::from_str_radix(path.file_name()?.to_str()?, 16).ok()?;
        let text = hostfs::read_to_string(path).ok()?;
        let mut lines = text.splitn(3, '\n');
        let (map, of, file) = (lines.next()?, lines.next()?, lines.next()?);
        let of = u32::from_str_radix(of, 16).ok()?;
        let file = PathBuf::from(file);
        hostfs::metadata(&file).is_ok_and(|m| m.is_file()).then(|| Self { served, of, map: map.to_owned(), file })
    }
}

fn play_copy_note(data_root: &Path, served: u32) -> PathBuf {
    data_root.join(PLAY_COPIES).join(format!("{served:08x}"))
}

/// Notes that the map file `copy.file` is a Play copy of the level whose
/// bundles name `copy.of`, so [`native_map_checksum`] answers that for it.
/// The note holds while the file is there. One file has one note: an
/// earlier copy it held is forgotten, as are the copies that are gone.
pub fn stand_for(data_root: &Path, copy: &PlayCopy) -> std::io::Result<()> {
    let dir = data_root.join(PLAY_COPIES);
    let note = play_copy_note(data_root, copy.served);
    let file = copy.file.to_str().ok_or_else(|| std::io::Error::other("the copy's path is not text"))?;
    for entry in hostfs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path != note && PlayCopy::read(&path).is_none_or(|held| held.file == copy.file) {
            let _ = hostfs::remove_file(&path);
        }
    }
    hostfs::create_dir_all(&dir)?;
    hostfs::write(&note, format!("{}\n{:08x}\n{file}", copy.map, copy.of))
}

/// Forgets that a map of checksum `served` is a Play copy: it has a bake
/// of its own, or there is none to take.
pub fn stand_alone(data_root: &Path, served: u32) {
    let _ = hostfs::remove_file(play_copy_note(data_root, served));
}

/// The Play copies of the level `map` whose files are there.
pub fn play_copies(data_root: &Path, map: &str) -> Vec<PlayCopy> {
    let notes = hostfs::read_dir(data_root.join(PLAY_COPIES)).into_iter().flatten().flatten();
    notes.filter_map(|n| PlayCopy::read(&n.path())).filter(|c| c.map.eq_ignore_ascii_case(map)).collect()
}

fn stands_for(data_root: &Path, map: &str, served: u32) -> Option<u32> {
    let copy = PlayCopy::read(&play_copy_note(data_root, served))?;
    copy.map.eq_ignore_ascii_case(map).then_some(copy.of)
}

#[cfg(test)]
mod native_checksum_tests {
    use super::*;

    #[test]
    fn a_play_copy_is_lit_as_the_level_it_was_made_from_while_it_is_there() {
        let root = std::env::temp_dir().join(format!("h2-play-copy-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = |name: &str| {
            let file = root.join(name);
            std::fs::write(&file, b"a map").unwrap();
            file
        };
        let copy = PlayCopy { served: 0x11, of: 0xaa, map: "mistbox".into(), file: file("play.map") };
        assert_eq!(native_map_checksum(&root, "mistbox", 0x11), 0x11, "nothing is noted");
        stand_for(&root, &copy).unwrap();
        assert_eq!(native_map_checksum(&root, "MistBox", 0x11), 0xaa);
        // A saved map, another map of that checksum, and all that names a
        // bake go by their own.
        assert_eq!(native_map_checksum(&root, "mistbox", 0x12), 0x12);
        assert_eq!(native_map_checksum(&root, "other", 0x11), 0x11);
        assert_eq!(own_map_checksum(&root, "mistbox", 0x11), 0x11);
        assert_eq!(play_copies(&root, "mistbox"), std::slice::from_ref(&copy));
        assert!(play_copies(&root, "other").is_empty());

        // The next copy is written over the first; a second one is beside it.
        let next = PlayCopy { served: 0x13, ..copy.clone() };
        let beside = PlayCopy { served: 0x14, file: file("view.map"), ..copy };
        stand_for(&root, &next).unwrap();
        stand_for(&root, &beside).unwrap();
        assert_eq!([0x11, 0x13, 0x14].map(|c| native_map_checksum(&root, "mistbox", c)), [0x11, 0xaa, 0xaa]);
        stand_alone(&root, 0x14);
        assert_eq!(native_map_checksum(&root, "mistbox", 0x14), 0x14);
        std::fs::remove_file(root.join("play.map")).unwrap();
        assert_eq!(native_map_checksum(&root, "mistbox", 0x13), 0x13, "the copy is gone");
        assert!(play_copies(&root, "mistbox").is_empty());

        // The store's header of a native map goes before a note.
        stand_for(&root, &beside).unwrap();
        std::fs::create_dir_all(root.join("tags/maps")).unwrap();
        std::fs::write(root.join("tags/maps/mistbox.header"), header("mistbox", 0xbb)).unwrap();
        assert_eq!(native_map_checksum(&root, "mistbox", 0x14), 0xbb);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_native_header_names_the_map_whatever_image_is_served() {
        let root = std::env::temp_dir().join(format!("h2-native-checksum-{}", std::process::id()));
        let dir = root.join("tags").join("maps");
        std::fs::create_dir_all(&dir).unwrap();
        let mut header = vec![0u8; 0x800];
        header[0x2d0..0x2d4].copy_from_slice(&0xfeed_beef_u32.to_le_bytes());
        std::fs::write(dir.join("coagulation.header"), header).unwrap();
        // Native and a mix serve different checksums; both name the native one.
        assert_eq!(native_map_checksum(&root, "Coagulation", 0x1111), 0xfeed_beef);
        assert_eq!(native_map_checksum(&root, "coagulation", 0x2222), 0xfeed_beef);
        // No header kept: the image's own.
        assert_eq!(native_map_checksum(&root, "other", 0x3333), 0x3333);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn header(name: &str, checksum: u32) -> Vec<u8> {
        let mut h = vec![0u8; 0x800];
        h[0x198..0x198 + name.len()].copy_from_slice(name.as_bytes());
        h[0x2d0..0x2d4].copy_from_slice(&checksum.to_le_bytes());
        h
    }

    /// A converted level is filed as `halo3_guardian` and its header names the
    /// map `guardian`: the bundle names it by the stored checksum whichever
    /// sandbox's image is served, so a bake and a game under a mix agree.
    #[test]
    fn a_converted_level_is_found_by_the_name_its_header_holds() {
        let root = std::env::temp_dir().join(format!("h2-native-checksum-conv-{}", std::process::id()));
        let dir = root.join("tags").join("maps");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("halo3_guardian.header"), header("guardian", 0xabcd_0001)).unwrap();
        std::fs::write(dir.join("halo3_chill.header"), header("riverworld", 0xabcd_0002)).unwrap();
        std::fs::write(dir.join("ascension.header"), header("ascension", 0xabcd_0003)).unwrap();
        for served in [0x1111, 0x2222] {
            assert_eq!(native_map_checksum(&root, "guardian", served), 0xabcd_0001);
            assert_eq!(native_map_checksum(&root, "Riverworld", served), 0xabcd_0002);
            assert_eq!(native_map_checksum(&root, "ascension", served), 0xabcd_0003);
            assert_eq!(native_map_checksum(&root, "unknown", served), served);
        }
        // Two different maps under one name: the image's own, no guess.
        std::fs::write(dir.join("other_guardian.header"), header("guardian", 0xabcd_0009)).unwrap();
        assert_eq!(native_map_checksum(&root, "guardian", 0x5555), 0x5555);
        let _ = std::fs::remove_dir_all(&root);
    }
}
