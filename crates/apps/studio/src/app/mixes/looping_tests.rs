//! What of a looping sound's track is the start, the loop and the end.

use super::{DETAIL_LEN, DETAIL_SOUND, DETAILS, PIECES, TRACK_LEN, TRACKS, WAY_OUT};
use crate::app::{fx, music};
use map::TagId;

#[test]
fn the_parts_are_the_engines_own_segments() {
    let at = |name: &str| music::PIECES[music::piece_index(name).expect("piece")].offset;
    assert_eq!(PIECES, [["in", "loop", "out"].map(at), ["alt_trans_in", "alt_loop", "alt_out"].map(at)]);
    assert_eq!(WAY_OUT, at("alt_trans_out"));
}

/// Bytes at 0, for the Music window's own reader.
struct Flat(Vec<u8>);

impl fx::Bytes for Flat {
    fn bytes(&self, at: u32, n: u32) -> Option<Vec<u8>> {
        self.0.get(at as usize..(at + n) as usize).map(<[u8]>::to_vec)
    }
}

#[test]
fn a_track_and_a_detail_are_where_the_music_window_reads_them() {
    let (tracks, details) = (0x40, 0x100);
    let mut b = vec![0; 0x200];
    let snd = u32::from_be_bytes(*b"snd!");
    for (at, v) in [
        (TRACKS, 2),
        (TRACKS + 4, tracks),
        (DETAILS, 2),
        (DETAILS + 4, details),
        (tracks + TRACK_LEN + PIECES[0][1], snd),
        (tracks + TRACK_LEN + PIECES[0][1] + 4, 9),
        (details + DETAIL_LEN + DETAIL_SOUND, snd),
        (details + DETAIL_LEN + DETAIL_SOUND + 4, 7),
    ] {
        b[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
    }
    let read = music::read_at(&Flat(b), 0);
    assert_eq!((read.tracks.len(), read.details.len()), (2, 2));
    assert_eq!((read.tracks[1].pieces[1], read.details[1].sound), (TagId(9), TagId(7)));
}
