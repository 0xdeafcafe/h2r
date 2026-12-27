//! Shared read-only discovery for the import picker and Studio's level cards.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cmd_import::{Kind, Scan, Source, Unknown};
use level_sources::{Facts, FileStamp, Found, Registry};

/// All games that contribute sources and level pictures.
pub fn registry() -> Registry {
    let mut registry = level_sources::host_registry();
    h1_store::finder::register(&mut registry);
    h3_map::finder::register(&mut registry);
    campaign_evolved_map::finder::register(&mut registry);
    registry
}

/// Both presentations of one look at the input files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Folder inspected, including its immediate subfolders.
    pub folder: PathBuf,
    /// Installer rows in path and kind order.
    pub scan: Scan,
    /// Studio's level sources in game, edition, slug and path order.
    pub levels: Vec<Found>,
    /// Explicit Halo 2 path, first matching source, or the default disc location.
    pub halo2_disc: PathBuf,
    /// First discovered Halo 3 image in path order.
    pub halo3_disc: Option<PathBuf>,
    /// Every loose Halo 3 map (`h3x/`, [`Kind::Halo3XboxDlc`]) in path order:
    /// the Halo 3 import reads them with the disc.
    pub halo3_maps: Vec<PathBuf>,
    /// First folder of Halo 2 Vista maps ([`Kind::Halo2Vista`]) in path order:
    /// the `halo2-vista` converter reads it.
    pub halo2_vista: Option<PathBuf>,
    inputs: BTreeMap<Kind, Vec<FileStamp>>,
    explicit_halo2: Option<PathBuf>,
    places: Vec<PathBuf>,
    away: Vec<PathBuf>,
}

impl Snapshot {
    /// Inspect the folder and any explicitly selected Halo 2 image.
    pub fn gather(folder: &Path, explicit_halo2: Option<&Path>) -> Self {
        Self::gather_with(folder, explicit_halo2, &[], &[])
    }

    /// [`Self::gather`], with the discs and folders somebody added that are
    /// outside the folder, and without those they took `away`
    /// ([`Facts::gather_with_places`]).
    pub fn gather_with(folder: &Path, explicit_halo2: Option<&Path>, places: &[PathBuf], away: &[PathBuf]) -> Self {
        let explicit = explicit_halo2.filter(|p| p.is_file()).map(Path::to_owned);
        let read: Vec<PathBuf> = explicit.into_iter().chain(places.iter().cloned()).collect();
        let facts = Facts::gather_with_places(folder, &read, away);
        let discovery = registry().discover(&facts);
        let mut scan = Scan::default();
        let mut levels = Vec::new();
        let mut inputs = BTreeMap::<Kind, Vec<FileStamp>>::new();
        for source in discovery.sources {
            let found = source.found;
            if let Some(kind) = Kind::from_slug(found.slug) {
                scan.sources.push(Source {
                    kind,
                    path: found.path.clone(),
                    maps: found.levels.iter().map(|l| l.stem.clone()).collect(),
                    bytes: source.files.iter().map(|f| f.bytes).sum(),
                    mtime: source.files.iter().map(|f| f.mtime.as_secs()).max().unwrap_or(0),
                });
                inputs.entry(kind).or_default().extend(source.files);
            }
            levels.push(found);
        }
        scan.sources.sort_by(|a, b| (&a.path, a.kind).cmp(&(&b.path, b.kind)));
        scan.unknown = discovery
            .unknown
            .into_iter()
            .map(|(path, reason)| Unknown { path, reason })
            .collect();
        let first = |kind| scan.sources.iter().find(|s| s.kind == kind).map(|s| s.path.clone());
        let halo2_disc = explicit_halo2
            .map(Path::to_owned)
            .or_else(|| first(Kind::Halo2Xbox))
            .unwrap_or_else(|| folder.join("halo2.iso"));
        let halo3_disc = first(Kind::Halo3Xbox);
        let halo2_vista = first(Kind::Halo2Vista);
        let mut halo3_maps: Vec<PathBuf> =
            inputs.get(&Kind::Halo3XboxDlc).into_iter().flatten().map(|f| f.path.clone()).collect();
        halo3_maps.sort();
        Self {
            folder: folder.to_owned(),
            scan,
            levels,
            halo2_disc,
            halo3_disc,
            halo3_maps,
            halo2_vista,
            inputs,
            explicit_halo2: explicit_halo2.map(Path::to_owned),
            places: places.to_vec(),
            away: away.to_vec(),
        }
    }

    /// Recheck the picked sources before starting a write after a picker has been open.
    pub fn recheck(&self, picks: &[Kind]) -> Result<(), String> {
        let current = Self::gather_with(&self.folder, self.explicit_halo2.as_deref(), &self.places, &self.away);
        // A converter may use several editions and the base disc beside them.
        // Recheck every input to the selected parts, including newly appeared files.
        use cmd_import::schedule::Part;
        for kind in Kind::ALL {
            let selected = picks.iter().any(|&k| Part::of(k) == Part::of(kind));
            if !selected && kind != Kind::Halo2Xbox {
                continue;
            }
            let previous = self.scan.sources.iter().filter(|s| s.kind == kind);
            let fresh = current.scan.sources.iter().filter(|s| s.kind == kind);
            if self.inputs.get(&kind) != current.inputs.get(&kind) || !previous.eq(fresh) {
                return Err(format!(
                    "{} changed in {}; refresh the source list",
                    kind.label(),
                    self.folder.display()
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmd_import::Status;
    use h1_map::testing::{SECTOR, table, xbe};
    use level_sources::facts::HEAD_LEN;

    fn scan(dir: &Path) -> Scan {
        Snapshot::gather(dir, None).scan
    }

    enum Node {
        File(&'static str, Vec<u8>),
        Dir(&'static str, Vec<Node>),
    }

    /// An XDVDFS image of `root`: one directory sector per folder.
    fn image(root: &[Node]) -> Vec<u8> {
        fn lay(nodes: &[Node], next: &mut u32, writes: &mut Vec<(u32, Vec<u8>)>) -> Vec<u8> {
            let mut items: Vec<(&str, u32, u32, bool)> = Vec::new();
            for n in nodes {
                match n {
                    Node::File(name, bytes) => {
                        items.push((name, *next, bytes.len() as u32, false));
                        writes.push((*next, bytes.clone()));
                        *next += bytes.len().div_ceil(SECTOR).max(1) as u32;
                    }
                    Node::Dir(name, kids) => {
                        let at = *next;
                        *next += 1;
                        let t = lay(kids, next, writes);
                        writes.push((at, t));
                        items.push((name, at, SECTOR as u32, true));
                    }
                }
            }
            table(&items)
        }
        let mut next = 34;
        let mut writes = Vec::new();
        let root_table = lay(root, &mut next, &mut writes);
        writes.push((33, root_table));
        let mut img = vec![0u8; next as usize * SECTOR];
        let vd = 32 * SECTOR;
        img[vd..vd + 20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        img[vd + 20..vd + 24].copy_from_slice(&33u32.to_le_bytes());
        img[vd + 24..vd + 28].copy_from_slice(&(SECTOR as u32).to_le_bytes());
        for (s, b) in writes {
            let at = s as usize * SECTOR;
            img[at..at + b.len()].copy_from_slice(&b);
        }
        img
    }

    fn head(magic: &[u8; 4], version: u32) -> Vec<u8> {
        let mut b = vec![0u8; HEAD_LEN];
        b[0..4].copy_from_slice(magic);
        // The Xbox 360 (`head`) writes it big-endian, the Xbox (`daeh`) little.
        let v = if magic == b"head" {
            version.to_be_bytes()
        } else {
            version.to_le_bytes()
        };
        b[4..8].copy_from_slice(&v);
        b
    }

    fn h2_head(build: &str) -> Vec<u8> {
        let mut b = head(b"daeh", 8);
        b[0x120..0x120 + build.len()].copy_from_slice(build.as_bytes());
        b
    }

    fn write(dir: &Path, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
    }

    fn kinds(s: &Scan) -> Vec<Kind> {
        s.sources.iter().map(|s| s.kind).collect()
    }

    #[test]
    fn discs_are_named_by_contents_not_file_names() {
        let d = tempfile::tempdir().unwrap();
        let map = || head(b"daeh", 8);
        // Names that lie: the Halo 1 disc is called halo3.iso, and so on.
        write(
            d.path(),
            "halo3.iso",
            &image(&[
                Node::File("default.xbe", xbe(0x4D53_0004)),
                Node::Dir("maps", vec![Node::File("a10.map", map()), Node::File("B30.MAP", map())]),
            ]),
        );
        write(
            d.path(),
            "mappack.iso",
            &image(&[
                Node::File("default.xbe", xbe(level_sources::host::TITLE_ID)),
                Node::Dir("maps", vec![Node::File("lockout.map", map())]),
            ]),
        );
        write(
            d.path(),
            "x.iso",
            &image(&[
                Node::File("default.xbe", xbe(level_sources::host::TITLE_ID)),
                Node::Dir(
                    "maps",
                    vec![Node::File("lockout.map", map()), Node::File("zanzibar.map", map())],
                ),
            ]),
        );
        write(
            d.path(),
            "pack.iso",
            &image(&[
                Node::File("default.xbe", xbe(level_sources::host::TITLE_ID)),
                Node::Dir(
                    "demos",
                    vec![Node::Dir(
                        "dlc",
                        vec![Node::Dir(
                            "0000000a",
                            vec![
                                Node::File("ContentMeta.xbx", vec![1; 16]),
                                Node::File("Backwash.map", map()),
                            ],
                        )],
                    )],
                ),
            ]),
        );
        write(
            d.path(),
            "halo2.iso",
            &image(&[
                Node::File("default.xex", vec![7; 16]),
                Node::Dir("maps", vec![Node::File("guardian.map", head(b"head", 11))]),
            ]),
        );

        let s = scan(d.path());
        assert!(s.unknown.is_empty(), "{:?}", s.unknown);
        let by = |n: &str| s.sources.iter().find(|x| x.path.ends_with(n)).unwrap();
        assert_eq!(by("halo3.iso").kind, Kind::Halo1Xbox);
        assert_eq!(by("halo3.iso").maps, ["a10", "b30"]);
        assert_eq!(by("mappack.iso").kind, Kind::Halo2Xbox);
        assert_eq!(by("x.iso").maps, ["lockout", "zanzibar"]);
        assert_eq!(by("pack.iso").kind, Kind::MapPack);
        assert_eq!(by("pack.iso").maps, ["backwash"]);
        assert_eq!(by("halo2.iso").kind, Kind::Halo3Xbox);
        assert_eq!(by("halo2.iso").maps, ["guardian"]);
        assert!(
            s.sources
                .iter()
                .all(|x| x.bytes > 0 && x.kind.status() == Status::Supported)
        );
    }

    #[test]
    fn map_folders_are_classified_by_cache_header() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        write(&p.join("h1pc"), "a10.map", &head(b"daeh", 7));
        write(&p.join("h1pc"), "bitmaps.map", &head(b"daeh", 7));
        write(&p.join("h1pcce"), "Custom.map", &head(b"daeh", 0x261));
        write(&p.join("h2x"), "derelict.map", &h2_head(map::build::BUILD_STRING));
        write(&p.join("vista"), "lockout.map", &h2_head("11.08.30.00000"));
        write(&p.join("h3x"), "Armory.map", &head(b"head", 11));
        write(&p.join("h3x"), "sandbox.map", &head(b"head", 11));

        let s = scan(p);
        assert!(s.unknown.is_empty(), "{:?}", s.unknown);
        let by = |k: Kind| s.sources.iter().find(|x| x.kind == k).unwrap();
        assert_eq!(by(Kind::Halo1Pc).maps, ["a10", "bitmaps"]);
        assert!(by(Kind::Halo1Pc).path.ends_with("h1pc"));
        assert_eq!(by(Kind::Halo1Ce).maps, ["custom"]);
        assert_eq!(by(Kind::Halo2XboxDlc).maps, ["derelict"]);
        assert_eq!(by(Kind::Halo2Vista).maps, ["lockout"]);
        assert_eq!(by(Kind::Halo2Vista).kind.status(), Status::Supported);
        assert_eq!(Snapshot::gather(p, None).halo2_vista, Some(p.join("vista")));
        assert_eq!(by(Kind::Halo1Pc).bytes, 2 * HEAD_LEN as u64);
        assert_eq!(by(Kind::Halo3XboxDlc).maps, ["armory", "sandbox"]);
        assert!(by(Kind::Halo3XboxDlc).path.ends_with("h3x"));
        assert_eq!(by(Kind::Halo3XboxDlc).kind.status(), Status::Supported);
    }

    /// The loose Halo 3 maps join the Halo 3 import: the snapshot hands
    /// their files to it with the disc, and a map added to the folder is a
    /// changed Halo 3 input for either row.
    #[test]
    fn loose_halo_3_maps_are_inputs_of_the_halo_3_import() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        write(
            p,
            "halo3.iso",
            &image(&[
                Node::File("default.xex", vec![7; 16]),
                Node::Dir("maps", vec![Node::File("guardian.map", head(b"head", 11))]),
            ]),
        );
        write(&p.join("h3x"), "armory.map", &head(b"head", 11));
        let snap = Snapshot::gather(p, None);
        // In path order: `h3x` sorts before `halo3.iso`.
        assert_eq!(kinds(&snap.scan), [Kind::Halo3XboxDlc, Kind::Halo3Xbox]);
        assert_eq!(snap.halo3_disc, Some(p.join("halo3.iso")));
        assert_eq!(snap.halo3_maps, [p.join("h3x").join("armory.map")]);
        assert_eq!(cmd_import::schedule::Part::of(Kind::Halo3XboxDlc), Some(cmd_import::schedule::Part::Halo3));
        snap.recheck(&[Kind::Halo3Xbox]).unwrap();
        write(&p.join("h3x"), "sandbox.map", &head(b"head", 11));
        for pick in [Kind::Halo3Xbox, Kind::Halo3XboxDlc] {
            let e = snap.recheck(&[pick]).unwrap_err();
            assert!(e.contains("Halo 3"), "{e}");
        }
        assert_eq!(Snapshot::gather(p, None).halo3_maps.len(), 2);
    }

    #[test]
    fn one_folder_with_two_kinds_gives_two_sources() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a.map", &head(b"daeh", 7));
        write(d.path(), "b.map", &head(b"daeh", 0x261));
        assert_eq!(kinds(&scan(d.path())), [Kind::Halo1Pc, Kind::Halo1Ce]);
    }

    #[test]
    fn unrecognised_files_are_listed_with_a_reason() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        write(p, "junk.iso", b"not a disc");
        write(p, "empty.map", b"");
        write(p, "text.map", &vec![b'x'; 4096]);
        write(p, "xbox1.map", &head(b"daeh", 5));
        write(p, "odd.map", &head(b"daeh", 99));
        write(p, "readme.txt", b"ignored: neither a disc nor a map");
        write(p, "other.iso", &image(&[Node::File("default.xbe", xbe(0x1234_5678))]));
        let s = scan(p);
        assert!(s.sources.is_empty(), "{:?}", s.sources);
        let reasons: Vec<(String, &str)> = s
            .unknown
            .iter()
            .map(|u| {
                (
                    u.path.file_name().unwrap().to_string_lossy().into_owned(),
                    u.reason.as_str(),
                )
            })
            .collect();
        let names: Vec<&str> = reasons.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "empty.map",
                "junk.iso",
                "odd.map",
                "other.iso",
                "text.map",
                "xbox1.map"
            ]
        );
        assert!(reasons.iter().all(|r| !r.1.is_empty()));
        assert!(reasons.iter().any(|r| r.0 == "other.iso" && r.1.contains("12345678")));
        assert!(
            reasons
                .iter()
                .any(|r| r.0 == "xbox1.map" && r.1.contains("Halo 1 disc"))
        );
    }

    #[test]
    fn halo1_pc_resource_files_are_neither_maps_nor_unknown() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        write(p, "a10.map", &head(b"daeh", 7));
        for name in ["bitmaps.map", "Sounds.map", "loc.map"] {
            write(p, name, &[1, 0, 0, 0, 0x10, 0, 0, 0]);
        }
        let s = scan(p);
        assert_eq!(kinds(&s), [Kind::Halo1Pc]);
        assert_eq!(s.sources[0].maps, ["a10"]);
        assert!(s.unknown.is_empty(), "{:?}", s.unknown);
    }

    #[test]
    fn a_place_outside_the_folder_is_read_with_it_and_once() {
        let d = tempfile::tempdir().unwrap();
        let (folder, away) = (d.path().join("disc"), d.path().join("Downloads"));
        write(&folder.join("ce"), "a.map", &head(b"daeh", 0x261));
        write(&away.join("maps"), "a10.map", &head(b"daeh", 7));
        let xbox = image(&[
            Node::File("default.xbe", xbe(0x4D53_0004)),
            Node::Dir("maps", vec![Node::File("b30.map", head(b"daeh", 5))]),
        ]);
        // A disc needs no name of a disc once somebody picked it.
        write(&away, "halo", &xbox);
        let gone = away.join("gone.iso");
        let places = [away.join("halo"), away.join("maps"), folder.join("ce"), gone];
        let snap = Snapshot::gather_with(&folder, None, &places, &[]);
        assert_eq!(kinds(&snap.scan), [Kind::Halo1Xbox, Kind::Halo1Pc, Kind::Halo1Ce]);
        snap.recheck(&[Kind::Halo1Pc]).unwrap();
        write(&away.join("maps"), "b30.map", &head(b"daeh", 7));
        assert!(snap.recheck(&[Kind::Halo1Pc]).is_err());
        assert_eq!(kinds(&Snapshot::gather(&folder, None).scan), [Kind::Halo1Ce]);
        let away = [away.join("halo"), folder.join("ce")];
        assert_eq!(kinds(&Snapshot::gather_with(&folder, None, &places, &away).scan), [Kind::Halo1Pc]);
    }

    #[test]
    fn missing_folder_is_an_empty_scan() {
        let s = scan(Path::new("/nonexistent/h2-import-test"));
        assert!(s.sources.is_empty() && s.unknown.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn failed_file_reads_keep_the_path_but_resource_files_stay_ignored() {
        let t = tempfile::tempdir().unwrap();
        for name in ["Level.MAP", "loc.map"] {
            std::os::unix::fs::symlink("absent", t.path().join(name)).unwrap();
        }
        let s = scan(t.path());
        assert!(s.sources.is_empty());
        assert_eq!(s.unknown.len(), 1);
        assert_eq!(s.unknown[0].path, t.path().join("Level.MAP"));
        assert!(s.unknown[0].reason.starts_with("cannot open:"));
    }

    fn set_time(path: &Path, seconds: u64) {
        use std::fs::{File, FileTimes};
        use std::time::{Duration, UNIX_EPOCH};
        let times = FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(seconds));
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(times)
            .unwrap();
    }

    #[test]
    fn mixed_folder_has_independent_source_ids_order_and_fingerprints() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path();
        for (name, version, time) in [
            ("Vista.map", 8, 300),
            ("Custom.MAP", 0x261, 200),
            ("B30.map", 7, 103),
            ("A10.map", 7, 100),
        ] {
            write(folder, name, &head(b"daeh", version));
            set_time(&folder.join(name), time);
        }
        write(folder, "sounds.map", b"resource");
        write(folder, "broken.map", b"?");

        let before = Snapshot::gather(folder, None);
        let rows: Vec<_> = before
            .scan
            .sources
            .iter()
            .map(|s| (s.kind.slug(), s.bytes, s.mtime))
            .collect();
        assert_eq!(
            rows,
            [("halo1-pc", 4096, 103), ("ce", 2048, 200), ("halo2-vista", 2048, 300)]
        );
        assert_eq!(before.scan.sources[0].maps, ["a10", "b30"]);
        assert_eq!(
            before.scan.unknown,
            [Unknown {
                path: folder.join("broken.map"),
                reason: "1 bytes: too short for a map header".into()
            }]
        );
        let ids: Vec<_> = before
            .levels
            .iter()
            .map(|s| format!("{}:{}", s.slug, s.path.display()))
            .collect();
        let expected = ["halo1-pc", "ce", "halo2-vista"].map(|slug| format!("{slug}:{}", folder.display()));
        assert_eq!(ids, expected);
        let installer_ids: Vec<_> = before.scan.sources.iter().map(|s| s.kind.source_id(&s.path)).collect();
        assert_eq!(installer_ids, expected);
        assert_eq!(before.halo2_disc, folder.join("halo2.iso"));
        assert_eq!(before.halo3_disc, None);

        set_time(&folder.join("Custom.MAP"), 201);
        let after = Snapshot::gather(folder, None);
        assert_ne!(before.scan.fingerprint(), after.scan.fingerprint());
        assert_eq!(before.scan.sources[0], after.scan.sources[0]);
        assert_eq!(before.scan.sources[2], after.scan.sources[2]);
        assert_eq!(after.scan.sources[1].mtime, 201);
        assert!(before.recheck(&[Kind::Halo1Ce]).is_err());
        assert!(before.recheck(&[Kind::Halo1Pc]).is_err());
        before.recheck(&[Kind::Halo2Vista]).unwrap();

        // A non-newest file changes without changing the edition's totals.
        set_time(&folder.join("A10.map"), 101);
        assert!(after.recheck(&[Kind::Halo1Pc]).is_err());
        assert_eq!(
            after.scan.fingerprint(),
            Snapshot::gather(folder, None).scan.fingerprint()
        );
    }

    #[test]
    fn explicit_disc_outside_folder_wins_and_halo3_uses_first_path() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("sources");
        let other = t.path().join("z-outside");
        let h2 = image(&[Node::File("default.xbe", xbe(level_sources::host::TITLE_ID))]);
        let h3 = image(&[
            Node::File("default.xex", vec![0; 8]),
            Node::Dir("maps", vec![Node::File("GUARDIAN.MAP", head(b"head", 11))]),
        ]);
        write(&folder, "base.iso", &h2);
        write(&folder, "z.iso", &h3);
        write(&folder.join("a"), "renamed.iso", &h3);
        write(&other, "my-disc.img", &h2);
        let explicit = other.join("my-disc.img");
        let snap = Snapshot::gather(&folder, Some(&explicit));
        assert_eq!(snap.halo2_disc, explicit);
        assert_eq!(snap.halo3_disc, Some(folder.join("a/renamed.iso")));
        assert_eq!(
            snap.scan.sources.iter().map(|s| s.path.clone()).collect::<Vec<_>>(),
            [
                folder.join("a/renamed.iso"),
                folder.join("base.iso"),
                folder.join("z.iso"),
                explicit.clone()
            ]
        );
        assert_eq!(
            snap.levels.iter().map(|s| (s.slug, s.path.clone())).collect::<Vec<_>>(),
            [
                ("halo2", folder.join("base.iso")),
                ("halo2", explicit),
                ("halo3", folder.join("a/renamed.iso")),
                ("halo3", folder.join("z.iso")),
            ]
        );
        let automatic = Snapshot::gather(&folder, None);
        assert_eq!(automatic.halo2_disc, folder.join("base.iso"));
        assert_eq!(
            Snapshot::gather(&folder, Some(&automatic.halo2_disc)).scan,
            automatic.scan
        );
    }

    #[test]
    fn damaged_xbox360_images_retain_the_specific_refusal() {
        let d = tempfile::tempdir().unwrap();
        for (name, maps) in [
            ("a.iso", vec![]),
            ("b.iso", vec![Node::File("short.map", vec![1, 2])]),
            ("c.iso", vec![Node::File("not-halo3.map", head(b"head", 12))]),
        ] {
            write(
                d.path(),
                name,
                &image(&[Node::File("default.xex", vec![1]), Node::Dir("maps", maps)]),
            );
        }
        let s = scan(d.path());
        assert!(s.sources.is_empty());
        assert_eq!(
            s.unknown.iter().map(|u| u.reason.as_str()).collect::<Vec<_>>(),
            [
                "Xbox 360 disc with no maps/*.map: not Halo 3",
                "Xbox 360 disc: first map too short",
                "Xbox 360 disc whose maps are not Halo 3 cache version 11",
            ]
        );
    }

    #[test]
    fn truncated_disc_map_preserves_the_readable_signature_or_reports_the_read_failure() {
        let t = tempfile::tempdir().unwrap();
        let mut disc = image(&[
            Node::File("default.xex", vec![0; 8]),
            Node::Dir("maps", vec![Node::File("guardian.map", head(b"head", 11))]),
        ]);
        let start = disc.len() - HEAD_LEN;
        disc.truncate(start + 8);
        write(t.path(), "readable.iso", &disc);
        disc.truncate(start + 4);
        write(t.path(), "damaged.iso", &disc);
        let s = scan(t.path());
        assert_eq!(kinds(&s), [Kind::Halo3Xbox]);
        assert_eq!(s.sources[0].maps, ["guardian"]);
        assert_eq!(
            s.unknown,
            [Unknown {
                path: t.path().join("damaged.iso"),
                reason: "map unreadable: failed to fill whole buffer".into()
            }]
        );
    }

    /// `H2_DISC=disc/halo2.iso cargo xtask test -p ark-install -- --ignored`
    #[test]
    #[ignore = "reads the real disc folder named by H2_DISC"]
    fn real_disc_folder() {
        let disc = std::env::var_os("H2_DISC").expect("set H2_DISC");
        let dir = Path::new(&disc).parent().unwrap();
        let s = scan(dir);
        for x in &s.sources {
            eprintln!(
                "{:?} {} ({} maps, {} bytes)",
                x.kind,
                x.path.display(),
                x.maps.len(),
                x.bytes
            );
        }
        for u in &s.unknown {
            eprintln!("unknown {}: {}", u.path.display(), u.reason);
        }
        assert!(s.sources.iter().any(|x| x.kind == Kind::Halo2Xbox));
    }
}
