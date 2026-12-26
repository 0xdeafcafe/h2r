//! The rows along the picture's foot, one stack with no overlap
//! (docs/apps/studio/frame.md, "One World"): the time-of-day bar lowest
//! while a lighting tool shows it, the status line (what is selected or
//! edited, and its Done) above it, the gaps banner above that. A row is one
//! chip high; `row` 0 is the lowest above the bar.

/// A chip's height around a line of `line` points of text, and the gap
/// between rows.
pub(crate) fn pitch(line: f32) -> f32 {
    line + 6.0 + 4.0
}

/// The top of the text on `row` of a picture at `origin` and `size`, over
/// the time-of-day `bar` when it shows (`daylight::shown`).
pub(crate) fn text_y(origin: [f32; 2], size: [f32; 2], bar: bool, row: usize, line: f32) -> f32 {
    let foot = origin[1] + size[1] - super::daylight::foot_clearance(bar);
    foot - pitch(line) * (row as f32 + 1.0) + 3.0 + 4.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each row clears the one below, and the lowest clears the time bar.
    /// Without the bar the rows stand at the picture's foot.
    #[test]
    fn rows_stack_without_touching() {
        let (o, s) = ([0.0, 0.0], [800.0, 500.0]);
        let h = 14.0;
        for bar in [true, false] {
            let bar_top = s[1] - super::super::daylight::foot_clearance(bar) + 4.0;
            let (a, b) = (text_y(o, s, bar, 0, h), text_y(o, s, bar, 1, h));
            assert!(a + h + 3.0 <= bar_top, "{a} {bar_top}");
            assert!(b + h + 3.0 < a - 3.0, "{b} {a}");
        }
        assert!(text_y(o, s, false, 0, h) > text_y(o, s, true, 0, h));
    }
}
