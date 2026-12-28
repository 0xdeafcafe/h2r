//! The workspace of the menus and the HUDs (docs/apps/studio/design/hud-ui.md):
//! which of its three views is up, what is picked in it, and what everything
//! in it is drawn at: how large a window, whose corner of a split screen, and
//! in which words. The flow of the menus, the screens as pictures and the one
//! that is changed are views of one page, so all of this stays from one to
//! the next.

use std::collections::HashMap;
use std::sync::Arc;

use elsewhere::Where;
use hud_edit::Mode;
use hud_edit::shapes::{WINDOWS, Window};
use map::FourCC;
use tags::localization::Language;
use tags::repo::TagKey;
use tags::say::Say;

#[cfg(feature = "native")]
use super::frame;
use super::graph::Address;
use super::map_pack::Picture;
use super::pieces::{Fix, Front, Show};
use super::screen_kit::ui_kit::input::Input;
use super::shell::{Doc, Page};
use super::shell::LinkPage;
use super::ui_screens::browse;
use super::{Action, App, Pick};

pub mod elsewhere;
pub mod huds;
pub mod kit;
pub mod layers;
pub mod measure;
pub mod moments;
pub mod parts;
pub mod places;
pub mod seen;
pub mod texts;
pub mod walk;

/// The three views.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Which screen a press goes to.
    Flow,
    /// The one picked as it moves, beside the others of its place.
    #[default]
    Screens,
    /// Its pieces, to change.
    Design,
}

impl View {
    pub const ALL: [Self; 3] = [Self::Flow, Self::Screens, Self::Design];

    /// The word the calls use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::Screens => "screens",
            Self::Design => "design",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
}

/// How large the window is that everything is drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// The television the game was made for.
    #[default]
    Tv,
    Hd,
    FullHd,
    Wide,
    Phone,
    Browser,
    /// The panel a menu floats on in VR.
    Headset,
    /// The one its edge was dragged to.
    Own,
}

impl Size {
    pub const ALL: [Self; 8] = [Self::Tv, Self::Hd, Self::FullHd, Self::Wide, Self::Phone, Self::Browser, Self::Headset, Self::Own];

    /// The word the calls use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Tv => "480p",
            Self::Hd => "720p",
            Self::FullHd => "1080p",
            Self::Wide => "21:9",
            Self::Phone => "phone",
            Self::Browser => "browser",
            Self::Headset => "headset",
            Self::Own => "own",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// What it is called, and what it is.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Tv => ("4:3 480p", "The television the game was made for"),
            Self::Hd => ("16:9 720p", "A small widescreen window"),
            Self::FullHd => ("16:9 1080p", "A whole widescreen monitor"),
            Self::Wide => ("21:9", "A monitor much wider than most"),
            Self::Phone => ("Phone", "A phone on its side"),
            Self::Browser => ("Browser window", "The game in a browser, under its tabs and its address"),
            Self::Headset => ("Headset panel", "The panel a menu floats on in VR"),
            Self::Own => ("Your own", "Drag the picture's right edge to any width"),
        }
    }
}

/// The least and the most a window of one's own is wide for its 480 lines.
pub const OWN: [u32; 2] = [640, 1600];

/// What the page keeps.
pub struct Menus {
    /// The view that is up while nothing is open in Design.
    pub view: View,
    /// What is picked in the flow, the pictures and the tree.
    pub picked: Option<Front>,
    /// Counts the picks, so the same one again is another.
    pub picks: u32,
    /// Design was requested for a disc HUD before a level was opened.
    pub needs_level: bool,
    /// Flow button requested for the selected screen, as named in flow.graph.
    pub flow_button: Option<String>,
    /// A named pane requested with the next view change.
    pub(crate) pane: Option<&'static str>,
    pub size: Size,
    /// How wide the window of one's own is, at 480 lines.
    pub own: u32,
    /// How many play on one screen.
    pub players: u8,
    /// The frame every television shows, and the one a HUD is held to.
    pub safe: bool,
    /// Which words: a language, the longest or drawn out.
    pub say: Say,
    /// The string IDs in place of them.
    pub ids: bool,
    /// The language whose words are typed over the picture.
    pub language: Language,
    /// The table of strings is to be brought forward, with every string of
    /// the level in it or those of the screen alone.
    pub strings: Option<bool>,
    /// The words typed last were a string's, so Undo takes theirs first.
    pub words_last: bool,
    /// The moment of what is picked, and how far on it is.
    pub play: moments::Playing,
    /// Going through the menus as a player does.
    pub walk: walk::Walk,
    /// The words typed or saved over those of the tables.
    pub(crate) typed: texts::Kept,
    /// The small pictures of the HUDs.
    pub huds: huds::Small,
    /// The large picture of the one picked.
    pub(super) seen: seen::Kept,
    /// The rulers, the guides and the gaps stay up, and not only while a
    /// piece is dragged.
    pub measure: bool,
    /// The layers stand apart, and the pieces are listed from the front one
    /// back.
    pub apart: bool,
    pub by_layer: bool,
    /// The faults there are where nobody looks now.
    pub elsewhere: elsewhere::Elsewhere,
    inks: Option<((Front, u64), Arc<measure::Inks>)>,
    layers: layers::Kept,
    /// The icons that are read from the level that is open, by their name,
    /// and how many tags it had then. None in one: it does not have it.
    level_icons: HashMap<String, (usize, Option<Arc<Picture>>)>,
    /// The Kit pane is to come in front, on this.
    pub kit: Option<kit::Ask>,
    pub(crate) icon_preview: Option<kit::IconPreview>,
    /// A focused Kit row can try the fixed header target without a pointer drag.
    pub(crate) header_trial: Option<(usize, Front, String)>,
    /// How many icons were put on a piece.
    icons_put: u64,
}

impl Default for Menus {
    fn default() -> Self {
        Self {
            view: View::default(),
            picked: None,
            picks: 0,
            needs_level: false,
            flow_button: None,
            pane: None,
            size: Size::default(),
            own: 960,
            players: 1,
            safe: true,
            say: Say::default(),
            ids: false,
            language: Language::English,
            strings: None,
            words_last: false,
            play: moments::Playing::default(),
            walk: walk::Walk::default(),
            typed: texts::Kept::default(),
            huds: huds::Small::default(),
            seen: seen::Kept::default(),
            measure: false,
            apart: false,
            by_layer: false,
            elsewhere: elsewhere::Elsewhere::default(),
            inks: None,
            layers: layers::Kept::default(),
            level_icons: HashMap::new(),
            kit: None,
            icon_preview: None,
            header_trial: None,
            icons_put: 0,
        }
    }
}

/// A press on the way through the menus: the screen, and the piece pressed
/// on it to come to the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalkStep {
    pub screen: Front,
    pub press: Option<String>,
}

/// What is done to the page.
#[derive(Clone, Debug, PartialEq)]
pub enum MenusAction {
    View(View),
    Pick(Front),
    /// A piece of a screen, which is picked with it.
    PickPiece(Front, String),
    /// Open it, to change its pieces.
    Design(Front),
    /// Go through these screens, one press after another.
    Walk(Vec<WalkStep>),
    /// Open a screen in the game that runs, by its id in the map.
    InGame(String),
    /// Go through the menus with the pad from the one picked, or stop.
    Play(bool),
    /// A press of the pad on the way.
    Press(Input),
    /// One of the screens a press may lead to.
    Take(Front),
    Size(Size),
    /// A window of one's own, this wide at 480 lines.
    Own(u32),
    Players(u8),
    /// The words everything is drawn with.
    Say(Say),
    Ids(bool),
    Safe(bool),
    /// Every size side by side, or the one picked.
    AllSizes(bool),
    /// The rulers, the guides and the gaps.
    Measure(bool),
    /// The layers stand apart.
    Apart(bool),
    /// The pieces are listed by layer, not by kind.
    ByLayer(bool),
    /// Look at it where a fault was found.
    GoTo(Where),
    /// Put a fault right, as one step of Undo.
    Mend(Front, Fix),
    /// Put an icon of the catalogue where it goes: on a piece, or where on
    /// the picture it was dropped, in pixels.
    UseIcon {
        front: Front,
        piece: Option<String>,
        at: Option<[f32; 2]>,
        icon: String,
    },
    /// Put a part of the kit on a screen of ours, where it was dropped or
    /// where there is room.
    UsePart {
        front: Front,
        at: Option<[f32; 2]>,
        part: String,
    },
    /// Keep what was typed over the words, and the edits of what is open.
    #[cfg(feature = "native")]
    Save,
}

impl Menus {
    /// The words the pictures are drawn with.
    pub fn said(&self) -> Say {
        if self.ids { Say::Ids } else { self.say }
    }

    /// The window that is picked.
    pub fn window(&self) -> Window {
        self.window_of(self.size)
    }

    fn window_of(&self, size: Size) -> Window {
        let name = size.words().0;
        match size {
            Size::Tv | Size::Headset => Window { name, ..WINDOWS[0] },
            Size::Hd | Size::FullHd => Window { name, ..WINDOWS[1] },
            Size::Wide => Window { name, ..WINDOWS[2] },
            Size::Phone => Window::of(name, [2556, 1179]),
            Size::Browser => Window::of(name, [1440, 789]),
            Size::Own => Window { name, size: [self.own, 480] },
        }
    }

    /// Every shape a window can have, side by side.
    pub fn windows(&self) -> Vec<Window> {
        let mut all = WINDOWS.to_vec();
        all.push(self.window_of(Size::Phone));
        if self.size == Size::Own && all.iter().all(|w| w.size != [self.own, 480]) {
            all.push(self.window_of(Size::Own));
        }
        all
    }
}

/// The corner of the screen one of `players` has.
pub fn mode_for(players: u8) -> Mode {
    match players {
        0 | 1 => Mode::Full,
        2 => Mode::Half,
        _ => Mode::Quarter,
    }
}

/// Every state our screen `name` can be shown in. One made in this session
/// has its own.
pub fn states_of(name: &str) -> Vec<String> {
    let known = browse::ours_tree().states.get(name).cloned();
    known.unwrap_or_else(|| super::screen_kit::ui_kit::screens::live(name).map(|live| live.state_names()).unwrap_or_default())
}

/// `front` as a screen to show.
pub fn pick_for(front: &Front) -> Option<Pick> {
    match front {
        Front::Menu(tag) => Some(Pick::retail(tag.clone())),
        Front::Ours(name) => {
            let state = states_of(name).first().cloned().unwrap_or_default();
            Some(Pick::Native { screen: name.clone(), state })
        }
        _ => None,
    }
}

/// `pick` as what is in front once it is open.
pub fn front_for(pick: &Pick) -> Front {
    match pick {
        Pick::Native { screen, .. } => Front::Ours(screen.clone()),
        Pick::Retail { tag, .. } => Front::Menu(tag.clone()),
    }
}

impl App {
    /// Whether `page` uses the menus and HUD workspace.
    pub fn of_menus(&self, page: Page) -> bool {
        match page {
            Page::Doc(Doc::Ui | Doc::Hud) => true,
            Page::Link(LinkPage::Strings) => !self.menus_labels(),
            Page::Doc(Doc::Tag(id)) => self.tags.tag(id).is_some_and(|t| matches!(&t.group.0, b"nhdt" | b"wgit")),
            _ => false,
        }
    }

    /// The labels of the map are up on the Strings page, and not its words.
    #[cfg(feature = "native")]
    pub(crate) fn menus_labels(&self) -> bool {
        self.map_text.front || self.map_text.reveal
    }

    /// A level HUD is its own document, with its own close and dirty mark.
    pub(crate) fn menus_tab(&self, page: Page) -> bool {
        self.of_menus(page) && !matches!(page, Page::Doc(Doc::Tag(id)) if self.tags.tag(id).is_some_and(|t| &t.group.0 == b"nhdt"))
    }

    pub(crate) fn hud_tab(&self, page: Page) -> Option<String> {
        let Page::Doc(Doc::Tag(id)) = page else { return None };
        let tag = self.tags.tag(id)?;
        if &tag.group.0 != b"nhdt" {
            return None;
        }
        Some(format!("{}.hud", super::tag_api::display_name(&self.tags, id)))
    }

    pub(crate) fn design_title(&self) -> Option<String> {
        let front = self.menus_open()?;
        Some(places::name_of(&front))
    }

    /// Keep a single workspace tab beside any level HUD documents.
    pub(crate) fn menus_folded(&self, pages: Vec<Page>) -> Vec<Page> {
        let front = self.front_page();
        let kept = pages.iter().copied().filter(|p| self.menus_tab(*p)).min_by_key(|p| *p != front);
        pages.into_iter().filter(|p| Some(*p) == kept || !self.menus_tab(*p)).collect()
    }

    /// The pages of the workspace that are open behind its one tab.
    pub fn menus_pages(&self) -> Vec<Page> {
        self.strip_pages().into_iter().filter(|p| self.menus_tab(*p)).collect()
    }

    /// The view that is up: one that is open is in Design.
    pub fn menus_view(&self) -> View {
        match self.menus.view {
            _ if self.menus_open().is_some() => View::Design,
            // Nothing is open, so there is nothing to change.
            View::Design => View::Screens,
            view => view,
        }
    }

    /// What is open in Design.
    pub fn menus_open(&self) -> Option<Front> {
        if matches!(self.front_page(), Page::Link(_)) { None } else { self.flat_front() }
    }

    /// What is picked, whichever view is up.
    pub fn menus_picked(&self) -> Option<Front> {
        self.menus_open().or_else(|| self.menus.picked.clone()).or_else(|| self.ui_screens.pick.as_ref().map(front_for))
    }

    /// The API and the picture must agree about whether there is an image.
    pub(crate) fn menus_needs_level(&self, front: &Front) -> bool {
        matches!(front, Front::Hud(_)) && self.loaded_map().is_none()
            && (self.menus.needs_level || self.menus_hud_map().is_none())
    }

    /// The windows a picture is drawn in now: one, or all of them side by
    /// side. Nothing at 4:3, where the picture itself is the window.
    pub(crate) fn menus_windows(&self) -> Option<Vec<Window>> {
        if self.shapes.on {
            return Some(self.menus.windows());
        }
        let one = self.menus.window();
        (one.size != WINDOWS[0].size).then(|| vec![one])
    }

    /// Does `action` to the page.
    pub(crate) fn run_menus(&mut self, action: MenusAction) {
        let done = match action {
            MenusAction::View(view) => self.menus_go(view),
            MenusAction::Pick(front) => {
                self.menus_pick(front);
                Ok(())
            }
            MenusAction::PickPiece(front, piece) => {
                self.menus_pick(front.clone());
                self.run_menus_pick_piece(&front, &piece);
                Ok(())
            }
            MenusAction::Design(front) => self.menus_design(&front),
            MenusAction::Walk(steps) => {
                self.menus_walk(steps);
                self.menus_go(View::Screens)
            }
            MenusAction::Play(on) => self.menus_play(on),
            MenusAction::Press(input) => self.menus_press(input),
            MenusAction::Take(front) => {
                self.walk_go(front);
                Ok(())
            }
            MenusAction::InGame(screen) => self.flow_open(&screen),
            MenusAction::Size(size) => {
                self.menus.size = size;
                self.menus_now();
                Ok(())
            }
            MenusAction::Own(wide) => {
                (self.menus.size, self.menus.own) = (Size::Own, wide.clamp(OWN[0], OWN[1]));
                self.menus_now();
                Ok(())
            }
            MenusAction::Players(players) => {
                self.menus.players = players.clamp(1, 4);
                self.menus_players();
                Ok(())
            }
            MenusAction::Say(say) => {
                match say {
                    Say::Ids => self.menus.ids = true,
                    say => {
                        (self.menus.say, self.menus.ids) = (say, false);
                        self.menus.language = say.language().unwrap_or(self.menus.language);
                    }
                }
                self.menus_said();
                Ok(())
            }
            MenusAction::Ids(on) => {
                self.menus.ids = on;
                self.menus_said();
                Ok(())
            }
            MenusAction::Safe(on) => {
                self.menus.safe = on;
                Ok(())
            }
            #[cfg(feature = "native")]
            MenusAction::Save => {
                self.menus_save_words();
                if let Some(save) = self.visible_doc().and_then(|doc| self.doc_save_action(doc)) {
                    self.dispatch(save);
                }
                Ok(())
            }
            MenusAction::AllSizes(on) => {
                if self.shapes_shown() != on {
                    self.shapes_flip();
                }
                Ok(())
            }
            MenusAction::Measure(on) => {
                self.menus.measure = on;
                Ok(())
            }
            MenusAction::Apart(on) => {
                self.menus.apart = on;
                // What covers what is read beside them.
                self.menus.by_layer |= on;
                self.board.show = Show::Now;
                Ok(())
            }
            MenusAction::ByLayer(on) => {
                self.menus.by_layer = on;
                Ok(())
            }
            MenusAction::GoTo(there) => {
                self.menus_go_to(there);
                Ok(())
            }
            MenusAction::Mend(front, fix) => match self.piece_fix(&front, &fix, None) {
                Some(action) => {
                    self.dispatch(action);
                    Ok(())
                }
                None => Err("It could not be put right by itself".into()),
            },
            MenusAction::UseIcon { front, piece, at, icon } => self.menus_use_icon(&front, piece.as_deref(), at, &icon),
            MenusAction::UsePart { front, at, part } => self.menus_use_part(&front, &part, at),
        };
        if let Err(why) = done {
            self.error(why);
        }
    }

    /// The picture is the one of now, which is drawn at any size.
    fn menus_now(&mut self) {
        self.shapes.on = false;
        self.board.show = Show::Now;
    }

    /// The HUD in front is drawn for the player it is for.
    fn menus_players(&mut self) {
        let mode = mode_for(self.menus.players);
        if self.hud.state.mode != mode {
            let mut state = self.hud.state.clone();
            state.mode = mode;
            self.dispatch(Action::HudState(Box::new(state)));
        }
    }

    /// Everything is drawn again in the words asked for.
    pub(crate) fn menus_said(&mut self) {
        let say = self.menus.said();
        if self.ui_screens.say() != say {
            self.menus.huds.forget();
        }
        self.ui_screens.set_say(say);
        if self.hud.set_say(say) {
            self.hud.redraw();
        }
    }

    fn run_menus_pick_piece(&mut self, front: &Front, piece: &str) {
        match front {
            Front::Menu(_) | Front::Ours(_) => self.dispatch(Self::piece_pick(front, Some(piece))),
            _ => {}
        }
    }

    /// `front` is picked in the view that is up. One of the menus is the one
    /// that is drawn.
    pub(crate) fn menus_pick(&mut self, front: Front) {
        self.menus.needs_level = false;
        if let Some(pick) = pick_for(&front)
            && self.ui_screens.pick.as_ref().map(front_for).as_ref() != Some(&front)
        {
            // One that is open gives way to it.
            self.dispatch(Action::UiPick(pick));
        }
        if self.menus.picked.as_ref() != Some(&front) {
            self.menus.play.rest();
            self.menus.flow_button = None;
        }
        self.menus.picked = Some(front);
        self.menus.picks = self.menus.picks.wrapping_add(1);
    }

    /// The page is closed and draws none of the menus any more, so none is
    /// picked. The page opens as it does the first time.
    pub(crate) fn menus_closed(&mut self) {
        if self.menus.picked.as_ref().is_some_and(Front::is_menu) {
            self.menus.play.rest();
            self.menus.flow_button = None;
            self.menus.picked = None;
        }
    }

    /// Another screen is drawn: it is the one picked, whoever picked it.
    pub(crate) fn menus_shown(&mut self) {
        self.menus.needs_level = false;
        let front = self.ui_screens.pick.as_ref().map(front_for);
        if self.menus.picked != front {
            self.menus.play.rest();
            self.menus.flow_button = None;
        }
        self.menus.picked = front;
        self.menus.picks = self.menus.picks.wrapping_add(1);
    }

    /// Puts `view` up.
    pub(crate) fn menus_go(&mut self, view: View) -> Result<(), String> {
        if view == View::Design {
            let front = self.menus_picked().ok_or("Pick a screen or a HUD first")?;
            return self.menus_design(&front);
        }
        let open = self.menus_open();
        self.menus.view = view;
        if let Some(front) = open {
            self.menus.picked = Some(front);
        }
        if self.menus_view() != view || !self.of_menus(self.front_page()) {
            self.menus_page()?;
        }
        Ok(())
    }
}

#[cfg(feature = "native")]
impl App {
    /// The word drafts are shared by Screens, Design and the strings table.
    pub(crate) fn menus_save_words(&mut self) {
        self.string_drafts.seal();
        self.dispatch(crate::app::Action::SaveAllStrings);
    }

    /// Ask the normal map opener to return to this screen after the load.
    pub(crate) fn menus_open_map(&mut self, tag: &str, map: &str, actions: &mut Vec<Action>) {
        let screen = Address::tag(&TagKey::new(FourCC(*b"wgit"), tag));
        actions.push(Action::OpenAsset { asset: screen.to_string(), map: Some(map.to_owned()) });
    }

    /// The page with nothing open in it.
    pub(crate) fn menus_page(&mut self) -> Result<(), String> {
        self.frame.chain.restore(None);
        self.open_page("ui")
    }

    /// Opens `front`, to change its pieces.
    pub(crate) fn menus_design(&mut self, front: &Front) -> Result<(), String> {
        let address = match front {
            Front::Hud(name) => return self.menus_hud(name),
            Front::Package(name) => {
                let of = super::hud_kit::names(self).into_iter().find(|(_, hud)| *hud == name.as_str());
                Address::Other { kind: "hud".into(), rest: format!("{}/{name}", of.map_or_else(|| "ui".to_owned(), |(package, _)| package)) }
            }
            Front::Menu(tag) => Address::tag(&TagKey::new(FourCC(*b"wgit"), tag)),
            Front::Ours(name) => Address::Other { kind: "screen".into(), rest: format!("ui/{name}") },
            Front::Parts => return Err("It has no picture of its own".into()),
        };
        self.menus_pick(front.clone());
        if front.is_menu() && self.front_page() != Page::Doc(Doc::Ui) {
            self.menus_page()?;
        }
        self.leave_home();
        let scope = frame::scope_for(&self.frame.chain, self.loaded_map(), None);
        self.frame.chain.open(frame::Link { address, lens: "primary".into(), selection: None, scope });
        Ok(())
    }

    /// HUD `name` of the level, or of the map its pictures are of.
    fn menus_hud(&mut self, name: &str) -> Result<(), String> {
        let of = self.menus_hud_map();
        let front = Front::Hud(name.to_owned());
        if of.is_none() || (self.loaded_map().is_none() && self.hud.own().is_none()) {
            // Browsing disc thumbnails does not open a level for editing.
            self.menus_go(View::Screens)?;
            self.menus_pick(front);
            self.menus.needs_level = true;
            return Ok(());
        }
        self.menus_pick(front);
        if of.as_deref() == self.loaded_map() {
            return self.show_hud_tag(name);
        }
        let map = of.unwrap_or_default();
        if self.hud.own().is_none() || self.hud.opened.as_deref() != Some(map.as_str()) {
            self.dispatch(Action::HudOpenMap(map));
        }
        let id = self.hud.session.as_ref().and_then(|s| s.huds.iter().find(|h| h.name == name)).map(|h| h.id);
        let id = id.ok_or_else(|| format!("no HUD is called {name}"))?;
        self.dispatch(Action::HudPick(id));
        self.open_page("hud")
    }
}

#[cfg(not(feature = "native"))]
impl App {
    pub(crate) fn menus_open_map(&mut self, tag: &str, map: &str, _actions: &mut Vec<Action>) {
        let screen = Address::tag(&TagKey::new(FourCC(*b"wgit"), tag));
        if let Err(why) = self.open_in(map, Some(&screen)) {
            self.error(why);
        }
    }

    pub(crate) fn menus_page(&mut self) -> Result<(), String> {
        self.open_page("ui")
    }

    pub(crate) fn menus_design(&mut self, front: &Front) -> Result<(), String> {
        if matches!(front, Front::Hud(_)) && self.loaded_map().is_none() {
            self.menus_go(View::Screens)?;
            self.menus_pick(front.clone());
            self.menus.needs_level = true;
            return Ok(());
        }
        let address = match front {
            Front::Hud(name) => Address::tag(&TagKey::new(FourCC(*b"nhdt"), name)),
            Front::Package(name) => Address::Other { kind: "hud".into(), rest: format!("ui/{name}") },
            Front::Menu(tag) => {
                // One map is open here, and its menus are changed in it.
                let map = self.ui_screens.map_of(tag);
                if !self.loaded_map().is_some_and(|open| open.eq_ignore_ascii_case(&map)) {
                    self.menus_pick(front.clone());
                    return Err("Its map is not the one that is open. Open it on Home, to change this".into());
                }
                Address::tag(&TagKey::new(FourCC(*b"wgit"), tag))
            }
            Front::Ours(name) => Address::Other { kind: "screen".into(), rest: format!("ui/{name}") },
            Front::Parts => return Err("It has no picture of its own".into()),
        };
        self.menus_pick(front.clone());
        self.open_page(&address.to_string())
    }
}

#[cfg(test)]
#[path = "menus/tests.rs"]
mod tests;
