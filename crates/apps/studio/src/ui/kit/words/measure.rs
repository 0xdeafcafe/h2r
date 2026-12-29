//! Measure, trim and wrap the kit's words in the current font.

use dear_imgui_rs::{Ui, sys};

use crate::theme::ELLIPSIS;

/// Where text of the current font sits vertically in a box `y`..`y + h`.
pub(crate) fn text_top(ui: &Ui, y: f32, h: f32) -> f32 {
    // The glyph pass rounds the baseline in device pixels.
    y + (h - ui.text_line_height()) * 0.5
}

/// How wide `text` is on one line of the current font, to the fraction of a
/// point. `Ui::calc_text_size` goes up to the next whole point, which is too
/// much for words that are set one by one: each would add up to one more.
pub(crate) fn wide(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let ends = text.as_bytes().as_ptr_range();
    // SAFETY: the font of the window's own context, on its thread, and the
    // two ends of a text that outlives the call.
    ui.with_bound_context(|| unsafe {
        sys::ImFont_CalcTextSizeA(sys::igGetFont(), sys::igGetFontSize(), f32::MAX, 0.0, ends.start.cast(), ends.end.cast(), std::ptr::null_mut()).x
    })
}

/// `text` cut to fit `max` points of the current font, ending in
/// [`ELLIPSIS`] when it had to be cut. Whole when it already fits.
pub(crate) fn fit(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = chars[..mid].iter().collect::<String>() + ELLIPSIS;
        if ui.calc_text_size(&cut)[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_owned() + ELLIPSIS
}

/// A name cut to fit `max` points: `Boulder (granite, giant)` keeps the last
/// of what it says in brackets, by which it differs from the one beside it.
pub(crate) fn fit_name(ui: &Ui, name: &str, max: f32) -> String {
    if ui.calc_text_size(name)[0] <= max {
        return name.to_owned();
    }
    last_told(name).filter(|short| ui.calc_text_size(short)[0] <= max).unwrap_or_else(|| fit(ui, name, max))
}

/// `Boulder (…giant)` for `Boulder (granite, giant)`.
fn last_told(name: &str) -> Option<String> {
    let (what, told) = name.strip_suffix(')')?.split_once(" (")?;
    let (_, last) = told.rsplit_once(", ")?;
    Some(format!("{what} ({ELLIPSIS}{last})"))
}

/// `text` cut in the middle to fit `max` points of the current font, so
/// both ends of a path stay (`objects\wea…\battle_rifle`). Whole when it
/// fits.
pub(crate) fn fit_middle(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| -> String {
        let tail = keep / 2;
        let head = keep - tail;
        let mut out: String = chars[..head].iter().collect();
        out.push_str(ELLIPSIS);
        out.extend(&chars[chars.len() - tail..]);
        out
    };
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if ui.calc_text_size(cut(mid))[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// A key or id (`ge_territories_territory_3`, `ui.menu.back`) cut to fit
/// `max` points: its last component after `_`, `.`, `/` or `:` stays whole
/// and the cut falls before it, so keys that differ only at their end
/// still differ when cut. [`fit_middle`] when even the last component and
/// an ellipsis do not fit.
pub(crate) fn fit_key(ui: &Ui, text: &str, max: f32) -> String {
    if ui.calc_text_size(text)[0] <= max {
        return text.to_owned();
    }
    let Some(tail_at) = key_tail(text) else {
        return fit_middle(ui, text, max);
    };
    let (head, tail) = text.split_at(tail_at);
    let tail_w = ui.calc_text_size(format!("{ELLIPSIS}{tail}"))[0];
    if tail_w > max {
        return fit_middle(ui, text, max);
    }
    let head: Vec<char> = head.chars().collect();
    let (mut lo, mut hi) = (0, head.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = head[..mid].iter().collect::<String>() + ELLIPSIS + tail;
        if ui.calc_text_size(&cut)[0] <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    head[..lo].iter().collect::<String>() + ELLIPSIS + tail
}

/// Where a key's last component starts, separator included: `None` for a
/// key with no separator past its first character.
fn key_tail(text: &str) -> Option<usize> {
    text.rfind(['_', '.', '/', ':']).filter(|&i| i > 0)
}

/// `text` broken into lines no wider than `width` in the current font, at
/// spaces and at its own line breaks. A word wider than the line is cut.
pub(crate) fn wrap_lines(ui: &Ui, text: &str, width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if line.is_empty() || ui.calc_text_size(&candidate)[0] <= width {
                line = candidate;
            } else {
                out.push(std::mem::take(&mut line));
                line = word.to_owned();
            }
        }
        out.push(if ui.calc_text_size(&line)[0] > width { fit(ui, &line, width) } else { line });
    }
    out
}

/// `n` with its thousands grouped by commas (`25,009`) starting at four digits.
pub(crate) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    if n < 1000 {
        return digits;
    }
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{key_tail, last_told, thousands};

    #[test]
    fn a_name_keeps_the_last_of_what_tells_it_apart() {
        assert_eq!(last_told("Boulder (granite, giant)").as_deref(), Some("Boulder (…giant)"));
        assert_eq!(last_told("Rock (snow, tall, 2)").as_deref(), Some("Rock (…2)"));
        assert_eq!(last_told("Boulder (narrow)"), None, "there is nothing to leave out");
        assert_eq!(last_told("Banshee"), None);
    }

    #[test]
    fn four_digits_have_a_separator() {
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(4032), "4,032");
        assert_eq!(thousands(1000000), "1,000,000");
    }

    #[test]
    fn a_key_is_cut_before_its_last_component() {
        assert_eq!(key_tail("ge_territories_territory_3"), Some(24));
        assert_eq!(&"ge_territories_territory_3"[24..], "_3");
        assert_eq!(key_tail("ui.menu.back").map(|i| &"ui.menu.back"[i..]), Some(".back"));
        assert_eq!(key_tail("name"), None);
        assert_eq!(key_tail("_lead"), None);
    }
}
