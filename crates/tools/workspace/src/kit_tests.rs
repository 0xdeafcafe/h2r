//! PK12 and W8: the kits and Firefight's wave sets through the package
//! model. Each kit's output through the one rewrite equals what its own
//! rewrite made, on invented data.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use ::game::bot_mark;
use campaign_cards::{Card, MAINMENU, TEMPLATE, Table, tag_name};
use ::game::icons::{IconOptions, Icons as GameIcons};
use content::package::{Item, Kind, Maps};
use map::build::{Block, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, TagId};
use tags::rgba_bitmap;
use vfs::Rewrite as _;

use super::*;
use crate::kits::{self, Cards, Kit, kit_of};

fn package(id: &str) -> Loaded {
    Loaded::from_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content")
            .join(id),
    )
    .unwrap()
}

fn item(kind: Kind, source: Option<&str>) -> Item {
    Item {
        kind,
        source: source.map(str::to_owned),
        inputs: vec![],
        tag: None,
        maps: Maps::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    }
}

fn check_text(item: &Item, text: &[u8]) -> Result<(), Failure> {
    let files = BTreeMap::new();
    let job = Job {
        item,
        source: text,
        files: &files,
    };
    (builder(item.kind).unwrap().check)(&job)
}

// ---- the kit items ----

#[test]
fn our_kit_packages_check_clean_and_carry_their_kit() {
    for (id, kit) in [("core", Kit::Glyphs), ("halo1", Kit::CampaignCards)] {
        let loaded = package(id);
        assert_eq!(check_package(&loaded), vec![], "{id}");
        // A kit is no sim item (core also carries the retail scripts).
        assert!(
            loaded
                .package
                .manifest
                .items
                .iter()
                .filter(|i| i.kind == Kind::Kit)
                .all(|i| i.kind.scope() != content::package::ItemScope::Sim),
            "{id}"
        );
        assert!(PackageRewrite::new(vec![loaded]).has_kit(kit), "{id}");
    }
}

#[test]
fn a_kit_is_named_by_its_settings_file() {
    let of = |s: &str| kit_of(&item(Kind::Kit, Some(s)));
    assert_eq!(of("kits/glyphs.kit.yaml"), Ok(Kit::Glyphs));
    assert_eq!(of("campaign-cards.kit.yaml"), Ok(Kit::CampaignCards));
    assert!(of("kits/glyphs.yaml").unwrap_err().contains(".kit.yaml"));
    assert!(of("kits/fonts.kit.yaml").unwrap_err().contains("not a kit"));
    assert!(
        kit_of(&item(Kind::Kit, None))
            .unwrap_err()
            .contains("settings file")
    );
    assert!(kit_of(&item(Kind::Tag, Some("kits/glyphs.kit.yaml"))).is_err());
}

#[test]
fn a_kit_takes_no_setting_it_does_not_have_and_adds_no_tag() {
    let glyphs = item(Kind::Kit, Some("kits/glyphs.kit.yaml"));
    assert_eq!(check_text(&glyphs, b"# none\n{}\n"), Ok(()));
    assert_eq!(check_text(&glyphs, b"# only a comment\n"), Ok(()));
    let err = check_text(&glyphs, b"gear: true\n").unwrap_err();
    assert!(err.why.contains("glyphs settings"), "{}", err.why);
    let mut tagged = glyphs.clone();
    tagged.tag = Some("ui\\x".into());
    assert!(
        check_text(&tagged, b"{}")
            .unwrap_err()
            .why
            .contains("adds no tag")
    );
    assert!(!changes_map(&glyphs));
}

// ---- glyphs ----

/// A font of one blank record every unit maps to.
fn blank_font() -> Vec<u8> {
    let mut data = vec![0; font::RECORDS_OFFSET + font::RECORD_LEN];
    let put =
        |data: &mut Vec<u8>, at: usize, n: u32| data[at..at + 4].copy_from_slice(&n.to_le_bytes());
    put(&mut data, font::HEADER_OFFSET, font::MAGIC);
    put(&mut data, font::HEADER_OFFSET + 4, 18);
    put(&mut data, font::HEADER_OFFSET + 0xc, 1);
    data
}

/// The boot's button icon sets, PlayStation's.
fn icons() -> Arc<GameIcons> {
    Arc::new(GameIcons::with_parts(
        IconOptions {
            choice: "playstation".parse().unwrap(),
            gamepads: false,
        },
        None,
        None,
    ))
}

/// A font of blank record 0 and a solid glyph at each of `units`.
fn font_with(units: &[u16]) -> Vec<u8> {
    let end = font::RECORDS_OFFSET + (units.len() + 1) * font::RECORD_LEN;
    let mut data = vec![0; end];
    let put =
        |data: &mut Vec<u8>, at: usize, n: u32| data[at..at + 4].copy_from_slice(&n.to_le_bytes());
    put(&mut data, font::HEADER_OFFSET, font::MAGIC);
    put(&mut data, font::HEADER_OFFSET + 4, 18);
    put(
        &mut data,
        font::HEADER_OFFSET + 0xc,
        (units.len() + 1) as u32,
    );
    for (i, unit) in units.iter().enumerate() {
        put(
            &mut data,
            font::CHARMAP_OFFSET + usize::from(*unit) * 4,
            (i + 1) as u32,
        );
        let at = font::RECORDS_OFFSET + (i + 1) * font::RECORD_LEN;
        let stream = font::encode::encode_pixels(&[0xffff; 16 * 18]);
        for (off, n) in [
            (0, 16u16),
            (2, stream.len() as u16),
            (4, 16),
            (6, 18),
            (10, 18),
        ] {
            data[at + off..at + off + 2].copy_from_slice(&n.to_le_bytes());
        }
        let offset = data.len() as u32;
        put(&mut data, at + 12, offset);
        data.extend(stream);
    }
    let size = (data.len() - end) as u32;
    put(&mut data, font::HEADER_OFFSET + 0x18, size);
    data
}

const TABLE: &str = "maps\\fonts\\font_table.txt";

/// The `glyphs` kit through the one rewrite makes each font what the icon
/// sets' and the gear's own rewrites made of it, one after the other
/// (`Icons::patch_font`, then `bot_mark::patch`).
#[test]
fn the_glyphs_kit_gives_every_font_the_icon_sets_then_the_gear() {
    let seen: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::default();
    let served = Arc::clone(&seen);
    let mut r = PackageRewrite::new(vec![package("core")])
        .with_kits(KitInputs {
            cards: None,
            icons: Some(icons()),
            ..Default::default()
        })
        .observing_fonts(move |p, b| served.lock().unwrap().push((p.into(), b.to_vec())));
    assert!(!r.is_empty());
    assert!(r.wants("maps\\fonts\\conduit-16"));
    assert!(r.wants("MAPS\\FONTS\\Arial-13"));
    assert!(r.wants(TABLE));
    assert!(!r.wants("maps\\fonts\\notes.txt"));
    assert!(!r.wants("maps\\mainmenu.map"));

    // A font with a button: its icon set's glyph, then the gear.
    let button = font_with(&[0xe100]);
    let out = r.rewrite("maps\\fonts\\button", &button).unwrap();
    let with_icons = icons().patch_font(&button).expect("the icon set goes in");
    assert_ne!(with_icons, button);
    assert_eq!(
        Some(out.clone()),
        bot_mark::patch("maps\\fonts\\button", &with_icons)
    );
    // A font with no button: the gear alone.
    let blank = blank_font();
    let plain = r.rewrite("maps\\fonts\\blank", &blank).unwrap();
    assert_eq!(
        Some(plain.clone()),
        bot_mark::patch("maps\\fonts\\blank", &blank)
    );
    // The table is served as it is and seen; a font that holds it all is
    // left.
    assert_eq!(r.rewrite(TABLE, b"blank\r\n"), None);
    assert_eq!(r.rewrite("maps\\fonts\\again", &out), None);
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            ("maps\\fonts\\button".to_owned(), out.clone()),
            ("maps\\fonts\\blank".to_owned(), plain),
            (TABLE.to_owned(), b"blank\r\n".to_vec()),
            ("maps\\fonts\\again".to_owned(), out),
        ]
    );
}

/// The Halo 1 weapons' glyphs the import drew go into every font after the
/// gear, each at its own code unit, and come back out of the served font as
/// they were drawn.
#[test]
fn the_glyphs_kit_adds_the_halo_1_weapon_glyphs_after_the_gear() {
    use h1_tags::weapons::{self, Set};
    let mut set = Set::new();
    let pistol = weapons::grenade(true);
    set.put(1, pistol.clone());
    set.put(11, weapons::grenade(false));
    let mut r = PackageRewrite::new(vec![package("core")]).with_kits(KitInputs {
        weapon_glyphs: vec![Arc::new(set.clone())],
        ..Default::default()
    });
    let blank = blank_font();
    let out = r.rewrite("maps\\fonts\\blank", &blank).unwrap();
    // The gear first, then the weapons.
    let gear = bot_mark::patch("maps\\fonts\\blank", &blank).unwrap();
    assert_eq!(Some(out.clone()), set.patch(&gear));
    let f = font::Font::parse(&out).unwrap();
    f.validate().unwrap();
    for (slot, want) in [(1, &pistol), (11, set.get(11).unwrap())] {
        let g = f.glyph(weapons::unit(slot)).unwrap();
        let back: Vec<u8> = g.pixels.iter().map(|p| (p >> 12) as u8).collect();
        assert_eq!(back, want.alpha, "slot {slot}");
    }
    assert!(font::gear::replacement(&f).is_none(), "the gear is in too");
    // A font that holds them all is left alone.
    assert_eq!(r.rewrite("maps\\fonts\\again", &out), None);
    // Without the set no weapon glyph is added.
    let mut plain = PackageRewrite::new(vec![package("core")]);
    let none = plain.rewrite("maps\\fonts\\blank", &blank).unwrap();
    assert!(!weapons::has_glyph(&font::Font::parse(&none).unwrap(), weapons::unit(1)));
}

/// Without the boot's icon sets the kit is the gear alone.
#[test]
fn the_glyphs_kit_without_icon_sets_adds_the_gear() {
    let mut r = PackageRewrite::new(vec![package("core")]);
    let button = font_with(&[0xe100]);
    assert_eq!(
        r.rewrite("maps\\fonts\\button", &button),
        bot_mark::patch("maps\\fonts\\button", &button)
    );
}

#[test]
fn without_the_kit_no_font_is_touched() {
    let r = PackageRewrite::new(vec![]);
    assert!(r.is_empty());
    assert!(!r.wants("maps\\fonts\\conduit-16"));
    assert!(!r.wants(TABLE));
    // A set whose packages are other kits' leaves fonts alone.
    let halo1 = PackageRewrite::new(vec![package("halo1")]);
    assert!(!halo1.wants("maps\\fonts\\conduit-16"));
}

// ---- campaign-cards ----

/// An invented 8x6 picture in a frame shaped like retail's.
fn framed_template() -> Vec<u8> {
    let (w, h) = (8i32, 6i32);
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let past = x + y - (w - 1 + h - 1 - 2);
            let p = if past > 0 {
                [0, 0, 0, 0]
            } else if past == 0 || x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                [154, 171, 189, 255]
            } else {
                [x as u8, y as u8, 0x5a, 191]
            };
            px.extend_from_slice(&p);
        }
    }
    px
}

fn add_bitmap(set: &mut TagSet, name: &str, raw: RawRef, size: u32) -> TagId {
    let mut image = Block::zeroed(rgba_bitmap::IMAGE_LEN);
    image
        .put_u32(0, FourCC(*b"bitm").as_u32())
        .put_u16(4, 8)
        .put_u16(6, 6)
        .put_u16(0xc, rgba_bitmap::FORMAT_ARGB8888)
        .put_u16(0xe, 0x290)
        .put_u32(0x34, size)
        .raw(0x1c, raw);
    image.bytes[8] = 1;
    let mut header = Block::zeroed(rgba_bitmap::HEADER_LEN);
    header
        .put_u16(0, 4)
        .block(0x3c, 0, Block::zeroed(0))
        .block(0x44, 1, image);
    set.add_tag(FourCC(*b"bitm"), name, TagPayload::Built(header))
        .unwrap()
}

/// A map shaped like mainmenu where it matters: [`TEMPLATE`] and one more
/// picture.
fn mainmenu() -> Vec<u8> {
    let template = framed_template();
    let mut set = TagSet::new(CacheType::MainMenu, "mainmenu", "ui\\mainmenu");
    for g in [b"matg", b"scnr", b"bitm"] {
        set.add_group(FourCC(*g), None, None);
    }
    set.globals = set
        .add_tag(
            FourCC(*b"matg"),
            "globals",
            TagPayload::Built(Block::zeroed(0x284)),
        )
        .unwrap();
    set.scenario = set
        .add_tag(
            FourCC(*b"scnr"),
            "ui\\mainmenu",
            TagPayload::Built(Block::zeroed(0x3e0)),
        )
        .unwrap();
    for (name, fill) in [
        (TEMPLATE, 0x11),
        ("ui\\code_global_bitmaps\\campaign1", 0x22),
    ] {
        let pixels = if name == TEMPLATE {
            rgba_bitmap::argb8888_linear(8, 6, &template).unwrap()
        } else {
            vec![fill; 384]
        };
        let size = pixels.len() as u32;
        let raw = set.add_raw(pixels, 0x200);
        add_bitmap(&mut set, name, RawRef::Local(raw), size);
    }
    set.build().unwrap().0
}

fn card(map: &str, w: u32, h: u32) -> Card {
    Card {
        map: map.into(),
        name: tag_name("halo1", map),
        width: w,
        height: h,
        rgba: (0..w * h)
            .flat_map(|i| [i as u8, 0x40, 0x80, 0xff])
            .collect(),
    }
}

fn check_large(mainmenu: &[u8], cards: &[Card], table: &BTreeMap<String, u32>) -> anyhow::Result<usize> {
    assert!(!mainmenu.is_empty());
    assert_eq!(cards.len(), table.len());
    assert!(cards.iter().all(|card| table.contains_key(&card.map)));
    Ok(cards.len())
}

#[test]
fn the_campaign_cards_kit_serves_mainmenu_as_the_card_rewrite_did() {
    let original = mainmenu();
    let cards = vec![card("a10", 3, 2), card("b30", 5, 5)];

    let table = Table::default();
    let mut r = PackageRewrite::new(vec![package("halo1")]).with_kits(KitInputs {
        cards: Cards::new(cards.clone(), Arc::clone(&table), check_large),
        icons: None,
        ..Default::default()
    });
    assert!(!r.is_empty());
    assert!(r.wants(MAINMENU));
    assert!(r.wants("MAPS\\MAINMENU.MAP"));
    assert!(!r.wants("maps\\lockout.map"));
    let through = r.rewrite(MAINMENU, &original).expect("the cards are added");

    // The card rewrite served `add_cards`' map and filled the table with
    // its datums.
    let own = campaign_cards::add_cards(&original, &cards).unwrap();
    assert_eq!(through, own.map);
    assert_eq!(*table.lock().unwrap(), own.table);
    assert_eq!(table.lock().unwrap().len(), 2);
    // Not a map: served as it is.
    assert_eq!(r.rewrite(MAINMENU, b"not a map"), None);
}

#[test]
fn the_cards_need_the_kit_in_the_set_and_cards_to_add() {
    let cards = vec![card("a10", 3, 2)];
    assert!(Cards::new(Vec::new(), Table::default(), check_large).is_none());
    // No package with the kit: the cards are not added.
    let off = PackageRewrite::new(vec![]).with_kits(KitInputs {
        cards: Cards::new(cards, Table::default(), check_large),
        icons: None,
        ..Default::default()
    });
    assert!(!off.wants(MAINMENU));
    // The kit with no cards (no campaign): mainmenu is left as it is.
    let mut none = PackageRewrite::new(vec![package("halo1")]);
    assert!(!none.wants(MAINMENU));
    assert_eq!(none.rewrite(MAINMENU, &mainmenu()), None);
}

/// The multiplayer list's growth runs on mainmenu with no kit and no card,
/// and only for a list longer than retail's.
#[test]
fn the_map_list_grows_with_no_kit_and_no_cards() {
    let grow = |map_slots| {
        PackageRewrite::new(vec![]).with_kits(KitInputs {
            map_slots,
            ..Default::default()
        })
    };
    let retail = content::map_list::RETAIL_SLOTS;
    for none in [0, retail] {
        let r = grow(none);
        assert!(r.is_empty(), "{none}");
        assert!(!r.wants(MAINMENU), "{none}");
    }
    let r = grow(96);
    assert!(!r.is_empty());
    assert!(r.wants(MAINMENU));
    assert!(!r.wants("maps\\lockout.map"));
    // A mainmenu with no list to grow is served as it is, named on stderr.
    let mut r = grow(96);
    assert_eq!(r.rewrite(MAINMENU, &mainmenu()), None);
    // The key is the cards' without growth, another with it.
    let base = content_hash::Sha256::of(b"Menu");
    let cards = vec![card("a10", 3, 2)];
    assert_eq!(kits::mainmenu_key(&base, &cards, 0), kits::cards_key(&base, &cards));
    assert_ne!(kits::mainmenu_key(&base, &cards, 96), kits::cards_key(&base, &cards));
    assert_ne!(kits::mainmenu_key(&base, &cards, 96), kits::mainmenu_key(&base, &cards, 128));
}

/// A mainmenu that holds the cards already is served as it is, and the
/// level lists still get their datums.
#[test]
fn a_mainmenu_holding_the_cards_is_left_as_it_is() {
    let cards = vec![card("a10", 3, 2), card("b30", 5, 5)];
    let carded = campaign_cards::add_cards(&mainmenu(), &cards).unwrap();
    let table = Table::default();
    let mut r = PackageRewrite::new(vec![package("halo1")]).with_kits(KitInputs {
        cards: Cards::new(cards.clone(), Arc::clone(&table), check_large),
        icons: None,
        ..Default::default()
    });
    assert_eq!(r.rewrite(MAINMENU, &carded.map), None);
    assert_eq!(*table.lock().unwrap(), carded.table);
    // One card it lacks: they are not held.
    let more = [cards, vec![card("c10", 2, 2)]].concat();
    assert!(kits::cards_held(&carded.map, &more).is_none());
}

/// The receipts under the rewrite's cache whose key is `key`.
fn receipts(data: &Path, key: &content_hash::Sha256) -> Vec<std::path::PathBuf> {
    let dir = data
        .join(crate::game::PACKAGES_DIR)
        .join(crate::game::CACHE_DIR);
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter(|p| {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            v["key"] == serde_json::Value::String(key.to_string())
        })
        .collect();
    out.sort();
    out
}

/// The cards' own cache is gone: mainmenu with the cards is kept in the
/// rewrite's, under the kit's key, with its datum table; the same inputs
/// read it back, and a damaged entry is built again.
#[test]
fn the_rewrite_caches_mainmenu_with_the_cards_under_the_kit_s_key() {
    struct Temp(std::path::PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let data = Temp(std::env::temp_dir().join(format!("kit-cards-cache-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&data.0);
    let original = mainmenu();
    let cards = vec![card("a10", 3, 2), card("b30", 5, 5)];
    let expected = campaign_cards::add_cards(&original, &cards).unwrap();
    let key = kits::cards_key(&content_hash::Sha256::of(&original), &cards);
    // A cache hit must still publish the datums to the menu overlay.
    use std::sync::atomic::{AtomicUsize, Ordering};
    static OBSERVED: AtomicUsize = AtomicUsize::new(0);
    let serve = || {
        let before = OBSERVED.load(Ordering::Relaxed);
        let table = Table::default();
        let mut r = PackageRewrite::new(vec![package("halo1")])
            .with_kits(KitInputs {
                cards: Cards::new(cards.clone(), Arc::clone(&table), |map, cards, table| {
                    OBSERVED.fetch_add(1, Ordering::Relaxed);
                    check_large(map, cards, table)
                }),
                icons: None,
                ..Default::default()
            })
            .with_cache(&data.0);
        let bytes = r.rewrite(MAINMENU, &original).unwrap();
        assert_eq!(OBSERVED.load(Ordering::Relaxed), before + 1);
        let table = table.lock().unwrap().clone();
        (bytes, table)
    };

    // Cold: built, and kept under the key with the table.
    assert_eq!(serve(), (expected.map.clone(), expected.table.clone()));
    let found = receipts(&data.0, &key);
    assert_eq!(found.len(), 1, "one receipt under the cards' key");
    let receipt = &found[0];
    let splice = receipt.with_extension("splice");
    let mut v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(receipt).unwrap()).unwrap();
    assert_eq!(v["table"]["a10"], expected.table["a10"]);

    // Unchanged input keeps the key: the second read is the cache's. A
    // cached map that differs (its receipt vouching for it) is what is
    // served, so the read did not build.
    let mut other = expected.map.clone();
    *other.last_mut().unwrap() ^= 1;
    std::fs::write(&splice, &other).unwrap();
    v["map"] = serde_json::Value::String(content_hash::Sha256::of(&other).to_string());
    std::fs::write(receipt, serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(serve(), (other, expected.table.clone()));

    // A splice its receipt does not vouch for is built again.
    std::fs::write(&splice, b"damaged").unwrap();
    assert_eq!(serve(), (expected.map.clone(), expected.table.clone()));
    assert_eq!(std::fs::read(&splice).unwrap(), expected.map);
}

#[test]
fn every_card_input_changes_the_kit_s_key() {
    let base = content_hash::Sha256::of(b"menu");
    let cards = vec![card("a10", 3, 2), card("b30", 2, 3)];
    let key = kits::cards_key(&base, &cards);
    assert_eq!(key, kits::cards_key(&base, &cards.clone()));
    assert_ne!(key, kits::cards_key(&content_hash::Sha256::of(b"Menu"), &cards));
    assert_ne!(key, kits::cards_key(&base, &cards[..1]));
    let mut changed = cards.clone();
    changed.reverse();
    assert_ne!(key, kits::cards_key(&base, &changed));
    for change in 0..5 {
        let mut changed = cards.clone();
        match change {
            0 => changed[0].name.push('z'),
            1 => changed[0].map.push('z'),
            2 => changed[0].width += 1,
            3 => changed[0].height += 1,
            _ => changed[0].rgba[0] ^= 1,
        }
        assert_ne!(key, kits::cards_key(&base, &changed));
    }
}

// ---- Firefight's wave sets ----

#[test]
fn the_modes_package_carries_the_wave_sets_the_game_builds_in() {
    let modes = package("modes");
    assert_eq!(check_package(&modes), vec![]);
    let sets = wave_sets(std::slice::from_ref(&modes));
    assert!(sets.iter().all(|(id, _)| id == "modes"));
    let defs: Vec<_> = sets.into_iter().map(|(_, d)| d).collect();
    // The built-ins, then the map-specific sets, in item order
    // (firefight::builtin::{definitions, MAP_SETS}).
    let mut expected = firefight::builtin::definitions().to_vec();
    expected.extend(firefight::builtin::MAP_SETS.iter().map(|&(_, file, text)| {
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{file} is not a Firefight set: {e}"))
    }));
    assert_eq!(defs, expected);
    // The director's script builds from each, as a lobby builds it.
    for def in &defs {
        firefight::script::load(def).unwrap();
    }
    // The items add nothing to a map.
    assert!(
        modes
            .package
            .manifest
            .items
            .iter()
            .filter(|i| i.kind == Kind::Rules)
            .all(|i| !changes_map(i))
    );
}

#[test]
fn a_wave_set_that_does_not_read_is_refused() {
    let set = item(Kind::Rules, Some("firefight/mine.firefight.json"));
    let err = check_text(&set, b"{}").unwrap_err();
    assert!(err.why.contains("not a Firefight set"), "{}", err.why);
    let mut def = firefight::builtin::definitions()[0].clone();
    assert_eq!(
        check_text(&set, serde_json::to_string(&def).unwrap().as_bytes()),
        Ok(())
    );
    def.rounds.clear();
    let err = check_text(&set, serde_json::to_string(&def).unwrap().as_bytes()).unwrap_err();
    assert!(err.why.contains("round"), "{}", err.why);
    let script = item(Kind::Rules, Some("rules/slayer.rules"));
    // A script is the modes builders', checked as a script and not as a set.
    let err = check_text(&script, b"").unwrap_err();
    assert!(!err.why.contains("Firefight"), "{}", err.why);
}

/// Two games' glyphs go in beside each other, each at its own units, in any
/// order, and neither disturbs the other (the layouts are invented; the
/// real ones are `h1_tags::weapons` and `h3_tags::weapons`).
#[test]
fn the_glyphs_kit_adds_two_games_weapon_glyphs_at_units_of_their_own() {
    use weapon_glyph::{Grenade, Layout, Set, has_glyph};
    struct One;
    struct Two;
    impl Layout for One {
        const MAGIC: [u8; 4] = *b"TOWG";
        const VERSION: u8 = 1;
        const FIRST: u16 = 0xe700;
        const SLOTS: usize = 14;
    }
    impl Layout for Two {
        const MAGIC: [u8; 4] = *b"TTWG";
        const VERSION: u8 = 1;
        const FIRST: u16 = 0xe780;
        const SLOTS: usize = 26;
    }
    let mut one = Set::<One>::new();
    one.put(11, Grenade::Frag.glyph());
    let mut two = Set::<Two>::new();
    two.put(0, Grenade::Spike.glyph());
    two.put(25, Grenade::Fire.glyph());
    let blank = blank_font();
    let rewrite = |sets: Vec<Arc<dyn font::patch::Patcher>>| {
        let mut r = PackageRewrite::new(vec![package("core")]).with_kits(KitInputs { weapon_glyphs: sets, ..Default::default() });
        r.rewrite("maps\\fonts\\blank", &blank).unwrap()
    };
    let out = rewrite(vec![Arc::new(one.clone()), Arc::new(two.clone())]);
    let f = font::Font::parse(&out).unwrap();
    f.validate().unwrap();
    let alpha = |f: &font::Font<'_>, unit| f.glyph(unit).unwrap().pixels.iter().map(|p| (p >> 12) as u8).collect::<Vec<_>>();
    assert_eq!(alpha(&f, One::unit(11)), one.get(11).unwrap().alpha);
    assert_eq!(alpha(&f, Two::unit(0)), two.get(0).unwrap().alpha);
    assert_eq!(alpha(&f, Two::unit(25)), two.get(25).unwrap().alpha);
    assert!(!has_glyph(&f, Two::unit(1)));
    // The other order serves the same pictures.
    let again = rewrite(vec![Arc::new(two), Arc::new(one)]);
    let g = font::Font::parse(&again).unwrap();
    for unit in [One::unit(11), Two::unit(0), Two::unit(25)] {
        assert_eq!(g.glyph(unit).unwrap().pixels, f.glyph(unit).unwrap().pixels);
    }
}
