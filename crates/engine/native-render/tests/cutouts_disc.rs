//! The structure's cut-out materials on the retail disc (`H2_DISC`; run
//! with `cargo xtask test -p native-render --disc -E 'test(cutouts_disc)'`):
//! Coagulation's cedar boughs' layer-3 pass alpha-tests their base map,
//! whose alpha has holes, so the debug views' fixed pass draws them as
//! leaves (`cutouts::world_layer3_cutouts`).
#![cfg(feature = "gpu")]

use std::io::{BufReader, Cursor};

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn cutouts_disc_coagulations_cedar_boughs_layer3_has_holes() {
    let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let entries = iso.entries().unwrap();
    let read = |iso: &mut xiso::Xiso<_>, name: &str| {
        let e = entries.iter().find(|e| e.path.rsplit(['/', '\\']).next() == Some(name)).unwrap_or_else(|| panic!("{name} on the disc"));
        iso.read(e).unwrap()
    };
    let shared: std::sync::Arc<[u8]> = read(&mut iso, "shared.map").into();
    let mainmenu: std::sync::Arc<[u8]> = read(&mut iso, "mainmenu.map").into();
    let local: std::sync::Arc<[u8]> = read(&mut iso, "coagulation.map").into();
    let mut m = map::Map::from_reader(Cursor::new(local.to_vec())).unwrap();
    let mut files = assets::ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Shared, shared);
    files.set_bytes(map::ResourceFile::MainMenu, mainmenu);
    files.set_bytes(map::ResourceFile::Local, local);
    let mut lib = tags_material::ShaderLibrary::read(&mut m).unwrap();
    let mut decoder = native_render::stage_images::StageDecoder::new([None, None, None, None]);
    let mut images = native_render::stage_images::StageImages::new();
    let boughs: Vec<_> = m
        .tags()
        .iter()
        .filter(|t| t.group.0 == *b"shad" && t.name.as_deref().is_some_and(|n| n.contains("redcedarbough")))
        .map(|t| (t.id, t.name.clone().unwrap()))
        .collect();
    assert!(!boughs.is_empty(), "the cedar bough shader is in the map");
    for (id, name) in boughs {
        let cut = native_render::cutouts::pass_cutout_in(&mut m, &mut files, &mut lib, &mut decoder, &mut images, id, native_render::cutouts::CutoutPass::Layer3)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .unwrap_or_else(|| panic!("{name} alpha-tests"));
        let fails = cut.map.alpha.iter().filter(|&&a| !cut.compare.passes(a, cut.reference)).count();
        eprintln!(
            "{name}: {}x{} {:?} ref {} transform {:?} address {:?}: {fails} of {} texels fail",
            cut.map.width, cut.map.height, cut.compare, cut.reference, cut.map.transform, cut.map.address, cut.map.alpha.len()
        );
        assert!(fails > 0, "{name}: some texels fail the test (the leaves' holes)");
        // About three texels in five are the holes between the needles
        // (alpha near 0); an inverted test would keep those and drop the
        // needles.
        assert!(fails > cut.map.alpha.len() / 2, "{name}: the holes fail ({fails} of {})", cut.map.alpha.len());
        // Not an empty mask: the needles pass, and the raw alpha is kept
        // (a step test is a comparison on it), so the sampler filters the
        // real alpha: a texel at each end of the alpha range decides
        // opposite ways, and a filtered 191 sits with the opaque side.
        assert!(fails < cut.map.alpha.len(), "{name}: some texels pass (the needles)");
        assert_ne!(cut.compare.passes(0, cut.reference), cut.compare.passes(255, cut.reference), "{name}: alpha 0 and 255 decide opposite ways");
        assert_eq!(cut.compare.passes(191, cut.reference), cut.compare.passes(255, cut.reference), "{name}: a filtered 191 decides as the opaque texel");
    }
}
