//! A map edited after its bake, as Play and the level view run it: an
//! invented level, a one-page bundle, and the game's own pick of it.
use level_light::relight::{MapOrigin, Source, level_bake};
use level_packs::lightmap_bundle::{self, Bundle, Level as Mip, Manifest, Page, Sun, Transfer, rgb9e5_pack};
use scenario_edit::save::PreviewSnapshot;
use scenario_edit::{BlockKind, MapSource, fixture};

use super::*;
use crate::app::Action;
use crate::app::light_recipe::PackageStore;
use crate::play::testing::Temp;

struct Case {
    t: Temp,
    app: App,
}

impl Case {
    fn new(name: &str) -> Self {
        let t = Temp::new(name);
        let map = t.0.join("mistbox.map");
        std::fs::write(&map, fixture::fixture_with_textured_bsp_last()).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.light_bake.store = Box::new(PackageStore { checkout: Some(t.0.clone()) });
        app.dispatch(Action::OpenSource(map));
        assert!(app.loaded_map().is_some());
        Self { t, app }
    }

    fn data(&self) -> PathBuf {
        self.app.data_root()
    }

    fn level(&self) -> Level {
        Level { data: self.data(), checkout: Some(self.t.0.clone()), own: self.app.session.source_checksum().unwrap() }
    }

    /// A bake of the map in `file`, as `h2 lighting lightmaps` names it.
    fn bake(&self, file: &Path) -> String {
        let mut map = MapSource::file(file).open().unwrap();
        let (name, checksum) = (map.header().name.clone(), map.header().checksum);
        let structure = structure(&mut map);
        let state = level_light::lightmap_state::expected_state(&mut map, &name, structure, checksum, &self.t.0, Some(&self.data())).0.unwrap();
        let sun = Sun { sky: 0, light: 0, direction: [0.0, 0.0, 1.0], colour: [0.5, 0.4, 0.3] };
        let mut manifest = Manifest::new(&name, checksum, structure, 0, state, "draft", 1, vec![sun]);
        manifest.transfer = Some(Transfer::Linear);
        let mip = Mip { ambient: vec![rgb9e5_pack([0.25; 3]); 2], sh: [vec![[0; 4]; 2], vec![[0; 4]; 2], vec![[0; 4]; 2]], suns: vec![vec![[0, 0, 127, 127]; 2]] };
        let page = Page { index: 0, width: 2, height: 1, mips: vec![mip], shade: None };
        Bundle::halo2(manifest, vec![page]).write(&lightmap_bundle::path_for(&self.data(), &name, 0, &state)).unwrap();
        name
    }

    /// The open level with its edits, as a copy of it is written.
    fn copy(&self, name: &str) -> PathBuf {
        let session = &self.app.session;
        let snapshot = PreviewSnapshot::new(session.scenario().unwrap());
        let file = self.t.0.join(name);
        snapshot.write(session.source().unwrap(), &file).unwrap();
        file
    }

    /// Which light the game draws `file` with.
    fn drawn(&self, file: &Path) -> Source {
        let mut map = MapSource::file(file).open().unwrap();
        let structure = structure(&mut map);
        level_bake(&mut map, MapOrigin::Custom, 0, structure, &self.t.0, Some(&self.data())).chosen.source
    }
}

fn structure<R: Read + Seek>(map: &mut map::Map<R>) -> u32 {
    let bsp = tags::lighting::bsp_lightmaps(map).unwrap()[0].0;
    tags::structure::StructureRender::read_checksum(map, bsp).unwrap()
}

#[test]
fn a_level_edited_after_its_bake_is_played_with_that_bake() {
    let mut c = Case::new("light-copy");
    let unbaked = c.copy("unbaked.map");
    assert_eq!(stage(&c.level(), &unbaked), Ok(Light::None));
    let baked = c.app.session.source().unwrap().path.clone();
    let name = c.bake(&baked);
    assert_eq!(c.drawn(&baked), Source::Bundle);

    // A flag lights nothing: the bake is the copy's.
    c.app.session.add_entry(BlockKind::NetgameFlags, None).unwrap();
    let play = c.copy("play.map");
    assert_eq!(c.drawn(&play), Source::Retail, "nobody said what it is a copy of");
    assert_eq!(stage(&c.level(), &play), Ok(Light::Current));
    assert_eq!(c.drawn(&play), Source::Bundle);

    // A light is in the bake: it is drawn, and it is older.
    c.app.session.add_entry(BlockKind::LightFixtures, None).unwrap();
    let play = c.copy("play.map");
    assert_eq!(stage(&c.level(), &play), Ok(Light::Older));
    assert_eq!(c.drawn(&play), Source::Stale);
    assert_eq!(bake_lights::play_copies(&c.data(), &name).len(), 1, "one file, one note");

    // The same level saved, with one edit more: a bake of another map.
    c.app.session.add_entry(BlockKind::NetgameFlags, None).unwrap();
    let saved = c.copy("saved.map");
    assert_eq!(c.drawn(&saved), Source::Retail);
}

#[test]
fn a_level_saved_after_its_bake_is_played_with_it_until_it_is_baked_again() {
    let mut c = Case::new("light-copy-saved");
    let first = c.app.session.source().unwrap().path.clone();
    let name = c.bake(&first);
    c.app.session.add_entry(BlockKind::LightFixtures, None).unwrap();
    let saved = c.copy("saved.map");
    let level = Level { own: MapSource::file(&saved).open().unwrap().header().checksum, ..c.level() };
    c.app.session.add_entry(BlockKind::NetgameFlags, None).unwrap();
    let play = c.copy("play.map");
    let light = stage(&level, &play).unwrap();
    assert_eq!((light, c.drawn(&play), c.drawn(&saved)), (Light::Older, Source::Stale, Source::Retail));
    c.app.light_shown(&play, light);
    assert_eq!(c.app.lightmaps_stale(), Some("Out of date: the level's edits are newer. Save it, then bake"));

    // The bake of the saved level takes the place of the first one.
    std::fs::remove_dir_all(c.data().join(lightmap_bundle::DIRECTORY).join(level_packs::relight::sun_directory(&name, 0))).unwrap();
    c.bake(&saved);
    assert_eq!(c.drawn(&play), Source::Retail);
    c.app.light_copies_again(&name);
    assert_eq!((c.drawn(&play), c.drawn(&saved)), (Source::Bundle, Source::Bundle));
    assert_eq!(c.app.lightmaps_stale(), None);
}

#[test]
fn a_copy_older_than_its_light_is_said_of_the_open_level_only() {
    let mut app = App::new();
    app.set_loaded_map("mistbox");
    app.light_shown(Path::new("play.map"), Light::Older);
    assert!(app.light_shown_older());
    app.set_loaded_map("other");
    assert!(!app.light_shown_older());
    app.light_shown(Path::new("play.map"), Light::Current);
    assert!(!app.light_shown_older() && app.lightmaps_stale().is_none());
}
