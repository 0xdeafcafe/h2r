//! Open one of the game's skies: every level of the disc and the maker's own
//! skies, what the picked one is made of with a picture of it from outside,
//! and what of it to take. Nothing changes until one of the buttons at the
//! foot is pressed, and each of those is one step of Undo.

use std::collections::BTreeSet;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use editor_core::map_groups::MapGroup;
use sky_edit::Kind;

use super::{LOOKED, told};
use crate::app::map_pack::Picture;
use crate::app::sky_outside::{camera, draw_outside, reach};
use crate::app::sky_place::{self, Bring, TakeTo};
use crate::app::sky_screen::FAR;
use crate::app::sky_shelf::{Looked, picture_of};
use crate::app::{App, pools};
use crate::theme;
use crate::ui::controls;
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::card::Shot;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, past_tab, scroll};
use crate::ui::kit::{bar, find, form, tabs};
use crate::ui::screens::world::land;
use crate::ui::screens::world::sky::layers;
use crate::ui::shell::Cx;

const POPUP: &str = "###skybox-open-window";
const SIZE: [f32; 2] = [1040.0, 680.0];
/// How wide the side with what a sky is made of is, and how far it goes.
const SIDE: f32 = 360.0;
const SIDES: [f32; 2] = [280.0, 520.0];
/// How high the picture from outside is.
const HIGH: f32 = 208.0;
/// The widest and the narrowest a level's card is.
const CARD: [f32; 2] = [180.0, 260.0];
const FIND_W: f32 = 200.0;
const NAME_W: f32 = 220.0;
/// How high the foot with the buttons is.
const FOOT: f32 = size::DIALOG_BUTTON[1] + 2.0 * space::WORD;

/// Why nothing opens the window: the page's build has a reason.
pub(super) const OFF: Option<&str> = None;

const ALL: usize = 0;
const MULTIPLAYER: usize = 1;
const CAMPAIGN: usize = 2;
const MINE: usize = 3;

/// A level whose sky can be opened.
struct Place {
    map: String,
    name: String,
    group: MapGroup,
    picture: Option<Arc<Picture>>,
    /// How many pieces its sky has, once it is read.
    pieces: Option<usize>,
}

impl Place {
    fn fits(&self, tab: usize, typed: &str) -> bool {
        let group = match tab {
            MULTIPLAYER => matches!(self.group, MapGroup::Multiplayer | MapGroup::MapPack),
            CAMPAIGN => self.group == MapGroup::Campaign,
            _ => true,
        };
        let typed = typed.trim().to_lowercase();
        group && (self.name.to_lowercase().contains(&typed) || self.map.to_lowercase().contains(&typed))
    }

    fn note(&self) -> String {
        match self.pieces {
            None => String::new(),
            Some(1) => "1 piece".to_owned(),
            Some(n) => format!("{n} pieces"),
        }
    }
}

fn places(app: &App) -> Vec<Place> {
    let entries = app.halo2_map_entries();
    let counted = |map: &str| {
        let read = app.sky_shelf.pieces.iter().filter(|p| p.entry.cut.map == map).count();
        (read > 0).then_some(read)
    };
    let of = |map: String| {
        let entry = entries.iter().find(|e| e.stem == map)?;
        let picture = entry.card.and_then(|c| c.picture.clone());
        Some(Place { name: entry.label.to_owned(), group: entry.group, picture, pieces: counted(&map), map })
    };
    app.sky_maps().into_iter().filter_map(of).collect()
}

/// What was asked for of the picked sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Use,
    Add,
    Keep,
}

/// The picture from outside, and what it was drawn of.
struct Drawn {
    map: String,
    orbit: [f32; 2],
    far: f32,
    alone: Option<String>,
    size: [usize; 2],
    picture: Arc<Picture>,
}

pub(super) struct Open {
    /// It opens, or closes, in the next frame.
    wanted: bool,
    leave: bool,
    tab: usize,
    typed: String,
    /// The level whose sky is taken apart.
    picked: Option<String>,
    /// The one of the maker's own that is picked.
    mine: Option<String>,
    /// The level the pointer is on, and the piece.
    over: Option<String>,
    alone: Option<String>,
    /// The pieces that stay behind, by their place among the sky's.
    without: BTreeSet<usize>,
    light: bool,
    fog: bool,
    /// The name it is to be kept under, while that is asked.
    name: Option<String>,
    trouble: Option<String>,
    orbit: [f32; 2],
    far: f32,
    side: f32,
    drawn: Option<Drawn>,
    folded: [bool; 2],
}

impl Default for Open {
    fn default() -> Self {
        Self {
            wanted: false,
            leave: false,
            tab: ALL,
            typed: String::new(),
            picked: None,
            mine: None,
            over: None,
            alone: None,
            without: BTreeSet::new(),
            light: true,
            fog: false,
            name: None,
            trouble: None,
            orbit: [35.0, 14.0],
            far: 2.6,
            side: SIDE,
            drawn: None,
            folded: [false; 2],
        }
    }
}

/// What to bring of a sky with `of` pieces, `without` some of them.
fn bring(of: usize, without: &BTreeSet<usize>, light: bool, fog: bool) -> Bring {
    let keep: Vec<usize> = (0..of).filter(|n| !without.contains(n)).collect();
    Bring { keep: (keep.len() < of).then_some(keep), light, fog }
}

impl Open {
    /// Opens the window in the next frame.
    pub(super) fn ask(&mut self) {
        self.wanted = true;
    }

    /// The sky of the level the pointer is on, for the large picture to wear.
    pub(super) fn wears(&self, app: &App) -> Option<Arc<Looked>> {
        app.sky_looked(self.over.as_ref()?)?.as_ref().ok().cloned()
    }

    fn pick(&mut self, map: &str) {
        if self.picked.as_deref() != Some(map) {
            self.picked = Some(map.to_owned());
            (self.alone, self.trouble, self.name) = (None, None, None);
            self.without.clear();
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(map) = cx.app.sky_shelf.open.take() {
            (self.tab, self.wanted) = (ALL, true);
            self.typed.clear();
            self.pick(&map);
        }
        match cx.app.sky_screen.window_ask.take() {
            Some(true) => self.wanted = true,
            Some(false) => self.leave = true,
            None => {}
        }
        if std::mem::take(&mut self.wanted) {
            cx.app.sky_mine_again();
            cx.app.sky_look_again();
            // How many pieces each has, as the shelf has them.
            self.trouble = cx.app.sky_shelve().err();
            self.name = None;
            ui.open_popup(POPUP);
        }
        let opened = find::window(ui, POPUP, SIZE, || self.window(cx));
        (self.leave, cx.app.sky_screen.window) = (false, opened);
        if !opened {
            self.over = None;
        }
    }

    fn close(&mut self, ui: &Ui) {
        self.over = None;
        ui.close_current_popup();
    }

    fn window(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        // A piece that is carried goes out of the window into the picture.
        if drag::carrying() || self.leave {
            self.close(ui);
            return;
        }
        if ui.is_key_pressed_with_repeat(Key::Escape, false) {
            if self.name.take().is_none() {
                self.close(ui);
                return;
            }
            self.trouble = None;
        }
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = ui.content_region_avail();
        find::title(ui, Icon::Sky, "Open one of the game's skies");
        let top = ui.cursor_screen_pos()[1];
        ui.set_cursor_screen_pos([x + w - size::TOOL - space::ICON, mid(y, top - y, size::TOOL)]);
        if Tool::new("skybox-open-close", Icon::Close, "Close", "Nothing has changed").key(Bound::Own("Esc")).show(ui) {
            self.close(ui);
            return;
        }
        let places = places(cx.app);
        self.head(ui, [x, top], places.len());
        let top = top + size::TOOL + 2.0 * space::ICON;
        let foot = (y + h - FOOT).max(top + 1.0);
        let high = foot - top;
        let list = (w - self.side - size::PANE_GAP).max(1.0);
        ui.set_cursor_screen_pos([x, top]);
        let mut does = None;
        self.over = None;
        scroll(ui, "##skybox-open-list", [list, high], || {
            does = if self.tab == MINE { self.own(cx) } else { self.levels(cx, &places, [list, high]) };
        });
        ui.set_cursor_screen_pos([x + list, top]);
        Splitter { id: "skybox-open-line", upright: true, length: high, after: true, usual: &[SIDE], ends: SIDES }.show(ui, &mut self.side);
        ui.set_cursor_screen_pos([x + w - self.side, top]);
        let looked = self.look(cx);
        scroll(ui, "##skybox-open-side", [self.side, high], || match (&looked, self.tab) {
            (_, MINE) => self.own_side(cx),
            (Some(Ok(looked)), _) => self.made_of(cx, looked),
            (Some(Err(why)), _) => {
                feedback::empty(ui, "skybox-open-none", Icon::Sky, "This sky does not open", why, None, [self.side, high]);
            }
            (None, _) => {
                let (words, hint) = if self.picked.is_some() { ("It is being read", "") } else { ("No sky is picked", "Press a level to see what its sky is made of") };
                feedback::empty(ui, "skybox-open-none", Icon::Sky, words, hint, None, [self.side, high]);
            }
        });
        let looked = looked.and_then(Result::ok);
        self.foot(cx, [x, foot], w, looked.as_deref(), does);
        end_at(ui, [x, y + h]);
    }

    fn head(&mut self, ui: &Ui, [x, y]: [f32; 2], count: usize) {
        ui.set_cursor_screen_pos([x + space::ICON, y + space::ICON]);
        let all = format!("All {count}");
        let words = [
            (&*all, "Every level of the disc"),
            ("Multiplayer", "The levels to play against each other"),
            ("Campaign", "The levels of the campaign"),
            ("Mine", "The skies you have kept, for any level"),
        ];
        if let Some(tab) = tabs::switch(ui, "skybox-open-kind", &words, self.tab) {
            self.tab = tab;
            (self.trouble, self.name) = (None, None);
        }
        ui.same_line_with_spacing(0.0, space::WORD);
        let at = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([at[0], y + space::ICON + mid(0.0, size::TOOL, size::SEARCH)]);
        let (hint, does) = if self.tab == MINE { ("Search my skies", "Shows only what has this in its name") } else { ("Search levels", "Shows only the levels with this in their name") };
        field::search(ui, "skybox-open-find", Tip::new(hint, does), hint, &mut self.typed, FIND_W);
    }

    /// The sky of the picked level; the one the pointer is on is read as well.
    fn look(&mut self, cx: &mut Cx<'_, '_>) -> Option<Result<Arc<Looked>, String>> {
        if self.tab == MINE {
            return None;
        }
        let picked = self.picked.clone()?;
        let unread = |map: &String| cx.app.sky_looked(map).is_none();
        let next = if unread(&picked) { Some(picked.clone()) } else { self.over.clone().filter(unread) };
        if let Some(map) = next
            && let Err(why) = cx.app.sky_look_into(&map)
        {
            return Some(Err(why));
        }
        cx.app.sky_looked(&picked).cloned()
    }

    /// The levels, each by its picture.
    fn levels(&mut self, cx: &mut Cx<'_, '_>, places: &[Place], room: [f32; 2]) -> Option<Does> {
        let ui = cx.ui;
        let shown: Vec<&Place> = places.iter().filter(|p| p.fits(self.tab, &self.typed)).collect();
        if shown.is_empty() {
            let (words, hint) = if places.is_empty() { ("No disc is open", "Open your copy of the game first") } else { ("No level is called that", "Take a letter out of the search, or look under All") };
            feedback::empty(ui, "skybox-open-empty", Icon::Level, words, hint, None, room);
            return None;
        }
        if self.picked.as_ref().is_none_or(|map| places.iter().all(|p| p.map != *map)) {
            self.pick(&shown[0].map);
        }
        let [x, y] = ui.cursor_screen_pos();
        let (across, wide) = grid(room[0]);
        let high = Shot::pick_height(wide) + space::WORD;
        let view = ui.window_pos()[1];
        // One of the cards is a stop for Tab; the arrows go to the others.
        let stop = shown.iter().position(|p| self.picked.as_ref() == Some(&p.map)).unwrap_or(0);
        let mut does = None;
        for (n, place) in shown.iter().enumerate() {
            let at = [x + space::WORD + (n % across) as f32 * (wide + space::WORD), y + space::ICON + (n / across) as f32 * high];
            ui.set_cursor_screen_pos(at);
            // Its picture is read when it is first in view.
            let near = at[1] < view + room[1] && at[1] + high > view;
            let picture = place.picture.as_ref().filter(|_| near);
            let picture = picture.and_then(|p| Some((cx.studio.map_list.picture(cx.gpu, &place.map, p)?, [p.width, p.height])));
            let id = format!("skybox-open-{}", place.map);
            let selected = self.picked.as_ref() == Some(&place.map);
            let note = place.note();
            let tip = Tip::new(&place.name, "Shows what its sky is made of. A double click uses it for this level").key(Bound::Own("Return"));
            let shot = Shot { id: &id, tip, note: &note, picture, icon: Icon::Level, off: None };
            let draw = || shot.pick(ui, wide, selected, "");
            let on = if n == stop { draw() } else { past_tab(ui, draw) };
            if on.clicked || on.focused && !selected && arrowed(ui) {
                self.pick(&place.map);
            }
            if on.hovered {
                self.over = Some(place.map.clone());
                if ui.is_mouse_double_clicked(MouseButton::Left) {
                    does = Some(Does::Use);
                }
            }
        }
        end_at(ui, [x, y + space::ICON + shown.len().div_ceil(across) as f32 * high]);
        does
    }

    /// The maker's own skies by name.
    fn own(&mut self, cx: &mut Cx<'_, '_>) -> Option<Does> {
        let ui = cx.ui;
        let typed = self.typed.trim().to_lowercase();
        let all = cx.app.sky_mine();
        let shown: Vec<_> = all.iter().filter(|(name, _)| name.to_lowercase().contains(&typed)).collect();
        if shown.is_empty() {
            let (words, hint) = if all.is_empty() { ("No sky is kept yet", "Add to my skies keeps one here, for any level") } else { ("No sky is called that", "Take a letter out of the search") };
            feedback::empty(ui, "skybox-open-empty", Icon::Sky, words, hint, None, ui.content_region_avail());
            return None;
        }
        if self.mine.as_ref().is_none_or(|name| all.iter().all(|(n, _)| n != name)) {
            self.mine = Some(shown[0].0.clone());
        }
        let mut does = None;
        for (name, sky) in shown {
            let id = format!("skybox-mine-{name}");
            let note = things(sky.layers.len());
            let hit = Row::new(&id, name).icon(Icon::Sky).list().selected(self.mine.as_ref() == Some(name), true).note(&note).does("A double click uses it for this level").show(ui);
            if hit.clicked {
                self.mine = Some(name.clone());
            }
            if hit.opened {
                does = Some(Does::Use);
            }
        }
        does
    }

    fn own_side(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some((name, sky)) = cx.app.sky_mine().into_iter().find(|(name, _)| self.mine.as_ref() == Some(name)) else { return };
        form::band(ui, "skybox-mine-made", &name, &things(sky.layers.len()), &mut true);
        for layer in sky.layers.iter().rev() {
            let id = format!("skybox-mine-layer-{}", layer.id);
            Row::new(&id, &pools::words(&layer.id)).icon(layers::icon(&layer.kind)).list().note(crate::app::sky_list::kind_name(&layer.kind)).does("What it is made of").show(ui);
        }
        let files = sky_place::files(&sky);
        if !files.is_empty() {
            let words = format!("It has files of its own, which this level's package has to be given: {}", files.join(", "));
            land::say(ui, Level::Warning, &words);
        }
        land::acts(ui, |_| {
            let does = "It is no longer kept. A level that has it keeps it";
            if Button::new("skybox-mine-drop", "Take it out of my skies", does).tone(Tone::Danger).show(ui) {
                let done = cx.app.sky_drop_mine(&name);
                told(cx.app, done);
            }
        });
    }

    /// The picked sky from outside, its pieces and what comes with it.
    fn made_of(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        let picture = self.outside(cx, looked, [w, HIGH]);
        let tip = Tip::new("The sky from outside", "A drag turns it round, and the wheel goes nearer");
        let hit = Stage { id: "skybox-open-outside", tip, picture, icon: Icon::Sky, words: "", busy: false }.show(ui, [w, HIGH]);
        if hit.moved() {
            let [round, up] = hit.turn.map(f32::to_degrees);
            self.orbit = [(self.orbit[0] - round).rem_euclid(360.0), (self.orbit[1] + up).clamp(-20.0, 85.0)];
            self.far = (self.far / hit.nearer).clamp(FAR[0], FAR[1]);
        }
        bar::facts(ui, [x + space::WORD, y + HIGH - space::WORD], w - 2.0 * space::WORD, &cx.app.name_of_map(&looked.map), "from outside");
        ui.set_cursor_screen_pos([x, y + HIGH]);
        let of = looked.sky.layers.len();
        let mut open = !self.folded[0];
        form::band(ui, "skybox-open-made", "What it is made of", &of.to_string(), &mut open);
        self.folded[0] = !open;
        self.alone = None;
        if open {
            self.pieces(cx, looked);
        }
        let mut open = !self.folded[1];
        form::band(ui, "skybox-open-with", "Bring with it", "", &mut open);
        self.folded[1] = !open;
        if open {
            let does = "The sun, the light from the sky and the way the day goes, taken over to this level";
            tick(ui, "skybox-open-light", "Its light, taken over to this level", does, &mut self.light);
            tick(ui, "skybox-open-fog", "Its fog", "The fog that sky gives a level, in place of what this one has", &mut self.fog);
        }
        for note in &looked.notes {
            land::say(ui, Level::Info, note);
        }
    }

    fn pieces(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked) {
        let ui = cx.ui;
        // Return uses the sky, and is no press on the row that has the ring.
        let entered = controls::enter_pressed(ui);
        for (nth, (at, layer)) in looked.sky.layers.iter().enumerate().rev().enumerate() {
            let shape = looked.shown.scene.pieces.iter().find(|p| p.id == layer.id).map(|p| p.shape.triangles.len());
            let note = match shape {
                Some(1) => "1 face".to_owned(),
                Some(n) => format!("{n} faces"),
                None => String::new(),
            };
            let tile = looked.tiles.iter().find(|(id, _)| *id == layer.id).map(|(_, tile)| tile);
            let picture = tile.and_then(|t| cx.studio.map_list.picture(cx.gpu, &format!("sky-looked-{}-{}", looked.map, layer.id), t));
            let name = pools::words(&layer.id);
            let id = format!("skybox-open-piece-{at}");
            let row = Row::new(&id, &name).tick(!self.without.contains(&at)).picture(picture).icon(layers::icon(&layer.kind)).list();
            let row = row.note(&note).does("Ticked, it comes along. Drag it out of the window to put only this in the sky");
            let hit = if nth == 0 { row.show(ui) } else { past_tab(ui, || row.show(ui)) };
            if hit.clicked && !entered && !self.without.remove(&at) {
                self.without.insert(at);
            }
            if hit.at.hovered || hit.at.focused {
                self.alone = Some(layer.id.clone());
            }
            if matches!(layer.kind, Kind::Piece(_)) && cx.app.level_sky().is_some() {
                let what = || Cargo::Entry { of: LOOKED.into(), key: format!("{} {}", looked.map, layer.id) };
                drag::carry(ui, &hit.at, || Carried { what: what(), name: name.clone(), icon: Icon::Mesh, picture, count: 1 });
            }
        }
    }

    /// The picture from outside, drawn again when something of it is another.
    fn outside(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, room: [f32; 2]) -> Option<dear_imgui_rs::TextureId> {
        let size = room.map(|v| v.round().max(16.0) as usize);
        // The one the pointer was on in the frame before.
        let alone = self.alone.clone().filter(|id| looked.shown.scene.pieces.iter().any(|p| p.id == *id));
        let same = |d: &Drawn| d.map == looked.map && d.orbit == self.orbit && d.far == self.far && d.alone == alone && d.size == size;
        if !self.drawn.as_ref().is_some_and(same) {
            let radius = reach(&looked.shown);
            let canvas = draw_outside(&looked.paint, &looked.shown, &camera(self.orbit, self.far, radius), radius, size, alone.as_deref());
            let picture = Arc::new(picture_of(&canvas));
            self.drawn = Some(Drawn { map: looked.map.clone(), orbit: self.orbit, far: self.far, alone, size, picture });
        }
        let picture = Arc::clone(&self.drawn.as_ref()?.picture);
        cx.studio.map_list.picture(cx.gpu, "skybox-open-outside#", &picture)
    }

    /// What will come, and the ways to take it.
    fn foot(&mut self, cx: &mut Cx<'_, '_>, [x, y]: [f32; 2], w: f32, looked: Option<&Looked>, mut does: Option<Does>) {
        let ui = cx.ui;
        let mine = self.tab == MINE;
        let of = looked.map_or(0, |l| l.sky.layers.len());
        let left = of - self.without.iter().filter(|n| **n < of).count();
        let none = match (mine, looked) {
            (true, _) => self.mine.is_none().then_some("Pick one of your skies first"),
            (_, None) => Some("Pick a level whose sky is read first"),
            _ => (left == 0).then_some("Tick a piece of it first"),
        };
        let on_top = none.or(cx.app.level_sky().is_none().then_some("This level has no sky of its own yet. Use this one for the level instead"));
        let cancel = Button::new("skybox-open-cancel", "Cancel", "Closes the window. Nothing changes").key(Bound::Own("Esc")).dialog(ui);
        let words = if self.name.is_some() { "Keep it" } else { "Add to my skies" };
        let keep = Button::new("skybox-open-keep", words, "Keeps it under a name, for any level. Nothing changes here").off(none).dialog(ui);
        let add = Button::new("skybox-open-add", "Add these pieces", "Keeps the sky there is, and puts the ticked pieces before it").off(on_top).dialog(ui);
        let go = Button::new("skybox-open-use", "Use for this level", "Takes the place of the sky there is, one step of Undo").tone(Tone::Primary).key(Bound::Own("Return")).off(none).dialog(ui);
        let row: Vec<(&Button<'_>, Option<Does>)> =
            if mine { vec![(&cancel, None), (&go, Some(Does::Use))] } else { vec![(&cancel, None), (&keep, Some(Does::Keep)), (&add, Some(Does::Add)), (&go, Some(Does::Use))] };
        let wide: f32 = row.iter().map(|(b, _)| b.natural(ui).max(size::DIALOG_BUTTON[0]) + space::WORD).sum();
        let line = y + space::WORD;
        self.said(ui, [x + space::WORD, line], (w - wide - 2.0 * space::WORD).max(1.0), [left, of], mine);
        let mut at = x + w - wide;
        let mut ringed = false;
        for (button, what) in row {
            ui.set_cursor_screen_pos([at, line]);
            let hit = button.show(ui);
            ringed |= theme::keyboard_focus(ui);
            if hit && what.is_none() {
                self.close(ui);
                return;
            }
            does = what.filter(|_| hit).or(does);
            at += button.natural(ui).max(size::DIALOG_BUTTON[0]) + space::WORD;
        }
        if !ringed && controls::enter_pressed(ui) {
            does = Some(Does::Use);
        } else if self.name.is_some() && ui.io().want_text_input() && ui.is_key_pressed_with_repeat(Key::Enter, false) {
            // Return in the name keeps it.
            does = Some(Does::Keep);
        }
        if let Some(does) = does.filter(|_| none.is_none()) {
            let done = if mine { self.wear(cx) } else { looked.map_or(Ok(false), |l| self.take(cx, l, does)) };
            match done {
                Ok(true) => self.close(ui),
                Ok(false) => {}
                Err(why) => self.trouble = Some(why),
            }
        }
    }

    /// At the left of the foot: the name it is kept under, what went wrong, or
    /// how much of it comes.
    fn said(&mut self, ui: &Ui, [x, y]: [f32; 2], room: f32, [left, of]: [usize; 2], mine: bool) {
        ui.set_cursor_screen_pos([x, mid(y, size::DIALOG_BUTTON[1], size::FIELD)]);
        let mut from = x;
        if let Some(name) = &mut self.name {
            let tip = Tip::new("Its name", "What it is called among your skies");
            TextField::new("skybox-open-name", tip, "A name for it", NAME_W.min(room)).show(ui, name);
            from += NAME_W.min(room) + space::WORD;
        }
        ui.set_cursor_screen_pos([from, mid(y, size::DIALOG_BUTTON[1], size::ROW)]);
        let room = (x + room - from).max(1.0);
        if let Some(why) = &self.trouble {
            feedback::message(ui, Level::Warning, why, room);
        } else if self.name.is_none() && (mine || of > 0) {
            let much = if mine { String::new() } else { format!("{left} of {of} pieces. ") };
            feedback::message(ui, Level::Info, &format!("{much}Undo brings this level's sky back."), room);
        }
    }

    /// Gives the level one of the maker's own. Whether the window is done.
    fn wear(&mut self, cx: &mut Cx<'_, '_>) -> Result<bool, String> {
        let Some(name) = &self.mine else { return Ok(false) };
        cx.app.sky_wear_mine(name).map(|()| true)
    }

    /// Takes what is ticked. Whether the window is done.
    fn take(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, does: Does) -> Result<bool, String> {
        let to = match does {
            Does::Use => TakeTo::InPlace,
            Does::Add => TakeTo::OnTop,
            Does::Keep => match self.name.take() {
                Some(name) if !name.trim().is_empty() => {
                    // It stays in the field when it cannot have it.
                    self.name = Some(name.clone());
                    TakeTo::MySkies(name)
                }
                _ => {
                    self.name = Some(cx.app.name_of_map(&looked.map));
                    return Ok(false);
                }
            },
        };
        let bring = bring(looked.sky.layers.len(), &self.without, self.light, self.fog);
        let notes = cx.app.sky_take_part(Some(&looked.map), Some(&looked.path), &bring, to)?;
        notes.into_iter().for_each(|note| cx.app.info(note));
        if does == Does::Keep {
            let name = self.name.take().unwrap_or_default();
            cx.app.info(format!("{} is among your skies", name.trim()));
            return Ok(false);
        }
        Ok(true)
    }
}

/// How many cards are beside each other in `room`, and how wide each is.
fn grid(room: f32) -> (usize, f32) {
    let room = room - space::WORD - size::MARKER;
    let across = ((room / (CARD[0] + space::WORD)).floor() as usize).max(1);
    let wide = (room / across as f32 - space::WORD).floor();
    (across, wide.clamp(1.0, CARD[1]))
}

/// The ring came to a card by an arrow, and not by Tab or a press.
fn arrowed(ui: &Ui) -> bool {
    [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow].into_iter().any(|key| ui.is_key_down(key))
}

fn things(count: usize) -> String {
    if count == 1 { "1 thing".to_owned() } else { format!("{count} things") }
}

/// A tick across the side, with its inset.
fn tick(ui: &Ui, id: &str, words: &str, does: &str, on: &mut bool) {
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, y]);
    button::check(ui, id, &Tip::new(words, does).key(Bound::Own("Space")), on, false, None);
    end_at(ui, [x, y + size::BUTTON]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(map: &str, name: &str, group: MapGroup) -> Place {
        Place { map: map.into(), name: name.into(), group, picture: None, pieces: None }
    }

    #[test]
    fn a_level_is_found_under_its_kind_and_by_either_name() {
        let yard = place("old_yard", "The Yard", MapGroup::Multiplayer);
        let pier = place("pier", "Pier", MapGroup::Campaign);
        assert!(yard.fits(ALL, "") && yard.fits(MULTIPLAYER, "the y") && yard.fits(MULTIPLAYER, "old_"));
        assert!(!yard.fits(CAMPAIGN, "") && pier.fits(CAMPAIGN, "") && !pier.fits(ALL, "yard"));
        assert!(place("late", "Late", MapGroup::MapPack).fits(MULTIPLAYER, ""), "a pack's are played against each other too");
    }

    #[test]
    fn what_is_not_ticked_stays_behind() {
        assert_eq!(bring(3, &BTreeSet::new(), true, false), Bring { keep: None, light: true, fog: false });
        assert_eq!(bring(3, &BTreeSet::from([1]), false, true), Bring { keep: Some(vec![0, 2]), light: false, fog: true });
        // One left out of another sky is nothing to this one.
        assert_eq!(bring(2, &BTreeSet::from([5]), true, true), Bring::ALL);
    }

    #[test]
    fn the_cards_fill_the_list() {
        for room in [300.0, 680.0, 900.0] {
            let (across, wide) = grid(room);
            assert!(across >= 1 && across as f32 * (wide + space::WORD) <= room, "{room}: {across} of {wide}");
        }
        assert_eq!(grid(680.0).0, 3, "three beside each other as the window opens");
    }
}
