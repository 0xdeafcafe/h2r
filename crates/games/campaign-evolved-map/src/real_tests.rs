//! Tests on the owner's install. Skipped without `CAMPAIGN_EVOLVED_PAKS` naming the
//! game's `Content/Paks` folder. No game data is copied: these only read.

use super::*;

fn paks() -> Option<std::path::PathBuf> {
    std::env::var_os("CAMPAIGN_EVOLVED_PAKS").map(std::path::PathBuf::from)
}

fn open(paks: &std::path::Path, name: &str) -> Container {
    Container::open(&paks.join(format!("{name}.utoc"))).unwrap()
}

#[test]
fn global_container_parses_and_reads() {
    let Some(paks) = paks() else { return };
    let mut c = open(&paks, "global");
    assert_eq!(c.id(), None, "the global container has no id");
    assert_eq!(c.toc.chunks.len(), 1);
    assert_eq!(c.toc.chunks[0].kind, ChunkKind::LoaderGlobal);
    assert_eq!(c.toc.blocks.len(), 56);
    assert_eq!(c.packages().len(), 0, "the global container is not indexed");
    // Its one chunk is stored; its blocks sum to its length.
    let bytes = c.read_chunk(0).unwrap();
    assert_eq!(bytes.len(), 3_606_429);
}

#[test]
fn pakchunk1_is_a_container_header_stub() {
    let Some(paks) = paks() else { return };
    let mut c = open(&paks, "pakchunk1-Windows");
    assert_eq!(c.toc.chunks.len(), 1);
    assert_eq!(c.toc.chunks[0].kind, ChunkKind::ContainerHeader);
    let bytes = c.read_chunk(0).unwrap();
    assert_eq!(&bytes[0..4], b"nCoI", "the container header chunk starts with the file magic");
    assert_eq!(bytes.len(), 48);
}

#[test]
fn pakchunk340_lists_and_reads_every_chunk() {
    let Some(paks) = paks() else { return };
    let mut c = open(&paks, "pakchunk340-Windows");
    assert_eq!(c.toc.chunks.len(), 3);
    assert_eq!(c.toc.blocks.len(), 3);
    assert_eq!(
        c.mount_point(),
        "../../../Meteorite/Content/Levels/Halo1/Solo/C40/Cinematic/"
    );
    let names: Vec<&str> = c.packages().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "m08_TB-cin01_intro/LS_m08_TB-cin01_intro-audio.uasset",
            "m08_TB-cin02_outro/LS_m08_TB-cin02_outro_AUDIO.uasset",
        ]
    );
    for i in 0..c.toc.chunks.len() {
        let bytes = c.read_chunk(i).unwrap();
        assert_eq!(bytes.len() as u64, c.toc.chunks[i].length);
    }
    // The container header chunk of a level container is the nCoI blob.
    let header = c.read_chunk(0).unwrap();
    assert_eq!(&header[0..4], b"nCoI");
}

#[test]
fn pakchunk115_reads_every_chunk() {
    let Some(paks) = paks() else { return };
    let mut c = open(&paks, "pakchunk115-Windows");
    assert_eq!(c.toc.chunks.len(), 767);
    assert_eq!(c.toc.blocks.len(), 21_216);
    // 750 files over 766 data chunks: every file points at its own chunk.
    assert_eq!(c.packages().len(), 750);
    for i in 0..c.toc.chunks.len() {
        let bytes = c.read_chunk(i).unwrap();
        assert_eq!(
            bytes.len() as u64,
            c.toc.chunks[i].length,
            "chunk {i} of pakchunk115"
        );
    }
}

#[test]
fn shared_pool_lists_every_file() {
    let Some(paks) = paks() else { return };
    let c = open(&paks, "pakchunk0-Windows");
    // The shared pool mounts at the engine root and lists everything the
    // game shares across levels.
    assert_eq!(c.mount_point(), "../../../");
    assert_eq!(c.toc.chunks.len(), 122_800);
    assert_eq!(c.toc.blocks.len(), 1_099_338);
    assert_eq!(c.packages().len(), 114_330);
}

#[test]
fn e10_scenario_package_parses() {
    let Some(paks) = paks() else { return };
    let mut c = open(&paks, "pakchunk510-Windows");
    let bytes = c
        .read_package("Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/E10-scenario.uasset")
        .unwrap();
    let package = ZenPackage::read(&bytes).unwrap();
    assert_eq!(package.exports.len(), 1);
    assert_eq!(package.exports[0].name, "E10-scenario");
    assert!(package.imports.len() > 200, "the scenario references the tag library");
    assert!(package.names.iter().any(|n| n.contains("/Game/Tags/")));
    let payload = package.export_payload(&bytes, 0).unwrap();
    assert_eq!(payload.len() as u64, package.exports[0].serial_size);
    assert!(!payload.is_empty());
}

#[test]
fn the_picker_discovers_the_install_as_one_source() {
    let Some(paks) = paks() else { return };
    let mut registry = level_sources::Registry::new();
    crate::finder::register(&mut registry);
    let facts = level_sources::Facts::gather(&paks);
    let found = registry.find(&facts);
    assert_eq!(found.len(), 1, "one evolved source for the Paks folder");
    let found = &found[0];
    assert_eq!(found.game, crate::finder::GAME);
    assert_eq!(found.slug, crate::finder::SLUG);
    assert_eq!(found.path, paks);
    let campaign: Vec<&str> = found
        .levels
        .iter()
        .filter(|l| l.mode == level_sources::Mode::Campaign)
        .map(|l| l.stem.as_str())
        .collect();
    assert_eq!(campaign.len(), 13, "the thirteen level containers: {campaign:?}");
    assert!(campaign.contains(&"pakchunk510-windows"));
}

#[test]
fn level_pak_files_are_empty_stubs() {
    let Some(paks) = paks() else { return };
    let pak = Pak::open(&paks.join("pakchunk340-Windows.pak")).unwrap();
    assert_eq!(pak.mount_point(), "/");
    assert_eq!(pak.entries().len(), 0);
}

#[test]
fn audio_pak_lists_entries() {
    let Some(paks) = paks() else { return };
    let pak = Pak::open(&paks.join("pakchunk1-Windows.pak")).unwrap();
    assert!(!pak.entries().is_empty());
    assert!(pak.entries().iter().any(|e| e.name.ends_with(".wem")));
}
