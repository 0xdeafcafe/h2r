//! The Games page as it stands (docs/apps/studio/home.md, "The Maps
//! page"): opened through the bar's Content > Games row as a user opens it,
//! drawn at 1440x900 and 1100x760 at its top, scrolled down, on each of its
//! tabs, with a search, with the pointer over a card and over Install, and
//! in its empty states. The Tags home and its library are drawn beside
//! them, with and without a tag selected. One PNG each in
//! `<temp>/studio-frame-shots/games/<name>-<w>x<h>.png`. A step that finds
//! no target is listed when every picture is written.
use super::*;
use crate::app::content_sources::Found;
use crate::app::App;
use cmd_import::{Install, Kind, Scan, Source, Unknown};

/// The window sizes (points) each state is drawn at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

const H2_CAMPAIGN: [&str; 14] = [
    "00a_introduction", "01a_tutorial", "01b_spacestation", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant", "04b_floodlab",
    "05a_deltaapproach", "05b_deltatowers", "06a_sentinelwalls", "06b_floodzone", "07a_highcharity", "07b_forerunnership", "08a_deltacliffs",
];
const H2_MULTIPLAYER: [&str; 12] = [
    "ascension", "beavercreek", "burial_mounds", "coagulation", "colossus", "cyclotron", "foundation", "headlong", "lockout", "midship", "waterworks", "zanzibar",
];
const PACK: [&str; 9] = ["containment", "deltatap", "dune", "elongation", "gemini", "relic", "terminal", "triplicate", "turf"];
const H1: [&str; 10] = ["a10", "a30", "a50", "b30", "b40", "c10", "bloodgulch", "sidewinder", "hangemhigh", "prisoner"];
const H3: [&str; 8] = ["010_jungle", "020_base", "030_outskirts", "chill", "construct", "guardian", "riverworld", "snowbound"];

/// A disc folder under `root` holding a source of every state the page
/// words: installed, out of date, new, probe failed, not supported, and
/// two files no kind matched.
fn discs(app: &mut App, root: &std::path::Path) {
    let dir = root.join("discs");
    std::fs::create_dir_all(dir.join("custom-edition")).unwrap();
    std::fs::create_dir_all(dir.join("vista")).unwrap();
    let file = |name: &str| {
        let p = dir.join(name);
        std::fs::write(&p, b"").unwrap();
        p
    };
    let names = |maps: &[&str]| maps.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let source = |kind, path: std::path::PathBuf, maps: Vec<String>, bytes| Source { kind, path, maps, bytes, mtime: 1_796_000_000 };
    let h2: Vec<&str> = H2_CAMPAIGN.iter().chain(H2_MULTIPLAYER.iter()).copied().collect();
    let sources = vec![
        source(Kind::Halo2Xbox, file("halo2.iso"), names(&h2), 4_700_000_000),
        source(Kind::MapPack, file("halo2-mappack.iso"), names(&PACK), 2_100_000_000),
        source(Kind::Halo1Xbox, file("halo1.iso"), names(&H1), 1_400_000_000),
        source(Kind::Halo1Ce, dir.join("custom-edition"), names(&["alpha_yard", "hydrolysis", "a_very_long_custom_edition_map_name"]), 96_000_000),
        source(Kind::Halo3Xbox, file("halo3.iso"), names(&H3), 7_000_000_000),
        source(Kind::Halo2Vista, dir.join("vista"), names(&["district", "uplift", "example"]), 310_000_000),
    ];
    let unknown = vec![
        Unknown { path: file("backup-2004.iso"), reason: "not a Halo disc image".into() },
        Unknown { path: file("broken.map"), reason: "the map's header is cut short".into() },
    ];
    let found = Found::for_test(dir, Scan { sources, unknown }, Vec::new())
        .with_state(Kind::Halo2Xbox, Install::UpToDate)
        .with_state(Kind::MapPack, Install::Stale)
        .with_state(Kind::Halo1Xbox, Install::New)
        .with_state(Kind::Halo1Ce, Install::Failed)
        .with_state(Kind::Halo3Xbox, Install::New);
    app.set_content_for_shot(found);
}

/// The pictures of one size, and the steps that found no target.
struct Shots {
    h: Headless,
    dir: std::path::PathBuf,
    missed: Vec<String>,
}

impl Shots {
    fn tag(&self) -> String {
        format!("{}x{}", self.h.size[0], self.h.size[1])
    }

    /// Play `step`; a miss is kept, the pictures go on.
    fn step(&mut self, app: &mut App, step: Step) {
        if let Err(e) = self.h.step(app, &step) {
            self.missed.push(format!("{} {step:?}: {e}", self.tag()));
        }
    }

    fn click(&mut self, app: &mut App, target: &str) {
        self.step(app, Step::Click(target.into(), Button::Left));
    }

    fn shot(&mut self, app: &mut App, name: &str) {
        let path = self.dir.join(format!("{name}-{}.png", self.tag()));
        self.h.screenshot(app, 6, &path).unwrap();
    }

    /// The Games page in front, through the bar's Content menu.
    fn open_games(&mut self, app: &mut App) {
        self.click(app, "##studio-bar>###bar-content");
        self.click(app, "###bar-games");
        self.step(app, Step::Wait(4));
    }

    /// The wheel over the page's tabs, `notches` down.
    fn scroll(&mut self, app: &mut App, notches: usize) {
        self.step(app, Step::Move("###home-content-tab-1".into()));
        for _ in 0..notches {
            self.step(app, Step::Wheel(-3.0));
        }
    }
}

/// Today's Games page, the Tags home and the library, at both sizes.
#[test]
fn the_games_page_and_the_tags_home_as_they_stand() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = super::frame_shots::out_dir().join("games");
    let _ = std::fs::create_dir_all(&dir);
    let mut missed = Vec::new();
    for size in SIZES {
        let Some(h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut s = Shots { h, dir: dir.clone(), missed: Vec::new() };

        // A disc folder of every state, and packages for My and Downloaded.
        let t = crate::app::shell_tests::Temp::new("games-shots");
        let data = t.0.join("data");
        crate::app::content_library_tests::write_packages(&data);
        let mut app = App::new();
        app.set_data_root(data);
        app.load_session_snapshot();
        discs(&mut app, &t.0);
        let pixels: Vec<u8> = (0..640 * 360).flat_map(|i| [(i % 640 / 3) as u8, 90, (i / 640 / 2) as u8, 255]).collect();
        let iso = t.0.join("discs/halo2.iso");
        for map in ["ascension", "lockout", "03a_oldmombasa"] {
            app.level_picture_for_test(&iso, map, crate::app::map_pack::Picture { width: 640, height: 360, rgba: pixels.clone() });
        }
        s.h.frames(&mut app, 4).unwrap();
        s.shot(&mut app, "00-get-started-before");
        // The menu row a user picks.
        s.click(&mut app, "##studio-bar>###bar-content");
        s.step(&mut app, Step::Hover("###bar-games".into()));
        s.shot(&mut app, "01-content-menu-games-row");
        s.step(&mut app, Step::Key(dear_imgui_rs::Key::Escape, 1));
        s.open_games(&mut app);
        s.shot(&mut app, "02-official-top");
        s.scroll(&mut app, 4);
        s.shot(&mut app, "03-official-scrolled");
        s.scroll(&mut app, 30);
        s.shot(&mut app, "04-official-bottom");
        s.scroll(&mut app, 0);
        s.step(&mut app, Step::Wheel(400.0));
        // The pointer over a card, over a card ick cannot open, and over
        // a source's Install.
        s.step(&mut app, Step::Hover("###content-0-ascension".into()));
        s.shot(&mut app, "05-hover-card");
        let update = format!("###content-install-{}", Kind::MapPack.source_id(&t.0.join("discs/halo2-mappack.iso")));
        s.step(&mut app, Step::Hover(update));
        s.shot(&mut app, "06-hover-update");
        s.scroll(&mut app, 30);
        s.step(&mut app, Step::Hover("###content-5-district".into()));
        s.shot(&mut app, "07-hover-card-off");
        s.scroll(&mut app, 0);
        s.step(&mut app, Step::Wheel(400.0));
        // The keyboard: Tab from the page's top, five times.
        s.step(&mut app, Step::Key(dear_imgui_rs::Key::Tab, 5));
        s.shot(&mut app, "08-tab-key-five-times");
        // The other tabs.
        s.click(&mut app, "###home-content-tab-0");
        s.shot(&mut app, "09-my-content");
        s.step(&mut app, Step::Hover("###home-level:package:my-yard".into()));
        s.shot(&mut app, "10-my-content-hover-card");
        s.click(&mut app, "###home-content-tab-2");
        s.shot(&mut app, "11-downloaded");
        s.click(&mut app, "###home-content-tab-1");
        // A search that keeps a few cards, and one that keeps none.
        s.click(&mut app, "###workspace-map-filter");
        s.step(&mut app, Step::Type("lock".into()));
        s.shot(&mut app, "12-search-lock");
        s.step(&mut app, Step::Type("zzz".into()));
        s.shot(&mut app, "13-search-no-match");
        s.click(&mut app, "###home-content-tab-0");
        s.shot(&mut app, "14-search-no-match-my-content");
        // An install in flight, and one that failed.
        let h1 = Kind::Halo1Xbox.source_id(&t.0.join("discs/halo1.iso"));
        let mut app = App::new();
        app.set_data_root(t.0.join("data-install"));
        discs(&mut app, &t.0);
        app.install_progress_for_test(crate::app::content_sources::Progress { source: h1.clone(), done: 3, total: 10, line: "Converting b30".into(), ..Default::default() });
        s.h.frames(&mut app, 3).unwrap();
        s.open_games(&mut app);
        s.scroll(&mut app, 6);
        s.shot(&mut app, "15-installing");
        app.install_for_test(&h1, Some(Err("b30: the map's tag table is cut short at 0x4f2000".into())));
        s.shot(&mut app, "16-install-failed");

        // The empty states: no disc folder, an empty one, and no packages.
        let mut app = App::new();
        app.set_data_root(t.0.join("data-empty"));
        s.h.frames(&mut app, 3).unwrap();
        s.open_games(&mut app);
        s.shot(&mut app, "17-no-disc-folder");
        s.click(&mut app, "###home-content-tab-0");
        s.shot(&mut app, "18-my-content-empty");
        s.click(&mut app, "###home-content-tab-2");
        s.shot(&mut app, "19-downloaded-empty");
        let mut app = App::new();
        app.set_data_root(t.0.join("data-empty-folder"));
        app.set_content_for_shot(Found::for_test(t.0.join("discs"), Scan::default(), Vec::new()));
        s.h.frames(&mut app, 3).unwrap();
        s.open_games(&mut app);
        s.shot(&mut app, "20-empty-disc-folder");

        // A scenario open with tags: the page over it (its "Open in ick"
        // rows), then the Tags home and its library.
        let tt = crate::app::shell_tests::Temp::new("games-shots-tags");
        let mut app = crate::app::shell_tests::app(&tt.0);
        discs(&mut app, &t.0);
        s.h.frames(&mut app, 4).unwrap();
        s.shot(&mut app, "21-scenario-open-before");
        s.open_games(&mut app);
        s.shot(&mut app, "22-games-over-a-scenario");
        s.scroll(&mut app, 40);
        s.shot(&mut app, "23-games-over-a-scenario-bottom");
        s.click(&mut app, "###workspace-home-back");
        s.shot(&mut app, "24-back-to-get-started");
        s.click(&mut app, "##studio-bar>###bar-content");
        s.step(&mut app, Step::Hover("###bar-tags".into()));
        s.shot(&mut app, "25-content-menu-tag-library-row");
        s.click(&mut app, "###bar-tags");
        s.step(&mut app, Step::Wait(4));
        s.shot(&mut app, "26-tags-home");
        app.dispatch(crate::app::Action::OpenDoc(crate::app::Doc::Tag(crate::app::shell_tests::kit_id())));
        s.shot(&mut app, "27-tag-open");
        app.show_tags_home();
        s.shot(&mut app, "28-tags-home-with-a-tag");
        // The Tags home with no tag store.
        let mut app = App::new();
        app.set_data_root(t.0.join("data-empty"));
        s.h.frames(&mut app, 3).unwrap();
        s.click(&mut app, "##studio-bar>###bar-content");
        s.click(&mut app, "###bar-tags");
        s.step(&mut app, Step::Wait(4));
        s.shot(&mut app, "29-tags-home-no-store");
        missed.append(&mut s.missed);
    }
    drop(turn);
    assert!(missed.is_empty(), "pictures written to {}; steps that found no target:\n{}", dir.display(), missed.join("\n"));
}
