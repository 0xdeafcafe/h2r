use std::cell::RefCell;
use std::collections::HashMap;

use content::Library;

use super::*;
use crate::testkit;

struct Disc {
    maps: HashMap<String, Vec<u8>>,
    reads: RefCell<Vec<String>>,
}

impl Disc {
    fn new(maps: &[(&str, Vec<u8>)]) -> Self {
        Disc {
            maps: maps.iter().map(|(n, b)| ((*n).to_owned(), b.clone())).collect(),
            reads: RefCell::default(),
        }
    }
    /// How many times the base map was read.
    fn reads(&self) -> usize {
        self.reads_of(testkit::NAME)
    }
    /// How many times `name` was read.
    fn reads_of(&self, name: &str) -> usize {
        self.reads.borrow().iter().filter(|n| *n == name).count()
    }
}

impl DiscMaps for Disc {
    fn read_map(&self, name: &str) -> Result<Vec<u8>> {
        self.reads.borrow_mut().push(name.to_owned());
        self.maps
            .get(name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("the disc has no maps\\{name}.map"))
    }
}

/// The Elite's rows, invented: what the tag tree gives on a disc.
fn rows() -> Result<EliteRows, String> {
    Ok(crate::ai::character::invented_rows())
}

/// A tree that cannot give the Elite refuses each kit it would build, by
/// name, and is asked once; a current kit never asks.
#[test]
fn a_tree_without_the_elite_refuses_each_built_kit_by_name_and_is_asked_once() {
    let dir = scratch("no-elite");
    let _ = std::fs::remove_dir_all(&dir);
    let disc = Disc::new(&[(testkit::NAME, testkit::court())]);
    let asked = RefCell::new(0);
    let missing = || -> Result<EliteRows, String> {
        *asked.borrow_mut() += 1;
        Err("the tag tree x: no objects\\characters\\elite\\ai\\elite".to_owned())
    };
    let mut targets = court(1);
    targets.push(Target { map: "other", config: Config::default(), layout_hash: 1 });
    let reports = ensure_with(&targets, &disc, &missing, &dir);
    for r in &reports {
        assert!(
            matches!(&r.outcome, Outcome::Refused(why) if why.contains("elite")),
            "{r:?}"
        );
    }
    assert_eq!(*asked.borrow(), 1);
    assert_eq!(disc.reads(), 0, "no map is read for a kit that cannot be built");
    ensure_with(&court(1), &disc, &rows, &dir);
    let again = ensure_with(&court(1), &disc, &missing, &dir);
    assert_eq!(again[0].outcome, Outcome::Current);
    assert_eq!(*asked.borrow(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ff-ensure-{name}-{}", std::process::id()))
}

fn court(hash: u64) -> Vec<Target<'static>> {
    vec![Target {
        map: testkit::NAME,
        config: Config::default(),
        layout_hash: hash,
    }]
}

#[test]
fn ensure_builds_missing_and_stale_kits_only() {
    let dir = scratch("stale");
    let _ = std::fs::remove_dir_all(&dir);
    let disc = Disc::new(&[(testkit::NAME, testkit::court())]);
    assert_eq!(pending_with(&court(1), &dir), [testkit::NAME], "nothing built yet");
    let first = ensure_with(&court(1), &disc, &rows, &dir);
    assert!(matches!(first[0].outcome, Outcome::Built { .. }), "{first:?}");
    assert_eq!(disc.reads(), 1);
    assert!(pending_with(&court(1), &dir).is_empty());
    let lib = Library::open(&dir);
    assert_eq!(lib.packages().len(), 1);
    // The kit is the base map's Firefight variant: the map's name, a mode,
    // and the list names it mode then map.
    let pkg = &lib.packages()[0].manifest;
    assert_eq!(pkg.package.name, "court");
    assert_eq!(pkg.package.mode.as_deref(), Some("firefight"));
    assert_eq!(pkg.base.map, "court");
    // A kit stamped before the variant shape is stale and is rebuilt. So is one stamped before
    // the ships (`variant` alone).
    let stamp_file = dir.join(".firefight-kit-court.stamp");
    let stamp = std::fs::read_to_string(&stamp_file).unwrap();
    assert!(stamp.trim_end().ends_with("variant ships"), "{stamp}");
    std::fs::write(&stamp_file, stamp.replace(" variant ships", " variant")).unwrap();
    assert_eq!(pending_with(&court(1), &dir), [testkit::NAME], "the old shape is stale");
    std::fs::write(&stamp_file, stamp).unwrap();
    // Current: no build, and the disc is not read.
    let again = ensure_with(&court(1), &disc, &rows, &dir);
    assert_eq!(again[0].outcome, Outcome::Current);
    assert_eq!(disc.reads(), 1);
    // A changed layout is stale: built again, over the same package.
    assert_eq!(pending_with(&court(2), &dir), [testkit::NAME]);
    let stale = ensure_with(&court(2), &disc, &rows, &dir);
    assert!(matches!(stale[0].outcome, Outcome::Built { .. }), "{stale:?}");
    assert_eq!(disc.reads(), 2);
    assert_eq!(Library::open(&dir).packages().len(), 1, "replaced, not added");
    // A package someone else built (no stamp) is stale too.
    std::fs::remove_file(stamp_path(&dir, testkit::NAME)).unwrap();
    assert!(matches!(
        ensure_with(&court(2), &disc, &rows, &dir)[0].outcome,
        Outcome::Built { .. }
    ));
    // So is a stamp with no package.
    std::fs::remove_dir_all(dir.join(package_dir(testkit::NAME))).unwrap();
    assert!(matches!(
        ensure_with(&court(2), &disc, &rows, &dir)[0].outcome,
        Outcome::Built { .. }
    ));
    assert_eq!(disc.reads(), 4);
    assert_eq!(
        ensure_with(&court(2), &disc, &rows, &dir)[0].outcome,
        Outcome::Current
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ensure_reports_each_refusal_by_map() {
    let dir = scratch("refusals");
    let _ = std::fs::remove_dir_all(&dir);
    let disc = Disc::new(&[(testkit::NAME, testkit::court()), ("broken", vec![0; 64])]);
    let mut targets = court(1);
    for map in ["absent", "broken"] {
        targets.insert(
            0,
            Target {
                map,
                config: Config::default(),
                layout_hash: 1,
            },
        );
    }
    let reports = ensure_with(&targets, &disc, &rows, &dir);
    let maps: Vec<_> = reports.iter().map(|r| r.map.as_str()).collect();
    assert_eq!(maps, ["broken", "absent", testkit::NAME], "in target order");
    let lines: Vec<_> = reports.iter().map(Report::line).collect();
    assert!(lines[0].as_deref().is_some_and(|l| l.starts_with("Broken: ")), "{lines:?}");
    assert_eq!(
        lines[1].as_deref(),
        Some("Absent: the disc has no maps\\absent.map")
    );
    assert_eq!(lines[2], None, "one map's refusal does not stop the next");
    assert!(matches!(reports[2].outcome, Outcome::Built { .. }));
    assert!(
        !pending_with(&targets, &dir).contains(&testkit::NAME),
        "the built one is current"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_headroom_refusal_reads_in_kilobytes_and_the_biggest_part() {
    let text = "Firefight kit exceeds tag headroom by 6144 B; the biggest part is sectors (9000 B), \
                after trimming the sectors to the 10 of 40 generated";
    assert_eq!(overflow_reason(text).as_deref(), Some("6 KB over, sectors"));
    assert_eq!(
        refusal_line("zanzibar", &anyhow::anyhow!("{text}")),
        "Zanzibar: 6 KB over, sectors"
    );
    assert_eq!(
        refusal_line("coagulation", &anyhow::anyhow!("no flag stands.\nmore")),
        "Coagulation: no flag stands"
    );
}

#[test]
fn the_builtin_list_is_the_twelve_maps_the_builder_makes_a_kit_for() {
    assert_eq!(
        MAPS,
        [
            "coagulation", "zanzibar", "ascension", "beavercreek", "burial_mounds",
            "colossus", "foundation", "headlong", "lockout", "midship", "cyclotron", "waterworks",
        ]
    );
    let targets = targets();
    assert_eq!(targets.len(), MAPS.len(), "every built-in map has a target");
    for (t, m) in targets.iter().zip(MAPS) {
        assert_eq!(t.map, m);
        // The authored two keep their layout; the rest are generated.
        assert_eq!(t.config.layout.is_some(), m == "coagulation" || m == "zanzibar", "{m}");
    }
    for (m, _) in REFUSED {
        assert!(!MAPS.contains(&m), "{m} is both built in and refused");
    }
}

#[test]
fn a_refused_retail_map_is_named_with_its_reason_and_never_read() {
    assert_eq!(refusal("Cyclotron"), None);
    assert_eq!(refusal("waterworks"), None);
    assert_eq!(refusal("midship"), None);
    let dir = scratch("retail-refused");
    let _ = std::fs::remove_dir_all(&dir);
    let disc = Disc::new(&[]);
    let reports = ensure(&disc, &dir.join("no-tags"), &dir);
    let lines: Vec<_> = reports.iter().filter_map(Report::line).collect();
    // Every built-in is refused here (the disc is empty); the refused map
    // comes last and says why, in the panel's form.
    assert!(lines.iter().all(|l| !l.starts_with("Cyclotron: no ")), "{lines:?}");
    assert!(!disc.reads.borrow().iter().any(|m| refusal(m).is_some()), "refused maps are not read");
    let order: Vec<_> = reports.iter().map(|r| r.map.as_str()).collect();
    assert_eq!(&order[..MAPS.len()], MAPS);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The disc's maps, read from the image at `H2_DISC` (`disc/halo2.iso`).
struct RetailDisc(RefCell<vfs::AnyDisc>);

impl DiscMaps for RetailDisc {
    fn read_map(&self, name: &str) -> Result<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let mut disc = self.0.borrow_mut();
        let file = vfs::Backend::host_file(&mut *disc, &format!("maps\\{name}.map"))
            .ok_or_else(|| anyhow::anyhow!("the disc has no {name}.map"))?;
        let mut reader = std::fs::File::open(&file.path)?;
        reader.seek(SeekFrom::Start(file.offset))?;
        let mut bytes = vec![0; usize::try_from(file.len)?];
        reader.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// The disc-tier check: Waterworks, 164 KB over a retail arena's bound,
/// builds its kit within the grown one (`map::arena::GROWTH`). Run with
/// `cargo xtask test -p firefight-kit -- --ignored waterworks_fits`.
#[test]
#[ignore = "needs the Halo 2 disc (H2_DISC) and its extracted tags (H2_TAGS)"]
fn waterworks_fits_the_grown_tag_arena() {
    let path = std::env::var("H2_DISC").unwrap_or_else(|_| "disc/halo2.iso".into());
    let disc = RetailDisc(RefCell::new(
        vfs::open_disc(std::path::Path::new(&path)).expect("the disc opens"),
    ));
    let dir = scratch("waterworks-fits");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = target("waterworks").expect("waterworks is built in");
    let tree = std::path::PathBuf::from(std::env::var("H2_TAGS").unwrap_or_else(|_| "tags".into()));
    let reports = ensure_with(&[target], &disc, &|| EliteRows::from_tree(&tree), &dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(reports[0].outcome, Outcome::Built { .. }),
        "{:?}",
        reports[0]
    );
}

/// A kit built with no ship donors (no tag tree) says in its report what it
/// lacks and why, rather than quietly walking its squads in.
#[test]
fn a_kit_built_without_donors_names_what_it_lacks() {
    let dir = scratch("no-donors");
    let _ = std::fs::remove_dir_all(&dir);
    let disc = Disc::new(&[(testkit::NAME, testkit::court())]);
    let reports = ensure_with(&court(1), &disc, &rows, &dir);
    let Outcome::Built { ship, pods, .. } = &reports[0].outcome else {
        panic!("{reports:?}");
    };
    let ship = ship.as_ref().expect("the dropship is reported");
    assert!(!ship.kept && ship.why.is_some(), "{ship:?}");
    let pods = pods.as_ref().expect("the pods are reported");
    assert!(!pods.kept && pods.why.is_some(), "{pods:?}");
    let notes = reports[0].notes();
    assert!(notes.iter().any(|n| n.starts_with("Court: no Phantom (")), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("Court: no drop pods (")), "{notes:?}");
    assert!(
        reports[0].line().is_none(),
        "a kit without ships is built, not refused"
    );
    // A current kit has nothing to say.
    let again = ensure_with(&court(1), &disc, &rows, &dir);
    assert!(again[0].notes().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A tag tree with no donor manifest, or none at all, gives no ship donors.
#[test]
fn a_tree_without_the_donors_gives_no_ships() {
    let disc = Disc::new(&[]);
    assert!(Ships::read(std::path::Path::new("/no/such/tags"), &disc).is_none());
    assert_eq!(SHIP_DONORS[0], "03a_oldmombasa", "the Phantom and the pod come from Outskirts");
    assert!(HOVER_MAPS.contains(&SHIP_DONORS[0]) && HOVER_MAPS.contains(&SHIP_DONORS[1]));
}

/// Asked for some of the kits, only those come up, each with its place, and
/// a name that is no built-in's is refused by name.
#[test]
fn ensure_some_takes_the_named_maps_in_turn() {
    let dir = scratch("some");
    let _ = std::fs::remove_dir_all(&dir);
    let heard = RefCell::new(Vec::new());
    let only = ["lockout", "nowhere", "coagulation"].map(str::to_owned);
    let reports = ensure_some(&only, &Disc::new(&[]), Path::new("/no/such/tree"), &dir, &|map, at, of| {
        heard.borrow_mut().push((map.to_owned(), at, of));
    });
    assert_eq!(*heard.borrow(), [("lockout".to_owned(), 0, 2), ("coagulation".to_owned(), 1, 2)]);
    let refused: Vec<_> = reports.iter().map(|r| r.line().unwrap()).collect();
    assert_eq!(refused.len(), 3);
    assert!(refused[0].starts_with("Lockout: the tag tree"), "{refused:?}");
    assert_eq!(refused[2], "Nowhere: not a built-in kit");
}
