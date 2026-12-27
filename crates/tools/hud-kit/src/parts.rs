//! HUD parts: pieces drawn together under one name, as a number in a pill
//! is (docs/tools/hud-kit/hud-parts.md). A part is a HUD file of its own,
//! `content/ui/hud-parts/<name>.hud.yaml`, whose pieces are named from the
//! part: `counter.pill`, `counter.count`. Put in a HUD as `forge.budget`
//! they are `forge.budget.pill` and `forge.budget.count`, pieces like any
//! other, so the game reads the file as it always has.
//!
//! A HUD does not say which parts it has: [`uses`] finds them by their
//! pieces' names, kinds and places, and says which piece has drifted.

use std::fmt::Write as _;
use std::sync::OnceLock;

use crate::Mode;
use crate::data;
use crate::model::{Anchor, Art, Element, Font, Hud, HudRef, Justify, Kind, Origin, PillPart, Place};
use crate::pieces::{self, quoted};

/// A part.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    /// Its plain name in a list.
    pub words: String,
    /// What it is.
    pub does: String,
    /// Its pieces, the part's corner at 0, 0 of each screen mode.
    pub hud: Hud,
}

/// Where a part goes: HUD pixels from a corner of the frame, or from the
/// next place in the grenade row for a part that sits there. A mode with
/// none does not show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    /// The corner, when it is not the part's own.
    pub anchor: Option<Anchor>,
    pub full: (i16, i16),
    pub half: Option<(i16, i16)>,
    pub quarter: Option<(i16, i16)>,
}

/// A piece that is not where its part has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drift {
    pub piece: &'static str,
    pub mode: Mode,
    /// How far, right and down.
    pub by: (i16, i16),
}

/// A part in a HUD.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub part: String,
    /// The name its pieces start with.
    pub id: String,
    pub pieces: Vec<&'static str>,
    pub drift: Vec<Drift>,
}

/// A HUD that a changed part changes ([`changes`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub hud: String,
    pub before: String,
    /// Its file with the part changed, or why it can't be.
    pub after: Result<String, String>,
}

/// The fields that place a piece, by its mode.
const PLACES: [&str; 3] = ["at.full", "at.half", "at.quarter"];

const FILES: [(&str, &str); 8] = [
    ("counter", include_str!("../../../../content/ui/hud-parts/counter.hud.yaml")),
    ("counter-wide", include_str!("../../../../content/ui/hud-parts/counter-wide.hud.yaml")),
    ("icon-text", include_str!("../../../../content/ui/hud-parts/icon-text.hud.yaml")),
    ("meter", include_str!("../../../../content/ui/hud-parts/meter.hud.yaml")),
    ("line", include_str!("../../../../content/ui/hud-parts/line.hud.yaml")),
    ("message", include_str!("../../../../content/ui/hud-parts/message.hud.yaml")),
    ("prompt", include_str!("../../../../content/ui/hud-parts/prompt.hud.yaml")),
    ("banner", include_str!("../../../../content/ui/hud-parts/banner.hud.yaml")),
];

/// The kit's parts, as they were built in. A checkout's are read from its
/// files with [`Part::parse`]. Panics on a file that does not read: they
/// are ours, and a test reads each.
pub fn builtin() -> &'static [Part] {
    static READ: OnceLock<Vec<Part>> = OnceLock::new();
    READ.get_or_init(|| {
        let read = |(name, yaml): (&str, &str)| Part::parse(name, yaml).unwrap_or_else(|e| panic!("hud-parts/{name}.hud.yaml: {e}"));
        FILES.into_iter().map(read).collect()
    })
}

pub fn named<'a>(parts: &'a [Part], name: &str) -> Option<&'a Part> {
    parts.iter().find(|p| p.name == name)
}

impl Part {
    /// A part's file: a HUD named as the part, its first line
    /// `# <Name>: <what it is>`.
    pub fn parse(name: &str, yaml: &str) -> Result<Part, String> {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(format!("{name:?}: a part's name is small letters, digits and dashes"));
        }
        let head = yaml.lines().next().and_then(|l| l.strip_prefix("# ")).and_then(|l| l.split_once(": "));
        let Some((words, does)) = head.filter(|(words, does)| !words.trim().is_empty() && !does.trim().is_empty()) else {
            return Err("its first line says what it is: # Counter: a number in a pill".into());
        };
        let hud = data::parse(yaml).map_err(|e| e.to_string())?;
        if hud.name != name {
            return Err(format!("it is named {}: write name: {name}", hud.name));
        }
        let part = Part { name: name.into(), words: words.into(), does: does.into(), hud };
        let Some(first) = part.hud.elements.first() else {
            return Err("a part has a piece or more".into());
        };
        let alone = part.hud.elements.len() == 1;
        for e in &part.hud.elements {
            let id = e.id;
            if !id.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')) {
                return Err(format!("{id}: a piece's name starts with the part's: {name}.{id}"));
            }
            match e.kind {
                Kind::Navpoint { .. } | Kind::WorldMark { .. } => {
                    return Err(format!("{id} stands in the world, not on the screen: a part has none"));
                }
                _ if e.kind.is_channel() && !alone => {
                    return Err(format!("{id} is placed by the game: it is a part on its own"));
                }
                _ => {}
            }
            if e.at.anchor != first.at.anchor || in_row(e) != in_row(first) {
                return Err(format!("{id} hangs from another corner than {}: a part has one", first.id));
            }
            if let Some(over) = e.over.filter(|over| part.hud.element(over).is_none()) {
                return Err(format!("{id} is drawn on {over}, which the part does not have"));
            }
        }
        Ok(part)
    }

    /// Its file.
    pub fn to_yaml(&self) -> String {
        let mut out = format!("# {}: {}\nname: {}\nelements:\n", self.words, self.does, self.name);
        for e in &self.hud.elements {
            for line in written(e, None).lines() {
                let _ = writeln!(out, "  {line}");
            }
        }
        out
    }

    /// What piece `id` of the part is called after the part's own name.
    fn rest<'a>(&self, id: &'a str) -> &'a str {
        &id[self.name.len()..]
    }

    /// The part's pieces as those of `id`.
    fn as_pieces_of(&self, id: &str) -> Vec<Element> {
        let own = |piece: &str| data::intern(&format!("{id}{}", self.rest(piece)));
        self.hud.elements.iter().map(|e| Element { id: own(e.id), over: e.over.map(own), ..e.clone() }).collect()
    }
}

/// Placed from the player's grenade row, not from a corner.
fn in_row(e: &Element) -> bool {
    e.at.origin != Origin::Anchor
}

fn plus(a: (i16, i16), b: (i16, i16)) -> (i16, i16) {
    (a.0 + b.0, a.1 + b.1)
}

fn less(a: (i16, i16), b: (i16, i16)) -> (i16, i16) {
    (a.0 - b.0, a.1 - b.1)
}

/// `id`, with a number when pieces of `hud` have it.
fn free(hud: &Hud, id: &str) -> String {
    let taken = |id: &str| hud.elements.iter().any(|e| e.id.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('.')));
    std::iter::once(id.to_string()).chain((2..).map(|n| format!("{id}-{n}"))).find(|id| !taken(id)).unwrap_or_default()
}

/// `yaml` with `part` in it before piece number `n` (past the last, after
/// it), its pieces named from `id`, and the name they were given: a taken
/// one gets a number. Without `at` it goes where its file has it, which is
/// the only place for a part the game places.
pub fn put(yaml: &str, n: usize, part: &Part, id: &str, at: Option<&At>) -> Result<(String, String), String> {
    let hud = data::parse(yaml).map_err(|e| e.to_string())?;
    let id = free(&hud, id);
    let mut made = part.as_pieces_of(&id);
    if let Some(at) = at {
        let first = &part.hud.elements[0];
        if first.kind.is_channel() {
            return Err(format!("the game places a {}: leave its place out", part.name));
        }
        if at.anchor.is_some() && in_row(first) {
            return Err(format!("a {} sits in the grenade row, not in a corner: leave the corner out", part.name));
        }
        let lone = made.len() == 1;
        for e in &mut made {
            e.at.full = plus(e.at.full, at.full);
            e.at.half = e.at.half.zip(at.half).map(|(a, b)| plus(a, b));
            e.at.quarter = e.at.quarter.zip(at.quarter).map(|(a, b)| plus(a, b));
            let Some(anchor) = at.anchor else { continue };
            e.at.anchor = anchor;
            if let (true, Kind::Text { justify, .. }) = (lone, &mut e.kind) {
                *justify = match anchor {
                    Anchor::TopLeft | Anchor::BottomLeft => Justify::Start,
                    Anchor::TopRight | Anchor::BottomRight => Justify::End,
                    Anchor::Centre => Justify::Centre,
                };
            }
        }
    }
    let lines: Vec<String> = made.iter().map(|e| written(e, None)).collect();
    Ok((pieces::put(yaml, n, &lines)?.0, id))
}

/// `yaml` with another of part `u` before piece number `n`, its words and
/// its places as they are, and the name it was given.
pub fn again(yaml: &str, n: usize, u: &Use) -> Result<(String, String), String> {
    let hud = data::parse(yaml).map_err(|e| e.to_string())?;
    let id = free(&hud, &u.id);
    let own = |piece: &'static str| match piece.strip_prefix(u.id.as_str()) {
        Some(rest) if u.pieces.contains(&piece) => data::intern(&format!("{id}{rest}")),
        _ => piece,
    };
    let whys = data::whys(yaml);
    let mut lines = Vec::new();
    for piece in &u.pieces {
        let e = hud.element(piece).ok_or_else(|| format!("the HUD has no {piece}"))?;
        let why = whys.iter().find(|(id, _)| id == e.id).map(|(_, why)| why.as_str());
        lines.push(written(&Element { id: own(e.id), over: e.over.map(own), ..e.clone() }, why));
    }
    Ok((pieces::put(yaml, n, &lines)?.0, id))
}

/// `yaml` with every piece of `u` where its part has it.
pub fn straight(yaml: &str, u: &Use) -> Result<String, String> {
    let hud = data::parse(yaml).map_err(|e| e.to_string())?;
    let mut out = yaml.to_string();
    for d in &u.drift {
        let at = hud.element(d.piece).and_then(|e| e.at.offset(d.mode)).ok_or_else(|| format!("the HUD has no {}", d.piece))?;
        let (x, y) = less(at, d.by);
        out = pieces::set(&out, d.piece, PLACES[d.mode.index()], &format!("[{x}, {y}]"))?;
    }
    Ok(out)
}

/// `yaml` with part `u` moved whole in `mode`.
pub fn moved(yaml: &str, u: &Use, mode: Mode, by: (i16, i16)) -> Result<String, String> {
    let hud = data::parse(yaml).map_err(|e| e.to_string())?;
    let field = PLACES[mode.index()];
    let mut out = yaml.to_string();
    for id in &u.pieces {
        let e = hud.element(id).ok_or_else(|| format!("the HUD has no {id}"))?;
        if e.kind.is_channel() {
            return Err(format!("the game places {id}"));
        }
        if let Some(at) = e.at.offset(mode) {
            let (x, y) = plus(at, by);
            out = pieces::set(&out, id, field, &format!("[{x}, {y}]"))?;
        }
    }
    Ok(out)
}

/// The same kind of piece, whatever its words and, for a part of one piece,
/// whichever way it runs from its place.
fn alike(part: &Kind, own: &Kind, lone: bool) -> bool {
    match (part, own) {
        (Kind::Text { font: a, justify: j, .. }, Kind::Text { font: b, justify: k, .. }) => a == b && (lone || j == k),
        (Kind::Gauge { glyphs: a }, Kind::Gauge { glyphs: b }) => a.size == b.size,
        (Kind::Meter { art: a }, Kind::Meter { art: b })
        | (Kind::Icon { art: a }, Kind::Icon { art: b })
        | (Kind::Pointer { art: a }, Kind::Pointer { art: b }) => a == b,
        (Kind::Gauge { .. } | Kind::Text { .. }, _) => false,
        _ => part.is_channel() && std::mem::discriminant(part) == std::mem::discriminant(own),
    }
}

/// Where the part's corner is in `mode`, by its first piece.
fn corner(part: &Part, first: &Element, mode: Mode) -> Option<(i16, i16)> {
    Some(less(first.at.offset(mode)?, part.hud.elements[0].at.offset(mode)?))
}

/// The use of `part` in `hud` whose first piece is `first`, if it is one.
fn use_at(hud: &Hud, part: &Part, first: &'static str) -> Option<Use> {
    let own = &part.hud.elements;
    let id = first.strip_suffix(part.rest(own[0].id)).filter(|id| !id.is_empty())?;
    let mut found = Vec::new();
    for p in own {
        let e = hud.element(&format!("{id}{}", part.rest(p.id)))?;
        if !alike(&p.kind, &e.kind, own.len() == 1) || (own.len() > 1 && in_row(p) != in_row(e)) {
            return None;
        }
        found.push((p, e));
    }
    let mut drift = Vec::new();
    for mode in Mode::ALL {
        let Some(corner) = corner(part, found[0].1, mode) else { continue };
        for (p, e) in &found {
            if let (Some(has), Some(is)) = (p.at.offset(mode), e.at.offset(mode)) {
                let by = less(is, plus(corner, has));
                if by != (0, 0) {
                    drift.push(Drift { piece: e.id, mode, by });
                }
            }
        }
    }
    Some(Use { part: part.name.clone(), id: id.into(), pieces: found.iter().map(|(_, e)| e.id).collect(), drift })
}

/// The parts of `parts` that `hud` has, in the order of their first pieces.
/// A piece is of one part: of the one it fits best, then the larger one.
pub fn uses(hud: &Hud, parts: &[Part]) -> Vec<Use> {
    let mut all: Vec<Use> = parts.iter().flat_map(|p| hud.elements.iter().filter_map(|e| use_at(hud, p, e.id))).collect();
    all.sort_by_key(|u| (u.pieces.len() == 1, u.drift.len(), std::cmp::Reverse(u.pieces.len())));
    let mut out: Vec<Use> = Vec::new();
    for u in all {
        if !out.iter().any(|o| o.pieces.iter().any(|p| u.pieces.contains(p))) {
            out.push(u);
        }
    }
    out.sort_by_key(|u| hud.elements.iter().position(|e| e.id == u.pieces[0]));
    out
}

/// A part named `name` of the pieces `ids` of a HUD's file, the first of
/// them at its corner.
pub fn part_from(yaml: &str, ids: &[String], name: &str, words: &str, does: &str) -> Result<Part, String> {
    let hud = data::parse(yaml).map_err(|e| e.to_string())?;
    if let Some(id) = ids.iter().find(|id| hud.element(id).is_none()) {
        return Err(format!("{id} is not a piece of {}", hud.name));
    }
    let picked: Vec<&Element> = hud.elements.iter().filter(|e| ids.iter().any(|id| id == e.id)).collect();
    let Some(first) = picked.first() else {
        return Err("pick a piece first".into());
    };
    let mut over = picked.iter().filter_map(|e| Some((e.id, e.over?)));
    if let Some((id, over)) = over.find(|(_, over)| !picked.iter().any(|e| e.id == *over)) {
        return Err(format!("{id} is drawn on {over}: pick that too"));
    }
    // What they are all called: `forge.budget` of `forge.budget.pill` and
    // `forge.budget.count`.
    let mut stem: Vec<&str> = first.id.split('.').collect();
    for e in &picked {
        let same = stem.iter().zip(e.id.split('.')).take_while(|(a, b)| **a == *b).count();
        stem.truncate(same);
    }
    let stem = stem.join(".");
    let own = |id: &str| match id.strip_prefix(stem.as_str()) {
        Some(rest) if !stem.is_empty() => data::intern(&format!("{name}{rest}")),
        _ => data::intern(&format!("{name}.{id}")),
    };
    let at = first.at;
    let elements = picked
        .iter()
        .map(|e| {
            let mut e = Element { id: own(e.id), over: e.over.map(own), ..(*e).clone() };
            if !e.kind.is_channel() {
                e.at.full = less(e.at.full, at.full);
                e.at.half = e.at.half.zip(at.half).map(|(a, b)| less(a, b));
                e.at.quarter = e.at.quarter.zip(at.quarter).map(|(a, b)| less(a, b));
            }
            e
        })
        .collect();
    let one_line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let part = Part { name: name.into(), words: one_line(words), does: one_line(does), hud: Hud { name: data::intern(name), elements } };
    Part::parse(name, &part.to_yaml())
}

/// The HUDs of `files` (a name and its text) that have part `name`.
pub fn used_by(files: &[(&str, &str)], parts: &[Part], name: &str) -> Vec<String> {
    let has = |yaml: &str| data::parse(yaml).is_ok_and(|hud| uses(&hud, parts).iter().any(|u| u.part == name));
    files.iter().filter(|(_, yaml)| has(yaml)).map(|(hud, _)| (*hud).to_string()).collect()
}

/// What `part`, in place of the one of its name in `parts`, makes of each
/// of `files` that has it. Only what differs between the two is changed:
/// a HUD keeps its words and where it has the part.
pub fn changes(files: &[(&str, &str)], parts: &[Part], part: &Part) -> Vec<Change> {
    let Some(was) = named(parts, &part.name) else { return Vec::new() };
    let mut out = Vec::new();
    for (name, yaml) in files {
        let Ok(hud) = data::parse(yaml) else { continue };
        let of_it: Vec<Use> = uses(&hud, parts).into_iter().filter(|u| u.part == part.name).collect();
        if of_it.is_empty() {
            continue;
        }
        let after = of_it.iter().try_fold((*yaml).to_string(), |yaml, u| changed(&yaml, u, was, part));
        if after.as_deref() != Ok(*yaml) {
            out.push(Change { hud: (*name).to_string(), before: (*yaml).to_string(), after });
        }
    }
    out
}

/// `yaml` with its use `u` of `was` made one of `now`.
fn changed(yaml: &str, u: &Use, was: &Part, now: &Part) -> Result<String, String> {
    let hud = data::parse(yaml).map_err(|e| e.to_string())?;
    let first = hud.element(u.pieces[0]).ok_or_else(|| format!("the HUD has no {}", u.pieces[0]))?;
    let place = |at: &Place| {
        let to = |mode: Mode| Some(plus(corner(was, first, mode)?, at.offset(mode)?));
        Place { anchor: first.at.anchor, full: to(Mode::Full).unwrap_or(at.full), half: to(Mode::Half), quarter: to(Mode::Quarter), ..*at }
    };
    let old = was.as_pieces_of(&u.id);
    let new = now.as_pieces_of(&u.id);
    let whys = data::whys(yaml);
    let (mut out, mut added) = (yaml.to_string(), Vec::new());
    for n in &new {
        let o = old.iter().find(|o| o.id == n.id);
        if o == Some(n) {
            continue;
        }
        let mut n = n.clone();
        if !n.kind.is_channel() {
            n.at = place(&n.at);
        }
        let Some(own) = hud.element(n.id) else {
            added.push(written(&n, None));
            continue;
        };
        if o.is_none() {
            return Err(format!("{} is a piece the HUD has already: give the part's another name", n.id));
        }
        match (&mut n.kind, &own.kind) {
            (Kind::Text { longest, justify, .. }, Kind::Text { longest: words, justify: runs, .. }) => {
                *longest = *words;
                if new.len() == 1 {
                    *justify = *runs;
                }
            }
            (Kind::Message { longest }, Kind::Message { longest: words })
            | (Kind::Prompt { longest }, Kind::Prompt { longest: words })
            | (Kind::Training { longest }, Kind::Training { longest: words })
            | (Kind::Banner { longest }, Kind::Banner { longest: words }) => *longest = *words,
            _ => {}
        }
        (n.hide_when_d, n.outside) = (own.hide_when_d, own.outside);
        let why = whys.iter().find(|(id, _)| id == n.id).map(|(_, why)| why.as_str());
        out = pieces::rewrite(&out, n.id, &written(&n, why))?;
    }
    let last = hud.elements.iter().rposition(|e| u.pieces.contains(&e.id)).unwrap_or(hud.elements.len());
    out = pieces::put(&out, last + 1, &added)?.0;
    let gone: Vec<String> = old.iter().filter(|o| !new.iter().any(|n| n.id == o.id)).map(|o| o.id.to_string()).collect();
    if gone.is_empty() { Ok(out) } else { pieces::remove(&out, &gone) }
}

/// Text as a value of the file, a button's or a picture's character by its
/// number.
fn text_of(text: &str) -> String {
    let own = |c: char| matches!(c, '\u{E000}'..='\u{F8FF}');
    quoted(text).chars().map(|c| if own(c) { format!("\\u{:04X}", u32::from(c)) } else { c.to_string() }).collect()
}

fn origin_name(o: Origin) -> &'static str {
    match o {
        Origin::Anchor => "anchor",
        Origin::NextGrenadePill => "next-grenade-pill",
        Origin::NextGrenadeCount => "next-grenade-count",
    }
}

fn art_line(art: &Art) -> String {
    match art {
        Art::StripMeter => "{type: strip-meter}".into(),
        Art::StripMeterEnd(columns) => format!("{{type: strip-meter-end, columns: {columns}}}"),
        Art::WaypointArrow => "{type: waypoint-arrow}".into(),
        Art::NavpointArrow => "{type: navpoint-arrow}".into(),
        Art::GrenadePill(PillPart::Body) => "{type: grenade-pill, part: body}".into(),
        Art::GrenadePill(PillPart::End) => "{type: grenade-pill, part: end}".into(),
        Art::Widget { hud: HudRef::Player, name } => format!("{{type: widget, name: {}}}", quoted(name)),
        Art::Widget { hud: HudRef::Named(hud), name } => format!("{{type: widget, hud: {}, name: {}}}", quoted(hud), quoted(name)),
    }
}

/// `e` as a piece's lines at the left edge, one for each field.
fn written(e: &Element, why: Option<&str>) -> String {
    let mut out = String::new();
    let mut line = |key: &str, value: &str| {
        let _ = writeln!(out, "{}{key}: {value}", if key == "id" { "- " } else { "  " });
    };
    line("id", e.id);
    line("kind", &e.kind.name().replace(' ', "-"));
    if let Some(art) = e.kind.art() {
        line("art", &art_line(&art));
    }
    match &e.kind {
        Kind::Text { font, justify, .. } => {
            line("font", if *font == Font::Lcd { "lcd" } else { "hud" });
            line("justify", match justify {
                Justify::Start => "start",
                Justify::Centre => "centre",
                Justify::End => "end",
            });
        }
        Kind::Gauge { glyphs: g } => {
            line("glyphs", &format!("{{first: {}, steps: {}, size: [{}, {}]}}", g.first, g.steps, g.size.0, g.size.1));
        }
        _ => {}
    }
    if let Some(longest) = e.kind.longest() {
        line("longest", &text_of(longest));
    }
    if !(e.kind.is_channel() && e.at == Place::GAME) {
        let anchor = match e.at.anchor {
            Anchor::TopRight => "top-right",
            Anchor::TopLeft => "top-left",
            Anchor::BottomLeft => "bottom-left",
            Anchor::BottomRight => "bottom-right",
            Anchor::Centre => "centre",
        };
        let mut at = format!("anchor: {anchor}");
        for (key, mode) in [("full", Mode::Full), ("half", Mode::Half), ("quarter", Mode::Quarter)] {
            if let Some((x, y)) = e.at.offset(mode) {
                let _ = write!(at, ", {key}: [{x}, {y}]");
            }
        }
        if e.at.registration != [0.0, 0.0] {
            let _ = write!(at, ", registration: {:?}", e.at.registration);
        }
        if e.at.origin != Origin::Anchor {
            let _ = write!(at, ", origin: {}", origin_name(e.at.origin));
        }
        if let Some(o) = e.at.split_origin {
            let _ = write!(at, ", split_origin: {}", origin_name(o));
        }
        line("at", &format!("{{{at}}}"));
    }
    if let Some(over) = e.over {
        line("over", over);
    }
    if e.hide_when_d != 0 {
        line("hide_when_d", &e.hide_when_d.to_string());
    }
    if e.outside != 0 {
        line("outside", &e.outside.to_string());
    }
    if let Some(why) = why {
        line("why", &quoted(why));
    }
    out
}

#[cfg(test)]
mod tests;
