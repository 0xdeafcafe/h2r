use super::*;

fn halo1() -> CampaignManifest {
    CampaignManifest::parse(HALO1).unwrap()
}

/// The retail shape on the user's disc, as ids only: campaign 1 with ids
/// in the low hundreds, free slots `-1`.
fn retail() -> (Vec<u32>, Vec<u32>) {
    (
        vec![1, FREE, FREE, FREE],
        vec![0x1, 0x65, 0x69, 0x12d, 0x131, 0x325, FREE, FREE],
    )
}

#[test]
fn the_halo1_manifest_lists_its_ten_levels_in_order() {
    let m = halo1();
    assert_eq!(m.campaign.key, "halo1");
    let maps: Vec<&str> = m.levels.iter().map(|l| l.map.as_str()).collect();
    assert_eq!(
        maps,
        [
            "a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40"
        ]
    );
    assert_eq!(m.levels[3].name, "The Silent Cartographer");
    assert_eq!(m.levels[0].scenario_path(), "scenarios\\solo\\a10\\a10");
    CampaignManifest::parse(FIXTURE).unwrap();
}

/// Every Halo 1 level has a description, as Halo 2's levels do, and it
/// reaches the level-select record at `+0x250` in all nine languages, cut
/// to nothing: each fits the field's 127 units with its terminator.
#[test]
fn every_halo1_level_s_description_is_in_its_record() {
    let (c, m) = retail();
    let b = &build(&[halo1()], &c, &m).unwrap()[0];
    assert!(halo1().campaign.description.is_some());
    for (l, info) in b.levels.iter().zip(halo1().levels) {
        let want = info.description.expect("a description");
        assert!(!want.trim().is_empty() && want.chars().count() < DESCRIPTION_UNITS, "{want}");
        let r = ui_level_record(b.campaign_id, l, [0, 0]);
        for lang in 0..9 {
            let at = UI_LEVEL_DESCRIPTIONS + lang * DESCRIPTION_UNITS * 2;
            assert_eq!(utf16_from(&r[at..at + DESCRIPTION_UNITS * 2]), want, "{} {lang}", l.map);
        }
        // The name is where it was.
        assert_eq!(read_ui_level(&r).unwrap().3, info.name);
    }
    let r = ui_campaign_record(b);
    assert_eq!(
        utf16_from(&r[UI_CAMPAIGN_DESCRIPTIONS..UI_CAMPAIGN_DESCRIPTIONS + DESCRIPTION_UNITS * 2]),
        halo1().campaign.description.unwrap()
    );
}

/// A manifest an older import wrote has no descriptions: the built-in
/// ones fill it, and one the user wrote is kept.
#[test]
fn an_older_halo1_manifest_takes_the_built_in_descriptions() {
    let mut old = halo1();
    old.campaign.description = None;
    for l in &mut old.levels {
        l.description = None;
    }
    old.levels[1].description = Some("Mine.".into());
    let builtin = CampaignManifest::builtin("halo1").unwrap();
    assert_eq!(old.fill_from(&builtin), 10);
    assert_eq!(old.levels[1].description.as_deref(), Some("Mine."));
    assert_eq!(old.levels[0].description, halo1().levels[0].description);
    assert_eq!(old.campaign.description, halo1().campaign.description);
    assert_eq!(old.fill_from(&builtin), 0, "nothing left to fill");
    assert!(CampaignManifest::builtin("test").is_none());
}

#[test]
fn ids_come_after_retail_and_rise_in_play_order() {
    let (c, m) = retail();
    let built = build(&[halo1()], &c, &m).unwrap();
    assert_eq!(built.len(), 1);
    let b = &built[0];
    assert_eq!(b.campaign_id, 2);
    let ids: Vec<u32> = b.levels.iter().map(|l| l.map_id).collect();
    assert_eq!(ids, (0x1001..=0x100a).collect::<Vec<_>>());
    check_built(b).unwrap();
    let mut all: Vec<(u32, u32)> = m
        .iter()
        .map(|&id| (if id == FREE { FREE } else { 1 }, id))
        .collect();
    all.extend(b.levels.iter().map(|l| (b.campaign_id, l.map_id)));
    check(&all).unwrap();
}

#[test]
fn campaigns_are_ordered_by_order_then_key_and_never_share_ids() {
    let (c, m) = retail();
    let fixture = CampaignManifest::parse(FIXTURE).unwrap();
    let mut other = halo1();
    other.campaign.key = "halo1b".into();
    other.campaign.order = Some(10);
    for l in &mut other.levels {
        l.map = format!("{}_b", l.map);
        l.scenario = None;
    }
    let built = build(&[fixture, other, halo1()], &c, &m).unwrap();
    let keys: Vec<&str> = built.iter().map(|b| b.key.as_str()).collect();
    assert_eq!(keys, ["halo1", "halo1b", "test"]);
    assert_eq!(
        built.iter().map(|b| b.campaign_id).collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert_eq!(built[1].levels[0].map_id, 0x2001);
    assert_eq!(built[2].levels[0].map_id, 0x3001);
    let mut all = Vec::new();
    for b in &built {
        check_built(b).unwrap();
        all.extend(b.levels.iter().map(|l| (b.campaign_id, l.map_id)));
    }
    check(&all).unwrap();
}

#[test]
fn a_campaign_id_comes_after_the_largest_retail_one() {
    let built = build(&[halo1()], &[1, 5, FREE], &[]).unwrap();
    assert_eq!(built[0].campaign_id, 6);
    let built = build(&[halo1()], &[], &[]).unwrap();
    assert_eq!(built[0].campaign_id, 1);
}

#[test]
fn repeats_and_taken_ids_are_refused() {
    let (c, m) = retail();
    assert!(build(&[halo1(), halo1()], &c, &m).is_err());
    assert!(
        build(&[halo1()], &c, &[0x1003])
            .unwrap_err()
            .0
            .contains("taken")
    );
}

#[test]
fn manifests_are_validated() {
    let bad = |edit: &dyn Fn(&mut CampaignManifest)| {
        let mut m = halo1();
        edit(&mut m);
        m.validate().is_err()
    };
    assert!(bad(&|m| m.format = 2));
    assert!(bad(&|m| m.campaign.key = "Halo 1".into()));
    assert!(bad(&|m| m.campaign.name = " ".into()));
    assert!(bad(&|m| m.levels.clear()));
    assert!(bad(&|m| {
        let l = m.levels[0].clone();
        m.levels = vec![l; MAX_LEVELS + 1];
    }));
    assert!(bad(&|m| m.levels[1].map = "a10".into()));
    assert!(bad(&|m| m.levels[1].map = "A30".into()));
    assert!(bad(&|m| m.levels[1].map = "x".repeat(MAX_MAP_NAME + 1)));
    assert!(bad(&|m| m.levels[1].name = String::new()));
    assert!(bad(
        &|m| m.levels[1].scenario = Some("scenarios\\solo\\a30\\other".into())
    ));
    assert!(bad(
        &|m| m.levels[1].scenario = Some(format!("{}\\a30", "x".repeat(PATH_LEN)))
    ));
    assert!(bad(&|m| m.levels[1].picture = Some("No Such".into())));
    assert!(!bad(
        &|m| m.levels[1].scenario = Some("scenarios\\halo1\\a30".into())
    ));
    assert!(
        CampaignManifest::parse("format = 1\n[campaign]\nkey = \"x\"\nname = \"y\"\nextra = 1\n")
            .is_err()
    );
}

#[test]
fn the_rules_catch_a_shared_id_and_a_full_campaign() {
    assert!(check(&[(1, 5), (2, 5)]).is_err());
    assert!(check(&[(FREE, FREE), (FREE, FREE), (1, 5)]).is_ok());
    let full: Vec<(u32, u32)> = (0..=MAX_LEVELS as u32).map(|i| (2, 0x1001 + i)).collect();
    assert!(check(&full).is_err());
    assert!(check(&full[1..]).is_ok());
    let (c, m) = retail();
    let mut b = build(&[halo1()], &c, &m).unwrap().remove(0);
    b.levels.swap(0, 1);
    assert!(check_built(&b).is_err());
    b.levels.swap(0, 1);
    b.levels[0].map_id = FIRST_SHOWN_ID - 1;
    assert!(check_built(&b).is_err());
}

#[test]
fn records_read_back_field_for_field() {
    let (c, m) = retail();
    let b = build(&[halo1()], &c, &m).unwrap().remove(0);
    let l = &b.levels[2];
    let s = start_record(b.campaign_id, l);
    assert_eq!(
        read_start(&s),
        Some((2, 0x1003, "scenarios\\solo\\a50\\a50".into()))
    );
    assert_eq!(read_start(&free_start()), Some((FREE, FREE, String::new())));
    let u = ui_level_record(b.campaign_id, l, [0x6269_746d, 0xe6ec_04ca]);
    assert_eq!(u.len(), UI_LEVEL_LEN);
    assert_eq!(
        read_ui_level(&u),
        Some((
            2,
            0x1003,
            [0x6269_746d, 0xe6ec_04ca],
            "The Truth and Reconciliation".into()
        ))
    );
    // Every language holds the name and the description.
    let want = halo1().levels[2].description.clone().unwrap();
    for i in 0..9 {
        let at = UI_LEVEL_NAMES + i * 64;
        assert_eq!(utf16_from(&u[at..at + 64]), "The Truth and Reconciliation");
        let at = UI_LEVEL_DESCRIPTIONS + i * 256;
        assert_eq!(utf16_from(&u[at..at + 256]), want);
    }
    let k = ui_campaign_record(&b);
    assert_eq!(k.len(), UI_CAMPAIGN_LEN);
    assert_eq!(
        read_ui_campaign(&k),
        Some((2, "Halo: Combat Evolved".into()))
    );
    assert_eq!(UI_CAMPAIGN_DESCRIPTIONS + 9 * 256, UI_CAMPAIGN_LEN);
    assert_eq!(UI_LEVEL_DESCRIPTIONS + 9 * 256, UI_LEVEL_LEN);
}

#[test]
fn long_names_are_cut_to_fit_with_their_nul() {
    let mut m = halo1();
    m.levels[0].name = "é".repeat(40);
    let b = build(&[m], &[1], &[]).unwrap().remove(0);
    let u = ui_level_record(2, &b.levels[0], [0, 0]);
    let (_, _, _, name) = read_ui_level(&u).unwrap();
    assert_eq!(name.chars().count(), 31);
    assert_eq!(&u[UI_LEVEL_NAMES + 62..UI_LEVEL_NAMES + 64], &[0, 0]);
}

#[test]
fn a_level_carries_its_game_difficulty_skulls_seats_and_ends() {
    let text = r#"format = 1

[campaign]
key = "mixed"
name = "Mixed"

[[level]]
map = "a10"
name = "The Pillar of Autumn"
game = "halo1"
difficulty = "legendary"
skulls = ["iron", "low_gravity"]
coop = 2
start = 1
end = "tv_escape"

[[level]]
map = "05a_deltaapproach"
name = "Delta Halo"
"#;
    let m = CampaignManifest::parse(text).unwrap();
    let first = &m.levels[0];
    assert_eq!(first.game.as_deref(), Some("halo1"));
    assert_eq!(first.skulls, ["iron", "low_gravity"]);
    assert_eq!((first.coop, first.start, first.end.as_deref()), (Some(2), Some(1), Some("tv_escape")));
    assert_eq!(m.levels[1].game, None, "the campaign's own game");
    let back = CampaignManifest::parse(&toml::to_string(&m).unwrap()).unwrap();
    assert_eq!(back, m);
    for (from, bad, why) in [
        ("game = \"halo1\"", "game = \"halo5\"", "halo5"),
        ("difficulty = \"legendary\"", "difficulty = \"mythic\"", "mythic"),
        ("skulls = [\"iron\", \"low_gravity\"]", "skulls = [\"iron\", \"iron\"]", "twice"),
        ("coop = 2", "coop = 5", "1 to 4"),
        ("end = \"tv_escape\"", "end = \"\"", "end volume"),
    ] {
        let t = text.replacen(from, bad, 1);
        let e = CampaignManifest::parse(&t).unwrap_err().0;
        assert!(e.contains(why), "{bad}: {e}");
    }
    assert_eq!(LevelInfo::new("a10", "x").check_setup(), Ok(()));
}

#[test]
fn a_level_reads_back_on_its_own() {
    let mut level = LevelInfo::new("a10", "The \"Pillar\"");
    level.difficulty = Some("heroic".into());
    level.skulls = vec!["iron".into()];
    level.end = Some("tv_escape".into());
    let text = level.to_text().unwrap();
    assert_eq!(LevelInfo::parse(&text), Ok(level.clone()));
    assert_eq!(LevelInfo::parse(&text).unwrap().setup().difficulty, Some(2));
    level.skulls = vec!["nope".into()];
    assert!(level.to_text().unwrap_err().0.contains("nope"));
    assert!(LevelInfo::parse(&text.replace("heroic", "mythic")).unwrap_err().0.contains("mythic"));
}

/// The ids follow the installed set, so two machines disagree on them; the
/// identity (key and stem) is what names a level, and each side translates
/// it to its own ids.
#[test]
fn a_level_is_named_by_key_and_stem_and_ids_are_local() {
    let (c, m) = retail();
    let mut other = CampaignManifest::parse(FIXTURE).unwrap();
    other.campaign.order = Some(-5);
    let both = build(&[halo1(), other.clone()], &c, &m).unwrap();
    let only = build(&[halo1()], &c, &m).unwrap();
    let (key, stem) = ("halo1", only[0].levels[1].stem().unwrap());
    let a = local_ids(&only, key, &stem).unwrap();
    let b = local_ids(&both, key, &stem).unwrap();
    assert_eq!(a.0, only[0].campaign_id);
    assert_eq!(a.1, only[0].levels[1].map_id);
    assert_ne!(a, b, "installing another campaign moves the ids");
    let test = both.iter().find(|b| b.key == "test").unwrap();
    assert_eq!(local_ids(&both, "test", "03a_oldmombasa").map(|i| i.0), Some(test.campaign_id));
    assert_eq!(local_ids(&only, "test", "03a_oldmombasa"), None, "not installed here");
    assert_eq!(local_ids(&only, key, "no_such_level"), None);
}

/// A campaign made in Studio lists maps other campaigns have: each level has
/// an id of its own, so its settings, progress and next level are its own.
#[test]
fn two_campaigns_may_list_the_same_map() {
    let (c, m) = retail();
    let mut other = halo1();
    other.campaign.key = "other".into();
    other.levels.truncate(2);
    other.levels[0].skulls = vec!["low_gravity".into(), "iron".into()];
    other.levels[0].difficulty = Some("heroic".into());
    let built = build(&[halo1(), other], &c, &m).unwrap();
    let (first, second) = (&built[0].levels[0], &built[1].levels[0]);
    assert_eq!((&*first.map, &*second.map), ("a10", "a10"));
    assert_ne!(first.map_id, second.map_id);
    assert!(first.setup.is_empty());
    assert_eq!(second.setup.difficulty, Some(2));
    assert_eq!(second.setup.skulls, [11, 16], "in the engine's order");
    let ids = built.iter().flat_map(|b| b.levels.iter().map(|l| (b.campaign_id, l.map_id)));
    check(&ids.collect::<Vec<_>>()).unwrap();
}

/// Every setting is in the identity two consoles compare, so a guest with
/// another copy of the campaign is told apart.
#[test]
fn a_settings_identity_changes_with_each_setting() {
    let base = LevelInfo::new("a10", "x");
    let edits: [fn(&mut LevelInfo); 5] = [
        |l| l.difficulty = Some("easy".into()),
        |l| l.skulls = vec!["iron".into()],
        |l| l.coop = Some(2),
        |l| l.start = Some(0),
        |l| l.end = Some("tv_end".into()),
    ];
    let mut seen = vec![base.setup().identity()];
    for edit in edits {
        let mut l = base.clone();
        edit(&mut l);
        assert!(!l.setup().is_empty());
        seen.push(l.setup().identity());
    }
    let distinct: BTreeSet<&String> = seen.iter().collect();
    assert_eq!(distinct.len(), seen.len(), "{seen:?}");
}

/// Halo 3's list holds the two film levels in their places, marked, and a
/// campaign file keeps the mark. No film is asked for as a mission.
#[test]
fn films_are_listed_in_place_and_passed_over() {
    let m = CampaignManifest::builtin("halo3").unwrap();
    let films: Vec<_> = m.levels.iter().map(|l| l.film).collect();
    assert_eq!(films.iter().filter(|f| **f).count(), 2);
    assert!(films[0] && films[10] && films.len() == 11);
    assert_eq!(CampaignManifest::parse(&m.to_text().unwrap()).unwrap(), m);
    assert!(!halo1().to_text().unwrap().contains("film"));

    let (c, ids) = retail();
    let built = build(&[m], &c, &ids).unwrap().remove(0);
    let id = |i: usize| built.levels[i].map_id;
    assert_eq!(built.past_films(id(0)), None);
    assert_eq!(built.past_films(id(9)), Some(id(10)));
    assert_eq!(built.mission_after(id(0)).unwrap().map, "010_jungle");
    assert!(built.mission_after(id(9)).is_none());
    assert_eq!(built.missions().len(), 9);
    // With only a film installed there is still a level to start.
    let mut one = built.clone();
    one.levels.truncate(1);
    assert_eq!(one.missions()[0].map, "005_intro");
}
