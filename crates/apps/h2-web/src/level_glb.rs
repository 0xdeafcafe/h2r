//! The browser's GLB download uses the same BSP reader and writer as Studio.

use std::io::{Read, Seek, SeekFrom};

use content::disc_mark;
use scenario_edit::MapSource;
use scenario_edit::geometry::RawFiles;
use scenario_edit::scene::resource_files;
use serde::Serialize;
use structure_import::level::{self, ExportOptions};

#[derive(Serialize)]
pub(crate) struct Exported {
    pub bsp: String,
    pub notes: Vec<String>,
}

pub(crate) fn export(source: &MapSource, from_disc: bool) -> Result<(Exported, Vec<u8>), String> {
    let (mut reader, start, len) = source.reader_region().map_err(|why| why.to_string())?;
    reader
        .seek(SeekFrom::Start(start))
        .map_err(|why| why.to_string())?;
    if disc_mark::read_holds(reader.take(len)).map_err(|why| why.to_string())? {
        let name = source
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("The map")
            .to_owned();
        return Err(disc_mark::Refused {
            name,
            way: disc_mark::Way::Export,
        }
        .to_string());
    }

    let mut map = source.open().map_err(|why| why.to_string())?;
    let mut raw = RawFiles::open(source).map_err(|why| why.to_string())?;
    let mut files = resource_files(source);
    let structure = level::export(&mut map, &mut raw, &mut files, 0, &ExportOptions::default())
        .map_err(|why| why.to_string())?;
    let glb = structure_import::glb::write(&structure.scene).map_err(|why| why.to_string())?;
    let bytes = if from_disc {
        disc_mark::seal_glb(&glb).ok_or("The mesh cannot be marked as built from your disc")?
    } else {
        glb
    };
    Ok((
        Exported {
            bsp: structure.bsp,
            notes: structure.notes,
        },
        bytes,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::fixture;

    #[test]
    fn the_saved_walls_round_trip_through_glb_and_keep_their_origin_mark() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("yard.map");
        let fixture = fixture::fixture_with_textured_bsp();
        std::fs::write(&path, &fixture).unwrap();
        let source = MapSource::file(&path);
        let (_, authored) = export(&source, false).unwrap();
        let (_, retail) = export(&source, true).unwrap();
        assert!(!disc_mark::holds(&authored));
        assert!(disc_mark::holds(&retail));
        let scene = |glb: &[u8]| structure_import::gltf::read(glb, None).unwrap();
        assert!(scene(&authored).triangles() > 0);
        assert_eq!(scene(&retail), scene(&authored));

        // A map already carrying the mark is refused before its BSP is read.
        std::fs::write(&path, [&fixture[..], &disc_mark::MARK[..]].concat()).unwrap();
        assert!(
            export(&source, false)
                .err()
                .unwrap()
                .contains("can't be exported")
        );
    }
}
