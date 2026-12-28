//! Layout checks over a [`View`] (docs/extensions/game/ui-builder.md "The checks").
//!
//! Each runs on what a [`Source`] gives: text widths and line heights,
//! and, for the checks on art, the images' own pixels. The synthetic
//! source has no images, so [`check`] says which checks it could not run
//! ([`Report::skipped`]); the disc-backed test runs them all.
//!
//! - **fit**: every text fits its rectangle.
//! - **overlap**: no two texts' ink overlaps, and no text that belongs to
//!   no row (description, legend, title) sits on a row's art.
//! - **frame provenance**: frame art borrowed from a retail screen with a
//!   list sits with that list as that screen places it (anchor and skin).
//! - **covered** (art): frame art from a screen without a list is covered
//!   by row art or text over at most [`Rules::max_covered`] pixels.
//! - **off screen** (art): no art's opaque pixels fall past the screen
//!   edge.
//! - **safe area**: texts and row art stay inside the title-safe area.
//! - **reserved**: nothing overlaps an area the screen beneath keeps;
//!   for a modal, only past its panel (a dialog covers the logo as
//!   retail's do).
//! - **panel** (modals): every text and cell stays inside the panel.
//! - **placement** (modals): the body at 72, a code page's body above the
//!   main menu's logo, the cells at retail's height, a one-line status
//!   under a one-line body ([`crate::ui_kit::dialog::placement`]).
//! - **over the opener** (modals; flagged in [`Report::notes`], never
//!   failed): a dialog text whose ink meets a text of the screen that
//!   opened it ([`Note::OverOpener`]).
//! - **contrast**: every text against what is drawn under it.
//! - **legend**: a screen that takes more than up, down, A and B says
//!   which buttons do what.
//! - **focus**: the focused element is drawn, on screen, brighter than the
//!   rest.
//!
//! The checks on what was drawn ([`drawn`]) read each widget's
//! [`crate::ui_kit::preview::Footprint`], the pixels the preview really
//! touched:
//!
//! - **on drawn**: a text's glyphs over another group's drawn row or cell
//!   art, picture or text.
//! - **panel shared**: a panel that holds a list's rows holds another
//!   group's texts too, unless [`drawn::SHARED_PANELS`] says why it may.
//! - **covers under**: a modal over a kit screen draws its text over that
//!   screen's content (its pictures, status, roster), unless [`drawn::COVERS`]
//!   says why it may.
//! - **drawn outside**: art drawn past its declared rectangle by more than
//!   [`Rules::max_outside`].

use std::fmt;

use serde::Serialize;

use tags::ui::Rect;

use crate::ui_kit::input::Input;
use crate::ui_kit::preview::{Canvas, Source, overflows, render_view_where};
use crate::ui_kit::spec::ScreenSpec;
use crate::ui_kit::view::{Art, Backing, Justify, Kind, Layer, Metrics, View, Widget};

pub mod drawn;

/// What a view is held to.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// The title-safe area: the middle 85% of 640 by 480 (retail headers
    /// start at its top-left corner, `x -270, y 204`), down to the bottom of
    /// the retail footer rectangle (`y -211`), where the game's own legends
    /// sit.
    pub safe: Rect,
    /// Areas the screen beneath keeps (its logo, its header), by name.
    pub reserved: Vec<(String, Rect)>,
    /// The least contrast ratio (WCAG's, `(L1 + 0.05) / (L2 + 0.05)`)
    /// between a text and what is under it. The game's own unfocused rows,
    /// as the preview draws them from the screenshot's measure, come out
    /// at 2.9 to 3.1 on the real bars; rows dimmed to 55% of the skin
    /// colour (the first preview's guess, nearly invisible) at about 1.5.
    /// 2.5 passes the first and catches the second.
    pub min_contrast: f32,
    /// Frame art pixels another widget may cover.
    pub max_covered: usize,
    /// The screen takes inputs past up, down, A and B.
    pub needs_legend: bool,
    /// A modal's panel ([`crate::ui_kit::dialog::DialogBase::content_area`]):
    /// its content stays inside, and what it covers of a reserved area is
    /// not held against it.
    pub panel: Option<Rect>,
    /// How far, in UI units, art may draw past its declared rectangle.
    pub max_outside: i32,
}

pub const SAFE: Rect = Rect {
    top: 204,
    left: -272,
    bottom: -211,
    right: 272,
};

impl Default for Rules {
    fn default() -> Self {
        Rules {
            safe: SAFE,
            reserved: Vec::new(),
            min_contrast: 2.5,
            max_covered: 24,
            needs_legend: false,
            panel: None,
            max_outside: 2,
        }
    }
}

impl Rules {
    /// The rules for a kit screen: a legend when it takes more than the
    /// list's own inputs.
    pub fn for_spec(s: &ScreenSpec) -> Rules {
        Rules {
            needs_legend: s
                .inputs
                .iter()
                .any(|i| !matches!(i, Input::Up | Input::Down | Input::A | Input::B)),
            panel: s
                .dialog
                .as_ref()
                .map(|d| d.base.content_area()),
            ..Rules::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Issue {
    Fit {
        id: String,
    },
    TextOverlap {
        a: String,
        b: String,
    },
    OnOtherArt {
        text: String,
        art: String,
    },
    Covered {
        art: String,
        by: String,
        pixels: usize,
    },
    Misplaced {
        art: String,
        screen_id: i16,
    },
    OffScreen {
        art: String,
        pixels: usize,
    },
    Unsafe {
        id: String,
    },
    Reserved {
        id: String,
        area: String,
    },
    OutsidePanel {
        id: String,
    },
    OutsideContainer {
        id: String,
        container: String,
    },
    Placement {
        id: String,
        rule: &'static str,
    },
    Contrast {
        id: String,
        ratio: f32,
    },
    NoLegend,
    FocusHidden {
        id: String,
    },
    FocusNotBrighter {
        id: String,
    },
    /// Text `text`'s glyphs over `on`'s drawn pixels, `on` being another
    /// group's row or cell art, picture or text ([`drawn`]).
    OnDrawn {
        text: String,
        on: String,
        pixels: usize,
    },
    /// Panel `panel` holds the list's rows (`rows`, the first) and the
    /// texts of other groups (`with`).
    PanelShared {
        panel: String,
        rows: String,
        with: Vec<String>,
    },
    /// The modal's text is drawn over `pixels` of the drawn content `under`
    /// of the kit screen beneath it.
    CoversUnder {
        under: String,
        pixels: usize,
    },
    /// Art `id` drew `by` UI units past its declared rectangle.
    DrawnOutside {
        id: String,
        by: i32,
    },
}

impl Issue {
    /// Its kind as the JSON names it (`text_overlap`, `panel_shared`).
    pub fn kind(&self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v["kind"].as_str().map(String::from))
            .unwrap_or_default()
    }

    /// The widgets it names, for a tool to mark (the editor's UI Screens).
    pub fn ids(&self) -> Vec<&str> {
        match self {
            Issue::Fit { id }
            | Issue::Unsafe { id }
            | Issue::Reserved { id, .. }
            | Issue::OutsidePanel { id }
            | Issue::OutsideContainer { id, .. }
            | Issue::Placement { id, .. }
            | Issue::Contrast { id, .. }
            | Issue::FocusHidden { id }
            | Issue::FocusNotBrighter { id }
            | Issue::DrawnOutside { id, .. } => vec![id],
            Issue::OnDrawn { text, on, .. } => vec![text, on],
            Issue::PanelShared { panel, rows, with } => {
                let mut ids = vec![panel.as_str(), rows.as_str()];
                ids.extend(with.iter().map(String::as_str));
                ids
            }
            Issue::CoversUnder { under, .. } => vec![under],
            Issue::TextOverlap { a, b } => vec![a, b],
            Issue::OnOtherArt { text, art } => vec![text, art],
            Issue::Covered { art, by, .. } => vec![art, by],
            Issue::Misplaced { art, .. } | Issue::OffScreen { art, .. } => vec![art],
            Issue::NoLegend => Vec::new(),
        }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::Fit { id } => write!(f, "{id}: the text overflows its rectangle"),
            Issue::TextOverlap { a, b } => write!(f, "{a} and {b}: the texts overlap"),
            Issue::OnOtherArt { text, art } => {
                write!(f, "{text} sits on {art}, art it doesn't belong to")
            }
            Issue::Covered { art, by, pixels } => {
                write!(f, "{art}: {pixels} of its pixels are covered by {by}")
            }
            Issue::Misplaced { art, screen_id } => write!(
                f,
                "{art}: frame art of screen {screen_id}, whose list is elsewhere or on another skin: it frames nothing, and rows cut into it"
            ),
            Issue::OffScreen { art, pixels } => {
                write!(f, "{art}: {pixels} of its pixels are past the screen edge")
            }
            Issue::Unsafe { id } => write!(f, "{id}: outside the title-safe area"),
            Issue::Reserved { id, area } => write!(f, "{id}: over {area}"),
            Issue::OutsidePanel { id } => write!(f, "{id}: outside the modal's panel"),
            Issue::OutsideContainer { id, container } => write!(f, "{id}: outside {container}"),
            Issue::Placement { id, rule } => write!(f, "{id}: {rule}"),
            Issue::Contrast { id, ratio } => {
                write!(f, "{id}: contrast {ratio:.2} against what is under it")
            }
            Issue::NoLegend => write!(
                f,
                "the screen takes buttons past up, down, A and B, and has no legend"
            ),
            Issue::FocusHidden { id } => {
                write!(f, "{id}: the focused element is not drawn on screen")
            }
            Issue::FocusNotBrighter { id } => {
                write!(f, "{id}: the focused row is no brighter than the others")
            }
            Issue::OnDrawn { text, on, pixels } => write!(
                f,
                "{text} is drawn over {on} ({pixels} pixels), which it doesn't belong with"
            ),
            Issue::PanelShared { panel, rows, with } => write!(
                f,
                "{panel} holds the list ({rows}) and {} too: one panel, one group",
                with.join(", ")
            ),
            Issue::CoversUnder { under, pixels } => write!(
                f,
                "the modal's text is drawn over {pixels} pixels of the screen beneath's {under}"
            ),
            Issue::DrawnOutside { id, by } => {
                write!(f, "{id}: drawn {by} units past its declared rectangle")
            }
        }
    }
}

/// What [`check`] found, and the checks it could not run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub issues: Vec<Issue>,
    pub skipped: Vec<&'static str>,
    /// Flagged, not failed: see [`Note`].
    pub notes: Vec<Note>,
}

/// What a check flags without failing the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// A modal's text whose ink meets a text of the screen that opened
    /// it. Flagged only: retail's own dialogs sit over the screen beneath
    /// as it is, its texts included (the user's screenshot, 2026-11-18),
    /// and the panel art is nearly transparent, so this says where the
    /// two may read badly together rather than what is wrong.
    OverOpener {
        id: String,
        opener: String,
        text: String,
    },
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Note::OverOpener { id, opener, text } => {
                write!(f, "{id} is over the opener's {opener} ({text:?})")
            }
        }
    }
}

/// `r`'s area, Y up.
pub fn area(r: Rect) -> i32 {
    (r.right - r.left).max(0) as i32 * (r.top - r.bottom).max(0) as i32
}

pub fn intersect(a: Rect, b: Rect) -> Rect {
    Rect {
        top: a.top.min(b.top),
        left: a.left.max(b.left),
        bottom: a.bottom.max(b.bottom),
        right: a.right.min(b.right),
    }
}

pub(crate) fn inside(inner: Rect, outer: Rect) -> bool {
    inner.top <= outer.top
        && inner.bottom >= outer.bottom
        && inner.left >= outer.left
        && inner.right <= outer.right
}

/// Shared limits for authored and instantiated widget rectangles.
pub fn bounds_issues<'a>(
    id: impl Fn() -> String,
    rect: Rect,
    safe: Rect,
    containers: impl IntoIterator<Item = (&'a str, Rect)>,
) -> impl Iterator<Item = Issue> {
    let outside_safe = (!inside(rect, safe)).then(|| Issue::Unsafe { id: id() });
    let outside_container = containers
        .into_iter()
        .filter(move |(_, bounds)| !inside(rect, *bounds))
        .map(move |(name, _)| {
            if name == "modal panel" {
                Issue::OutsidePanel { id: id() }
            } else {
                Issue::OutsideContainer {
                    id: id(),
                    container: name.into(),
                }
            }
        });
    outside_safe.into_iter().chain(outside_container)
}

/// The geometry checks need only text metrics. Page tests can run them
/// after each input without rendering the page.
pub fn check_bounds(v: &View, metrics: &dyn Metrics, rules: &Rules) -> Vec<Issue> {
    let mut issues = Vec::new();
    for w in v.widgets.iter().filter(|w| w.alpha > 0) {
        let checked = w.layer == Layer::Under || w.text().is_some_and(|t| !t.is_empty());
        if !checked {
            continue;
        }
        if overflows(w, metrics) {
            issues.push(Issue::Fit { id: w.id.clone() });
        }
        issues.extend(bounds_issues(
            || w.id.clone(),
            w.rect(),
            rules.safe,
            rules.panel.map(|p| ("modal panel", p)),
        ));
    }
    issues
}

/// Where a text widget's ink is: each line's width at its justification,
/// lines one line height apart from the top.
pub fn ink(w: &Widget, m: &dyn Metrics) -> Option<Rect> {
    let Kind::Text {
        text,
        font,
        caption_scale,
        justify,
        ..
    } = &w.kind
    else {
        return None;
    };
    let r = w.rect();
    let scale = caption_scale.unwrap_or(1.0);
    let y = |n: usize| (n as f32 * m.line_height(*font) as f32 * scale).round() as i32;
    let mut out: Option<Rect> = None;
    for (n, line) in text.split('\n').enumerate() {
        let width = (m.width(*font, line) as f32 * scale).round() as i32;
        if width == 0 {
            continue;
        }
        let left = i32::from(r.left)
            + match justify {
                Justify::Left => 0,
                Justify::Right => r.width() - width,
                Justify::Centre => (r.width() - width) / 2,
            };
        let top = i32::from(r.top) - y(n);
        let l = Rect {
            top: top as i16,
            left: left as i16,
            bottom: (i32::from(r.top) - y(n + 1)) as i16,
            right: (left + width) as i16,
        };
        out = Some(match out {
            None => l,
            Some(o) => Rect {
                top: o.top.max(l.top),
                left: o.left.min(l.left),
                bottom: o.bottom.min(l.bottom),
                right: o.right.max(l.right),
            },
        });
    }
    out
}

/// The row or entry cell a widget belongs to (`row.3.label` is row 3's,
/// `cell.2.text` cell 2's).
pub fn row_of(id: &str) -> Option<&str> {
    let n = ["row.", "cell."].iter().find_map(|p| {
        id.strip_prefix(p)
            .map(|rest| p.len() + rest.find('.').unwrap_or(rest.len()))
    })?;
    Some(&id[..n])
}

/// WCAG relative luminance of an sRGB colour.
fn luminance(c: [f32; 3]) -> f32 {
    let lin = |v: f32| {
        let v = v / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// The pixels of `r` on a 640 by 480 canvas, clipped.
fn pixels(r: Rect) -> impl Iterator<Item = (u32, u32)> {
    let x0 = (320 + i32::from(r.left)).clamp(0, 640) as u32;
    let x1 = (320 + i32::from(r.right)).clamp(0, 640) as u32;
    let y0 = (240 - i32::from(r.top)).clamp(0, 480) as u32;
    let y1 = (240 - i32::from(r.bottom)).clamp(0, 480) as u32;
    (y0..y1).flat_map(move |y| (x0..x1).map(move |x| (x, y)))
}

/// An art widget's visible pixels on the canvas, and how many fall off it.
pub(crate) type Mask = (Vec<(u32, u32)>, usize);

/// Where art `w` is opaque (alpha at least half, its own alpha applied),
/// as canvas pixels, and how many opaque pixels fall off the canvas. `None`
/// when the source has no image for it.
pub(crate) fn opaque(w: &Widget, src: &dyn Source) -> Option<Mask> {
    let Kind::Art { art, size } = &w.kind else {
        return None;
    };
    let img = if let Art::Solid { rgba } = art {
        let [width, height] = size.map(u32::from);
        crate::ui_kit::preview::Image {
            width,
            height,
            rgba: rgba.repeat((width * height) as usize),
        }
    } else {
        src.art(art)?
    };
    let (x0, y0) = (320 + i32::from(w.rect[1]), 240 - i32::from(w.rect[0]));
    let mut on = Vec::new();
    let mut off = 0;
    for row in 0..img.height {
        for col in 0..img.width {
            let a = u32::from(img.rgba[((row * img.width + col) * 4 + 3) as usize])
                * u32::from(w.alpha)
                / 255;
            if a < 24 {
                continue;
            }
            let (x, y) = (x0 + col as i32, y0 + row as i32);
            if (0..640).contains(&x) && (0..480).contains(&y) {
                on.push((x as u32, y as u32));
            } else {
                off += 1;
            }
        }
    }
    Some((on, off))
}

/// The modal's texts (`texts`, with their ink) whose ink meets the ink of
/// a text of `opener`, the screen beneath.
fn over_opener(texts: &[(&Widget, Rect)], opener: Option<&View>, m: &dyn Metrics) -> Vec<Note> {
    let Some(o) = opener else {
        return Vec::new();
    };
    let theirs: Vec<(&Widget, Rect)> = o
        .widgets
        .iter()
        .filter(|w| w.alpha > 0)
        .filter_map(|w| ink(w, m).map(|r| (w, r)))
        .collect();
    let mut out = Vec::new();
    for (w, r) in texts {
        for (u, ur) in &theirs {
            if area(intersect(*r, *ur)) > 0 {
                out.push(Note::OverOpener {
                    id: w.id.clone(),
                    opener: u.id.clone(),
                    text: u.text().unwrap_or_default().to_string(),
                });
            }
        }
    }
    out
}

/// Runs every check on `v` drawn from `src`.
pub fn check(v: &View, src: &dyn Source, rules: &Rules) -> Report {
    let mut rep = Report::default();
    let shown: Vec<&Widget> = v.widgets.iter().filter(|w| w.alpha > 0).collect();
    let texts: Vec<(&Widget, Rect)> = shown
        .iter()
        .filter_map(|w| ink(w, src).map(|r| (*w, r)))
        .collect();
    let arts: Vec<&Widget> = shown
        .iter()
        .copied()
        .filter(|w| matches!(w.kind, Kind::Art { .. }))
        .collect();

    rep.issues = check_bounds(v, src, rules);
    for (i, (a, ra)) in texts.iter().enumerate() {
        for (b, rb) in &texts[i + 1..] {
            if area(intersect(*ra, *rb)) > 0 {
                rep.issues.push(Issue::TextOverlap {
                    a: a.id.clone(),
                    b: b.id.clone(),
                });
            }
        }
        for art in arts.iter().filter(|w| w.layer == Layer::Under) {
            // A row's frame reaches into its neighbours by design: only texts
            // that belong to no row (description, legend, title) are held off
            // row art.
            if row_of(&a.id).is_none()
                && row_of(&art.id).is_some()
                && area(intersect(*ra, art.rect())) > 0
            {
                rep.issues.push(Issue::OnOtherArt {
                    text: a.id.clone(),
                    art: art.id.clone(),
                });
            }
        }
    }

    // Frame art borrowed from a retail screen with a list belongs with that
    // list, where that screen puts it: retail's own compositions overlap
    // by design (a bracket under the first rows' caps), and a bracket kept
    // for a list moved or reskinned frames nothing and is cut by the rows.
    // Frame art from a screen without a list is held to its pixels.
    let mut by_pixels: Vec<&str> = Vec::new();
    for f in arts.iter().filter(|w| w.layer == Layer::Frame) {
        let Kind::Art {
            art: Art::Screen {
                screen_id, pane, ..
            },
            ..
        } = f.kind
        else {
            by_pixels.push(&f.id);
            continue;
        };
        match src.list_of(screen_id, pane) {
            None => {
                if !rep.skipped.contains(&"frame provenance") {
                    rep.skipped.push("frame provenance");
                }
            }
            Some(Some(l)) => {
                if v.list != Some(l) {
                    rep.issues.push(Issue::Misplaced {
                        art: f.id.clone(),
                        screen_id,
                    });
                }
            }
            Some(None) => by_pixels.push(&f.id),
        }
    }

    // Art against art and the screen edge: the images' own pixels.
    let masks: Vec<(&Widget, Option<Mask>)> = arts.iter().map(|w| (*w, opaque(w, src))).collect();
    if masks.iter().any(|(_, m)| m.is_none()) {
        rep.skipped.push("covered");
        rep.skipped.push("off screen");
    } else {
        let mut grid = vec![false; 640 * 480];
        for (frame, m) in masks
            .iter()
            .filter(|(w, _)| w.layer == Layer::Frame && by_pixels.contains(&w.id.as_str()))
        {
            let Some((on, _)) = m else { continue };
            grid.iter_mut().for_each(|g| *g = false);
            for &(x, y) in on {
                grid[(y * 640 + x) as usize] = true;
            }
            // Panel art is the backing under the picture by design.
            for (other, om) in masks
                .iter()
                .filter(|(w, _)| !matches!(w.layer, Layer::Frame | Layer::Panel))
            {
                let Some((oon, _)) = om else { continue };
                let n = oon
                    .iter()
                    .filter(|&&(x, y)| grid[(y * 640 + x) as usize])
                    .count();
                if n > rules.max_covered {
                    rep.issues.push(Issue::Covered {
                        art: frame.id.clone(),
                        by: other.id.clone(),
                        pixels: n,
                    });
                }
            }
            for (t, r) in &texts {
                let n = pixels(*r)
                    .filter(|&(x, y)| grid[(y * 640 + x) as usize])
                    .count();
                if n > rules.max_covered {
                    rep.issues.push(Issue::Covered {
                        art: frame.id.clone(),
                        by: t.id.clone(),
                        pixels: n,
                    });
                }
            }
        }
        for (w, m) in &masks {
            if let Some((_, off)) = m
                && *off > 0
            {
                rep.issues.push(Issue::OffScreen {
                    art: w.id.clone(),
                    pixels: *off,
                });
            }
        }
    }

    if let Some(p) = rules.panel {
        for w in arts.iter().filter(|w| w.layer == Layer::Frame) {
            if !inside(w.rect(), p) {
                rep.issues.push(Issue::OutsidePanel { id: w.id.clone() });
            }
        }
        for (id, rule) in crate::ui_kit::dialog::placement(v, src) {
            rep.issues.push(Issue::Placement { id, rule });
        }
    }
    if let Some(parent) = &v.underlay {
        rep.notes.extend(over_opener(&texts, Some(parent), src));
    } else if let Backing::Over(o) = v.backing {
        rep.notes
            .extend(over_opener(&texts, src.opener(&o).as_ref(), src));
    }
    for (name, area_r) in &rules.reserved {
        for w in &shown {
            let r = ink(w, src).unwrap_or(w.rect());
            // A modal covers what is beneath its panel, retail's way.
            if w.layer == Layer::Panel || rules.panel.is_some_and(|p| inside(r, p)) {
                continue;
            }
            if area(intersect(r, *area_r)) > 0 {
                rep.issues.push(Issue::Reserved {
                    id: w.id.clone(),
                    area: name.clone(),
                });
            }
        }
    }

    // Contrast: each text against the view drawn without its texts.
    let backdrop: Canvas = render_view_where(v, src, &|w| w.text().is_none(), false);
    for (w, r) in &texts {
        let Kind::Text { colour, .. } = &w.kind else {
            continue;
        };
        let (mut sum, mut n) = ([0f32; 3], 0f32);
        for (x, y) in pixels(*r) {
            let i = ((y * 640 + x) * 4) as usize;
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f32::from(backdrop.rgba[i + c]);
            }
            n += 1.0;
        }
        if n == 0.0 {
            continue;
        }
        let bg = sum.map(|s| s / n);
        let a = f32::from(w.alpha) / 255.0;
        let fg = [0, 1, 2].map(|c| f32::from(colour[c]) * a + bg[c] * (1.0 - a));
        let (l1, l2) = (luminance(fg), luminance(bg));
        let ratio = (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05);
        if ratio < rules.min_contrast {
            rep.issues.push(Issue::Contrast {
                id: w.id.clone(),
                ratio,
            });
        }
    }

    if rules.needs_legend
        && !texts.iter().any(|(w, _)| {
            w.text()
                .is_some_and(|t| t.chars().any(|c| ('\u{e100}'..='\u{e1ff}').contains(&c)))
        })
    {
        rep.issues.push(Issue::NoLegend);
    }

    if let Some(focus) = &v.focus {
        let mine: Vec<&&Widget> = shown
            .iter()
            .filter(|w| w.id.starts_with(&format!("{focus}.")) || w.id == *focus)
            .collect();
        let on_screen =
            |r: Rect| r.top <= 240 && r.bottom >= -240 && r.left >= -320 && r.right <= 320;
        if !mine
            .iter()
            .any(|w| w.text().is_some() && on_screen(w.rect()))
        {
            rep.issues.push(Issue::FocusHidden { id: focus.clone() });
        } else {
            let alpha_of = |pred: &dyn Fn(&Widget) -> bool| {
                shown
                    .iter()
                    .filter(|w| w.text().is_some() && row_of(&w.id).is_some() && pred(w))
                    .map(|w| w.alpha)
                    .max()
            };
            let focused = alpha_of(&|w| row_of(&w.id) == row_of(focus));
            let others = alpha_of(&|w| row_of(&w.id) != row_of(focus));
            if let (Some(f), Some(o)) = (focused, others)
                && f <= o
            {
                rep.issues
                    .push(Issue::FocusNotBrighter { id: focus.clone() });
            }
        }
    }
    let found = drawn::check(v, src, rules, &rep.issues);
    rep.issues.extend(found);
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_kit::preview::SyntheticSource;
    use crate::ui_kit::spec::{ListPlace, RowSpec};
    use crate::ui_kit::view::{Geometry, view_of};

    fn spec(rows: usize) -> ScreenSpec {
        let mut s = ScreenSpec::new("t", "Title");
        for i in 0..rows {
            s.rows
                .push(RowSpec::value(&format!("Row {i}"), &["On", "Off"], 0));
        }
        s
    }

    fn checked(s: &ScreenSpec) -> Report {
        let v = view_of(s, &Geometry::fallback(s.list), &SyntheticSource, "t");
        check(&v, &SyntheticSource, &Rules::for_spec(s))
    }

    #[test]
    fn a_plain_list_passes_and_says_what_it_could_not_check() {
        let r = checked(&spec(3));
        assert_eq!(r.issues, vec![]);
        assert_eq!(r.skipped, vec!["covered", "off screen"]);
    }

    /// The first skulls page's frame: the Controls bracket kept under a
    /// list moved to the level select's place on another skin.
    #[test]
    fn a_frame_kept_for_a_moved_list_is_misplaced() {
        let mut s = spec(3);
        s.list = ListPlace::Moved {
            skin: 0,
            anchor: [-215, 130],
            bitmaps_left_of: 0,
            visible: 0,
        };
        let r = checked(&s);
        assert!(
            r.issues
                .iter()
                .any(|i| matches!(i, Issue::Misplaced { art, screen_id: 39 } if art == "frame.0")),
            "{:?}",
            r.issues
        );
        // With the level select's own bracket and none of the Controls art,
        // it passes.
        s.list = ListPlace::Moved {
            skin: 0,
            anchor: [-215, 130],
            bitmaps_left_of: i16::MIN,
            visible: 0,
        };
        s.art = crate::ui_kit::screens::skulls_art()[..1].to_vec();
        assert_eq!(checked(&s).issues, vec![]);
    }

    #[test]
    fn a_long_label_overflows() {
        let mut s = spec(1);
        s.rows[0].label = "x".repeat(50);
        assert!(checked(&s).issues.contains(&Issue::Fit {
            id: "row.0.label".into()
        }));
    }

    #[test]
    fn a_description_over_the_rows_is_found() {
        let mut s = spec(3);
        // A block on the right half, from y 110 down, where rows
        // 1 to 3 are.
        s.description = Some(crate::ui_kit::spec::DescriptionBlock {
            rect: [110, -40, -130, 300],
            font: 1,
            colour: [0.4, 0.6, 0.8],
        });
        s.rows[1].description = Some("Some help".into());
        s.focus = 1;
        let r = checked(&s);
        assert!(
            r.issues
                .iter()
                .any(|i| matches!(i, Issue::OnOtherArt { text, .. } if text == "description")),
            "{:?}",
            r.issues
        );
    }

    #[test]
    fn dim_text_on_its_bar_has_too_little_contrast() {
        let s = spec(3);
        let g = Geometry::fallback(ListPlace::Controls);
        let mut v = view_of(&s, &g, &SyntheticSource, "t");
        for w in v.widgets.iter_mut().filter(|w| w.id == "row.1.label") {
            w.alpha = 30;
        }
        let r = check(&v, &SyntheticSource, &Rules::for_spec(&s));
        assert!(
            r.issues
                .iter()
                .any(|i| matches!(i, Issue::Contrast { id, .. } if id == "row.1.label"))
        );
    }

    #[test]
    fn left_and_right_need_a_legend() {
        let mut s = spec(2);
        s.inputs = vec![Input::Up, Input::Down, Input::Left, Input::Right];
        assert!(checked(&s).issues.contains(&Issue::NoLegend));
        s.inputs = vec![Input::Up, Input::Down, Input::A, Input::B];
        assert!(!checked(&s).issues.contains(&Issue::NoLegend));
    }

    #[test]
    fn text_past_the_safe_area_and_a_dull_focus_are_found() {
        let s = spec(2);
        let g = Geometry::fallback(ListPlace::Controls);
        let mut v = view_of(&s, &g, &SyntheticSource, "t");
        for w in v.widgets.iter_mut() {
            if w.id == "title" {
                w.rect = [235, -310, 211, 0];
            }
            if w.text().is_some() && w.id.starts_with("row.") {
                w.alpha = 255;
            }
        }
        let r = check(&v, &SyntheticSource, &Rules::for_spec(&s));
        assert!(r.issues.contains(&Issue::Unsafe { id: "title".into() }));
        assert!(
            r.issues
                .contains(&Issue::FocusNotBrighter { id: "row.0".into() })
        );
    }

    #[test]
    fn widget_bounds_fail_even_when_ink_fits() {
        let s = spec(1);
        let mut v = view_of(&s, &Geometry::fallback(s.list), &SyntheticSource, "t");
        let title = v.widgets.iter_mut().find(|w| w.id == "title").unwrap();
        title.rect[3] = SAFE.right + 1;
        let row = v.widgets.iter_mut().find(|w| w.id == "row.0.art.0").unwrap();
        row.rect[2] = SAFE.bottom - 1;
        let rules = Rules {
            panel: Some(Rect { right: 260, ..SAFE }),
            ..Rules::default()
        };
        let issues = check_bounds(&v, &SyntheticSource, &rules);
        for id in ["title", "row.0.art.0"] {
            assert!(issues.contains(&Issue::Unsafe { id: id.into() }));
            assert!(issues.contains(&Issue::OutsidePanel { id: id.into() }));
        }
        assert!(!issues.iter().any(|i| matches!(i, Issue::Fit { .. })));
    }

    /// A source whose every art is a solid square of its declared size,
    /// from a screen without a list.
    struct Solid;
    impl Metrics for Solid {
        fn width(&self, f: i16, t: &str) -> i32 {
            crate::ui_kit::view::Synthetic.width(f, t)
        }
        fn line_height(&self, f: i16) -> i32 {
            crate::ui_kit::view::Synthetic.line_height(f)
        }
    }
    impl Source for Solid {
        fn art(&self, _a: &Art) -> Option<crate::ui_kit::preview::Image> {
            Some(crate::ui_kit::preview::Image {
                width: 20,
                height: 20,
                rgba: [255u8; 4].repeat(400),
            })
        }
        fn backing(&self, _c: &mut Canvas, _b: crate::ui_kit::view::Backing) {}
        fn backdrop(&self, _c: &mut Canvas) {}
        fn text(&self, _: &mut Canvas, _: i16, _: &str, _: Rect, _: Justify, _: [u8; 3], _: u8) {}
        fn list_of(&self, _: i16, _: u16) -> Option<Option<crate::ui_kit::view::ListAt>> {
            Some(None)
        }
    }

    fn square(id: &str, layer: Layer, x: i16, y: i16) -> Widget {
        Widget {
            id: id.into(),
            rect: [y, x, y - 20, x + 20],
            layer,
            alpha: 255,
            kind: Kind::Art {
                art: Art::Screen {
                    screen_id: 1,
                    pane: 0,
                    index: 0,
                    image: 0,
                },
                size: [20, 20],
            },
        }
    }

    #[test]
    fn art_past_the_edge_and_art_covered_by_a_row_are_found() {
        let v = View {
            screen: "t".into(),
            state: "s".into(),
            backing: crate::ui_kit::view::Backing::None,
            underlay: None,
            widgets: vec![
                square("panel", Layer::Panel, 0, 0),
                square("frame.0", Layer::Frame, 0, 0),
                square("row.0.art.0", Layer::Under, 10, 0),
                square("frame.1", Layer::Frame, 310, 100),
            ],
            focus: None,
            list: None,
        };
        let r = check(&v, &Solid, &Rules::default());
        assert!(r.skipped.is_empty());
        assert!(
            !r.issues
                .iter()
                .any(|i| matches!(i, Issue::Covered { by, .. } if by == "panel"))
        );
        assert!(r.issues.contains(&Issue::Covered {
            art: "frame.0".into(),
            by: "row.0.art.0".into(),
            pixels: 200,
        }));
        assert!(r.issues.contains(&Issue::OffScreen {
            art: "frame.1".into(),
            pixels: 200,
        }));
    }

    /// A dialog text over a text of its opener is flagged, never failed;
    /// one clear of them is not.
    #[test]
    fn a_dialog_text_over_its_openers_text_is_a_note() {
        use crate::ui_kit::view::{Justify, Opener};
        let text = |id: &str, rect: [i16; 4]| Widget {
            id: id.into(),
            rect,
            layer: Layer::Content,
            alpha: 255,
            kind: Kind::Text {
                text: "Enter the code".into(),
                font: 1,
                caption_scale: None,
                justify: Justify::Left,
                colour: [255, 255, 255],
            },
        };
        let view = |w: Widget| View {
            screen: "t".into(),
            state: "s".into(),
            backing: Backing::Over(Opener::MAIN_MENU),
            underlay: None,
            widgets: vec![w],
            focus: None,
            list: None,
        };
        // The synthetic opener's rows sit from x -240, 30 apart from y 117;
        // Xbox Live is row 1.
        let over = check(
            &view(text("body", [90, -243, 70, 255])),
            &SyntheticSource,
            &Rules::default(),
        );
        assert_eq!(
            over.notes,
            [Note::OverOpener {
                id: "body".into(),
                opener: "opener.row.1.label".into(),
                text: "Xbox Live".into(),
            }]
        );
        assert!(
            !over.issues.iter().any(|i| i.to_string().contains("opener")),
            "a note, not an issue"
        );
        let clear = check(
            &view(text("body", [90, 0, 70, 255])),
            &SyntheticSource,
            &Rules::default(),
        );
        assert_eq!(clear.notes, []);
        let none = View {
            backing: Backing::None,
            ..view(text("body", [90, -243, 70, 255]))
        };
        assert_eq!(check(&none, &SyntheticSource, &Rules::default()).notes, []);
    }
}
