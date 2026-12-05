//! Prefix-code books.
//!
//! A book is given as `(symbol, length)` pairs in code-tree order: the codes
//! are assigned left to right, each one the next free code of its length.
//! Decoding looks the first [`FAST_BITS`] bits up in a table, then walks a
//! binary tree for longer codes.

use crate::bits::BitReader;
use crate::{Error, Result};

const FAST_BITS: u32 = 9;

#[derive(Clone, Copy)]
enum Fast {
    /// Symbol and code length.
    Leaf(u16, u8),
    /// The code is longer than `FAST_BITS`; continue from this tree node.
    Node(u32),
    Invalid,
}

pub(crate) struct Book {
    fast: Vec<Fast>,
    /// Children of internal nodes; a value `>= LEAF` is `LEAF + symbol`.
    tree: Vec<[u32; 2]>,
    max_len: u32,
}

const LEAF: u32 = 1 << 31;
const EMPTY: u32 = u32::MAX;

impl Book {
    pub fn new<S: Copy + Into<u32>>(codes: &[(S, u8)]) -> Self {
        let max_len = codes.iter().map(|&(_, l)| u32::from(l)).max().unwrap_or(1);
        let mut tree: Vec<[u32; 2]> = vec![[EMPTY; 2]];
        let mut fast = vec![Fast::Invalid; 1 << FAST_BITS];
        // Left-aligned in 32 bits so every length shares one counter.
        let mut next: u64 = 0;
        for &(sym, len) in codes {
            let len = u32::from(len);
            assert!((1..=31).contains(&len), "code length {len}");
            let code = (next >> (32 - len)) as u32;
            next += 1u64 << (32 - len);
            assert!(next <= 1 << 32, "over-full code book");
            let sym = sym.into();
            // Tree path.
            let mut node = 0usize;
            for i in (0..len).rev() {
                let b = ((code >> i) & 1) as usize;
                if i == 0 {
                    tree[node][b] = LEAF + sym;
                } else {
                    if tree[node][b] == EMPTY {
                        tree.push([EMPTY; 2]);
                        tree[node][b] = (tree.len() - 1) as u32;
                    }
                    node = tree[node][b] as usize;
                }
            }
            // Fast table.
            if len <= FAST_BITS {
                let base = (code << (FAST_BITS - len)) as usize;
                for e in &mut fast[base..base + (1 << (FAST_BITS - len))] {
                    *e = Fast::Leaf(sym as u16, len as u8);
                }
            }
        }
        // Prefixes of the long codes point into the tree.
        for (prefix, entry) in fast.iter_mut().enumerate() {
            if matches!(entry, Fast::Leaf(..)) {
                continue;
            }
            let mut node = 0u32;
            for i in (0..FAST_BITS).rev() {
                let b = (prefix >> i) & 1;
                node = tree[node as usize][b];
                if node == EMPTY || node >= LEAF {
                    break;
                }
            }
            if node != EMPTY && node < LEAF {
                *entry = Fast::Node(node);
            }
        }
        Self { fast, tree, max_len }
    }

    pub fn decode(&self, r: &mut BitReader<'_>) -> Result<u32> {
        let at = r.position();
        match self.fast[r.peek(FAST_BITS) as usize] {
            Fast::Leaf(sym, len) => {
                r.skip(len as usize)?;
                Ok(u32::from(sym))
            }
            Fast::Node(mut node) => {
                r.skip(FAST_BITS as usize)?;
                for _ in FAST_BITS..self.max_len {
                    let next = self.tree[node as usize][r.read(1)? as usize];
                    if next == EMPTY {
                        break;
                    }
                    if next >= LEAF {
                        return Ok(next - LEAF);
                    }
                    node = next;
                }
                Err(Error::BadCode { bit: at })
            }
            Fast::Invalid => Err(Error::BadCode { bit: at }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bits::BitWriter;

    fn bits(s: &str) -> (Vec<u8>, usize) {
        let mut w = BitWriter::default();
        for c in s.chars().filter(|c| !c.is_whitespace()) {
            w.push(&[if c == '1' { 0x80 } else { 0 }], 0, 1);
        }
        w.into_parts()
    }

    #[test]
    fn assigns_codes_in_tree_order() {
        // Codes: 7 -> 0, 3 -> 100, 9 -> 101, 4 -> 11.
        let book = Book::new(&[(7u8, 1), (3, 3), (9, 3), (4, 2)]);
        let (data, n) = bits("0 100 101 11 0");
        let mut r = BitReader::new(&data, n);
        let got: Vec<u32> = (0..5).map(|_| book.decode(&mut r).unwrap()).collect();
        assert_eq!(got, [7, 3, 9, 4, 7]);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn decodes_codes_longer_than_the_fast_table() {
        // A comb: 0, 10, 110, ..., 1^13 0, 1^14.
        let codes: Vec<(u16, u8)> =
            (0..15u16).map(|i| (i, (i + 1).min(14) as u8)).collect();
        let book = Book::new(&codes);
        let (data, n) = bits("1111111111110 11111111111111 0 10");
        let mut r = BitReader::new(&data, n);
        assert_eq!(book.decode(&mut r).unwrap(), 12);
        assert_eq!(book.decode(&mut r).unwrap(), 14);
        assert_eq!(book.decode(&mut r).unwrap(), 0);
        assert_eq!(book.decode(&mut r).unwrap(), 1);
    }

    #[test]
    fn truncated_code_is_an_error() {
        let book = Book::new(&[(0u8, 1), (1, 2), (2, 2)]);
        let (data, _) = bits("1");
        let mut r = BitReader::new(&data, 1);
        assert!(book.decode(&mut r).is_err());
    }

    #[test]
    fn every_format_book_is_complete() {
        use crate::tables::*;
        for (name, n) in [
            ("scale", SCALE_CODES.len()),
            ("scale rl", SCALE_RL_CODES.len()),
            ("coef0", COEF0_CODES.len()),
            ("coef1", COEF1_CODES.len()),
            ("vec4", VEC4_CODES.len()),
            ("vec2", VEC2_CODES.len()),
            ("vec1", VEC1_CODES.len()),
        ] {
            assert!(n > 0, "{name}");
        }
        fn kraft<S>(c: &[(S, u8)]) -> f64 {
            c.iter().map(|&(_, l)| 0.5f64.powi(i32::from(l))).sum()
        }
        for k in [
            kraft(&SCALE_CODES),
            kraft(&SCALE_RL_CODES),
            kraft(&COEF0_CODES),
            kraft(&COEF1_CODES),
            kraft(&VEC4_CODES),
            kraft(&VEC2_CODES),
            kraft(&VEC1_CODES),
        ] {
            assert!((k - 1.0).abs() < 1e-12, "{k}");
        }
    }
}
