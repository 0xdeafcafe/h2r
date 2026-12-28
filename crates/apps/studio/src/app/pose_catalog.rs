//! Every character the Pose page can pose, from every map of the source
//! (docs/apps/studio/pose-studio.md, "How it works"): read on a
//! worker, one map at a time, so the page lists them with no map open and
//! fills in as each map is read. A pick shows the character's map in the
//! Tags tool read only ([`App::browse_tags`]), never as the editor's level,
//! and puts the character on the page.
#[cfg(feature = "native")]
mod every_map;
#[cfg(not(feature = "native"))]
#[path = "browser/pose_catalog.rs"]
mod open_map;

#[cfg(feature = "native")]
use std::path::PathBuf;
#[cfg(feature = "native")]
use std::sync::mpsc::Receiver;

use super::pose::{CharacterRow, grouped};

/// One map's characters, or why its tags did not read.
#[derive(Clone, Debug, PartialEq)]
pub struct MapCharacters {
    pub map: String,
    pub rows: Result<Vec<CharacterRow>, String>,
}

/// The reading of every map of one source.
#[derive(Default)]
pub struct Catalog {
    /// The source it reads.
    #[cfg(feature = "native")]
    source: Option<PathBuf>,
    /// The map a page has them of: its name, which level it is and how many
    /// tags it has.
    #[cfg(not(feature = "native"))]
    of: Option<(String, u64, usize)>,
    /// How many maps the source has.
    pub total: usize,
    /// The maps read so far, in the source's order.
    pub maps: Vec<MapCharacters>,
    #[cfg(feature = "native")]
    rx: Option<Receiver<MapCharacters>>,
}

impl Catalog {
    /// Whether maps are still being read.
    #[cfg(feature = "native")]
    pub fn reading(&self) -> bool {
        self.rx.is_some()
    }

    #[cfg(not(feature = "native"))]
    pub fn reading(&self) -> bool {
        false
    }
}

/// A group of the picker: a map, and its matching rows by kind and name.
pub struct MapGroup<'a> {
    pub map: &'a str,
    pub rows: Vec<&'a CharacterRow>,
}

/// The rows of `maps` that match `query`, a group per map with a match:
/// the map named `first` (the one shown) leads, the others follow in the
/// source's order. Within a map, rows go by kind (bipeds first) and name.
pub fn by_map<'a>(maps: &'a [MapCharacters], query: &str, first: Option<&str>) -> Vec<MapGroup<'a>> {
    let mut out: Vec<MapGroup<'a>> = maps
        .iter()
        .filter_map(|m| {
            let rows = m.rows.as_ref().ok()?;
            let rows: Vec<&CharacterRow> = grouped(rows, query).into_iter().flat_map(|g| g.rows).collect();
            (!rows.is_empty()).then_some(MapGroup { map: &m.map, rows })
        })
        .collect();
    if let Some(first) = first
        && let Some(i) = out.iter().position(|g| g.map.eq_ignore_ascii_case(first))
    {
        let lead = out.remove(i);
        out.insert(0, lead);
    }
    out
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use map::TagId;

    use super::*;
    use crate::app::App;

    fn row(object: u32, name: &str, group: &str) -> CharacterRow {
        CharacterRow { object: TagId(object), name: name.into(), group: group.into(), graph: TagId(1) }
    }

    /// The shown map's group leads; the others keep the source's order;
    /// a map with no match, or whose tags did not read, has no group.
    #[test]
    fn the_shown_maps_characters_lead_and_a_search_keeps_matching_maps() {
        let maps = vec![
            MapCharacters { map: "ascension".into(), rows: Ok(vec![row(2, r"objects\characters\elite\elite", "bipd")]) },
            MapCharacters {
                map: "lockout".into(),
                rows: Ok(vec![
                    row(3, r"objects\vehicles\ghost\ghost", "vehi"),
                    row(4, r"objects\characters\masterchief\masterchief", "bipd"),
                ]),
            },
            MapCharacters { map: "shared".into(), rows: Err("no globals".into()) },
        ];
        let all = by_map(&maps, "", Some("Lockout"));
        assert_eq!(all.iter().map(|g| g.map).collect::<Vec<_>>(), ["lockout", "ascension"]);
        assert_eq!(all[0].rows[0].object, TagId(4), "bipeds before vehicles");
        let none_first = by_map(&maps, "", None);
        assert_eq!(none_first.iter().map(|g| g.map).collect::<Vec<_>>(), ["ascension", "lockout"]);
        let elite = by_map(&maps, "elite", Some("lockout"));
        assert_eq!(elite.iter().map(|g| g.map).collect::<Vec<_>>(), ["ascension"]);
    }

    /// With no map open, the catalogue reads every map of the source on a
    /// worker; a pick shows the character's map read only and poses it.
    #[test]
    fn with_no_map_open_every_maps_characters_list_and_a_pick_poses_one() {
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("h2s-pose-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("stickman.map"), crate::api::anim::tests::anim_map(true)).unwrap();
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.tags = crate::app::tag_doc::TagDoc::new(crate::app::tag_tests::registry());
        app.source = Some(editor_core::MapSource::open(&dir).unwrap());
        assert!(!app.session.is_open(), "no map is open");
        let until = Instant::now() + Duration::from_secs(20);
        while app.pose_catalog().reading() {
            assert!(Instant::now() < until, "the maps never read");
            std::thread::sleep(Duration::from_millis(5));
        }
        let cat = app.pose_catalog();
        assert_eq!(cat.total, 1);
        let groups = by_map(&cat.maps, "", None);
        assert_eq!(groups.len(), 1, "{:?}", cat.maps);
        assert_eq!(groups[0].map, "stickman");
        let pick = groups[0].rows.iter().find(|r| r.group == "bipd").expect("the stickman biped").object;
        let name = app.pose_pick("stickman", pick).expect("posed").name.clone();
        assert!(name.contains("stickman"), "{name}");
        assert_eq!(app.browsing(), Some("stickman"), "shown read only, not opened as the level");
        assert!(!app.session.is_open());
        let _ = std::fs::remove_dir_all(dir);
    }
}
