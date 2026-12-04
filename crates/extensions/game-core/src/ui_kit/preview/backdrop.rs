//! The blur the game draws under a dialog: the raster is
//! `ui_raster::backdrop` (docs/extensions/game/ui-builder.md "A dialog is an overlay
//! on its opener"); this module keeps the test that needs the screens.

pub use ui_raster::backdrop::*;

#[cfg(test)]
mod tests {
    use crate::ui_kit::preview::Canvas;

    use super::*;

    /// A dialog drawn over a screen of ours (its `underlay`) draws the
    /// backdrop over that screen, as one over its opener does: the
    /// brightest pixel of `layout.list`'s rows is darker under
    /// `layout.dialog.over-screen` than in `layout.list` alone.
    #[test]
    fn a_dialog_over_a_screen_of_ours_draws_the_backdrop_over_it() {
        use crate::ui_kit::preview::{From, render_view_where};
        let from = From::Synthetic;
        let spec = crate::ui_kit::screens::sample("layout.dialog.over-screen").unwrap();
        let v = from.view(&spec, "sample").unwrap();
        let parent = v.underlay.as_deref().expect("drawn over layout.list");
        let src = from.source();
        let alone = render_view_where(parent, src, &|_| true, false);
        // The dialog's own widgets left out: the screen under it and the
        // backdrop.
        let under = render_view_where(&v, src, &|_| false, false);
        let lum = |c: &Canvas, (x, y): (i32, i32)| {
            let i = ((y as u32 * c.width + x as u32) * 4) as usize;
            c.rgba[i..i + 3].iter().map(|v| u32::from(*v)).sum::<u32>()
        };
        let at = parent
            .widgets
            .iter()
            .filter(|w| w.id.starts_with("row."))
            .flat_map(|w| {
                let [x, y, wd, h] = w.pixels();
                (x.max(0)..(x + wd).min(640))
                    .flat_map(move |px| (y.max(0)..(y + h).min(480)).map(move |py| (px, py)))
            })
            .max_by_key(|&p| lum(&alone, p))
            .expect("layout.list has rows");
        assert!(lum(&alone, at) > 100, "a lit pixel of the rows: {}", lum(&alone, at));
        assert!(
            lum(&under, at) < lum(&alone, at),
            "{at:?}: under the dialog {}, alone {}",
            lum(&under, at),
            lum(&alone, at)
        );
    }
}
