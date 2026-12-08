//! The rules gate's Siege tests (moved from `game-core`'s `lobby_mode::tests::gate`):
//! Siege is a leaf's community variant, so they need the leaves registered.
//! The helpers are the gate tests' own, over guest memory (the lobby's map and
//! its variant record) and a map fixture (a census of netgame flags).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use ::rules::ir::{Ir, LabelDef, LabelKind, label_flags};
use ::rules::labels::Census;
use forge_doc::{BlockKind, CensusOf, FlagRow, MapRows};
use guest_layout::testing::FakeGuest;
use variants::ext::{AT, Ext, Mode as ScriptMode, Script};

use crate::rules_gate::{self as g, Sources, Verdict};

const POINTS: &str = "rules \"Double Points\" 1\ntype slayer\n\non kill(victim, killer) { if killer != none { score(killer, 2) } }\n";
const SLAYER: u32 = 2;
const VARIANT: u32 = 0x0070_0000;
const MAP: u32 = 0x10;

fn zone(text: &str) -> LabelDef {
    LabelDef {
        text: text.into(),
        kind: LabelKind::Zone,
        min: 1,
        max: 1,
        flags: label_flags::SINGLE,
        lo: 0,
        hi: 0,
    }
}

/// Double Points with two zones a map must hold one each of.
fn script() -> Ir {
    let mut ir = ::rules::compile(POINTS).unwrap();
    ir.labels.push(zone("goal"));
    ir.labels.push(zone("core"));
    ir
}

fn prefix(ir: &Ir) -> [u8; 8] {
    let mut p = [0; 8];
    p.copy_from_slice(&ir.id().0[..8]);
    p
}

/// The map fixture: one territory flag, and nothing labelled `goal` or
/// `core`.
fn territory_map() -> Census {
    let rows = MapRows {
        counts: [(BlockKind::NetgameFlags, 1)].into_iter().collect(),
        flags: vec![FlagRow {
            kind: engine::objectives::kind::TERRITORY,
            team: 0,
            identifier: 0,
        }],
        ..MapRows::default()
    };
    Census::of_game(&rows, None).unwrap()
}

/// Sources over one census and one blob, counting the census reads.
struct Fake {
    census: Census,
    blob: Vec<u8>,
    prefix: [u8; 8],
    reads: AtomicU32,
    forge_maps: Mutex<Vec<Option<String>>>,
    /// The layout script each census read named.
    layouts: Mutex<Vec<Option<String>>>,
}

impl Fake {
    fn new(census: Census, ir: &Ir) -> Self {
        Fake {
            census,
            blob: ir.encode(),
            prefix: prefix(ir),
            reads: AtomicU32::new(0),
            forge_maps: Mutex::new(Vec::new()),
            layouts: Mutex::new(Vec::new()),
        }
    }
}

impl Sources for Fake {
    fn census(&self, _map: u32, forge_map: Option<&str>, script: Option<&str>) -> Result<Census, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.layouts.lock().unwrap().push(script.map(str::to_owned));
        self.forge_maps
            .lock()
            .unwrap()
            .push(forge_map.map(str::to_owned));
        Ok(self.census.clone())
    }

    fn blob(&self, prefix: [u8; 8]) -> Option<Vec<u8>> {
        (prefix == self.prefix).then(|| self.blob.clone())
    }
}

/// A Split Screen lobby on `map` whose variant record is a Slayer
/// variant naming the script with prefix `script`, team play or not.
fn lobby(map: u32, script: [u8; 8], team_play: bool) -> FakeGuest {
    let mut m = FakeGuest::new();
    m.put_u8(bots::lobby::NETWORKING, 0)
        .put_u32(crate::h1_options_row::LOBBY_MAP, map);
    let block = Ext {
        script: Script {
            mode: ScriptMode::Rules,
            prefix: script,
            options: 0,
        },
        ..Ext::default()
    }
    .encode();
    m.map(VARIANT, 0x1000);
    m.put(VARIANT + 4, b"Lobby gate test");
    m.put_u32(VARIANT + 0x44, SLAYER)
        .put_u32(VARIANT + 0x48, u32::from(team_play));
    m.put(VARIANT + AT as u32, &block);
    m
}

#[test]
fn siege_picker_and_start_check_the_same_selected_record_and_objectives() {
    let siege = crate::community_variants::listed_named("Siege").unwrap();
    let blob = crate::mode_hooks::rules_local_blob(siege.ext().script.prefix).unwrap();
    let (ir, _) = ::rules::verify::load(&blob).unwrap();
    let mut guest = lobby(MAP, siege.ext().script.prefix, true);
    guest.put(VARIANT, siege.record.bytes());
    let input = g::read(&guest, VARIANT).unwrap();

    for (census, supported) in [(Census::default(), false), (territory_map(), true)] {
        let sources = Fake::new(census, &ir);
        let offers = g::map_filter_using(&siege.record, &sources).unwrap();
        assert_eq!(offers(MAP), supported);
        assert_eq!(g::check(&input.key, &sources) == Verdict::Clear, supported);
    }
}

/// A census holding one flag of each `(label, team)`.
fn flags_labelled(rows: &[(&str, Option<u8>)]) -> Census {
    use ::rules::labels::{Class, Member};
    let mut census = Census::default();
    for &(label, team) in rows {
        census.labels.entry(label.into()).or_default().push(Member {
            class: Class::Flag,
            number: None,
            team,
        });
    }
    census
}

/// The gate refuses a map with no site and no final stand (the script
/// would draw at its start), and clears one with any of the four
/// places the script reads: a territory, a placed site, a placed goal
/// or the defenders' flag stand. The attackers' stand alone is none.
#[test]
fn siege_starts_on_a_site_or_a_final_stand_and_nothing_less() {
    let siege = crate::community_variants::listed_named("Siege").unwrap();
    let blob = crate::mode_hooks::rules_local_blob(siege.ext().script.prefix).unwrap();
    let (ir, _) = ::rules::verify::load(&blob).unwrap();
    let mut guest = lobby(MAP, siege.ext().script.prefix, true);
    guest.put(VARIANT, siege.record.bytes());
    let input = g::read(&guest, VARIANT).unwrap();

    let cases: [(&str, Census, bool); 7] = [
        ("nothing", flags_labelled(&[]), false),
        ("the attackers' stand alone", flags_labelled(&[("ctf_flag_spawn", Some(0))]), false),
        ("a territory", flags_labelled(&[("territory", None)]), true),
        ("a placed site", flags_labelled(&[("siege_site", None)]), true),
        ("a placed goal", flags_labelled(&[("siege_goal", None)]), true),
        ("the defenders' stand", flags_labelled(&[("ctf_flag_spawn", Some(1))]), true),
        ("both stands", flags_labelled(&[("ctf_flag_spawn", Some(0)), ("ctf_flag_spawn", Some(1))]), true),
    ];
    for (what, census, starts) in cases {
        let sources = Fake::new(census, &ir);
        let verdict = g::check(&input.key, &sources);
        assert_eq!(verdict == Verdict::Clear, starts, "{what}: {verdict:?}");
        let offers = g::map_filter_using(&siege.record, &sources).unwrap();
        assert_eq!(offers(MAP), starts, "{what}: the picker agrees with the start");
    }
}

/// Siege's check names its layout to the census; another script's names
/// none. A map with no layout keeps the labels its flags carry, so the
/// census is what it was without one.
#[test]
fn no_layout_keeps_builtin_labels() {
    let siege = crate::community_variants::listed_named("Siege").unwrap();
    let blob = crate::mode_hooks::rules_local_blob(siege.ext().script.prefix).unwrap();
    let (ir, _) = ::rules::verify::load(&blob).unwrap();
    let mut guest = lobby(MAP, siege.ext().script.prefix, true);
    guest.put(VARIANT, siege.record.bytes());
    let input = g::read(&guest, VARIANT).unwrap();
    let sources = Fake::new(territory_map(), &ir);
    assert_eq!(g::check(&input.key, &sources), Verdict::Clear);
    assert_eq!(*sources.layouts.lock().unwrap(), [Some("siege".to_string())]);

    let ir = script();
    let sources = Fake::new(territory_map(), &ir);
    let key = g::key_of(MAP, None, None);
    assert_eq!(g::check(&key, &sources), Verdict::Clear);
    let other = lobby(MAP, prefix(&ir), false);
    let input = g::read(&other, VARIANT).unwrap();
    let _ = g::check(&input.key, &sources);
    assert!(sources.layouts.lock().unwrap().iter().all(Option::is_none));

    // A map with no layout reads as it did: the territory keeps its label.
    let rows = MapRows {
        counts: [(BlockKind::NetgameFlags, 1)].into_iter().collect(),
        flags: vec![FlagRow { kind: engine::objectives::kind::TERRITORY, team: 0, identifier: 0 }],
        ..MapRows::default()
    };
    assert!(crate::rules_gate::layout_doc(Some("siege"), "lockout", &rows.counts).is_none());
    let things = forge_doc::labelled(&rows, None).unwrap();
    assert_eq!(things.len(), 1);
    assert_eq!(things[0].label.text, "territory");
}

