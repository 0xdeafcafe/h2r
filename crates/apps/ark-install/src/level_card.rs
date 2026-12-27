//! What a loose Halo 2 map says of itself: its name, its description and its
//! picture, as the game's menu shows them. A map that came after the disc is
//! in no list of the disc's main menu; its own scenario has the entry
//! (`tags::ui_levels::own_level`). Read from the file as it is, with nothing
//! of it converted.
//!
//! | Map | Its picture is |
//! |---|---|
//! | Xbox | in the map itself, a linear `ARGB8888` image |
//! | Halo 2 Vista | in the map or a shared one beside it, one zlib stream |

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use map::{FourCC, Map, ResourceFile, TagId};
use tags::rgba_bitmap::{HEADER_LEN, IMAGE_LEN, Template, rgba_from_argb8888_tight};
use tags::ui_levels;
use tags::vista_mcc_bitmap::unpack_vista;
use vista_mcc_map::{VISTA, VistaMccHeader, VistaMccKind};

/// More would not be a menu picture.
const MOST: u32 = 16 << 20;
/// A bitmap's images: how many, then where.
const IMAGES: usize = 0x44;

/// A level as its game's menu shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// English.
    pub name: String,
    pub description: String,
    pub picture: Option<Picture>,
}

/// RGBA, the top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The card of the Halo 2 map file at `path`; none when it is no such map,
/// or has no name in it.
pub fn of_file(path: &Path) -> Option<Card> {
    let mut head = vec![0; VISTA.size];
    File::open(path).ok()?.read_exact(&mut head).ok()?;
    match VistaMccHeader::read(&head) {
        Ok(header) if header.kind == VistaMccKind::Vista => vista(path, header),
        _ => xbox(path),
    }
}

fn card(level: ui_levels::OwnLevel, picture: impl FnOnce(TagId) -> Option<Picture>) -> Card {
    Card { name: level.name, description: level.description, picture: level.picture.and_then(|id| picture(TagId(id))) }
}

fn sized([width, height]: [u16; 2], rgba: Vec<u8>) -> Picture {
    Picture { width: width.into(), height: height.into(), rgba }
}

fn xbox(path: &Path) -> Option<Card> {
    let mut map = Map::open(path).ok()?;
    let level = ui_levels::read_own(&mut map).ok()??;
    Some(card(level, |id| {
        let image = Template::read(&mut map, id).ok()?;
        Some(sized(image.size().into(), image.rgba(&mut map).ok()?))
    }))
}

/// A Halo 2 Vista map of which only what is asked for is read: a folder of
/// them is some gigabytes.
struct Vista {
    file: File,
    header: VistaMccHeader,
}

impl Vista {
    fn range(&mut self, at: u64, size: u32) -> Option<Vec<u8>> {
        range(&mut self.file, at, size)
    }

    /// `size` bytes of its tags' memory at `address`.
    fn memory(&mut self, address: u32, size: u32) -> Option<Vec<u8>> {
        let at = address.checked_sub(self.header.mask)?;
        if u64::from(at) + u64::from(size) > u64::from(self.header.meta_size) {
            return None;
        }
        self.range(u64::from(self.header.meta_offset) + u64::from(at), size)
    }

    /// The root of the tag `id` when it is of `group` and in this map.
    fn tag(&mut self, id: TagId, group: &[u8; 4]) -> Option<Vec<u8>> {
        let index = self.memory(self.header.mask, 0x20)?;
        let slot = self.header.mask.checked_add(word(&index, 8)?)?.checked_add(u32::try_from(id.index()).ok()? * 16)?;
        let entry = self.memory(slot, 16)?;
        let ours = word(&entry, 0)? == FourCC(*group).as_u32() && word(&entry, 4)? == id.0;
        let (at, size) = (word(&entry, 8)?, word(&entry, 12)?);
        if !ours || at == 0 { None } else { self.memory(at, size) }
    }

    /// The first image of the bitmap `id`, whose pixels can be in a shared
    /// map in `dir`.
    fn picture(&mut self, dir: &Path, id: TagId) -> Option<Picture> {
        let root = self.tag(id, b"bitm")?;
        if word(&root, IMAGES)? == 0 {
            return None;
        }
        let image = self.memory(word(&root, IMAGES + 4)?, IMAGE_LEN as u32)?;
        let image = Template { header: root.get(..HEADER_LEN)?.to_vec(), image };
        let (at, size) = image.argb8888_lod()?;
        let stem = match at.file {
            ResourceFile::Local => None,
            ResourceFile::MainMenu => Some("mainmenu"),
            ResourceFile::Shared => Some("shared"),
            ResourceFile::SinglePlayerShared => Some("single_player_shared"),
        };
        let stored = match stem {
            None => self.range(at.offset.into(), size)?,
            Some(stem) => range(&mut File::open(level_sources::map_file(dir, stem)?).ok()?, at.offset.into(), size)?,
        };
        let (width, height) = image.size();
        Some(sized([width, height], rgba_from_argb8888_tight(width, height, &unpack_vista(&stored).ok()?).ok()?))
    }
}

fn vista(path: &Path, header: VistaMccHeader) -> Option<Card> {
    let mut map = Vista { file: File::open(path).ok()?, header };
    let index = map.memory(map.header.mask, 0x20)?;
    let scnr = map.tag(TagId(word(&index, 0xc)?), b"scnr")?;
    let level = ui_levels::own_level(&scnr, &mut |at, size| map.memory(at, size)).ok()??;
    Some(card(level, |id| map.picture(path.parent()?, id)))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk::<4>()?))
}

fn range(file: &mut File, at: u64, size: u32) -> Option<Vec<u8>> {
    if size > MOST {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use map::CacheType;
    use map::build::{Block, TagPayload, TagSet};
    use tags::ui_levels::{LEVEL_DATA_MP, LEVEL_DATA_SIZE, MP_DESC, MP_LEVEL_SIZE, MP_NAME, SCNR_LEVELS};

    use super::*;

    fn wide(block: &mut Block, at: usize, words: &str) {
        for (n, unit) in words.encode_utf16().enumerate() {
            block.bytes[at + n * 2..][..2].copy_from_slice(&unit.to_le_bytes());
        }
    }

    /// An Xbox map whose scenario has the name `name`, and no picture.
    fn named(name: &str) -> Vec<u8> {
        let mut set = TagSet::new(CacheType::Multiplayer, "yard", "invented\\yard");
        for group in [b"matg", b"scnr"] {
            set.add_group(FourCC(*group), None, None);
        }
        let mut own = Block::zeroed(MP_LEVEL_SIZE);
        own.put_u32(0, 7);
        own.put_u32(8, u32::MAX);
        wide(&mut own, MP_NAME, name);
        wide(&mut own, MP_DESC, "Invented.");
        let mut data = Block::zeroed(LEVEL_DATA_SIZE);
        data.block(LEVEL_DATA_MP as u32, 1, own);
        let mut scnr = Block::zeroed(0x3e0);
        scnr.block(SCNR_LEVELS as u32, 1, data);
        set.globals = set.add_tag(FourCC(*b"matg"), "globals", TagPayload::Built(Block::zeroed(0x284))).unwrap();
        set.scenario = set.add_tag(FourCC(*b"scnr"), "invented\\yard", TagPayload::Built(scnr)).unwrap();
        set.build().unwrap().0
    }

    #[test]
    fn a_map_that_came_after_the_disc_names_itself() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("yard_sweeper.map");
        std::fs::write(&file, named("The Yard")).unwrap();
        let want = Card { name: "The Yard".into(), description: "Invented.".into(), picture: None };
        assert_eq!(of_file(&file), Some(want));
        std::fs::write(&file, named("")).unwrap();
        assert_eq!(of_file(&file), None, "no name in it");
        std::fs::write(&file, b"daeh").unwrap();
        assert_eq!(of_file(&file), None, "no map");
        assert_eq!(of_file(&dir.path().join("gone.map")), None);
    }

    /// A Vista map whose scenario has the name "Uplands" and a picture of
    /// two by one, with its pixels `at` in the file that word names.
    fn vista_named(at: u32, stored: u32) -> Vec<u8> {
        const MASK: u32 = 0x0140_0000;
        let put = |bytes: &mut [u8], at: usize, word: u32| bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
        let [scnr, data, own, bitm, image] = [0x40_usize, 0x420, 0x440, 0x1100, 0x1150];
        let mut meta = vec![0u8; 0x1200];
        put(&mut meta, 8, 0x20);
        put(&mut meta, 0xc, 0xe174_0000);
        for (slot, (group, at, size)) in [(b"scnr", scnr, 0x3e0), (b"bitm", bitm, 0x50)].into_iter().enumerate() {
            let words = [FourCC(*group).as_u32(), 0xe174_0000 + slot as u32, MASK + at as u32, size];
            words.into_iter().enumerate().for_each(|(n, word)| put(&mut meta, 0x20 + slot * 16 + n * 4, word));
        }
        for (at, count, to) in [(scnr + SCNR_LEVELS, 1, data), (data + LEVEL_DATA_MP, 1, own), (bitm + IMAGES, 1, image)] {
            put(&mut meta, at, count);
            put(&mut meta, at + 4, MASK + to as u32);
        }
        put(&mut meta, own, 7);
        put(&mut meta, own + 8, 0xe174_0001);
        // What a Vista map has after a name is not zeros.
        meta[own + MP_NAME..own + MP_NAME + 64].fill(0xfd);
        for (n, unit) in "Uplands\0".encode_utf16().enumerate() {
            meta[own + MP_NAME + n * 2..][..2].copy_from_slice(&unit.to_le_bytes());
        }
        put(&mut meta, image + 4, 2 | 1 << 16);
        put(&mut meta, image + 0xc, 11);
        put(&mut meta, image + 0x1c, at);
        put(&mut meta, image + 0x34, stored);
        let mut file = vec![0u8; VISTA.size];
        file[..4].copy_from_slice(b"daeh");
        file[VISTA.size - 4..].copy_from_slice(b"toof");
        let build = vista_mcc_map::VISTA_BUILDS[1];
        file[VISTA.build..VISTA.build + build.len()].copy_from_slice(build.as_bytes());
        for (at, word) in [(4, 8), (VISTA.meta_offset, VISTA.size as u32), (VISTA.meta_size, meta.len() as u32), (VISTA.mask, MASK)] {
            put(&mut file, at, word);
        }
        file.extend(meta);
        file
    }

    #[test]
    fn a_vista_map_has_its_picture_in_the_menus_map_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("needle.map");
        let pixels = tags::vista_mcc_bitmap::pack_vista(&[1, 2, 3, 255, 4, 5, 6, 255]);
        std::fs::write(&file, vista_named(1 << 30 | 0x10, pixels.len() as u32)).unwrap();
        let card = of_file(&file).unwrap();
        assert_eq!((card.name.as_str(), card.picture), ("Uplands", None), "with no menu map it still has its name");
        std::fs::write(dir.path().join("MainMenu.map"), [vec![0; 0x10], pixels].concat()).unwrap();
        let picture = of_file(&file).unwrap().picture.unwrap();
        assert_eq!((picture.width, picture.height, picture.rgba), (2, 1, vec![3, 2, 1, 255, 6, 5, 4, 255]));
    }

    /// Every level of a folder of Halo 2 Vista maps has a name of its own
    /// and a picture, with nothing converted.
    #[test]
    #[ignore = "needs H2_VISTA_MAPS, a folder of Halo 2 Vista maps"]
    fn the_vista_maps_name_and_picture_themselves() {
        let dir = std::env::var_os("H2_VISTA_MAPS").expect("H2_VISTA_MAPS: a folder of Halo 2 Vista maps");
        for (stem, name) in [("needle", "Uplift"), ("street_sweeper", "District")] {
            let file = level_sources::map_file(Path::new(&dir), stem).unwrap();
            let card = of_file(&file).unwrap();
            assert_eq!(card.name, name);
            let picture = card.picture.unwrap();
            assert_eq!((picture.width, picture.height, picture.rgba.len()), (440, 414, 440 * 414 * 4));
        }
    }
}
