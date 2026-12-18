//! The tag page's panes by the page's width (docs/apps/studio/tag-editing.md,
//! "The tag sheet"): under 960 points the form alone with a drawer over
//! its right edge; from 960 the outline, the form and the aside; from
//! 1700 a second pane between the form and the aside. Controls never grow
//! with the window and the aside keeps its width for the class: extra
//! width goes to the second pane, then the form's margin. Folded, the aside is a
//! [`RAIL`] at the right edge and the form takes the rest. Pure: the page
//! draws what [`panes`] answers.

use crate::app::tag_view::PaneWidths;

/// The page widths where the classes change.
pub const MEDIUM_FROM: f32 = 960.0;
pub const WIDE_FROM: f32 = 1700.0;
/// The path bar's height, pinned under the head.
pub const PATH_BAR_H: f32 = 28.0;
/// The splitter between two panes: a 1 pt line the panes stand either
/// side of, its drag target [`GRIP_HIT`] wide, centred on the line.
pub const GRIP: f32 = 1.0;
pub const GRIP_HIT: f32 = 7.0;
/// The outline: its width on a medium page, on a wide one, and the range
/// a drag keeps it in.
pub const OUTLINE: (f32, f32) = (200.0, 240.0);
pub const OUTLINE_RANGE: (f32, f32) = (160.0, 320.0);
/// The aside: its width on a medium page and on a wide one (a drag keeps
/// it in its range).
pub const ASIDE: (f32, f32) = (320.0, 400.0);
pub const ASIDE_RANGE: (f32, f32) = (240.0, 400.0);
/// The rail the aside folds to, 40 pt wide like every rail of the app
/// (`theme::RAIL_W`): its unfold button and one tab for each of its parts,
/// down the page's right edge.
pub const RAIL: f32 = crate::theme::RAIL_W;
/// The form's least and its rows' most.
pub const FORM: (f32, f32) = (560.0, 800.0);
/// The drawer's width over a narrow form.
pub const DRAWER_W: f32 = 320.0;
/// The least a second pane is worth drawing at.
pub const SECOND_MIN: f32 = 320.0;

/// The page's width class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Under 960: the form alone, **Jump to** for a navigable outline
    /// and the aside's parts in a drawer.
    Narrow,
    /// 960 to below 1700: outline, form and aside.
    Medium,
    /// 1700 and up: and the second pane.
    Wide,
}

impl Class {
    pub fn of(width: f32) -> Self {
        if width >= WIDE_FROM {
            Class::Wide
        } else if width >= MEDIUM_FROM {
            Class::Medium
        } else {
            Class::Narrow
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Class::Narrow => "narrow",
            Class::Medium => "medium",
            Class::Wide => "wide",
        }
    }
}

/// A pane's horizontal span, points from the page's left edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub x: f32,
    pub w: f32,
}

impl Span {
    pub fn end(self) -> f32 {
        self.x + self.w
    }
}

/// Where each pane stands across the page's body. Panes share the body's
/// height; a grip of [`GRIP`] stands between two side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panes {
    pub class: Class,
    pub outline: Option<Span>,
    pub form: Span,
    pub second: Option<Span>,
    pub aside: Option<Span>,
    /// The folded aside's rail, at the right edge where the aside would be.
    pub rail: Option<Span>,
    /// Over the form's right edge, not beside it.
    pub drawer: Option<Span>,
}

/// What is asked of the page besides its width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ask {
    /// The widths dragged to.
    pub widths: PaneWidths,
    /// The aside is open; folded, it is a [`RAIL`] at the right edge.
    pub aside: bool,
    /// Something occupies the second pane.
    pub second: bool,
    /// The drawer is open (a narrow page).
    pub drawer: bool,
}

/// The panes of a page `width` points wide.
pub fn panes(width: f32, ask: Ask) -> Panes {
    let width = width.max(1.0);
    let class = Class::of(width);
    if class == Class::Narrow {
        let drawer = ask.drawer.then(|| {
            let w = DRAWER_W.min(width);
            Span { x: width - w, w }
        });
        return Panes { class, outline: None, form: Span { x: 0.0, w: width }, second: None, aside: None, rail: None, drawer };
    }
    let wide = class == Class::Wide;
    let clamp = |w: f32, (lo, hi): (f32, f32)| w.clamp(lo, hi);
    let mut outline = clamp(ask.widths.outline.unwrap_or(if wide { OUTLINE.1 } else { OUTLINE.0 }), OUTLINE_RANGE);
    let mut aside = if ask.aside {
        clamp(ask.widths.aside.unwrap_or(if wide { ASIDE.1 } else { ASIDE.0 }), ASIDE_RANGE)
    } else {
        0.0
    };
    // Folded, the aside leaves its rail and a grip's gap before it.
    let rail = if ask.aside { 0.0 } else { RAIL + GRIP };
    let grips = |aside: f32| GRIP + if aside > 0.0 { GRIP } else { 0.0 };
    let mut form = width - outline - aside - grips(aside) - rail;
    // Too little form: the aside gives way first, then the outline.
    if form < FORM.0 && aside > 0.0 {
        let give = (FORM.0 - form).min(aside - ASIDE_RANGE.0).max(0.0);
        aside -= give;
        form += give;
    }
    if form < FORM.0 {
        let give = (FORM.0 - form).min(outline - OUTLINE_RANGE.0).max(0.0);
        outline -= give;
        form += give;
    }
    let outline_span = Span { x: 0.0, w: outline };
    let form_x = outline + GRIP;
    // The second pane takes what is past the form's most, beside it.
    let mut second = None;
    if wide && ask.second && form - FORM.1 - GRIP >= SECOND_MIN {
        let w = form - FORM.1 - GRIP;
        form = FORM.1;
        second = Some(Span { x: form_x + form + GRIP, w });
    }
    let form_span = Span { x: form_x, w: form.max(1.0) };
    let aside_span = (aside > 0.0).then(|| Span { x: width - aside, w: aside });
    let rail_span = (!ask.aside).then(|| Span { x: width - RAIL, w: RAIL });
    Panes { class, outline: Some(outline_span), form: form_span, second, aside: aside_span, rail: rail_span, drawer: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Representative page widths after the frame has taken its space.
    const PAGES: [f32; 3] = [860.0, 1240.0, 1880.0];

    fn side_by_side(p: &Panes) -> Vec<Span> {
        [p.outline, Some(p.form), p.second, p.aside, p.rail].into_iter().flatten().collect()
    }

    #[test]
    fn each_window_has_its_class() {
        let classes: Vec<Class> = PAGES.iter().map(|w| Class::of(*w)).collect();
        assert_eq!(classes, [Class::Narrow, Class::Medium, Class::Wide]);
    }

    #[test]
    fn panes_never_overlap_and_stay_on_the_page() {
        for width in PAGES.into_iter().chain([959.0, 960.0, 1100.0, 1699.0, 1700.0, 2560.0]) {
            for (aside, second) in [(true, true), (true, false), (false, false), (false, true)] {
                let ask = Ask { aside, second, ..Ask::default() };
                let p = panes(width, ask);
                let spans = side_by_side(&p);
                for pair in spans.windows(2) {
                    assert!(pair[0].end() + GRIP <= pair[1].x + 0.01, "{width} {ask:?}: {spans:?}");
                }
                let last = spans.last().unwrap();
                assert!(last.end() <= width + 0.01, "{width}: {spans:?}");
                assert!(p.form.w >= FORM.0.min(width - OUTLINE_RANGE.0 - ASIDE_RANGE.0 - 2.0 * GRIP), "{width}: the form keeps its least: {p:?}");
            }
        }
    }

    #[test]
    fn the_reference_pages_lay_out_as_the_design_draws_them() {
        let open = Ask { aside: true, ..Ask::default() };
        let narrow = panes(860.0, Ask { drawer: true, ..open });
        assert_eq!(narrow.outline, None);
        assert_eq!(narrow.aside, None);
        assert_eq!(narrow.form.w, 860.0);
        assert_eq!(narrow.drawer, Some(Span { x: 540.0, w: DRAWER_W }), "the drawer is over the form's right edge");
        let medium = panes(1240.0, open);
        assert_eq!(medium.outline.unwrap().w, 200.0);
        assert_eq!(medium.aside.unwrap().w, 320.0);
        assert!((560.0..=800.0).contains(&medium.form.w), "{medium:?}");
        assert_eq!(medium.second, None);
        let wide = panes(1880.0, Ask { second: true, ..open });
        assert_eq!(wide.outline.unwrap().w, 240.0);
        assert_eq!(wide.form.w, 800.0);
        assert_eq!(wide.aside.unwrap().w, ASIDE.1, "a wide page's aside");
        let second = wide.second.expect("the second pane");
        assert!(second.w >= SECOND_MIN, "about 440: {second:?}");
    }

    #[test]
    fn a_dragged_pane_keeps_its_width_within_its_range() {
        let ask = Ask { aside: true, widths: PaneWidths { outline: Some(900.0), aside: Some(100.0) }, ..Ask::default() };
        let p = panes(1240.0, ask);
        assert_eq!(p.outline.unwrap().w, OUTLINE_RANGE.1);
        assert_eq!(p.aside.unwrap().w, ASIDE_RANGE.0);
    }

    #[test]
    fn a_folded_aside_gives_the_form_its_room() {
        let open = panes(1240.0, Ask { aside: true, ..Ask::default() });
        let p = panes(1240.0, Ask::default());
        assert_eq!(p.aside, None);
        assert_eq!(p.rail, Some(Span { x: 1240.0 - RAIL, w: RAIL }), "the rail at the right edge");
        assert_eq!(p.form.end(), 1240.0 - RAIL - GRIP, "the form runs to the rail");
        assert_eq!(p.form.w - open.form.w, ASIDE.0 - RAIL, "folding frees the aside's width less the rail's");
        assert_eq!(open.rail, None);
        assert_eq!(panes(860.0, Ask::default()).rail, None, "a narrow page has a drawer, not a rail");
    }
}
