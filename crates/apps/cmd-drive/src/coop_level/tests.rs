use super::*;

fn manifest(key: &str, order: Option<i32>, maps: &[(&str, &str)]) -> CampaignManifest {
    let mut text = format!("format = 1\n\n[campaign]\nkey = \"{key}\"\nname = \"{key}\"\n");
    if let Some(o) = order {
        text.push_str(&format!("order = {o}\n"));
    }
    for (map, name) in maps {
        text.push_str(&format!("\n[[level]]\nmap = \"{map}\"\nname = \"{name}\"\n"));
    }
    CampaignManifest::parse(&text).unwrap()
}

fn lists() -> Vec<CampaignManifest> {
    vec![
        manifest("halo3", Some(30), &[("sierra117", "Sierra 117"), ("crows_nest", "Crow's Nest")]),
        manifest("halo1", Some(10), &[("a10", "Pillar"), ("a30", "Halo"), ("a50", "Truth")]),
        manifest("extra", Some(90), &[("x1", "X")]),
    ]
}

#[test]
fn the_picker_lists_below_halo_2_then_halo_2_then_the_rest() {
    assert_eq!(picker_keys(&lists()), ["halo1", "halo2", "halo3", "extra"]);
    assert_eq!(picker_keys(&[]), ["halo2"]);
}

#[test]
fn halo_2_needs_no_pick_and_takes_no_level() {
    assert_eq!(resolve(Title::Halo2, None, &lists()).unwrap(), None);
    assert!(resolve(Title::Halo2, Some("a30"), &lists()).is_err());
}

#[test]
fn a_level_resolves_by_map_or_name_to_its_picker_row_and_place() {
    let t = resolve(Title::Halo1, Some("a30"), &lists()).unwrap().unwrap();
    assert_eq!((t.campaign_row, t.level_index, t.map.as_str()), (0, 1, "a30"));
    assert_eq!(t.label(), "halo1 a30 (Halo)");
    let by_name = resolve(Title::Halo1, Some("TRUTH"), &lists()).unwrap().unwrap();
    assert_eq!(by_name.map, "a50");
    let h3 = resolve(Title::Halo3, Some("crows_nest"), &lists()).unwrap().unwrap();
    assert_eq!((h3.campaign_row, h3.level_index), (2, 1));
}

#[test]
fn no_level_means_the_campaigns_first() {
    let t = resolve(Title::Halo3, None, &lists()).unwrap().unwrap();
    assert_eq!((t.map.as_str(), t.level_index), ("sierra117", 0));
}

#[test]
fn an_unknown_level_or_a_missing_campaign_says_what_there_is() {
    let e = resolve(Title::Halo1, Some("zz"), &lists()).unwrap_err().to_string();
    assert!(e.contains("a10, a30, a50"), "{e}");
    let e = resolve(Title::Halo3, None, &lists()[1..]).unwrap_err().to_string();
    assert!(e.contains("no `halo3` campaign") && e.contains("halo1"), "{e}");
}

#[test]
fn installed_reads_manifests_and_adds_halo_1_for_extras() {
    let dir = std::env::temp_dir().join(format!("h2-coop-level-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let at = dir.join("campaigns").join("halo3");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(
        at.join(MANIFEST_FILE),
        lists()[0].to_text().unwrap(),
    )
    .unwrap();
    // A manifest in a folder of another name is not installed.
    let wrong = dir.join("campaigns").join("other");
    std::fs::create_dir_all(&wrong).unwrap();
    std::fs::write(wrong.join(MANIFEST_FILE), lists()[1].to_text().unwrap()).unwrap();
    let keys = |v: Vec<CampaignManifest>| v.into_iter().map(|m| m.campaign.key).collect::<Vec<_>>();
    assert_eq!(keys(installed(&dir, false)), ["halo3"]);
    assert_eq!(keys(installed(&dir, true)), ["halo3", "halo1"]);
    assert!(installed(&dir.join("none"), false).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn titles_parse_from_their_keys() {
    for t in [Title::Halo1, Title::Halo2, Title::Halo3] {
        assert_eq!(Title::parse(t.key()), Some(t));
    }
    assert_eq!(Title::parse("halo4"), None);
    assert_eq!(Title::default(), Title::Halo2);
}
