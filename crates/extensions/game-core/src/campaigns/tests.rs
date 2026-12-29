use super::*;
use content::campaign_list::{FIXTURE, HALO1};
use guest_layout::memory::GuestMemory;
use guest_layout::testing::FakeGuest;

/// The fake guest as the boot's memory trait.
struct G(FakeGuest);
impl Gm for G {
    fn rd(&self, addr: u32, out: &mut [u8]) -> bool {
        self.0.read(addr, out).is_ok()
    }
    fn wr(&mut self, addr: u32, data: &[u8]) -> bool {
        self.0.write(addr, data).is_ok()
    }
}

const MATG: u32 = 0x8000_0000;
const START_EL: u32 = 0x8000_1000;
const START_LIST: u32 = 0x8000_2000;
const UI_EL: u32 = 0x8001_0000;
const UI_CAMPAIGN_LIST: u32 = 0x8001_1000;
const UI_LEVEL_LIST: u32 = 0x8002_0000;
const REGION: Region = Region::OURS;
const BITM: u32 = 0x6269_746d;

/// Retail-shaped lists: `used` campaign-1 levels named `l0`.. with ids
/// `0x65 + i`, then `free` free slots; each level-select slot its own
/// picture `0xe000_0000 + i`. With `ui`, the level select's lists too.
fn globals(used: u32, free: u32, ui: bool) -> G {
    let mut g = FakeGuest::new();
    g.map(GLOBALS_TAG, 4).map(REGION.base, REGION.len);
    g.put_u32(GLOBALS_TAG, MATG);
    g.put_u32(MATG + MATG_START, 1)
        .put_u32(MATG + MATG_START + 4, START_EL);
    let n = used + free;
    g.put_u32(START_EL, n).put_u32(START_EL + 4, START_LIST);
    for i in 0..n {
        let at = START_LIST + i * START_LEN as u32;
        if i < used {
            let p = format!("scenarios\\solo\\l{i}\\l{i}");
            g.put_u32(at, 1)
                .put_u32(at + 4, 0x65 + i)
                .put(at + 8, p.as_bytes());
        } else {
            g.put_u32(at, FREE).put_u32(at + 4, FREE);
        }
    }
    if ui {
        g.put_u32(MATG + MATG_UI, 1)
            .put_u32(MATG + MATG_UI + 4, UI_EL);
        g.put_u32(UI_EL, 4).put_u32(UI_EL + 4, UI_CAMPAIGN_LIST);
        g.put_u32(UI_EL + 8, n).put_u32(UI_EL + 12, UI_LEVEL_LIST);
        g.put_u32(UI_EL + 16, 0).put_u32(UI_EL + 20, 0);
        for i in 0..4 {
            g.put_u32(
                UI_CAMPAIGN_LIST + i * UI_CAMPAIGN_LEN as u32,
                if i == 0 { 1 } else { FREE },
            );
        }
        g.map(UI_CAMPAIGN_LIST, 4 * UI_CAMPAIGN_LEN as u32);
        for i in 0..n {
            let at = UI_LEVEL_LIST + i * UI_LEVEL_LEN as u32;
            g.map(at, UI_LEVEL_LEN as u32);
            let (c, m) = if i < used {
                (1, 0x65 + i)
            } else {
                (FREE, FREE)
            };
            g.put_u32(at, c).put_u32(at + 4, m);
            g.put_u32(at + 8, BITM).put_u32(at + 12, 0xe000_0000 + i);
        }
    } else {
        g.put_u32(MATG + MATG_UI, 0).put_u32(MATG + MATG_UI + 4, 0);
    }
    G(g)
}

fn built(texts: &[&str]) -> Vec<Built> {
    let ms: Vec<CampaignManifest> = texts
        .iter()
        .map(|t| CampaignManifest::parse(t).unwrap())
        .collect();
    cl::build(&ms, &[1, FREE, FREE, FREE], &[0x65, 0x66, 0x67, 0x68]).unwrap()
}

/// A fixture whose levels are the synthetic retail ones.
const SMALL: &str = r#"format = 1
[campaign]
key = "test"
name = "Second"
[[level]]
map = "l2"
name = "Two again"
picture = "l2"
[[level]]
map = "x1"
name = "New"
"#;

// ---- the game's readers, transcribed (docs/games/h1-runtime/campaign-picker.md) ----

fn read_list<M: Gm>(m: &M, at: u32, len: usize) -> Vec<Vec<u8>> {
    let b = block(m, at, len as u32).unwrap();
    elements(m, &b).unwrap()
}

fn start_list<M: Gm>(m: &M) -> Vec<(u32, u32, String)> {
    let matg = m.u32(GLOBALS_TAG).unwrap();
    let el = element0(m, matg, MATG_START).unwrap();
    read_list(m, el, START_LEN)
        .iter()
        .map(|e| cl::read_start(e).unwrap())
        .collect()
}

fn ui_levels<M: Gm>(m: &M) -> Vec<(u32, u32, [u32; 2], String)> {
    let matg = m.u32(GLOBALS_TAG).unwrap();
    let el = element0(m, matg, MATG_UI).unwrap();
    read_list(m, el + UI_LEVELS, UI_LEVEL_LEN)
        .iter()
        .map(|e| cl::read_ui_level(e).unwrap())
        .collect()
}

fn ui_campaigns<M: Gm>(m: &M) -> Vec<(u32, String)> {
    let matg = m.u32(GLOBALS_TAG).unwrap();
    let el = element0(m, matg, MATG_UI).unwrap();
    read_list(m, el + UI_CAMPAIGNS, UI_CAMPAIGN_LEN)
        .iter()
        .map(|e| cl::read_ui_campaign(e).unwrap())
        .collect()
}

/// `0x19c270(campaign, map)`: the first start record with both ids.
fn lookup(list: &[(u32, u32, String)], c: u32, m: u32) -> Option<&str> {
    list.iter()
        .find(|(lc, lm, _)| *lc == c && *lm == m)
        .map(|e| e.2.as_str())
}

/// `0x19c6d0(array, campaign)`: the campaign's map ids other than -1,
/// sorted rising; more than 20 would overrun its buffer.
fn level_select_ids(list: &[(u32, u32, String)], c: u32) -> Vec<u32> {
    let mut ids: Vec<u32> = list
        .iter()
        .filter(|e| e.0 == c && e.1 != FREE)
        .map(|e| e.1)
        .collect();
    assert!(ids.len() <= 20, "0x19c6d0's buffer holds 20");
    ids.sort();
    ids
}

/// `0x19c440(campaign, map)`: the smallest id above `map` in the campaign.
fn next_level(list: &[(u32, u32, String)], c: u32, m: u32) -> Option<u32> {
    list.iter()
        .filter(|e| e.0 == c && e.1 as i32 > m as i32)
        .map(|e| e.1)
        .min()
}

/// `0x19c1f0(map)`: the first level-select record with that map id.
fn ui_record(
    list: &[(u32, u32, [u32; 2], String)],
    m: u32,
) -> Option<&(u32, u32, [u32; 2], String)> {
    list.iter().find(|e| e.1 == m)
}

/// Every check the game's readers imply, over the loaded lists.
fn game_reads(g: &G, built: &[Built]) {
    let start = start_list(g);
    let ui = ui_levels(g);
    cl::check(&start.iter().map(|e| (e.0, e.1)).collect::<Vec<_>>()).unwrap();
    for b in built {
        cl::check_built(b).unwrap();
        let ids = level_select_ids(&start, b.campaign_id);
        assert_eq!(ids, b.levels.iter().map(|l| l.map_id).collect::<Vec<_>>());
        for (i, l) in b.levels.iter().enumerate() {
            assert_eq!(
                lookup(&start, b.campaign_id, l.map_id),
                Some(l.scenario.as_str())
            );
            let rec = ui_record(&ui, l.map_id).expect("a level-select record");
            assert_eq!((rec.0, &rec.3), (b.campaign_id, &l.names[0]));
            assert_eq!(rec.2[0], BITM, "a picture");
            let next = next_level(&start, b.campaign_id, l.map_id);
            assert_eq!(next, b.levels.get(i + 1).map(|n| n.map_id));
        }
    }
}

#[test]
fn a_small_campaign_goes_into_the_free_slots() {
    let mut g = globals(4, 3, true);
    let b = built(&[SMALL]);
    let r = extend(&mut g, &b, &REGION).unwrap();
    assert_eq!(
        (r.in_place, r.appended),
        ([2, 1, 2], [0, 0, 0]),
        "{}",
        r.line()
    );
    // Nothing moved: the blocks still point at the tag's own lists.
    assert_eq!(g.u32(START_EL + 4), Some(START_LIST));
    assert_eq!(g.u32(UI_EL + 12), Some(UI_LEVEL_LIST));
    let start = start_list(&g);
    assert_eq!(start.len(), 7);
    assert_eq!(start[4], (2, 0x1001, "scenarios\\solo\\l2\\l2".into()));
    assert_eq!(start[5], (2, 0x1002, "scenarios\\solo\\x1\\x1".into()));
    assert_eq!(start[6].0, FREE);
    // The retail records are untouched.
    assert_eq!(start[2], (1, 0x67, "scenarios\\solo\\l2\\l2".into()));
    let ui = ui_levels(&g);
    // `picture = "l2"`: retail l2's picture; the other keeps its slot's.
    assert_eq!(ui[4].2, [BITM, 0xe000_0002]);
    assert_eq!(ui[5].2, [BITM, 0xe000_0005]);
    assert_eq!(ui_campaigns(&g)[1], (2, "Second".into()));
    game_reads(&g, &b);
    // Retail still reads as before.
    assert_eq!(level_select_ids(&start, 1), [0x65, 0x66, 0x67, 0x68]);
    // Again: nothing to do.
    let again = extend(&mut g, &b, &REGION).unwrap();
    assert!(again.already, "{}", again.line());
    assert_eq!(start_list(&g), start);
}

#[test]
fn missing_import_art_never_shows_a_retail_mission() {
    for key in [HALO1_KEY, "halo3"] {
        let mut b = built(&[SMALL]);
        b[0].key = key.into();
        for slots in [0, 3] {
            let mut g = globals(4, slots, true);
            extend(&mut g, &b, &REGION).unwrap();
            let ui = ui_levels(&g);
            assert_eq!(ui[4].2, [BITM, 0xe000_0002], "explicit picture");
            assert_eq!(ui[5].2, [CARD_GROUP, FREE]);
        }
    }
}

#[test]
fn a_partial_card_set_uses_its_campaign_cover_only_for_missing_pictures() {
    let mut b = built(&[SMALL]);
    b[0].key = HALO1_KEY.into();
    let mut cards = BTreeMap::from([
        (crate::campaign_cards::picker::CE.to_owned(), 0xe123_0456),
        (crate::campaign_cards::picker::TWO.to_owned(), 0xe123_0457),
    ]);
    for expected in [0xe123_0456, 0xe123_0458] {
        let mut g = globals(4, 3, true);
        extend_with_cards(&mut g, &b, &REGION, &cards).unwrap();
        let ui = ui_levels(&g);
        assert_eq!(ui[4].2, [BITM, 0xe000_0002], "explicit picture");
        assert_eq!(ui[5].2, [CARD_GROUP, expected]);
        cards.insert("x1".into(), 0xe123_0458);
    }
}

#[test]
fn a_level_with_a_card_shows_it() {
    let mut g = globals(4, 3, true);
    let b = built(&[SMALL]);
    let cards = BTreeMap::from([("x1".to_owned(), 0xe123_0456)]);
    extend_with_cards(&mut g, &b, &REGION, &cards).unwrap();
    let ui = ui_levels(&g);
    // l2 has no card: retail l2's picture, as without cards.
    assert_eq!(ui[4].2, [BITM, 0xe000_0002]);
    assert_eq!(ui[5].2, [CARD_GROUP, 0xe123_0456]);
    assert_eq!(CARD_GROUP, BITM);
    game_reads(&g, &b);
}

#[test]
fn a_campaign_past_the_free_slots_is_copied_into_our_memory() {
    let mut g = globals(4, 2, true);
    let b = built(&[HALO1]);
    let r = extend(&mut g, &b, &REGION).unwrap();
    assert_eq!(
        (r.in_place, r.appended),
        ([2, 1, 2], [8, 0, 8]),
        "{}",
        r.line()
    );
    let at = g.u32(START_EL + 4).unwrap();
    assert!((REGION.base..REGION.base + REGION.len).contains(&at));
    assert_eq!(g.u32(START_EL), Some(14));
    assert_eq!(g.u32(UI_EL + 8), Some(14));
    assert_eq!(g.u32(UI_EL), Some(4), "the campaigns fit");
    let start = start_list(&g);
    // Retail first, as it was; then ours in the free slots, then after.
    assert_eq!(start[0], (1, 0x65, "scenarios\\solo\\l0\\l0".into()));
    assert_eq!(start[4].2, "scenarios\\solo\\a10\\a10");
    assert_eq!(start[13].2, "scenarios\\solo\\d40\\d40");
    let ui = ui_levels(&g);
    // Imported missions without art stay blank both in the reused slots
    // and in the additional records. The original missions retain their art.
    assert_eq!(ui[0].2, [BITM, 0xe000_0000]);
    for (i, record) in ui[4..14].iter().enumerate() {
        assert_eq!(record.2, [CARD_GROUP, FREE], "imported mission {i}");
    }
    game_reads(&g, &b);
    assert!(extend(&mut g, &b, &REGION).unwrap().already);
}

#[test]
fn two_campaigns_keep_apart() {
    let mut g = globals(4, 3, true);
    let mut other = CampaignManifest::parse(FIXTURE).unwrap();
    other.levels.truncate(1);
    other.levels[0].map = "l1".into();
    other.levels[0].picture = Some("l1".into());
    let text = toml::to_string(&other).unwrap();
    let b = built(&[HALO1, &text]);
    extend(&mut g, &b, &REGION).unwrap();
    game_reads(&g, &b);
    let c: Vec<u32> = ui_campaigns(&g).iter().map(|c| c.0).collect();
    assert_eq!(c, [1, 2, 3, FREE]);
}

#[test]
fn a_level_map_without_the_level_select_gets_its_start_list_only() {
    let mut g = globals(4, 3, false);
    let b = built(&[SMALL]);
    let r = extend(&mut g, &b, &REGION).unwrap();
    assert_eq!((r.in_place, r.appended), ([2, 0, 0], [0, 0, 0]));
    let start = start_list(&g);
    assert_eq!(next_level(&start, 2, 0x1001), Some(0x1002));
}

#[test]
fn no_globals_or_no_list_is_said_and_left() {
    let mut g = G(FakeGuest::new());
    g.0.map(GLOBALS_TAG, 4);
    assert!(extend(&mut g, &built(&[SMALL]), &REGION).unwrap().no_lists);
    let mut g = globals(1, 1, true);
    g.0.put_u32(MATG + MATG_START, 0);
    assert!(extend(&mut g, &built(&[SMALL]), &REGION).unwrap().no_lists);
}

#[test]
fn a_full_region_is_an_error_not_a_partial_list() {
    let mut g = globals(4, 0, true);
    let small = Region {
        base: REGION.base,
        len: 0x100,
    };
    assert!(extend(&mut g, &built(&[HALO1]), &small).is_err());
    assert_eq!(
        g.u32(START_EL + 4),
        Some(START_LIST),
        "the block is not repointed"
    );
}

#[test]
fn the_start_takes_the_campaign_of_the_selected_level() {
    let b = built(&[SMALL]);
    let state = State {
        built: b,
        selection: Selection::default(),
        progress: Progress::memory(),
        cards: Default::default(),
    };
    let mut g = G(FakeGuest::new());
    g.0.map(SELECTED_CAMPAIGN, 8);
    g.0.put_u32(SELECTED_CAMPAIGN, 1)
        .put_u32(SELECTED_MAP, 0x1002);
    assert_eq!(state.fix_selection(&mut g), Some(2));
    assert_eq!(g.u32(SELECTED_CAMPAIGN), Some(2));
    // Back on a Halo 2 level, campaign 1 again.
    g.0.put_u32(SELECTED_MAP, 0x69);
    assert_eq!(state.fix_selection(&mut g), Some(1));
    assert_eq!(state.fix_selection(&mut g), None, "already right");
    // A campaign id that is neither retail nor ours is left alone.
    g.0.put_u32(SELECTED_CAMPAIGN, 9)
        .put_u32(SELECTED_MAP, 0x1001);
    assert_eq!(state.fix_selection(&mut g), None);
    assert_eq!(state.key_of(0x1001), Some("test"));
    assert_eq!(state.key_of(0x69), None);
    assert_eq!(state.key_of_campaign(2), Some("test"));
}

#[test]
fn a_booted_missions_settings_are_its_levels_alone() {
    let given = (301, cl::Setup { difficulty: Some(3), ..Default::default() });
    assert_eq!(boot_setup_of(Some(&given), 301).and_then(|s| s.difficulty), Some(3));
    assert_eq!(boot_setup_of(Some(&given), 302), None, "the next level has its own");
    assert_eq!(boot_setup_of(None, 301), None);
}

#[test]
fn progress_rises_per_difficulty_and_profile_and_persists() {
    let dir = std::env::temp_dir().join(format!("h2-campaigns-progress-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join(PROGRESS_FILE);
    let (p, why) = Progress::load(path.clone());
    assert!(why.is_none());
    let chief = vec!["Chief".to_string()];
    assert_eq!(
        p.max(&chief, "halo1"),
        -1,
        "a new profile has only the first mission unlocked"
    );
    assert!(p.finished("Chief", "halo1", 1, 0x1003));
    assert!(!p.finished("Chief", "halo1", 1, 0x1002), "never lowered");
    assert!(p.finished("Chief", "halo1", 3, 0x1001));
    let games = built(&[HALO1]);
    p.launched("Chief", "halo1", &games[0].levels[3], 2, false);
    p.checkpoint_saved("Chief", "halo1");
    assert!(p.finished("Arbiter", "halo1", 0, 0x1005));
    assert_eq!(p.max(&chief, "halo1"), 0x1003);
    assert_eq!(p.max(&["Chief".into(), "Arbiter".into()], "halo1"), 0x1005);
    assert_eq!(p.max(&chief, "test"), -1);
    let (again, _) = Progress::load(path.clone());
    assert_eq!(
        again.get("Chief", "halo1"),
        Some(CampaignProgress {
            finished: [-1, 0x1003, -1, 0x1001],
            last: 0x1004,
            last_map: Some("b30".into()),
            difficulty: Some(2),
            checkpoint: true,
            ..Default::default()
        })
    );
    // An unreadable file is reported and never overwritten.
    std::fs::write(&path, "not = [toml").unwrap();
    let (bad, why) = Progress::load(path.clone());
    assert!(why.is_some());
    bad.finished("Chief", "halo1", 0, 0x1009);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not = [toml");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn campaign_sources_keep_their_own_start_paths_and_ids() {
    use crate::new_maps::tests::store_level_in;
    let dir = std::env::temp_dir().join(format!("h2-campaign-sources-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("campaigns/halo3");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(cl::MANIFEST_FILE), r#"format = 1
[campaign]
key = "halo3"
name = "Campaign"
[[level]]
map = "010_jungle"
name = "Sierra 117"
[[level]]
map = "a30_remix"
name = "Halo"
game = "halo1"
[[level]]
map = "01a_tutorial"
name = "Tutorial"
game = "halo2"
"#).unwrap();
    let jungle = r"halo3\levels\solo\010_jungle\010_jungle";
    store_level_in(&dir, "halo1", "010_jungle", "campaign", "disc", r"levels\010_jungle\010_jungle");
    store_level_in(&dir, "halo3", "010_jungle", "multiplayer", "disc", jungle);
    assert!(!has_installed_store_campaign(&dir));
    store_level_in(&dir, "halo3", "010_jungle", "campaign", "disc", jungle);
    assert!(has_installed_store_campaign(&dir), "no other campaign required");
    store_level_in(&dir, "halo1", "a30_remix", "campaign", "disc", r"levels\a30_remix\a30_remix");
    let (ms, _) = installed(&dir, &|m| m == "01a_tutorial");
    let authored = ms.iter().find(|m| m.campaign.key == "halo3").unwrap();
    assert_eq!(authored.campaign.name, "Campaign");
    assert_eq!(authored.levels[0].scenario.as_deref(), Some(jungle));
    let built = build_installed(&dir, &ms, &[1], &[]).unwrap();
    let campaign = built.iter().find(|c| c.key == "halo3").unwrap();
    let levels = &campaign.levels;
    assert_eq!(levels.len(), 3);
    assert_eq!(levels[0].map, "010_jungle");
    assert_eq!(levels[0].scenario, r"halo3\levels\solo\010_jungle\halo3_010_jungle");
    assert_eq!(levels[1].scenario, r"levels\a30_remix\halo1_a30_remix");
    assert_eq!(levels[2].scenario, r"scenarios\solo\01a_tutorial\01a_tutorial");
    let r = crate::level_boot::campaign_request(&built, "halo3_010_jungle", Default::default()).unwrap();
    assert_eq!((r.campaign, r.map), (campaign.campaign_id, levels[0].map_id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn installed_lists_campaigns_with_maps_and_says_why_not() {
    let dir = std::env::temp_dir().join(format!("h2-campaigns-installed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let none = installed(&dir, &|_| false);
    assert!(
        none.0.is_empty() && none.1.is_empty(),
        "no folder: nothing, silently"
    );
    let root = dir.join("campaigns");
    let fixture = root.join("test-only");
    std::fs::create_dir_all(&fixture).unwrap();
    std::fs::write(fixture.join(cl::MANIFEST_FILE), FIXTURE).unwrap();
    assert!(!has_installed_store_campaign(&dir));
    std::fs::remove_dir_all(fixture).unwrap();
    // Halo 1 with two of its maps converted.
    std::fs::create_dir_all(root.join("halo1")).unwrap();
    std::fs::write(root.join("halo1").join(cl::MANIFEST_FILE), HALO1).unwrap();
    assert!(!has_installed_store_campaign(&dir), "a manifest alone is not a campaign");
    std::fs::write(root.join("halo1/a10.map"), b"x").unwrap();
    assert!(!has_installed_store_campaign(&dir), "a loose map is ignored");
    crate::new_maps::tests::store_level(&dir, "a10", "campaign", r"levels\a10\a10");
    assert!(has_installed_store_campaign(&dir));
    crate::new_maps::tests::store_level(&dir, "a30", "campaign", r"levels\a30\a30");
    std::fs::write(
        root.join("halo1/import.stamp"),
        concat!(
            "converter=90\n",
            "sha256=0000000000000000000000000000000000000000000000000000000000000000\n",
            "size=1\nmtime=0\n",
            "map a10 ok\nmap a30 ok\nmap a50 failed conversion error\n",
        ),
    )
    .unwrap();
    // The fixture: retail maps, from the disc.
    std::fs::create_dir_all(root.join("test")).unwrap();
    std::fs::write(root.join("test").join(cl::MANIFEST_FILE), FIXTURE).unwrap();
    // A folder whose manifest names another key, and a broken one.
    std::fs::create_dir_all(root.join("wrong")).unwrap();
    std::fs::write(root.join("wrong").join(cl::MANIFEST_FILE), HALO1).unwrap();
    std::fs::create_dir_all(root.join("broken")).unwrap();
    std::fs::write(root.join("broken").join(cl::MANIFEST_FILE), "format = 7").unwrap();
    let disc = |m: &str| m.starts_with('0');
    let (ms, lines) = installed(&dir, &disc);
    let keys: Vec<&str> = ms.iter().map(|m| m.campaign.key.as_str()).collect();
    assert_eq!(keys, ["halo1", "test"]);
    assert_eq!(
        ms[0]
            .levels
            .iter()
            .map(|l| l.map.as_str())
            .collect::<Vec<_>>(),
        ["a10", "a30"]
    );
    assert_eq!(ms[1].levels.len(), 3);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("8 of 10 levels have no map")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("wrong") && l.contains("key")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| l.contains("broken")), "{lines:?}");
    // No map at all: not listed.
    let (ms, lines) = installed(&dir, &|_| false);
    assert_eq!(ms.len(), 1);
    assert!(
        lines.iter().any(|l| l.contains("test: no level has a map")),
        "{lines:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_picker_lists_halo_1_then_halo_2_then_the_rest() {
    let b = built(&[HALO1, FIXTURE]);
    let p = Picker::new(&b);
    assert_eq!(
        p.rows,
        [
            (2, "Halo: Combat Evolved".to_string()),
            (1, "Halo 2".to_string()),
            (3, "Second Campaign (test)".to_string())
        ]
    );
    assert_eq!(p.campaign(0), Some(2));
    assert_eq!(p.campaign(1), Some(1));
    assert_eq!(p.campaign(2), Some(3));
    // No order, or one at or past Halo 2's: below Halo 2.
    let late = HALO1.replace("order = 10", &format!("order = {}", cl::HALO2_ORDER));
    assert_eq!(Picker::new(&built(&[&late])).rows[0].0, RETAIL_CAMPAIGN);
    let none = HALO1.replace("order = 10\n", "");
    assert_eq!(Picker::new(&built(&[&none])).rows[0].0, RETAIL_CAMPAIGN);
    assert_eq!(p.campaign(3), None);
    assert_eq!(p.campaign(-1), None);
}

/// The user's disc: our records go into `mainmenu.map`'s real lists (read
/// from the ISO, laid into a fake guest at their own addresses), and every
/// reader the game has for them finds what it should. The retail records
/// read as before. Writes nothing.
/// `H2_DISC=disc/halo2.iso cargo test -p boot --lib campaigns -- --ignored --nocapture`
#[test]
#[ignore = "needs the disc (H2_DISC)"]
fn real_disc_lists_take_both_campaigns() {
    let disc = PathBuf::from(std::env::var("H2_DISC").expect("H2_DISC"));
    let mut iso =
        xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(&disc).unwrap())).unwrap();
    let base = iso.partition_offset();
    let entries = iso.entries().unwrap().clone();
    let e = entries
        .iter()
        .find(|e| e.path.to_ascii_lowercase().ends_with("maps/mainmenu.map"))
        .unwrap();
    let mut m = map::Map::from_region(
        std::io::BufReader::new(std::fs::File::open(&disc).unwrap()),
        base + u64::from(e.sector) * xiso::SECTOR,
        e.size.into(),
    )
    .unwrap();
    let tag = m.globals().unwrap().clone();
    let matg = m.read_tag_bytes(tag.id).unwrap();
    // Lay the globals tag and the three lists into a fake guest.
    let mut g = FakeGuest::new();
    g.map(REGION.base, REGION.len);
    g.put_u32(GLOBALS_TAG, tag.index_address);
    g.put(tag.index_address, &matg);
    let mut copy = |g: &mut FakeGuest, addr: u32, len: u32| {
        let off = m.file_offset(addr, len).unwrap();
        let bytes = m.read_file_range(off, len.into()).unwrap();
        g.put(addr, &bytes);
        bytes
    };
    let le = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let start_el = le(&matg, MATG_START as usize + 4);
    let head = copy(&mut g, start_el, 8);
    copy(&mut g, le(&head, 4), le(&head, 0) * START_LEN as u32);
    let ui_el = le(&matg, MATG_UI as usize + 4);
    let head = copy(&mut g, ui_el, 0x18);
    copy(&mut g, le(&head, 4), le(&head, 0) * UI_CAMPAIGN_LEN as u32);
    copy(&mut g, le(&head, 12), le(&head, 8) * UI_LEVEL_LEN as u32);
    let mut g = G(g);

    let before = start_list(&g);
    let retail_ids: Vec<u32> = before.iter().map(|e| e.1).collect();
    let retail_campaigns: Vec<u32> = ui_campaigns(&g).iter().map(|c| c.0).collect();
    println!(
        "retail: {} start slots ({} used), {} campaign slots, {} level-select slots",
        before.len(),
        before.iter().filter(|e| e.0 != FREE).count(),
        retail_campaigns.len(),
        ui_levels(&g).len()
    );
    let ms = [
        CampaignManifest::parse(HALO1).unwrap(),
        CampaignManifest::parse(FIXTURE).unwrap(),
    ];
    let b = cl::build(&ms, &retail_campaigns, &retail_ids).unwrap();
    assert!(
        b.iter()
            .flat_map(|c| &c.levels)
            .all(|l| !retail_ids.contains(&l.map_id))
    );
    let r = extend(&mut g, &b, &REGION).unwrap();
    println!("{}", r.line());
    game_reads(&g, &b);
    // Halo 2 reads exactly as before.
    let after = start_list(&g);
    assert_eq!(level_select_ids(&after, 1), level_select_ids(&before, 1));
    for (c, m, p) in before.iter().filter(|e| e.0 == 1) {
        assert_eq!(lookup(&after, *c, *m), Some(p.as_str()));
        assert_eq!(next_level(&after, 1, *m), next_level(&before, 1, *m));
    }
    // The fixture's levels show their retail level's picture.
    let ui = ui_levels(&g);
    for l in &b[1].levels {
        let own = before
            .iter()
            .find(|e| e.0 == 1 && e.2.ends_with(&format!("\\{}", l.map)))
            .unwrap()
            .1;
        assert_eq!(
            ui_record(&ui, l.map_id).unwrap().2,
            ui_record(&ui, own).unwrap().2
        );
    }
}

/// `0x214db0`: the file the cache loader opens for a scenario path: a `t:\`
/// or `w:\` path as `<path>.map`, anything else as
/// `d:\maps\<basename>.map` (docs/games/h1-runtime/campaign-picker.md §3).
fn map_file_of(scenario: &str) -> String {
    let lower = scenario.to_ascii_lowercase();
    if lower.starts_with("t:\\") || lower.starts_with("w:\\") {
        return format!("{scenario}.map");
    }
    let base = scenario.rsplit('\\').next().unwrap_or(scenario);
    format!("d:\\maps\\{base}.map")
}

/// What `h2 import halo1` leaves in `<data>/campaigns/halo1/`
/// (docs/games/h1/campaign/campaign.md "Importing"), followed from the picker to the
/// file the game opens: the picker lists Halo 1 after Halo 2; its level
/// list holds the ten levels in play order with their names; each level's
/// start record (`0x19c270` by the campaign and map id the menu selects)
/// names a scenario path that `0x214db0` turns into `d:\maps\<level>.map`;
/// and the store's level entry names that scenario, which the VFS's level
/// backend builds on open (`vfs::level_map`). The import's stamp and
/// `source/` folder beside the levels change nothing.
#[test]
fn a_halo1_import_is_picked_started_and_served() {
    let dir = std::env::temp_dir().join(format!("h2-campaigns-h1chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // The disc: retail maps only.
    let disc = dir.join("disc");
    std::fs::create_dir_all(disc.join("maps")).unwrap();
    std::fs::write(disc.join("maps/mainmenu.map"), b"retail mainmenu").unwrap();
    std::fs::write(disc.join("maps/01a_tutorial.map"), b"retail tutorial").unwrap();
    // The import's output.
    let data = dir.join("data");
    let h1 = data.join("campaigns/halo1");
    std::fs::create_dir_all(h1.join("source")).unwrap();
    std::fs::write(h1.join(cl::MANIFEST_FILE), HALO1).unwrap();
    let levels = [
        ("a10", "The Pillar of Autumn"),
        ("a30", "Halo"),
        ("a50", "The Truth and Reconciliation"),
        ("b30", "The Silent Cartographer"),
        ("b40", "Assault on the Control Room"),
        ("c10", "343 Guilty Spark"),
        ("c20", "The Library"),
        ("c40", "Two Betrayals"),
        ("d20", "Keyes"),
        ("d40", "The Maw"),
    ];
    for (l, _) in levels {
        crate::new_maps::tests::store_level(&data, l, "campaign", &format!(r"levels\{l}\{l}"));
    }
    std::fs::write(h1.join("import.stamp"), "converter=1\n").unwrap();
    std::fs::write(h1.join("source/manifest.txt"), "x").unwrap();

    let (ms, lines) = installed(&data, &|m| m == "01a_tutorial" || m == "mainmenu");
    assert!(lines.is_empty(), "{lines:?}");
    let retail: Vec<u32> = (0..15).map(|i| 0x65 + i).collect();
    let built = build_installed(&data, &ms, &[1], &retail).unwrap();
    assert_eq!(built.len(), 1);
    let b = &built[0];

    // The picker: Halo 1, then Halo 2.
    let picker = Picker::new(&built);
    assert_eq!(picker.rows[0], (b.campaign_id, "Halo: Combat Evolved".to_string()));
    assert_eq!(picker.rows[1].0, RETAIL_CAMPAIGN);
    assert_eq!(picker.campaign(0), Some(b.campaign_id));
    // Its levels, in play order, with names.
    let got: Vec<(&str, &str)> = b
        .levels
        .iter()
        .map(|l| (l.map.as_str(), l.names[0].as_str()))
        .collect();
    assert_eq!(got, levels);

    // The lists the game reads, extended (15 retail levels, 5 free slots).
    let mut g = globals(15, 5, true);
    extend(&mut g, &built, &REGION).unwrap();
    game_reads(&g, &built);
    let start = start_list(&g);
    assert_eq!(
        level_select_ids(&start, b.campaign_id),
        b.levels.iter().map(|l| l.map_id).collect::<Vec<_>>()
    );

    // Each level starts at the store's scenario with its map's name, which
    // has its game in it: the file the game opens is `halo1_<level>`, the
    // level the store holds.
    let stored = crate::sandbox::store_levels(&data);
    for l in &b.levels {
        // The menu's start: the selected map id, the campaign fixed to it.
        let scenario = lookup(&start, b.campaign_id, l.map_id).expect("a start record");
        assert_eq!(scenario, format!("levels\\{0}\\halo1_{0}", l.map));
        let file = map_file_of(scenario);
        assert_eq!(file, format!("d:\\maps\\halo1_{}.map", l.map));
        assert!(
            stored.iter().any(|s| s.map() == format!("halo1_{}", l.map) && s.open_scenario() == scenario),
            "{file}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every 1.0 caller of the `(campaign, map)` lookups (`0x19c270`, the
/// start record; `0x19c440`, the next level), driven with a Halo 1 map id
/// and the campaign each passes. Several pass campaign 1 whatever the map:
/// without the hooks' [`State::lookup_campaign`] they find nothing, and the
/// level select's press (`0x2c5118`) reads the null record and faults (the
/// user's crash on picking Halo CE). With it, each finds Halo 1's record or
/// next level; a caller that already passes the right campaign is left
/// alone, and a retail map asked under one of our campaigns goes back to
/// Halo 2's.
#[test]
fn every_lookup_caller_finds_a_halo1_level() {
    let built = built(&[HALO1]);
    let h1 = built[0].campaign_id;
    let a10 = built[0].levels[0].map_id;
    let a30 = built[0].levels[1].map_id;
    let d40 = built[0].levels[9].map_id;
    let state = State {
        built: built.clone(),
        selection: Selection::default(),
        progress: Progress::memory(),
        cards: Default::default(),
    };
    let mut g = globals(4, 3, true);
    extend(&mut g, &built, &REGION).unwrap();
    let start = start_list(&g);
    let fixed = |c: u32, m: u32| state.lookup_campaign(c, m).unwrap_or(c);

    // 0x19c270(campaign, map) callers: (site, what, campaign passed, map).
    let record_calls = [
        (0x2c5118, "level select press: campaign 1 hard-coded", 1, a10),
        (0x199ab7, "Continue: campaign 1, the profile's progress", 1, a30),
        (0x199ac5, "Continue, second lookup", 1, a30),
        (0x148d6d, "selection globals 0x54e7c0/0x54e7c4, still 1", 1, a30),
        (0x148d6d, "selection globals, already ours", h1, a30),
        (0x18e9ec, "game won: the options' campaign", h1, a30),
        (0x163664, "0x163610: the level's own campaign", h1, d40),
        (0x19c98a, "0x19c960: its caller's campaign", 1, d40),
    ];
    for (site, what, c, m) in record_calls {
        let want = built[0].levels.iter().find(|l| l.map_id == m).unwrap();
        if c != h1 {
            assert_eq!(lookup(&start, c, m), None, "{site:#x} {what}: the fault without the hook");
        }
        assert_eq!(
            lookup(&start, fixed(c, m), m),
            Some(want.scenario.as_str()),
            "{site:#x} {what}"
        );
    }
    // 0x19c440(campaign, map) callers.
    let next_calls = [
        (0x24a9e9, "0x24a9xx: campaign 1 hard-coded", 1, a10, Some(a30)),
        (0x163658, "0x163610", h1, a10, Some(a30)),
        (0x18e9da, "game won", h1, d40, None),
    ];
    for (site, what, c, m, want) in next_calls {
        assert_eq!(next_level(&start, fixed(c, m), m), want, "{site:#x} {what}");
    }
    assert_eq!(next_level(&start, 1, a10), None, "without the hook");

    // Left alone: the right campaign already, retail under retail.
    assert_eq!(state.lookup_campaign(h1, a10), None);
    assert_eq!(state.lookup_campaign(1, 0x65), None);
    assert_eq!(state.lookup_campaign(7, 0x65), None, "a campaign not ours");
    // A retail map asked under ours: Halo 2's.
    assert_eq!(state.lookup_campaign(h1, 0x65), Some(1));
    assert_eq!(lookup(&start, fixed(h1, 0x65), 0x65), Some("scenarios\\solo\\l0\\l0"));
}

#[test]
fn snapshots_wait_while_the_level_select_is_built() {
    let s = Selection::default();
    assert_eq!(s.snapshot_live(), None);
    s.set(2);
    assert_eq!(s.snapshot_live(), None, "the campaign shown is menu state");
    s.set_building(true);
    assert!(s.snapshot_live().is_some());
    s.set_building(false);
    assert_eq!(s.snapshot_live(), None);
}

/// The picker's picture for a campaign: its first level's in the level
/// select's list, read from the loaded map's records.
#[test]
fn each_campaign_s_picture_is_its_first_level_s() {
    let mut g = globals(4, 3, true);
    let b = built(&[SMALL]);
    let cards = BTreeMap::from([("x1".to_owned(), 0xe123_0456)]);
    extend_with_cards(&mut g, &b, &REGION, &cards).unwrap();
    let id = b[0].campaign_id;
    assert_eq!(
        first_pictures(&g),
        BTreeMap::from([(1, 0xe000_0000), (id, 0xe000_0002)]),
        "Halo 2's first level; ours borrows retail l2's"
    );
    assert!(first_pictures(&globals(4, 3, false)).is_empty());
}

#[test]
fn retail_picker_reads_profiles_without_changing_unlocks_or_inventing_settings() {
    use crate::skulls::{SLOT_NAME, SLOT_SIGNED_IN, SLOT_STRIDE, SLOTS};
    let root = std::env::temp_dir().join(format!("h2-retail-resume-{}", std::process::id()));
    let path = root.join("campaigns/progress.toml");
    let dir = root.join("disk/Partition1/UDATA/4D530064/0123456789AB");
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = crate::campaign_menu::tests::state();
    s.progress = Progress::load(path.clone()).0;
    let mut m = globals(2, 1, true).0;
    m.put(UI_LEVEL_LIST + cl::UI_LEVEL_NAMES as u32, b"A\0\0\0")
        .put_u32(SLOTS, SLOT_SIGNED_IN)
        .put(SLOTS + SLOT_NAME, b"C\0\0\0")
        .put_u32(SLOTS + 0x1c, 2)
        .put_u32(SLOTS + 0x1f8, 0)
        .put_u32(0x0051_ea14, 0x10000)
        .put_u32(0x10000 + 0xbef8, 1)
        .put(0x10000 + 0xbefc, b"U:\\0123456789AB\\\0");
    let finished = SLOTS + 0x18 + 0xec;
    m.put(finished, &[0xff; 16]).put_u32(finished + 4, 0x65);
    let mut bytes = [0u8; 0x25c];
    bytes[0x130] = 1;
    bytes[0x144] = 1;
    bytes[0x148] = 0x65;
    bytes[0x25a] = 2;
    let file = dir.join("auxilary.bin");
    std::fs::write(&file, bytes).unwrap();
    s.refresh_saves(&m);
    let old = s.saved_run("C", RETAIL_CAMPAIGN).unwrap();
    assert_eq!(old.level, "A");
    assert_eq!(old.difficulty, Some(2));
    assert!(old.checkpoint);
    assert_eq!((old.skulls, old.sandbox), (None, None));
    assert_eq!(s.retail_finished("C"), Some([-1, 0x65, -1, -1]));
    assert_eq!(s.retail_info().missions.len(), 2);
    assert!(!path.exists());
    s.progress.retail_checkpoint(
        "C",
        0x65,
        2,
        RunSettings {
            skulls: Some(vec!["skulls.iron".into()]),
            sandbox: Some("native".into()),
        },
    );
    s.progress = Progress::load(path).0;
    s.refresh_saves(&m);
    let saved = s.saved_run("C", RETAIL_CAMPAIGN).unwrap();
    assert_eq!(saved.skulls.unwrap(), ["skulls.iron"]);
    assert_eq!(saved.sandbox.as_deref(), Some("native"));
    assert_eq!(s.saved_run("D", RETAIL_CAMPAIGN), None);
    assert_eq!(s.progress.get("C", RETAIL_KEY).unwrap().finished, [-1; 4]);
    assert_eq!(m.u32(finished + 4), Ok(0x65));
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    // A replaced native save takes precedence over stale optional details.
    bytes[0x25a] = 3;
    std::fs::write(&file, bytes).unwrap();
    s.refresh_saves(&m);
    let replaced = s.saved_run("C", RETAIL_CAMPAIGN).unwrap();
    assert_eq!(replaced.difficulty, Some(3));
    assert_eq!((replaced.skulls, replaced.sandbox), (None, None));
    m.put_u32(SLOTS + 0x1c, 0);
    s.refresh_saves(&m);
    assert_eq!(s.saved_run("C", RETAIL_CAMPAIGN), None);
    m.put_u32(SLOTS + SLOT_STRIDE, SLOT_SIGNED_IN)
        .put(SLOTS + SLOT_STRIDE + SLOT_NAME, b"D\0\0\0")
        .put(finished + SLOT_STRIDE, &[0xff; 16])
        .put_u32(finished + SLOT_STRIDE + 8, 0x66);
    s.refresh_saves(&m);
    assert_eq!(s.retail_info().finished, Some([-1, 0x65, 0x66, -1]));
    m.put_u32(SLOTS, 0);
    s.refresh_saves(&m);
    assert_eq!(s.retail_finished("C"), None);
    assert_eq!(s.retail_info().finished, Some([-1, -1, 0x66, -1]));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_runs_keep_unknowns_distinct_from_empty_choices_across_reloads() {
    let root = std::env::temp_dir().join(format!("h2-run-settings-{}", std::process::id()));
    let path = root.join(PROGRESS_FILE);
    std::fs::create_dir_all(&root).unwrap();
    let mut s = crate::campaign_menu::tests::state();
    let game = &s.built[0];
    let id = game.campaign_id;
    let level = &game.levels[1];
    std::fs::write(
        &path,
        format!(
            "[C.{}]\nlast = {}\nfinished = [-1,-1,-1,-1]\n",
            game.key, level.map_id
        ),
    )
    .unwrap();
    s.progress = Progress::load(path.clone()).0;
    let old = s.saved_run("C", id).unwrap();
    assert_eq!(
        (old.difficulty, old.skulls, old.sandbox),
        (None, None, None)
    );
    s.progress.record_launch(
        "C",
        &game.key,
        level,
        1,
        false,
        &RunSettings {
            skulls: Some(vec![]),
            sandbox: Some("native".into()),
        },
    );
    s.progress = Progress::load(path.clone()).0;
    assert_eq!(s.saved_run("C", id).unwrap().skulls, Some(vec![]));
    s.progress.record_checkpoint(
        "C",
        &game.key,
        Some(&RunSettings {
            skulls: Some(vec!["skulls.blind".into()]),
            sandbox: Some("halo1".into()),
        }),
    );
    s.progress = Progress::load(path).0;
    let saved = s.saved_run("C", id).unwrap();
    assert!(saved.checkpoint);
    assert_eq!(saved.skulls.unwrap(), ["skulls.blind"]);
    assert_eq!(saved.sandbox.as_deref(), Some("halo1"));
    assert_eq!(s.saved_run("D", id), None);
    assert_eq!(s.saved_run("C", s.built[1].campaign_id), None);
    s.built[0].levels[1].map_id = 0x3700;
    assert_eq!(s.saved_run("C", id).unwrap().map, 0x3700);
    s.built[0].levels.remove(1);
    assert_eq!(s.saved_run("C", id), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn retail_only_picker_survives_missing_imports_and_leaves_the_disc_lists_alone() {
    use crate::campaign_menu::Home;
    use crate::list_class::Rows;
    use crate::new_maps::tests::store_level_in;

    let dir = std::env::temp_dir().join(format!("campaign-retail-only-{}", std::process::id()));
    let disc = dir.join("no-disc.iso");
    let check = || {
        assert!(boot_state(&dir, &disc, false).is_none());
        let state = std::sync::Arc::new(boot_state(&dir, &disc, true).unwrap());
        assert!(state.built.is_empty());
        assert_eq!(
            Picker::new(&state.built).rows,
            [(RETAIL_CAMPAIGN, "Halo 2".to_owned())]
        );
        let home = Home::new(state.clone()).content_spec().unwrap();
        let labels: Vec<_> = home.rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["New Campaign", "Co-op"]);

        let mut g = globals(4, 2, true);
        let lists = |g: &G| (start_list(g), ui_campaigns(g), ui_levels(g));
        let before = lists(&g);
        assert!(extend(&mut g, &state.built, &REGION).unwrap().already);
        assert_eq!(lists(&g), before);
    };
    check();
    // A campaign manifest with no registered missions and a multiplayer
    // import must neither hide the home screen nor add a game to it.
    let ce = dir.join("campaigns/halo1");
    std::fs::create_dir_all(&ce).unwrap();
    std::fs::write(ce.join(cl::MANIFEST_FILE), HALO1).unwrap();
    store_level_in(
        &dir,
        "halo3",
        "guardian",
        "multiplayer",
        "disc",
        r"halo3\levels\multi\guardian\guardian",
    );
    check();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn campaign_store_without_a_manifest_lists_only_installed_missions() {
    let dir = std::env::temp_dir().join(format!("campaign-store-only-{}", std::process::id()));
    crate::new_maps::tests::store_level(&dir, "b30", "campaign", r"levels\b30\b30");
    assert!(has_installed_store_campaign(&dir));
    let (ms, _) = installed(&dir, &|_| false);
    assert_eq!(ms.len(), 1);
    let built = build_installed(&dir, &ms, &[1], &[0x65]).unwrap();
    assert_eq!(built[0].levels.len(), 1);
    assert_eq!(built[0].levels[0].scenario, r"levels\b30\halo1_b30");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn campaign_halo3_discovers_sierra_without_registering_guardian_or_shared_assets() {
    use crate::new_maps::tests::store_level_in;
    let dir = std::env::temp_dir().join(format!("campaign-sierra-{}", std::process::id()));
    store_level_in(&dir, "halo3", "guardian", "multiplayer", "disc", r"halo3\levels\multi\guardian\guardian");
    assert!(!has_installed_store_campaign(&dir));
    store_level_in(&dir, "halo3", "010_jungle", "campaign", "disc", r"halo3\levels\solo\010_jungle\010_jungle");
    let (ms, _) = installed(&dir, &|_| false);
    assert_eq!(ms.len(), 1);
    assert_eq!(ms[0].campaign.name, "Halo 3");
    let built = build_installed(&dir, &ms, &[1], &[0x65]).unwrap();
    assert_eq!(built[0].levels.len(), 1);
    assert_eq!(built[0].levels[0].names[0], "Sierra 117");
    let request = crate::level_boot::campaign_request(&built, "halo3_010_jungle", Default::default()).unwrap();
    assert_eq!(request.campaign, built[0].campaign_id);
    assert_eq!(request.map, built[0].levels[0].map_id);
    // A sparse installation keeps disc order and still resolves a later
    // mission without requiring all the intervening scenarios.
    store_level_in(&dir, "halo3", "050_floodvoi", "campaign", "disc", r"halo3\levels\solo\050_floodvoi\050_floodvoi");
    let (ms, _) = installed(&dir, &|_| false);
    let built = build_installed(&dir, &ms, &[1], &[0x65]).unwrap();
    assert_eq!(built[0].levels.len(), 2);
    assert_eq!(built[0].levels[1].names[0], "Floodgate");
    let request = crate::level_boot::campaign_request(&built, "halo3_050_floodvoi", Default::default()).unwrap();
    assert_eq!(request.map, built[0].levels[1].map_id);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Arrival and Epilogue hold a film that does not play. They are listed
/// first and last, and nothing that moves through the campaign stops in
/// one: not a new game, the next mission, or Resume.
#[test]
fn the_film_levels_of_halo3_do_not_break_the_missions_order() {
    let built = built(&[cl::HALO3]);
    let game = &built[0];
    let ids: Vec<u32> = game.levels.iter().map(|l| l.map_id).collect();
    let films: Vec<&str> = game.levels.iter().filter(|l| l.film).map(|l| l.map.as_str()).collect();
    assert_eq!(films, ["005_intro", "130_epilogue"]);
    assert_eq!((game.levels[0].names[0].as_str(), game.levels[10].names[0].as_str()), ("Arrival", "Epilogue"));
    assert_eq!(game.missions().len(), 9);
    assert_eq!(game.missions()[0].map, "010_jungle");

    let state = State {
        built: built.clone(),
        selection: Selection::default(),
        progress: Progress::memory(),
        cards: Default::default(),
    };
    let mut g = globals(4, 3, true);
    extend(&mut g, &built, &REGION).unwrap();
    let start = start_list(&g);
    let next = |map: u32| next_level(&start, game.campaign_id, state.next_from(map).unwrap_or(map));
    // Arrival goes on to Sierra 117, and Halo ends the campaign.
    assert_eq!(next(ids[0]), Some(ids[1]));
    assert_eq!(next(ids[1]), Some(ids[2]));
    assert_eq!(next(ids[8]), Some(ids[9]));
    assert_eq!(next(ids[9]), None);
    assert_eq!(next(ids[10]), None);
    assert_eq!(state.next_from(0x65), None, "a retail map");

    let last = |map: &str| CampaignProgress {
        last_map: Some(map.into()),
        checkpoint: true,
        ..CampaignProgress::default()
    };
    let resumed = |map: &str| last(map).resumed(game).map(|(l, same)| (l.map.clone(), same));
    assert_eq!(resumed("005_intro"), Some(("010_jungle".into(), false)));
    assert_eq!(resumed("020_base"), Some(("020_base".into(), true)));
    assert_eq!(resumed("130_epilogue"), Some(("130_epilogue".into(), true)));
}
