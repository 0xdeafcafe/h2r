//! The fields of entity type 7, `game-engine-statborg` (vtable `0x4516a8`:
//! type `0x9b910`, name `0x9b920`): the encode `0x9bbf0` (slot 14) and the
//! decode `0x9bd40` (slot 15). A field is one row of nine 16-bit stats: a
//! row per player (16 in retail) and a row per team (8), each behind a
//! presence bit, so the update mask has one bit per row, players first.
//!
//! ```text
//!  field k (0 .. players)            mask bit k       9 x 16 bits, record + k * 0x12
//!  field players + t (0 .. teams)    mask bit players + t   9 x 16 bits, record + 0x120 + t * 0x12
//! ```
//!
//! The row counts are the shape of the record, a parameter here
//! ([`Shape::RETAIL`] is retail's); the frame's reserve is the field count
//! as in retail (`0x9bc0e`: `0x18`).

use crate::frame::Frame;
use crate::stream::Stream;

/// How many rows the record has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub players: usize,
    pub teams: usize,
}

impl Shape {
    pub const RETAIL: Shape = Shape { players: 16, teams: 8 };

    pub fn fields(&self) -> usize {
        self.players + self.teams
    }

    fn check(&self) {
        assert!(self.fields() <= 64, "sim-net: statborg shape {self:?} needs more than a 64-bit mask");
    }
}

/// Nine stats words of one player or team (the words keep retail's
/// offsets until the apply side names them).
pub type Row = [u16; 9];

/// The record: players' rows then teams'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statborg {
    pub players: Vec<Row>,
    pub teams: Vec<Row>,
}

impl Statborg {
    pub fn new(shape: Shape) -> Self {
        Self { players: vec![[0; 9]; shape.players], teams: vec![[0; 9]; shape.teams] }
    }

    pub fn shape(&self) -> Shape {
        Shape { players: self.players.len(), teams: self.teams.len() }
    }

    /// Row of field `k` (players first).
    fn row(&self, k: usize) -> &Row {
        if k < self.players.len() { &self.players[k] } else { &self.teams[k - self.players.len()] }
    }

    fn row_mut(&mut self, k: usize) -> &mut Row {
        let p = self.players.len();
        if k < p { &mut self.players[k] } else { &mut self.teams[k - p] }
    }
}

/// `0x9bd40`: reads one update into `out`, whose untouched rows keep their
/// values; returns the mask of rows present (retail writes it through an
/// out pointer and returns whether it is not zero).
pub fn decode(out: &mut Statborg, r: &mut Stream) -> u64 {
    out.shape().check();
    let mut mask = 0u64;
    for k in 0..out.shape().fields() {
        if r.read_bit() {
            let row = out.row_mut(k);
            for w in row.iter_mut() {
                *w = r.read_bits(16) as u16;
            }
            mask |= 1 << k;
        }
    }
    mask
}

/// What an encode wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoded {
    /// The rows that went in.
    pub written: u64,
    /// The requested rows that did not fit and were taken back.
    pub dropped: u64,
}

/// `0x9bbf0`: writes the rows of `requested` that fit. `extra` is the
/// caller's reserve: bits the update must leave free. `None` if the packet
/// cannot hold the presence bits plus `extra` (retail returns false and
/// writes nothing).
pub fn encode(s: &Statborg, requested: u64, extra: i32, w: &mut Stream) -> Option<Encoded> {
    let shape = s.shape();
    shape.check();
    let reserve = extra + shape.fields() as i32;
    if w.remaining() < reserve {
        return None;
    }
    let mut f = Frame::new(w, requested, reserve);
    for k in 0..shape.fields() {
        if f.begin(k as u32) {
            for &word in s.row(k) {
                f.w.write_bits(u32::from(word), 16);
            }
        }
        f.end();
    }
    Some(Encoded { written: f.written, dropped: f.dropped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Statborg {
        let mut s = Statborg::new(Shape::RETAIL);
        for (k, row) in s.players.iter_mut().chain(s.teams.iter_mut()).enumerate() {
            for (i, w) in row.iter_mut().enumerate() {
                *w = (k * 1000 + i * 77) as u16 ^ 0x8001;
            }
        }
        s
    }

    #[test]
    fn rows_round_trip_by_mask() {
        let s = sample();
        let want = (1u64 << 3) | (1 << 15) | (1 << 16) | (1 << 23);
        let mut w = Stream::writer(256);
        let e = encode(&s, want, 0, &mut w).unwrap();
        assert_eq!((e.written, e.dropped), (want, 0));
        let mut r = Stream::reader(w.bytes());
        let mut got = Statborg::new(Shape::RETAIL);
        assert_eq!(decode(&mut got, &mut r), want);
        for k in [3, 15] {
            assert_eq!(got.players[k], s.players[k]);
        }
        for t in [0, 7] {
            assert_eq!(got.teams[t], s.teams[t]);
        }
        assert_eq!(got.players[0], [0; 9]);
    }

    #[test]
    fn a_row_that_leaves_no_room_for_the_presence_bits_is_taken_back() {
        let s = sample();
        // 296 bits: one row (144 + its bit) fits, a second leaves 6 of the 23 it needs.
        let mut w = Stream::writer(37);
        let e = encode(&s, 0b11, 0, &mut w).unwrap();
        assert_eq!((e.written, e.dropped), (0b01, 0b10));
    }

    #[test]
    fn too_small_a_packet_writes_nothing() {
        assert_eq!(encode(&sample(), 1, 0, &mut Stream::writer(2)), None);
    }

    #[test]
    fn a_wider_shape_is_a_value() {
        let shape = Shape { players: 32, teams: 16 };
        let mut s = Statborg::new(shape);
        s.players[31] = [9; 9];
        let mut w = Stream::writer(512);
        encode(&s, 1 << 31, 0, &mut w).unwrap();
        let mut got = Statborg::new(shape);
        assert_eq!(decode(&mut got, &mut Stream::reader(w.bytes())), 1 << 31);
        assert_eq!(got.players[31], [9; 9]);
    }
}
