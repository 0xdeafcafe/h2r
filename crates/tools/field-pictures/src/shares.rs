//! The weights of a list's entries as parts of the whole.

/// The part of the whole each weight is, 0 to 1. A weight under nought or
/// not a number has none; none at all when nothing has a weight.
pub fn parts(weights: &[f32]) -> Vec<f32> {
    let weight = |w: f32| if w.is_finite() && w > 0.0 { w } else { 0.0 };
    let whole: f32 = weights.iter().map(|w| weight(*w)).sum();
    if whole <= 0.0 {
        return vec![0.0; weights.len()];
    }
    weights.iter().map(|w| weight(*w) / whole).collect()
}

/// The parts as whole percents that add up to 100: the largest remainders
/// are rounded up.
pub fn percents(weights: &[f32]) -> Vec<u32> {
    let exact: Vec<f32> = parts(weights).iter().map(|p| p * 100.0).collect();
    let mut out: Vec<u32> = exact.iter().map(|p| p.floor() as u32).collect();
    let given: u32 = out.iter().sum();
    if given == 0 && exact.iter().all(|p| *p == 0.0) {
        return out;
    }
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by(|a, b| (exact[*b] - exact[*b].floor()).total_cmp(&(exact[*a] - exact[*a].floor())));
    for i in order.into_iter().take(100u32.saturating_sub(given) as usize) {
        out[i] += 1;
    }
    out
}

/// The weights with the line after entry `line` dragged to `along` the
/// strip: the two entries beside it share what they had, no other changes.
pub fn moved(weights: &[f32], line: usize, along: f32) -> Option<(f32, f32)> {
    let (a, b) = (*weights.get(line)?, *weights.get(line + 1)?);
    let whole: f32 = weights.iter().sum();
    if !(whole.is_finite() && whole > 0.0) || a < 0.0 || b < 0.0 {
        return None;
    }
    let before: f32 = weights[..line].iter().sum();
    let both = a + b;
    let step = crate::bars::step(whole);
    let first = (((along * whole - before) / step).round() * step).clamp(0.0, both);
    Some((first, both - first))
}

/// The row's words after its own weight: `3, 2 of 10`.
pub fn others(weights: &[f32], own: usize) -> String {
    let word = |w: f32| if w == w.round() { format!("{w:.0}") } else { format!("{w:.2}") };
    let rest: Vec<String> = weights.iter().enumerate().filter(|(i, _)| *i != own).map(|(_, w)| word(*w)).collect();
    let whole = word(weights.iter().sum());
    match rest.len() {
        0 => format!("of {whole}"),
        1..=3 => format!("{} of {whole}", rest.join(", ")),
        n => format!("and {n} more, of {whole}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_percents_add_up() {
        assert_eq!(percents(&[5.0, 3.0, 2.0]), [50, 30, 20]);
        assert_eq!(percents(&[1.0, 1.0, 1.0]).iter().sum::<u32>(), 100);
        assert_eq!(percents(&[0.0, 0.0]), [0, 0]);
        assert_eq!(percents(&[f32::NAN, -1.0, 4.0]), [0, 0, 100]);
        assert!(percents(&[]).is_empty());
    }

    #[test]
    fn a_line_moves_only_its_two_neighbours() {
        let (a, b) = moved(&[5.0, 3.0, 2.0], 0, 0.6).unwrap();
        assert!((a - 6.0).abs() < 1e-4 && (b - 2.0).abs() < 1e-4);
        // It stops at the next line.
        assert_eq!(moved(&[5.0, 3.0, 2.0], 0, 1.0), Some((8.0, 0.0)));
        assert_eq!(moved(&[5.0, 3.0, 2.0], 2, 0.5), None);
        assert_eq!(moved(&[0.0, 0.0], 0, 0.5), None);
    }

    #[test]
    fn the_row_says_the_other_weights() {
        assert_eq!(others(&[5.0, 3.0, 2.0], 0), "3, 2 of 10");
        assert_eq!(others(&[1.5], 0), "of 1.50");
        assert_eq!(others(&[1.0; 6], 2), "and 5 more, of 6");
    }
}
