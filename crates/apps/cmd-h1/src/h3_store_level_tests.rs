use super::*;
use map::build::FixupKind;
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
fn guardian_s_content_is_beavercreek_and_an_authored_fog() {
    let c = content_of(&content(), "guardian").unwrap();
    assert_eq!(c.base, "beavercreek");
    let fog = c.fog.expect("Guardian authors its Halo 2 fog");
    assert!(fog.max_density > 0.0 && fog.start_distance < fog.opaque_distance);
    assert!(c.sky_fallback.iter().all(|c| (0.0..=1.0).contains(c)) && c.sky_fallback != [0.0; 3]);
    let e = content_of(&content(), "nothere").unwrap_err();
    assert!(e.contains("nothere.toml"), "{e}");
}

#[test]
fn level_content_reads_a_base_a_fog_and_a_sky_and_refuses_the_rest() {
    const FOG: &str = "[fog]\ncolor = [0.5, 0.5, 1]\ndensity = 0.4\nstart = 2\nopaque = 50.0\n";
    let good = format!("base = 'Lockout'\n{FOG}[sky]\nfallback_color = [0.25, 0.5, 1]\n");
    let c = parse_content(&good).unwrap();
    assert_eq!(c.base, "lockout");
    assert_eq!(c.sky_fallback, [0.25, 0.5, 1.0]);
    let fog = c.fog.unwrap();
    assert_eq!(fog.color, [0.5, 0.5, 1.0]);
    assert_eq!((fog.max_density, fog.start_distance, fog.opaque_distance), (0.4, 2.0, 50.0));
    // No [fog]: Halo 3's own atmosphere (docs/games/h3/scenario.md).
    let bare = parse_content("base = 'x'\n[sky]\nfallback_color = [0.25, 0.5, 1]\n").unwrap();
    assert_eq!(bare.fog, None);
    for (bad, says) in [
        ("[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 2\nopaque = 50\n", "no base"),
        ("base = 'x'\nfog = 1\n[sky]\nfallback_color = [0, 0, 0]\n", "[fog] is a table"),
        ("base = 'x'\nfar = 1\n[fog]\n", "unknown key far"),
        ("base = 'x'\n[fog]\ncolor = [0,0]\ndensity = 0.4\nstart = 2\nopaque = 50\n", "three numbers"),
        ("base = 'x'\n[fog]\ncolor = [0,0,2]\ndensity = 0.4\nstart = 2\nopaque = 50\n", "channel"),
        ("base = 'x'\n[fog]\ncolor = [0,0,0]\ndensity = 0\nstart = 2\nopaque = 50\n", "density"),
        ("base = 'x'\n[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 60\nopaque = 50\n", "not below"),
        ("base = 'x'\n[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 2\n", "opaque"),
        ("base = 'x'\n[fog]\ncolor = [0,0,0]\ndensity = 0.4\nstart = 2\nopaque = 50\nfar = 1\n", "unknown key far"),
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
        let e = parse_content(&format!("base = 'x'\n{FOG}{sky}")).unwrap_err();
        assert!(e.contains(says), "{sky:?}: {e}");
    }
}

/// `[clouds]` is a `sky-clouds` document's fields: a field left out keeps
/// its default, an unknown or out-of-range one is refused, and none means
/// no clouds. Valhalla's content has a layer; Guardian's has none.
#[test]
fn level_content_reads_an_optional_cloud_layer() {
    const BASE: &str = "base = 'x'\n[fog]\ncolor = [0.5, 0.5, 1]\ndensity = 0.4\nstart = 2\nopaque = 50.0\n[sky]\nfallback_color = [0.25, 0.5, 1]\n";
    assert_eq!(parse_content(BASE).unwrap().clouds, None);
    let c = parse_content(&format!("{BASE}[clouds]\ncoverage = 0.5\nwind = [1, 2]\n")).unwrap().clouds.unwrap();
    assert_eq!((c.coverage, c.wind), (0.5, [1.0, 2.0]));
    assert_eq!(c.density, sky_clouds::SkyClouds::default().density);
    for (bad, says) in [("[clouds]\nfluffiness = 1\n", "[clouds]"), ("[clouds]\ndensity = -1\n", "density")] {
        let e = parse_content(&format!("{BASE}{bad}")).unwrap_err();
        assert!(e.contains(says), "{bad:?}: {e}");
    }
    assert!(content_of(&content(), "riverworld").unwrap().clouds.is_some());
    assert_eq!(content_of(&content(), "guardian").unwrap().clouds, None);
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
fn the_losses_of_tags_the_level_reaches_go_under_the_scenario_s_objects_key() {
    let k = losses_key("levels\\multi\\Guardian\\guardian");
    assert_eq!(k, key(b"scnr", "halo3\\levels\\multi\\guardian\\guardian\\objects"));
    assert!(Game::Halo3.owns(&k));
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

/// The mauler, the spiker, the gravity hammer and the Spartan laser have a
/// row in every sandbox file: their own under `halo3`, and under `halo2` and
/// `halo1` an alias to the nearest weapon by role (shotgun, plasma rifle,
/// energy sword, rocket launcher). A level placing one places that stand-in
/// under those sandboxes and is not missing a row (docs/games/h3/import.md,
/// "What's left").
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
            "halo1\\weapons\\plasma rifle\\plasma rifle",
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
        assert_eq!(rows.halo1(&w).unwrap(), h2(halo1), "{role}: the halo1 sandbox's row");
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

fn scenario_tag(start: Node, flag: Node, item: Node) -> LooseTag {
    let mut root = node(0x3e0, 1, vec![(0x100, Value::Block(1)), (0x118, Value::Block(2)), (0x120, Value::Block(3))]);
    root.bytes = vec![0; 0x3e0];
    LooseTag {
        key: key(b"scnr", "scenarios\\multi\\x\\x"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![root, start, flag, item],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

#[test]
fn the_bases_are_the_first_elements_with_their_string_ids() {
    let tag = scenario_tag(
        node(0x34, 2, Vec::new()),
        node(0x20, 3, vec![(0x18, Value::String("flag_name".into())), (0x38, Value::String("second".into()))]),
        node(0x90, 1, vec![(0x5c, Value::Ref(key(b"itmc", "x")))]),
    );
    let b = bases_of(&tag).unwrap();
    assert_eq!(b.start.bytes, vec![0x11; 0x34]);
    assert_eq!(b.flag.bytes.len(), 0x20);
    assert_eq!(b.item.bytes.len(), 0x90);
    assert_eq!(b.flag.fixups.len(), 1, "the first element's only");
    assert!(matches!(&b.flag.fixups[0].kind, FixupKind::StringId(s) if s == "flag_name"));
    assert_eq!(b.flag.fixups[0].offset, 0x18);
    assert!(b.item.fixups.is_empty(), "the item reference is the conversion's to write");

    // A base that names a tag elsewhere, or has no element, is refused.
    let e = bases_of(&scenario_tag(
        node(0x34, 1, vec![(0x20, Value::Ref(key(b"weap", "w")))]),
        node(0x20, 1, Vec::new()),
        node(0x90, 1, Vec::new()),
    ))
    .unwrap_err();
    assert!(e.contains("starting location") && e.contains("+0x20"), "{e}");
    let e = bases_of(&scenario_tag(node(0x34, 1, Vec::new()), node(0x20, 0, Vec::new()), node(0x90, 1, Vec::new())))
        .unwrap_err();
    assert!(e.contains("netgame flag"), "{e}");
}

#[test]
fn a_missing_base_level_names_the_extract() {
    let dir = tempfile::tempdir().unwrap();
    let e = read_bases(dir.path(), "beavercreek").unwrap_err();
    assert!(e.contains("beavercreek") && e.contains("h2 tags extract"), "{e}");
}

/// A tag of one element holding `marker`, naming nothing.
fn marked(k: &TagKey, marker: u8) -> LooseTag {
    LooseTag {
        key: k.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node { bytes: vec![marker; 4], ..node(4, 1, Vec::new()) }],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

#[test]
fn the_entry_reads_the_base_map_s_copies_not_the_menu_s_main_files() {
    use tags::repo::store::{Manifest, Stored};
    let dir = tempfile::tempdir().unwrap();
    let mut repo = TagRepo::create(dir.path()).unwrap();
    let globals = key(b"matg", "globals\\globals");
    let mulg = key(b"mulg", "multiplayer\\multiplayer_globals");
    let hud = key(b"nhdt", "ui\\hud\\masterchief");
    // The main files are the menu's copies (first in extraction order).
    for k in [&globals, &mulg, &hud] {
        repo.put(&marked(k, 1)).unwrap();
    }
    let variant = |repo: &mut TagRepo, k: &TagKey, m: u8| match repo.put(&marked(k, m)).unwrap() {
        Stored::Variant(v) => v,
        other => panic!("{other:?}"),
    };
    let (g, h) = (variant(&mut repo, &globals, 2), variant(&mut repo, &hud, 2));
    repo.write_manifest(&Manifest {
        map: "beavercreek".into(),
        cache_type: 1,
        name: "beavercreek".into(),
        // The base's multiplayer globals are the main file's copy.
        tags: vec![(globals.clone(), Some(g.clone())), (mulg.clone(), None), (hud.clone(), Some(h))],
        ..Manifest::default()
    })
    .unwrap();
    // The import's own variant of a key wins over the base's.
    let own = BTreeMap::from([(hud.clone(), "0123456789ab".to_owned())]);
    let v = entry_variants(dir.path(), "beavercreek", &own).unwrap();
    assert_eq!(v.get(&globals), Some(&g), "the base's globals, not the menu's");
    assert_eq!(v.get(&mulg), None, "the base reads the main file");
    assert_eq!(v.get(&hud).map(String::as_str), Some("0123456789ab"));
    let e = entry_variants(dir.path(), "nomap", &own).unwrap_err();
    assert!(e.contains("nomap"), "{e}");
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
