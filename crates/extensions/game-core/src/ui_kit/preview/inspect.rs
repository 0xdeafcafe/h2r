//! A screen's picture taken apart, for an editor that measures it: its
//! pieces in the order they are painted, the ones it is asked for on
//! nothing at all, and the box of what each really draws.

use std::collections::BTreeMap;

use super::{Canvas, Disc, H, Source, W, paint};
use crate::ui_kit::view::{Kind, View, Widget};

/// The widgets of `view` in the order they are painted, the last on top.
pub fn painted(view: &View) -> Vec<&Widget> {
    let mut order: Vec<&Widget> = view.widgets.iter().collect();
    order.sort_by_key(|w| w.layer);
    order
}

/// The widgets of `view` that `keep` keeps, on a clear picture: nothing it
/// opened over and no backing.
pub fn layer(view: &View, src: &dyn Source, keep: &dyn Fn(&Widget) -> bool) -> Canvas {
    let mut c = Canvas::new(W as u32, H as u32, [0; 4]);
    paint(&mut c, view.widgets.iter().filter(|w| keep(w)), src, false, None);
    c
}

/// The box of what each widget really draws, by its id, in pixels from the
/// top left: left, top, right, bottom. One that draws nothing has none.
pub fn inks(view: &View, src: &dyn Source) -> BTreeMap<String, [f32; 4]> {
    let mut c = Canvas::new(W as u32, H as u32, [0; 4]);
    let mut all = Vec::new();
    paint(&mut c, view.widgets.iter(), src, false, Some(&mut all));
    let half = [W, H].map(|v| v as f32 * 0.5);
    let px = |[top, left, bottom, right]: [i16; 4]| {
        let [top, left, bottom, right] = [top, left, bottom, right].map(f32::from);
        [half[0] + left, half[1] - top, half[0] + right, half[1] - bottom]
    };
    all.into_iter().filter_map(|f| Some((f.id, px(f.bbox?)))).collect()
}

impl Disc {
    /// `view`, one of the game's own screens, with the lines of its texts
    /// broken as the game breaks them and those it cuts left out.
    pub fn broken(&self, view: &View) -> View {
        let mut view = view.clone();
        for w in &mut view.widgets {
            let place = w.rect();
            let Kind::Text { text, font, .. } = &mut w.kind else { continue };
            let lines = self.fonts.wrap(*font, text, place.width());
            let most = self.fonts.lines_drawn(*font, place.height()).max(1);
            *text = lines.into_iter().take(most).map(|l| l.text).collect::<Vec<_>>().join("\n");
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::preview::{From, SyntheticSource};
    use crate::ui_kit::screens;

    fn example() -> View {
        From::Synthetic.view(&screens::sample("kit.example").unwrap(), "sample").unwrap()
    }

    #[test]
    fn the_pieces_are_in_the_order_they_are_painted() {
        let view = example();
        let order = painted(&view);
        assert_eq!(order.len(), view.widgets.len());
        assert!(order.windows(2).all(|w| w[0].layer <= w[1].layer));
    }

    #[test]
    fn a_layer_has_the_pieces_asked_for_and_nothing_behind_them() {
        let view = example();
        let none = layer(&view, &SyntheticSource, &|_| false);
        assert!(none.rgba.iter().all(|v| *v == 0));
        let title = layer(&view, &SyntheticSource, &|w| w.id == "title");
        let [x, y, wide, tall] = view.widget("title").unwrap().pixels();
        for (n, px) in title.rgba.chunks_exact(4).enumerate().filter(|(_, px)| px[3] > 0) {
            let at = [n as i32 % W, n as i32 / W];
            assert!(at[0] >= x && at[0] < x + wide && at[1] >= y && at[1] < y + tall, "{at:?} {px:?}");
        }
    }

    #[test]
    fn what_a_text_draws_is_no_larger_than_its_place() {
        let view = example();
        let inks = inks(&view, &SyntheticSource);
        let [left, top, right, bottom] = inks["title"];
        let [x, y, wide, tall] = view.widget("title").unwrap().pixels().map(|v| v as f32);
        assert!(left >= x && top >= y && right <= x + wide && bottom <= y + tall);
        assert!(right > left && bottom > top);
    }
}
