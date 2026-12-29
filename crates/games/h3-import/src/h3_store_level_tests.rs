use super::*;
use tags::repo::TagRepo;
use tags::repo::{Body, Node, Region, Tree};

fn content() -> std::path::PathBuf {
    crate::repo_root().join("content")
}

fn weap(path: &str) -> Object {
    Object { group: "weap".into(), path: path.into() }
}

fn key(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

#[test]
fn source_bsp_indices_keep_zone_order_and_refuse_missing_members() {
    let all = [Some("first"), None, Some("third")];
    assert_eq!(scenario_bsps(&all, [2, 0]).unwrap(), ["third", "first"]);
    assert!(scenario_bsps(&all, [0, 1]).unwrap_err().contains("BSP 1"));
    assert!(scenario_bsps(&all, [0, 3]).unwrap_err().contains("BSP 3"));
}

#[test]
fn campaign_item_requires_the_direct_tag_exported_from_this_mission() {
    let item = weap(r"objects\weapons\rifle\assault_rifle\assault_rifle");
    let expected = item.key(Game::Halo3.prefix());
    let mut written = BTreeMap::from([(key(b"itmc", &expected.path), Vec::new())]);
    assert!(campaign_item(&written, &item).is_err());
    written.insert(expected.clone(), Vec::new());
    assert_eq!(campaign_item(&written, &item).unwrap(), expected);
}

#[test]
fn a_mission_exports_the_bodies_it_places_that_its_squads_did_not_bring() {
    let place = |block: &'static str, group: &str, path: &str| scenario::Placement {
        block,
        object: Some(Object { group: group.into(), path: path.into() }),
        ..Default::default()
    };
    let placements = [
        place("bipeds", "bipd", r"objects\characters\marine\marine"),
        place("bipeds", "bipd", r"objects\characters\marine\marine"),
        place("bipeds", "bipd", r"objects\characters\grunt\grunt"),
        place("bipeds", "bipd", r"objects\characters\made_up\made_up"),
        place("scenery", "scen", r"objects\characters\brute\brute"),
        scenario::Placement { block: "bipeds", ..Default::default() },
    ];
    let names = |losses: &[(TagKey, String)]| -> Vec<&str> {
        placed_only(&placements, losses).into_iter().map(|a| a.biped()).collect()
    };
    assert_eq!(names(&[]), [r"objects\characters\marine\marine", r"objects\characters\grunt\grunt"]);
    // A unit a squad brought is not converted twice.
    let grunt = key(b"bipd", r"halo3\objects\characters\grunt\grunt");
    assert_eq!(names(&[(grunt, "a line".into())]), [r"objects\characters\marine\marine"]);
}

#[test]
fn guardian_authors_its_fog_and_sky() {
    let c = content_of(&content(), "guardian").unwrap();
    let fog = c.fog.expect("Guardian authors its Halo 2 fog");
    assert!(fog.max_density > 0.0 && fog.start_distance < fog.opaque_distance);
    assert!(c.sky_fallback.iter().all(|c| (0.0..=1.0).contains(c)) && c.sky_fallback != [0.0; 3]);
}

#[test]
fn loose_map_uses_source_atmosphere_but_rejects_invalid_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let levels = dir.path().join("halo3/levels");
    std::fs::create_dir_all(&levels).unwrap();
    let source = content_of(dir.path(), "custom").unwrap();
    assert_eq!(source, LevelContent { fog: None, sky_fallback: [0.0; 3], clouds: None, world: None });
    std::fs::write(levels.join("custom.toml"), "[fog").unwrap();
    assert!(content_of(dir.path(), "custom").unwrap_err().contains("custom.toml"));
}

#[test]
fn level_content_reads_a_fog_and_a_sky_and_refuses_the_rest() {
    const FOG: &str = "[fog]\ncolor = [0.5, 0.5, 1]\ndensity = 0.4\nstart = 2\nopaque = 50.0\n";
    let good = format!("{FOG}[sky]\nfallback_color = [0.25, 0.5, 1]\n");
    let c = parse_content(&good).unwrap();
    assert_eq!(c.sky_fallback, [0.25, 0.5, 1.0]);
    let fog = c.fog.unwrap();
    assert_eq!(fog.color, [0.5, 0.5, 1.0]);
    assert_eq!((fog.max_density, fog.start_distance, fog.opaque_distance), (0.4, 2.0, 50.0));
    // No [fog]: Halo 3's own atmosphere (docs/games/h3/scenario.md).
    let bare = parse_content("[sky]\nfallback_color = [0.25, 0.5, 1]\n").unwrap();
    assert_eq!(bare.fog, None);
    for (bad, says) in [
        ("base = 'lockout'\n", "unknown key base"),
        ("fog = 1\n[sky]\nfallback_color = [0, 0, 0]\n", "[fog] is a table"),
        ("far = 1\n[fog]\n", "unknown key far"),
        ("[fog]\ncolor = [0,0]\ndensity = 0.4\nstart = 2\nopaque = 50\n", "three numbers"),
        ("[fog]\ncolor = [0,0,2]\ndensity = 0.4\nstart = 2\nopaque = 50\n", "channel"),
        ("[fog]\ncolor = [0,0,0]\ndensity = 0\nstart = 2\nopaque = 50\n", "density"),
        ("[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 60\nopaque = 50\n", "not below"),
        ("[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 2\n", "opaque"),
        ("[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 2\nopaque = 50\nfar = 1\n", "unknown key far"),
    ] {
        let e = parse_content(bad).unwrap_err();
        assert!(e.contains(says), "{bad:?}: {e}");
    }
    for (sky, says) in [
        ("", "no [sky]"),
        ("[sky]\n", "no fallback_color"),
        ("[sky]\nfallback_color = [0, 0]\n", "three numbers"),
        ("[sky]\nfallback_color = [0, 0, 1.5]\n", "channel"),
        ("[sky]\nfallback_color = [0, 0, 0]\nmodel = 'x'\n", "unknown key model"),
    ] {
        let e = parse_content(&format!("{FOG}{sky}")).unwrap_err();
        assert!(e.contains(says), "{sky:?}: {e}");
    }
}

/// `[clouds]` is a `sky-clouds` document's fields: a field left out keeps
/// its default, an unknown or out-of-range one is refused, and none means
/// the level keeps the clouds its sky paints, as every authored level does.
#[test]
fn level_content_reads_an_optional_cloud_layer() {
    const BASE: &str = "[fog]\ncolor = [0.5, 0.5, 1]\ndensity = 0.4\nstart = 2\nopaque = 50.0\n[sky]\nfallback_color = [0.25, 0.5, 1]\n";
    assert_eq!(parse_content(BASE).unwrap().clouds, None);
    let c = parse_content(&format!("{BASE}[clouds]\ncoverage = 0.5\nwind = [1, 2]\n")).unwrap().clouds.unwrap();
    assert_eq!((c.coverage, c.wind), (0.5, [1.0, 2.0]));
    assert_eq!(c.density, sky_clouds::SkyClouds::default().density);
    for (bad, says) in [("[clouds]\nfluffiness = 1\n", "[clouds]"), ("[clouds]\ndensity = -1\n", "density")] {
        let e = parse_content(&format!("{BASE}{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad:?}: {e}");
    }
    for stem in ["riverworld", "guardian"] {
        assert_eq!(content_of(&content(), stem).unwrap().clouds, None, "{stem}");
    }
}

/// `[world]` is a `wrld` document's fields: a kind and the angles it
/// takes; an unknown kind, a field of another kind or one out of range is
/// refused; none is the default planet. Every authored Halo 3 level names
/// its world.
#[test]
fn level_content_reads_an_optional_world_and_every_level_has_one() {
    use sky_light::world::WorldKind;
    const BASE: &str = "[sky]\nfallback_color = [0.25, 0.5, 1]\n";
    assert_eq!(parse_content(BASE).unwrap().world, None);
    let w = parse_content(&format!("{BASE}[world]\nkind = 'planet'\nlatitude = 40.0\n")).unwrap().world.unwrap();
    assert_eq!((w.kind, w.latitude), (WorldKind::Planet, Some(40.0)));
    for (bad, says) in [
        ("[world]\nkind = 'moon'\n", "[world]"),
        ("[world]\nkind = 'fixed'\nlatitude = 3.0\n", "latitude"),
        ("[world]\nkind = 'planet'\nlatitude = 91.0\n", "latitude"),
        ("[world]\nlatitude = 3.0\n", "[world]"),
    ] {
        let e = parse_content(&format!("{BASE}{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad:?}: {e}");
    }
    let dir = content().join("halo3").join("levels");
    let mut stems: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".toml").map(str::to_owned))
        .collect();
    stems.sort();
    assert!(stems.len() >= 11, "{stems:?}");
    for stem in &stems {
        let c = content_of(&content(), stem).unwrap();
        assert!(c.world.is_some(), "{stem} names its world");
    }
    assert_eq!(content_of(&content(), "riverworld").unwrap().world.map(|w| (w.kind, w.latitude)), Some((WorldKind::Planet, Some(40.0))));
}

/// The stored layer's fallback sun is the sky's: Valhalla's (0.641, 0.299,
/// 0.707) is heading 25, elevation 45; without a sky sun it keeps its own,
/// and no layer gives no document.
#[test]
fn the_stored_cloud_layer_takes_the_sky_s_sun() {
    let c = sky_clouds::SkyClouds::default();
    let doc = clouds_document(Some(c), Some([0.641, 0.299, 0.707])).unwrap();
    let back = sky_clouds::SkyClouds::parse(&doc).unwrap();
    assert!((back.sun_azimuth_deg - 25.0).abs() < 0.05, "{}", back.sun_azimuth_deg);
    assert!((back.sun_elevation_deg - 45.0).abs() < 0.05, "{}", back.sun_elevation_deg);
    let own = sky_clouds::SkyClouds::parse(&clouds_document(Some(c), None).unwrap()).unwrap();
    assert_eq!((own.sun_azimuth_deg, own.sun_elevation_deg), (c.sun_azimuth_deg, c.sun_elevation_deg));
    assert_eq!(clouds_document(None, Some([0.0, 0.0, 1.0])), None);
}

#[test]
fn placement_errors_for_exported_tags_use_the_scenario_s_objects_key() {
    let k = losses_key("levels\\multi\\Guardian\\guardian");
    assert_eq!(k, key(b"scnr", "halo3\\levels\\multi\\guardian\\guardian\\objects"));
    assert!(Game::Halo3.owns(&k));
}

#[test]
fn optional_losses_do_not_reject_a_level_or_mask_a_failed_export_or_placement() {
    let path = r"levels\multi\guardian\guardian";
    let item = key(b"weap", r"halo3\items\example");
    let effect = key(b"effe", r"halo3\fx\unused");
    let shader = key(b"rmsh", r"halo3\shaders\unused@none");
    let mut objects = Objects::default();
    objects.written.insert(item.clone(), Vec::new());
    objects.losses.push((effect.clone(), "no playable parts".into()));
    let mut step = LevelStep::default();
    step.native_losses.push((shader.clone(), "unsupported family".into()));
    step.collect_diagnostics(path, &Report::default(), vec![], objects, vec![(item.clone(), "simplified".into())]);
    assert!(step.unmapped.is_empty());
    assert_eq!(step.losses.iter().map(|(k, _)| k).collect::<Vec<_>>(), [&effect, &item, &shader]);

    let mut step = LevelStep::default();
    step.unmapped.push((effect.clone(), "write failed".into()));
    let mut report = Report::default();
    report.unmapped.push(scenario::Unmapped {
        key: item.clone(), why: "missing collection".into(), dropped: true, count: 1,
    });
    let mut objects = Objects::default();
    objects.written.insert(item.clone(), Vec::new());
    step.collect_diagnostics(path, &report, vec![], objects, vec![]);
    assert_eq!(step.unmapped, [
        (effect, "write failed".into()),
        (losses_key(path), format!("{item}: not placed: missing collection")),
    ]);
}

#[test]
fn the_rows_give_each_halo3_item_its_halo2_and_halo1_tags() {
    let rows = Rows::read(&content()).unwrap();
    // Every Halo 3 row is a full path under halo3\.
    for (_, row) in &rows.halo3.roles {
        if let Row::Tag(p) = row {
            assert!(Game::Halo3.owns(&p.key), "{}", p.key);
        }
    }
    let ar = weap("objects\\weapons\\rifle\\assault_rifle\\assault_rifle");
    let smg = weap("objects\\weapons\\rifle\\smg\\smg");
    let h2_smg = key(b"weap", "objects\\weapons\\rifle\\smg\\smg");
    let h1_ar = key(b"weap", "halo1\\weapons\\assault rifle\\assault rifle");
    assert_eq!(rows.role(&ar.key("halo3\\")), Some("weapon.rifle.automatic"));
    assert_eq!(rows.halo2(&ar).unwrap(), h2_smg);
    // The SMG is its own weapon under halo3; Halo 2 and Halo 1 alias it to their automatic rifle.
    assert_eq!(rows.role(&smg.key("halo3\\")), Some("weapon.smg"));
    assert_eq!(rows.halo2(&smg).unwrap(), h2_smg);
    assert_eq!(rows.halo1(&smg).unwrap(), h1_ar);
    // The detached turrets are weapons under halo3, in the group of the weapon and not the vehicle of
    // the same path; Halo 2 and Halo 1 drop them (Halo 2 has no detach).
    let mg = weap("objects\\weapons\\turret\\machinegun_turret\\machinegun_turret");
    let pc = weap("objects\\weapons\\turret\\plasma_cannon\\plasma_cannon");
    assert_eq!(rows.role(&mg.key("halo3\\")), Some("weapon.turret.machinegun"));
    assert_eq!(rows.role(&pc.key("halo3\\")), Some("weapon.turret.plasma"));
    for w in [&mg, &pc] {
        assert!(rows.halo2(w).unwrap_err().contains("none"));
        assert!(rows.halo1(w).unwrap_err().contains("none"));
    }
    assert_eq!(rows.halo1(&ar).unwrap(), h1_ar);
    // Halo 1 has no battle rifle: its alias sends it to the assault rifle.
    let br = weap("objects\\weapons\\rifle\\battle_rifle\\battle_rifle");
    assert_eq!(rows.halo1(&br).unwrap(), h1_ar);
    // The flamethrower is Halo 2's shotgun, so a halo1 build places Halo 1's
    // shotgun: the role the build reads off the Halo 2 tag.
    let flame = weap("objects\\weapons\\turret\\flamethrower\\flamethrower");
    assert_eq!(rows.halo2(&flame).unwrap(), key(b"weap", "objects\\weapons\\rifle\\shotgun\\shotgun"));
    assert_eq!(rows.halo1(&flame).unwrap(), key(b"weap", "halo1\\weapons\\shotgun\\shotgun"));
    // A Halo 3 weapon Halo 2 lacks swaps to its nearest (the hammer to the
    // sword); a tag no row names is named.
    let hammer = weap("objects\\weapons\\melee\\gravity_hammer\\gravity_hammer");
    assert_eq!(rows.halo2(&hammer).unwrap(), key(b"weap", "objects\\weapons\\melee\\energy_blade\\energy_blade"));
    let e = rows.halo2(&weap("objects\\weapons\\x\\x")).unwrap_err();
    assert!(e.contains("halo3.sandbox.yaml"), "{e}");
}

/// Check the catalog defaults before a complete optional weapon port is
/// applied. An alias in Halo 2 can differ from the one in Halo 1.
#[test]
fn the_mauler_spiker_hammer_and_laser_have_a_row_in_every_sandbox() {
    let rows = Rows::read(&content()).unwrap();
    let h2 = |path: &str| key(b"weap", path);
    for (tag, role, halo2, halo1) in [
        (
            "objects\\weapons\\pistol\\excavator\\excavator",
            "weapon.mauler",
            "objects\\weapons\\rifle\\shotgun\\shotgun",
            "halo1\\weapons\\shotgun\\shotgun",
        ),
        (
            "objects\\weapons\\rifle\\spike_rifle\\spike_rifle",
            "weapon.spiker",
            "objects\\weapons\\rifle\\plasma_rifle\\plasma_rifle",
            "halo1\\weapons\\needler\\needler",
        ),
        (
            "objects\\weapons\\melee\\gravity_hammer\\gravity_hammer",
            "weapon.gravity.hammer",
            "objects\\weapons\\melee\\energy_blade\\energy_blade",
            "halo1\\weapons\\energy sword\\energy sword",
        ),
        (
            "objects\\weapons\\support_high\\spartan_laser\\spartan_laser",
            "weapon.spartan.laser",
            "objects\\weapons\\support_high\\rocket_launcher\\rocket_launcher",
            "halo1\\weapons\\rocket launcher\\rocket launcher",
        ),
    ] {
        let w = weap(tag);
        assert_eq!(rows.role(&w.key("halo3\\")), Some(role), "{tag}");
        assert_eq!(rows.halo2(&w).unwrap(), h2(halo2), "{role}: the halo2 sandbox's row");
        assert_eq!(Rows::row(&rows.halo1, role).unwrap(), h2(halo1), "{role}: the halo1 sandbox's row");
        for s in [&rows.halo2, &rows.halo1] {
            assert!(!matches!(s.role_row(role), None | Some(Row::None)), "{role}: {} has no row", s.file);
        }
    }
}

/// Halo 3's vehicles have halo3 rows; a vehicle Halo 2 or Halo 1 has no
/// counterpart for swaps to its nearest there (the Mongoose to the Ghost,
/// the machine-gun turret to the Shade, the Prowler to the Ghost), never
/// to none, but for the Elephant and Cyberdyne's security camera, which
/// both drop. Every row has a Halo 2
/// template (the Chopper the warthog, the Hornet the Pelican); a placed
/// `warthog_gauss` is the rocket warthog.
#[test]
fn the_rows_send_each_halo3_vehicle_to_a_vehicle_of_every_sandbox() {
    let rows = Rows::read(&content()).unwrap();
    let vehi = |path: &str| Object { group: "vehi".into(), path: path.into() };
    let warthog = vehi("objects\\vehicles\\warthog\\warthog");
    assert_eq!(rows.role(&warthog.key("halo3\\")), Some("vehicle.warthog"));
    assert_eq!(rows.halo2(&warthog).unwrap(), key(b"vehi", "objects\\vehicles\\warthog\\warthog"));
    assert_eq!(rows.halo1(&warthog).unwrap(), key(b"vehi", "halo1\\vehicles\\warthog\\warthog"));
    let mongoose = vehi("objects\\vehicles\\mongoose\\mongoose");
    assert_eq!(rows.role(&mongoose.key("halo3\\")), Some("vehicle.mongoose"));
    assert_eq!(rows.halo2(&mongoose).unwrap(), key(b"vehi", "objects\\vehicles\\ghost\\ghost"));
    assert_eq!(rows.halo1(&mongoose).unwrap(), key(b"vehi", "halo1\\vehicles\\ghost\\ghost"));
    let turret = vehi("objects\\weapons\\turret\\machinegun_turret\\machinegun_turret");
    assert_eq!(rows.halo2(&turret).unwrap(), key(b"vehi", "objects\\vehicles\\c_turret_ap\\c_turret_ap"));
    assert!(rows.halo1(&turret).is_ok());
    let prowler = vehi("objects\\vehicles\\mauler\\mauler");
    assert_eq!(rows.role(&prowler.key("halo3\\")), Some("vehicle.prowler"));
    assert_eq!(rows.halo2(&prowler).unwrap(), key(b"vehi", "objects\\vehicles\\ghost\\ghost"));
    let gauss = vehi("objects\\vehicles\\warthog\\warthog_gauss");
    assert_eq!(rows.role(&gauss.key("halo3\\")), Some("vehicle.warthog.rocket"));
    // Avalanche places its own: each has the plain one's role and a template.
    for (path, role) in [
        (r"objects\vehicles\warthog\warthog_snow", "vehicle.warthog"),
        (r"objects\vehicles\mongoose\mongoose_snow", "vehicle.mongoose"),
        (r"objects\vehicles\ghost\ghost_snow", "vehicle.ghost"),
        (r"objects\vehicles\scorpion\scorpion_snow", "vehicle.scorpion"),
        (r"objects\levels\dlc\sidewinder\hornet_lite\hornet_lite", "vehicle.hornet"),
    ] {
        assert_eq!(rows.role(&vehi(path).key("halo3\\")), Some(role), "{path}");
        assert!(rows.halo2(&vehi(path)).is_ok(), "{path}");
        assert!(h3_convert::vehicles::template_of(path).is_some(), "{path}");
    }
    let elephant = vehi("objects\\levels\\multi\\shrine\\behemoth\\behemoth");
    assert!(rows.halo2(&elephant).unwrap_err().contains("none"));
    for (role, row) in &rows.halo3.roles {
        if !role.starts_with("vehicle.") {
            continue;
        }
        let Row::Tag(p) = row else { panic!("{role}: a Halo 3 vehicle role is none") };
        assert_eq!(p.key.group, FourCC(*b"vehi"), "{role}");
        let path = p.key.path.strip_prefix("halo3\\").unwrap();
        assert!(h3_convert::vehicles::template_of(path).is_some(), "{role}: {path}");
        for s in [&rows.halo2, &rows.halo1] {
            if role == "vehicle.elephant" || role == "vehicle.camera.security" {
                assert!(matches!(s.role_row(role), Some(Row::None)), "{role}: {}", s.file);
            } else {
                assert!(matches!(s.role_row(role), Some(Row::Tag(_))), "{role}: {} has no vehicle for it", s.file);
            }
        }
    }
}

#[test]
fn item_rows_print_both_sandboxes_and_name_no_halo1_row() {
    let mut rows = Rows::read(&content()).unwrap();
    let place = |object: Object| scenario::Placement {
        block: "weapons",
        index: 0,
        object: Some(object),
        position: [0.0; 3],
        rotation: [0.0; 3],
        bsp: 0,
        mp: None,
        ..scenario::Placement::default()
    };
    let ar = weap("objects\\weapons\\rifle\\assault_rifle\\assault_rifle");
    let src = scenario::Source {
        path: "levels\\multi\\test\\test".into(),
        starts: Vec::new(),
        placements: vec![place(ar.clone()), place(ar.clone())],
        profiles: Vec::new(),
        ..scenario::Source::default()
    };
    let (lines, misses) = item_rows(&rows, &src);
    assert_eq!(lines.len(), 1, "one line per tag: {lines:?}");
    assert!(lines[0].contains("weapon.rifle.automatic") && lines[0].contains("halo1\\weapons\\assault rifle"), "{lines:?}");
    assert!(misses.is_empty());
    rows.halo1.roles.insert("weapon.rifle.automatic".into(), Row::None);
    let (_, misses) = item_rows(&rows, &src);
    assert_eq!(misses.len(), 1);
    assert!(misses[0].1.contains("halo1 sandbox"), "{misses:?}");
}

fn node(size: u32, count: u32, fields: Vec<(u32, Value)>) -> Node {
    Node { bytes: vec![0x11; (size * count) as usize], count, size, align: 4, fields }
}

/// A collection of `items`, each entry a weight and a reference.
fn collection(k: &TagKey, items: &[&TagKey]) -> LooseTag {
    collection_with(k, items, "")
}

/// [`collection`] whose entries all name `variant`.
fn collection_with(k: &TagKey, items: &[&TagKey], variant: &str) -> LooseTag {
    let mut root = node(0xc, 1, vec![(0, Value::Block(1))]);
    root.bytes = vec![0; 0xc];
    let mut fields: Vec<(u32, Value)> = Vec::new();
    for (i, k) in items.iter().enumerate() {
        fields.push((0x10 * i as u32 + 4, Value::Ref((*k).clone())));
        if !variant.is_empty() {
            fields.push((0x10 * i as u32 + 0xc, Value::String(variant.into())));
        }
    }
    let entries = node(0x10, items.len() as u32, fields);
    LooseTag {
        key: k.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![root, entries],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

#[test]
fn a_spiker_collection_preserves_only_the_spiker_role() {
    let rows = Rows::read(&content()).unwrap();
    let spiker = weap(r"objects\weapons\rifle\spike_rifle\spike_rifle");
    let plasma = weap(r"objects\weapons\rifle\plasma_rifle\plasma_rifle");
    let original = spiker.key(Game::Halo3.prefix());
    let shared = rows.halo2(&spiker).unwrap();
    assert_eq!(shared, rows.halo2(&plasma).unwrap());
    // A partial import uses the shared collection, whose role remains plasma rifle.
    assert_eq!(rows.halo1(&spiker).unwrap(), rows.halo1(&plasma).unwrap());
    let fallback = key(b"itmc", r"multiplayer\single_weapons\plasma_rifle");
    let own = arsenal::weapon_collection(Game::Halo3.prefix(), &original).unwrap().to_store().unwrap().tag;
    assert_eq!(own.key, key(b"itmc", r"halo3\multiplayer\single_weapons\spike_rifle"));
    assert_eq!(Collections::only_entry(&own), Some((original.clone(), String::new())));
    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    repo.put(&collection(&fallback, &[&shared])).unwrap();
    repo.put(&own).unwrap();
    let collections = Collections::read(&mut repo).unwrap();
    let local = BTreeMap::from([(original.clone(), own.key.clone())]);
    assert_eq!(multiplayer_item(&rows, &collections, &local, &spiker).unwrap(), own.key);
    assert_eq!(multiplayer_item(&rows, &collections, &local, &plasma).unwrap(), fallback);
    // A collection from another map is insufficient without a complete local export.
    assert_eq!(multiplayer_item(&rows, &collections, &BTreeMap::new(), &spiker).unwrap(), fallback);
    assert_eq!(campaign_item(&BTreeMap::from([(original.clone(), Vec::new())]), &spiker).unwrap(), original);
    let src = scenario::Source {
        placements: vec![scenario::Placement {
            block: "weapons",
            object: Some(spiker),
            ..scenario::Placement::default()
        }],
        ..scenario::Source::default()
    };
    let (lines, _) = placement_rows(&rows, &src, &local);
    assert!(lines[0].contains(r"halo1\weapons\needler\needler"));
    let (lines, _) = item_rows(&rows, &src);
    assert!(lines[0].contains(r"halo1\weapons\plasma rifle\plasma rifle"));
}

#[test]
fn a_local_hammer_keeps_its_role_without_turning_swords_into_hammers() {
    let rows = Rows::read(&content()).unwrap();
    let hammer = weap(r"objects\weapons\melee\gravity_hammer\gravity_hammer");
    let sword = weap(r"objects\weapons\melee\energy_blade\energy_blade");
    let original = hammer.key(Game::Halo3.prefix());
    let shared = rows.halo2(&hammer).unwrap();
    assert_eq!(shared, rows.halo2(&sword).unwrap());
    assert!(matches!(WeaponPort::for_role(rows.role_of(&hammer).unwrap()), Some(WeaponPort::Hammer)));
    assert!(WeaponPort::for_role(rows.role_of(&sword).unwrap()).is_none());
    let fallback = key(b"itmc", r"multiplayer\single_weapons\energy_blade");
    let own = arsenal::weapon_collection(Game::Halo3.prefix(), &original).unwrap().to_store().unwrap().tag;
    assert_eq!(own.key, key(b"itmc", r"halo3\multiplayer\single_weapons\gravity_hammer"));
    assert_eq!(Collections::only_entry(&own), Some((original.clone(), String::new())));
    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    repo.put(&collection(&fallback, &[&shared])).unwrap();
    repo.put(&own).unwrap();
    let collections = Collections::read(&mut repo).unwrap();
    let local = BTreeMap::from([(original, own.key.clone())]);
    assert_eq!(multiplayer_item(&rows, &collections, &local, &hammer).unwrap(), own.key);
    assert_eq!(multiplayer_item(&rows, &collections, &local, &sword).unwrap(), fallback);
    assert_eq!(multiplayer_item(&rows, &collections, &BTreeMap::new(), &hammer).unwrap(), fallback);
}

#[test]
fn weapon_ports_require_complete_local_effects_and_both_first_person_slots() {
    use tags::defs::{self, Defs, Target, Val};
    use tags::repo::{Origin, RawRes, store::Stored};

    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    let item = key(b"weap", r"halo3\objects\weapons\rifle\spike_rifle\spike_rifle");
    let blank = BTreeMap::new();
    assert!(check_weapon_port(&mut repo, &blank, &item, WeaponPort::Spiker).is_err());
    let def = Defs::builtin().group(item.group).unwrap();
    let mut r = defs::default_record(def);
    for (field, n) in [("first_person", 2), ("barrels", 1)] {
        let row = defs::default_record(def.child(field).unwrap());
        r.set(field, Val::Block(vec![row; n])).unwrap();
    }
    for (path, group) in [
        ("item.obje.model", b"hlmt"),
        ("hud", b"nhdt"),
        ("barrels[0].projectile", b"proj"),
        ("first_person[0].model", b"mode"),
        ("first_person[0].animations", b"jmad"),
        ("first_person[1].model", b"mode"),
        ("first_person[1].animations", b"jmad"),
    ] {
        let k = key(group, r"halo3\test\asset");
        r.set(path, Val::Ref { group: k.group.as_u32(), target: Target::Key(k) }).unwrap();
    }
    let root = defs::encode(def, item.clone(), &r, Region::Metadata).unwrap();
    repo.put(&root).unwrap();
    assert!(check_weapon_port(&mut repo, &blank, &item, WeaponPort::Spiker).unwrap_err().contains("requires missing"));
    for child in root.references() {
        let tree = Tree { nodes: vec![node(4, 1, vec![])], ..Tree::default() };
        repo.put(&LooseTag { key: child, body: Body::Tree(tree) }).unwrap();
    }
    check_weapon_port(&mut repo, &blank, &item, WeaponPort::Spiker).unwrap();

    // The Hammer has no projectile. Both its smash and lunge effects
    // must survive the local conversion, even if another variant is sound.
    let hammer = key(b"weap", r"halo3\objects\weapons\melee\gravity_hammer\gravity_hammer");
    let damage = key(b"jpt!", r"halo3\test\smash");
    let tree = Tree { nodes: vec![node(4, 1, vec![])], ..Tree::default() };
    repo.put(&LooseTag { key: damage.clone(), body: Body::Tree(tree) }).unwrap();
    let mut melee = r.clone();
    melee.set("barrels", Val::Block(Vec::new())).unwrap();
    for path in ["n1st_hit_melee_damage", "n2nd_hit_melee_damage", "n3rd_hit_melee_damage", "lunge_melee_damage"] {
        melee.set(path, Val::Ref { group: damage.group.as_u32(), target: Target::Key(damage.clone()) }).unwrap();
    }
    let encode_hammer = |row: &tags::defs::Record| {
        defs::encode_as(def, hammer.clone(), row, Region::Metadata, tags::repo::TagFormat::Halo3).unwrap()
    };
    repo.put(&encode_hammer(&melee)).unwrap();
    check_weapon_port(&mut repo, &blank, &hammer, WeaponPort::Hammer).unwrap();
    let legacy = defs::encode(def, hammer.clone(), &melee, Region::Metadata).unwrap();
    let Stored::Variant(id) = repo.put(&legacy).unwrap() else { panic!("distinct legacy hammer") };
    let variants = BTreeMap::from([(hammer.clone(), id)]);
    assert!(check_weapon_port(&mut repo, &variants, &hammer, WeaponPort::Hammer).unwrap_err().contains("Halo 3 melee"));
    let field = "lunge_melee_damage";
    melee.set(field, Val::Ref { group: u32::MAX, target: Target::Null }).unwrap();
    let partial = encode_hammer(&melee);
    let Stored::Variant(id) = repo.put(&partial).unwrap() else { panic!("distinct hammer variant") };
    let variants = BTreeMap::from([(hammer.clone(), id)]);
    assert!(check_weapon_port(&mut repo, &variants, &hammer, WeaponPort::Hammer).unwrap_err().contains(field));

    let field = "first_person[1].animations";
    r.set(field, Val::Ref { group: u32::MAX, target: Target::Null }).unwrap();
    let partial = defs::encode(def, item.clone(), &r, Region::Metadata).unwrap();
    let Stored::Variant(id) = repo.put(&partial).unwrap() else { panic!("distinct local variant") };
    let variants = BTreeMap::from([(item.clone(), id)]);
    assert!(check_weapon_port(&mut repo, &variants, &item, WeaponPort::Spiker).unwrap_err().contains(field));
    let child = key(b"mode", r"halo3\test\asset");
    let mut missing = repo.read(&child).unwrap().unwrap();
    let Body::Tree(t) = &mut missing.body else { panic!("model tree") };
    t.raws.push(RawRes { origin: Origin::Local, len: 4, hash: [1; 32] });
    let Stored::Variant(id) = repo.put(&missing).unwrap() else { panic!("distinct model variant") };
    let variants = BTreeMap::from([(child, id)]);
    assert!(check_weapon_port(&mut repo, &variants, &item, WeaponPort::Spiker).unwrap_err().contains("missing resource"));
    check_weapon_port(&mut repo, &blank, &item, WeaponPort::Spiker).unwrap();
}

#[test]
fn an_item_names_the_multiplayer_collection_that_holds_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    let smg = key(b"weap", "objects\\weapons\\rifle\\smg\\smg");
    let br = key(b"weap", "objects\\weapons\\rifle\\battle_rifle\\battle_rifle");
    let camo = key(b"eqip", "objects\\powerups\\invisibility\\invisibility");
    let needler = key(b"weap", "objects\\weapons\\pistol\\needler\\needler");
    let smg_c = key(b"itmc", "multiplayer\\single_weapons\\smg");
    for t in [
        collection(&smg_c, &[&smg]),
        // Two entries: not the battle rifle's.
        collection(&key(b"itmc", "multiplayer\\mixed"), &[&br, &smg]),
        // Outside multiplayer\: not read.
        collection(&key(b"itmc", "item collections\\powerups\\camo"), &[&camo]),
        collection(&key(b"itmc", "multiplayer\\powerups\\camo_a"), &[&camo]),
        collection(&key(b"itmc", "multiplayer\\powerups\\camo_b"), &[&camo]),
    ] {
        repo.put(&t).unwrap();
    }
    let c = Collections::read(&mut repo).unwrap();
    assert_eq!(c.of(&smg, None).unwrap(), smg_c);
    let e = c.of(&br, None).unwrap_err();
    assert!(e.contains("battle_rifle") && e.contains("no collection"), "{e}");
    let e = c.of(&camo, None).unwrap_err();
    assert!(e.contains("2 collections") && e.contains("camo_a") && e.contains("camo_b"), "{e}");
    assert!(c.of(&needler, None).is_err());
}

/// The warthog's two collections hold one vehicle tag and differ by the
/// entry's variant: no variant places the plain one, `gauss` the gauss one.
#[test]
fn a_variant_picks_among_collections_holding_the_same_tag() {
    let hog = key(b"vehi", "objects\\vehicles\\warthog\\warthog");
    let plain = key(b"vehc", "multiplayer\\single_vehicles\\warthog");
    let gauss = key(b"vehc", "multiplayer\\single_vehicles\\warthog_gauss");
    for plain_variant in ["", "default"] {
        let dir = tempfile::tempdir().unwrap();
        let mut repo = TagRepo::create(dir.path()).unwrap();
        for t in [collection_with(&plain, &[&hog], plain_variant), collection_with(&gauss, &[&hog], "gauss")] {
            repo.put(&t).unwrap();
        }
        let c = Collections::read(&mut repo).unwrap();
        assert_eq!(c.of(&hog, None).unwrap(), plain, "{plain_variant:?}");
        assert_eq!(c.of(&hog, Some("gauss")).unwrap(), gauss);
        assert!(c.of(&hog, Some("troop")).unwrap_err().contains("troop"));
    }
}

/// The deployables and the custom powerup convert by their roles
/// (`h3_sim::equipment` runs them), the spike and firebomb grenades as slots 2
/// and 3; a role with no row does not.
#[test]
fn the_equipment_roles_convert_as_halo_3_s_own_kinds() {
    use h3_convert::arsenal::{Deployable, EquipmentKind, ItemKind};
    let eqip = FourCC(*b"eqip");
    for (role, kind) in [
        ("equipment.bubble.shield", Deployable::BubbleShield),
        ("equipment.power.drain", Deployable::PowerDrain),
        ("equipment.regenerator", Deployable::Regenerator),
        ("equipment.trip.mine", Deployable::TripMine),
        ("equipment.grav.lift", Deployable::GravLift),
        ("equipment.flare", Deployable::Flare),
        ("equipment.jammer", Deployable::Jammer),
        ("equipment.instant.cover", Deployable::InstantCover),
        ("equipment.custom.powerup", Deployable::CustomPowerup),
    ] {
        assert_eq!(item_kind(eqip, role), Some(ItemKind::Equipment(EquipmentKind::Deployable(kind))), "{role}");
    }
    assert_eq!(item_kind(eqip, "equipment.grenade.spike"), Some(ItemKind::Equipment(EquipmentKind::Grenade(2))));
    assert_eq!(item_kind(eqip, "equipment.grenade.firebomb"), Some(ItemKind::Equipment(EquipmentKind::Grenade(3))));
    assert_eq!(item_kind(eqip, "equipment.ammo.smg"), None);
    // Every deployable role of Halo 3's file has a row that names an `eqip`.
    let rows = Rows::read(&content()).unwrap();
    for (role, row) in &rows.halo3.roles {
        if Deployable::of_role(role).is_some() {
            assert!(matches!(row, Row::Tag(p) if p.key.group == eqip), "{role}: a Halo 3 eqip row");
        }
    }
}

#[test]
fn multiplayer_cover_keeps_its_own_tag_and_deployable_role() {
    let rows = Rows::read(&content()).unwrap();
    let cover = Object {
        group: "eqip".into(),
        path: r"objects\equipment\instantcover_equipment\instantcover_equipment_mp".into(),
    };
    assert_eq!(rows.deployable(&cover), Some(arsenal::Deployable::InstantCover));
    let key = cover.key(Game::Halo3.prefix());
    let exports = item_exports(&rows, BTreeSet::from([cover]));
    let mut matches = exports.iter().filter(|(_, k, _)| *k == key);
    assert_eq!(matches.next(), Some(&("equipment.instant.cover", key.clone(), false)));
    assert!(matches.next().is_none());
}

/// A placed deployable has no Halo 2 tag (the halo2 and halo1 rows are
/// `none`), so its placement names the collection the item step wrote,
/// `halo3\multiplayer\equipment\<leaf>`, holding the converted `eqip`;
/// `Collections` reads it beside the retail ones.
#[test]
fn a_deployable_is_placed_through_its_own_collection() {
    let rows = Rows::read(&content()).unwrap();
    let mine = Object { group: "eqip".into(), path: "objects\\equipment\\tripmine_equipment\\tripmine_equipment".into() };
    assert!(rows.halo2(&mine).unwrap_err().contains("has none for it"), "Halo 2 has no mine");
    assert_eq!(rows.deployable(&mine), Some(arsenal::Deployable::TripMine));
    let own = mine.key("halo3\\");
    let at = arsenal::collection_key("halo3\\", &own);
    assert_eq!(at, key(b"itmc", "halo3\\multiplayer\\equipment\\tripmine_equipment"));
    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    repo.put(&collection(&at, &[&own])).unwrap();
    let c = Collections::read(&mut repo).unwrap();
    assert_eq!(c.of(&own, None).unwrap(), at);
    // The custom powerup is picked up as Halo 2's over shield: it has a Halo 2 row and no collection of its own.
    let custom = Object { group: "eqip".into(), path: "objects\\multi\\powerups\\powerup_yellow\\powerup_yellow".into() };
    assert!(rows.halo2(&custom).is_ok());
    assert_eq!(rows.deployable(&custom), None);
}

/// The rocket warthog's row names the gauss variant; the plain one none.
#[test]
fn the_rocket_warthog_row_carries_its_variant() {
    let rows = Rows::read(&content()).unwrap();
    let vehi = |path: &str| Object { group: "vehi".into(), path: path.into() };
    let gauss = vehi("objects\\vehicles\\warthog\\warthog_gauss");
    assert_eq!(rows.halo2_variant(&gauss), Some("gauss"));
    let plain = vehi("objects\\vehicles\\warthog\\warthog");
    assert_eq!(rows.halo2_variant(&plain), None);
}

#[test]
fn the_object_methods_are_the_rmsh_keys_render_method_paths_not_the_placeholders() {
    use h3_convert::shader::{Chart, chart_key};
    let prefix = Game::Halo3.prefix();
    let banner = "objects\\levels\\multi\\guardian\\banner\\shaders\\banner";
    let rifle = "objects\\weapons\\rifle\\assault_rifle\\shaders\\assault_rifle";
    let keys: BTreeSet<TagKey> = [
        chart_key(prefix, banner, Chart::None),
        chart_key(prefix, rifle, Chart::None),
        // A placeholder `shad` is no native material.
        key(b"shad", &format!("{prefix}objects\\placeholder\\shaders\\cloth")),
    ]
    .into_iter()
    .collect();
    let methods = object_methods(&keys);
    assert_eq!(methods, [banner.to_owned(), rifle.to_owned()].into_iter().collect::<BTreeSet<_>>());
}

#[test]
fn campaign_creature_materials_follow_squad_spawns_without_placements() {
    use h3_convert::shader::{Chart, chart_key};
    let path = r"test\swarm";
    let key = chart_key(Game::Halo3.prefix(), path, Chart::None);
    for (group, placed, campaign, active) in [
        ("crea", false, true, true),
        ("crea", false, false, false),
        ("crea", true, false, true),
        ("scen", false, true, false),
    ] {
        let mut objects = Objects::default();
        objects.object_materials(group, placed, campaign).insert(key.clone());
        assert_eq!(object_methods(&objects.materials).contains(path), active);
        assert_eq!(objects.library_materials.contains(&key), !active);
    }
}

#[test]
fn unlisted_items_export_once_without_adding_their_materials_to_the_level() {
    let rows = Rows::read(&content()).unwrap();
    let extra = weap(r"test\library_only");
    let listed = rows.halo3.roles.values().find_map(|row| match row {
        Row::Tag(p) if p.key.group == FourCC(*b"weap") => Some(&p.key),
        _ => None,
    }).unwrap();
    let prefix = Game::Halo3.prefix();
    let duplicate = weap(listed.path.strip_prefix(prefix).unwrap());
    let items = item_exports(&rows, BTreeSet::from([duplicate, extra.clone()]));
    assert_eq!(items.iter().filter(|(_, k, _)| k == listed).count(), 1);
    assert!(items.iter().any(|(_, k, used)| k == listed && *used));
    let (_, k, used) = items.last().unwrap();
    assert_eq!(k, &extra.key(prefix));
    assert!(!*used);
    let mut objects = Objects::default();
    let key = h3_convert::shader::chart_key(prefix, r"test\unused", h3_convert::shader::Chart::None);
    objects.item_materials(*used).insert(key.clone());
    assert!(objects.library_materials.contains(&key));
    assert!(object_methods(&objects.materials).is_empty());
}

/// A film level takes the player an imported mission wrote when its own
/// does not convert, and says so. A mission, or a store with no player yet,
/// keeps the error.
#[test]
fn only_a_film_level_borrows_the_player_a_mission_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_game(Game::Halo3, dir.path()).unwrap();
    let source = |stem: &str| Source {
        kind: h1_store::SourceKind::Disc,
        stem: stem.into(),
        level: LevelKind::Campaign,
        file: None,
    };
    // Any key serves: the step looks for the tag, not into it.
    let chief = key(b"bitm", r"halo3\player");
    let mut out = Objects::default();
    let failed = || Err("no Chief here".to_owned());
    assert!(stand_in(&mut store, &source("005_intro"), &mut out, chief.clone(), Ok(())).is_ok());
    let missing = stand_in(&mut store, &source("005_intro"), &mut out, chief.clone(), failed()).unwrap_err();
    assert!(missing.contains("no Chief here") && missing.contains("no imported mission"), "{missing}");
    let root = map::build::Block::new(vec![0; 8]);
    let tag = Built::new_in(Game::Halo3, chief.clone(), &root, &[], None, &h1_store::Refs::new(), None).unwrap();
    store.put_built(&source("010_jungle"), 1, &tag).unwrap();
    assert!(stand_in(&mut store, &source("020_base"), &mut out, chief.clone(), failed()).is_err());
    assert!(out.losses.is_empty());
    stand_in(&mut store, &source("130_epilogue"), &mut out, chief.clone(), failed()).unwrap();
    assert_eq!(out.losses.len(), 1);
    assert!(out.losses[0].0 == chief && out.losses[0].1.contains("no Chief here"));
}
