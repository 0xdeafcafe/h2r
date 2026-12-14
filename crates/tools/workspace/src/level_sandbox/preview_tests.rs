//! [`SandboxLevels::serves`] on an invented store: a retail multiplayer
//! level `tiny`, a retail campaign level `solo` and a Halo 1 level of
//! `tiny`'s stem, under Halo 2's own sandbox and another game's, and the
//! shared map.
use std::collections::BTreeSet;

use tags::repo::TagKey;

use crate::level_sandbox::{NATIVE, SandboxLevels, Serves};
use crate::sandbox::{Sandbox, resolve};

const OWN: &str = r"
sandbox: own
name: Own
prefix: ''
health: halo2
hud: halo2
player:
  multiplayer: { group: bipd, path: 'invented\mp' }
  campaign:    { group: bipd, path: 'invented\camp' }
roles:
  rifle: { group: weap, path: 'invented\smg' }
characters:
  elite: { biped: 'invented\elite', char: 'invented\ai\elite' }
starting: [rifle]
keep: [scripted]
";

const OTHER: &str = r"
sandbox: other
name: Other
prefix: 'b\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'b\mp' }
  campaign:    { group: bipd, path: 'b\camp' }
roles:
  rifle: { group: weap, path: 'b\ar' }
characters:
  elite: { biped: 'b\elite' }
starting: [rifle]
keep: [scripted]
";

/// The store's retail maps as `h2 tags extract` records them: `tiny` a
/// multiplayer level, `solo` a campaign level, `shared` the shared map
/// (skeleton and manifest).
fn manifests(s: &crate::level_tests::Store) {
    for stem in ["solo", "shared"] {
        crate::level_tests::put_store(&s.tags, stem, &s.bytes, s.raw);
    }
    let mut repo = tags::repo::TagRepo::open(&s.tags).unwrap();
    for (stem, cache_type) in [("tiny", 1), ("solo", 0), ("shared", 3)] {
        let m = tags::repo::store::Manifest {
            map: stem.into(),
            cache_type,
            name: stem.into(),
            scenario: Some(TagKey::new(
                map::FourCC(*b"scnr"),
                format!("invented\\scenarios\\{stem}"),
            )),
            ..Default::default()
        };
        repo.put_manifest(&m, &[]).unwrap();
    }
}

fn levels(s: &crate::level_tests::Store) -> SandboxLevels {
    manifests(s);
    let own = Sandbox::parse("own.sandbox.yaml", OWN).unwrap();
    let other = Sandbox::parse("other.sandbox.yaml", OTHER).unwrap();
    let keys: BTreeSet<TagKey> = own
        .named()
        .into_iter()
        .chain(other.named())
        .map(|(_, key)| key)
        .collect();
    let set = resolve(vec![own, other], &keys).unwrap();
    SandboxLevels::new(
        s.tags.clone(),
        s.images.clone(),
        set,
        Vec::<crate::Loaded>::new(),
    )
}

/// A Halo 1 multiplayer level `tiny` whose own sandbox is `other`, built
/// with Halo 2's `shared` globals.
fn add_halo1_tiny(s: &crate::level_tests::Store) {
    let entries = s.tags.join("halo1").join("levels");
    std::fs::create_dir_all(&entries).unwrap();
    std::fs::write(
        entries.join("tiny.toml"),
        "stem = \"tiny\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"other\"\nscenario = \"scnr:halo1\\\\tiny\"\n",
    )
    .unwrap();
}

#[test]
fn a_retail_campaign_level_is_built_in_every_sandbox() {
    let s = crate::level_tests::store("preview-retail");
    let levels = levels(&s);
    let native = Serves::Built {
        stem: "solo".into(),
        target: "own".into(),
        native: true,
    };
    assert_eq!(levels.serves("solo", NATIVE).unwrap(), native);
    assert_eq!(levels.serves("Solo", "own").unwrap(), native);
    assert_eq!(
        levels.serves("Solo", "other").unwrap(),
        Serves::Built {
            stem: "solo".into(),
            target: "other".into(),
            native: false
        }
    );
}

#[test]
fn a_retail_multiplayer_level_is_built_in_every_sandbox() {
    let s = crate::level_tests::store("preview-multiplayer");
    let levels = levels(&s);
    for (sandbox, target, native) in [
        (NATIVE, "own", true),
        ("own", "own", true),
        ("other", "other", false),
    ] {
        assert_eq!(
            levels.serves("Tiny", sandbox).unwrap(),
            Serves::Built {
                stem: "tiny".into(),
                target: target.into(),
                native
            },
            "{sandbox}"
        );
    }
}

#[test]
fn an_imported_level_is_native_in_its_own_games_sandbox() {
    let s = crate::level_tests::store("preview-imported");
    add_halo1_tiny(&s);
    let levels = levels(&s);
    let built = |target: &str, native| Serves::Built {
        stem: "halo1/tiny".into(),
        target: target.into(),
        native,
    };
    assert_eq!(
        levels.serves("halo1_tiny", NATIVE).unwrap(),
        built("other", true)
    );
    assert_eq!(
        levels.serves("halo1_tiny", "other").unwrap(),
        built("other", true)
    );
    assert_eq!(
        levels.serves("halo1_tiny", "own").unwrap(),
        built("own", false)
    );
    // The bare name is still the retail map.
    assert_eq!(
        levels.serves("tiny", "own").unwrap(),
        Serves::Built {
            stem: "tiny".into(),
            target: "own".into(),
            native: true
        }
    );
}

#[test]
fn a_name_the_store_lacks_and_a_sandbox_the_set_lacks_are_said() {
    let s = crate::level_tests::store("preview-missing");
    let levels = levels(&s);
    assert_eq!(
        levels.serves("nowhere", "other").unwrap(),
        Serves::NotInStore
    );
    // The shared map is the store's but not a level the game starts.
    assert_eq!(levels.serves("shared", "other").unwrap(), Serves::NotALevel);
    let why = levels.serves("tiny", "halo9").unwrap_err();
    assert!(
        why.contains("halo9") && why.contains("not offered"),
        "{why}"
    );
}
