use super::*;

fn level(name: &str, kind: Kind) -> Level {
    Level { name: name.into(), kind }
}

fn scanned(map: &str, bsp: u16, bundle: Bundle) -> Scanned {
    Scanned { map: map.into(), bsp, bundle }
}

fn item(map: &str, bsp: u16) -> Item {
    Item::bake(map, bsp)
}

/// The first BSP baking now.
fn cur(run: &Run) -> Item {
    run.current.first().expect("a bake runs").item.clone()
}

fn import(map: &str) -> Import {
    Import { map: map.into(), label: "Invented lighting".into() }
}

/// An invented game's converted levels: `maps` with their import state.
struct Invented {
    name: &'static str,
    maps: Vec<(&'static str, ImportState)>,
}

impl ImportSource for Invented {
    fn name(&self) -> &'static str {
        self.name
    }
    fn label(&self) -> &'static str {
        "Invented lighting"
    }
    fn maps(&self, _: &Path) -> Vec<String> {
        self.maps.iter().map(|(m, _)| (*m).to_owned()).collect()
    }
    fn state(&self, _: &Path, map: &str) -> ImportState {
        self.maps.iter().find(|(m, _)| *m == map).map_or(ImportState::Missing, |(_, s)| *s)
    }
    fn import_args(&self, map: &str, _: &Path, data: &Path) -> Vec<OsString> {
        vec!["import".into(), "invented".into(), "--map".into(), map.into(), "--lightmaps-only".into(), "--data".into(), data.into()]
    }
    fn import_hash(&self, _: &Path, _: u16, _: u32) -> Option<content_hash::Sha256> {
        None
    }
}

fn invented() -> Vec<Arc<dyn ImportSource>> {
    vec![Arc::new(Invented {
        name: "invented",
        maps: vec![("zeta", ImportState::Missing), ("alpha", ImportState::Current), ("mid", ImportState::Missing)],
    })]
}

fn disc() -> Vec<Level> {
    // As a directory lists them: in no order.
    vec![
        level("zanzibar", Kind::Multiplayer),
        level("03a_oldmombasa", Kind::Campaign),
        level("shared", Kind::Multiplayer),
        level("ascension", Kind::Multiplayer),
        level("single_player_shared", Kind::Campaign),
        level("01a_tutorial", Kind::Campaign),
        level("my_map", Kind::Multiplayer),
        level("cyclotron", Kind::Multiplayer),
        level("08a_deltacliffs", Kind::Campaign),
        level("07b_forerunnership", Kind::Campaign),
    ]
}

fn listed(map: &str, name: &str, kind: Kind) -> Listed {
    Listed { map: map.into(), name: name.into(), kind }
}

/// An invented levels list, in its own order (not by name): a map it names
/// that the disc lacks is never planned.
fn list() -> Vec<Listed> {
    vec![
        listed("cyclotron", "Ivory Tower", Kind::Multiplayer),
        listed("ascension", "Ascension", Kind::Multiplayer),
        listed("zanzibar", "Zanzibar", Kind::Multiplayer),
        listed("lockout", "Lockout", Kind::Multiplayer),
        listed("01a_tutorial", "The Armory", Kind::Campaign),
        listed("03a_oldmombasa", "Outskirts", Kind::Campaign),
        listed("08a_deltacliffs", "Uprising", Kind::Campaign),
        listed("07b_forerunnership", "High Charity", Kind::Campaign),
        listed("08b_deltacontrol", "The Great Journey", Kind::Campaign),
    ]
}

/// The loaded map first, then multiplayer, then the campaign, each in the
/// levels list's order; a map the list does not name after all of them by
/// stem, and returned to be logged; the shared maps are never taken.
#[test]
fn the_order_is_the_loaded_map_then_multiplayer_then_campaign() {
    let mut d = disc();
    d.push(level("b_custom", Kind::Campaign));
    let (maps, unlisted) = order(&d, &list(), None);
    assert_eq!(
        maps,
        [
            "cyclotron", "ascension", "zanzibar", "01a_tutorial", "03a_oldmombasa", "08a_deltacliffs", "07b_forerunnership", "b_custom",
            "my_map"
        ]
    );
    assert_eq!(unlisted, ["b_custom", "my_map"]);
    let (playing, _) = order(&d, &list(), Some("03A_OldMombasa"));
    assert_eq!(playing[..2], ["03a_oldmombasa", "cyclotron"]);
    assert_eq!(playing.len(), maps.len());
    assert_eq!(order(&d, &list(), Some("mainmenu")), order(&d, &list(), None), "the menu's map is not a level");
    let mut twice = disc();
    twice.push(level("ASCENSION", Kind::Multiplayer));
    assert_eq!(order(&twice, &list(), None).0.iter().filter(|m| m.eq_ignore_ascii_case("ascension")).count(), 1);
    // No list read: every map is unlisted, by stem.
    let (bare, unlisted) = order(&disc(), &[], None);
    assert_eq!(bare, unlisted);
    assert_eq!(bare[0], "01a_tutorial");
}

/// Only the player's `h2 play` rebuilds on its own; the variable turns it
/// on or off anywhere.
#[test]
fn only_the_players_launch_rebuilds_unless_asked() {
    assert!(opted_in(true, false, None));
    assert!(!opted_in(false, false, None), "h2 serve, h2 run");
    assert!(!opted_in(true, true, None), "a lab job");
    assert!(opted_in(false, false, Some("on")));
    assert!(opted_in(true, true, Some(" ON ")));
    assert!(!opted_in(true, false, Some("off")));
    assert!(!opted_in(false, false, Some("")));
}

/// Only the missing BSPs are planned, in the maps' order and then by BSP;
/// every bundle current plans nothing; a map the scan did not read (no
/// lightmap BSP) plans nothing.
#[test]
fn the_plan_takes_the_missing_bsps_and_nothing_when_all_are_current() {
    let maps: Vec<String> = ["03a_oldmombasa", "ascension", "zanzibar", "my_map"].map(String::from).into();
    let scan = [
        scanned("ascension", 0, Bundle::Current),
        scanned("zanzibar", 0, Bundle::Missing),
        scanned("03a_oldmombasa", 1, Bundle::Missing),
        scanned("03a_oldmombasa", 0, Bundle::Missing),
        scanned("03a_oldmombasa", 2, Bundle::Current),
    ];
    assert_eq!(plan(true, &maps, &scan, &[]), [item("03a_oldmombasa", 0), item("03a_oldmombasa", 1), item("zanzibar", 0)]);
    let fresh = [scanned("ascension", 0, Bundle::Current), scanned("zanzibar", 0, Bundle::Current)];
    assert!(plan(true, &maps, &fresh, &[]).is_empty(), "nothing stale: nothing runs");
    assert!(plan(true, &maps, &[], &[]).is_empty());
}

/// The setting off plans nothing, whatever is missing.
#[test]
fn the_setting_off_plans_nothing() {
    let maps = vec!["zanzibar".to_owned()];
    assert!(plan(false, &maps, &[scanned("zanzibar", 0, Bundle::Missing)], &[import("zanzibar")]).is_empty());
}

/// A bundle stands for the recipe's bake when its tier is the bake's or
/// higher and its live bounce is its own; a progressive bake's Preview (a
/// run stopped part way) or no bundle at all bakes again.
#[test]
fn a_bundle_a_stopped_bake_left_is_baked_again() {
    assert!(keeps(Some("standard"), true, Tier::Standard));
    assert!(keeps(Some("final"), true, Tier::Standard), "a higher tier stands");
    assert!(keeps(Some("standard"), true, Tier::Preview), "Preview keeps the Standard that replaces it");
    assert!(!keeps(Some("preview"), true, Tier::Preview), "the progressive bake stopped after its preview");
    assert!(!keeps(Some("standard"), false, Tier::Standard), "no live bounce of its own beside it");
    assert!(!keeps(None, true, Tier::Standard), "none, or none that reads");
    assert!(!keeps(Some("standard"), true, Tier::Final));
    assert!(!keeps(Some("import"), true, Tier::Draft), "another game's import is not our bake");
}

/// Menus take most of the GPU in small pieces and loads all of it; a
/// level, played or in a cutscene, none: a bake running when a level
/// starts stops, is queued first, and starts again in the menus.
#[test]
fn the_share_follows_the_game_phase_and_levels_wait() {
    assert_eq!(share_for(Phase::Menu), Some(Share::Menu));
    assert_eq!(share_for(Phase::Loading), Some(Share::Full));
    assert_eq!(share_for(Phase::Playing), None);
    assert_eq!(share_for(Phase::Cinematic), None);
    let mut run = Run::new(vec![item("ascension", 0), item("ascension", 1)]);
    assert_eq!(run.next(Phase::Menu, 0.0), Some((item("ascension", 0), Share::Menu)));
    assert!(!run.restart_due(Phase::Menu) && !run.restart_due(Phase::Loading));
    assert!(run.restart_due(Phase::Playing) && run.restart_due(Phase::Cinematic));
    assert!(!run.ended(&cur(&run), Outcome::Stopped, 5.0), "stopped: no map finished");
    assert_eq!(run.queue.front(), Some(&item("ascension", 0)), "the stopped BSP is next again");
    assert_eq!(run.next(Phase::Playing, 5.0), None, "nothing bakes in a level");
    assert_eq!(run.next(Phase::Cinematic, 5.0), None);
    assert_eq!(run.next(Phase::Loading, 5.0), Some((item("ascension", 0), Share::Full)));
    assert_eq!(run.next(Phase::Loading, 5.0), None, "one at a time");
    run.ended(&cur(&run), Outcome::Baked, 50.0);
    assert_eq!(run.next(Phase::Menu, 50.0), Some((item("ascension", 1), Share::Menu)), "the next BSP takes the menu's share");
}

/// The time left counts the BSPs after the current one at the speed of
/// the share they will get: the menu's while a level waits, not a load's.
#[test]
fn the_time_left_counts_the_rest_at_the_menu_share() {
    let mut run = Run::new(vec![item("04a_gasgiant", 0), item("lockout", 0), item("ascension", 0)]);
    run.phase = Phase::Loading;
    assert_eq!(run.next(Phase::Loading, 0.0), Some((item("04a_gasgiant", 0), Share::Full)));
    run.ended(&cur(&run), Outcome::Baked, 20.0);
    run.phase = Phase::Menu;
    assert_eq!(run.next(Phase::Menu, 20.0), Some((item("lockout", 0), Share::Menu)));
    run.progress(&cur(&run), 0.5, Some(50));
    assert_eq!(run.seconds_left(), Some(50 + 100 / 2), "the next at this menu bake's 100 s shared by the two slots, not the full one's 20 s");
    run.phase = Phase::Playing;
    assert_eq!(run.seconds_left(), Some(50 + 100 / 2), "a level waits for the menus: still the menu's speed");
    run.ended(&cur(&run), Outcome::Baked, 120.0);
    assert_eq!(run.seconds_left(), Some(100 / 2), "none baking: the rest at the menu bakes' mean, over two slots");
}

/// Progress across the BSPs: the ended ones and the current one's part;
/// the time left is the current one's and the rest at the baked ones'
/// mean; a map finishes with its last BSP; failures count as ended.
#[test]
fn progress_adds_up_across_the_bsps() {
    let mut run = Run::new(vec![item("lockout", 0), item("ascension", 0), item("ascension", 1), item("zanzibar", 0)]);
    run.names = list();
    assert_eq!((run.total, run.maps.len(), run.percent()), (4, 3, 0));
    assert_eq!(run.seconds_left(), None, "nothing said yet");
    run.next(Phase::Menu, 0.0);
    assert_eq!(run.map_at(), Some((1, "lockout")));
    run.progress(&cur(&run), 0.5, Some(60));
    assert_eq!(run.percent(), 12, "half of one of four");
    // Before any has ended, each BSP after is taken as long as this one: 120 s.
    assert_eq!(run.seconds_left(), Some(60 + 3 * 120 / 2));
    assert!(run.ended(&cur(&run), Outcome::Baked, 100.0), "lockout's only BSP: the map finished");
    run.next(Phase::Menu, 100.0);
    assert_eq!(run.map_at(), Some((2, "ascension")));
    run.progress(&cur(&run), 0.25, Some(30));
    // The rest at the mean of the baked: 100 s each, two after this.
    assert_eq!(run.seconds_left(), Some(30 + 2 * 100 / 2));
    assert!(!run.ended(&cur(&run), Outcome::Failed("no GPU".into()), 130.0), "ascension has a BSP left");
    run.next(Phase::Menu, 130.0);
    assert!(run.ended(&cur(&run), Outcome::Baked, 230.0));
    assert_eq!((run.done, run.maps_finished, run.failed.len()), (3, 2, 1));
    assert_eq!(run.percent(), 75);
    let v = run.json();
    assert_eq!(v["bsps_done"], 3);
    assert_eq!(v["bsps_total"], 4);
    assert_eq!(v["state"], "running");
    assert_eq!(v["failed"][0]["map"], "ascension");
    run.next(Phase::Menu, 230.0);
    assert_eq!(run.json()["map_name"], "Zanzibar");
    run.ended(&cur(&run), Outcome::Baked, 300.0);
    assert!(run.finished());
    assert_eq!((run.percent(), run.seconds_left()), (100, Some(0)));
    assert_eq!(run.json()["state"], "done");
}

/// A run stopped part way resumes at the next launch from the scan, and
/// within a run a stopped BSP is queued first; loading a map brings its
/// BSPs to the front.
#[test]
fn a_killed_run_resumes_and_a_loaded_map_goes_first() {
    // The first launch baked ascension 0, then was killed during ascension 1,
    // which left only its progressive preview.
    let maps: Vec<String> = ["ascension", "zanzibar"].map(String::from).into();
    let held = |tier: Option<&str>| if keeps(tier, true, Tier::Preview) { Bundle::Current } else { Bundle::Missing };
    let scan = [
        scanned("ascension", 0, held(Some("standard"))),
        scanned("ascension", 1, held(Some("preview"))),
        scanned("zanzibar", 0, held(None)),
    ];
    let mut run = Run::new(plan(true, &maps, &scan, &[]));
    assert_eq!(run.queue, [item("ascension", 1), item("zanzibar", 0)]);
    run.prefer("ZANZIBAR");
    assert_eq!(run.queue, [item("zanzibar", 0), item("ascension", 1)]);
    run.paused = true;
    assert_eq!(run.next(Phase::Menu, 0.0), None, "paused: nothing starts");
    assert_eq!(run.json()["state"], "paused");
    run.paused = false;
    assert!(run.next(Phase::Menu, 0.0).is_some());
}

/// The card: the title, the reason in lines, the bar, "Map n of N", the
/// time left and Pause or Resume; none once the run has finished.
#[test]
fn the_card_says_why_where_and_how_long() {
    let mut run = Run::new(vec![item("03a_oldmombasa", 0), item("zanzibar", 0)]);
    run.names = list();
    run.next(Phase::Menu, 0.0);
    run.next(Phase::Menu, 0.0);
    assert_eq!(run.current.len(), 2, "both bake at once in the menus");
    run.progress(&item("03a_oldmombasa", 0), 0.5, Some(200));
    run.progress(&item("zanzibar", 0), 0.5, Some(150));
    let c = card(&run).unwrap();
    assert_eq!(c.title, "Updating lighting");
    assert_eq!(c.why.join(" "), WHY.split_whitespace().collect::<Vec<_>>().join(" "));
    assert!(c.why.iter().all(|l| l.chars().count() <= CARD_WRAP));
    assert_eq!(c.map_line, "Map 1 of 2: Outskirts");
    assert_eq!(c.time_line, "About 4 minutes left", "the longer of the two");
    assert_eq!(c.prompt, "Pause");
    assert!((c.bar - 0.5).abs() < 1e-6);
    run.paused = true;
    let c = card(&run).unwrap();
    assert_eq!((c.time_line.as_str(), c.prompt.as_str()), ("Paused", "Resume"));
    run.paused = false;
    run.ended(&cur(&run), Outcome::Baked, 400.0);
    run.next(Phase::Menu, 400.0);
    run.ended(&cur(&run), Outcome::Baked, 800.0);
    assert!(card(&run).is_none());
    assert_eq!(time_left(Some(30)), "Less than a minute left");
    assert_eq!(time_left(Some(61)), "About 2 minutes left");
    assert_eq!(time_left(Some(3 * 3600)), "About 3 hours left");
    assert_eq!(time_left(None), "Working out the time left");
    assert_eq!(display_name("cyclotron", &list()), "Ivory Tower");
    assert_eq!(display_name("my_map", &list()), "my_map", "unlisted: its stem");
}

/// The corner line: shown when a level starts and when a map finishes,
/// fading out; never in a cutscene or the menus while running; "Lighting
/// updated" once at the end.
#[test]
fn the_corner_line_comes_and_goes() {
    let mut c = Corner::default();
    assert_eq!(c.tick(0.0, Phase::Menu, 10, 0, false), None, "the menus have the card");
    assert_eq!(c.tick(1.0, Phase::Loading, 10, 0, false), None);
    let l = c.tick(2.0, Phase::Playing, 34, 0, false).unwrap();
    assert_eq!((l.text.as_str(), l.alpha), ("Updating lighting 34%, waiting for the menus", 1.0));
    let fading = c.tick(2.0 + SHOW_SECONDS - FADE_SECONDS / 2.0, Phase::Playing, 34, 0, false).unwrap();
    assert!((fading.alpha - 0.5).abs() < 1e-3, "{}", fading.alpha);
    assert_eq!(c.tick(2.0 + SHOW_SECONDS, Phase::Playing, 35, 0, false), None, "gone");
    assert_eq!(c.tick(20.0, Phase::Playing, 40, 0, false), None, "and stays gone");
    // A map finishes during a cutscene: nothing until it ends.
    assert_eq!(c.tick(30.0, Phase::Cinematic, 50, 1, false), None);
    assert_eq!(c.tick(31.0, Phase::Cinematic, 50, 1, false), None);
    let l = c.tick(32.0, Phase::Playing, 50, 1, false).unwrap();
    assert_eq!(l.text, "Updating lighting 50%, waiting for the menus");
    assert_eq!(c.tick(33.0, Phase::Cinematic, 50, 1, false), None, "hidden in a cutscene");
    // Back from a cutscene is not a level start.
    assert_eq!(c.tick(40.0, Phase::Playing, 55, 1, false), None);
    // The end: once, then nothing.
    let l = c.tick(50.0, Phase::Playing, 100, 3, true).unwrap();
    assert_eq!(l.text, "Lighting updated");
    assert_eq!(c.tick(50.0 + SHOW_SECONDS + 0.1, Phase::Playing, 100, 3, true), None);
    assert_eq!(c.tick(80.0, Phase::Menu, 100, 3, true), None);
    assert_eq!(c.tick(90.0, Phase::Playing, 100, 3, true), None);
    // Ending in the menus says it there.
    let mut m = Corner::default();
    assert_eq!(m.tick(0.0, Phase::Menu, 100, 2, true).map(|l| l.text), Some("Lighting updated".into()));
}

/// A converted level whose import is missing or outdated is imported before
/// its BSPs bake; a current one plans only its own missing bakes, and a
/// map with nothing stale plans nothing.
#[test]
fn a_stale_import_is_planned_before_its_bakes_and_a_current_one_is_not() {
    let sources = invented();
    let conv = converted(&sources, Path::new("data"));
    let maps = with_converted(vec!["zanzibar".to_owned()], &conv);
    let scan = [
        scanned("zanzibar", 0, Bundle::Missing),
        scanned("alpha", 0, Bundle::Missing),
        scanned("zeta", 0, Bundle::Missing),
        scanned("zeta", 1, Bundle::Missing),
    ];
    let planned = plan(true, &maps, &scan, &imports_needed(&conv));
    assert_eq!(
        planned,
        [
            item("zanzibar", 0),
            item("alpha", 0),
            Item::import("mid", "Invented lighting"),
            Item::import("zeta", "Invented lighting"),
            item("zeta", 0),
            item("zeta", 1),
        ],
        "alpha's import is current: only its bake; mid and zeta import first, then bake"
    );
    let current = [Converted { state: ImportState::Current, ..conv[0].clone() }];
    assert!(imports_needed(&current).is_empty());
    assert!(plan(true, &["alpha".to_owned()], &[scanned("alpha", 0, Bundle::Current)], &imports_needed(&current)).is_empty());
}

/// Converted levels come after the disc's maps, by name, though the levels
/// list does not name them, and a disc map of the same name is not doubled.
#[test]
fn converted_levels_follow_the_disc_maps_by_name() {
    let conv = converted(&invented(), Path::new("data"));
    assert_eq!(conv.iter().map(|c| c.map.as_str()).collect::<Vec<_>>(), ["alpha", "mid", "zeta"]);
    let maps = with_converted(["zanzibar", "MID"].map(String::from).into(), &conv);
    assert_eq!(maps, ["zanzibar", "MID", "alpha", "zeta"]);
}

/// The registry keeps each source once, by name, and hands them back.
#[test]
fn the_import_registry_takes_a_source_once() {
    let before = import_sources().len();
    register_import_source(Arc::new(Invented { name: "invented-registry", maps: vec![("beta", ImportState::Current)] }));
    register_import_source(Arc::new(Invented { name: "invented-registry", maps: vec![] }));
    let all = import_sources();
    assert_eq!(all.len(), before + 1);
    let mine = all.iter().find(|s| s.name() == "invented-registry").unwrap();
    assert_eq!(mine.maps(Path::new("data")), ["beta"]);
    let args = mine.import_args("beta", Path::new("disc"), Path::new("data"));
    assert!(args.iter().any(|a| a == "--lightmaps-only"));
}

/// The card says a level's lighting is importing while its import runs; the
/// bakes the import finds are queued after it and counted.
#[test]
fn the_card_says_importing_and_the_import_adds_its_bakes() {
    let mut run = Run::new(vec![item("zanzibar", 0), Item::import("guardian", "Halo 3 lighting")]);
    run.names = vec![listed("guardian", "Guardian", Kind::Multiplayer)];
    run.next(Phase::Menu, 0.0);
    run.ended(&cur(&run), Outcome::Baked, 1.0);
    let (it, _) = run.next(Phase::Menu, 1.0).unwrap();
    assert!(it.is_import());
    assert_eq!(card(&run).unwrap().map_line, "Map 2 of 2: Guardian (importing Halo 3 lighting)");
    assert!(!run.restart_due(Phase::Playing), "an import is not restarted for a level");
    run.extend(vec![item("guardian", 0), item("guardian", 1), item("guardian", 0)]);
    assert_eq!(run.total, 4, "the duplicate is not counted twice");
    assert!(!run.ended(&cur(&run), Outcome::Baked, 5.0), "the map has its bakes still queued");
    assert_eq!(run.json()["queued"][0]["import"], false);
    run.next(Phase::Menu, 5.0);
    assert_eq!(card(&run).unwrap().map_line, "Map 2 of 2: Guardian");
}

/// Two BSPs bake at once in the menus, one while a level loads, none in a
/// level; an import is alone and nothing starts behind it.
#[test]
fn two_bake_in_the_menus_one_while_loading_none_in_a_level() {
    assert_eq!((slots_for(Phase::Menu), slots_for(Phase::Loading)), (MENU_SLOTS, 1));
    assert_eq!((slots_for(Phase::Playing), slots_for(Phase::Cinematic)), (0, 0));
    let items = || vec![item("ascension", 0), item("ascension", 1), item("zanzibar", 0), item("zanzibar", 1)];
    let mut run = Run::new(items());
    assert_eq!(run.next(Phase::Menu, 0.0), Some((item("ascension", 0), Share::Menu)));
    assert_eq!(run.next(Phase::Menu, 0.0), Some((item("ascension", 1), Share::Menu)), "two BSPs of one map bake together");
    assert_eq!(run.next(Phase::Menu, 0.0), None, "the menu's two slots are full");
    assert_eq!(run.current.len(), 2);
    // A load adds none while two run, and one starts once they have ended.
    assert_eq!(run.next(Phase::Loading, 1.0), None);
    run.ended(&item("ascension", 0), Outcome::Baked, 40.0);
    assert_eq!(run.next(Phase::Loading, 40.0), None, "one baking fills a load's slot");
    run.ended(&item("ascension", 1), Outcome::Baked, 41.0);
    assert_eq!(run.next(Phase::Loading, 41.0), Some((item("zanzibar", 0), Share::Full)));
    assert_eq!(run.next(Phase::Loading, 41.0), None, "one at a time while loading");
    assert_eq!(run.next(Phase::Playing, 41.0), None, "none in a level");
    run.ended(&item("zanzibar", 0), Outcome::Baked, 50.0);
    assert_eq!(run.next(Phase::Cinematic, 50.0), None);
    // An import waits for the bakes to end, then runs alone.
    let mut run = Run::new(vec![item("a", 0), Item::import("guardian", "Halo 3 lighting"), item("b", 0), item("c", 0)]);
    assert!(run.next(Phase::Menu, 0.0).is_some());
    assert_eq!(run.next(Phase::Menu, 0.0), None, "the import is next and waits for the bake");
    run.ended(&item("a", 0), Outcome::Baked, 1.0);
    assert!(run.next(Phase::Menu, 1.0).is_some_and(|(i, _)| i.is_import()));
    assert_eq!(run.next(Phase::Menu, 1.0), None, "nothing starts beside an import");
    run.ended(&Item::import("guardian", "Halo 3 lighting"), Outcome::Baked, 2.0);
    assert!(run.next(Phase::Menu, 2.0).is_some() && run.next(Phase::Menu, 2.0).is_some(), "two bakes after it");
    // Paused: nothing starts.
    let mut run = Run::new(items());
    run.paused = true;
    assert_eq!(run.next(Phase::Menu, 0.0), None);
}

/// A level starting stops both bakes: each is queued first again, in the
/// order they started, ahead of the BSPs that never started, whichever
/// ends first.
#[test]
fn a_level_stops_both_and_they_are_queued_first_in_order() {
    for stop_first in [0, 1] {
        let mut run = Run::new(vec![item("ascension", 0), item("ascension", 1), item("zanzibar", 0)]);
        run.next(Phase::Menu, 0.0);
        run.next(Phase::Menu, 0.0);
        assert!(!run.restart_due(Phase::Menu) && !run.restart_due(Phase::Loading));
        assert!(run.restart_due(Phase::Playing) && run.restart_due(Phase::Cinematic));
        let order = if stop_first == 0 { [0, 1] } else { [1, 0] };
        for b in order {
            assert!(!run.ended(&item("ascension", b), Outcome::Stopped, 5.0));
        }
        assert!(run.current.is_empty() && !run.finished());
        assert_eq!(run.queue, [item("ascension", 0), item("ascension", 1), item("zanzibar", 0)], "stopped first, in start order");
        assert_eq!((run.done, run.maps_finished), (0, 0), "a stopped bake has not ended");
        assert_eq!(run.next(Phase::Playing, 6.0), None, "nothing starts in a level");
        assert_eq!(run.next(Phase::Menu, 60.0), Some((item("ascension", 0), Share::Menu)), "back in the menus: the first again");
        assert_eq!(run.next(Phase::Menu, 60.0), Some((item("ascension", 1), Share::Menu)));
    }
    // An import carries on in a level.
    let mut run = Run::new(vec![Item::import("guardian", "Halo 3 lighting")]);
    run.next(Phase::Menu, 0.0);
    assert!(!run.restart_due(Phase::Playing));
}

/// The estimate with two baking: the longer of their times left, and the
/// queue at the mean time shared by the two; the card names the first and
/// the bar adds both parts; `lighting.state` lists both.
#[test]
fn the_estimate_with_two_baking_shares_the_queue_between_them() {
    let items: Vec<Item> = (0..6).map(|b| item("ascension", b)).collect();
    let mut run = Run::new(items);
    run.next(Phase::Menu, 0.0);
    run.next(Phase::Menu, 0.0);
    assert_eq!(run.seconds_left(), None, "nothing said yet");
    run.progress(&item("ascension", 0), 0.5, Some(30));
    assert_eq!(run.seconds_left(), None, "one of them has not said");
    run.progress(&item("ascension", 1), 0.25, Some(90));
    // Each BSP after (four queued) takes 30 s / 0.5 = 60 s from the first's
    // estimate, two at a time: the longer left, 90 s, and 4 * 60 / 2.
    assert_eq!(run.seconds_left(), Some(90 + 4 * 60 / 2));
    assert!((run.fraction() - (0.5 + 0.25) / 6.0).abs() < 1e-6, "the parts of both");
    assert_eq!(run.map_at(), Some((1, "ascension")));
    assert_eq!(card(&run).unwrap().map_line, "Map 1 of 1: ascension");
    let v = run.json();
    assert_eq!(v["bsp"], 0);
    assert_eq!(v["baking"].as_array().map(Vec::len), Some(2));
    assert_eq!((v["baking"][1]["bsp"].clone(), v["baking"][1]["bsp_percent"].clone()), (1.into(), 25.into()));
    // Both baked: the rest at their mean, two at a time.
    run.ended(&item("ascension", 0), Outcome::Baked, 60.0);
    run.ended(&item("ascension", 1), Outcome::Baked, 80.0);
    assert_eq!(run.seconds_left(), Some(4 * 70 / 2), "the mean of 60 s and 80 s, over two slots");
    // A level up: the rest is counted at the menu's two again.
    run.phase = Phase::Playing;
    assert_eq!(run.seconds_left(), Some(4 * 70 / 2));
    // A map finishes with its last BSP, not while another of it bakes.
    let mut run = Run::new(vec![item("ascension", 0), item("ascension", 1)]);
    run.next(Phase::Menu, 0.0);
    run.next(Phase::Menu, 0.0);
    assert!(!run.ended(&item("ascension", 0), Outcome::Baked, 5.0), "the other BSP of the map still bakes");
    assert!(run.ended(&item("ascension", 1), Outcome::Baked, 6.0));
}

/// A bake that finds the disk full pauses the run with it queued first
/// again, rather than failing every BSP after it; resuming clears it.
#[test]
fn a_full_disk_pauses_the_run() {
    assert!(disk_full("write x/transport.h2gi.tmp: No space left on device (os error 28)"));
    assert!(!disk_full("the map's file is not found"));
    let mut run = Run::new(vec![item("colossus", 0), item("zanzibar", 0), item("coagulation", 0)]);
    run.names = list();
    run.next(Phase::Menu, 0.0);
    run.next(Phase::Menu, 0.0);
    assert!(!run.ended(&item("colossus", 0), Outcome::Failed("No space left on device (os error 28)".into()), 5.0));
    assert!(run.paused && run.disk_full);
    assert_eq!(run.queue.front(), Some(&item("colossus", 0)), "queued first again");
    assert!(run.failed.is_empty() && run.done == 0, "not a failure");
    assert_eq!(run.next(Phase::Menu, 6.0), None, "nothing starts while paused");
    assert_eq!(card(&run).unwrap().time_line, DISK_FULL);
    assert_eq!(run.json()["disk_full"], true);
}
