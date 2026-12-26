//! Studio in the browser (docs/apps/studio-web/web-editor.md): the `web` feature's
//! build of the editor, run by `crates/apps/studio-web` on
//! wasm32-unknown-unknown at /editor/.
//!
//! It is the native shell's look (the theme, the docking layout, the menu
//! bar) over the web editor's tag document (`h2_web::doc::WebDoc`): open a
//! disc image or game folder, which the page's disc worker reads where it
//! is, pick a map, browse its tags as a tree, read and write their fields,
//! and download a patched copy the worker writes. Tools > Scenario opens
//! the map's level in the new shell's screens. Every native part it
//! does not have is listed in [`gated::GATED`], and the shell names it
//! where the native editor would offer it.
//!
//! - `shell`: the window's panels and menus, platform-independent, so the
//!   host tests cover its logic.
//! - `tree`: the tag tree.
//! - `files`: the open map as a file the documents open.
//! - `level`: the open level and the screens that show it
//!   (docs/apps/studio-web/viewport-desk.md, "The shell"). Where the
//!   browser build's `app` and `ui` are not compiled, `web/no_level.rs`
//!   keeps the level and draws nothing.
//! - `gated`: what is not in the browser, and why.
//! - `page` and `run` (wasm32 only): the bridge to the page's host
//!   (`web/src/halo2/studio/host.ts`: the pickers, the remembered disc, the
//!   disc worker, drops and downloads), and the winit + wgpu + Dear ImGui
//!   loop on its canvas.

// On a native target (the `web` feature unified into a workspace build)
// only the host tests reach the shell.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

pub mod files;
pub mod gated;
#[cfg(not(any(feature = "native", test)))]
mod level;
#[cfg(any(feature = "native", test))]
#[path = "web/no_level.rs"]
mod level;
pub mod shell;
pub mod tree;

#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
mod run;

#[cfg(target_arch = "wasm32")]
pub use run::start;
pub use shell::{DiscMap, Incoming, MAX_HELD_BYTES, Request, WebStudio};

#[cfg(test)]
mod tests {
    use super::gated::{GATED, find};
    use super::shell::{
        DiscMap, Incoming, MAX_HELD_BYTES, Request, WebStudio, edited_name, level_too_big, max_level_bytes,
        parse_typed, show, too_big,
    };
    use super::tree::{TagTree, matching};
    use h2_web::doc::{Access, TagEntry};
    use map::build::{Block, TagPayload, TagSet};
    use map::{CacheType, FourCC, TagId};
    use serde_json::json;
    use std::io::Cursor;

    fn entry(i: u32, group: &[u8; 4], name: &str) -> TagEntry {
        TagEntry {
            id: TagId(0xE000_0000 | i),
            group: FourCC(*group),
            name: name.to_owned(),
            address: 0,
            size: 0,
            access: Access::Edit,
        }
    }

    /// A small built map: its globals and scenario only, no game data.
    fn tiny() -> Vec<u8> {
        let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
        for g in [b"matg", b"scnr"] {
            set.add_group(FourCC(*g), None, None);
        }
        set.strings = vec![Some(String::new())];
        let globals = set.add_tag(FourCC(*b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40))).unwrap();
        let scenario = set
            .add_tag(FourCC(*b"scnr"), "invented\\scenarios\\tiny", TagPayload::Built(Block::zeroed(0x3e0)))
            .unwrap();
        set.scenario = scenario;
        set.globals = globals;
        set.build().unwrap().0
    }

    /// What the disc worker sends for `map` 0x800 bytes into an image.
    fn sent(map: &[u8]) -> Vec<u8> {
        let mut image = vec![0u8; 0x800];
        image.extend_from_slice(map);
        let registry = tags::registry::Registry::builtin();
        let (_, ranges) = h2_web::ranges::record(Cursor::new(image), 0x800, map.len() as u64, registry).unwrap();
        ranges.encode()
    }

    fn disc_map(path: &str) -> DiscMap {
        DiscMap {
            path: path.to_owned(),
            name: "tiny".into(),
            kind: "multiplayer".into(),
            scenario: "invented\\scenarios\\tiny".into(),
            bytes: 1,
        }
    }

    #[test]
    fn a_map_opens_from_the_disc_workers_ranges() {
        let mut s = WebStudio::new();
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps: vec![disc_map("/maps/tiny.map")] });
        assert_eq!(s.file(), None);
        s.ask_map("/maps/tiny.map");
        assert_eq!(s.take_requests(), [Request::OpenMap("/maps/tiny.map".into())]);
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()) });
        assert_eq!(s.file(), Some("tiny.map"));
        assert_eq!(s.title(), crate::brand::title(Some("tiny.map")));
        // Its file is there for the next document to open, header and all.
        let read = s.files().scoped(|| {
            let file = hostfs::portable::File::open("/maps/tiny.map").unwrap();
            map::Map::from_reader(file).unwrap().header().name.clone()
        });
        assert_eq!(read, "tiny");
        // Nothing edited: no save goes to the worker.
        s.save();
        assert!(s.take_requests().is_empty());
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_level_is_read_when_asked_and_goes_before_the_next_map() {
        use std::sync::Arc;
        let map = scenario_edit::fixture::fixture();
        let registry = tags::registry::Registry::builtin();
        let mut s = WebStudio::new();
        s.ask_scenario();
        assert!(s.take_requests().is_empty(), "no map is open");
        s.incoming(Incoming::Opened { file: "level.map".into(), ranges: sent(&map) });
        s.ask_scenario();
        assert_eq!(s.take_requests(), [Request::OpenScenario]);
        let (found, files) =
            h2_web::scenario::record(vec![("level.map".into(), Arc::new(map))], registry).unwrap();
        let files = h2_web::scenario::encode(&files);
        // An answer for a map no longer open is dropped.
        s.incoming(Incoming::Scenario { file: "other.map".into(), files: files.clone() });
        assert!(s.scenario().is_none());
        assert!(!s.level_in_front());
        s.incoming(Incoming::Scenario { file: "level.map".into(), files });
        assert!(s.level_in_front(), "a level that was read comes to the front");
        let level = s.scenario().expect("the level is read");
        assert_eq!(level.markers().len(), found.placements);
        assert!(found.placements > 0);
        s.ask_scenario();
        assert!(s.take_requests().is_empty(), "it is there already");
        s.show_tags();
        assert!(!s.level_in_front());
        s.show_level();
        assert!(s.level_in_front() && s.take_requests().is_empty(), "it is shown, not read again");
        // The tag document's file is still the map.
        let fs = s.files().fs();
        h2_web::scenario::load_tags(fs, &h2_web::scenario::maps_path("level.map"), registry).unwrap();
        s.ask_map("/maps/next.map");
        assert!(s.scenario().is_none());
        assert_eq!(s.file(), Some("level.map"), "the tags stay until the next map is there");
    }

    #[test]
    fn a_bad_buffer_opens_nothing() {
        let mut s = WebStudio::new();
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: b"nope".to_vec() });
        assert_eq!(s.file(), None);
        // Ranges whose map does not fit the container they name.
        let mut cut = h2_web::ranges::Ranges::decode(&sent(&tiny())).unwrap();
        cut.len += 0x1000;
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: cut.encode() });
        assert_eq!(s.file(), None);
    }

    #[test]
    fn maps_over_the_cap_are_refused() {
        assert_eq!(too_big("big.map", MAX_HELD_BYTES), None);
        let why = too_big("big.map", MAX_HELD_BYTES + 1).expect("over the cap");
        assert!(why.contains("big.map is too big"), "{why}");
        assert!(why.contains("take 33 MiB, and the most is 32 MiB"), "{why}");
    }

    /// What docs/apps/studio-web/notes/document-memory.md measured against
    /// the two memories a build can have.
    #[test]
    fn a_levels_limit_follows_the_modules_memory() {
        const MIB: u64 = 1 << 20;
        let (small, large) = (256 * MIB, 512 * MIB);
        assert_eq!(max_level_bytes(small), 32 * MIB);
        // A multiplayer level's files fit either; the largest campaign
        // level's only the larger.
        assert_eq!(level_too_big("lockout.map", 8 * MIB, small), None);
        assert_eq!(level_too_big("07a_highcharity.map", 66 * MIB, large), None);
        let why = level_too_big("07a_highcharity.map", 66 * MIB, small).expect("over the limit");
        assert!(why.contains("takes 66 MiB, and the most is 32 MiB"), "{why}");
        // Its peak at the limit, as `max_level_bytes` counts it, fits.
        for memory in [small, large] {
            assert!(64 * MIB + max_level_bytes(memory) * 5 < memory);
        }
    }

    #[test]
    fn a_disc_maps_file_is_its_paths_last_part() {
        assert_eq!(disc_map("/maps/zanzibar.map").file(), "zanzibar.map");
        assert_eq!(disc_map("halo2\\maps\\lockout.map").file(), "lockout.map");
        assert_eq!(disc_map("ascension.map").file(), "ascension.map");
    }

    #[test]
    fn the_patched_copy_has_its_own_name() {
        assert_eq!(edited_name("zanzibar.map"), "zanzibar.edited.map");
        assert_eq!(edited_name("lockout"), "lockout.edited.map");
    }

    #[test]
    fn typed_values_take_the_old_value_form() {
        assert_eq!(parse_typed(" hello ", &json!("x")), Ok(json!("hello")));
        assert_eq!(parse_typed("", &json!("x")), Ok(json!(null)));
        assert_eq!(parse_typed("none", &json!(null)), Ok(json!(null)));
        assert_eq!(parse_typed("1, 2, 3", &json!([0, 0, 0])), Ok(json!([1, 2, 3])));
        assert_eq!(parse_typed("[4,5]", &json!([0, 0])), Ok(json!([4, 5])));
        assert_eq!(parse_typed("2.5", &json!(1.0)), Ok(json!(2.5)));
        assert!(parse_typed("abc", &json!(1)).is_err());
    }

    #[test]
    fn values_show_bare() {
        assert_eq!(show(&json!("text")), "text");
        assert_eq!(show(&json!(null)), "none");
        assert_eq!(show(&json!(3)), "3");
        assert_eq!(show(&json!([1, 2])), "[1,2]");
    }

    #[test]
    fn the_tree_groups_then_folders() {
        let entries = vec![
            entry(0, b"weap", "objects\\weapons\\rifle\\battle_rifle"),
            entry(1, b"bitm", "objects/weapons/rifle/br_diffuse"),
            entry(2, b"weap", "objects\\weapons\\pistol\\magnum"),
            entry(3, b"weap", "#3"),
        ];
        let tree = TagTree::build(&entries);
        let groups: Vec<_> = tree.groups.iter().map(|g| (g.group.as_str(), g.count)).collect();
        assert_eq!(groups, [("bitm", 1), ("weap", 3)]);
        let weap = &tree.groups[1].root;
        assert_eq!(weap.tags, [("#3".to_owned(), 3)]);
        let weapons = &weap.folders[0].folders[0];
        assert_eq!(weapons.name, "weapons");
        let names: Vec<_> = weapons.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["pistol", "rifle"]);
        assert_eq!(weapons.folders[1].tags, [("battle_rifle".to_owned(), 0)]);
    }

    #[test]
    fn the_filter_matches_group_and_path() {
        let entries = vec![
            entry(0, b"weap", "objects\\weapons\\rifle\\battle_rifle"),
            entry(1, b"bitm", "objects\\weapons\\rifle\\br_diffuse"),
        ];
        assert_eq!(matching(&entries, "WEAP:"), [0]);
        assert_eq!(matching(&entries, "rifle"), [0, 1]);
        assert!(matching(&entries, "  ").is_empty());
    }

    #[test]
    fn every_gated_part_says_why_and_what_instead() {
        assert!(!GATED.is_empty());
        for g in GATED {
            assert!(!g.why.is_empty() && !g.instead.is_empty(), "{}", g.name);
            assert_eq!(find(g.name).map(|f| f.name), Some(g.name));
        }
    }
}
