//! Studio in the browser (docs/apps/studio-web/web-editor.md): the `web` feature's
//! build of the editor, run by `crates/apps/studio-web` on
//! wasm32-unknown-unknown at /ick.
//!
//! It is the native window over one map at a time: open a disc image or
//! game folder, which the page's disc worker reads where it is, pick a map
//! on Home, and its tags and then its level open in the native build's own
//! pages. Save puts the edits into a package that the browser keeps, and
//! File > Export > Save patched copy downloads a copy the worker writes.
//! Every native part it does not have is listed in [`gated::GATED`], and
//! the shell names it where the native editor would offer it.
//!
//! - `shell`: the menu bar, and what goes to and comes from the page,
//!   platform-independent, so the host tests cover its logic.
//! - `start`: what there is to open, which Home shows.
//! - `files`: the open map as a file the documents open, and what the
//!   tools write.
//! - `kept`: what they wrote, from one visit to the next.
//! - `editor`: the pages and the map they show
//!   (docs/apps/studio-web/viewport-desk.md, "The shell"). Where the
//!   browser build's `app` and `ui` are not compiled, `web/no_editor.rs`
//!   keeps the map and draws nothing.
//! - `gated`: what is not in the browser, and why.
//! - `page` and `run` (wasm32 only): the bridge to the page's host
//!   (`web/src/halo2/studio/host.ts`: the pickers, the remembered disc, the
//!   disc worker, drops and downloads), and the winit + wgpu + Dear ImGui
//!   loop on its canvas.

// On a native target (the `web` feature unified into a workspace build)
// only the host tests reach the shell.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

mod clipboard;
#[cfg(not(any(feature = "native", test)))]
mod editor;
#[cfg(any(feature = "native", test))]
#[path = "web/no_editor.rs"]
mod editor;
pub mod files;
pub mod gated;
pub mod kept;
pub mod made;
pub mod others;
pub(crate) mod restart;
pub mod shell;
pub mod start;

#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
mod run;

#[cfg(target_arch = "wasm32")]
pub use run::start;
pub use shell::{DiscMap, Incoming, MAX_HELD_BYTES, Request, WebStudio};

/// Takes the files our menus' screens are described and drawn with, before
/// the page starts: each by its path in the `ui` package.
#[cfg(all(feature = "web-screens", not(any(feature = "native", test))))]
pub fn bring_ui(files: &'static [(&'static str, &'static [u8])]) {
    crate::app::screen_kit::bring(files);
}

#[cfg(test)]
mod tests {
    use super::gated::{GATED, find, of_page};
    use super::shell::{
        Cut, DiscMap, Incoming, MAX_HELD_BYTES, Request, Structures, Tone, Unsaved, WebStudio, cut_too_big, list_too_big, edited_name, file_too_big, left_behind, level_too_big, max_level_bytes,
        structures_too_big, too_big,
    };
    use super::start::Lay;
    use map::build::{Block, TagPayload, TagSet};
    use map::{CacheType, FourCC};
    use std::io::Cursor;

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

    fn open(path: &str, lay: Option<Lay>) -> Request {
        Request::OpenMap { path: path.to_owned(), lay, own: None }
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

    /// The page's host tells of a converted level, which opens beside the disc's.
    #[test]
    fn a_converted_level_opens_like_a_map_of_the_disc() {
        let mut s = WebStudio::new();
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps: vec![disc_map("/maps/a.map"), disc_map("/maps/b.map")], executable: 0, fonts: vec![] });
        let told = r#"{"games":[],"rows":[{"game":"halo1","stem":"a10","map":"halo1_a10","kind":"campaign","name":"","opens":true,"errors":0,"why":"","rev":"1"}],"job":null,"said":"","failed":false}"#;
        s.incoming(Incoming::Others(serde_json::from_str(told).unwrap()));
        s.ask_map("/converted/halo1/halo1_a10.map");
        assert_eq!(s.take_requests(), [open("/converted/halo1/halo1_a10.map", None)]);
        s.incoming(Incoming::Opened { file: "halo1_a10.map".into(), ranges: sent(&tiny()), laid: false });
        assert_eq!(s.file(), Some("halo1_a10.map"));
    }

    #[test]
    fn a_map_opens_from_the_disc_workers_ranges() {
        let mut s = WebStudio::new();
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps: vec![disc_map("/maps/tiny.map")], executable: 0, fonts: vec![] });
        assert_eq!(s.file(), None);
        assert_eq!(s.take_requests(), [open("/maps/tiny.map", None)], "a single map needs no pick");
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: false });
        assert_eq!(s.file(), Some("tiny.map"));
        assert_eq!(s.title(), crate::brand::title(Some("tiny.map")));
        // Its file is there for the next document to open, header and all.
        let read = s.files().scoped(|| {
            let file = hostfs::portable::File::open("/maps/tiny.map").unwrap();
            map::Map::from_reader(file).unwrap().header().name.clone()
        });
        assert_eq!(read, "tiny");
        assert_eq!(s.take_requests(), [Request::OpenScenario], "its level is read once its tags are there");
        // Nothing edited: no save goes to the worker.
        s.save();
        assert!(s.take_requests().is_empty());
    }

    #[test]
    fn a_reload_picks_the_saved_map_instead_of_the_first_list_row() {
        let maps = vec![disc_map("/maps/other.map"), disc_map("/maps/tiny.map")];
        let disc = super::start::Disc { name: "halo2.iso".into(), maps: maps.clone(), ..Default::default() };
        let saved = super::restart::Session {
            map: Some(super::restart::MapRecord::from_disc(&disc, &maps[1], true)),
            ..Default::default()
        };
        let mut s = WebStudio::new();
        s.incoming(Incoming::Kept { path: super::restart::RELOAD.into(), bytes: saved.encode().unwrap() });
        s.incoming(Incoming::Disc { name: disc.name, maps, executable: 0, fonts: vec![] });
        s.incoming(Incoming::StartupFinished);
        assert!(s.opening_workspace());
        assert_eq!(s.take_requests(), [open("/maps/tiny.map", None)]);
        s.input();
        assert!(!s.opening_workspace(), "input takes precedence over delayed restore");
    }

    #[test]
    fn a_missing_map_is_reported_once_and_no_other_map_is_opened_in_its_place() {
        let maps = vec![disc_map("/maps/missing.map")];
        let disc = super::start::Disc { name: "halo2.iso".into(), maps: maps.clone(), ..Default::default() };
        let saved = super::restart::Session {
            map: Some(super::restart::MapRecord::from_disc(&disc, &maps[0], true)),
            ..Default::default()
        };
        let mut s = WebStudio::new();
        s.incoming(Incoming::Kept { path: super::restart::FILE.into(), bytes: saved.encode().unwrap() });
        s.incoming(Incoming::Disc { name: disc.name, maps: vec![disc_map("/maps/other.map")], executable: 0, fonts: vec![] });
        s.incoming(Incoming::StartupFinished);
        assert_eq!(s.take_requests(), [Request::WorkspaceRestored]);
        assert_eq!(s.editor().said.iter().filter(|(tone, line)| *tone == Tone::Bad && line.contains("/maps/missing.map")).count(), 1);
    }

    /// The browser keeps no disc: a person picks it again, and the level they
    /// had open is there.
    #[test]
    fn the_last_level_opens_once_its_disc_is_picked_again() {
        let maps = vec![disc_map("/maps/other.map"), disc_map("/maps/tiny.map")];
        let disc = super::start::Disc { name: "halo2.iso".into(), maps: maps.clone(), ..Default::default() };
        let saved = super::restart::Session {
            map: Some(super::restart::MapRecord::from_disc(&disc, &maps[1], true)),
            ..Default::default()
        };
        let mut s = WebStudio::new();
        s.incoming(Incoming::Kept { path: super::restart::RELOAD.into(), bytes: saved.encode().unwrap() });
        s.incoming(Incoming::StartupFinished);
        assert_eq!(s.take_requests(), [Request::WorkspaceRestored]);
        let said = &s.editor().said;
        assert!(said.iter().any(|(tone, line)| *tone == Tone::Info && line == "Open halo2.iso again to go on with tiny.map"), "{said:?}");
        s.input();
        s.incoming(Incoming::Disc { name: "another.iso".into(), maps: vec![disc_map("/maps/a.map"), disc_map("/maps/b.map")], executable: 0, fonts: vec![] });
        assert!(s.take_requests().is_empty(), "another disc has no such level");
        s.incoming(Incoming::Disc { name: disc.name, maps, executable: 0, fonts: vec![] });
        assert_eq!(s.take_requests(), [open("/maps/tiny.map", None)]);
    }

    #[cfg(feature = "native")]
    #[test]
    fn a_level_is_read_after_its_tags_and_goes_before_the_next_map() {
        use std::sync::Arc;
        let map = scenario_edit::fixture::fixture();
        let registry = tags::registry::Registry::builtin();
        let mut s = WebStudio::new();
        s.ask_scenario();
        assert!(s.take_requests().is_empty(), "no map is open");
        s.incoming(Incoming::Opened { file: "level.map".into(), ranges: sent(&map), laid: false });
        assert_eq!(s.take_requests(), [Request::OpenScenario]);
        s.ask_scenario();
        assert!(s.take_requests().is_empty(), "it is being read already");
        s.ask_map("/maps/next.map");
        assert!(s.take_requests().is_empty(), "one thing is read at a time");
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
        s.show_home();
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

    /// Geometry that was saved is sent with its map the next time it opens,
    /// and the disc's own shape is there when it is asked for.
    #[test]
    fn saved_geometry_opens_with_its_map() {
        let mut s = WebStudio::new();
        let maps = vec![disc_map("/maps/other.map"), disc_map("/maps/tiny.map")];
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps, executable: 0, fonts: vec![] });
        assert!(s.take_requests().is_empty(), "two maps wait for a pick");
        s.ask_map("/maps/tiny.map");
        assert_eq!(s.take_requests(), [open("/maps/tiny.map", None)]);
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: false });
        let lay = Lay { sha256: "ab".repeat(32), patch: b"BPS1".to_vec() };
        s.incoming(Incoming::Patched { file: "tiny.map".into(), got: Ok((lay.sha256.clone(), lay.patch.clone())) });
        s.take_requests();

        s.ask_map("/maps/other.map");
        assert_eq!(s.take_requests(), [open("/maps/other.map", None)]);
        s.incoming(Incoming::Opened { file: "other.map".into(), ranges: sent(&tiny()), laid: false });
        s.incoming(Incoming::Failed("it has no level".into()));
        s.take_requests();
        s.ask_map("/maps/tiny.map");
        assert_eq!(s.take_requests(), [open("/maps/tiny.map", Some(lay))]);
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: true });
        assert!(s.editor().start().laid);
        s.incoming(Incoming::Failed("it has no level".into()));
        s.take_requests();

        s.ask_bare();
        assert_eq!(s.take_requests(), [open("/maps/tiny.map", None)]);
        s.incoming(Incoming::Unlaid { file: "tiny.map".into(), why: "it was made for another copy of the map".into() });
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: false });
        assert!(!s.editor().start().laid);
        assert!(s.editor().said.iter().any(|(tone, text)| *tone == Tone::Bad && text.contains("tiny.map is not shown: it was made")));
    }

    /// A map made here opens from its package, which the page is given, and is
    /// known for one while it is open.
    #[test]
    fn a_map_made_here_opens_with_its_package() {
        use super::made::{self, Built};
        let manifest = format!(
            "[package]\nformat = 1\nname = \"Tiny\"\ntool = \"studio\"\n\n[base]\nmap = \"tiny\"\nderived = true\n\n[[patch]]\nfile = \"tiny.map\"\nsha256 = \"{}\"\n",
            "01".repeat(32)
        );
        let files = vec![("/data/maps/tiny/manifest.toml".to_owned(), manifest.into_bytes())];
        let mut s = WebStudio::new();
        let path = made::path_of("tiny");
        s.ask_map(&path);
        assert!(s.take_requests().is_empty(), "there is no such map");
        s.files().in_written(|| made::put(&Built { name: "tiny".into(), files: files.clone(), ..Built::default() })).unwrap();
        s.ask_map(&path);
        assert!(s.take_requests().is_empty(), "its sounds are on the disc, which is not open");
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps: vec![disc_map("/maps/tiny.map"), disc_map("/maps/other.map")], executable: 0, fonts: vec![] });
        s.ask_map(&path);
        let asked = s.take_requests();
        let [Request::OpenMap { path: at, lay: None, own: Some(own) }] = asked.as_slice() else { panic!("{asked:?}") };
        assert_eq!((at, &own.name, &own.layer, &own.files), (&path, &"tiny".to_owned(), &"01".repeat(32), &files));
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: false });
        assert_eq!(s.editor().start().made.as_deref(), Some("tiny"));
        s.incoming(Incoming::Failed("it has no level".into()));
        s.take_requests();
        s.ask_bare();
        assert!(matches!(s.take_requests().as_slice(), [Request::OpenMap { own: Some(_), .. }]));
        // The disc's map of that name is another.
        s.ask_map("/maps/tiny.map");
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: false });
        assert_eq!(s.editor().start().made, None);
    }

    /// A picture in a shared cache nothing was sent of: its bytes are asked
    /// for when it is read, and it is there once the worker has answered.
    #[test]
    fn what_a_screen_reads_of_the_disc_comes_when_it_is_asked_for() {
        use h2_web::on_demand::{Wait, read_parts};
        use std::io::{Read, Seek, SeekFrom};
        use std::sync::Arc;
        let shared: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut s = WebStudio::new();
        let cache = DiscMap { bytes: shared.len() as u64, ..disc_map("/maps/Shared.map") };
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps: vec![disc_map("/maps/tiny.map"), cache], executable: 0, fonts: vec![] });
        assert!(s.bytes().is_none());
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: sent(&tiny()), laid: false });
        s.take_requests();
        let mut wait = Wait::default();
        let picture = |s: &WebStudio, wait: &mut Wait| {
            let disc = s.bytes().expect("the map is open").clone();
            s.files().scoped(|| {
                disc.read(wait, || {
                    let mut file = hostfs::portable::File::open("/maps/shared.map").unwrap();
                    let mut out = [0; 4];
                    file.seek(SeekFrom::Start(100_000)).unwrap();
                    file.read_exact(&mut out).unwrap();
                    out
                })
            })
        };
        assert_eq!(picture(&s, &mut wait), None);
        s.ask_bytes();
        let asked = s.take_requests();
        let [Request::ReadBytes(ask)] = asked.as_slice() else { panic!("{asked:?}") };
        assert_eq!(ask.files.len(), 1);
        let got = read_parts(vec![("shared.map".into(), Arc::new(shared.clone()), ask.files[0].runs.clone())]);
        s.incoming(Incoming::Bytes { id: ask.id, got });
        assert_eq!(picture(&s, &mut wait), Some(Ok([shared[100_000], shared[100_001], shared[100_002], shared[100_003]])));
        s.ask_bytes();
        assert!(s.take_requests().is_empty());
    }

    /// The names of the levels are in the disc's main menu, and Home lists
    /// them before a map is open.
    #[test]
    fn the_menu_of_the_disc_is_read_with_no_map_open() {
        use h2_web::on_demand::{Wait, read_parts};
        use std::io::Read;
        use std::sync::Arc;
        let menu: Vec<u8> = (0..70_000u32).map(|i| (i % 251) as u8).collect();
        let mut s = WebStudio::new();
        let map = DiscMap { bytes: menu.len() as u64, ..disc_map("/maps/MainMenu.map") };
        s.incoming(Incoming::Disc { name: "halo2.iso".into(), maps: vec![disc_map("/maps/tiny.map"), map], executable: 0, fonts: vec![] });
        s.take_requests();
        let mut wait = Wait::default();
        let first = |s: &WebStudio, wait: &mut Wait| {
            let disc = s.editor().start().menu.clone().expect("the disc has a menu");
            let files = super::files::Files::new().with_disc(&disc).unwrap();
            disc.read(wait, || {
                let mut out = [0; 4];
                files.scoped(|| hostfs::portable::File::open("/maps/mainmenu.map")).unwrap().read_exact(&mut out).unwrap();
                out
            })
        };
        assert_eq!(first(&s, &mut wait), None);
        s.ask_bytes();
        let asked = s.take_requests();
        let [Request::ReadNames(ask)] = asked.as_slice() else { panic!("{asked:?}") };
        assert_eq!(ask.files[0].name, "mainmenu.map");
        let got = read_parts(vec![("mainmenu.map".into(), Arc::new(menu.clone()), ask.files[0].runs.clone())]);
        s.incoming(Incoming::Bytes { id: ask.id, got });
        assert_eq!(first(&s, &mut wait), Some(Ok([0, 1, 2, 3])));
        // A disc without one has nothing to read.
        s.incoming(Incoming::Disc { name: "loose".into(), maps: vec![disc_map("/maps/a.map"), disc_map("/maps/b.map")], executable: 0, fonts: vec![] });
        assert!(s.editor().start().menu.is_none());
    }

    #[test]
    fn a_package_that_is_picked_or_dropped_is_no_picture_or_sound() {
        let mut s = WebStudio::new();
        s.incoming(Incoming::File { name: "mine.h2pkg".into(), bytes: Vec::new() });
        s.incoming(Incoming::Dropped { name: "Theirs.H2PKG".into(), bytes: Vec::new() });
        s.incoming(Incoming::Dropped { name: "beep.wav".into(), bytes: Vec::new() });
        assert_eq!(s.editor().packages, ["mine.h2pkg", "Theirs.H2PKG"]);
    }

    #[test]
    fn the_buildings_of_a_level_come_after_word_of_how_far_they_are() {
        let mut s = WebStudio::new();
        let level = || "05a_deltaapproach".to_owned();
        s.incoming(Incoming::Cutting { level: level(), doing: "Finding its structures".into(), done: 1, of: 3 });
        s.incoming(Incoming::Cut { level: level(), got: Ok(Cut { bytes: vec![0; 5], kept: false, unkept: None }) });
        s.incoming(Incoming::Cut { level: level(), got: Err("the disc is not open".into()) });
        let said: Vec<&str> = s.editor().said.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(
            said,
            [
                "05a_deltaapproach: Finding its structures, 1 of 3",
                "05a_deltaapproach: 5 bytes",
                "05a_deltaapproach: the disc is not open"
            ]
        );
        assert_eq!(cut_too_big("one", 64 << 20, 512 << 20), None);
        assert!(cut_too_big("one", 65 << 20, 512 << 20).unwrap().contains("the most is 64 MiB"));
    }

    #[test]
    fn the_structures_of_a_level_come_after_word_of_how_far_they_are() {
        let mut s = WebStudio::new();
        let level = || "lockout".to_owned();
        s.incoming(Incoming::StructuresCutting { level: level(), doing: "Cutting".into(), done: 1, of: 3 });
        let files = ["structures/tower.h2s", "pictures/tower.png"].map(|path| (path.to_owned(), vec![0; 5])).into();
        s.incoming(Incoming::StructuresCut { level: level(), got: Ok(Structures { files, kept: false, unkept: None }) });
        s.incoming(Incoming::StructuresCut { level: level(), got: Err("the disc is not open".into()) });
        let said: Vec<&str> = s.editor().said.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(said, ["lockout: Cutting, 1 of 3", "lockout: 2 files", "lockout: the disc is not open"]);
    }

    #[test]
    fn the_structures_of_every_level_share_an_eighth_of_the_memory() {
        assert_eq!(structures_too_big("one", 32 << 20, 32 << 20, 512 << 20), None);
        let why = structures_too_big("one", 33 << 20, 32 << 20, 512 << 20).unwrap();
        assert!(why.contains("33 MiB") && why.contains("room for 32 MiB"), "{why}");
        assert!(structures_too_big("one", 1, 65 << 20, 512 << 20).unwrap().contains("room for 0 MiB"));
    }

    #[test]
    fn the_lists_of_the_maps_come_one_after_another_and_then_word_of_the_end() {
        let mut s = WebStudio::new();
        let map = || "lockout.map".to_owned();
        s.incoming(Incoming::Listing { map: map(), done: 0, of: 2 });
        s.incoming(Incoming::Listed { map: map(), got: Ok(vec![0; 3]) });
        s.incoming(Incoming::Listed { map: map(), got: Err("it is cut short".into()) });
        s.incoming(Incoming::Lists { missing: 0, of: 2, failed: vec!["shared.map: no".into()], unkept: None });
        let said: Vec<&str> = s.editor().said.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(said, ["lockout.map: 0 of 2", "lockout.map: a list of 3 bytes", "lockout.map: it is cut short", "0 of 2 are to be read, and 1 failed"]);
        assert_eq!(list_too_big(4 << 20, 256 << 20), None);
        assert!(list_too_big((4 << 20) + 1, 256 << 20).unwrap().contains("the most is 4 MiB"));
    }

    #[test]
    fn a_bad_buffer_opens_nothing() {
        let mut s = WebStudio::new();
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: b"nope".to_vec(), laid: false });
        assert_eq!(s.file(), None);
        // Ranges whose map does not fit the container they name.
        let mut cut = h2_web::ranges::Ranges::decode(&sent(&tiny())).unwrap();
        cut.len += 0x1000;
        s.incoming(Incoming::Opened { file: "tiny.map".into(), ranges: cut.encode(), laid: false });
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
        for memory in [small, large, 1024 * MIB] {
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
    fn a_file_that_does_not_fit_beside_the_map_is_refused() {
        assert_eq!(file_too_big("a.wav", 16 << 20, 256 << 20), None);
        let why = file_too_big("a.wav", (16 << 20) + 1, 256 << 20).unwrap();
        assert!(why.contains("17 MiB") && why.contains("16 MiB"), "{why}");
    }

    #[test]
    fn a_map_left_with_edits_says_which_are_lost_and_which_are_offered_again() {
        let said = |unsaved| left_behind("zanzibar.map", "/maps/lockout.map", unsaved);
        assert_eq!(said(Unsaved::default()), None);
        let placed = said(Unsaved { placed: true, ..Unsaved::default() }).unwrap();
        assert!(placed.contains("lost: what you placed") && !placed.contains("offered"), "{placed}");
        let tags = said(Unsaved { tags: true, ..Unsaved::default() }).unwrap();
        assert!(tags.contains("offered when it opens again") && !tags.contains("lost"), "{tags}");
        // A mesh, a clip, a mouth and a cinematic are no part of a draft: their edits go with the page.
        let all = said(Unsaved { placed: true, made: true, shapes: true, clips: true, mouths: true, cinematics: true, tags: true, ..Unsaved::default() }).unwrap();
        assert!(all.contains("lost: what you placed, the tags you made, the shapes you changed, the clips you changed, the mouths you drew, the cinematics you changed"), "{all}");
        assert!(all.contains("offered when it opens again"), "{all}");
        let setup = said(Unsaved { setup: true, ..Unsaved::default() }).unwrap();
        assert!(setup.contains("lost: the Firefight or Siege setup"), "{setup}");
    }

    #[test]
    fn the_patched_copy_has_its_own_name() {
        assert_eq!(edited_name("zanzibar.map"), "zanzibar.edited.map");
        assert_eq!(edited_name("lockout"), "lockout.edited.map");
    }

    #[test]
    fn every_gated_part_says_why_and_what_instead() {
        assert!(!GATED.is_empty());
        for g in GATED {
            assert!(!g.why.is_empty() && !g.instead.is_empty(), "{}", g.name);
            assert_eq!(find(g.name).map(|f| f.name), Some(g.name));
        }
    }

    #[test]
    fn a_page_the_browser_has_not_got_has_a_row() {
        use crate::app::shell::LinkPage::{self, *};
        for page in [Vr, Session, Rendering, Objects, Profiler, Devices, Extract, Films, Make, GenerateLightmaps, Training, GettingReady] {
            assert!(of_page(page).is_some(), "{page:?} says nothing of why it is not there");
        }
        for page in [Settings, Strings] {
            assert_eq!(of_page(page), None);
        }
        assert_eq!(LinkPage::from_key(Strings.key()), Some(Strings));
        assert!(find("Words typed over a menu or a HUD of the game").is_none());
    }
}
