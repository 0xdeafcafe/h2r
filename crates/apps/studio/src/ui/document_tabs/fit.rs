//! What the document strip shows at its width: the workspace switch's
//! words, the map's name beside it, and which documents keep a tab
//! (docs/apps/studio/studio-redesign.md, "The document strip").
//!
//! The front document keeps its tab before anything else. The map's name
//! goes first, then the words of the switches not in front one at a time
//! from the right end, then the word of the one in front; only then is the
//! front tab's name cut. The switches on the left keep their places as
//! one more document opens.
use std::ops::Range;

/// The narrowest the front tab's name is cut to.
pub(super) const MIN_FRONT: f32 = 56.0;

/// Which workspace switches carry their word beside their glyph: the
/// first `upto`, and the one in front while `current`. The rest are
/// glyphs, each named by its tooltip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Words {
    pub upto: usize,
    pub current: bool,
}

impl Words {
    /// Glyphs only.
    pub(super) const NONE: Words = Words { upto: 0, current: false };
    /// The switch in front only.
    pub(super) const CURRENT: Words = Words { upto: 0, current: true };

    /// Every one of `n` switches: `Home  World  Scripts  Cinematics`.
    pub(super) fn all(n: usize) -> Words {
        Words { upto: n, current: true }
    }

    pub(super) fn shows(self, i: usize, current: Option<usize>) -> bool {
        i < self.upto || (self.current && current == Some(i))
    }
}

/// The widths the strip has to place, in points.
pub(super) struct Need<'a> {
    /// Each switch with its word.
    pub full: &'a [f32],
    /// Each switch as a glyph alone.
    pub icon: &'a [f32],
    /// The switch in front, if one is.
    pub current: Option<usize>,
    /// The gap between two switches.
    pub gap: f32,
    /// The map's name beside the switch, its gap included; 0 with none.
    pub note: f32,
    /// Every document tab, spacing included.
    pub all: f32,
    /// The front document's tab, when a document (not a switch) is in front.
    pub front: Option<f32>,
    /// The `+n` menu that lists the documents without a tab.
    pub more: f32,
    /// The strip's room for the switch, the name and the tabs.
    pub room: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plan {
    pub words: Words,
    /// Whether the map's name shows beside the switch.
    pub note: bool,
    /// The switch's width as planned.
    pub switches: f32,
    /// The gap between two switches: [`Need::gap`], or less when even the
    /// glyphs alone would pass the strip's right edge.
    pub gap: f32,
    /// The front tab's widest, when its name must be cut to stay on the strip.
    pub front_max: Option<f32>,
}

/// The switch's width with `words`.
pub(super) fn switches_width(need: &Need, words: Words) -> f32 {
    let parts = need.full.iter().zip(need.icon).enumerate();
    let sum: f32 = parts.map(|(i, (full, icon))| if words.shows(i, need.current) { *full } else { *icon }).sum();
    sum + need.gap * need.full.len().saturating_sub(1) as f32
}

/// The most the strip shows while the front tab stays on it whole.
pub(super) fn plan(need: &Need) -> Plan {
    let n = need.full.len();
    let full = switches_width(need, Words::all(n));
    if need.note > 0.0 && full + need.note + need.all <= need.room {
        return Plan { words: Words::all(n), note: true, switches: full, gap: need.gap, front_max: None };
    }
    let front = need.front.map_or(0.0, |w| w + need.more);
    // One word at a time from the right end, so a document that needs a
    // little room takes a little (blind-5 design #5: all ten went at once,
    // 381 pt), then the word of the switch in front.
    let steps = (0..=n).rev().map(|upto| Words { upto, current: true }).chain([Words::NONE]);
    for words in steps {
        let switches = switches_width(need, words);
        let left = need.room - switches;
        if need.all <= left || front <= left {
            return Plan { words, note: false, switches, gap: need.gap, front_max: None };
        }
    }
    let icons: f32 = need.icon.iter().sum();
    let gaps = n.saturating_sub(1) as f32;
    // Every link page open at once: the glyphs alone can pass the strip's
    // edge. Pack them closer rather than clip the last destinations.
    let gap = if icons + need.gap * gaps > need.room && gaps > 0.0 {
        ((need.room - icons) / gaps).clamp(0.0, need.gap)
    } else {
        need.gap
    };
    let switches = icons + gap * gaps;
    let front_max = need.front.map(|_| (need.room - switches - need.more).max(MIN_FRONT));
    Plan { words: Words::NONE, note: false, switches, gap, front_max }
}

/// Keep the front tab on the strip when there is room for it. The list
/// menu covers all documents, including a tab too wide for the strip.
pub(super) fn visible(widths: &[f32], front: usize, room: f32) -> Range<usize> {
    let mut start = front;
    let mut end = front;
    let mut used = widths[front];
    if used <= room {
        end += 1;
        while start > 0 && used + widths[start - 1] <= room {
            start -= 1;
            used += widths[start];
        }
        while end < widths.len() && used + widths[end] <= room {
            used += widths[end];
            end += 1;
        }
    }
    start..end
}

/// The map stays visible as World, including when the range starts after it.
pub(super) fn hidden_tabs(count: usize, map_at: Option<usize>, shown: &Range<usize>) -> usize {
    count - shown.len() - usize::from(map_at.is_some_and(|i| !shown.contains(&i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: [f32; 4] = [70.0, 60.0, 75.0, 95.0];
    const ICON: [f32; 4] = [28.0; 4];

    fn need(room: f32, front: Option<f32>, all: f32) -> Need<'static> {
        Need { full: &FULL, icon: &ICON, current: Some(0), gap: 2.0, note: 110.0, all, front, more: 40.0, room }
    }

    #[test]
    fn the_switch_reads_in_full_with_the_map_name_when_everything_fits() {
        let p = plan(&need(1200.0, Some(150.0), 600.0));
        assert_eq!(p, Plan { words: Words::all(4), note: true, switches: 306.0, gap: 2.0, front_max: None });
    }

    #[test]
    fn many_glyphs_pack_closer_before_leaving_the_strip() {
        // Every link page open at 900 pt: 26 glyphs of 31 pt with a 4 pt gap
        // take 906 pt, past the 859 pt left after the strip's padding.
        let full = [60.0; 26];
        let icon = [31.0; 26];
        let n = Need { full: &full, icon: &icon, current: Some(25), gap: 4.0, note: 0.0, all: 0.0, front: None, more: 0.0, room: 859.0 };
        let p = plan(&n);
        assert_eq!(p.words, Words::NONE);
        assert!(p.switches <= 859.0);
        assert!(p.gap > 2.0 && p.gap < 4.0);
        // With room for the full 4 pt gap, the gap is kept.
        let wide = Need { room: 920.0, ..n };
        assert_eq!(plan(&wide).gap, 4.0);
    }

    #[test]
    fn the_map_name_goes_before_the_switch_words() {
        let p = plan(&need(800.0, Some(150.0), 600.0));
        assert_eq!((p.words, p.note), (Words::all(4), false));
    }

    #[test]
    fn neighbours_overflow_before_the_switch_loses_its_words() {
        // 306 of switch, 150 + 40 for the front tab and +n: the words stay.
        let p = plan(&need(500.0, Some(150.0), 900.0));
        assert_eq!((p.words, p.note, p.front_max), (Words::all(4), false, None));
    }

    #[test]
    fn the_front_tab_takes_the_inactive_words_then_the_current_one() {
        // World's word alone (it is in front): 70 + 3 * 28 + 6 = 160.
        let p = plan(&need(360.0, Some(150.0), 900.0));
        assert_eq!((p.words, p.switches), (Words { upto: 1, current: true }, 160.0));
        // Glyphs only: 4 * 28 + 6 = 118.
        let p = plan(&need(310.0, Some(150.0), 900.0));
        assert_eq!((p.words, p.switches, p.front_max), (Words::NONE, 118.0, None));
    }

    #[test]
    fn the_front_name_is_cut_only_when_glyphs_are_not_enough() {
        let p = plan(&need(250.0, Some(150.0), 900.0));
        assert_eq!(p.words, Words::NONE);
        assert_eq!(p.front_max, Some(250.0 - 118.0 - 40.0));
        let p = plan(&need(150.0, Some(150.0), 900.0));
        assert_eq!(p.front_max, Some(MIN_FRONT));
    }

    #[test]
    fn with_a_switch_in_front_only_the_switch_must_fit() {
        let p = plan(&need(320.0, None, 900.0));
        assert_eq!(p.words, Words::all(4));
        // 70 + 60 + 2 * 28 + 6 = 192: the two words on the right go.
        let p = plan(&need(200.0, None, 900.0));
        assert_eq!(p.words, Words { upto: 2, current: true });
    }

    #[test]
    fn with_no_switch_in_front_current_is_glyphs_only() {
        let mut n = need(250.0, Some(100.0), 900.0);
        n.current = None;
        assert_eq!(switches_width(&n, Words::CURRENT), switches_width(&n, Words::NONE));
    }

    /// Blind-5 design #5: a document in front that needs a little room
    /// takes the words on the right end only; World and Tags keep theirs
    /// and their places.
    #[test]
    fn one_more_document_takes_words_from_the_right_end_only() {
        let mut n = need(400.0, Some(150.0), 900.0);
        n.current = None;
        let p = plan(&n);
        assert_eq!((p.words, p.switches), (Words { upto: 2, current: true }, 192.0));
        assert!(p.words.shows(0, None) && p.words.shows(1, None) && !p.words.shows(2, None));
    }

    #[test]
    fn the_world_switch_does_not_count_as_a_hidden_document() {
        assert_eq!(hidden_tabs(5, Some(0), &(3..5)), 2);
        assert_eq!(hidden_tabs(5, Some(0), &(0..3)), 2);
        assert_eq!(hidden_tabs(5, None, &(3..5)), 3);
    }

    #[test]
    fn overflow_keeps_the_front_tab_and_neighbours_in_order() {
        assert_eq!(visible(&[58.0; 5], 3, 125.0), 2..4);
        assert_eq!(visible(&[58.0; 5], 0, 125.0), 0..2);
        assert!(visible(&[58.0; 5], 0, 25.0).is_empty());
    }
}
