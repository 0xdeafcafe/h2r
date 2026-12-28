//! Every finding for one screen state in one list: the spec checks against
//! the disc, the content checks, the layout checks (those on what was
//! drawn included) and the consistency rules that read one view
//! (docs/extensions/game/ui-builder.md "The checks"). `h2 ui preview` prints it, and
//! the editor's UI Screens counts and lists it.
//!
//! A finding says where it is, how far past what, and what would mend it,
//! so a tool draws it over the picture and offers the mend. A mend is
//! offered only when it was tried here and leaves the piece clear of the
//! edges and of everything else.

use std::fmt;

use anyhow::Result;
use serde::Serialize;

use tags::ui::Rect;

use crate::ui_kit::data::{self, ScreenDoc};
use crate::ui_kit::input::Glyph;
use crate::ui_kit::layout::{self, Issue, Rules, area, ink, inside, intersect, row_of};
use crate::ui_kit::preview::{self, Source, words::Fault};
use crate::ui_kit::spec::{self, ScreenSpec};
use crate::ui_kit::view::{Art, Justify, Kind, Layer, View, Widget};
use crate::ui_kit::views::OptionValue;

/// An edge of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Top,
    Left,
    Bottom,
    Right,
}

/// How far a piece is past what holds it, or into what it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Past {
    pub side: Side,
    /// In UI units, a pixel each at 640 by 480.
    pub by: i32,
}

/// A change that mends a finding. A rectangle is `top, left, bottom, right`,
/// the piece's whole new place.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Mend {
    /// Break its words over more lines: its place has the height.
    Wrap { piece: String },
    /// A smaller place, which still holds what is in it.
    Shrink { piece: String, rect: [i16; 4] },
    Move { piece: String, rect: [i16; 4] },
    /// Set option `name` of the screen's view.
    Option { name: String, value: String },
    /// Fewer or shorter words.
    Words { piece: String },
}

impl Mend {
    /// What a button for it says.
    pub fn text(&self) -> String {
        match self {
            Mend::Wrap { piece } => format!("Break {piece} over more lines"),
            Mend::Shrink { piece, rect: [t, l, b, r] } => format!("Make {piece} {} by {}", r - l, t - b),
            Mend::Move { piece, rect: [t, l, ..] } => format!("Move {piece} to {l}, {t}"),
            Mend::Option { name, value } => format!("Set {name} to {value}"),
            Mend::Words { piece } => format!("Shorten the words of {piece}"),
        }
    }
}

/// One finding.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Found {
    /// Which checks found it: `check` (the spec against the disc),
    /// `content`, `layout`, `words` or `consistency`.
    pub check: &'static str,
    /// Its kind or rule (`panel_shared`, `button`, `cut_off`).
    pub kind: String,
    /// The widgets it names.
    pub ids: Vec<String>,
    pub text: String,
    /// The part that is wrong, `top, left, bottom, right` in UI units, when
    /// it has a place.
    pub at: Option<[i16; 4]>,
    pub past: Option<Past>,
    /// What would mend it, the best first.
    pub mends: Vec<Mend>,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.check, self.text)
    }
}

/// What one state's checks found.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StateReport {
    pub findings: Vec<Found>,
    /// Flagged, never failed ([`layout::Note`]).
    pub notes: Vec<String>,
    /// Layout checks the source could not run (no art without the disc).
    pub skipped: Vec<&'static str>,
}

/// Spec `spec` drawn as `view` from `from`, checked.
pub fn of_state(from: &preview::From<'_>, spec: &ScreenSpec, view: &View) -> Result<StateReport> {
    let src = from.source();
    let mut findings = Vec::new();
    if let preview::From::Disc(d) = from {
        findings.extend(d.check(spec)?.into_iter().map(|f| Found {
            check: "check",
            kind: "spec".into(),
            text: f.to_string(),
            ..Found::default()
        }));
    }
    let doc = data::screen(&view.screen).filter(|d| d.view.is_some());
    let on = On { view, src, rules: Rules::for_spec(spec), doc: doc.as_deref() };
    let at = |id: &str| view.widget(id).map(|w| w.rect);
    findings.extend(
        crate::ui_kit::content::check_with_source(spec, view, src)
            .into_iter()
            .map(|f| Found {
                check: "content",
                kind: f.kind.into(),
                text: f.to_string(),
                at: at(&f.id),
                ids: vec![f.id],
                ..Found::default()
            }),
    );
    let drawn = on.report(preview::words::faults(view, src, None));
    findings.extend(drawn.findings);
    findings.extend(on.no_way_back());
    findings.extend(
        crate::ui_kit::consistency::view_findings(spec, view)
            .into_iter()
            .map(|f| Found {
                check: "consistency",
                kind: f.rule.into(),
                at: f.ids.first().and_then(|id| at(id)),
                ids: f.ids,
                text: f.text,
                ..Found::default()
            }),
    );
    Ok(StateReport { findings, ..drawn })
}

/// `view` alone, checked: for a screen with no spec of ours, as the game's
/// own are in each language ([`preview::Disc::retail_view`]). `faults` are
/// the texts it does not draw whole ([`preview::Disc::faults`]), which only
/// the caller can tell: the game breaks its own screens' lines, not ours.
pub fn of_view(view: &View, src: &dyn Source, rules: Rules, faults: Vec<Fault>) -> StateReport {
    On { view, src, rules, doc: None }.report(faults)
}

/// A view being checked.
struct On<'a> {
    view: &'a View,
    src: &'a dyn Source,
    rules: Rules,
    /// Its doc, when it is on a view that places its pieces.
    doc: Option<&'a ScreenDoc>,
}

fn four(r: Rect) -> [i16; 4] {
    [r.top, r.left, r.bottom, r.right]
}

fn shifted(r: Rect, [dx, dy]: [i32; 2]) -> Rect {
    let to = |v: i16, by: i32| (i32::from(v) + by) as i16;
    Rect { top: to(r.top, dy), left: to(r.left, dx), bottom: to(r.bottom, dy), right: to(r.right, dx) }
}

/// How far `r` is past `outer` on each side, the furthest first; none when it
/// is inside.
fn past(r: Rect, outer: Rect) -> Option<Past> {
    let d = |a: i16, b: i16| i32::from(a) - i32::from(b);
    [
        (Side::Top, d(r.top, outer.top)),
        (Side::Left, d(outer.left, r.left)),
        (Side::Bottom, d(outer.bottom, r.bottom)),
        (Side::Right, d(r.right, outer.right)),
    ]
    .into_iter()
    .map(|(side, by)| Past { side, by })
    .filter(|p| p.by > 0)
    .max_by_key(|p| p.by)
}

/// How far `r` reaches into `other`: from the side it takes the least to
/// clear it by.
fn into(r: Rect, other: Rect) -> Option<Past> {
    if area(intersect(r, other)) <= 0 {
        return None;
    }
    let d = |a: i16, b: i16| i32::from(a) - i32::from(b);
    [
        (Side::Bottom, d(other.top, r.bottom)),
        (Side::Top, d(r.top, other.bottom)),
        (Side::Right, d(r.right, other.left)),
        (Side::Left, d(other.right, r.left)),
    ]
    .into_iter()
    .map(|(side, by)| Past { side, by })
    .min_by_key(|p| p.by)
}

/// The screen's edge.
const SCREEN: Rect = Rect { top: 240, left: -320, bottom: -240, right: 320 };

impl On<'_> {
    fn widget(&self, id: &str) -> Option<&Widget> {
        self.view.widgets.iter().find(|w| w.id == id)
    }

    /// Whether a doc places the piece by hand: not a row's, and not one its
    /// view places.
    fn placed_by_hand(&self, id: &str) -> bool {
        let views = |d: &ScreenDoc| d.placed.as_ref().is_some_and(|p| p.piece_named(id).is_some()) && d.part_of(id).is_none();
        row_of(id).is_none() && !self.doc.is_some_and(views)
    }

    /// What `w` draws when its place is `to`.
    fn drawn_at(&self, w: &Widget, to: Rect) -> Rect {
        let there = Widget { rect: four(to), ..w.clone() };
        ink(&there, self.src).unwrap_or(to)
    }

    /// Whether `w` at `to` is inside every edge and clear of everything else.
    fn clear(&self, w: &Widget, to: Rect) -> bool {
        if !inside(to, self.rules.safe) || self.rules.panel.is_some_and(|p| !inside(to, p)) {
            return false;
        }
        let drawn = self.drawn_at(w, to);
        if !inside(drawn, to) || self.rules.reserved.iter().any(|(_, r)| area(intersect(drawn, *r)) > 0) {
            return false;
        }
        self.view.widgets.iter().filter(|o| o.alpha > 0 && o.id != w.id).all(|o| {
            let theirs = match &o.kind {
                Kind::Text { .. } => ink(o, self.src),
                // A panel or a frame is what a text sits on.
                _ if o.layer == Layer::Under => Some(o.rect()),
                _ => None,
            };
            theirs.is_none_or(|r| area(intersect(drawn, r)) <= 0)
        })
    }

    /// The shortest move of `id` that clears it; when none does, a smaller
    /// place, if what it draws needs no more; else nothing.
    fn moves(&self, id: &str, by: impl IntoIterator<Item = [i32; 2]>, smaller: Option<Rect>) -> Vec<Mend> {
        let Some(w) = self.widget(id).filter(|_| self.placed_by_hand(id)) else { return Vec::new() };
        let mut by: Vec<_> = by.into_iter().filter(|d| *d != [0, 0]).collect();
        by.sort_by_key(|[x, y]| x.abs() + y.abs());
        let piece = id.to_owned();
        if let Some(r) = by.into_iter().map(|d| shifted(w.rect(), d)).find(|r| self.clear(w, *r)) {
            return vec![Mend::Move { piece, rect: four(r) }];
        }
        smaller
            .filter(|r| w.text().is_some() && inside(self.drawn_at(w, *r), *r) && self.clear(w, *r))
            .map(|r| Mend::Shrink { piece, rect: four(r) })
            .into_iter()
            .collect()
    }

    /// Mends for a piece that is past `outer`: a move back in, or a place cut
    /// to it.
    fn back_in(&self, id: &str, outer: Rect) -> Vec<Mend> {
        let Some(r) = self.widget(id).map(Widget::rect) else { return Vec::new() };
        let over = |a: i16, b: i16| (i32::from(a) - i32::from(b)).max(0);
        let by = [
            over(outer.left, r.left) - over(r.right, outer.right),
            over(outer.bottom, r.bottom) - over(r.top, outer.top),
        ];
        self.moves(id, [by], Some(intersect(r, outer)))
    }

    /// Mends for two pieces that meet: either moved off the other.
    fn apart(&self, a: &str, b: &str) -> Vec<Mend> {
        let ink_of = |id: &str| self.widget(id).map(|w| ink(w, self.src).unwrap_or(w.rect()));
        let (Some(ra), Some(rb)) = (ink_of(a), ink_of(b)) else { return Vec::new() };
        let off = |r: Rect, o: Rect| {
            let d = |p: i16, q: i16| i32::from(p) - i32::from(q);
            [[0, d(o.top, r.bottom)], [0, d(o.bottom, r.top)], [d(o.right, r.left), 0], [d(o.left, r.right), 0]]
        };
        let mut out = self.moves(a, off(ra, rb), None);
        out.extend(self.moves(b, off(rb, ra), None));
        out
    }

    /// The size the piece's picture is.
    fn picture(&self, w: &Widget) -> Option<[i16; 2]> {
        let Kind::Art { art, .. } = &w.kind else { return None };
        // A fill has no size of its own, and a level's picture is fitted.
        if matches!(art, Art::Solid { .. } | Art::Level { .. }) {
            return None;
        }
        self.src.art(art).map(|i| [i.width as i16, i.height as i16])
    }

    /// A place of its picture's own size, from the same corner.
    fn own_size(&self, id: &str) -> Vec<Mend> {
        let Some(w) = self.widget(id).filter(|_| self.placed_by_hand(id)) else { return Vec::new() };
        let Some([wide, tall]) = self.picture(w) else { return Vec::new() };
        let r = w.rect();
        let to = Rect { bottom: r.top - tall, right: r.left + wide, ..r };
        let fits = inside(to, SCREEN) && self.rules.panel.is_none_or(|p| inside(to, p));
        fits.then(|| Mend::Move { piece: id.into(), rect: four(to) }).into_iter().collect()
    }

    fn report(&self, faults: Vec<Fault>) -> StateReport {
        let r = layout::check(self.view, self.src, &self.rules);
        // A text that is not drawn whole says by how much, in place of the
        // check that it fits.
        let said = |i: &Issue| matches!(i, Issue::Fit { id } if faults.iter().any(|f| f.piece == *id && f.past != [0, 0]));
        let mut findings: Vec<Found> = r.issues.iter().filter(|i| !said(i)).map(|i| self.issue(i)).collect();
        findings.extend(faults.iter().flat_map(|f| self.fault(f)));
        let named = |kind: &str, id: &str, all: &[Found]| all.iter().any(|f| f.kind == kind && f.ids.iter().any(|i| i == id));
        for f in self.frames_over_frames().into_iter().chain(self.soft()) {
            let id = f.ids[0].as_str();
            if !named("drawn_outside", id, &findings) && !named("off_screen", id, &findings) {
                findings.push(f);
            }
        }
        StateReport {
            findings,
            notes: r.notes.iter().map(ToString::to_string).collect(),
            skipped: r.skipped,
        }
    }

    fn issue(&self, i: &Issue) -> Found {
        let rect = |id: &str| self.widget(id).map(Widget::rect);
        let inked = |id: &str| self.widget(id).map(|w| ink(w, self.src).unwrap_or(w.rect()));
        let (mut at, mut far, mut mends) = (None, None, Vec::new());
        let mut out_of = |id: &str, outer: Option<Rect>| {
            at = rect(id);
            if let (Some(r), Some(outer)) = (at, outer) {
                far = past(r, outer);
                mends = self.back_in(id, outer);
            }
        };
        match i {
            Issue::Unsafe { id } => out_of(id, Some(self.rules.safe)),
            Issue::OutsidePanel { id } => out_of(id, self.rules.panel),
            Issue::OutsideContainer { id, container } => out_of(id, rect(container)),
            Issue::OffScreen { art, .. } => out_of(art, Some(SCREEN)),
            Issue::TextOverlap { a, b } | Issue::OnOtherArt { text: a, art: b } | Issue::OnDrawn { text: a, on: b, .. } => {
                if let (Some(ra), Some(rb)) = (inked(a), inked(b)) {
                    far = into(ra, rb);
                    at = far.map(|_| intersect(ra, rb)).or(Some(ra));
                }
                mends = self.apart(a, b);
            }
            Issue::Covered { art, by, .. } => {
                if let (Some(ra), Some(rb)) = (inked(by), rect(art)) {
                    far = into(ra, rb);
                    at = far.map(|_| intersect(ra, rb)).or(Some(rb));
                }
                mends = self.apart(by, art);
            }
            Issue::Reserved { id, area: name } => {
                let kept = self.rules.reserved.iter().find(|(n, _)| n == name).map(|(_, r)| *r);
                if let (Some(r), Some(kept)) = (inked(id), kept) {
                    far = into(r, kept);
                    at = Some(intersect(r, kept));
                    let d = |p: i16, q: i16| i32::from(p) - i32::from(q);
                    let off = [
                        [0, d(kept.top, r.bottom)],
                        [0, d(kept.bottom, r.top)],
                        [d(kept.right, r.left), 0],
                        [d(kept.left, r.right), 0],
                    ];
                    mends = self.moves(id, off, None);
                }
            }
            Issue::DrawnOutside { id, by } => {
                at = rect(id);
                let size = self.widget(id).and_then(|w| self.picture(w));
                let side = match (at, size) {
                    (Some(r), Some([wide, tall])) if i32::from(tall) - r.height() > i32::from(wide) - r.width() => Side::Bottom,
                    _ => Side::Right,
                };
                far = Some(Past { side, by: *by });
                mends = self.own_size(id);
            }
            Issue::Fit { id } => {
                at = rect(id);
                mends = vec![Mend::Words { piece: id.clone() }];
            }
            Issue::Misplaced { art, .. } => at = rect(art),
            Issue::PanelShared { panel, .. } => at = rect(panel),
            Issue::Placement { id, .. }
            | Issue::Contrast { id, .. }
            | Issue::FocusHidden { id }
            | Issue::FocusNotBrighter { id } => at = inked(id),
            Issue::NoLegend | Issue::CoversUnder { .. } => {}
        }
        Found {
            check: "layout",
            kind: i.kind(),
            ids: i.ids().into_iter().map(String::from).collect(),
            text: i.to_string(),
            at: at.map(four),
            past: far,
            mends,
        }
    }

    /// A text cut off, and one its font cannot draw.
    fn fault(&self, f: &Fault) -> Vec<Found> {
        let Some(w) = self.widget(&f.piece) else { return Vec::new() };
        let Kind::Text { text, font, justify, caption_scale, .. } = &w.kind else { return Vec::new() };
        let found = |kind: &str, text: String| Found {
            check: "words",
            kind: kind.into(),
            ids: vec![f.piece.clone()],
            text: format!("{}: {text}", f.piece),
            at: Some(w.rect),
            ..Found::default()
        };
        let mut out = Vec::new();
        let [across, down] = f.past;
        if f.past != [0, 0] {
            let r = w.rect();
            let room = |n: i32| (n as f32 / caption_scale.unwrap_or(1.0)).ceil() as i32;
            let lines = |wide: i32| spec::wrap(&text.replace('\n', " "), room(wide), &|t| self.src.width(*font, t));
            let whole = |r: Rect| {
                let lines = lines(r.width());
                lines.iter().all(|l| self.src.width(*font, l) <= room(r.width()))
                    && lines.len() as i32 * self.src.line_height(*font) <= room(r.height())
            };
            let mut mends = Vec::new();
            if across > 0 && whole(r) {
                mends.push(Mend::Wrap { piece: f.piece.clone() });
            }
            mends.extend(self.other_options(&f.piece, &whole));
            mends.push(Mend::Words { piece: f.piece.clone() });
            let past = if across > 0 {
                let side = if *justify == Justify::Right { Side::Left } else { Side::Right };
                Past { side, by: across }
            } else {
                Past { side: Side::Bottom, by: down }
            };
            let said = Fault { missing: Vec::new(), ..f.clone() }.text();
            out.push(Found { past: Some(past), mends, ..found("cut_off", said) });
        }
        if !f.missing.is_empty() {
            let said = Fault { past: [0, 0], ..f.clone() }.text();
            out.push(Found { mends: vec![Mend::Words { piece: f.piece.clone() }], ..found("no_glyph", said) });
        }
        out
    }

    /// The options of the screen's view that give `piece` a place its words
    /// are `whole` in.
    fn other_options(&self, piece: &str, whole: &dyn Fn(Rect) -> bool) -> Vec<Mend> {
        let Some(doc) = self.doc else { return Vec::new() };
        let Some(view) = doc.view.as_deref().and_then(crate::ui_kit::views::named) else { return Vec::new() };
        let mut out = Vec::new();
        for option in view.options {
            let crate::ui_kit::views::Values::Choice(values) = &option.values else { continue };
            for (value, _) in *values {
                let Ok(other) = doc.with_option(option.name, Some(OptionValue::Choice((*value).to_owned()))) else { continue };
                let Some([top, left, bottom, right]) = other.placed.as_ref().and_then(|p| p.rect(piece)) else { continue };
                let place = Rect { top, left, bottom, right };
                if self.widget(piece).is_some_and(|w| w.rect() != place) && whole(place) {
                    out.push(Mend::Option { name: option.name.to_owned(), value: (*value).to_owned() });
                }
            }
        }
        out
    }

    /// One picture over another that is neither its backing nor beside it on
    /// the same screen of the game's.
    fn frames_over_frames(&self) -> Vec<Found> {
        let of = |w: &Widget| match &w.kind {
            Kind::Art { art: Art::Screen { screen_id, pane, .. }, .. } => Some((*screen_id, *pane)),
            _ => None,
        };
        let frames: Vec<(&Widget, Vec<(u32, u32)>)> = self
            .view
            .widgets
            .iter()
            .filter(|w| w.alpha > 0 && w.layer == Layer::Frame)
            .filter_map(|w| Some((w, layout::opaque(w, self.src)?.0)))
            .collect();
        let mut out = Vec::new();
        for (i, (a, pa)) in frames.iter().enumerate() {
            for (b, pb) in &frames[i + 1..] {
                let (ra, rb) = (a.rect(), b.rect());
                // A picture within a panel sits on it.
                if (of(a).is_some() && of(a) == of(b)) || inside(ra, rb) || inside(rb, ra) {
                    continue;
                }
                let theirs: std::collections::HashSet<_> = pb.iter().collect();
                let n = pa.iter().filter(|p| theirs.contains(p)).count();
                if n > self.rules.max_covered {
                    out.push(Found {
                        check: "layout",
                        kind: "frames_overlap".into(),
                        ids: vec![b.id.clone(), a.id.clone()],
                        text: format!("{} covers {n} pixels of {}", b.id, a.id),
                        at: Some(four(intersect(ra, rb))),
                        past: into(rb, ra),
                        mends: self.apart(&b.id, &a.id),
                    });
                }
            }
        }
        out
    }

    /// Pictures drawn at a size that is not their own.
    fn soft(&self) -> Vec<Found> {
        let mut out = Vec::new();
        for w in self.view.widgets.iter().filter(|w| w.alpha > 0 && w.layer == Layer::Frame) {
            let Some([wide, tall]) = self.picture(w) else { continue };
            let r = w.rect();
            let (dw, dh) = (r.width() - i32::from(wide), r.height() - i32::from(tall));
            if dw.abs().max(dh.abs()) <= 1 {
                continue;
            }
            out.push(Found {
                check: "layout",
                kind: "soft".into(),
                ids: vec![w.id.clone()],
                text: format!("{}: its picture is {wide} by {tall}, its place {} by {}: it goes soft, or leaves a gap", w.id, r.width(), r.height()),
                at: Some(w.rect),
                past: None,
                mends: self.own_size(&w.id),
            });
        }
        out
    }

    /// A legend that says nothing of how to leave. A dialog of words alone
    /// is left with A.
    fn no_way_back(&self) -> Option<Found> {
        let legend = self.widget("legend").filter(|w| w.alpha > 0)?;
        let text = legend.text().filter(|t| !t.is_empty())?;
        let has = |g: Glyph| text.contains(g.char());
        let any = |on: &dyn Fn(&Widget) -> bool| self.view.widgets.iter().any(on);
        let words_alone = any(&|w| w.layer == Layer::Panel) && !any(&|w| w.id.starts_with("row.") || w.id.starts_with("cell."));
        let left = has(Glyph::B) || (words_alone && has(Glyph::A));
        (!left).then(|| Found {
            check: "layout",
            kind: "no_back".into(),
            ids: vec!["legend".into()],
            text: "legend: no B, so nobody knows how to leave".into(),
            at: Some(legend.rect),
            ..Found::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clean screen has nothing; a text drawn off the title-safe area has
    /// a layout finding, named by check and kind, in the same list.
    #[test]
    fn a_states_findings_come_in_one_list() {
        use crate::ui_kit::view::{Justify, Kind, Layer, Widget};
        let from = preview::From::Synthetic;
        let clean = crate::ui_kit::screens::states("kit.example").unwrap();
        let (name, spec) = &clean[0];
        let v = from.view(spec, name).unwrap();
        let r = of_state(&from, spec, &v).unwrap();
        assert!(r.findings.is_empty(), "{:?}", r.findings);
        assert_eq!(r.skipped, ["covered", "off screen"]);

        let mut faulty = v.clone();
        faulty.widgets.push(Widget {
            id: "stray".into(),
            rect: [236, -310, 220, -200],
            layer: Layer::Content,
            alpha: 255,
            kind: Kind::Text {
                text: "Stray".into(),
                font: 1,
                caption_scale: None,
                justify: Justify::Left,
                colour: [255, 255, 255],
            },
        });
        let r = of_state(&from, spec, &faulty).unwrap();
        assert!(
            r.findings.iter().any(|x| x.check == "layout" && x.ids == ["stray"]),
            "{:?}",
            r.findings
        );
        assert!(r.findings.iter().all(|x| x.to_string().starts_with(x.check)));
    }

    fn text(id: &str, rect: [i16; 4], text: &str) -> Widget {
        let kind = Kind::Text { text: text.into(), font: 1, caption_scale: None, justify: Justify::Left, colour: [255; 3] };
        Widget { id: id.into(), rect, layer: Layer::Content, alpha: 255, kind }
    }

    /// The findings of a view of `widgets` alone, which nothing draws the
    /// art of.
    fn found(widgets: Vec<Widget>) -> Vec<Found> {
        let view = View {
            screen: "t".into(),
            state: "s".into(),
            backing: crate::ui_kit::view::Backing::None,
            underlay: None,
            widgets,
            focus: None,
            list: None,
        };
        let src = &preview::SyntheticSource;
        let faults = preview::words::faults(&view, src, None);
        of_view(&view, src, Rules::default(), faults).findings
    }

    fn of<'a>(found: &'a [Found], kind: &str) -> &'a Found {
        found.iter().find(|f| f.kind == kind).unwrap_or_else(|| panic!("no {kind}: {found:?}"))
    }

    /// Off the safe area by a side, with a move that brings it back; none is
    /// offered where something is in the way.
    #[test]
    fn a_piece_past_an_edge_says_by_how_much_and_moves_back() {
        let stray = text("stray", [100, -310, 80, -200], "Stray");
        let f = found(vec![stray.clone()]);
        let f = of(&f, "unsafe");
        assert_eq!(f.at, Some([100, -310, 80, -200]));
        assert_eq!(f.past, Some(Past { side: Side::Left, by: 38 }));
        assert_eq!(f.mends, [Mend::Move { piece: "stray".into(), rect: [100, -272, 80, -162] }]);
        assert_eq!(f.mends[0].text(), "Move stray to -272, 100");

        let f = found(vec![stray, text("other", [100, -272, 80, -162], "Other")]);
        assert_eq!(of(&f, "unsafe").mends, []);

        // Past both sides no move helps: a smaller place its word fits in.
        let f = found(vec![text("wide", [100, -310, 80, 300], "Wide")]);
        let smaller = Mend::Shrink { piece: "wide".into(), rect: [100, -272, 80, 272] };
        assert_eq!(of(&f, "unsafe").mends, [smaller]);
    }

    #[test]
    fn two_texts_that_meet_say_how_far_and_either_moves_off() {
        // Each is 18 wide and 16 high in the metrics with no disc.
        let f = found(vec![text("a", [100, 0, 80, 60], "One"), text("b", [90, 0, 70, 60], "Two")]);
        let f = of(&f, "text_overlap");
        assert_eq!(f.at, Some([90, 0, 84, 18]));
        assert_eq!(f.past, Some(Past { side: Side::Bottom, by: 6 }));
        assert_eq!(
            f.mends,
            [
                Mend::Move { piece: "a".into(), rect: [106, 0, 86, 60] },
                Mend::Move { piece: "b".into(), rect: [84, 0, 64, 60] },
            ]
        );
    }

    /// A text cut off is one finding, with the wrap that mends it only when
    /// its place has the height.
    #[test]
    fn a_text_cut_off_wraps_when_there_is_room_below() {
        let words = "Ten letters and then some more";
        let short = found(vec![text("t", [100, 0, 84, 90], words)]);
        let f = of(&short, "cut_off");
        assert_eq!(f.past, Some(Past { side: Side::Right, by: 90 }));
        assert_eq!(f.mends, [Mend::Words { piece: "t".into() }]);
        assert!(!short.iter().any(|f| f.kind == "fit"), "{short:?}");
        let tall = found(vec![text("t", [100, 0, 52, 90], words)]);
        assert_eq!(of(&tall, "cut_off").mends[0], Mend::Wrap { piece: "t".into() });
    }

    #[test]
    fn a_legend_with_no_way_back_is_found() {
        let from = preview::From::Synthetic;
        let clean = crate::ui_kit::screens::states("kit.example").unwrap();
        let (name, spec) = &clean[0];
        let mut v = from.view(spec, name).unwrap();
        let legend = v.widgets.iter_mut().find(|w| w.id == "legend").unwrap();
        if let Kind::Text { text, .. } = &mut legend.kind {
            *text = text.replace('\u{e101}', "\u{e103}");
        }
        let r = of_state(&from, spec, &v).unwrap();
        assert!(r.findings.iter().any(|f| f.kind == "no_back"), "{:?}", r.findings);
        // A notice is closed with A; a question with rows is not.
        for (page, wanting) in [("layout.dialog.notice", false), ("layout.dialog.small", true)] {
            let (name, spec) = crate::ui_kit::screens::states(page).unwrap().swap_remove(0);
            let mut v = from.view(&spec, &name).unwrap();
            for w in v.widgets.iter_mut().filter(|w| w.id == "legend") {
                if let Kind::Text { text, .. } = &mut w.kind {
                    *text = format!("{} OK", Glyph::A.char());
                }
            }
            let r = of_state(&from, &spec, &v).unwrap();
            assert_eq!(r.findings.iter().any(|f| f.kind == "no_back"), wanting, "{page}: {:?}", r.findings);
        }
    }
}
