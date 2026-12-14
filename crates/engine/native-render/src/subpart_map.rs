//! A part's source index spans in its native index buffer
//! (docs/engine/native-render/lighting/native-lights.md, "Visible subparts"). The emitter
//! `0x0004daa0` draws a record's visible subparts as spans of the part's
//! source indices: each its own strip in strip topology, consecutive ones
//! as one list otherwise (`scene_extract::layout::world_ranges::emissions`).
//! The native buffers hold the part's triangles in source order with the
//! degenerate ones dropped (`tags::geometry::strip_triangles`,
//! `list_triangles`) and, for the world, those naming a vertex past the
//! section's (`world::part_indices`). A [`TriangleMap`] counts the kept
//! triangles before each source position, so a span's triangles are one
//! native range.
//!
//! - **List.** Position `k` is the triangle of source indices `3k..3k+3`.
//!   A span must start and end on a triangle.
//! - **Strip.** Position `k` is the window `k..k+3`, wound by `k`'s
//!   parity. A sub-strip from `s` winds its windows by their parity from
//!   `s`, so a span starting at an odd position draws every triangle the
//!   other way round: its range is the same native triangles, drawn with
//!   the winding reversed ([`TriangleMap::wound`]).

use std::ops::Range;

/// Kept triangles before each source position of one part.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TriangleMap {
    strip: bool,
    /// The triangle positions (windows of a strip, chunks of a list) the
    /// buffer does not keep, ascending: usually none, so a part costs no
    /// table. Triangles kept before position `k` are `k` less the dropped
    /// ones before it ([`Self::kept_before`]).
    dropped: Vec<u32>,
    /// The triangle positions.
    positions: u32,
    /// Source indices of the part.
    len: u32,
}

impl TriangleMap {
    /// The map of the part's source indices `raw` read as a strip or a
    /// list. With `vertices`, a triangle naming a vertex at or past it is
    /// dropped too, as the world's buffer drops it.
    pub fn new<I: Copy + Into<u32>>(raw: &[I], strip: bool, vertices: Option<usize>) -> Self {
        let kept_triangle = |t: &[I]| {
            let [a, b, c]: [u32; 3] = [t[0].into(), t[1].into(), t[2].into()];
            a != b && b != c && a != c && vertices.is_none_or(|n| [a, b, c].iter().all(|&i| (i as usize) < n))
        };
        let mut dropped = Vec::new();
        let mut positions = 0u32;
        let mut push = |keep: bool| {
            if !keep {
                dropped.push(positions);
            }
            positions += 1;
        };
        if strip {
            raw.windows(3).for_each(|w| push(kept_triangle(w)));
        } else {
            raw.chunks_exact(3).for_each(|t| push(kept_triangle(t)));
        }
        Self { strip, dropped, positions, len: raw.len() as u32 }
    }

    /// Triangles kept before position `k` (`k` up to the positions).
    fn kept_before(&self, k: u32) -> Option<u32> {
        (k <= self.positions).then(|| k - self.dropped.partition_point(|&d| d < k) as u32)
    }

    /// Triangles the native buffer holds for the part.
    pub fn triangles(&self) -> u32 {
        self.kept_before(self.positions).unwrap_or(0)
    }

    /// Whether the map describes a native range of `native` indices.
    pub fn fits(&self, native: &Range<u32>) -> bool {
        native.end.checked_sub(native.start) == Some(3 * self.triangles())
    }

    /// The native indices, from the part's native start, that draw the
    /// source span `span` (from the part's first index). `None` for a
    /// span past the part, a list span off a triangle, or a strip span
    /// starting at an odd position, whose triangles wind the other way
    /// ([`Self::wound`]). A strip span under three indices draws nothing.
    pub fn span(&self, span: Range<u32>) -> Option<Range<u32>> {
        if self.strip && span.start % 2 != 0 {
            return None;
        }
        self.wound(span).map(|(range, _)| range)
    }

    /// [`Self::span`] with a strip span at an odd start as well: its
    /// range, and whether its triangles wind the other way round than
    /// the native buffer holds them (a sub-strip from an odd position
    /// winds each window by its parity from there).
    pub fn wound(&self, span: Range<u32>) -> Option<(Range<u32>, bool)> {
        if span.start > span.end || span.end > self.len {
            return None;
        }
        let at = |k: u32| self.kept_before(k).map(|n| 3 * n);
        if self.strip {
            let reversed = span.start % 2 != 0;
            if span.end - span.start < 3 {
                let k = at(span.start.min(self.positions))?;
                return Some((k..k, reversed));
            }
            Some((at(span.start)?..at(span.end - 2)?, reversed))
        } else {
            if span.start % 3 != 0 || span.end % 3 != 0 {
                return None;
            }
            Some((at(span.start / 3)?..at(span.end / 3)?, false))
        }
    }

    /// The native ranges, offset by `native_start`, of the absolute source
    /// spans `spans` of a part whose first index is `first`; empty ranges
    /// left out. `None` when one has no range.
    pub fn ranges(&self, first: u32, native_start: u32, spans: &[Range<u32>]) -> Option<Vec<Range<u32>>> {
        let wound = self.wound_ranges(first, native_start, spans)?;
        if wound.iter().any(|&(_, reversed)| reversed) {
            return None;
        }
        Some(wound.into_iter().map(|(r, _)| r).collect())
    }

    /// [`Self::ranges`] with the strip spans at an odd start as well,
    /// each with whether it winds the other way ([`Self::wound`]).
    pub fn wound_ranges(
        &self,
        first: u32,
        native_start: u32,
        spans: &[Range<u32>],
    ) -> Option<Vec<(Range<u32>, bool)>> {
        let mut out = Vec::with_capacity(spans.len());
        for s in spans {
            let rel = s.start.checked_sub(first)?..s.end.checked_sub(first)?;
            let (r, reversed) = self.wound(rel)?;
            if r.is_empty() {
                continue;
            }
            out.push((native_start + r.start..native_start + r.end, reversed));
        }
        Some(out)
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_drops_nothing_holds_no_table() {
        let raw: Vec<u16> = (0..300).map(|i| (i % 7) as u16).collect();
        let clean = TriangleMap::new(&[0u16, 1, 2, 3, 4, 5], false, None);
        assert_eq!((clean.dropped.capacity(), clean.triangles()), (0, 2));
        // A degenerate triangle is the one entry, and the counts after it
        // are one less.
        let degenerate = TriangleMap::new(&[0u16, 1, 2, 3, 3, 5, 6, 7, 8], false, None);
        assert_eq!(degenerate.dropped, vec![1]);
        assert_eq!(degenerate.triangles(), 2);
        assert_eq!(degenerate.span(0..3), Some(0..3));
        assert_eq!(degenerate.span(3..6), Some(3..3));
        assert_eq!(degenerate.span(6..9), Some(3..6));
        assert!(TriangleMap::new(&raw, true, None).dropped.len() <= raw.len());
    }

    /// The native triangles of `raw` as the loaders make them.
    fn native(raw: &[u16], strip: bool) -> Vec<[u16; 3]> {
        if strip { tags::geometry::strip_triangles(raw) } else { tags::geometry::list_triangles(raw) }
    }

    /// A span's triangles drawn as their own strip or list.
    fn drawn(raw: &[u16], span: Range<u32>, strip: bool) -> Vec<[u16; 3]> {
        native(&raw[span.start as usize..span.end as usize], strip)
    }

    fn flat(t: &[[u16; 3]]) -> Vec<u16> {
        t.iter().flatten().copied().collect()
    }

    #[test]
    fn a_strip_with_degenerates_maps_each_even_sub_strip_to_its_own_native_triangles() {
        // Two stitched sub-strips: 0..6 and 6..12, the stitch's windows
        // degenerate (5, 5) and a degenerate inside the second.
        let raw = [0, 1, 2, 3, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10];
        let map = TriangleMap::new(&raw, true, None);
        let all = flat(&native(&raw, true));
        assert!(map.fits(&(0..all.len() as u32)));
        for span in [0..6, 6..12, 0..14, 8..14, 2..5] {
            let r = map.span(span.clone()).unwrap_or_else(|| panic!("{span:?}"));
            assert_eq!(
                all[r.start as usize..r.end as usize],
                flat(&drawn(&raw, span.clone(), true)),
                "{span:?}: the sub-strip's own triangles, wound the same"
            );
        }
        assert_eq!(map.span(1..6), None, "an odd start winds the other way");
        let (range, reversed) = map.wound(1..6).unwrap();
        assert!(reversed && !map.wound(0..6).unwrap().1, "only the odd start is reversed");
        assert_eq!(
            all[range.start as usize..range.end as usize],
            flat(&native(&raw[0..6], true))[3..],
            "the same native triangles as the windows 1 to 3"
        );
        assert!(map.span(4..6).unwrap().is_empty(), "under three indices: nothing");
        assert_eq!(map.span(0..15), None, "past the part");
    }

    #[test]
    fn a_list_with_degenerates_and_far_vertices_maps_whole_triangles_only() {
        let raw = [0, 1, 2, 3, 3, 4, 5, 6, 7, 8, 9, 20, 10, 11, 12];
        // The world also drops triangle 3, naming vertex 20 of 13.
        let map = TriangleMap::new(&raw, false, Some(13));
        let kept: Vec<[u16; 3]> = native(&raw, false).into_iter().filter(|t| t.iter().all(|&i| i < 13)).collect();
        let all = flat(&kept);
        assert!(map.fits(&(0..all.len() as u32)));
        assert_eq!(map.triangles(), 3);
        for (span, want) in [(0..6, vec![0, 1, 2]), (3..9, vec![5, 6, 7]), (9..15, vec![10, 11, 12]), (3..6, vec![])] {
            let r = map.span(span.clone()).unwrap();
            assert_eq!(all[r.start as usize..r.end as usize], want, "{span:?}");
        }
        assert_eq!(map.span(1..6), None, "off a triangle");
        assert_eq!(
            map.ranges(100, 40, &[100..106, 103..106, 109..115]),
            Some(vec![40..43, 46..49]),
            "absolute spans, the empty one left out"
        );
        assert_eq!(map.ranges(100, 40, &[99..106]), None, "before the part");
        assert!(!TriangleMap::new(&raw, false, None).fits(&(0..all.len() as u32)), "a map that is not the buffer's");
    }
}
