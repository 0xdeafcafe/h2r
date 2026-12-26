//! A netgame flag is in play as soon as it is placed
//! (docs/tools/scenario-edit/scenario-editor.md, "Netgame flags"), on the
//! invented cache: `flag_rules::in_play` is the game's own check.
use crate::edit::{Command, Op, SetField};
use crate::fixture::fixture;
use crate::layout::flag_rules::{EACH_TEAM, NEUTRAL, NEUTRAL_TEAM, ONE, in_play, needed};
use crate::layout::{BlockKind, block};
use crate::scenario::Value;
use crate::{MapSource, Session};

const FLAGS: BlockKind = BlockKind::NetgameFlags;

/// The variant's flag or bomb counts: a flag for each team (0, and 3, which
/// the check takes the same way), one, and a neutral one.
const EACH: u32 = 0;
const SINGLE: u32 = 1;
const NEUTRAL_ONE: u32 = 2;

struct Open(std::path::PathBuf, Session);
impl Drop for Open {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str, bytes: &[u8]) -> Open {
    let dir = std::env::temp_dir().join(format!("scenario-edit-flags-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("source.map");
    std::fs::write(&path, bytes).unwrap();
    let mut s = Session::new();
    s.set_allow_growth(true);
    s.open(MapSource::file(&path)).unwrap();
    Open(dir, s)
}

fn set(index: usize, field: &'static str, v: i64) -> Op {
    Op::Set(SetField { block: FLAGS, index, field, value: Value::Int(v) })
}

fn step(ops: Vec<Op>) -> Command {
    Command { label: "flag".into(), ops, merge: None }
}

fn flags(s: &Session, index: usize) -> u16 {
    let v = s.scenario().unwrap().get(FLAGS, index, "flags").unwrap();
    v.as_int().unwrap() as u16
}

/// The settings a flag of `ty` and `team` is for: a neutral spawn's is the
/// neutral one, a team's spawn's the other two, and a goal's every one.
fn settings(ty: i64, team: i64) -> &'static [u32] {
    match (ty, team) {
        (0 | 2, 8) => &[NEUTRAL_ONE],
        (0 | 2, _) => &[EACH, SINGLE, 3],
        (1 | 3, _) => &[EACH, SINGLE, 3, NEUTRAL_ONE],
        _ => &[],
    }
}

/// Each way Studio, the agent API and the materialiser place a flag: the
/// new row, then its type and team in the same step or in steps of their
/// own, in either order.
#[test]
fn a_new_flag_of_each_kind_is_in_play_at_once() {
    let mut o = open("new", &fixture());
    let s = &mut o.1;
    for ty in 0..=18 {
        for team in 0..=8 {
            let (kind, side) = (("type", ty), ("team", team));
            for (one_step, order) in [
                (true, [kind, side]),
                (true, [side, kind]),
                (false, [kind, side]),
                (false, [side, kind]),
            ] {
                let index = s.scenario().unwrap().block(FLAGS).len();
                let entry = s.scenario().unwrap().new_entry(FLAGS, None, Some([1.0, 2.0, 3.0])).unwrap();
                let add = Op::Add { block: FLAGS, entry };
                let sets = order.map(|(field, v)| set(index, field, v));
                if one_step {
                    s.apply(step(std::iter::once(add).chain(sets).collect())).unwrap();
                } else {
                    s.apply(step(vec![add])).unwrap();
                    for op in sets {
                        s.apply(step(vec![op])).unwrap();
                    }
                }
                let has = flags(s, index);
                let what = format!("type {ty}, team {team}, {order:?}, one step {one_step}: {has:#x}");
                assert_eq!(has, needed(ty as u16, team as u16), "{what}");
                let taken: Vec<u32> = (0..4).filter(|&n| in_play(has, n)).collect();
                let mut want = settings(ty, team).to_vec();
                want.sort_unstable();
                assert_eq!(taken, want, "{what}");
                s.apply(Command::remove(FLAGS, index)).unwrap();
            }
        }
    }
    assert!(s.scenario().unwrap().left_out_flags().is_empty());
}

/// The bits and the settings, as `0x00243b10` compares them.
#[test]
fn the_check_takes_a_flag_by_the_settings_its_bits_name() {
    let taken = |flags: u16| (0..5).filter(|&n| in_play(flags, n)).collect::<Vec<u32>>();
    assert!(taken(0).is_empty());
    assert_eq!(taken(EACH_TEAM), [0, 3, 4]);
    assert_eq!(taken(ONE), [1]);
    assert_eq!(taken(NEUTRAL), [2]);
    assert_eq!(taken(EACH_TEAM | ONE | NEUTRAL), [0, 1, 2, 3, 4]);
    // No other bit is read.
    assert!(taken(!7).is_empty());
}

#[test]
fn a_change_of_kind_takes_the_flags_along_in_one_undo_step() {
    let mut o = open("kind", &fixture());
    let s = &mut o.1;
    // The invented flag is a bomb spawn of team 1.
    assert_eq!(flags(s, 0), 3);
    s.apply(step(vec![set(0, "team", i64::from(NEUTRAL_TEAM))])).unwrap();
    assert_eq!(flags(s, 0), 4);
    s.apply(step(vec![set(0, "type", 3)])).unwrap();
    assert_eq!(flags(s, 0), 7);
    s.apply(step(vec![set(0, "type", 11)])).unwrap();
    assert_eq!(flags(s, 0), 0);
    for (ty, team, had) in [(3, 8, 7), (2, 8, 4), (2, 1, 3)] {
        assert!(s.undo());
        let int = |f| s.scenario().unwrap().get(FLAGS, 0, f).unwrap().as_int();
        assert_eq!((int("type"), int("team"), flags(s, 0)), (Some(ty), Some(team), had));
    }
    assert!(!s.can_undo());
    assert!(!s.is_dirty());
    assert!(s.redo());
    assert_eq!(flags(s, 0), 4);
}

/// A menu dragged over the teams is one step, and its redo is where it
/// ended.
#[test]
fn a_merged_run_of_kinds_ends_with_the_last_ones_flags() {
    let mut o = open("merge", &fixture());
    let s = &mut o.1;
    let key = s.new_key();
    for (ty, team) in [(0, 8), (1, 2), (2, 8), (0, 1)] {
        s.apply(step(vec![set(0, "type", ty), set(0, "team", team)]).merging(key)).unwrap();
        assert_eq!(flags(s, 0), needed(ty as u16, team as u16));
    }
    assert!(s.undo());
    assert!(!s.can_undo(), "one step");
    assert_eq!(flags(s, 0), 3);
    assert!(s.redo());
    let int = |f| s.scenario().unwrap().get(FLAGS, 0, f).unwrap().as_int();
    assert_eq!((int("type"), int("team"), flags(s, 0)), (Some(0), Some(1), 3));
}

#[test]
fn flags_somebody_chose_stay() {
    let mut o = open("chosen", &fixture());
    let s = &mut o.1;
    s.apply(step(vec![set(0, "flags", i64::from(ONE))])).unwrap();
    s.apply(step(vec![set(0, "type", 0), set(0, "team", 0)])).unwrap();
    assert_eq!(flags(s, 0), ONE);
    // A step that says them itself has the last word.
    s.apply(step(vec![set(0, "flags", 7), set(0, "type", 1), set(0, "flags", 2)])).unwrap();
    assert_eq!(flags(s, 0), 2);
}

/// A swap-removal in the step: the flag that takes the slot is the one the
/// later sets name.
#[test]
fn a_step_follows_the_flag_a_removal_moved() {
    let mut o = open("moved", &fixture());
    let s = &mut o.1;
    let ball = s.scenario().unwrap().new_entry(FLAGS, None, None).unwrap();
    s.apply(step(vec![Op::Add { block: FLAGS, entry: ball }, set(1, "type", 4)])).unwrap();
    assert_eq!((flags(s, 0), flags(s, 1)), (3, 0));
    s.apply(step(vec![Op::Remove { block: FLAGS, index: 0 }, set(0, "type", 1)])).unwrap();
    assert_eq!(flags(s, 0), 7);
}

/// A map saved with a bomb spawn the game skips opens as it is, is named,
/// and is put right in one step.
#[test]
fn a_saved_flag_left_out_is_found_and_fixed_in_one_step() {
    let mut bytes = fixture();
    let at = crate::fixture::sfile(crate::fixture::FLAGS_AT) + 0x16;
    bytes[at] = 0;
    let mut o = open("saved", &bytes);
    let s = &mut o.1;
    assert_eq!(s.scenario().unwrap().left_out_flags(), [0]);
    assert!(!s.is_dirty(), "opening changes nothing");
    // A goal placed beside it is in play, and one with the wrong bit is not.
    let index = s.scenario().unwrap().block(FLAGS).len();
    let entry = s.scenario().unwrap().new_entry(FLAGS, None, None).unwrap();
    s.apply(step(vec![Op::Add { block: FLAGS, entry }, set(index, "team", 8), set(index, "flags", 3)])).unwrap();
    assert_eq!(s.scenario().unwrap().left_out_flags(), [0, index]);
    assert_eq!(s.fix_left_out_flags().unwrap(), [0, index]);
    assert_eq!((flags(s, 0), flags(s, index)), (3, 4));
    assert!(s.scenario().unwrap().left_out_flags().is_empty());
    assert!(s.undo());
    assert_eq!(s.scenario().unwrap().left_out_flags(), [0, index], "one step");
    s.fix_left_out_flags().unwrap();
    // Nothing left to fix is no step.
    assert_eq!(s.fix_left_out_flags().unwrap(), [] as [usize; 0]);
    assert!(s.undo());
    assert_eq!(s.scenario().unwrap().left_out_flags(), [0, index]);
}

#[test]
fn the_flags_field_is_the_word_the_game_reads() {
    let f = block(FLAGS).field(crate::scenario::flag_rules::FIELD).unwrap();
    assert_eq!((f.offset, f.ty, f.editable), (0x16, crate::layout::FieldType::U16, true));
}

/// Every flag of the retail multiplayer maps on the owner's disc
/// (`H2_DISC`, else `disc/halo2.iso`) has exactly the flags its type and
/// team need.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_flags_hold_what_their_kind_needs() {
    let iso = crate::tests::disc_iso();
    let mut seen = 0;
    for (name, source) in MapSource::disc_maps(&iso).unwrap() {
        let mut m = source.open().unwrap();
        if m.header().cache_type != map::CacheType::Multiplayer {
            continue;
        }
        let s = crate::Scenario::read(&mut m).unwrap_or_else(|e| panic!("{name}: {e}"));
        for i in 0..s.block(FLAGS).len() {
            let int = |f| s.get(FLAGS, i, f).unwrap().as_int().unwrap() as u16;
            assert_eq!(int("flags"), needed(int("type"), int("team")), "{name} flag {i}");
            seen += 1;
        }
    }
    assert!(seen > 900, "{seen}");
}
