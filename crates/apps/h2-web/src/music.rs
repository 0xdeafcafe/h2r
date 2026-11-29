//! Read one authored main-menu music permutation from the owner's map.
//! Raw offsets are relative to mainmenu.map, even when it lives inside an XISO.
use std::io::{Read, Seek};

use map::{Map, RawPointer, ResourceFile};
use tags::sound::{Gestalt, ResourceReader};

struct MenuRaw<'a, R> {
    map: &'a mut Map<R>,
    length: u64,
}

impl<R: Read + Seek> ResourceReader for MenuRaw<'_, R> {
    fn check(&self, p: RawPointer, size: u32) -> tags::Result<()> {
        if !matches!(p.file, ResourceFile::Local | ResourceFile::MainMenu) {
            return Err(tags::Error::MissingResource(p.file));
        }
        if u64::from(p.offset) + u64::from(size) > self.length {
            return Err(tags::Error::ResourceBounds {
                file: p.file,
                offset: p.offset,
                size,
                length: self.length,
            });
        }
        Ok(())
    }

    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        self.check(p, size)?;
        Ok(self.map.read_storage_range(p.offset.into(), size.into())?)
    }
}

pub fn encoded<R: Read + Seek>(
    reader: R,
    base: u64,
    length: u64,
    looping: bool,
    permutation: usize,
) -> Result<Vec<u8>, String> {
    let mut map = Map::from_region(reader, base, length).map_err(|e| e.to_string())?;
    let leaf = if looping { "loop" } else { "in" };
    let tag = format!(r"sound\ui\main_menu_music\menu_music\{leaf}");
    let id = map.tag(tag.as_str()).map_err(|e| format!("{tag}: {e}"))?.id;
    let header = tags::sound::read_header(&mut map, id).map_err(|e| e.to_string())?;
    let gestalt = Gestalt::read(&mut map).map_err(|e| e.to_string())?;
    let sound = gestalt.resolve(&header).map_err(|e| e.to_string())?;
    let clip = sound
        .ranges
        .first()
        .and_then(|r| r.permutations.get(permutation))
        .ok_or_else(|| format!("{tag} has no permutation {permutation}"))?;
    gestalt
        .read_encoded(
            clip,
            &mut MenuRaw {
                map: &mut map,
                length,
            },
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    #[ignore = "requires the owner's retail H2_DISC ISO"]
    fn retail_intro_and_four_loops() {
        let iso = std::env::var_os("H2_DISC").expect("set H2_DISC");
        let (base, length) =
            crate::report::iso_file(File::open(&iso).unwrap(), "/maps/mainmenu.map").unwrap();
        let lengths = [486465, 916737, 588057, 1221513, 2428665];
        for (i, expected) in lengths.into_iter().enumerate() {
            let data = encoded(
                File::open(&iso).unwrap(),
                base,
                length,
                i != 0,
                i.saturating_sub(1),
            )
            .unwrap();
            assert_eq!(data.len(), expected);
            assert!(data.starts_with(&[0x30, 0x26, 0xb2, 0x75]), "ASF header");
        }
        assert!(encoded(File::open(&iso).unwrap(), base, length, true, 4).is_err());
    }
}
