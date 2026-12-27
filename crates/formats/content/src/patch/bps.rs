//! BPS (byuu's patch format): `BPS1`, varints for the source size, target
//! size and metadata size, the metadata, then actions up to the last 12
//! bytes, which are the CRC32s of the source, the target and the patch
//! (the patch's over everything before its own CRC).
//!
//! Actions are a varint `(length - 1) << 2 | kind`: SourceRead (copy the
//! source at the output position), TargetRead (bytes from the patch),
//! SourceCopy and TargetCopy (copy from a signed, relative cursor into the
//! source or the target so far). Applying needs the whole source.
use std::ops::Range;

use super::write::{common, varint as put};
use super::{PatchError, truncated};

const F: &str = "BPS";

/// CRC-32 (IEEE, reflected, as zlib and BPS use).
pub fn crc32(bytes: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *e = c;
        }
        t
    });
    !bytes.iter().fold(!0u32, |c, b| {
        table[((c ^ u32::from(*b)) & 0xff) as usize] ^ (c >> 8)
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bps {
    pub source_size: u64,
    pub target_size: u64,
    pub metadata: Vec<u8>,
    actions: Vec<u8>,
    pub source_crc: u32,
    pub target_crc: u32,
}

fn varint(bytes: &[u8], at: &mut usize) -> Result<u64, PatchError> {
    let mut data: u64 = 0;
    let mut shift: u64 = 1;
    loop {
        let Some(&x) = bytes.get(*at) else {
            return Err(truncated(F, "number"));
        };
        *at += 1;
        let overflow = || PatchError::Malformed {
            format: F,
            why: "number too large".into(),
        };
        data = u64::from(x & 0x7f)
            .checked_mul(shift)
            .and_then(|v| data.checked_add(v))
            .ok_or_else(overflow)?;
        if x & 0x80 != 0 {
            return Ok(data);
        }
        if shift > u64::MAX >> 7 {
            return Err(overflow());
        }
        shift <<= 7;
        data = data.checked_add(shift).ok_or_else(overflow)?;
    }
}

/// A few bytes of the target that the source has too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// Where they are in the target.
    pub at: Range<u64>,
    /// Where they start in the source.
    pub from: u64,
}

/// TargetRead of `bytes`, if there are any.
fn give(out: &mut Vec<u8>, bytes: &[u8]) {
    if !bytes.is_empty() {
        put(out, (bytes.len() as u64 - 1) << 2 | 1);
        out.extend(bytes);
    }
}

/// How a cursor at `was` gets to `to`.
fn put_move(out: &mut Vec<u8>, was: u64, to: u64) {
    put(out, was.abs_diff(to) << 1 | u64::from(to < was));
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().expect("4 bytes"))
}

impl Bps {
    /// Parse the header and footer and check the patch's own CRC.
    pub fn parse(bytes: &[u8]) -> Result<Self, PatchError> {
        if !bytes.starts_with(b"BPS1") {
            return Err(PatchError::Malformed {
                format: F,
                why: "no BPS1 magic".into(),
            });
        }
        if bytes.len() < 4 + 3 + 12 {
            return Err(truncated(F, "header or footer"));
        }
        let footer = bytes.len() - 12;
        if crc32(&bytes[..bytes.len() - 4]) != le32(&bytes[bytes.len() - 4..]) {
            return Err(PatchError::Malformed {
                format: F,
                why: "patch CRC32 mismatch (damaged or truncated)".into(),
            });
        }
        let head = &bytes[..footer];
        let mut at = 4;
        let source_size = varint(head, &mut at)?;
        let target_size = varint(head, &mut at)?;
        let meta = varint(head, &mut at)?;
        let meta = usize::try_from(meta).ok().filter(|m| *m <= head.len() - at);
        let Some(meta) = meta else {
            return Err(truncated(F, "metadata"));
        };
        let metadata = head[at..at + meta].to_vec();
        at += meta;
        Ok(Self {
            source_size,
            target_size,
            metadata,
            actions: head[at..].to_vec(),
            source_crc: le32(&bytes[footer..footer + 4]),
            target_crc: le32(&bytes[footer + 4..footer + 8]),
        })
    }

    /// The ranges of the target whose bytes are in the patch (TargetRead), in
    /// order. The rest is copied.
    pub fn literals(&self) -> Result<Vec<Range<u64>>, PatchError> {
        let (mut out, a): (Vec<Range<u64>>, _) = (Vec::new(), &self.actions);
        let (mut at, mut to) = (0, 0u64);
        while at < a.len() {
            let d = varint(a, &mut at)?;
            let start = to;
            to = start.saturating_add((d >> 2) + 1);
            if to > self.target_size {
                return Err(PatchError::Malformed { format: F, why: format!("action writes past the target's {} bytes", self.target_size) });
            }
            match d & 3 {
                0 => {}
                1 => {
                    at = usize::try_from(to - start).ok().and_then(|n| at.checked_add(n)).filter(|end| *end <= a.len()).ok_or_else(|| truncated(F, "TargetRead data"))?;
                    match out.last_mut() {
                        Some(last) if last.end == start => last.end = to,
                        _ => out.push(start..to),
                    }
                }
                _ => {
                    varint(a, &mut at)?;
                }
            }
        }
        Ok(out)
    }

    /// This patch, with what it gives of `known` copied from `source`
    /// instead, however few bytes that is. It makes the same target. One that
    /// `source` does not have where it says is still given.
    pub fn copying(&self, source: &[u8], known: &[Known]) -> Result<Vec<u8>, PatchError> {
        let bad = |why: &str| PatchError::Malformed { format: F, why: why.into() };
        if source.len() as u64 != self.source_size {
            return Err(PatchError::BaseMismatch { format: F, what: "source size".into() });
        }
        let mut known: Vec<&Known> = known.iter().filter(|k| !k.at.is_empty()).collect();
        known.sort_by_key(|k| k.at.start);
        let mut known = &known[..];

        let mut out = b"BPS1".to_vec();
        for size in [self.source_size, self.target_size, self.metadata.len() as u64] {
            put(&mut out, size);
        }
        out.extend(&self.metadata);
        let a = &self.actions;
        let (mut at, mut to) = (0, 0u64);
        // The SourceCopy cursor, in this patch and in the new one.
        let (mut was, mut cursor) = (0u64, 0u64);
        while at < a.len() {
            let d = varint(a, &mut at)?;
            let (start, len) = (to, (d >> 2) + 1);
            to = start.checked_add(len).filter(|to| *to <= self.target_size).ok_or_else(|| bad("an action writes past the target"))?;
            match d & 3 {
                0 => put(&mut out, d),
                1 => {
                    let n = usize::try_from(len).map_err(|_| bad("length"))?;
                    let bytes = at.checked_add(n).and_then(|end| a.get(at..end)).ok_or_else(|| truncated(F, "TargetRead data"))?;
                    at += n;
                    // What is given starts at `kept`, up to the next copy.
                    let (mut kept, mut i) = (0, 0);
                    while i < n {
                        let here = start + i as u64;
                        while known.first().is_some_and(|k| k.at.end <= here) {
                            known = &known[1..];
                        }
                        let copy = known.iter().take_while(|k| k.at.start <= here).filter_map(|k| {
                            let left = usize::try_from(k.at.end.checked_sub(here)?).ok()?.min(n - i);
                            let from = k.from.checked_add(here - k.at.start)?;
                            let same = common(source.get(usize::try_from(from).ok()?..)?, &bytes[i..]);
                            (left > 0 && same >= left).then_some((from, same))
                        });
                        let Some((from, same)) = copy.max_by_key(|c| c.1) else {
                            let next = known.iter().map(|k| k.at.start).find(|s| *s > here);
                            i = next.map_or(n, |s| usize::try_from(s - start).map_or(n, |s| s.min(n)));
                            continue;
                        };
                        give(&mut out, &bytes[kept..i]);
                        put(&mut out, (same as u64 - 1) << 2 | 2);
                        put_move(&mut out, cursor, from);
                        cursor = from + same as u64;
                        i += same;
                        kept = i;
                    }
                    give(&mut out, &bytes[kept..]);
                }
                2 => {
                    let r = varint(a, &mut at)?;
                    let from = if r & 1 != 0 { was.checked_sub(r >> 1) } else { was.checked_add(r >> 1) };
                    let from = from.ok_or_else(|| bad("copy cursor out of range"))?;
                    put(&mut out, d);
                    put_move(&mut out, cursor, from);
                    was = from.checked_add(len).ok_or_else(|| bad("copy cursor out of range"))?;
                    cursor = was;
                }
                _ => {
                    put(&mut out, d);
                    put(&mut out, varint(a, &mut at)?);
                }
            }
        }
        out.extend(self.source_crc.to_le_bytes());
        out.extend(self.target_crc.to_le_bytes());
        out.extend(crc32(&out).to_le_bytes());
        Ok(out)
    }

    /// The target, from the whole source. Checks the source's size and CRC
    /// first and the target's after.
    pub fn apply(&self, source: &[u8]) -> Result<Vec<u8>, PatchError> {
        let mismatch = |what: &str| PatchError::BaseMismatch {
            format: F,
            what: what.into(),
        };
        if source.len() as u64 != self.source_size {
            return Err(mismatch("source size"));
        }
        if crc32(source) != self.source_crc {
            return Err(mismatch("source CRC32"));
        }
        let bad = |why: String| PatchError::Malformed { format: F, why };
        let size = usize::try_from(self.target_size)
            .ok()
            .filter(|s| *s <= u32::MAX as usize)
            .ok_or_else(|| bad(format!("target size {} over 4 GiB", self.target_size)))?;
        let mut target: Vec<u8> = Vec::with_capacity(size);
        let (mut source_rel, mut target_rel) = (0u64, 0u64);
        let a = &self.actions;
        let mut at = 0;
        while at < a.len() {
            let d = varint(a, &mut at)?;
            let len = usize::try_from((d >> 2) + 1).map_err(|_| bad("length".into()))?;
            if len > size - target.len() {
                return Err(bad(format!("action writes past the target's {size} bytes")));
            }
            match d & 3 {
                0 => {
                    let from = target.len();
                    let s = source
                        .get(from..from + len)
                        .ok_or_else(|| bad("SourceRead past the source".into()))?;
                    target.extend_from_slice(s);
                }
                1 => {
                    let s = a
                        .get(at..at + len)
                        .ok_or_else(|| truncated(F, "TargetRead data"))?;
                    target.extend_from_slice(s);
                    at += len;
                }
                kind => {
                    let r = varint(a, &mut at)?;
                    let delta = r >> 1;
                    let cursor = if kind == 2 {
                        &mut source_rel
                    } else {
                        &mut target_rel
                    };
                    *cursor = if r & 1 != 0 {
                        cursor.checked_sub(delta)
                    } else {
                        cursor.checked_add(delta)
                    }
                    .ok_or_else(|| bad("copy cursor out of range".into()))?;
                    let from = usize::try_from(*cursor).unwrap_or(usize::MAX);
                    if kind == 2 {
                        let s = source
                            .get(from..from.saturating_add(len))
                            .ok_or_else(|| bad("SourceCopy past the source".into()))?;
                        target.extend_from_slice(s);
                    } else {
                        // May overlap what it writes: copy byte by byte.
                        if from >= target.len() {
                            return Err(bad("TargetCopy from bytes not yet written".into()));
                        }
                        for i in 0..len {
                            let b = target[from + i];
                            target.push(b);
                        }
                    }
                    *cursor += len as u64;
                }
            }
        }
        if target.len() != size {
            return Err(bad(format!(
                "actions write {} bytes, the header says {size}",
                target.len()
            )));
        }
        if crc32(&target) != self.target_crc {
            return Err(mismatch("target CRC32 (the result)"));
        }
        Ok(target)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn put(out: &mut Vec<u8>, mut data: u64) {
        loop {
            let x = (data & 0x7f) as u8;
            data >>= 7;
            if data == 0 {
                out.push(0x80 | x);
                return;
            }
            out.push(x);
            data -= 1;
        }
    }
    pub(crate) enum Act<'a> {
        SourceRead(usize),
        TargetRead(&'a [u8]),
        SourceCopy(usize, i64),
        TargetCopy(usize, i64),
    }
    /// A BPS patch from `actions`, with correct CRCs for `source`/`target`.
    pub(crate) fn build(source: &[u8], target: &[u8], actions: &[Act]) -> Vec<u8> {
        let mut p = b"BPS1".to_vec();
        put(&mut p, source.len() as u64);
        put(&mut p, target.len() as u64);
        put(&mut p, 3);
        p.extend(b"m=1");
        let rel = |p: &mut Vec<u8>, d: i64| put(p, (d.unsigned_abs() << 1) | (d < 0) as u64);
        for a in actions {
            match a {
                Act::SourceRead(n) => put(&mut p, (*n as u64 - 1) << 2),
                Act::TargetRead(b) => {
                    put(&mut p, ((b.len() as u64 - 1) << 2) | 1);
                    p.extend(*b);
                }
                Act::SourceCopy(n, d) => {
                    put(&mut p, ((*n as u64 - 1) << 2) | 2);
                    rel(&mut p, *d);
                }
                Act::TargetCopy(n, d) => {
                    put(&mut p, ((*n as u64 - 1) << 2) | 3);
                    rel(&mut p, *d);
                }
            }
        }
        p.extend(crc32(source).to_le_bytes());
        p.extend(crc32(target).to_le_bytes());
        p.extend(crc32(&p).to_le_bytes());
        p
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn varints_round_trip() {
        for v in [
            0u64,
            1,
            127,
            128,
            129,
            16383,
            16384,
            1 << 40,
            u32::MAX as u64,
        ] {
            let mut b = Vec::new();
            put(&mut b, v);
            let mut at = 0;
            assert_eq!(varint(&b, &mut at).unwrap(), v);
            assert_eq!(at, b.len());
        }
    }

    pub(crate) fn sample() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let source = b"0123456789abcdef".to_vec();
        // "0123" read, "XY" new, "cdef" copied from the source, "efefef"
        // copied from the target as it is written (overlapping), "45"
        // copied from the source after moving the cursor back.
        let target = b"0123XYcdefefefef45".to_vec();
        let patch = build(
            &source,
            &target,
            &[
                Act::SourceRead(4),
                Act::TargetRead(b"XY"),
                Act::SourceCopy(4, 12),
                Act::TargetCopy(6, 8),
                Act::SourceCopy(2, -12),
            ],
        );
        (source, target, patch)
    }

    #[test]
    fn applies_every_action() {
        let (source, target, patch) = sample();
        let bps = Bps::parse(&patch).unwrap();
        assert_eq!(bps.metadata, b"m=1");
        assert_eq!(bps.apply(&source).unwrap(), target);
    }

    #[test]
    fn literals_are_what_the_patch_gives_and_nothing_it_copies() {
        let (_, target, patch) = sample();
        let given = Bps::parse(&patch).unwrap().literals().unwrap();
        assert_eq!((given.len(), given.first()), (1, Some(&(4..6))));
        assert_eq!(&target[4..6], b"XY");
        // Two in a row are one.
        let patch = build(b"0123", b"abcd0123", &[Act::TargetRead(b"ab"), Act::TargetRead(b"cd"), Act::SourceCopy(4, 0)]);
        let given = Bps::parse(&patch).unwrap().literals().unwrap();
        assert_eq!((given.len(), given.first()), (1, Some(&(0..4))));
        // One that goes past the target's end is no patch.
        let patch = build(b"0123", b"ab", &[Act::TargetRead(b"abc")]);
        assert!(Bps::parse(&patch).unwrap().literals().is_err());
    }

    /// `patch` with `known` copied: the new patch read back, which makes the
    /// same target.
    fn short(source: &[u8], patch: &[u8], known: &[(Range<u64>, u64)]) -> (Vec<u8>, Bps) {
        let known: Vec<_> = known.iter().map(|(at, from)| Known { at: at.clone(), from: *from }).collect();
        let was = Bps::parse(patch).unwrap();
        let made = was.copying(source, &known).unwrap();
        let now = Bps::parse(&made).unwrap();
        assert!(now.apply(source).unwrap() == was.apply(source).unwrap());
        assert_eq!((&now.metadata, now.target_crc), (&was.metadata, was.target_crc));
        (made, now)
    }

    /// The one range a patch gives.
    fn only(patch: &Bps) -> Range<u64> {
        let given = patch.literals().unwrap();
        assert_eq!(given.len(), 1, "{given:?}");
        given[0].clone()
    }

    #[test]
    fn a_value_the_source_has_is_copied_and_the_target_is_the_same() {
        // Two values of 12 bytes, the second in the source twice, and both
        // among new bytes in the target.
        let source = b"................corner-00001....corner-00002....corner-00002....";
        let mut target = source.to_vec();
        target.extend(b"abcdcorner-00002efghcorner-00001ijkl");
        let patch = crate::patch::write::bps(source, &target);
        assert_eq!(only(&Bps::parse(&patch).unwrap()), 64..100);
        for twin in [32, 48] {
            let (made, now) = short(source, &patch, &[(84..96, 16), (68..80, twin)]);
            assert!(now.literals().unwrap() == [64..68, 80..84, 96..100], "{twin}");
            assert!(made.len() < patch.len(), "{} and {}", made.len(), patch.len());
        }
        // Said of one twice over, and of one the source does not have there.
        let (_, now) = short(source, &patch, &[(68..80, 32), (68..80, 48), (70..74, 34), (84..96, 17), (84..96, 60), (84..96, 1 << 40)]);
        assert!(now.literals().unwrap() == [64..68, 80..100]);
        let (made, _) = short(source, &patch, &[]);
        assert!(made == patch);
    }

    #[test]
    fn a_value_that_straddles_two_copies_is_copied_where_it_is_given() {
        let source = b"0123456789abcdefghijklmnopqrstuv";
        let target = b"0123ABijklmnopABCDEFuvYZ0123";
        // `ijklmnop` is given in two runs with a copy of its middle between
        // them, and those have a copy before and after them.
        let acts = [
            Act::SourceRead(4),
            Act::TargetRead(b"ABij"),
            Act::SourceCopy(4, 20),
            Act::TargetRead(b"opAB"),
            Act::TargetRead(b"CDEF"),
            Act::SourceCopy(2, 6),
            Act::TargetRead(b"YZ"),
            Act::TargetCopy(4, 0),
        ];
        let patch = build(source, target, &acts);
        let (_, now) = short(source, &patch, &[(6..14, 18)]);
        assert!(now.literals().unwrap() == [4..6, 14..20, 22..24]);
        // Given in part: only the end of it.
        let (_, now) = short(source, &patch, &[(9..14, 21)]);
        assert!(now.literals().unwrap() == [4..8, 14..20, 22..24]);
    }

    #[test]
    fn a_value_at_the_end_of_either_file_is_copied() {
        let source = b"................corner-00009";
        let target = b"corner-00009................and here corner-00009";
        let patch = build(source, target, &[Act::TargetRead(target)]);
        let (_, now) = short(source, &patch, &[(0..12, 16), (37..49, 16)]);
        assert_eq!(only(&now), 12..37);
        // One that would go on past the end is copied as far as there is, and
        // one the source ends in the middle of is not.
        let (_, now) = short(source, &patch, &[(0..12, 27), (37..60, 16)]);
        assert_eq!(only(&now), 0..37);
    }

    #[test]
    fn random_values_are_all_copied() {
        for seed in 0..200 {
            let mut rng = crate::testutil::Rng::new(seed);
            let source = { let n = 600 + rng.below(900) as usize; rng.bytes(n) };
            let mut target = source.clone();
            let mut known = Vec::new();
            for _ in 0..rng.below(40) {
                let n = rng.below(9) as usize;
                target.extend(rng.bytes(n));
                let (n, from) = ([6, 8, 12, 16][rng.below(4) as usize], rng.below(500) as usize);
                known.push((target.len() as u64..(target.len() + n) as u64, from as u64));
                target.extend_from_slice(&source[from..from + n]);
            }
            let patch = crate::patch::write::bps(&source, &target);
            let (_, now) = short(&source, &patch, &known);
            let given = now.literals().unwrap();
            let held = known.iter().filter(|k| given.iter().any(|g| g.start < k.0.end && k.0.start < g.end)).count();
            assert_eq!(held, 0, "seed {seed}");
        }
    }

    #[test]
    fn checks_crcs_sizes_and_truncation() {
        let (source, target, patch) = sample();
        let mut wrong = source.clone();
        wrong[0] ^= 1;
        let e = Bps::parse(&patch).unwrap().apply(&wrong).unwrap_err();
        assert!(e.to_string().contains("source CRC32"), "{e}");
        let e = Bps::parse(&patch).unwrap().apply(&source[1..]).unwrap_err();
        assert!(e.to_string().contains("source size"), "{e}");
        for cut in 1..patch.len() {
            assert!(
                Bps::parse(&patch[..patch.len() - cut]).is_err(),
                "cut {cut}"
            );
        }
        let mut damaged = patch.clone();
        damaged[10] ^= 0x40;
        assert!(
            Bps::parse(&damaged)
                .unwrap_err()
                .to_string()
                .contains("patch CRC32")
        );
        // A patch whose stated target CRC is wrong (re-signed so it parses).
        let mut wrong_target = target.clone();
        wrong_target[0] = b'!';
        let lying = build(&source, &wrong_target, &[Act::SourceRead(4)]);
        let e = Bps::parse(&lying).unwrap().apply(&source).unwrap_err();
        assert!(e.to_string().contains("header says"), "{e}");
        let lying = build(&source, &wrong_target[..4], &[Act::SourceRead(4)]);
        let e = Bps::parse(&lying).unwrap().apply(&source).unwrap_err();
        assert!(e.to_string().contains("target CRC32"), "{e}");
        // Actions that read outside their bounds.
        for acts in [
            vec![Act::SourceCopy(4, 14)],
            vec![Act::TargetCopy(1, 0)],
            vec![Act::SourceCopy(1, -1)],
            vec![Act::SourceRead(17)],
        ] {
            let p = build(&source, &[0; 4], &acts);
            assert!(Bps::parse(&p).unwrap().apply(&source).is_err());
        }
    }
}
