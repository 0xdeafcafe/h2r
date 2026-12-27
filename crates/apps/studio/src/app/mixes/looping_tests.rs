//! What of a looping sound's track is the start, the loop and the end.

use super::PIECES;
use crate::app::music;

#[test]
fn the_parts_are_the_engines_own_segments() {
    let at = |name: &str| music::PIECES[music::piece_index(name).expect("piece")].offset;
    assert_eq!(PIECES, [["in", "loop", "out"].map(at), ["alt_trans_in", "alt_loop", "alt_out"].map(at)]);
}
