use super::*;
use guest_layout::testing::FakeGuest;

const BLOCK: u32 = 0x0060_0000;
const CLOCK: u32 = 0x0061_0000;
const TICK: u32 = 300;

/// A game in a cutscene: the block's skip and outro bytes as given, the
/// save written, nothing asked, the last revert long ago.
fn guest(skip: u8, outro: u8) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(CINEMATIC, BLOCK).put_u8(BLOCK + SKIP, skip).put_u8(BLOCK + OUTRO, outro);
    g.put_u32(TIME, CLOCK).put_u32(CLOCK + 8, TICK).put_u32(REVERTED_TICK, 12);
    g.put_u32(SAVE_LEVEL, 0);
    g.put_u8(SAVING, 0).put_u8(BSP_PENDING, 1).put_u8(REQUEST, 0).put_u8(REVERT_NOW, 0);
    g
}

fn bytes(g: &FakeGuest) -> [u8; 4] {
    [BSP_PENDING, SAVING, REQUEST, REVERT_NOW].map(|a| g.u8(a).unwrap())
}

#[test]
fn a_skippable_cutscene_takes_the_press_bytes() {
    let mut g = guest(1, 0);
    let a = ask(&mut g).unwrap();
    assert_eq!((a.skipped, a.why.as_str()), (true, ASKED));
    // As 0x14d74b..0x14d759: the pending switch and the in-flight byte
    // cleared, the request set; the revert itself is the main loop's.
    assert_eq!(bytes(&g), [0, 0, 1, 0]);
    // Asked again before the main loop ran it.
    let a = ask(&mut g).unwrap();
    assert_eq!((a.skipped, a.why.as_str()), (false, PENDING));
}

#[test]
fn no_skip_byte_no_game_or_a_save_in_flight_is_refused_with_the_reason() {
    let mut g = guest(0, 0);
    assert_eq!(ask(&mut g).unwrap(), Answer::no(NOT_SKIPPABLE));
    assert_eq!(bytes(&g), [1, 0, 0, 0]);
    let mut none = FakeGuest::new();
    none.put_u32(CINEMATIC, 0);
    assert_eq!(ask(&mut none).unwrap(), Answer::no(NO_GAME));
    // The cutscene's own save asked (level 4) or being written.
    let mut g = guest(1, 0);
    g.put_u32(SAVE_LEVEL, 4);
    assert_eq!(ask(&mut g).unwrap(), Answer::no(SAVING_NOW));
    let mut g = guest(1, 0);
    g.put_u8(SAVING, 1);
    assert_eq!(ask(&mut g).unwrap(), Answer::no(SAVING_NOW));
    assert_eq!(bytes(&g), [1, 1, 0, 0]);
    // A revert already asked.
    let mut g = guest(1, 0);
    g.put_u8(REVERT_NOW, 1);
    assert_eq!(ask(&mut g).unwrap(), Answer::no(PENDING));
}

#[test]
fn an_outro_leaves_the_decision_to_the_main_loops_check() {
    let mut g = guest(1, 1);
    let a = ask(&mut g).unwrap();
    assert_eq!((a.skipped, a.why.as_str()), (true, ASKED_OUTRO));
    // Only the request: 0x12bad0 asks 0x163b60 before anything else moves.
    assert_eq!(bytes(&g), [1, 0, 1, 0]);
}

#[test]
fn the_setting_skips_once_the_checkpoint_is_written_and_not_on_a_revert_tick() {
    // Off: nothing, even with a skippable cutscene.
    let mut g = guest(1, 0);
    assert!(!after_scripts(&mut g, false).unwrap());
    assert_eq!(bytes(&g), [1, 0, 0, 0]);
    // On, no cutscene.
    let mut g = guest(0, 0);
    assert!(!after_scripts(&mut g, true).unwrap());
    // On, the save still asked: wait.
    let mut g = guest(1, 0);
    g.put_u32(SAVE_LEVEL, 4);
    assert!(!after_scripts(&mut g, true).unwrap());
    assert_eq!(bytes(&g), [1, 0, 0, 0]);
    // Written: asked.
    g.put_u32(SAVE_LEVEL, 0);
    assert!(after_scripts(&mut g, true).unwrap());
    assert_eq!(bytes(&g), [0, 0, 1, 0]);
    // The tick of the revert: the restored script passes the cutscene
    // over itself.
    let mut g = guest(1, 0);
    g.put_u32(REVERTED_TICK, TICK);
    assert!(!after_scripts(&mut g, true).unwrap());
    assert_eq!(bytes(&g), [1, 0, 0, 0]);
}
