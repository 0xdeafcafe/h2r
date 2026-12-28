//! What a HUD, a menu or a screen of ours is made of, as one list: the
//! pieces the HUD and menu screen picks, moves and sizes
//! (docs/apps/studio/design/hud-ui.md), and the picture beside the game's
//! own ([`Board`]). A HUD's pieces are its widgets (`super::hud`), those
//! of a package's HUD the entries of its file (`super::package_hud`), a
//! menu's the widgets of its view (`super::ui_screens`).

use std::sync::Arc;

use hud_edit::layout::offset_keys;
use hud_edit::render::Picture as HudPicture;
use hud_edit::shapes::Anchor;
use hud_edit::{Hud, Value, WidgetKey, WidgetKind, checks};

use super::graph::Address;
use super::map_pack::Picture;
use super::menus::places::plain;
use super::package_hud::PackageHudAction;
use super::screen_kit::ui_kit::data::ScreenDoc;
use super::screen_kit::ui_kit::findings::{self, Found};
use super::screen_kit::ui_kit::icons;
use super::screen_kit::ui_kit::preview::{RetailField, inspect, retail_field};
use super::screen_kit::ui_kit::view::{Kind as Drawn, View, Widget};
use super::shell::Doc;
use super::ui_screens::edit::EditAction;
use super::ui_screens::edit::ours;
use super::ui_screens::edit::retail::PANE;
use super::{Action, App, Pick, frame};

/// The size both are laid out at.
pub const SIZE: [f32; 2] = [640.0, 480.0];
/// Half the box of a piece with nothing to draw.
const EMPTY: f32 = 6.0;
/// Why a piece its view places is not moved by hand.
const BY_VIEW: &str = "The view of its screen says where it is. Change the view's options";
/// Words of a text that name it.
const WORDS: usize = 40;

/// What is in front.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Front {
    /// A HUD, by its tag's name.
    Hud(String),
    /// A HUD a package draws over it, by its name.
    Package(String),
    /// One of the game's menus, by its tag's name.
    Menu(String),
    /// A screen of ours.
    Ours(String),
    /// A tag HUDs or menus share, which draws nothing by itself.
    Parts,
}

impl Front {
    /// It is laid out as a HUD: from the corners of its shape of the screen.
    pub fn is_hud(&self) -> bool {
        matches!(self, Self::Hud(_) | Self::Package(_))
    }

    /// It is a menu, the game's or ours.
    pub fn is_menu(&self) -> bool {
        matches!(self, Self::Menu(_) | Self::Ours(_))
    }
}

/// What kind of thing a piece is, in the order the tree has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sort {
    Picture,
    Text,
    Value,
    Button,
    List,
    /// A line the game writes in a place of its own.
    Message,
    /// Something drawn over a place of the level.
    Mark,
}

impl Sort {
    pub const ALL: [Self; 7] = [Self::Picture, Self::Text, Self::Value, Self::Button, Self::List, Self::Message, Self::Mark];

    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Picture => ("Picture", "Pictures"),
            Self::Text => ("Text", "Text"),
            Self::Value => ("Value", "Values"),
            Self::Button => ("Button", "Buttons"),
            Self::List => ("List", "Lists"),
            Self::Message => ("Message", "Messages"),
            Self::Mark => ("Mark", "Marks"),
        }
    }
}

/// One thing that is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// `bitmap:3` of a HUD, `text.0` of a menu.
    pub id: String,
    pub name: String,
    pub sort: Sort,
    /// Its box in pixels: left, top, right, bottom.
    pub at: [f32; 4],
    /// The state draws it.
    pub drawn: bool,
    /// It is not as it was before any edit.
    pub changed: bool,
    /// Why it can't be moved, and why it can't be sized.
    pub stays: Option<&'static str>,
    pub keeps: Option<&'static str>,
    /// The corner it is counted from, and where it is.
    pub held: Option<[[f32; 2]; 2]>,
    /// What it goes with on a window that is not 4:3.
    pub anchor: Anchor,
    /// The words it draws.
    pub text: Option<String>,
    /// What the picture does not show of it.
    pub notes: Vec<String>,
    /// The part or the icon of the kit it is of, which moves and goes as
    /// one, by its id on the screen.
    pub part: Option<String>,
}

/// An edge of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Top,
    Right,
    Bottom,
}

impl Side {
    /// The word the calls use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }
}

/// What puts a check right.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    /// The piece goes in this box.
    Place { piece: String, to: [f32; 4] },
    /// Its words go over more lines.
    Wrap { piece: String },
    /// An option of the view the screen is on.
    Option { name: String, value: String },
    /// Its words are to be made shorter, by whoever writes them.
    Words { piece: String },
}

/// One way to put a check right, tried by the checks before it is offered.
#[derive(Clone, Debug, PartialEq)]
pub struct Mend {
    /// What a button for it says.
    pub words: String,
    pub fix: Fix,
}

/// Something the checks found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Check {
    /// It is likely a fault. One of the game's own as it shipped is none.
    pub warning: bool,
    /// Which check found it: `cut_off`, `text_overlap`.
    pub kind: String,
    pub text: String,
    pub pieces: Vec<String>,
    /// The part of the picture that is wrong, where the first of its pieces
    /// is at 640 by 480: left, top, right, bottom.
    pub at: Option<[f32; 4]>,
    /// How far it is past that side, or into what is there, in pixels.
    pub past: Option<(Side, f32)>,
    /// The best first.
    pub mends: Vec<Mend>,
}

impl Check {
    /// `other` says the same of the same pieces.
    pub fn same(&self, other: &Self) -> bool {
        self.kind == other.kind && self.pieces == other.pieces
    }

    /// It goes on the picture in red: a fault with a place.
    pub fn marked(&self) -> bool {
        self.warning && self.at.is_some()
    }
}

/// A box of the kit's, `top, left, bottom, right` from the middle, in pixels
/// from the top left.
pub(crate) fn from_middle([top, left, bottom, right]: [i16; 4]) -> [f32; 4] {
    let [x, y] = SIZE.map(|v| v * 0.5);
    let [top, left, bottom, right] = [top, left, bottom, right].map(f32::from);
    [x + left, y - top, x + right, y - bottom]
}

/// What the kit's checks found of a menu.
pub(crate) fn of_found(f: &Found) -> Check {
    let side = |side| match side {
        findings::Side::Left => Side::Left,
        findings::Side::Top => Side::Top,
        findings::Side::Right => Side::Right,
        findings::Side::Bottom => Side::Bottom,
    };
    let fix = |mend: &findings::Mend| match mend.clone() {
        findings::Mend::Move { piece, rect } | findings::Mend::Shrink { piece, rect } => Fix::Place { piece, to: from_middle(rect) },
        findings::Mend::Wrap { piece } => Fix::Wrap { piece },
        findings::Mend::Option { name, value } => Fix::Option { name, value },
        findings::Mend::Words { piece } => Fix::Words { piece },
    };
    Check {
        warning: true,
        kind: f.kind.clone(),
        text: f.text.clone(),
        pieces: f.ids.clone(),
        at: f.at.map(from_middle),
        past: f.past.map(|p| (side(p.side), p.by as f32)),
        mends: f.mends.iter().map(|m| Mend { words: m.text(), fix: fix(m) }).collect(),
    }
}

/// What the HUD editor's checks found, its pieces as `named` names them. The
/// ones of the HUDs drawn with it have no name.
pub(crate) fn of_finding(f: &checks::Finding, named: &dyn Fn(usize, WidgetKey) -> Option<String>) -> Check {
    let side = |side| match side {
        checks::Side::Left => Side::Left,
        checks::Side::Top => Side::Top,
        checks::Side::Right => Side::Right,
        checks::Side::Bottom => Side::Bottom,
    };
    let four = |r: hud_edit::place::Rect| [r.x0, r.y0, r.x1, r.y1];
    let mend = |m: &checks::Mend| {
        let checks::Mend::Move { hud, widget, rect } = m;
        Some(Mend { words: m.text(), fix: Fix::Place { piece: named(*hud, *widget)?, to: four(*rect).map(f32::round) } })
    };
    Check {
        warning: f.severity == checks::Severity::Warning,
        kind: f.code.to_owned(),
        text: f.text.clone(),
        pieces: f.widgets.iter().filter_map(|(hud, k)| named(*hud, *k)).collect(),
        at: f.at.map(four),
        past: f.past.map(|p| (side(p.side), p.by)),
        mends: f.mends.iter().filter_map(mend).collect(),
    }
}

/// The HUD keeps text warnings in every language. Disc menus compare
/// the actual words and overruns when building the shot in ui_screens.
pub(crate) fn as_shipped(mut now: Vec<Check>, was: &[Check]) -> Vec<Check> {
    for check in &mut now {
        if !matches!(check.kind.as_str(), "cut_off" | "no_glyph") && was.iter().any(|w| w.same(check)) {
            check.warning = false;
        }
    }
    now
}

/// The name of a HUD's own widget among its pieces.
pub(crate) fn hud_piece(hud: usize, key: WidgetKey) -> Option<String> {
    (hud == 0).then(|| id_of(key))
}

/// What the picture shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Now,
    Before,
    Game,
    Difference,
}

impl Show {
    pub const ALL: [Self; 4] = [Self::Now, Self::Before, Self::Game, Self::Difference];

    pub fn of_game(self) -> bool {
        matches!(self, Self::Game | Self::Difference)
    }
}

/// A picture of the game's, or of how it differs.
#[derive(Clone, Debug)]
pub struct Taken {
    pub picture: Arc<Picture>,
    /// How many of its pixels differ, and of how many.
    pub differs: Option<(u64, u64)>,
    /// The drawing it was taken for.
    pub rev: u64,
}

/// The picture shown, and what the game was asked for.
#[derive(Debug, Default)]
pub struct Board {
    pub show: Show,
    backdrop: backdrop::Backdrop,
    pub(super) level_backdrop: super::hud_level::LevelBackdrop,
    chequer: bool,
    ground: backdrop::Ground,
    /// What was asked, and what came of it.
    taken: Option<(String, Result<Taken, String>)>,
    /// The pictures taken since the start, which name them to the GPU.
    pub count: u64,
    read: Option<((Front, u64), Arc<Vec<Piece>>)>,
}

pub(crate) use backdrop::BackdropPicture;

impl Board {
    /// What the game gave, once it has.
    pub fn taken(&self) -> Option<&Result<Taken, String>> {
        self.taken.as_ref().map(|(_, taken)| taken)
    }
}

/// The widget a HUD's piece is.
pub fn key_of(id: &str) -> Option<WidgetKey> {
    let (kind, index) = id.split_once(':')?;
    let kind = match kind {
        "bitmap" => WidgetKind::Bitmap,
        "text" => WidgetKind::Text,
        _ => return None,
    };
    Some(WidgetKey { kind, index: index.parse().ok()? })
}

pub fn id_of(key: WidgetKey) -> String {
    let kind = match key.kind {
        WidgetKind::Bitmap => "bitmap",
        WidgetKind::Text => "text",
    };
    format!("{kind}:{}", key.index)
}

/// The first words of `text`, on one line, without the pictures of buttons
/// the game's own font has in the private use area.
fn words(text: &str) -> Option<String> {
    let text: String = text.chars().filter(|c| !(0xe000..=0xf8ff).contains(&u32::from(*c))).collect();
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(WORDS).collect();
    (!line.is_empty()).then_some(line)
}

/// What a widget of a menu is, by its id and what it draws.
fn sort_of(w: &Widget) -> Sort {
    match w.id.split('.').next() {
        Some("button") => Sort::Button,
        Some("list" | "table") => Sort::List,
        Some("row") if matches!(row_slot(&w.id), Some((_, "value"))) && w.text().is_some() => Sort::Value,
        _ if w.text().is_some() => Sort::Text,
        _ => Sort::Picture,
    }
}

/// A list paints the same two pictures for each row.
pub(crate) const ROW_ART: [(&str, &str); 2] = [("art.1", "Row highlight"), ("art.0", "Row background")];

fn row_slot(id: &str) -> Option<(usize, &str)> {
    let (index, slot) = id.strip_prefix("row.")?.split_once('.')?;
    Some((index.parse::<usize>().ok()?.checked_add(1)?, slot))
}

/// Index in [`ROW_ART`] of the repeated picture, if any.
pub(crate) fn row_art(id: &str) -> Option<usize> {
    let (_, slot) = row_slot(id)?;
    ROW_ART.into_iter().position(|(key, _)| key == slot)
}

/// Labels for artwork and empty text slots. The view numbers its rows
/// from zero and paints each row's background before its highlight.
fn slot_name(id: &str, sort: Sort) -> String {
    if let Some((row, slot)) = row_slot(id) {
        let role = match slot {
            "label" => "Row label",
            "value" => "Value",
            _ => row_art(id).map_or("Row picture", |n| ROW_ART[n].1),
        };
        return format!("{role} {row}");
    }
    if let Some((head, tail)) = id.split_once('.')
        && let Some(n) = tail.parse::<usize>().ok().and_then(|n| n.checked_add(1))
    {
        return match head {
            "panel" | "frame" if n == 1 => "Frame".into(),
            "panel" | "frame" => format!("Frame {n}"),
            "backing" => format!("Background {n}"),
            "art" | "bitmap" | "list" | "button" | "table" | "text" => format!("{} {n}", sort.words().0),
            _ => plain(id),
        };
    }
    plain(id)
}

/// Why the widget `id` of one of the game's menus can't be moved, and why
/// it can't be sized.
fn held_menu(id: &str) -> [Option<&'static str>; 2] {
    match retail_field(PANE, id) {
        Ok(RetailField::Rect(_)) => [None, None],
        Ok(RetailField::Point(_)) => [None, Some("The tag says where it is, not how big")],
        Err(_) if id == "title" => [Some("The game places every menu's title the same"); 2],
        Err(_) => [Some("It is part of another piece"); 2],
    }
}

/// The pieces of a menu's `view`; `was` is it before any edit.
fn of_view(view: &View, was: Option<&View>, ours: bool) -> Vec<Piece> {
    let piece = |w: &Widget| {
        let [x, y, wide, tall] = w.pixels().map(|v| v as f32);
        let sort = sort_of(w);
        let [stays, keeps] = match ours {
            false => held_menu(&w.id),
            true if matches!(w.id.as_str(), "title" | "legend") => [Some("The layout of its menu says where it is"); 2],
            true if w.id.starts_with("row.") => [Some("Its list says where a row is"), Some("Its list sets the size of a row")],
            true if w.id.starts_with("card.") || w.id.starts_with("cards.") => [Some("Its row of cards says where it is"), Some("Its row of cards sets the size of a card")],
            true => [None, None],
        };
        let text = w.text().map(str::to_owned);
        Piece {
            name: text.as_deref().and_then(words).unwrap_or_else(|| slot_name(&w.id, sort)),
            id: w.id.clone(),
            sort,
            at: [x, y, x + wide, y + tall],
            drawn: w.alpha > 0,
            changed: was.is_some_and(|v| v.widget(&w.id).is_none_or(|b| b.rect != w.rect || !same(&b.kind, &w.kind))),
            stays,
            keeps,
            held: None,
            anchor: Anchor::Centre,
            text,
            notes: Vec::new(),
            part: None,
        }
    };
    inspect::painted(view).into_iter().map(piece).collect()
}

/// What the file of a screen of ours says of its piece `p`: whether it is of
/// a part, or of the view it is on.
fn of_doc(p: &mut Piece, doc: &ScreenDoc) {
    if let Some(settings) = &doc.settings {
        match p.id.as_str() {
            "title" if p.name.chars().all(|c| !c.is_lowercase()) => p.name = plain(&p.name.to_lowercase()),
            "art.0" => {
                if let Some(icon) = &settings.icon {
                    p.name = plain(icon);
                }
            }
            "header.about" => p.name = "Description".into(),
            "description" => p.name = "Help text".into(),
            "caption" if p.name.to_lowercase().split_whitespace().any(|w| w == "host") => p.name = "Host note".into(),
            "legend" if p.name == "SELECT BACK" => p.name = "Select and Back".into(),
            _ => {}
        }
        if ours::settings_part(&p.id) {
            let why = Some("The settings dialog places and sizes this piece");
            (p.stays, p.keeps) = (why, why);
            return;
        }
    }
    let Some(id) = doc.part_of(&p.id) else {
        if p.stays.is_none() && doc.placed.as_ref().is_some_and(|v| v.piece_named(&p.id).is_some()) {
            (p.stays, p.keeps) = (Some(BY_VIEW), Some(BY_VIEW));
        }
        return;
    };
    (p.stays, p.keeps) = (None, Some("The part it is of sets its size"));
    if let Some(icon) = doc.parts.get(id).and_then(|u| u.icon.as_deref()) {
        // A mark of the font is written as a text, and is none to type over.
        (p.sort, p.text, p.keeps) = (Sort::Picture, None, Some("An icon has one size"));
        p.name = icons::named(icon).map_or_else(|| icon.to_owned(), |i| i.words.clone());
    }
    p.part = Some(id.to_owned());
}

/// A corner for a thing of `size` among `pieces`, in pixels of the picture:
/// inside `safe` with nothing under it, on a panel where there is one, and
/// near the middle.
pub(crate) fn room([wide, tall]: [f32; 2], pieces: &[Piece], safe: [f32; 4]) -> Option<[f32; 2]> {
    const STEP: f32 = 8.0;
    const GAP: f32 = 4.0;
    let holds = |a: [f32; 4], b: [f32; 4]| a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3];
    // A picture with words on it is what they stand on.
    let ground = |p: &Piece| p.sort == Sort::Picture && p.part.is_none() && pieces.iter().any(|q| q.drawn && q.text.is_some() && holds(p.at, q.at));
    let (grounds, taken): (Vec<&Piece>, Vec<&Piece>) = pieces.iter().filter(|p| p.drawn).partition(|p| ground(p));
    let steps = |from: f32, to: f32| (0..).map(move |n| from + n as f32 * STEP).take_while(move |v| *v <= to);
    let all = steps(safe[1], safe[3] - tall).flat_map(|y| steps(safe[0], safe[2] - wide).map(move |x| [x, y]));
    let free = all.filter(|[x, y]| taken.iter().all(|p| x + wide + GAP <= p.at[0] || p.at[2] + GAP <= *x || y + tall + GAP <= p.at[1] || p.at[3] + GAP <= *y));
    let far = |[x, y]: [f32; 2]| {
        let on = grounds.iter().any(|p| holds(p.at, [x, y, x + wide, y + tall]));
        (!on, (x + wide * 0.5 - SIZE[0] * 0.5).hypot(y + tall * 0.5 - SIZE[1] * 0.5))
    };
    free.min_by(|a, b| {
        let ((a_off, a), (b_off, b)) = (far(*a), far(*b));
        a_off.cmp(&b_off).then(a.total_cmp(&b))
    })
}

/// The pieces of the HUD `now` as `picture` has them; `was` is it before
/// any edit.
pub(super) fn of_hud(picture: &HudPicture, now: &Hud, was: Option<&Hud>) -> Vec<Piece> {
    let piece = |p: &hud_edit::render::Placed| {
        let w = now.widget(p.key)?;
        let sort = if p.key.kind == WidgetKind::Bitmap { Sort::Picture } else { Sort::Text };
        let point = p.point.unwrap_or([SIZE[0] * 0.5, SIZE[1] * 0.5]);
        let at = p.rect.map_or([point[0] - EMPTY, point[1] - EMPTY, point[0] + EMPTY, point[1] + EMPTY], |r| [r.x0, r.y0, r.x1, r.y1]);
        let name = match w.name.as_str() {
            "" => format!("{} {}", sort.words().0, p.key.index + 1),
            "frag_grenade_default" => "Frag grenade".into(),
            "plasma_grenade_default" => "Plasma grenade".into(),
            "shield_mask" => "Shield backing".into(),
            "motion_tracker_background" => "Motion tracker".into(),
            other => plain(other),
        };
        Some(Piece {
            id: id_of(p.key),
            name,
            sort,
            at: at.map(f32::round),
            drawn: p.drawn,
            changed: was.is_some_and(|h| h.widget(p.key).is_none_or(|b| b.bytes != w.bytes)),
            stays: None,
            keeps: Some(if sort == Sort::Picture { "A picture is as big as its image" } else { "A text is as big as its words" }),
            held: picture.frame.anchor_point(w.anchor()).zip(p.point).map(|(from, to)| [from, to]),
            anchor: p.held,
            text: p.text.clone(),
            notes: p.notes.clone(),
            part: None,
        })
    };
    picture.placed.iter().filter(|p| p.hud == 0).filter_map(piece).collect()
}

fn same(a: &Drawn, b: &Drawn) -> bool {
    match (a, b) {
        // The size an image was read at is not an edit.
        (Drawn::Art { art: a, .. }, Drawn::Art { art: b, .. }) => a == b,
        _ => a == b,
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The HUD or the menu in front, seen as one.
    pub fn flat_front(&self) -> Option<Front> {
        let Some(link) = self.frame.chain.current() else { return self.hud_own_front().map(Front::Hud) };
        if !matches!(link.lens.as_str(), "primary" | "hud" | "screen") {
            return None;
        }
        match &link.address {
            Address::Tag { key, .. } => match &key.group.0 {
                b"nhdt" => Some(Front::Hud(key.path.clone())),
                b"wgit" => Some(Front::Menu(key.path.clone())),
                b"hudg" | b"wgtz" | b"wigl" | b"skin" => Some(Front::Parts),
                _ => None,
            },
            Address::Other { kind, rest } if kind == "screen" => Some(Front::Ours(rest.rsplit('/').next().unwrap_or(rest).to_owned())),
            Address::Other { kind, rest } if kind == "hud" => Some(Front::Package(rest.rsplit('/').next().unwrap_or(rest).to_owned())),
            _ => None,
        }
    }

    /// The drawing `front` is at, a new number each time it is drawn.
    pub fn flat_rev(&mut self, front: &Front) -> Option<u64> {
        match front {
            Front::Hud(name) => {
                self.hud_follow();
                let on = match &self.hud.follows {
                    Some(f) => f.name == *name,
                    None => self.hud_own_front().as_ref() == Some(name),
                };
                self.hud.shot().filter(|_| on).map(|s| s.rev)
            }
            Front::Package(name) => self.package_draw(name, false),
            Front::Menu(tag) => {
                let mine = matches!(&self.ui_screens.pick, Some(Pick::Retail { tag: shown, .. }) if shown == tag);
                self.ui_screens.shot().filter(|_| mine).map(|s| s.rev)
            }
            Front::Ours(name) => {
                let mine = matches!(&self.ui_screens.pick, Some(Pick::Native { screen, .. }) if screen == name);
                self.ui_screens.shot().filter(|_| mine).map(|s| s.rev)
            }
            Front::Parts => None,
        }
    }

    /// `front` is not drawn as it is now yet: it is read from the disc.
    pub fn flat_reads(&self, front: &Front) -> bool {
        match front {
            Front::Hud(_) => self.hud.reading(),
            Front::Menu(_) => self.ui_screens.waiting() || self.ui_screens.reading(),
            Front::Ours(_) => self.ui_screens.waiting(),
            Front::Package(_) | Front::Parts => false,
        }
    }

    /// What `front` is made of, the last on top. Nothing while it is not
    /// drawn.
    pub fn pieces(&mut self, front: &Front) -> Option<Arc<Vec<Piece>>> {
        let at = (front.clone(), self.flat_rev(front)?);
        if let Some((read, pieces)) = &self.board.read
            && *read == at
        {
            return Some(pieces.clone());
        }
        let pieces = Arc::new(match front {
            Front::Hud(_) => self.hud_pieces()?,
            Front::Package(name) => self.package_pieces(name)?,
            _ => {
                let was = self.ui_screens.before().and_then(|s| s.view.clone().or_else(|| s.retail_view.clone()));
                let doc = match front {
                    Front::Ours(name) => self.ui_screens.edit.ours.look(name).ok(),
                    _ => None,
                };
                let shot = self.ui_screens.shot()?;
                let view = shot.view.as_ref().or(shot.retail_view.as_ref())?;
                let mut all = of_view(view, was.as_ref(), matches!(front, Front::Ours(_)));
                if let Some(doc) = &doc {
                    for piece in &mut all {
                        if let Some(source) = shot.source_words.get(&piece.id) {
                            piece.text = Some(source.clone());
                            if let Some(name) = words(source) {
                                piece.name = name;
                            }
                        }
                        // What is typed over is all of a text the picture cut.
                        if piece.text.is_some()
                            && let Some(whole) = view.widget(&piece.id).and_then(|w| ours::whole(doc, w))
                        {
                            piece.text = Some(whole);
                        }
                        of_doc(piece, doc);
                    }
                }
                all
            }
        });
        self.board.read = Some((at, pieces.clone()));
        Some(pieces)
    }

    fn hud_pieces(&mut self) -> Option<Vec<Piece>> {
        let was = self.hud.was().cloned();
        // What is changed is not known yet.
        if self.hud.reading() {
            return None;
        }
        let now = self.hud.session.as_ref()?.hud()?.clone();
        Some(of_hud(&self.hud.shot()?.picture, &now, was.as_ref()))
    }

    /// The piece picked, by its id.
    pub fn piece_picked(&self, front: &Front) -> Option<String> {
        match front {
            Front::Hud(_) => self.hud.selected.map(id_of),
            Front::Package(_) => self.package_huds.on().map(str::to_owned),
            Front::Parts => None,
            _ => self.ui_screens.edit.selected.clone(),
        }
    }

    /// Pick piece `id`, or none.
    pub fn piece_pick(front: &Front, id: Option<&str>) -> Action {
        match front {
            Front::Hud(_) => Action::HudSelect(id.and_then(key_of)),
            Front::Package(name) => Action::PackageHud(name.clone(), PackageHudAction::Pick(id.map(str::to_owned))),
            _ => Action::UiEdit(EditAction::Select(id.map(str::to_owned))),
        }
    }

    /// Put `piece` in the box `to`. `run` numbers the steps that are one,
    /// and `joins` says it is not the first of them.
    pub fn piece_put(&self, front: &Front, piece: &Piece, to: [f32; 4], run: Option<u64>, joins: bool) -> Option<Action> {
        if to == piece.at {
            return None;
        }
        if let Front::Package(name) = front {
            let by = [to[0] - piece.at[0], to[1] - piece.at[1]];
            let fields = vec![self.package_moved(name, &piece.id, by)?];
            if piece.part.is_some() {
                let by = by.map(|v| v.round() as i16);
                return (by != [0, 0]).then(|| Action::PackageHud(name.clone(), PackageHudAction::MovePart { piece: piece.id.clone(), by: (by[0], by[1]), run }));
            }
            return Some(Action::PackageHud(name.clone(), PackageHudAction::Set { piece: piece.id.clone(), fields, run }));
        }
        if front.is_menu() {
            let half = SIZE.map(|v| v * 0.5);
            let [left, top, right, bottom] = to.map(|v| v.round());
            let rect = [half[1] - top, left - half[0], half[1] - bottom, right - half[0]].map(|v| v as i16);
            return Some(Action::UiEdit(EditAction::SetRect { id: piece.id.clone(), rect, merge: joins }));
        }
        let key = key_of(&piece.id)?;
        let (x, y) = self.hud.offset(key)?;
        let (across, down) = offset_keys(self.hud.state.mode);
        let on = |v: i16, i: usize| Value::Int(i64::from(v) + (to[i] - piece.at[i]).round() as i64);
        Some(Action::HudPut(key, vec![(across, on(x, 0)), (down, on(y, 1))], format!("{} moved", piece.name), run))
    }

    /// Put `piece` back as it was before any edit.
    pub fn piece_put_back(front: &Front, piece: &Piece) -> Option<Action> {
        match front {
            Front::Hud(_) => key_of(&piece.id).map(Action::HudPutBack),
            Front::Package(name) => Some(Action::PackageHud(name.clone(), PackageHudAction::PutBack(piece.id.clone()))),
            _ => Some(Action::UiEdit(EditAction::Revert(Some(piece.id.clone())))),
        }
    }

    /// Why nothing of `front` can be changed.
    pub fn flat_refusal(&mut self, front: &Front) -> Option<String> {
        match front {
            Front::Hud(_) => self.hud_refusal().map(str::to_owned),
            Front::Package(name) => Self::package_refusal(name).map(str::to_owned),
            Front::Menu(tag) => self.ui_retail_tag(tag).err(),
            _ => None,
        }
    }

    /// What the checks say of `front`.
    pub fn piece_checks(&mut self, front: &Front) -> Vec<Check> {
        if self.flat_rev(front).is_none() {
            return Vec::new();
        }
        // In a window that is not 4:3 the pieces go to its edges.
        let window = self.menus.window();
        let moved = front.is_hud() && window.size[0] != 640 && !self.shapes_shown();
        let more = if moved { self.menus_meets(front, window) } else { Vec::new() };
        let mut found = match front {
            Front::Package(name) => self.package_checks(name),
            Front::Hud(_) => {
                let of = |s: &super::hud::Shot| s.findings.iter().map(|f| of_finding(f, &hud_piece)).collect::<Vec<_>>();
                let was = self.hud.before().map(of).unwrap_or_default();
                as_shipped(self.hud.shot().map(of).unwrap_or_default(), &was)
            }
            _ => self.ui_screens.shot().map(|s| s.findings.clone()).unwrap_or_default(),
        };
        found.extend(more);
        found
    }

    /// Does what `fix` says to `front`, as one step of Undo. Nothing for words
    /// that are to be written.
    pub fn piece_fix(&mut self, front: &Front, fix: &Fix, run: Option<u64>) -> Option<Action> {
        match fix {
            Fix::Place { piece, to } => {
                let piece = self.pieces(front)?.iter().find(|p| p.id == *piece)?.clone();
                self.piece_put(front, &piece, *to, run, false)
            }
            Fix::Wrap { piece } => {
                let words = self.ui_screens.edit_widget(piece).ok()?;
                let broken = self.ui_screens.broken_over(&words)?;
                Some(Action::UiEdit(EditAction::SetText { id: piece.clone(), text: broken }))
            }
            Fix::Option { name, value } => Some(Action::UiEdit(EditAction::SetOption { name: name.clone(), value: Some(value.clone()) })),
            Fix::Words { .. } => None,
        }
    }

    /// A screen's link in front gives way to the page of all of them,
    /// unless it is `but`'s: what is picked there is what the link shows.
    pub(crate) fn leave_screen(&mut self, but: Option<&Pick>) {
        let Some(link) = self.frame.chain.current().filter(|link| frame::brought_by(link, Doc::Ui)) else { return };
        let same = match (&link.address, but) {
            (Address::Tag { key, .. }, Some(Pick::Retail { tag, .. })) => key.path == *tag,
            (Address::Other { rest, .. }, Some(Pick::Native { screen, .. })) => rest.rsplit('/').next() == Some(screen.as_str()),
            _ => false,
        };
        if !same {
            self.frame.chain.restore(None);
        }
    }
}

#[path = "pieces_backdrop.rs"]
mod backdrop;

#[cfg(feature = "native")]
#[path = "pieces_game.rs"]
mod game;

#[cfg(feature = "native")]
pub(crate) use game::read_picture;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::UiScreens;

    const SCREEN: &str = "kit.example";

    /// An app on our example screen's first state, as the build has it.
    fn menu() -> App {
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(None);
        let states = UiScreens::tree().into_iter().find(|(n, _)| *n == SCREEN).unwrap().1;
        app.dispatch(Action::UiPick(Pick::Native { screen: SCREEN.into(), state: states[0].clone() }));
        app
    }

    #[test]
    fn a_hud_piece_is_named_as_the_calls_name_it() {
        assert_eq!(hud_piece(1, WidgetKey { kind: WidgetKind::Text, index: 0 }), None, "of a HUD drawn with it");
        for id in ["bitmap:0", "text:12"] {
            assert_eq!(key_of(id).map(id_of).as_deref(), Some(id));
        }
        assert_eq!(key_of("text.0"), None);
        assert_eq!(key_of("bitmap:x"), None);
    }

    #[test]
    fn the_hud_keeps_its_word_warnings() {
        let check = |kind: &str| Check { warning: true, kind: kind.into(), pieces: vec!["text.0".into()], ..Check::default() };
        let was = [check("text_overlap"), check("cut_off")];
        let now = as_shipped(vec![check("text_overlap"), check("cut_off"), check("off_screen")], &was);
        assert_eq!(now.iter().map(|c| c.warning).collect::<Vec<_>>(), [false, true, true]);
    }

    #[test]
    fn a_box_from_the_middle_is_one_of_the_picture() {
        assert_eq!(from_middle([240, -320, -240, 320]), [0.0, 0.0, 640.0, 480.0]);
        assert_eq!(from_middle([204, -272, 180, 0]), [48.0, 36.0, 320.0, 60.0]);
    }

    #[test]
    fn a_menu_piece_says_what_can_be_done_with_it() {
        assert_eq!(held_menu("text.0"), [None, None]);
        assert_eq!(held_menu("button.2"), [None, None]);
        let [stays, keeps] = held_menu("bitmap.1");
        assert!(stays.is_none() && keeps.is_some());
        assert!(held_menu("title").iter().all(Option::is_some));
    }

    #[test]
    fn a_thing_is_put_near_the_middle_where_nothing_is() {
        let piece = |id: &str, sort, at, text: Option<&str>| Piece {
            id: id.into(),
            name: id.into(),
            sort,
            at,
            drawn: true,
            changed: false,
            stays: None,
            keeps: None,
            held: None,
            anchor: Anchor::Centre,
            text: text.map(Into::into),
            notes: Vec::new(),
            part: None,
        };
        let safe = [48.0, 36.0, 592.0, 444.0];
        let size = [100.0, 20.0];
        let near = |at: [f32; 2], to: [f32; 2]| (at[0] - to[0]).abs() <= 8.0 && (at[1] - to[1]).abs() <= 8.0;
        assert!(near(room(size, &[], safe).unwrap(), [270.0, 230.0]));
        let word = piece("word", Sort::Text, [200.0, 200.0, 440.0, 280.0], Some("Words"));
        let at = room(size, std::slice::from_ref(&word), safe).unwrap();
        assert!(at[1] + size[1] <= 200.0 || at[1] >= 280.0 || at[0] + size[0] <= 200.0 || at[0] >= 440.0, "{at:?}");
        // On a panel, even one further off.
        let panel = piece("panel", Sort::Picture, [60.0, 40.0, 220.0, 120.0], None);
        let on_it = piece("on-it", Sort::Text, [64.0, 44.0, 200.0, 60.0], Some("Title"));
        let at = room(size, &[panel, on_it, word], safe).unwrap();
        assert!(at[0] >= 60.0 && at[0] + size[0] <= 220.0 && at[1] >= 60.0 && at[1] + size[1] <= 120.0, "{at:?}");
        let full = piece("full", Sort::Text, [0.0, 0.0, 640.0, 480.0], Some("All of it"));
        assert_eq!(room(size, &[full], safe), None);
    }

    #[test]
    fn a_name_is_the_first_words_of_the_text() {
        assert_eq!(words("  Start\n game "), Some("Start game".into()));
        assert_eq!(words("\u{e100}"), None, "a picture of a button is not a word");
        assert_eq!(words(&"a".repeat(90)).unwrap().len(), WORDS);
    }

    #[test]
    fn a_list_keeps_each_rows_pictures_and_value_separate() {
        let pieces = menu().pieces(&Front::Ours(SCREEN.into())).unwrap();
        let piece = |id: &str| pieces.iter().find(|p| p.id == id).unwrap();
        assert_eq!(piece("row.0.label").sort, Sort::Text);
        assert_eq!(piece("row.0.value").sort, Sort::Value);
        assert_eq!(piece("row.0.art.0").name, "Row background 1");
        assert_eq!(piece("row.1.art.1").name, "Row highlight 2");
        assert_eq!(row_art("row.1.art.1").map(|n| ROW_ART[n].1), Some("Row highlight"));
        assert_eq!(row_art("row.1.value"), None);
        assert_eq!(row_art("art.1"), None);
    }

    #[test]
    fn a_piece_moved_is_changed_until_it_is_put_back() {
        let mut app = menu();
        let front = Front::Ours(SCREEN.into());
        let pieces = app.pieces(&front).unwrap();
        assert!(!pieces.is_empty() && pieces.iter().all(|p| !p.changed));
        assert!(pieces.iter().any(|p| p.id == "title"));
        let laid = |p: &&Piece| matches!(p.id.as_str(), "title" | "legend") || p.id.starts_with("row.");
        for piece in pieces.iter().filter(laid) {
            assert!(piece.stays.is_some() && piece.keeps.is_some(), "the layout has {}", piece.id);
        }
        let words = pieces.iter().find(|p| p.id == "description").expect("it has a description").clone();
        assert_eq!(app.piece_put(&front, &words, words.at, None, false), None, "it is there already");
        let mut to = words.at;
        (to[1], to[3]) = (to[1] + 5.0, to[3] + 5.0);
        let put = app.piece_put(&front, &words, to, None, false).unwrap();
        app.dispatch(put);
        assert_eq!(app.ui_screens.edit.last_error, None);
        let now = app.pieces(&front).unwrap();
        let moved = now.iter().find(|p| p.id == "description").unwrap();
        assert_eq!((moved.at, moved.changed), (to, true));
        let back = App::piece_put_back(&front, moved).unwrap();
        app.dispatch(back);
        let now = app.pieces(&front).unwrap();
        assert_eq!(now.iter().find(|p| p.id == "description"), Some(&words));
    }

    #[test]
    fn a_menu_that_is_not_the_one_drawn_has_no_pieces() {
        let mut app = menu();
        assert!(app.pieces(&Front::Ours("skulls".into())).is_none());
        assert!(app.pieces(&Front::Parts).is_none());
    }
}
