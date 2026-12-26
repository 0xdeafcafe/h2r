//! Where the parts of a kind editor's page stand by its width
//! (docs/apps/studio/tag-editing.md, "The tag sheet"): under 960 points
//! the editor alone with a drawer over its right edge, from 960 the aside
//! beside it. Folded, the aside is a [`RAIL`] at the right edge and the
//! editor takes the rest. Pure: the page draws what [`panes`] answers.

use crate::app::tag_view::PaneWidths;

/// The page widths where the classes change.
pub const MEDIUM_FROM: f32 = 960.0;
pub const WIDE_FROM: f32 = 1700.0;
/// The splitter between two panes: a 1 pt line the panes stand either
/// side of, its drag target [`GRIP_HIT`] wide, centred on the line.
pub const GRIP: f32 = 1.0;
pub const GRIP_HIT: f32 = 7.0;
/// The aside: its width on a medium page and on a wide one (a drag keeps
/// it in its range).
pub const ASIDE: (f32, f32) = (320.0, 400.0);
pub const ASIDE_RANGE: (f32, f32) = (240.0, 400.0);
/// The rail the aside folds to, 40 pt wide like every rail of the app
/// (`theme::RAIL_W`): its unfold button and one tab for each of its parts,
/// down the page's right edge.
pub const RAIL: f32 = crate::theme::RAIL_W;
/// The least the editor keeps beside the aside.
pub const FORM_LEAST: f32 = 560.0;
/// The drawer's width over a narrow page.
pub const DRAWER_W: f32 = 320.0;

/// The page's width class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Under 960: the editor alone, the aside's parts in a drawer.
    Narrow,
    /// 960 to below 1700: the editor and the aside.
    Medium,
    /// 1700 and up: a wider aside.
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
    pub form: Span,
    pub aside: Option<Span>,
    /// The folded aside's rail, at the right edge where the aside would be.
    pub rail: Option<Span>,
    /// Over the editor's right edge, not beside it.
    pub drawer: Option<Span>,
}

/// What is asked of the page besides its width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ask {
    /// The widths dragged to.
    pub widths: PaneWidths,
    /// The aside is open; folded, it is a [`RAIL`] at the right edge.
    pub aside: bool,
    /// The drawer is open (a narrow page).
    pub drawer: bool,
}

/// The panes of a page `width` points wide.
pub fn panes(width: f32, ask: Ask) -> Panes {
    let width = width.max(1.0);
    let class = Class::of(width);
    if class == Class::Narrow {
        let w = DRAWER_W.min(width);
        let drawer = ask.drawer.then_some(Span { x: width - w, w });
        return Panes { class, form: Span { x: 0.0, w: width }, aside: None, rail: None, drawer };
    }
    if !ask.aside {
        // The rail and a grip's gap before it.
        let rail = Span { x: width - RAIL, w: RAIL };
        return Panes { class, form: Span { x: 0.0, w: width - RAIL - GRIP }, aside: None, rail: Some(rail), drawer: None };
    }
    let usual = if class == Class::Wide { ASIDE.1 } else { ASIDE.0 };
    let (least, most) = ASIDE_RANGE;
    // Too little editor: the aside gives way.
    let aside = ask.widths.aside.unwrap_or(usual).min(width - GRIP - FORM_LEAST).clamp(least, most);
    let form = Span { x: 0.0, w: (width - aside - GRIP).max(1.0) };
    Panes { class, form, aside: Some(Span { x: width - aside, w: aside }), rail: None, drawer: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_width_has_its_class() {
        let classes = [860.0, 960.0, 1240.0, 1700.0].map(Class::of);
        assert_eq!(classes, [Class::Narrow, Class::Medium, Class::Medium, Class::Wide]);
    }

    #[test]
    fn panes_never_overlap_and_fill_the_page() {
        for width in [960.0, 1240.0, 1880.0, 2560.0] {
            for aside in [true, false] {
                let p = panes(width, Ask { aside, ..Ask::default() });
                let last = p.aside.or(p.rail).expect("the aside or its rail");
                assert_eq!((p.form.x, p.form.end() + GRIP, last.end()), (0.0, last.x, width), "{p:?}");
                assert!(p.form.w >= FORM_LEAST, "{p:?}");
            }
        }
    }

    #[test]
    fn a_narrow_page_puts_the_aside_in_a_drawer() {
        let shut = panes(860.0, Ask { aside: true, ..Ask::default() });
        assert_eq!((shut.aside, shut.rail, shut.drawer), (None, None, None));
        let open = panes(860.0, Ask { drawer: true, ..Ask::default() });
        assert_eq!(open.drawer, Some(Span { x: 860.0 - DRAWER_W, w: DRAWER_W }));
        assert_eq!(open.form.w, 860.0, "it lies over the editor");
    }

    #[test]
    fn a_dragged_aside_keeps_its_width_within_its_range() {
        let at = |w| panes(1240.0, Ask { aside: true, widths: PaneWidths { aside: Some(w), ..PaneWidths::default() }, ..Ask::default() }).aside.unwrap().w;
        assert_eq!((at(100.0), at(300.0), at(900.0)), (ASIDE_RANGE.0, 300.0, ASIDE_RANGE.1));
    }
}
