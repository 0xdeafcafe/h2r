//! Card cameras: parse, the orbit Studio renders from, the default from
//! invented spawns and bounds, where the pictures go, and the shipped
//! cards (docs/games/h1/level-cards.md).

use std::path::Path;

use level_store::LevelKind;

use crate::card::{
    Aim, CARD_SIZE, CardCamera, DEFAULT_FOV, EYE, Spawn, cards_of, default_camera, destinations,
};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn card_parses_look_at_and_angles() {
    let c = CardCamera::parse(
        "cards/bloodgulch.card.yaml",
        "level: bloodgulch\neye: [1, 2, 3]\nlook_at: [4, 6, 3]\nfov: 50\nlighting: flat\n",
    )
    .unwrap();
    assert_eq!(c.level, "bloodgulch");
    assert_eq!(c.eye, [1.0, 2.0, 3.0]);
    assert_eq!(c.aim, Aim::LookAt([4.0, 6.0, 3.0]));
    assert_eq!(c.fov, 50.0);
    assert_eq!(c.lighting.as_deref(), Some("flat"));
    let a = CardCamera::parse("a10.card.yaml", "level: a10\neye: [0, 0, 1]\nyaw: 90\npitch: -5\n").unwrap();
    assert_eq!(a.aim, Aim::Angles { yaw: 90.0, pitch: -5.0 });
    assert_eq!(a.fov, DEFAULT_FOV);
    assert_eq!(a.lighting, None);
    // What it writes reads back the same.
    assert_eq!(CardCamera::parse("bloodgulch.card.yaml", &c.to_yaml()).unwrap(), c);
    assert_eq!(CardCamera::parse("a10.card.yaml", &a.to_yaml()).unwrap(), a);
}

#[test]
fn card_refuses_with_the_reason() {
    let bad = |file: &str, text: &str| CardCamera::parse(file, text).unwrap_err();
    assert!(bad("a10.card.yaml", "level: a30\neye: [0, 0, 0]\nyaw: 0\n").contains("the file's name"));
    assert!(bad("a10.card.yaml", "level: a10\neye: [0, 0, 0]\nlook_at: [1, 0, 0]\nyaw: 0\n").contains("not both"));
    assert!(bad("a10.card.yaml", "level: a10\neye: [0, 0, 0]\n").contains("says where it looks"));
    assert!(bad("a10.card.yaml", "level: a10\neye: [0, 0, 0]\nlook_at: [0, 0, 0]\n").contains("is the eye"));
    assert!(bad("a10.card.yaml", "level: a10\neye: [0, 0, 0]\nyaw: 0\nfov: 170\n").contains("fov"));
    assert!(bad("a10.card.yaml", "level: a10\neye: [0, 0, 0]\nyaw: 0\npitch: 95\n").contains("pitch"));
    assert!(bad("a10.card.yaml", "level: a10\neye: [0, 0, 0]\nyaw: 0\ntime: noon\n").contains("time"));
    // JSON (card.render's camera) is checked the same way.
    let j = serde_json::json!({"level": "x", "eye": [0, 0, 0], "look_at": [1, 0, 0]});
    assert_eq!(CardCamera::from_json(&j).unwrap().aim, Aim::LookAt([1.0, 0.0, 0.0]));
    assert!(CardCamera::from_json(&serde_json::json!({"level": "x", "eye": [0, 0, 0]})).is_err());
}

#[test]
fn card_orbit_puts_studios_eye_on_the_cards() {
    // Studio's eye is target - forward * distance, forward
    // [-cos yaw cos pitch, -sin yaw cos pitch, -sin pitch].
    let eye_of = |o: crate::card::Orbit| {
        let (sy, cy) = o.yaw.sin_cos();
        let (sp, cp) = o.pitch.sin_cos();
        let f = [-cy * cp, -sy * cp, -sp];
        [o.target[0] - f[0] * o.distance, o.target[1] - f[1] * o.distance, o.target[2] - f[2] * o.distance]
    };
    for text in [
        "level: x\neye: [10, -4, 3]\nlook_at: [-2, 7, 0]\n",
        "level: x\neye: [10, -4, 3]\nyaw: 135\npitch: -20\nfov: 45\n",
        "level: x\neye: [0, 0, 0]\nyaw: -90\n",
    ] {
        let c = CardCamera::parse("x.card.yaml", text).unwrap();
        let o = c.orbit();
        let e = eye_of(o);
        assert!((0..3).all(|i| close(e[i], c.eye[i])), "{text}: {e:?}");
        assert!(close(o.fov_y, c.fov.to_radians()));
    }
    // Looking down from above: Studio's pitch is above 0.
    let down = CardCamera::parse("x.card.yaml", "level: x\neye: [0, 0, 10]\nlook_at: [10, 0, 0]\n").unwrap();
    assert!(close(down.orbit().pitch, std::f32::consts::FRAC_PI_4));
}

fn spawn(x: f32, y: f32, z: f32, facing_deg: f32) -> Spawn {
    Spawn { position: [x, y, z], facing: facing_deg.to_radians() }
}

#[test]
fn card_default_campaign_looks_out_from_the_first_start() {
    let c = default_camera("A10", LevelKind::Campaign, &[spawn(1.0, 2.0, 3.0, 90.0), spawn(9.0, 9.0, 9.0, 0.0)], &[])
        .unwrap();
    assert_eq!(c.level, "a10");
    assert!(close(c.eye[2], 3.0 + EYE + 0.3));
    let Aim::Angles { yaw, pitch } = c.aim else { panic!("{:?}", c.aim) };
    assert!(close(yaw, 90.0) && close(pitch, -5.0));
    assert!(default_camera("a10", LevelKind::Campaign, &[], &[]).is_none());
}

#[test]
fn card_default_multiplayer_looks_across_the_centre_from_a_spawn_facing_it() {
    // Four spawns round (0, 0); the one at (-40, 0) is farthest and faces
    // the centre, the one at (50, 0) is farther but faces away.
    let spawns = [
        spawn(-40.0, 0.0, 2.0, 0.0),
        spawn(50.0, 0.0, 2.0, 0.0),
        spawn(0.0, 20.0, 2.0, -90.0),
        spawn(-10.0, -20.0, 2.0, 90.0),
    ];
    let open = [[-100.0, 100.0, -100.0, 100.0, -10.0, 50.0]];
    let c = default_camera("bloodgulch", LevelKind::Multiplayer, &spawns, &open).unwrap();
    assert_eq!(&c.eye[..2], &[-40.0, 0.0]);
    // Lifted 0.15 of the distance to the centre (40 units from (0, 0)),
    // at most 4.
    assert!(close(c.eye[2], 2.0 + EYE + 4.0), "{:?}", c.eye);
    let Aim::LookAt(t) = c.aim else { panic!("{:?}", c.aim) };
    assert!(close(t[0], 0.0) && close(t[1], 0.0) && close(t[2], 2.0 + EYE));
    // A low ceiling holds the lift under it, never below the eye.
    let low = [[-100.0, 100.0, -100.0, 100.0, -10.0, 4.0]];
    let c = default_camera("x", LevelKind::Multiplayer, &spawns, &low).unwrap();
    assert!(close(c.eye[2], 4.0 - 0.25), "{:?}", c.eye);
    let tight = [[-100.0, 100.0, -100.0, 100.0, -10.0, 2.5]];
    let c = default_camera("x", LevelKind::Multiplayer, &spawns, &tight).unwrap();
    assert!(close(c.eye[2], 2.0 + EYE), "{:?}", c.eye);
    // One spawn: it is the centre, so it looks out as a campaign start.
    let c = default_camera("x", LevelKind::Multiplayer, &spawns[..1], &open).unwrap();
    assert!(matches!(c.aim, Aim::Angles { .. }));
}

#[test]
fn card_pictures_go_to_the_campaign_cards_and_the_packages() {
    let t = std::env::temp_dir().join(format!("card-dest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&t);
    assert_eq!(
        destinations(&t, "A30", LevelKind::Campaign),
        vec![t.join("campaigns/halo1/cards/a30.png")]
    );
    assert_eq!(
        destinations(&t, "bloodgulch", LevelKind::Multiplayer),
        vec![t.join("tags/halo1/levels/bloodgulch/preview.png")]
    );
    let _ = std::fs::remove_dir_all(&t);
    assert_eq!(CARD_SIZE, [4 * 220, 4 * 207]);
}

/// Every disc level (10 campaign, 13 multiplayer), the six Halo PC maps
/// and the community Yoyorast Island V2 have a card in the halo1 package,
/// each an item that checks.
#[test]
fn card_shipped_cards_cover_every_halo1_level() {
    use crate::builders::{Job, builder};
    use content::package::Kind;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/halo1");
    let loaded = crate::Loaded::from_dir(&dir).unwrap();
    let (cards, problems) = cards_of(std::slice::from_ref(&loaded));
    assert!(problems.is_empty(), "{problems:?}");
    let levels: Vec<&str> = cards.iter().map(|c| c.level.as_str()).collect();
    let mut want: Vec<&str> = vec![
        "a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40",
        "beavercreek", "bloodgulch", "boardingaction", "carousel", "chillout", "damnation",
        "hangemhigh", "longest", "prisoner", "putput", "ratrace", "sidewinder", "wizard",
        "dangercanyon", "deathisland", "gephyrophobia", "icefields", "infinity", "timberland",
        "yoyorast_island_v2",
    ];
    want.sort();
    assert_eq!(levels, want);
    let files = Default::default();
    for item in loaded.package.manifest.items.iter().filter(|i| i.kind == Kind::Card) {
        let source = item.source.as_deref().unwrap();
        let job = Job { item, source: &loaded.files[source], files: &files };
        (builder(Kind::Card).unwrap().check)(&job).unwrap_or_else(|e| panic!("{source}: {}", e.why));
    }
}

/// A card's level is the store's Halo 1 entry even when a retail map has
/// the same stem; a qualified one is kept.
#[test]
fn a_cards_level_is_read_as_halo1s() {
    assert_eq!(crate::card::halo1_level("beavercreek"), "halo1/beavercreek");
    assert_eq!(crate::card::halo1_level("halo1/beavercreek"), "halo1/beavercreek");
    assert_eq!(crate::card::halo1_level("halo3/guardian"), "halo3/guardian");
}

/// A level the store has an entry for that does not read is not "not in
/// the store": the reason is named. Gephyrophobia's entry (`source =
/// "pc"`) read as missing in a Studio built before the Halo PC source kind.
#[test]
fn a_store_entry_that_does_not_read_is_named_not_missing() {
    let d = std::env::temp_dir().join(format!("workspace-card-kind-{}", std::process::id()));
    let levels = d.join("halo1").join("levels");
    std::fs::create_dir_all(&levels).unwrap();
    assert_eq!(crate::card::store_kind(&d, "gephyrophobia"), Ok(None));
    std::fs::write(
        levels.join("gephyrophobia.toml"),
        "stem = \"gephyrophobia\"\nkind = \"multiplayer\"\nsource = \"nosuch\"\nsandbox = \"halo1\"\n\
         scenario = 'scnr:halo1\\levels\\test\\gephyrophobia\\gephyrophobia'\n",
    )
    .unwrap();
    let e = crate::card::store_kind(&d, "gephyrophobia").unwrap_err();
    assert!(e.contains("bad source"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}
