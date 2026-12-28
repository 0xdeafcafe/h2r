use super::*;
use content::{map_list::PREVIEW_LEN, patch_lvl};
use content_hash::Sha256;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("h2-new-maps-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A disc with the given maps and level list.
#[derive(Default)]
pub struct FakeDisc {
    maps: Vec<&'static str>,
    slots: Vec<Vec<u8>>,
    base_files: HashMap<String, vfs::HostFile>,
    preview: Option<Vec<u8>>,
    /// Panic on any read: for the retail-unchanged checks.
    untouchable: bool,
    previews_asked: usize,
}
impl Disc for FakeDisc {
    fn has_map(&mut self, name: &str) -> Result<bool> {
        assert!(!self.untouchable, "the disc was read");
        Ok(self.maps.iter().any(|m| m.eq_ignore_ascii_case(name)))
    }
    fn map_file(&mut self, name: &str) -> Result<Option<vfs::HostFile>> {
        Ok(self.base_files.get(&name.to_ascii_lowercase()).cloned())
    }
    fn slots(&mut self) -> Result<Vec<Vec<u8>>> {
        assert!(!self.untouchable, "the disc was read");
        Ok(self.slots.clone())
    }
    fn preview(&mut self, _: &[u8]) -> Result<Vec<u8>> {
        self.previews_asked += 1;
        self.preview.clone().context("no preview")
    }
}

fn slot(id: u32, map: &str, flags: u8, teams: [u8; 16], sort: u32) -> Vec<u8> {
    let mut s = vec![0u8; map_list::SLOT_LEN];
    s[..4].copy_from_slice(&id.to_le_bytes());
    let path = format!("scenarios\\multi\\{map}\\{map}");
    s[0xb4c..0xb4c + path.len()].copy_from_slice(path.as_bytes());
    s[0xc4c..0xc50].copy_from_slice(&sort.to_le_bytes());
    s[0xc50] = flags;
    s[0xc54..0xc64].copy_from_slice(&teams);
    s
}

pub fn disc() -> FakeDisc {
    let mut empty = slot(u32::MAX, "", 0, [0; 16], 0);
    empty[..4].fill(0xff);
    FakeDisc {
        maps: vec!["mainmenu", "alpha", "bravo"],
        slots: vec![
            slot(1, "alpha", 0x3, [2; 16], 10),
            slot(2, "bravo", 0, [4; 16], 5),
            empty.clone(),
            empty.clone(),
            empty.clone(),
            empty,
        ],
        preview: Some(vec![0x42; PREVIEW_LEN]),
        ..Default::default()
    }
}

/// Writes a derived package `dir` for map `map` whose map file is `body`.
pub fn package(data: &Path, dir: &str, map: &str, body: &[u8], extra: &str) {
    let d = data.join("maps").join(dir);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("{map}.map")), body).unwrap();
    let toml = format!(
        "[package]\nformat = 1\nname = \"Name of {map}\"\ndescription = \"About {map}\"\n{extra}\n[base]\nmap = \"{map}\"\nderived = true\n\n[[patch]]\nfile = \"{map}.map\"\nsha256 = \"{}\"\n",
        Sha256::of(body)
    );
    std::fs::write(d.join("manifest.toml"), toml).unwrap();
}

fn content_root(data: &Path) -> PathBuf {
    vfs::Config::new(data, HALO2_TITLE)
        .title_data_dir()
        .join(vfs::CONTENT_DIR)
}

fn device_path(offer: u64, map: &str) -> String {
    format!("{}\\{}", vfs::DATA_DEVICE, content_path(offer, map))
}

fn mounted(data: &Path, report: &Report) -> vfs::Vfs {
    let cfg = vfs::Config::new(data, HALO2_TITLE);
    cfg.content_maps.replace(report.mounts.clone());
    vfs::Vfs::with_storage(cfg).unwrap()
}

fn read(vfs: &mut vfs::Vfs, path: &str) -> Vec<u8> {
    let handle = vfs.open(path, vfs::OpenOptions::default()).unwrap().handle;
    let len = vfs.query_information(handle).unwrap().metadata.end_of_file;
    let mut bytes = vec![0; len as usize];
    assert_eq!(
        vfs.read(handle, vfs::Offset::Absolute(0), &mut bytes)
            .unwrap(),
        bytes.len()
    );
    vfs.close(handle).unwrap();
    bytes
}

fn served(data: &Path, report: &Report, offer: u64, map: &str) -> Vec<u8> {
    read(&mut mounted(data, report), &device_path(offer, map))
}

fn dirs(data: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(content_root(data))
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

pub fn body(seed: u8) -> Vec<u8> {
    (0..0x1000u32)
        .map(|i| (i as u8).wrapping_mul(seed) ^ 0x5a)
        .collect()
}

#[test]
fn installs_a_new_map_as_a_content_package() {
    let t = Temp::new("install");
    let data = &t.0;
    package(
        data,
        "coldsnap-1",
        "coldsnap",
        &body(3),
        "[list]\nbase = \"alpha\"\nname.ja = \"J\"",
    );
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 1, "{r:?}");
    let (name, offer, id) = r.installed[0].clone();
    assert_eq!(name, "coldsnap");
    assert!((map_list::LIST_ID_FIRST..=map_list::LIST_ID_LAST).contains(&id));
    assert_eq!(offer, vfs::offer_id(HALO2_TITLE, 0x8000_0000 | id));
    assert_eq!(dirs(data), [vfs::content_dir_name(offer)]);
    let dir = vfs::Config::new(data, HALO2_TITLE).content_dir(offer);

    // The map, through the resolver: here the layer's own bytes.
    let path = device_path(offer, "coldsnap");
    let mut vfs = mounted(data, &r);
    assert!(vfs.resolves_on_use(&path), "a speculative worker must leave the package alone");
    assert_eq!(read(&mut vfs, &path), body(3));
    assert!(!vfs.resolves_on_use(&path), "the loaded map can be opened by the worker");
    #[cfg(unix)]
    {
        use std::io::{Read, Seek, SeekFrom};
        let (mut first, len) = vfs.detached_map_reader(&path).unwrap();
        let mut second = first.clone();
        drop(vfs);
        let expected = body(3);
        assert_eq!(len, expected.len() as u64);
        second.seek(SeekFrom::End(-4)).unwrap();
        let mut tail = Vec::new();
        second.read_to_end(&mut tail).unwrap();
        assert_eq!(tail, expected[expected.len()-4..]);
        let mut whole = Vec::new();
        first.read_to_end(&mut whole).unwrap();
        assert_eq!(whole, expected);
    }
    // patch.lvl passes 1.0's check and names the map beside it.
    let lvl = std::fs::read(dir.join("patch.lvl")).unwrap();
    patch_lvl::validate_v2(&lvl).unwrap();
    assert_eq!(patch_lvl::map_name(&lvl).unwrap(), "coldsnap");
    assert_eq!(patch_lvl::v2_map_id(&lvl), id);
    let e = Entry::from_v2(&lvl).unwrap();
    assert_eq!((e.flags, e.teams), (0x3, [2; 16]), "from the base's entry");
    assert_eq!(e.names[0], "Name of coldsnap");
    assert_eq!(e.names[1], "J");
    assert_eq!(e.descriptions[4], "About coldsnap");
    assert_eq!(
        e.preview,
        vec![0x42; PREVIEW_LEN],
        "no image: the base's preview"
    );
    assert_eq!(d.previews_asked, 1);

    // ContentMeta.xbx: signed as XAPI checks it, with the offer ID.
    let meta = std::fs::read(dir.join("ContentMeta.xbx")).unwrap();
    assert_eq!(
        meta[..20],
        kernel::content::signature(&meta, HALO2_TITLE).unwrap()
    );
    assert_eq!(meta[0x20] & 1, 1, "installed flag");
    assert_eq!(
        u64::from_le_bytes(meta[0x28..0x30].try_into().unwrap()),
        offer
    );
    let at = |o: usize| u32::from_le_bytes(meta[o..o + 4].try_into().unwrap()) as usize;
    let names = &meta[at(0x34)..at(0x34) + at(0x38)];
    assert_eq!(meta[0x3c..0x50], sha1(names));
    let text = String::from_utf16(
        &names
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert!(
        text.starts_with("\u{feff}[Default]\r\nName=Name of coldsnap\r\n"),
        "{text}"
    );
    assert!(text.contains("[JA]\r\nName=J\r\n"));
    let table = &meta[at(0x50)..at(0x50) + at(0x54)];
    assert_eq!(meta[0x58..0x6c], sha1(table));
    assert_eq!(at(0x50) + at(0x54), meta.len());
    // A changed header byte fails the check.
    let mut bad = meta.clone();
    bad[0x30] ^= 1;
    assert_ne!(
        bad[..20],
        kernel::content::signature(&bad, HALO2_TITLE).unwrap()
    );

    // The VFS serves it where the game enumerates content.
    let marker: Marker =
        toml::from_str(&std::fs::read_to_string(dir.join(MARKER)).unwrap()).unwrap();
    assert_eq!(marker.source, "coldsnap-1");
    assert!(r.names().unwrap().contains("coldsnap"));
}

#[test]
fn refreshes_on_a_new_map_id_and_removes_what_is_gone() {
    let t = Temp::new("refresh");
    let data = &t.0;
    package(data, "coldsnap", "coldsnap", &body(3), "");
    let mut d = disc();
    let first = install(data, &mut d).unwrap();
    let offer = first.installed[0].1;
    // Again: nothing to write.
    let again = install(data, &mut d).unwrap();
    assert_eq!(again.installed, first.installed);
    assert!(again.removed.is_empty());
    // A display change rewrites patch.lvl, not the map.
    let manifest = data.join("maps/coldsnap/manifest.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("Name of coldsnap", "Coldsnap 2")).unwrap();
    install(data, &mut d).unwrap();
    let dir = vfs::Config::new(data, HALO2_TITLE).content_dir(offer);
    assert_eq!(
        Entry::from_v2(&std::fs::read(dir.join("patch.lvl")).unwrap())
            .unwrap()
            .names[0],
        "Coldsnap 2"
    );

    // New map bytes: a new MapId, so a new list id and offer; the old
    // directory goes.
    package(data, "coldsnap", "coldsnap", &body(7), "");
    let changed = install(data, &mut d).unwrap();
    let new_offer = changed.installed[0].1;
    assert_ne!(new_offer, offer);
    assert_eq!(
        changed.removed,
        [vfs::Config::new(data, HALO2_TITLE).content_dir(offer)]
    );
    assert_eq!(dirs(data), [vfs::content_dir_name(new_offer)]);
    assert_eq!(served(data, &changed, new_offer, "coldsnap"), body(7));

    // Other content is never touched: the Map Pack's and any other offer.
    let pack = content_root(data).join("4d53006400000101");
    let other = content_root(data).join("4d53006400000002");
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    // The source package is gone: its directory is removed.
    std::fs::remove_dir_all(data.join("maps/coldsnap")).unwrap();
    let gone = install(data, &mut d).unwrap();
    assert!(gone.installed.is_empty());
    assert_eq!(gone.removed.len(), 1);
    assert_eq!(dirs(data), ["4d53006400000002", "4d53006400000101"]);
}

/// The browser's game lists the maps Forge built for its lobby, by their
/// Forge layer, and no other package.
#[test]
fn the_browser_game_lists_the_maps_its_worker_built() {
    let t = Temp::new("browser-forge");
    package(&t.0, "drift", "drift", &body(4), "");
    let hash = Sha256::of(b"a document");
    let mut m = content::Manifest::retail("alpha", Sha256::of(b"alpha"));
    m.package.format = content::manifest::FORGE_FORMAT;
    m.result = Some(content::manifest::ResultInfo { geometry: Some(hash) });
    m.forge.push(content::manifest::ForgeLayer {
        document: hash,
        document_file: "document.h2forge".into(),
        file: "materialised.map".into(),
        sha256: hash,
        game: None,
        build: content::FORGE_BUILD,
    });
    let d = t.0.join("maps/forge-1");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("document.h2forge"), b"a document").unwrap();
    std::fs::write(d.join("materialised.map"), b"a map").unwrap();
    std::fs::write(d.join("manifest.toml"), m.to_toml()).unwrap();
    // A built-in Firefight kit, and a map of someone's own with its mode.
    for folder in ["firefight-alpha", "my-waves"] {
        let mut kit = content::Manifest::retail("alpha", Sha256::of(b"alpha"));
        kit.package.mode = Some(content::manifest::MODE_FIREFIGHT.into());
        kit.patches.push(content::manifest::Layer { file: "kit.ppf".into(), sha256: hash });
        let d = t.0.join("maps").join(folder);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("kit.ppf"), b"a patch").unwrap();
        std::fs::write(d.join("manifest.toml"), kit.to_toml()).unwrap();
    }
    let names = |browser| -> Vec<String> {
        listed_library(&t.0.join("maps"), browser).packages().iter().map(|p| p.dir_name().to_owned()).collect()
    };
    assert_eq!(names(true), ["firefight-alpha", "forge-1"]);
    assert_eq!(names(false), ["drift", "firefight-alpha", "forge-1", "my-waves"]);
}

/// A package of map variants alone is its base's own map: no offer, and its
/// variants go to the map variant store.
#[test]
fn a_package_of_map_variants_is_no_map_of_the_list() {
    let t = Temp::new("variants");
    let d = t.0.join("maps/castle");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("castle.h2mapvariant"), b"{").unwrap();
    let mut m = content::Manifest::retail("alpha", Sha256::of(b"alpha"));
    m.package.name = "Castle".into();
    m.packs.push(content::manifest::Layer {
        file: "castle.h2mapvariant".into(),
        sha256: Sha256::of(b"{"),
    });
    std::fs::write(d.join("manifest.toml"), m.to_toml()).unwrap();
    let r = install(&t.0, &mut disc()).unwrap();
    assert!(r.installed.is_empty() && r.skipped.is_empty() && r.mounts.is_empty());
    assert_eq!((r.variants.len(), r.variants.store.refused.len()), (0, 1));
    assert_eq!(r.variants.store.refused[0].sentence, "castle is not a map variant.");
}

/// The maps folder holds a good package, one with a broken manifest and an
/// `active.toml`: the desktop's game lists them, and the browser's lists what
/// it does with no maps folder, reading neither the disc nor a package.
#[test]
fn the_browser_game_lists_the_same_maps_whatever_the_maps_folder_holds() {
    let t = Temp::new("browser");
    let data = &t.0;
    let browser = || {
        let mut disc = FakeDisc { untouchable: true, ..Default::default() };
        install_for(data, &mut disc, true).unwrap()
    };
    let before = browser();
    package(data, "coldsnap-1", "coldsnap", &body(3), "");
    package(data, "drift", "drift", &body(4), "");
    std::fs::create_dir_all(data.join("maps/broken")).unwrap();
    std::fs::write(data.join("maps/broken/manifest.toml"), "not toml").unwrap();
    std::fs::write(data.join("maps/active.toml"), "coldsnap = \"coldsnap-1\"\n").unwrap();
    let after = browser();
    assert_eq!(format!("{before:?}"), format!("{after:?}"));
    assert!(after.line().is_none() && after.notices.is_empty() && after.mounts.is_empty());
    assert_eq!(dirs(data), [""; 0], "no offers written");

    let native = install_for(data, &mut disc(), false).unwrap();
    let names: Vec<_> = native.installed.iter().map(|(map, ..)| map.as_str()).collect();
    assert_eq!(names, ["coldsnap", "drift"]);
    assert_eq!(native.mounts.len(), 2);
    assert_eq!(native.notices.len(), 1, "{:?}", native.notices);
    assert!(native.notices[0].contains("broken"), "{:?}", native.notices);
}

#[test]
fn retail_is_unchanged_without_new_maps() {
    let t = Temp::new("retail");
    let data = &t.0;
    let mut untouchable = FakeDisc {
        untouchable: true,
        ..Default::default()
    };
    // No maps folder at all.
    let r = install(data, &mut untouchable).unwrap();
    assert!(r.line().is_none());
    assert!(!data.join("disk").exists(), "nothing created");
    // A package whose base map is missing produces no offer.
    let d = data.join("maps/alpha-mod");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("manifest.toml"),
        format!(
            "[package]\nformat = 1\nname = \"m\"\n[base]\nmap = \"alpha\"\nsha256 = \"{}\"\n",
            Sha256::of(b"x")
        ),
    )
    .unwrap();
    let r = install(data, &mut disc()).unwrap();
    assert!(r.installed.is_empty());
    assert_eq!(r.skipped.len(), 1);
    assert!(!data.join("disk").exists());
}

#[test]
fn ids_avoid_retail_ids_and_each_other() {
    let t = Temp::new("ids");
    let data = &t.0;
    for (i, n) in ["one", "two", "three", "four"].iter().enumerate() {
        package(data, n, n, &body(i as u8 + 1), "");
    }
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    let ids: BTreeSet<u32> = r.installed.iter().map(|x| x.2).collect();
    assert_eq!(ids.len(), 4);
    assert!(!ids.contains(&1) && !ids.contains(&2));
    let offers: BTreeSet<u64> = r.installed.iter().map(|x| x.1).collect();
    assert_eq!(offers.len(), 4);
    assert_eq!(dirs(data).len(), 4);
}

/// A kit staged beside its base is opened under an alias (`m-<id>-<hash>`);
/// the bots look its nav data up under the base map's name, and only for a
/// Firefight kit.
#[test]
fn a_firefight_kit_alias_names_its_base_map_for_the_bots() {
    let t = Temp::new("kit-base");
    let data = &t.0;
    // Two packages of one base map are each served under an alias.
    package(data, "one", "coldsnap", &body(1), "");
    package(data, "two", "coldsnap", &body(2), "");
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.mounts.len(), 2, "{r:?}");
    let mut mounts = r.mounts.clone();
    mounts[0].1.package.manifest.package.mode = Some(content::manifest::MODE_FIREFIGHT.into());
    let kit = mounts[0].1.alias.clone().expect("a kit beside its base is aliased");
    let plain = mounts[1].1.alias.clone().expect("so is the other package");
    assert!(kit.starts_with("m-") && kit != "coldsnap");
    let maps = vfs::ContentMaps::default();
    maps.replace(mounts);
    assert_eq!(kit_base_in(&maps, &kit).as_deref(), Some("coldsnap"));
    assert_eq!(kit_base_in(&maps, &plain), None, "a plain package keeps its own name");
    assert_eq!(kit_base_in(&maps, "lockout"), None, "a map no package serves keeps its name");
}

#[test]
fn images_defaults_and_the_map_pack_template() {
    let t = Temp::new("image");
    let data = &t.0;
    // An installed Map Pack package gives the header's shape.
    let pack = content_root(data).join("4d53006400000101");
    std::fs::create_dir_all(&pack).unwrap();
    let mut tpl = vec![0u8; 0x100];
    tpl[0x14..0x18].copy_from_slice(b"XCSF");
    tpl[0x1c] = 7;
    tpl[0x30] = 9;
    tpl[0x70] = 0x33;
    std::fs::write(pack.join("ContentMeta.xbx"), &tpl).unwrap();
    // A package with an image and no base; one with neither.
    package(data, "pic", "pic", &body(2), "image = \"shot.png\"");
    let png = {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().unwrap();
        w.write_image_data(&[10, 20, 30].repeat(4)).unwrap();
        drop(w);
        out
    };
    std::fs::write(data.join("maps/pic/shot.png"), &png).unwrap();
    package(
        data,
        "plain",
        "plain",
        &body(4),
        "[list]\nbase = \"nowhere\"\nsort = 77",
    );
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 2, "{r:?}");
    assert_eq!(
        d.previews_asked, 1,
        "an image, or no base found: retail's frame, once"
    );
    assert!(r.notices.iter().any(|n| n.contains("nowhere")));
    for (name, offer, _) in &r.installed {
        let dir = vfs::Config::new(data, HALO2_TITLE).content_dir(*offer);
        let e = Entry::from_v2(&std::fs::read(dir.join("patch.lvl")).unwrap()).unwrap();
        let meta = std::fs::read(dir.join("ContentMeta.xbx")).unwrap();
        assert_eq!(
            (meta[0x1c], meta[0x30], meta[0x70]),
            (7, 9, 0x33),
            "the template's words"
        );
        assert_eq!(
            meta[..20],
            kernel::content::signature(&meta, HALO2_TITLE).unwrap()
        );
        assert_eq!(
            (e.flags, e.teams),
            (0, [4; 16]),
            "no base: the list's first retail entry"
        );
        if name == "pic" {
            assert!(!dir.join("shot.png").exists());
            assert_eq!(&e.preview[(9 * 220 + 9) * 4..][..4], [30, 20, 10, 0xbf]);
            // The border is retail's (the disc's preview), as a retail
            // row's picture: Select Map showed ours with none.
            for (x, y) in [(0, 0), (219, 0), (0, 206), (100, 206), (219, 100)] {
                assert_eq!(
                    &e.preview[(y * 220 + x) * 4..][..4],
                    [0x42, 0x42, 0x42, 0xff],
                    "{x},{y}"
                );
            }
            assert_eq!(e.sort, map_list::DEFAULT_SORT);
        } else {
            assert_eq!(e.sort, 77);
            let mut card = map_list::generated_card(
                &content::Library::open(data.join("maps"))
                    .packages()
                    .iter()
                    .find(|p| p.dir_name() == "plain")
                    .unwrap()
                    .id,
            );
            map_list::with_frame(&mut card, &[0x42; PREVIEW_LEN]);
            assert_eq!(e.preview, card, "a generated card in retail's frame");
        }
    }
    // The Map Pack's package is left alone.
    assert_eq!(std::fs::read(pack.join("ContentMeta.xbx")).unwrap(), tpl);
}

#[test]
fn a_bad_package_is_skipped_not_fatal() {
    let t = Temp::new("bad");
    let data = &t.0;
    package(data, "good", "good", &body(2), "");
    package(data, "bad", "bad", &body(3), "");
    std::fs::write(data.join("maps/bad/bad.map"), b"changed after hashing").unwrap();
    package(data, "long", &"x".repeat(39), &body(4), "");
    let r = install(data, &mut disc()).unwrap();
    assert_eq!(r.installed.len(), 2);
    assert_eq!(r.skipped.len(), 1, "{r:?}");
    assert!(r.skipped.iter().any(|s| s.contains("FATX")));
    let bad = r.installed.iter().find(|(map, ..)| map == "bad").unwrap();
    let mut vfs = mounted(data, &r);
    assert_eq!(
        vfs.open(&device_path(bad.1, "bad"), vfs::OpenOptions::default())
            .unwrap_err(),
        vfs::Error::FileCorrupt
    );
}

/// The user's disc: a record for a derived map with a real retail base,
/// checked against that base's own entry. Reads the disc, writes nothing
/// to it. `H2_DISC=disc/halo2.iso cargo test -p boot --lib real_disc -- --ignored --nocapture`
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn real_disc_base_entry_and_record() {
    let path = std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    let mut d = IsoDisc::new(&path);
    assert!(d.has_map("lockout").unwrap());
    assert!(!d.has_map("coldsnap").unwrap());
    let slots = d.slots().unwrap();
    let bases: Vec<BaseEntry> = slots
        .iter()
        .filter_map(|s| BaseEntry::from_slot(s))
        .collect();
    eprintln!("{} slots, {} used", slots.len(), bases.len());
    for b in &bases {
        eprintln!(
            "  {:>12} id {:#x} sort {} flags {:#x} teams {:02x?}",
            b.map, b.map_id, b.sort, b.flags, b.teams
        );
        assert!(
            b.map_id < map_list::LIST_ID_FIRST,
            "retail ids stay below the new range"
        );
    }
    let (lockout, slot) = bases
        .iter()
        .zip(slots.iter().filter(|s| BaseEntry::from_slot(s).is_some()))
        .find(|(b, _)| b.map == "lockout")
        .expect("lockout has an entry");
    // Language order: Japanese (index 1) is not ASCII on the retail entry.
    // Language order: the names are in nine languages, Chinese (index 7)
    // in Han characters on the retail entry.
    let units = |i: usize| -> Vec<u16> {
        slot[0xc + i * 64..0xc + i * 64 + 64]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect()
    };
    assert!(units(0).iter().all(|&u| u < 0x80), "names[0] is English");
    assert!(
        units(7).iter().any(|&u| (0x4e00..0xa000).contains(&u)),
        "names[7] is Chinese"
    );
    // The base's picture decodes to a preview.
    let px = d.preview(slot).unwrap();
    assert_eq!(px.len(), PREVIEW_LEN);
    let mut m = content::Manifest::retail("coldsnap", Sha256([1; 32]));
    m.base.sha256 = None;
    m.base.derived = true;
    m.patches = vec![content::manifest::Layer {
        file: "coldsnap.map".into(),
        sha256: Sha256([2; 32]),
    }];
    m.list = Some(content::manifest::ListInfo {
        base: Some("lockout".into()),
        ..Default::default()
    });
    let ids = map_list::list_ids(
        &[m.map_id()],
        &bases.iter().map(|b| b.map_id).collect::<Vec<_>>(),
    );
    let e = Entry::for_manifest(&m, ids[0], Some(lockout), px);
    let r = e.to_v2().unwrap();
    patch_lvl::validate_v2(&r).unwrap();
    // The record's fields sit where 1.0 copies them from into a slot:
    // flags and team counts equal to the base slot's own bytes.
    assert_eq!(r[0xc58], slot[0xc50]);
    assert_eq!(r[0xc5c..0xc6c], slot[0xc54..0xc64]);
    assert_eq!(Entry::from_v2(&r).unwrap().teams, lockout.teams);
    assert!(!bases.iter().any(|b| b.map_id == ids[0]));
    // The Map Pack's records, if its ISO is beside the disc, have the alpha
    // shape our previews get.
    let pack = path.with_file_name("mappack.iso");
    if let Ok(f) = File::open(&pack) {
        let mut iso = xiso::Xiso::open(BufReader::new(f)).unwrap();
        let mut checked = 0;
        for e in iso.entries().unwrap() {
            if !e.path.to_ascii_lowercase().ends_with("patch_v3.lvl") {
                continue;
            }
            let v3 = iso.read(&e).unwrap();
            for rec in patch_lvl::v3_records(&v3).unwrap() {
                let v2 = patch_lvl::v2_from_v3(rec).unwrap();
                let e = Entry::from_v2(&v2).unwrap();
                for (i, p) in e.preview.as_chunks::<4>().0.iter().enumerate() {
                    assert_eq!(p[3], map_list::preview_alpha(i % 220, i / 220));
                }
                let cjk = |t: &str| {
                    t.chars()
                        .filter(|c| {
                            ('\u{3040}'..'\u{a000}').contains(c)
                                || ('\u{ac00}'..'\u{d7b0}').contains(c)
                        })
                        .count()
                };
                eprintln!(
                    "  map pack {} sort {} flags {:#x} cjk per language {:?}",
                    patch_lvl::map_name(&v2).unwrap(),
                    e.sort,
                    e.flags,
                    e.names.iter().map(|n| cjk(n)).collect::<Vec<_>>()
                );
                assert!(e.map_id < map_list::LIST_ID_FIRST);
                checked += 1;
            }
        }
        eprintln!("{checked} map pack records have the preview alpha shape");
    }
}

/// Writes the store's entry of level `stem` (docs/games/h1/asset-store.md,
/// "The level entry").
pub fn store_level(data: &Path, stem: &str, kind: &str, scenario: &str) {
    store_level_from(data, stem, kind, "disc", scenario);
}

/// [`store_level`] imported from `source` (`disc`, `pc`, `ce`).
pub fn store_level_from(data: &Path, stem: &str, kind: &str, source: &str, scenario: &str) {
    store_level_in(data, "halo1", stem, kind, source, scenario);
}

/// [`store_level_from`] in `game`'s store folder (`halo1`, `halo3`).
pub fn store_level_in(data: &Path, game: &str, stem: &str, kind: &str, source: &str, scenario: &str) {
    let d = content::store::tags_root(data).join(game).join("levels");
    std::fs::create_dir_all(&d).unwrap();
    let mut entry = toml::Table::new();
    for (k, v) in [
        ("stem", stem.to_owned()),
        ("kind", kind.to_owned()),
        ("source", source.to_owned()),
        ("sandbox", game.into()),
        ("scenario", format!("scnr:{scenario}")),
    ] {
        entry.insert(k.into(), v.into());
    }
    std::fs::write(d.join(format!("{stem}.toml")), entry.to_string()).unwrap();
}

#[test]
fn installed_map_pack_offers_open_their_exported_scenarios() {
    let t = Temp::new("pack-levels");
    let data = &t.0;
    let cfg = vfs::Config::new(data, HALO2_TITLE);
    let manifests = content::store::tags_root(data).join("maps");
    std::fs::create_dir_all(&manifests).unwrap();
    let turf = 0x4d53_0064_0000_0102;
    for (offer, file) in [
        (turf, "Turf.map"),
        (turf + 1, "warlock.map"),
        (0x4d53_0064_000a_0001, "gemini.map"),
    ] {
        let dir = cfg.content_dir(offer);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), b"installed").unwrap();
    }
    for stem in ["turf", "gemini", "backwash"] {
        std::fs::write(manifests.join(format!("{stem}.txt")), b"manifest").unwrap();
    }
    let r = install(
        data,
        &mut FakeDisc {
            untouchable: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(r.levels, [(content_path(turf, "turf"), "turf".to_owned())]);
    assert!(r.installed.is_empty() && r.mounts.is_empty());
    assert_eq!(
        std::fs::read(cfg.content_dir(turf).join("Turf.map")).unwrap(),
        b"installed"
    );
}

#[test]
fn a_store_multiplayer_level_is_one_map_in_the_list() {
    let t = Temp::new("store-level");
    let data = &t.0;
    store_level(data, "bloodgulch", "multiplayer", r"levels\test\bloodgulch\bloodgulch");
    store_level(data, "a10", "campaign", r"levels\a10\a10");
    let r = install(data, &mut disc()).unwrap();
    assert_eq!(r.installed.len(), 1, "{r:?}");
    let (map, offer, _) = &r.installed[0];
    assert_eq!(map, "halo1_bloodgulch", "named by its game and stem");
    let path = content_path(*offer, "halo1_bloodgulch");
    assert_eq!(r.levels, [(path.clone(), "halo1/bloodgulch".to_owned())]);
    assert!(r.mounts.is_empty(), "the level backend serves it, not a package");
    // The path names the placeholder the install wrote.
    let host = data.join("disk").join("Partition1").join(path.replace('\\', "/"));
    assert!(host.is_file(), "{}", host.display());
    // Again: the same offer, nothing removed.
    let again = install(data, &mut disc()).unwrap();
    assert_eq!(again.installed[0].1, *offer);
    assert!(again.removed.is_empty());
}

/// A store level from Halo PC is official (Halo: CE); one from a community
/// Custom Edition map is marked community and listed under Custom Maps.
#[test]
fn a_community_store_level_is_a_custom_map_and_a_halo_pc_one_halo_ce() {
    use crate::map_select::Category;
    let t = Temp::new("community-level");
    let data = &t.0;
    store_level_from(data, "dangercanyon", "multiplayer", "pc", r"levels\test\dangercanyon\dangercanyon");
    store_level_from(data, "yoyorast_island_v2", "multiplayer", "ce", r"levels\yoyo\yoyorast_v2");
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 2, "{:?}", r.skipped);
    for (path, stem) in &r.levels {
        crate::sandbox::level_paths().register(path, stem);
    }
    let cfg = vfs::Config::new(data, HALO2_TITLE);
    let offer = |map: &str| r.installed.iter().find(|(m, ..)| m == map).unwrap().1;
    assert!(is_community(&cfg.content_dir(offer("halo1_yoyorast_island_v2"))));
    assert!(!is_community(&cfg.content_dir(offer("halo1_dangercanyon"))));
    let cat = crate::map_select::read(&d.slots, &content_root(data));
    let names = |c: Category| cat.maps(c).iter().map(|m| m.short_name()).collect::<Vec<_>>();
    assert_eq!(names(Category::Halo1), ["halo1_dangercanyon"]);
    assert_eq!(names(Category::Custom), ["halo1_yoyorast_island_v2"]);
    assert!(names(Category::Mods).is_empty());
}

/// A store level whose stem is a Halo 2 map's, or another game's, has the
/// name of its game, so each is listed beside the others; a removed one goes.
#[test]
fn store_levels_of_the_same_stem_are_listed_beside_the_disc_map_each_under_its_game() {
    let t = Temp::new("store-clash");
    let data = &t.0;
    store_level(data, "alpha", "multiplayer", r"levels\test\alpha\alpha");
    store_level_in(data, "halo3", "alpha", "multiplayer", "disc", r"levels\multi\alpha\alpha");
    store_level(data, "gulch", "multiplayer", r"levels\test\gulch\gulch");
    assert!(disc().has_map("alpha").unwrap(), "the disc has an alpha");
    let r = install(data, &mut disc()).unwrap();
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    let mut maps: Vec<&str> = r.installed.iter().map(|(m, ..)| m.as_str()).collect();
    maps.sort_unstable();
    assert_eq!(maps, ["halo1_alpha", "halo1_gulch", "halo3_alpha"]);
    let mut levels: Vec<&str> = r.levels.iter().map(|(_, q)| q.as_str()).collect();
    levels.sort_unstable();
    assert_eq!(levels, ["halo1/alpha", "halo1/gulch", "halo3/alpha"], "each path serves its own game's level");
    let levels = content::store::tags_root(data).join("halo1").join("levels");
    std::fs::remove_file(levels.join("gulch.toml")).unwrap();
    let r = install(data, &mut disc()).unwrap();
    assert_eq!(r.installed.len(), 2, "{r:?}");
    assert_eq!(r.removed.len(), 1);
}

/// An imported Halo 3 level shows its own name, description and picture,
/// its own teams per game type, and is in Halo 3's category.
#[test]
fn a_halo3_store_level_is_listed_with_its_own_data_under_halo_3() {
    use crate::map_select::Category;
    let t = Temp::new("halo3-level");
    let data = &t.0;
    store_level_in(data, "halo3", "zanzibar", "multiplayer", "disc", r"levels\multi\zanzibar\zanzibar");
    let entry = content::store::tags_root(data).join("halo3").join("levels").join("zanzibar.toml");
    let mut text = std::fs::read_to_string(&entry).unwrap();
    text += "\n[info]\nteams = [0, 2, 8, 8, 8, 8, 8, 0, 8, 2, 0, 0, 0, 0, 0, 0]\n\
             [info.names]\nen = \"Last Resort\"\nde = \"Letzte Zuflucht\"\n\
             [info.descriptions]\nen = \"Remote industrial sites like this one are often home to Spartan training. 4-12 players.\"\n";
    std::fs::write(&entry, text).unwrap();
    // Its picture, where the import puts it.
    let level_dir = content::store::tags_root(data).join("halo3").join("levels").join("zanzibar");
    std::fs::create_dir_all(&level_dir).unwrap();
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&[200u8; 16]).unwrap();
    }
    std::fs::write(level_dir.join("preview.png"), &out).unwrap();
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 1, "{:?}", r.skipped);
    let (map, offer, _) = &r.installed[0];
    assert_eq!(map, "halo3_zanzibar");
    assert_eq!(r.levels[0].1, "halo3/zanzibar");
    let cfg = vfs::Config::new(data, HALO2_TITLE);
    let lvl = std::fs::read(cfg.content_dir(*offer).join(LVL)).unwrap();
    let e = Entry::from_v2(&lvl[..patch_lvl::V2_LEN]).unwrap();
    assert_eq!(e.names[0], "Last Resort");
    assert_eq!(e.names[2], "Letzte Zuflucht", "a language it has");
    assert_eq!(e.names[1], "Last Resort", "a language it lacks takes English");
    assert!(e.descriptions[0].ends_with("4-12 players."), "{}", e.descriptions[0]);
    assert_eq!(e.teams, [0, 2, 8, 8, 8, 8, 8, 0, 8, 2, 0, 0, 0, 0, 0, 0], "from the level, not the list's first slot");
    assert_eq!(e.flags, 0);
    for (path, stem) in &r.levels {
        crate::sandbox::level_paths().register(path, stem);
    }
    let cat = crate::map_select::read(&d.slots, &content_root(data));
    let listed = |c: Category| cat.maps(c).iter().map(|m| (m.name.clone(), m.short_name())).collect::<Vec<_>>();
    assert_eq!(listed(Category::Halo3), [("Last Resort".to_owned(), "halo3_zanzibar".to_owned())]);
    assert!(listed(Category::Halo1).is_empty() && listed(Category::Mods).is_empty());
    assert_eq!(Category::Halo3.label(), "Halo 3");
}

/// The picture the level's map carries (a bitmap tag of the store) is the
/// list's picture, over a `preview.png` beside the entry.
#[test]
fn a_store_levels_map_picture_is_its_list_picture_over_preview_files() {
    let t = Temp::new("map-picture");
    let data = &t.0;
    let root = content::store::tags_root(data);
    {
        use level_store::{key::Game, picture};
        use tags::repo::{Body, LooseTag, Node, Origin, RawRes, TagRepo, Tree};

        // The picture is the bitmap's first raw resource, in BGRA order.
        let pixels = [30u8, 20, 10, 255].repeat(picture::TEXTURE * picture::TEXTURE);
        let mut repo = TagRepo::create(&root).unwrap();
        repo.put_raw(&pixels).unwrap();
        let tree = Tree {
            format: Game::Halo3.format(),
            nodes: vec![Node { bytes: vec![0; 4], count: 1, size: 4, align: 4, fields: vec![] }],
            raws: vec![RawRes {
                origin: Origin::Local,
                len: pixels.len() as u32,
                hash: tags::repo::sha256(&pixels),
            }],
            ..Tree::default()
        };
        repo.put(&LooseTag { key: picture::key(Game::Halo3, "zanzibar"), body: Body::Tree(tree) }).unwrap();
    }
    store_level_in(data, "halo3", "zanzibar", "multiplayer", "disc", r"levels\multi\zanzibar\zanzibar");
    let level_dir = root.join("halo3").join("levels").join("zanzibar");
    std::fs::create_dir_all(&level_dir).unwrap();
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, 2, 2);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&[200u8; 16]).unwrap();
    }
    std::fs::write(level_dir.join("preview.png"), &out).unwrap();
    let r = install(data, &mut disc()).unwrap();
    assert_eq!(r.installed.len(), 1, "{:?}", r.skipped);
    let cfg = vfs::Config::new(data, HALO2_TITLE);
    let lvl = std::fs::read(cfg.content_dir(r.installed[0].1).join(LVL)).unwrap();
    let e = Entry::from_v2(&lvl[..patch_lvl::V2_LEN]).unwrap();
    assert_eq!(&e.preview[(9 * 220 + 9) * 4..][..4], [30, 20, 10, 0xbf], "the map's picture, not the 2x2 file");
}

fn retail_package(data: &Path, dir: &str, name: &str, map: &str, base: &[u8], value: u8) -> MapId {
    let dir = data.join("maps").join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let patch = [b"PATCH\0\x08\0\0\x01".as_slice(), &[value], b"EOF"].concat();
    std::fs::write(dir.join("a.ips"), &patch).unwrap();
    let mut manifest = content::Manifest::retail(map, Sha256::of(base));
    manifest.package.name = name.into();
    manifest.patches.push(content::manifest::Layer {
        file: "a.ips".into(),
        sha256: Sha256::of(&patch),
    });
    std::fs::write(dir.join("manifest.toml"), manifest.to_toml()).unwrap();
    manifest.map_id()
}

#[test]
fn legacy_choices_migrate_to_independent_disc_and_map_pack_mods() {
    use crate::map_select::{self, Category};

    let t = Temp::new("legacy");
    let data = &t.0;
    let mut base = vec![0; 0x801];
    base[..4].copy_from_slice(b"daeh");
    base[0x198..0x19d].copy_from_slice(b"level");
    let iso = {
        // The source disc fixture fits one sector.
        let mut disc_bytes = base.clone();
        disc_bytes.truncate(0x800);
        crate::map_override::tests::iso_at(data, &disc_bytes)
    };
    let disc_base = &base[..0x800];
    let pack_offer = vfs::offer_id(HALO2_TITLE, 0x101);
    let pack_dir = vfs::Config::new(data, HALO2_TITLE).content_dir(pack_offer);
    std::fs::create_dir_all(&pack_dir).unwrap();
    std::fs::write(pack_dir.join("turf.map"), &base).unwrap();
    let pack = Entry {
        scenario: "scenarios\\multi\\turf\\turf".into(),
        map_id: 0x3e8,
        names: std::array::from_fn(|_| "Turf".into()),
        descriptions: Default::default(),
        sort: 100,
        flags: 3,
        teams: [2; 16],
        preview: vec![0x56; PREVIEW_LEN],
    };
    let pack_record = pack.to_v2().unwrap();
    std::fs::write(pack_dir.join("patch.lvl"), &pack_record).unwrap();

    let snow = retail_package(data, "a-snow", "Level Snow", "level", disc_base, 9);
    let rockets = retail_package(data, "b-rockets", "Level Rockets", "level", disc_base, 7);
    let turf = retail_package(data, "c-turf", "Turf Night", "turf", &base, 5);
    let active = data.join("maps/active.toml");
    let legacy = "level = \"a-snow\"\nturf = false\n";
    std::fs::write(&active, legacy).unwrap();

    let mut d = disc();
    d.slots[0] = slot(1, "level", 3, [4; 16], 10);
    let retail = &mut d.slots[0];
    let utf16 = "Level"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    retail[0xc..0xc + utf16.len()].copy_from_slice(&utf16);
    d.base_files.insert(
        "level".into(),
        vfs::HostFile {
            generation: None,
            path: iso.clone(),
            offset: 37 * 2048,
            len: 0x800,
        },
    );
    let before = d.slots.clone();

    let report = install(data, &mut d).unwrap();
    assert_eq!(report.installed.len(), 3, "{report:?}");
    assert_eq!(report.overflow, 0);
    assert_eq!(std::fs::read_to_string(&active).unwrap(), legacy);
    assert_eq!(d.slots, before);
    assert_eq!(
        std::fs::read(pack_dir.join("patch.lvl")).unwrap(),
        pack_record
    );
    let cat = map_select::read(&d.slots, &content_root(data));
    assert_eq!(
        cat.maps(Category::Halo2)
            .iter()
            .find(|map| map.id == 1)
            .unwrap()
            .name,
        "Level"
    );
    let turf_map = cat.maps(Category::Halo2).iter().find(|m| m.id == 0x3e8).unwrap();
    assert_eq!(turf_map.name, "Turf");
    assert!(map_select::is_map_pack(&turf_map.path));
    assert_eq!(
        cat.maps(Category::Mods)
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["Level Rockets", "Level Snow", "Turf Night"]
    );

    let cfg = vfs::Config::new(data, HALO2_TITLE);
    cfg.content_maps.replace(report.mounts.clone());
    let mut vfs = crate::map_override::mount(
        cfg.clone(),
        &iso,
        None::<crate::map_override::tests::Upper>,
        None,
    )
    .unwrap();
    let disc_path = format!("{}\\maps\\level.map", vfs::CDROM_DEVICE);
    let pack_path = device_path(pack_offer, "turf");
    for (name, offer, id) in &report.installed {
        assert_ne!(*id, 1);
        assert_ne!(*id, 0x3e8);
        let path = device_path(*offer, name);
        let id = vfs.map_id(&path).unwrap();
        let bytes = read(&mut vfs, &path);
        let value = if id == snow {
            9
        } else if id == rockets {
            7
        } else {
            assert_eq!(id, turf);
            5
        };
        assert_eq!(bytes[0x800], value);
        assert!(bytes[0x198..0x1b8].starts_with(name.as_bytes()));
        assert_eq!(crate::map_override::map_id(&mut vfs, name), Some(id));
        assert_eq!(
            cfg.content_dir(*offer)
                .join(format!("{name}.map"))
                .metadata()
                .unwrap()
                .len(),
            0
        );
        let lvl = std::fs::read(cfg.content_dir(*offer).join("patch.lvl")).unwrap();
        assert_eq!(
            Entry::from_v2(&lvl).unwrap().preview,
            if id == turf {
                pack.preview.clone()
            } else {
                d.preview.clone().unwrap()
            }
        );
    }
    assert_eq!(read(&mut vfs, &disc_path), disc_base);
    assert_eq!(read(&mut vfs, &pack_path), base);
    assert_eq!(vfs.map_id(&disc_path), None);
    assert_eq!(vfs.map_id(&pack_path), None);
    assert!(
        !data.join("maps/cache").exists(),
        "an IPS mod streams without a patched file"
    );
}

#[test]
fn slot_plan_preserves_retail_and_uses_the_mods_own_preview() {
    let t = Temp::new("slot-preview");
    let data = &t.0;
    let mut d = disc();
    let base = b"alpha";
    let source = data.join("alpha.map");
    std::fs::write(&source, base).unwrap();
    d.base_files.insert(
        "alpha".into(),
        vfs::HostFile {
            generation: None,
            path: source,
            offset: 0,
            len: base.len() as u64,
        },
    );
    let id = retail_package(data, "snow", "Alpha Snow", "alpha", base, 10);
    let dir = data.join("maps/snow");
    let manifest = dir.join("manifest.toml");
    let mut m = content::Manifest::from_toml(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    m.package.image = Some("snow.png".into());
    std::fs::write(&manifest, m.to_toml()).unwrap();
    let mut png = png::Encoder::new(File::create(dir.join("snow.png")).unwrap(), 2, 2);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()
        .unwrap()
        .write_image_data(&[10, 20, 30].repeat(4))
        .unwrap();

    let slots = d.slots.clone();
    let mut simulated_slots: Vec<_> = slots
        .iter()
        .map(|slot| u32::from_le_bytes(slot[..4].try_into().unwrap()))
        .collect();
    let report = install(data, &mut d).unwrap();
    let (_, offer, list_id) = report.installed[0];
    assert_eq!(slot_plan(&slots, &[], &[id]).0, [list_id]);
    assert!(!simulated_slots.contains(&list_id));
    let first_free = simulated_slots
        .iter()
        .position(|&id| id == u32::MAX)
        .unwrap();
    simulated_slots[first_free] = list_id;
    assert_eq!(&simulated_slots[..first_free], [1, 2]);
    assert_eq!(d.slots, slots);
    let record = std::fs::read(
        vfs::Config::new(data, HALO2_TITLE)
            .content_dir(offer)
            .join("patch.lvl"),
    )
    .unwrap();
    let mod_slot = Entry::from_v2(&record).unwrap();
    assert_eq!(mod_slot.map_id, list_id);
    assert_eq!(mod_slot.names[0], "Alpha Snow");
    assert_eq!(&mod_slot.preview[(8 * 220 + 8) * 4..][..3], [30, 20, 10]);
    assert_eq!(&d.preview.as_ref().unwrap()[..3], [0x42; 3]);
}

#[test]
fn slot_overflow_keeps_all_sources_and_only_registers_the_offers_that_fit() {
    let t = Temp::new("overflow");
    let data = &t.0;
    let mut d = disc();
    d.slots.truncate(3);
    for name in ["one", "two", "three"] {
        package(data, name, name, &body(3), "");
    }
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 1);
    assert_eq!(r.overflow, 2);
    assert_eq!(dirs(data).len(), 1);
    assert_eq!(Library::open(data.join("maps")).packages().len(), 3);
    assert!(r.line().unwrap().contains("2 mods not shown, list full"));
    let kept = Library::open(data.join("maps")).packages()[0].dir.clone();
    std::fs::remove_dir_all(kept).unwrap();
    let next = install(data, &mut d).unwrap();
    assert_eq!(next.installed.len(), 1);
    assert_eq!(next.overflow, 1);
    assert_ne!(next.installed, r.installed);
}

/// Retail's 50-slot list: the two used slots of [`disc`], the rest free.
fn retail_disc() -> FakeDisc {
    let mut d = disc();
    let free = d.slots[2].clone();
    d.slots.resize(map_list::RETAIL_SLOTS, free);
    d
}

#[test]
fn more_offers_than_retail_has_free_slots_all_install_in_a_grown_list() {
    let t = Temp::new("grown");
    let data = &t.0;
    let mut d = retail_disc();
    let free = d.slots.iter().filter(|s| s[..4] == [0xff; 4]).count();
    // Beyond the free slots of the list as retail has it, and past the 29
    // that remain beside the Map Pack's nine.
    let count = free + 7;
    assert!(count > 29);
    for i in 0..count {
        let mut b = body(3);
        b[..4].copy_from_slice(&(i as u32).to_le_bytes());
        let name = format!("level{i:03}");
        package(data, &name, &name, &b, "");
    }
    let before = d.slots.clone();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), count, "{:?}", r.skipped);
    assert_eq!(r.overflow, 0);
    assert!(r.line().is_none_or(|l| !l.contains("list full")));
    // The list grows by one slot an offer, in steps, and the map ids are
    // all different.
    assert_eq!(r.list_slots, map_list::grown_len(map_list::RETAIL_SLOTS, count));
    assert!(r.list_slots >= map_list::RETAIL_SLOTS + count);
    assert_eq!(r.list_slots % map_list::SLOT_STEP, 0);
    let ids: BTreeSet<u32> = r.installed.iter().map(|(_, _, id)| *id).collect();
    assert_eq!(ids.len(), count);
    assert_eq!(d.slots, before, "the disc's own list is not touched");
}

#[test]
fn a_list_the_disc_gives_short_is_not_grown() {
    let t = Temp::new("not-grown");
    let data = &t.0;
    let mut d = disc();
    package(data, "one", "one", &body(3), "");
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 1);
    assert_eq!(r.list_slots, 0, "only retail's 50 slots grow");
}

#[test]
fn a_studio_map_is_marked_custom_and_lists_under_custom_maps() {
    use crate::map_select::Category;
    let t = Temp::new("custom");
    let data = &t.0;
    package(data, "yard", "yard", &body(5), "tool = \"studio\"");
    package(data, "snow", "snow", &body(6), "");
    let mut d = disc();
    let r = install(data, &mut d).unwrap();
    assert_eq!(r.installed.len(), 2, "{:?}", r.skipped);
    let cfg = vfs::Config::new(data, HALO2_TITLE);
    let offer = |r: &Report, map: &str| r.installed.iter().find(|(m, ..)| m == map).unwrap().1;
    assert!(is_custom(&cfg.content_dir(offer(&r, "yard"))));
    assert!(!is_custom(&cfg.content_dir(offer(&r, "snow"))));
    let slots = d.slots.clone();
    let names = |c: Category| {
        let cat = crate::map_select::read(&slots, &content_root(data));
        cat.maps(c).iter().map(|m| m.short_name()).collect::<Vec<_>>()
    };
    assert_eq!(names(Category::Custom), ["yard"]);
    assert_eq!(names(Category::Mods), ["snow"]);
    // The same map without the tool (as a download writes it): the same
    // offer, and a mod.
    package(data, "yard", "yard", &body(5), "");
    let again = install(data, &mut d).unwrap();
    assert_eq!(offer(&again, "yard"), offer(&r, "yard"));
    assert!(names(Category::Custom).is_empty());
    assert_eq!(names(Category::Mods), ["snow", "yard"]);
}

#[test]
fn the_installed_list_is_the_hosted_catalogue() {
    let report = Report {
        installed: vec![("halo3_zanzibar".into(), 0x4d53_0064_0000_0102, 0x99), ("Turf".into(), 0x4d53_0064_0000_0103, 0x9a)],
        ..Default::default()
    };
    let catalogue = catalogue_of(&report);
    *HOSTED.lock().unwrap() = catalogue;
    let z = hosted_level(" HALO3_zanzibar ").unwrap();
    assert_eq!(z.map_id, 0x99);
    assert_eq!(z.scenario, r"t:\$C\4d53006400000102\halo3_zanzibar");
    assert_eq!(hosted_level("turf").unwrap().scenario, r"t:\$C\4d53006400000103\Turf");
    assert_eq!(hosted_level("turf").unwrap().map_id, 0x9a);
    assert!(hosted_level("halo3_guardian").is_none());
    HOSTED.lock().unwrap().clear();
}

#[cfg(feature = "test-maps")]
#[test]
fn only_stamped_builtin_firefight_packages_get_a_cast_recipe() {
    let t = Temp::new("kit-level");
    let hash = Sha256::of(b"kit");
    let mut manifest = content::Manifest::retail("lockout", Sha256::of(b"base"));
    manifest.package.mode = Some(content::manifest::MODE_FIREFIGHT.into());
    manifest.patches.push(content::manifest::Layer {
        file: format!("kit-{hash}.bps"),
        sha256: hash,
    });
    let id = manifest.map_id();
    let mut package = Package { dir: t.0.join("firefight-lockout"), manifest, id, list_key: id };
    let key = || format!("firefight/lockout/m-1/{id}");
    assert!(kit_level(&package, "m-1").is_none());
    std::fs::write(
        t.0.join(".firefight-kit-lockout.stamp"),
        format!("firefight kit {} layout 0000000000000000 variant\n", firefight::KIT_VERSION),
    ).unwrap();
    assert_eq!(kit_level(&package, "m-1"), Some(key()));
    package.dir = t.0.join("custom");
    assert!(kit_level(&package, "m-1").is_none());
}

#[test]
fn a_slots_picture_is_its_bitmap_and_a_short_slot_has_none() {
    let mut slot = vec![0; SLOT_BITMAP + 4];
    slot[SLOT_BITMAP..].copy_from_slice(&0xe174_0012u32.to_le_bytes());
    assert_eq!(slot_picture(&slot).unwrap(), 0xe174_0012);
    assert!(slot_picture(&slot[..SLOT_BITMAP + 3]).is_err());
}
