//! What a HUD, a menu or a screen of ours is made of, as one list: the
//! pieces the HUD and menu screen picks, moves and sizes
//! (docs/apps/studio/design/hud-ui.md), and the picture beside the game's
//! own ([`Board`]). A HUD's pieces are its widgets (`super::hud`), those
//! of a package's HUD the entries of its file (`super::package_hud`), a
//! menu's the widgets of its view (`super::ui_screens`).

use std::sync::Arc;

use boot::ui_kit::preview::{RetailField, retail_field};
use boot::ui_kit::view::{Kind as Drawn, View, Widget};
use hud_edit::layout::offset_keys;
use hud_edit::render::Picture as HudPicture;
use hud_edit::shapes::Anchor;
use hud_edit::{Hud, Value, WidgetKey, WidgetKind};
use serde_json::{Value as Json, json};

use super::bench_stage::StageView;
use super::graph::Address;
use super::map_pack::Picture;
use super::ui_screens::edit::EditAction;
use super::ui_screens::edit::retail::PANE;
use super::package_hud::PackageHudAction;
use super::{Action, App, Pick};

/// The size both are laid out at.
pub const SIZE: [f32; 2] = [640.0, 480.0];
/// Half the box of a piece with nothing to draw.
const EMPTY: f32 = 6.0;
/// Words of a text that name it.
const WORDS: usize = 40;

/// What is in front.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    Button,
    List,
    /// A line the game writes in a place of its own.
    Message,
    /// Something drawn over a place of the level.
    Mark,
}

impl Sort {
    pub const ALL: [Self; 6] = [Self::Picture, Self::Text, Self::Button, Self::List, Self::Message, Self::Mark];

    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Picture => ("Picture", "Pictures"),
            Self::Text => ("Text", "Texts"),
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
}

/// Something the checks found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub warning: bool,
    pub text: String,
    pub pieces: Vec<String>,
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
    /// What was asked, and what came of it.
    taken: Option<(String, Result<Taken, String>)>,
    /// The pictures taken since the start, which name them to the GPU.
    pub count: u64,
    read: Option<((Front, u64), Arc<Vec<Piece>>)>,
}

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
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !(0xe000..=0xf8ff).contains(&u32::from(*c))).take(WORDS).collect();
    (!line.trim().is_empty()).then_some(line)
}

/// What a widget of a menu is, by its id and what it draws.
fn sort_of(w: &Widget) -> Sort {
    match w.id.split('.').next() {
        Some("button") => Sort::Button,
        Some("list" | "table") => Sort::List,
        _ if w.text().is_some() => Sort::Text,
        _ => Sort::Picture,
    }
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
        let number = w.id.rsplit('.').next().and_then(|n| n.parse::<usize>().ok());
        let plain = if ours { w.id.clone() } else { number.map_or_else(|| w.id.clone(), |n| format!("{} {}", sort.words().0, n + 1)) };
        let [stays, keeps] = match ours {
            false => held_menu(&w.id),
            true if matches!(w.id.as_str(), "title" | "legend") => [Some("The layout of its menu says where it is"); 2],
            true if w.id.starts_with("row.") => [Some("Its list says where a row is"), Some("Its list sets the size of a row")],
            true => [None, None],
        };
        let text = w.text().map(str::to_owned);
        Piece {
            name: text.as_deref().and_then(words).unwrap_or(plain),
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
        }
    };
    view.widgets.iter().map(piece).collect()
}

/// The pieces of the HUD `now` as `picture` has them; `was` is it before
/// any edit.
pub(super) fn of_hud(picture: &HudPicture, now: &Hud, was: Option<&Hud>) -> Vec<Piece> {
    let piece = |p: &hud_edit::render::Placed| {
        let w = now.widget(p.key)?;
        let sort = if p.key.kind == WidgetKind::Bitmap { Sort::Picture } else { Sort::Text };
        let point = p.point.unwrap_or([SIZE[0] * 0.5, SIZE[1] * 0.5]);
        let at = p.rect.map_or([point[0] - EMPTY, point[1] - EMPTY, point[0] + EMPTY, point[1] + EMPTY], |r| [r.x0, r.y0, r.x1, r.y1]);
        let plain = || format!("{} {}", sort.words().0, p.key.index + 1);
        Some(Piece {
            id: id_of(p.key),
            name: if w.name.is_empty() { plain() } else { w.name.clone() },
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
                of_view(self.ui_screens.edit_view()?, was.as_ref(), matches!(front, Front::Ours(_)))
            }
        });
        self.board.read = Some((at, pieces.clone()));
        Some(pieces)
    }

    fn hud_pieces(&mut self) -> Option<Vec<Piece>> {
        let was = self.hud.was().cloned();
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
        if let Front::Package(name) = front {
            return self.package_checks(name);
        }
        if matches!(front, Front::Hud(_)) {
            let found = |f: &hud_edit::checks::Finding| Check {
                warning: f.severity == hud_edit::checks::Severity::Warning,
                text: f.text.clone(),
                pieces: f.widgets.iter().filter(|(hud, _)| *hud == 0).map(|(_, k)| id_of(*k)).collect(),
            };
            return self.hud.shot().map(|s| s.findings.iter().map(found).collect()).unwrap_or_default();
        }
        let found = |f: &super::ui_screens::Finding| Check { warning: true, text: f.text.clone(), pieces: f.ids.clone() };
        self.ui_screens.shot().map(|s| s.findings.iter().map(found).collect()).unwrap_or_default()
    }

    /// Ask the game for another picture.
    pub fn board_again(&mut self) {
        self.board.taken = None;
        self.bench_stage.stale();
    }

    /// Ask the game for the picture the board shows, until it is there.
    /// Once a frame.
    pub(crate) fn board_service(&mut self, api: &mut crate::api::Api) {
        let view = match self.board.show {
            Show::Game => StageView::Game,
            Show::Difference => StageView::Diff,
            _ => return,
        };
        let preview = match self.flat_front() {
            Some(Front::Hud(_) | Front::Package(_)) => json!({"what": "hud"}),
            Some(Front::Menu(tag)) => json!({"what": "ui", "target": tag.rsplit('\\').next()}),
            Some(Front::Ours(screen)) => json!({"what": "ui", "target": screen}),
            _ => return,
        };
        let ask = format!("{} {preview}", view.id());
        if self.board.taken.as_ref().is_some_and(|(asked, _)| *asked == ask) {
            return;
        }
        let taken = self.board_ask(api, view, &preview);
        if let Some(taken) = taken.transpose() {
            self.board.count += 1;
            self.board.taken = Some((ask, taken));
        } else {
            crate::perf::keep_drawing("the game's picture");
        }
    }

    fn board_ask(&mut self, api: &mut crate::api::Api, view: StageView, preview: &Json) -> Result<Option<Taken>, String> {
        let front = self.flat_front().ok_or("nothing is in front")?;
        let rev = self.flat_rev(&front).ok_or("it is not drawn")?;
        let mut params = json!({"view": view.id(), "preview": preview});
        let dir = studio_proto::output_dir().join("bench");
        if view == StageView::Diff && self.bench_stage.capture.is_some() {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let (draft, out) = (dir.join("flat-now.png"), dir.join("flat-difference.png"));
            let written = match front {
                Front::Hud(_) => self.hud.shot().map(|s| s.picture.canvas.write_png(&draft)),
                Front::Package(_) => self.package_huds.drawn(false).and_then(Result::ok).map(|d| d.shot.canvas.write_png(&draft).map_err(Into::into)),
                _ => self.ui_screens.shot().map(|s| s.canvas.write_png(&draft).map_err(Into::into)),
            };
            written.ok_or("it is not drawn")?.map_err(|e| format!("{e:#}"))?;
            params["draft"] = json!(draft);
            params["compare"] = json!({ "out": out });
        }
        let answer = api.call(self, studio_proto::method::BENCH_STAGE, params).map_err(|e| e.message)?;
        if answer["state"] == "failed" {
            return Err(answer["why"].as_str().unwrap_or("the game took no picture").to_owned());
        }
        let path = if view == StageView::Diff { &answer["diff"]["out"] } else { &answer["capture"] };
        let Some(path) = path.as_str() else { return Ok(None) };
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let (width, height, rgba) = bitmap_edit::decode_png(&bytes).map_err(|e| format!("{path}: {e}"))?;
        let all = u64::from(width) * u64::from(height);
        let differs = answer["diff"]["differing"].as_u64().map(|n| (n, all));
        Ok(Some(Taken { picture: Arc::new(Picture { width, height, rgba }), differs, rev }))
    }
}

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
        for id in ["bitmap:0", "text:12"] {
            assert_eq!(key_of(id).map(id_of).as_deref(), Some(id));
        }
        assert_eq!(key_of("text.0"), None);
        assert_eq!(key_of("bitmap:x"), None);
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
    fn a_name_is_the_first_words_of_the_text() {
        assert_eq!(words("  Start\n game "), Some("Start game".into()));
        assert_eq!(words("\u{e100}"), None, "a picture of a button is not a word");
        assert_eq!(words(&"a".repeat(90)).unwrap().len(), WORDS);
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
