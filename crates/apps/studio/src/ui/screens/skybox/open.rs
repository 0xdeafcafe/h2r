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
use crate::app::kept_read::Kept;
use crate::app::map_pack::Picture;
use crate::app::sky_outside::{camera, draw_outside, reach};
use crate::app::sky_place::{self, Bring, TakeTo};
use crate::app::sky_screen::FAR;
use crate::app::sky_shelf::{Looked, Place, picture_of};
use crate::app::{App, pools};
use crate::ui::kit::dialog::{Body, Dialog, Foot, PreviewPane};
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::card::{Shot, ShotSize};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, Pad, Stick, column, flow, solve};
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::past_tab;
use crate::ui::kit::{bar, form, tabs};
use crate::ui::screens::world::land;
use crate::ui::screens::world::sky::layers;
use crate::ui::shell::Cx;

const POPUP: &str = "###skybox-open-window";

const ALL: usize = 0;
const MULTIPLAYER: usize = 1;
const CAMPAIGN: usize = 2;
const MINE: usize = 3;

fn fits(place: &Place, tab: usize, typed: &str) -> bool {
    let group = match tab {
        MULTIPLAYER => matches!(place.group, MapGroup::Multiplayer | MapGroup::MapPack),
        CAMPAIGN => place.group == MapGroup::Campaign,
        _ => true,
    };
    let typed = typed.trim().to_lowercase();
    group && (place.name.to_lowercase().contains(&typed) || place.map.to_lowercase().contains(&typed))
}

/// How many pieces the sky of `map` has, once it is read.
fn counted(app: &App, map: &str) -> String {
    match app.sky_shelf.pieces.iter().filter(|p| p.entry.cut.map == map).count() {
        0 => String::new(),
        1 => "1 piece".to_owned(),
        n => format!("{n} pieces"),
    }
}

/// What was asked for of the picked sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Use,
    Add,
    Keep,
}

/// What the picture from outside is drawn of.
#[derive(Clone, PartialEq)]
struct Of {
    map: String,
    hour: Option<u8>,
    orbit: [f32; 2],
    far: f32,
    alone: Option<String>,
    size: [usize; 2],
}

pub(super) struct Open {
    /// It opens, or closes, in the next frame.
    wanted: bool,
    leave: bool,
    tab: usize,
    typed: String,
    /// The level whose sky is taken apart.
    picked: Option<String>,
    /// A double click can arrive before the first read of this level ends.
    use_when_read: bool,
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
    side: Option<f32>,
    drawn: Kept<Of, Picture>,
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
            use_when_read: false,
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
            side: None,
            drawn: Kept::default(),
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
            self.use_when_read = false;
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
        let opening = std::mem::take(&mut self.wanted);
        if opening {
            cx.app.sky_mine_again();
            cx.app.sky_look_again();
            // How many pieces each has, as the shelf has them.
            self.trouble = cx.app.sky_shelve().err();
            self.name = None;
        }
        let mut opened = (opening || ui.is_popup_open(POPUP)) && !self.leave && !drag::carrying();
        Dialog::new(POPUP).title("Open one of the game's skies").close_id("skybox-open-close").sky_picker()
            .show(ui, &mut opened, |d| self.window(cx, d));
        (self.leave, cx.app.sky_screen.window) = (false, opened);
        if !opened {
            self.use_when_read = false;
            self.over = None;
        }
    }

    fn window(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>) -> bool {
        let ui = cx.ui;
        if self.name.is_some() && d.take_escape() {
            self.name = None;
            self.trouble = None;
        }
        let (looked, does) = d.body(|| {
            let places = cx.app.sky_places();
            column(ui, |body| {
                let height = if d.width() < size::EMPTY_WIDTH + size::FORM_LABEL_W { size::SKY_PICKER_TOOLBAR + size::FIELD } else { size::SKY_PICKER_TOOLBAR };
                body.band(height, |_| self.head(ui, places.len(), &mut cx.app.sky_shelf.hour));
            });
            let mut side = self.side;
            let mut does = None;
            let mut looked = None;
            self.over = None;
            let ids = ["##skybox-open-list", "skybox-open-line", "##skybox-open-side"];
            d.split_preview(ids, &mut side, |pane, room| match pane {
                PreviewPane::Choices => {
                    does = if self.tab == MINE { self.own(cx, d) } else { self.levels(cx, d, &places, room) };
                }
                PreviewPane::Detail => {
                    looked = self.look(cx);
                    match (&looked, self.tab) {
                        (_, MINE) => self.own_side(cx),
                        (Some(Ok(looked)), _) => self.made_of(cx, looked),
                        (Some(Err(why)), _) => {
                            feedback::empty(ui, "skybox-open-none", Icon::Sky, "This sky does not open", why, None, room);
                        }
                        (None, _) => {
                            let (words, hint) = if self.picked.is_some() { ("It is being read", "") } else { ("No sky is picked", "Press a level to see what its sky is made of") };
                            feedback::empty(ui, "skybox-open-none", Icon::Sky, words, hint, None, room);
                        }
                    }
                }
            });
            self.side = side;
            if let Some(name) = &mut self.name {
                let tip = Tip::new("Its name", "What it is called among your skies");
                if d.input("Name", "skybox-open-name", tip, "A name for it", name, self.trouble.as_deref()) {
                    self.trouble = None;
                }
            } else if let Some(why) = &self.trouble {
                d.error(why);
            }
            if self.tab != MINE {
                if does == Some(Does::Use) && looked.is_none() {
                    self.use_when_read = true;
                }
                if looked.is_some() && std::mem::take(&mut self.use_when_read) {
                    does = Some(Does::Use);
                }
            }
            (looked.and_then(Result::ok), does)
        });
        self.foot(cx, d, looked.as_deref(), does)
    }

    fn head(&mut self, ui: &Ui, count: usize, hour: &mut Option<u8>) {
        let all = format!("All {count}");
        let words = [
            (&*all, "Every level of the disc"),
            ("Multiplayer", "The levels to play against each other"),
            ("Campaign", "The levels of the campaign"),
            ("Mine", "The skies you have kept, for any level"),
        ];
        let width = ui.content_region_avail()[0];
        let clock = ["Its own hour", "Dawn", "Noon", "Dusk", "Midnight"];
        let hours = [None, Some(6), Some(12), Some(18), Some(0)];
        let clock_width = size::COMBO_MIN;
        let kinds = tabs::switch_width(ui, &words);
        let clocks = clock_width + ui.calc_text_size("At")[0].ceil() + 2.0 * space::icon();
        let stacked = width < kinds + clocks + size::COMBO_MIN + 2.0 * space::WORD;
        let kind_tabs = |this: &mut Self, ui: &Ui| {
            if let Some(tab) = tabs::switch(ui, "skybox-open-kind", &words, this.tab) {
                this.tab = tab;
                this.use_when_read = false;
                (this.trouble, this.name) = (None, None);
            }
        };
        if stacked {
            kind_tabs(self, ui);
        }
        let room = if self.tab == MINE { 0.0 } else { clocks };
        bar::pane_tools(ui, width, room, |end| match end {
            bar::End::Left => {
                bar::action_group_spaced(ui, space::WORD, |row| {
                    if !stacked {
                        row.item(kinds, |ui| kind_tabs(self, ui));
                    }
                    let (hint, does) = if self.tab == MINE {
                        ("Search my skies", "Shows only what has this in its name")
                    } else {
                        ("Search levels", "Shows only the levels with this in their name")
                    };
                    let used = if stacked { 0.0 } else { kinds + space::WORD };
                    let search = (width - room - used - 2.0 * space::WORD).clamp(1.0, size::FORM_LABEL_W);
                    if row.item(search, |ui| field::search(ui, "skybox-open-find", Tip::new(hint, does), hint, &mut self.typed, search)) {
                        self.use_when_read = false;
                    }
                });
            }
            bar::End::Right if room > 0.0 && self.tab != MINE => {
                bar::word(ui, "At");
                let selected = hours.iter().position(|at| *at == *hour).unwrap_or(0);
                let tip = Tip::new("Preview hour", "Shows the picked sky at this hour");
                if let Some(n) = field::Combo::new("skybox-open-hour", tip, clock[selected], clock_width).bar().choose(ui, &clock, selected) {
                    *hour = hours[n];
                }
            }
            _ => {}
        });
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
    fn levels(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>, places: &[Place], room: [f32; 2]) -> Option<Does> {
        let ui = cx.ui;
        let shown: Vec<&Place> = places.iter().filter(|p| fits(p, self.tab, &self.typed)).collect();
        if shown.is_empty() {
            self.picked = None;
            self.use_when_read = false;
            let (words, hint) = if places.is_empty() { ("No disc is open", "Open your copy of the game first") } else { ("No level is called that", "Take a letter out of the search, or look under All") };
            feedback::empty(ui, "skybox-open-empty", Icon::Level, words, hint, None, room);
            return None;
        }
        let current = shown.iter().position(|p| self.picked.as_ref() == Some(&p.map)).unwrap_or(0);
        let stop = if self.name.is_none() { d.step(current, shown.len()) } else { current };
        self.pick(&shown[stop].map);
        let mut does = None;
        column(ui, |body| body.inset(Pad::all(size::dialog_column()), |grid| grid.put(|width| {
            let wide = card_width(width);
            let cards = vec![[wide, Shot::pick_height_as(wide, ShotSize::SkyPicker)]; shown.len()];
            flow(ui, width, [size::dialog_column(); 2], &cards, |n, cell| {
            let place = shown[n];
            // Its picture is read when it is first in view.
            let (a, b) = cell.corners();
            let near = ui.is_rect_visible_min_max(a, b);
            let picture = place.picture.as_ref().filter(|_| near);
            let picture = picture.and_then(|p| Some((cx.studio.map_list.picture(cx.gpu, &place.map, p)?, [p.width, p.height])));
            let id = format!("skybox-open-{}", place.map);
            let selected = self.picked.as_ref() == Some(&place.map);
            let note = counted(cx.app, &place.map);
            let tip = Tip::new(&place.name, "Shows what its sky is made of. A double click uses it for this level").key(Bound::Focused("Return"));
            let shot = Shot { id: &id, tip, note: &note, picture, icon: Icon::Level, off: None };
            // One of the cards is a stop for Tab; the arrows go to the others.
            let draw = || shot.pick_as(ui, cell.width(), selected, "", ShotSize::SkyPicker);
            let on = if n == stop { draw() } else { past_tab(ui, draw) };
            if selected && stop != current {
                ui.set_scroll_here_y(0.5);
            }
            if on.clicked || on.focused && !selected && arrowed(ui) {
                self.pick(&place.map);
            }
            if on.hovered {
                self.over = Some(place.map.clone());
                if ui.is_mouse_double_clicked(MouseButton::Left) {
                    self.pick(&place.map);
                    does = Some(Does::Use);
                }
            }
            });
        })));
        does
    }

    /// The maker's own skies by name.
    fn own(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>) -> Option<Does> {
        let ui = cx.ui;
        let typed = self.typed.trim().to_lowercase();
        let all = cx.app.sky_mine();
        let shown: Vec<_> = all.iter().filter(|(name, _)| name.to_lowercase().contains(&typed)).collect();
        if shown.is_empty() {
            self.mine = None;
            let (words, hint) = if all.is_empty() { ("No sky is kept yet", "Add to my skies keeps one here, for any level") } else { ("No sky is called that", "Take a letter out of the search") };
            feedback::empty(ui, "skybox-open-empty", Icon::Sky, words, hint, None, ui.content_region_avail());
            return None;
        }
        let current = shown.iter().position(|p| self.mine.as_ref() == Some(&p.0)).unwrap_or(0);
        let at = d.step(current, shown.len());
        self.mine = Some(shown[at].0.clone());
        let mut does = None;
        for (name, sky) in shown {
            let id = format!("skybox-mine-{name}");
            let note = things(sky.layers.len());
            let hit = Row::new(&id, name).icon(Icon::Sky).list().selected(self.mine.as_ref() == Some(name), true).note(&note).does("A double click uses it for this level").show(ui);
            if at != current && self.mine.as_ref() == Some(name) {
                ui.set_scroll_here_y(0.5);
            }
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
            Row::new(&id, &pools::words(&layer.id)).icon(layers::icon(&layer.kind)).list().note(crate::app::sky_list::kind_name(&layer.kind)).does("What it is made of").says(ui);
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
        column(ui, |body| {
            body.band(size::SKY_PICKER_OUTSIDE, |area| self.preview(cx, looked, area));
            body.put(|_| self.parts(cx, looked));
        });
    }

    fn preview(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, area: Area) {
        let ui = cx.ui;
        let picture = self.outside(cx, looked, area.size());
        let tip = Tip::new("The sky from outside", "A drag turns it round, and the wheel goes nearer");
        let hit = Stage { id: "skybox-open-outside", tip, picture, icon: Icon::Sky, words: "", busy: false }.show(ui, area.size());
        if hit.moved() {
            let [round, up] = hit.turn.map(f32::to_degrees);
            self.orbit = [(self.orbit[0] - round).rem_euclid(360.0), (self.orbit[1] + up).clamp(-20.0, 85.0)];
            self.far = (self.far / hit.nearer).clamp(FAR[0], FAR[1]);
        }
        let inset = area.pad(Pad::all(space::WORD));
        let ([x, _], [_, foot]) = inset.corners();
        let picked = self.alone.as_ref().and_then(|id| {
            let at = looked.shown.scene.pieces.iter().position(|p| &p.id == id)?;
            let sizes = crate::app::sky_shelf::dimensions(&looked.shown, at);
            Some((pools::words(id), crate::app::sky_shelf::picture_sizes(&sizes)))
        });
        let (name, note) = picked.unwrap_or_else(|| (cx.app.name_of_map(&looked.map), "from outside".to_owned()));
        bar::facts(ui, [x, foot], inset.width(), &name, &note);
    }

    fn parts(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked) {
        let ui = cx.ui;
        let of = looked.opened.sky.layers.len();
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
        let entered = crate::ui::kit::popup_anchor::enter_pressed(ui);
        for (nth, (at, layer)) in looked.opened.sky.layers.iter().enumerate().rev().enumerate() {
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
            let row = Row::new(&id, &name).tick(!self.without.contains(&at)).picture_in(picture, size::SKY_PICKER_PIECE).icon(layers::icon(&layer.kind)).list().pitch(size::TABLE_ROW);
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

    /// The picture from outside, drawn again on a thread when something of it is
    /// another: the one before stands until that is in, unless it is of another
    /// level.
    fn outside(&mut self, cx: &mut Cx<'_, '_>, looked: &Looked, room: [f32; 2]) -> Option<dear_imgui_rs::TextureId> {
        let size = room.map(|v| v.round().max(16.0) as usize);
        // The one the pointer was on in the frame before.
        let alone = self.alone.clone().filter(|id| looked.shown.scene.pieces.iter().any(|p| p.id == *id));
        let key = Of { map: looked.map.clone(), hour: looked.hour, orbit: self.orbit, far: self.far, alone, size };
        let of = key.clone();
        let (paint, shown) = (Arc::clone(&looked.paint), Arc::clone(&looked.shown));
        let job = || move || {
            let radius = reach(&shown);
            picture_of(&draw_outside(&paint, &shown, &camera(of.orbit, of.far, radius), radius, of.size, of.alone.as_deref()))
        };
        let drawn = self.drawn.get(&key, cx.app.reads_kept_aside(), job).filter(|(of, _)| of.map == looked.map);
        let picture = Arc::clone(drawn?.1);
        cx.studio.map_list.picture(cx.gpu, "skybox-open-outside#", &picture)
    }

    /// What will come, and the ways to take it.
    fn foot(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>, looked: Option<&Looked>, mut does: Option<Does>) -> bool {
        let mine = self.tab == MINE;
        let of = looked.map_or(0, |l| l.opened.sky.layers.len());
        let left = of - self.without.iter().filter(|n| **n < of).count();
        let none = match (mine, looked) {
            (true, _) => self.mine.is_none().then_some("Pick one of your skies first"),
            (_, None) => Some("Pick a level whose sky is read first"),
            _ => (left == 0).then_some("Tick a piece of it first"),
        };
        let on_top = none.or(cx.app.level_sky().is_none().then_some("This level has no sky of its own yet. Use this one for the level instead"));
        let cancel = Button::new("skybox-open-cancel", "Cancel", "Closes the window. Nothing changes");
        let naming = self.name.is_some();
        let words = if naming { "Keep it" } else { "Add to my skies" };
        let keep = Button::new("skybox-open-keep", words, "Keeps it under a name, for any level. Nothing changes here").off(none);
        let add = Button::new("skybox-open-add", "Add these pieces", "Puts the ticked pieces before the current sky").off(on_top);
        let go = Button::new("skybox-open-use", "Use for this level", "Replaces this level's sky in one undo step").tone(Tone::Primary).off(none);
        if !mine && looked.is_some() {
            let history = if cx.app.level_sky().is_some() { ". This level's sky is kept in History." } else { "" };
            d.note(format!("{left} of {of} pieces{history}"));
        }
        let mut choices = vec![(Foot::Does, go, Some(Does::Use))];
        if naming {
            let empty = self.name.as_ref().is_some_and(|s| s.trim().is_empty());
            choices = vec![(Foot::Does, keep.tone(Tone::Primary).off(none.or(empty.then_some("Type a name first"))), Some(Does::Keep))];
        } else if !mine {
            choices.extend([(Foot::Other, add, Some(Does::Add)), (Foot::Other, keep, Some(Does::Keep))]);
        }
        choices.push((Foot::Leaves, cancel, None));
        let buttons: Vec<_> = choices.iter().map(|&(role, button, _)| (role, button)).collect();
        if let Some(i) = d.button_index(&buttons) {
            let Some(chosen) = choices[i].2 else { return true };
            does = Some(chosen);
        }
        if let Some(does) = does.filter(|_| none.is_none()) {
            let result = if mine { self.wear(cx) } else { looked.map_or(Ok(false), |l| self.take(cx, l, does)) };
            match result {
                Ok(done) => return done,
                Err(why) => self.trouble = Some(why),
            }
        }
        false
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
        let bring = bring(looked.opened.sky.layers.len(), &self.without, self.light, self.fog);
        let notes = cx.app.sky_take_opened(&looked.opened, &bring, to)?;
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
fn card_width(room: f32) -> f32 {
    let columns = solve(&[Len::REST; 3], room, size::dialog_column());
    columns.into_iter().map(|(_, width)| width).fold(size::LEFT.0, f32::min).clamp(size::LEVEL_CARD, size::LEFT.0).min(room)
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
    button::check(ui, id, &Tip::new(words, does).key(Bound::Focused("Space")), on, false, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(map: &str, name: &str, group: MapGroup) -> Place {
        Place { map: map.into(), name: name.into(), group, picture: None }
    }

    #[test]
    fn a_level_is_found_under_its_kind_and_by_either_name() {
        let yard = place("old_yard", "The Yard", MapGroup::Multiplayer);
        let pier = place("pier", "Pier", MapGroup::Campaign);
        assert!(fits(&yard, ALL, "") && fits(&yard, MULTIPLAYER, "the y") && fits(&yard, MULTIPLAYER, "old_"));
        assert!(!fits(&yard, CAMPAIGN, "") && fits(&pier, CAMPAIGN, "") && !fits(&pier, ALL, "yard"));
        let late = place("late", "Late", MapGroup::MapPack);
        assert!(fits(&late, MULTIPLAYER, ""), "a pack's are played against each other too");
    }

    #[test]
    fn changing_levels_forgets_a_double_click_while_the_sky_is_loading() {
        let mut open = Open::default();
        open.pick("coagulation");
        open.use_when_read = true;
        open.pick("coagulation");
        assert!(open.use_when_read);
        open.pick("lockout");
        assert!(!open.use_when_read);
    }

    #[test]
    fn what_is_not_ticked_stays_behind() {
        assert_eq!(bring(3, &BTreeSet::new(), true, false), Bring { keep: None, light: true, fog: false });
        assert_eq!(bring(3, &BTreeSet::from([1]), false, true), Bring { keep: Some(vec![0, 2]), light: false, fog: true });
        // One left out of another sky is nothing to this one.
        assert_eq!(bring(2, &BTreeSet::from([5]), true, true), Bring::ALL);
    }

    #[test]
    fn the_cards_make_room_for_three_at_the_drawn_width() {
        let wide = card_width(656.0);
        assert!(3.0 * wide + 2.0 * size::dialog_column() <= 656.0);
        assert_eq!(card_width(300.0), size::LEVEL_CARD);
        assert_eq!(card_width(100.0), 100.0);
    }
}
