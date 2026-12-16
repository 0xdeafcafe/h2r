//! The window lens on the projection words the view end builds
//! (docs/engine/native-render/post/high-resolution.md, "Widescreen
//! projection"; docs/engine/native-render/post/high-resolution-widescreen.md,
//! "The lens fit").
//!
//! `0x0002fd90` and its Rust port
//! (`one_frame::game::projection::finish`) take the sixteen words the
//! projection builder leaves (`engine::view_projection`) and copy eight of
//! them on: the two biases `ox, oy`, the two scales `sx, sy` and the four
//! tangent bounds. The lens fit rewrites those eight in place, and the rest
//! of the view end (the camera matrix, the CPU pixel scale, the frustum)
//! follows from them:
//!
//! | Words | Take | Feed |
//! |---|---|---|
//! | `ox, sx` | the window's horizontal term | the camera matrix's X row and the CPU pixel scale |
//! | `oy, sy` | the window's vertical term (a window narrower than the retail lens) | the camera matrix's Y row and the CPU pixel scale |
//! | the four bounds | the gather frustum about their own centre | the root portal bounds, the portal walk and the object planes |
//!
//! [`fit_words`] is the one rewrite. The guest's own `0x0002fd90` (through
//! a hook on its stack) and the Rust port (on the builder's words) both call
//! it, so a view is fitted the same way whichever of the two projects it.
//! The session's policy, which views to fit and through which lens, is
//! [`LensFit`]; `render_aspect` installs it (`game-core`).

use std::sync::{Arc, OnceLock, RwLock};

use canvas_fit::{horizontal_term, vertical_term};
use guest_layout::memory::GuestMemory;

/// The factor on the guest's tangent bounds for a window at `factor` and
/// the gather lens at `gather`: the gather lens, the window's own when it
/// is the wider, and never narrower than the guest's lens. A window within
/// rounding of the gather lens takes the gather lens exactly.
pub fn frustum_factor(factor: f32, gather: f32) -> f32 {
    let frustum = if factor < gather * (1.0 - 1e-4) { factor } else { gather };
    frustum.min(1.0)
}

/// [`LensFit::decide`]'s answer for one camera the view end is about to
/// project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    /// Fit the terms: the window's `factor` and the gather `frustum`
    /// ([`frustum_factor`]).
    Fit { factor: f32, frustum: f32 },
    /// A game with a machine on another console keeps the retail terms:
    /// its peers there simulate the same world through their own retail
    /// cameras.
    Networked,
    /// The window is the retail lens's own shape, or the terms are unusable.
    Unchanged,
}

/// Rewrites the eight words the view end copies on, in place: `ox, oy,
/// sx, sy`, then the bounds `left, right, top, bottom`, each as the float's
/// bits. The biases and scales take the window's term on their axis; the
/// bounds keep their centre and take `frustum`'s half span. All eight are
/// the builder wrote them, or all eight are the fitted ones: `false` when
/// a fitted term is not finite, a scale is not positive or a bound pair is
/// empty, and then `words` is left as it was.
pub fn fit_words(words: &mut [u32; 8], factor: f32, frustum: f32) -> bool {
    let of = |i: usize| f32::from_bits(words[i]);
    let usable = |terms: &[f32; 4]| {
        terms.iter().all(|v| v.is_finite()) && terms[1] > 0.0 && terms[2] < terms[3]
    };
    let horizontal = horizontal_term(factor);
    let (left, right) = (of(4), of(5));
    let centre = (left + right) * 0.5;
    let half = (right - left) * 0.5 / frustum;
    let terms = [of(0) * horizontal, of(2) * horizontal, centre - half, centre + half];
    if !usable(&terms) {
        return false;
    }
    let mut fitted = *words;
    for (i, value) in [0, 2, 4, 5].into_iter().zip(terms) {
        fitted[i] = value.to_bits();
    }
    // A window narrower than the retail lens grows the vertical lens: the
    // Y bias and scale take the vertical term, and the vertical bounds
    // their half span; the horizontal ones stay as fitted above.
    let vertical = vertical_term(factor);
    if vertical < 1.0 {
        let (top, bottom) = (of(6), of(7));
        let centre = (top + bottom) * 0.5;
        let half = (bottom - top) * 0.5 / vertical;
        let terms = [of(1) * vertical, of(3) * vertical, centre - half, centre + half];
        if !usable(&terms) {
            return false;
        }
        for (i, value) in [1, 3, 6, 7].into_iter().zip(terms) {
            fitted[i] = value.to_bits();
        }
    }
    *words = fitted;
    true
}

/// A session's lens fit for the cameras the Rust view end projects. The
/// policy is the session's (`game-core`'s `render_aspect`): which lens a
/// view takes and when it keeps the retail terms. The view end asks it
/// for each camera of a game view it projects ([`decide`]) and tells it
/// when the terms took the lens ([`applied`]), so what follows the
/// projection (the visibility's gather lens, the stages' own lens, the
/// screen-space offsets) is told once, by the same code that tells it
/// for the guest's `0x0002fd90`.
pub trait LensFit: Send + Sync {
    /// What to do with the camera the view end projects now.
    /// `mem` is the memory the view end reads: the players' globals are the
    /// simulation's (`sim_view`).
    fn decide(&self, mem: &dyn GuestMemory) -> Decision;
    /// The camera's terms took the window's `factor`, with the gather
    /// `frustum` on their bounds.
    fn applied(&self, factor: f32, frustum: f32);
}

static FIT: OnceLock<RwLock<Option<Arc<dyn LensFit>>>> = OnceLock::new();

/// Installs the session's lens fit, or takes it away (`None`). A process
/// holds one game; a build installs it once, before the first view.
pub fn set_fit(fit: Option<Arc<dyn LensFit>>) {
    *FIT.get_or_init(|| RwLock::new(None)).write().unwrap_or_else(|e| e.into_inner()) = fit;
}

// Only `one_frame` (behind the native-render feature) and the tests call it.
#[cfg_attr(not(feature = "native-render"), allow(dead_code))]
pub(crate) fn with_fit<R>(f: impl FnOnce(Option<&Arc<dyn LensFit>>) -> R) -> R {
    let lock = FIT.get_or_init(|| RwLock::new(None));
    let fit = lock.read().unwrap_or_else(|e| e.into_inner());
    f(fit.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(values: [f32; 8]) -> [u32; 8] {
        values.map(f32::to_bits)
    }
    fn floats(words: &[u32; 8]) -> [f32; 8] {
        words.map(f32::from_bits)
    }
    fn close(a: f32, b: f32) {
        assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{a} vs {b}");
    }

    /// A centred retail lens as the builder leaves it: `sx = 0.75`,
    /// `sy = 1`, and the bounds `±1/s` on each axis.
    fn centred() -> [u32; 8] {
        bits([0.0, 0.0, 0.75, 1.0, -4.0 / 3.0, 4.0 / 3.0, -1.0, 1.0])
    }

    #[test]
    fn a_wide_window_widens_the_horizontal_terms_and_leaves_the_vertical_ones() {
        // 16:9 through the retail lens: the horizontal terms take 0.75, so
        // the horizontal lens grows by 1/0.75 at the same vertical one.
        let mut words = centred();
        assert!(fit_words(&mut words, 0.75, 5.0 / 9.0));
        let [ox, oy, sx, sy, left, right, top, bottom] = floats(&words);
        close(ox, 0.0);
        close(sx, 0.75 * 0.75);
        close(oy, 0.0);
        close(sy, 1.0);
        // The bounds take the gather lens about their centre: 4:3's span
        // over the 4:3-to-12:5 factor is 12:5's.
        close(left, -(4.0 / 3.0) / (5.0 / 9.0));
        close(right, (4.0 / 3.0) / (5.0 / 9.0));
        close((right - left) / (bottom - top), 12.0 / 5.0);
        close(top, -1.0);
        close(bottom, 1.0);
    }

    #[test]
    fn a_narrow_window_grows_the_vertical_lens_and_keeps_the_horizontal_one() {
        // 3:4: the vertical terms take 0.5625, the horizontal stay retail.
        let mut words = centred();
        assert!(fit_words(&mut words, 16.0 / 9.0, 5.0 / 9.0));
        let [ox, oy, sx, sy, left, right, top, bottom] = floats(&words);
        close(ox, 0.0);
        close(sx, 0.75);
        close(oy, 0.0);
        close(sy, 9.0 / 16.0);
        close(left, -(4.0 / 3.0) / (5.0 / 9.0));
        close(right, (4.0 / 3.0) / (5.0 / 9.0));
        close(top, -16.0 / 9.0);
        close(bottom, 16.0 / 9.0);
    }

    #[test]
    fn an_off_centre_lens_scales_its_shift_with_its_axis() {
        // A bias shifts the whole clip row, so it takes its axis's term.
        let mut words = bits([-0.2, 0.1, 0.75, 1.0, 0.0, 1.5, -1.5, 0.5]);
        assert!(fit_words(&mut words, 0.5, 0.5));
        let [ox, oy, sx, sy, left, right, ..] = floats(&words);
        close(ox, -0.1);
        close(sx, 0.375);
        close(oy, 0.1);
        close(sy, 1.0);
        // The bounds keep their centre (0.75) at the fitted half span.
        close((left + right) * 0.5, 0.75);
        close(right - left, 1.5 / 0.5);
    }

    #[test]
    fn the_retail_window_still_takes_the_gather_bounds() {
        // 4:3: the matrix is the retail one, the bounds the gather lens's.
        let mut words = centred();
        assert!(fit_words(&mut words, 1.0, 5.0 / 9.0));
        let [ox, oy, sx, sy, left, right, top, bottom] = floats(&words);
        close(ox, 0.0);
        close(oy, 0.0);
        close(sx, 0.75);
        close(sy, 1.0);
        close(left, -(4.0 / 3.0) / (5.0 / 9.0));
        close(right, (4.0 / 3.0) / (5.0 / 9.0));
        close(top, -1.0);
        close(bottom, 1.0);
    }

    #[test]
    fn an_unusable_fit_leaves_every_word_as_it_was() {
        let mut words = centred();
        let before = words;
        // A zero frustum empties the bounds.
        assert!(!fit_words(&mut words, 0.75, 0.0));
        assert_eq!(words, before);
        // A window past the terms' range makes a scale that is not positive.
        assert!(!fit_words(&mut words, -0.5, 0.5));
        assert_eq!(words, before);
        // An empty bound pair is refused, horizontal or vertical.
        let mut empty = bits([0.0, 0.0, 0.75, 1.0, 0.5, 0.5, -1.0, 1.0]);
        assert!(!fit_words(&mut empty, 0.75, 0.5));
        assert_eq!(empty, bits([0.0, 0.0, 0.75, 1.0, 0.5, 0.5, -1.0, 1.0]));
        // The vertical refusal comes after the horizontal terms were
        // fitted in place only in the copy.
        let mut empty = bits([0.0, 0.0, 0.75, 1.0, -1.0, 1.0, 0.25, 0.25]);
        let before = empty;
        assert!(!fit_words(&mut empty, 2.0, 0.5));
        assert_eq!(empty, before);
    }

    #[test]
    fn the_frustum_is_the_gather_lens_or_the_wider_window() {
        // A window within the gather lens takes the gather lens.
        close(frustum_factor(0.75, 5.0 / 9.0), 5.0 / 9.0);
        // A window wider than the gather lens takes its own aspect.
        close(frustum_factor(0.375, 5.0 / 9.0), 0.375);
        // Never above 1: a gather lens wider than the guest's own leaves
        // the bounds no wider than the guest's.
        close(frustum_factor(1.0, 2.0), 1.0);
        close(frustum_factor(0.5, 2.0), 0.5);
    }
}
