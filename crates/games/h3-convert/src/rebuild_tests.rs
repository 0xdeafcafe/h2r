//! Invented bundles in a temporary data root only.
use super::*;
use content_hash::Sha256;
use level_packs::lightmap_bundle::{Manifest, ShLevel, ShPage, f16_pack};

/// A data root of this test's own, removed at the end.
struct Root(std::path::PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let p = std::env::temp_dir().join(format!("h3-rebuild-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Root(p)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A one-page Halo 3 bundle of `tier` for BSP `bsp` of `map`.
fn bundle(map: &str, bsp: u16, tier: &str, seed: &[u8]) -> Bundle {
    let texel = [[0.5f32, 0.5, 0.5, 0.0], [0.0; 4], [0.1, 0.1, 0.1, 0.0], [0.0; 4]].map(|v| v.map(f16_pack));
    let level = ShLevel { sh: std::array::from_fn(|k| vec![texel[k]; 16]) };
    let mut manifest = Manifest::new(map, 7, 0x1234_5678, bsp, Sha256::of(seed), tier, 1, Vec::new());
    manifest.basis = Basis::Halo3;
    Bundle {
        manifest,
        pages: Vec::new(),
        sh_pages: vec![ShPage { index: 0, width: 4, height: 4, mips: vec![level] }],
        streams: Vec::new(),
    }
}

fn put(root: &Root, dir_map: &str, b: &Bundle) -> std::path::PathBuf {
    let path = lm::path_for(&root.0, dir_map, b.manifest.bsp, &b.manifest.state_hash);
    b.write(&path).unwrap();
    path
}

/// A level is current when every BSP directory of its stem holds an import
/// that reads; none, our bake alone, and a file of an older layout are not.
#[test]
fn an_import_is_current_only_when_each_bsp_holds_a_readable_import() {
    let root = Root::new("state");
    assert_eq!(import_state(&root.0, "guardian"), ImportState::Missing, "no lightmaps folder");

    put(&root, "guardian", &bundle("guardian", 0, lm::IMPORT_TIER, b"a"));
    assert_eq!(import_state(&root.0, "guardian"), ImportState::Current);
    put(&root, "guardian", &bundle("guardian", 1, "standard", b"ours"));
    assert_eq!(import_state(&root.0, "guardian"), ImportState::Missing, "BSP 1 holds our bake only");
    put(&root, "guardian", &bundle("guardian", 1, lm::IMPORT_TIER, b"b"));
    assert_eq!(import_state(&root.0, "guardian"), ImportState::Current);

    // Another map's folders, with a stem that merely starts the same, and our
    // bake of the served map, are not this level's.
    put(&root, "guardian2", &bundle("guardian2", 0, "standard", b"c"));
    put(&root, "halo3_guardian", &bundle("halo3_guardian", 2, "standard", b"d"));
    assert_eq!(import_state(&root.0, "guardian"), ImportState::Current);
    assert_eq!(import_state(&root.0, "guardian2"), ImportState::Missing);

    // A bundle of an older layout beside a readable one: re-imported (the
    // import's own cleanup removes it).
    let old = put(&root, "guardian", &bundle("guardian", 0, lm::IMPORT_TIER, b"old"));
    // The version is inside the zstd frame: patch the bare bytes (a bare file reads too).
    let mut bytes = level_packs::frame::unpack(std::fs::read(&old).unwrap()).unwrap();
    bytes[4..8].copy_from_slice(&3u32.to_le_bytes());
    std::fs::write(&old, bytes).unwrap();
    assert!(matches!(Bundle::read_manifest(&old), Err(BundleError::Outdated { found: 3 })));
    assert_eq!(import_state(&root.0, "guardian"), ImportState::Missing);
}

/// A level served as `halo3_<stem>` is looked up by its stem; a name of
/// another game is not Halo 3's to refresh.
#[test]
fn the_source_names_levels_as_served_and_reads_their_import() {
    let root = Root::new("source");
    assert!(Halo3Import.maps(&root.0).is_empty(), "no level is installed");
    assert_eq!(Halo3Import.state(&root.0, "halo3_guardian"), ImportState::Missing);
    put(&root, "guardian", &bundle("guardian", 0, lm::IMPORT_TIER, b"a"));
    assert_eq!(Halo3Import.state(&root.0, "halo3_guardian"), ImportState::Current);
    assert_eq!(Halo3Import.state(&root.0, "halo1_a30"), ImportState::Current, "not Halo 3's level");
    assert_eq!(Halo3Import.state(&root.0, "zanzibar"), ImportState::Current, "a Halo 2 map has no import");
}

/// The command imports one level's lightmaps and nothing else.
#[test]
fn the_import_command_is_lightmaps_only_for_the_bare_stem() {
    let args = Halo3Import.import_args("halo3_guardian", Path::new("h2.iso"), Path::new("/data"));
    let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(args, ["import", "halo3", "--map", "guardian", "--lightmaps-only", "--data", "/data", "--disc", "h2.iso"]);
}

/// Registering twice leaves one source, which the rebuild's registry hands back.
#[test]
fn register_adds_the_source_once() {
    register();
    register();
    let n = level_light::auto_rebake::import_sources().iter().filter(|s| s.name() == "halo3").count();
    assert_eq!(n, 1);
}
