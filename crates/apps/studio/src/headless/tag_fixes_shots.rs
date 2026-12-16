//! The tag page fixes as pictures, at 1440x900 and 1100x760, one PNG each
//! in `<temp>/studio-frame-shots/tag-fixes/` (`<name>-<w>x<h>.png`):
//!
//! - `peek`: the peek card open over the page (`chain_row::peek_card`);
//! - `name-text`: a 32-byte text field (`u8[32]`, as styl `name`) as one
//!   text box (`fields::row::fixed_text`);
//! - `status-data`, `status-bytes`: the status bar with a field selected,
//!   in words on Tag data, with its offset and size on Bytes;
//! - `weapon-types`: the weapon's `weapon_type` and
//!   `multiplayer_weapon_type` rows by their names;
//! - `search-list`, `search-folders`: the tag tree's `sniper` search,
//!   flat (the default) and as Folders;
//! - `hover-card`: the hover card on `sr_casing_par`.
//!
//! The tags are invented (no game data): a weapon whose layout carries the
//! fields drawn, and a repository with the sniper tags' paths. Every PNG is
//! written before the test fails; what was not found is listed together.
use super::*;

use crate::app::frame::{Link, Scope};
use crate::app::{Action, App, Doc};
use crate::script::{Button, Step};
use map::{FourCC, TagId};
use tags::registry::Registry;

/// The reference windows.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

/// The fixture's weapon (slot 2, 0x40 bytes) read with a text field and
/// the two weapon types as the definitions name them (`item.txt`).
fn registry() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup weap 0x40 align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x40
  0x0 f32 speed
  0x4 enum16 multiplayer_weapon_type values=none|ctf_flag|oddball_ball|_|juggernaut_powerup
  0x6 enum16 weapon_type values=undefined|shotgun|needler|plasma_pistol|plasma_rifle|rocket_launcher
  0x8 pad 0x8
  0x10 u8[32] name
  0x30 pad 0x10
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The weapon's bytes: no multiplayer type, the needler's weapon type and
/// the name `all`, NUL padded.
fn source() -> Vec<u8> {
    let mut b = crate::app::tag_tests::map();
    let w = scenario_edit::fixture::META_FILE + 0x1100;
    b[w + 4..w + 6].copy_from_slice(&0u16.to_le_bytes());
    b[w + 6..w + 8].copy_from_slice(&2u16.to_le_bytes());
    let mut name = b"all".to_vec();
    name.resize(32, 0);
    b[w + 0x10..w + 0x30].copy_from_slice(&name);
    b
}

fn weap() -> TagId {
    crate::app::tag_tests::weap_id()
}

fn out() -> std::path::PathBuf {
    let dir = super::frame_shots::out_dir().join("tag-fixes");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-tag-fixes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The weapon's page in front on `lens`, alone, as a hop from Here.
fn open(h: &mut Headless, app: &mut App, lens: &str) {
    app.frame.world_beside = Some(false);
    let address = app.tag_address(weap()).expect("the weapon");
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: lens.into(), selection: None, scope: Scope::Everywhere });
    h.frames(app, 2).unwrap();
    if app.front_doc() != Some(Doc::Tag(weap())) {
        app.dispatch(Action::OpenDoc(Doc::Tag(weap())));
    }
    h.frames(app, 4).unwrap();
}

pub(super) fn tag_data(h: &mut Headless, dir: &Path) -> App {
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(dir, source(), registry());
    h.frames(&mut app, 4).unwrap();
    open(h, &mut app, "data");
    app
}

/// A screenshot `name` at `size`, or why not in `missing`.
fn shot(h: &mut Headless, app: &mut App, name: &str, [w, hgt]: [f32; 2], missing: &mut Vec<String>) {
    let path = out().join(format!("{name}-{w}x{hgt}.png"));
    if let Err(e) = h.screenshot(app, 4, &path) {
        missing.push(format!("{name} {w}x{hgt}: not written: {e}"));
    }
}

/// `id` is drawn, else say so in `missing`. Checked after the shot: the
/// scene is then the frame the picture is of, a few frames past the step.
fn expect(h: &Headless, id: &str, what: &str, size: [f32; 2], missing: &mut Vec<String>) {
    if h.scene.find(id).is_err() {
        missing.push(format!("{what} {size:?}: {id} is not drawn"));
    }
}

/// The status bar says the selected row: its path in words, and on Bytes
/// its offset and size. The bar draws plain text (`ui::tags::status`), so
/// the scene holds no item for it: the row the bar is drawn from is read.
fn selected(app: &App, what: &str, bytes: bool, size: [f32; 2], missing: &mut Vec<String>) {
    let Some(s) = app.tag_views.live.selected.as_ref().filter(|s| s.tag == weap()) else {
        missing.push(format!("{what} {size:?}: no row is selected"));
        return;
    };
    if s.path.as_str() != "name" {
        missing.push(format!("{what} {size:?}: the selected row is {}, not name", s.path.as_str()));
    }
    if bytes && s.len != 32 {
        missing.push(format!("{what} {size:?}: the name's size is {}, not 32 bytes", s.len));
    }
}

/// The invented repository: the sniper tags under their retail paths, an
/// unrelated camera track, and two maps.
fn sniper_tree(data: &std::path::Path) {
    use tags::repo::store::Manifest;
    use tags::repo::{TagKey, TagRepo};
    let mut repo = TagRepo::create(data.join("tags")).unwrap();
    let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
    let sniper = [
        key(b"bitm", "effects\\bitmaps\\contrails\\sniper_contrail"),
        key(b"effe", "effects\\impact\\bullet_fast\\sniper_rifle\\impact"),
        key(b"weap", "objects\\weapons\\rifle\\sniper_rifle\\sniper_rifle"),
        key(b"prt3", "objects\\weapons\\rifle\\sniper_rifle\\sr_casing_par"),
        key(b"effe", "objects\\weapons\\rifle\\sniper_rifle\\fire_bullet"),
    ];
    let camera = key(b"trak", "camera\\biped_follow_camera");
    let (intro, tutorial) = (key(b"scnr", "scenarios\\00a_introduction"), key(b"scnr", "scenarios\\01a_tutorial"));
    for k in sniper.iter().chain([&camera, &intro, &tutorial]) {
        let p = repo.path_of(k, None);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"placeholder").unwrap();
    }
    for (map, scenario, held) in [
        ("00a_introduction", &intro, vec![camera.clone()]),
        ("01a_tutorial", &tutorial, sniper.iter().cloned().chain([camera.clone()]).collect()),
    ] {
        let mut tags: Vec<(TagKey, Option<String>)> = held.into_iter().map(|k| (k, None)).collect();
        tags.push((scenario.clone(), None));
        repo.put_manifest(
            &Manifest { map: map.to_owned(), name: map.to_owned(), scenario: Some(scenario.clone()), tags, ..Default::default() },
            b"header",
        )
        .unwrap();
    }
}

#[test]
fn the_tag_page_fixes_at_two_windows() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut missing = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        // The weapon: its Tag data, the peek, the status bar.
        let dir = temp(&format!("weapon-{}", size[0]));
        let mut app = tag_data(&mut h, &dir);
        expect(&h, "##bench-status", "the page", size, &mut missing);
        shot(&mut h, &mut app, "name-text", size, &mut missing);
        shot(&mut h, &mut app, "weapon-types", size, &mut missing);

        // A click on the Name row selects it, as a user does: the bar says
        // it in words on Tag data, with its offset and size on Bytes.
        let step = |h: &mut Headless, app: &mut App, s: Step, what: &str, missing: &mut Vec<String>| {
            if let Err(e) = h.step(app, &s) {
                missing.push(format!("{what} {size:?}: {e}"));
            }
            h.frames(app, 3).unwrap();
        };
        step(&mut h, &mut app, Step::Click("Name##label".into(), Button::Left), "select Name", &mut missing);
        shot(&mut h, &mut app, "status-data", size, &mut missing);
        selected(&app, "status on Tag data", false, size, &mut missing);
        step(&mut h, &mut app, Step::Click("##tag-tab-bytes".into(), Button::Left), "the Bytes tab", &mut missing);
        shot(&mut h, &mut app, "status-bytes", size, &mut missing);
        selected(&app, "status on Bytes", true, size, &mut missing);

        // Space with the pointer on the Name row peeks the tag in front;
        // the card stands beside the pointer.
        step(&mut h, &mut app, Step::Click("##tag-tab-data".into(), Button::Left), "the Tag data tab", &mut missing);
        step(&mut h, &mut app, Step::Hover("Name##label".into()), "hover Name", &mut missing);
        step(&mut h, &mut app, Step::Key(dear_imgui_rs::Key::Space, 1), "Space", &mut missing);
        if app.frame.peek.is_none() {
            missing.push(format!("the peek card {size:?}: Space over the Name row opened no peek"));
        }
        shot(&mut h, &mut app, "peek", size, &mut missing);
        expect(&h, "win:##studio-peek", "the peek card", size, &mut missing);
        let _ = std::fs::remove_dir_all(&dir);

        // The repository: the sniper search, flat and as Folders, and the
        // hover card on a result.
        let dir = temp(&format!("repo-{}", size[0]));
        let data = dir.join("data");
        sniper_tree(&data);
        let mut app = App::new();
        app.set_data_root(data);
        app.start_index();
        app.wait_index();
        h.frames(&mut app, 4).unwrap();
        if app.frame.library.narrow() {
            step(&mut h, &mut app, Step::Click("##tag-library-open".into(), Button::Left), "open library", &mut missing);
            expect(&h, "win:tag-library", "the library overlay", size, &mut missing);
        }
        let casing = "tag:prt3:objects\\weapons\\rifle\\sniper_rifle\\sr_casing_par";
        let typed = h
            .step(&mut app, &Step::Click("##library-text-here".into(), Button::Left))
            .and_then(|()| h.step(&mut app, &Step::Type("sniper".into())));
        if let Err(e) = typed {
            missing.push(format!("search {size:?}: {e}"));
        }
        h.frames(&mut app, 4).unwrap();
        let result = format!("###library-result-{casing}");
        expect(&h, &result, "the flat results", size, &mut missing);
        shot(&mut h, &mut app, "search-list", size, &mut missing);
        if let Err(e) = h.step(&mut app, &Step::Hover(result.clone())) {
            missing.push(format!("hover card {size:?}: {e}"));
        }
        h.frames(&mut app, 3).unwrap();
        shot(&mut h, &mut app, "hover-card", size, &mut missing);
        app.frame.tags_home.search_tree = true;
        h.mouse([size[0] - 4.0, size[1] - 4.0], false);
        h.frames(&mut app, 4).unwrap();
        expect(&h, "##lib-here-dir-objects", "the results as Folders", size, &mut missing);
        shot(&mut h, &mut app, "search-folders", size, &mut missing);
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(missing.is_empty(), "every shot is in {}; missing:\n{}", out().display(), missing.join("\n"));
}

/// The definitions name both weapon types: the rows above draw names
/// because `item.txt` gives them.
#[test]
fn the_weapon_types_are_named_in_the_definitions() {
    let text = include_str!("../../../../formats/tag-defs-data/defs/item.txt");
    for field in ["multiplayer_weapon_type", "weapon_type"] {
        let line = text.lines().find(|l| l.split_whitespace().nth(2) == Some(field)).expect(field);
        assert!(line.contains(" enum16 ") && line.contains("values="), "{line}");
    }
}
