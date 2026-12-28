//! The screen or the HUD picked: what it is, the states it can be in, what
//! the checks found, the level the game shows behind it and the pictures it
//! draws. The picture itself is large in the document ([`super::shelf`]).

use map::FourCC;

use super::{name, open, open_off};
use crate::ui::screens::ui_flow;
use crate::app::menus::MenusAction;
use crate::app::menus::places::{Place, name_of};
use crate::app::pieces::Front;
use crate::app::ui_screens::edit::EditAction;
use crate::app::ui_screens::edit::ours::SCREENS_DIR;
use crate::app::ui_screens::menu::Extras;
use crate::app::ui_screens::scene::{Step, clock};
use crate::app::{Action, Pick};
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Number;
use crate::ui::kit::findings::Finding;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::{self as icons, Icon};
use crate::ui::kit::menu;
use crate::ui::picture_actions;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::words::Words;
use crate::ui::screens::parts::{fact, leaf, open_tag, opens, words_in};
use crate::ui::shell::Cx;

#[cfg(feature = "native")]
const NO_DIALOG: &str = "There is no file dialog here: ui.render takes the path";

/// The bands under the picture, and whether each is open.
struct Bands {
    facts: bool,
    states: bool,
    checks: bool,
    scene: bool,
    draws: bool,
}

pub(super) struct About {
    bands: Bands,
    /// The package a HUD is of, by the HUD's name.
    package: Option<(String, String)>,
    /// The images of the drawing at rest of this number, each once.
    draws: Option<(u64, Vec<(String, i16)>)>,
}

impl Default for About {
    fn default() -> Self {
        let bands = Bands { facts: true, states: true, checks: true, scene: true, draws: false };
        Self { bands, draws: None, package: None }
    }
}

/// A switch in a row of its own. Whether it was turned.
fn tick(cx: &Cx<'_, '_>, id: &str, tip: Tip<'_>, on: &mut bool) -> bool {
    Property { id, tip, fixed: true, ..Property::default() }.tick(cx.ui, on)
}

impl About {
    /// `front` is what is picked, and `step` how far the scene behind it is.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>, step: Step) {
        let ui = cx.ui;
        if let Some(front) = front.filter(|front| front.is_hud()) {
            let room = cx.room;
            return scroll(ui, "##ui-hud-about", room, || self.hud(cx, front));
        }
        let Some(pick) = cx.app.ui_screens.pick.clone().filter(|_| front.is_some()) else {
            feedback::empty(ui, "ui-about-none", Icon::Picture, "Nothing is picked", "Pick a screen or a HUD to see it", None, cx.room);
            return;
        };
        let room = cx.room;
        scroll(ui, "##ui-screen-about", room, || {
            head(cx, &pick);
            self.facts(cx, &pick);
            self.states(cx, &pick);
            match &pick {
                Pick::Native { .. } => self.checks(cx, &pick),
                Pick::Retail { .. } => self.scene(cx, step),
            }
            if let Some(front) = front {
                ui_flow::goes_to(cx, front);
            }
            self.draws(cx);
        });
    }

    /// A HUD: whose it is, where it is read from, and the way into it.
    fn hud(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        icons::draw(ui, Icon::Picture, [x + space::EDGE, y + space::EDGE]);
        ui.set_cursor_screen_pos([x + space::EDGE + size::ICON + space::ICON, y + space::EDGE]);
        Words::Strong.show(ui, &cx.studio.fonts(), &name_of(front));
        let at = y + space::EDGE + size::ROW + space::ICON;
        ui.set_cursor_screen_pos([x + space::EDGE, at]);
        let wide = ui.content_region_avail()[0] - space::EDGE;
        let does = "Shows its pieces, to move and change them";
        if Button::new("ui-about-open", "Open", does).key(Bound::Own("Return")).tone(Tone::Primary).width(wide).show(ui) {
            cx.actions.push(Action::Menus(MenusAction::Design(front.clone())));
        }
        end_at(ui, [x, at + size::BUTTON + space::EDGE]);
        if !opens(ui, "ui-facts", "HUD", "", &mut self.bands.facts) {
            return;
        }
        match front {
            Front::Hud(name) => {
                fact(ui, "ui-tag", "HUD", name, &name_of(front));
                if cx.app.menus_needs_level(front) {
                    words_in(ui, "Open a level to read its HUD.");
                    return;
                }
                let map = cx.app.menus_hud_map().unwrap_or_default();
                fact(ui, "ui-map", "Level", "The level it is read from, and changed in", &map);
                let of = cx.app.menus_huds().into_iter().find(|e| e.name == *name);
                if let Some(of) = of {
                    fact(ui, "ui-for", "Drawn for", "Who sees it", of.of);
                    if of.empty {
                        words_in(ui, "It has no pieces, so the game draws nothing for it");
                    }
                }
            }
            Front::Package(name) => {
                if self.package.as_ref().is_none_or(|(of, _)| of != name) {
                    let of = crate::app::hud_kit::names(cx.app).into_iter().find(|(_, hud)| *hud == name.as_str());
                    self.package = Some((name.clone(), of.map_or_else(|| "ick".to_owned(), |(package, _)| package)));
                }
                let package = self.package.as_ref().map(|(_, package)| package.as_str()).unwrap_or_default();
                fact(ui, "ui-package", "Package", "It is drawn over the game's own HUD while this package is on", package);
            }
            _ => {}
        }
        fact(ui, "ui-place", "Met", "Where a player comes to it", Place::of(front).words().0);
    }

    fn facts(&mut self, cx: &mut Cx<'_, '_>, pick: &Pick) {
        let ui = cx.ui;
        if !opens(ui, "ui-facts", "Screen", "", &mut self.bands.facts) {
            return;
        }
        match pick {
            Pick::Native { screen, .. } => {
                if let Some(spec) = cx.app.ui_screens.spec() {
                    fact(ui, "ui-title", "Title", "The words at its top", &spec.title);
                    fact(ui, "ui-rows", "Rows", "How many rows its list has in this state", &spec.rows.len().to_string());
                }
                let edit = &cx.app.ui_screens.edit;
                // A page has no checkout to name.
                let checkout = edit.ours.checkout_path().filter(|_| cfg!(feature = "native"));
                let dir = checkout.map_or_else(|| SCREENS_DIR.to_owned(), |c| c.join(SCREENS_DIR).display().to_string());
                fact(ui, "ui-file", "File", &dir, &format!("{screen}.yaml"));
                if edit.ours.changed_on_disk().contains(screen) {
                    words_in(ui, "Its file was changed outside ick. Save writes over it, and Undo takes your changes back.");
                }
            }
            Pick::Retail { tag, .. } => {
                let map = cx.app.ui_screens.map_of(tag);
                fact(ui, "ui-tag", "Screen", tag, &name(pick));
                fact(ui, "ui-map", "Level", "The level it is read from, and changed in", &map);
                fact(ui, "ui-place", "Met", "Where a player comes to it", Place::of(&Front::Menu(tag.clone())).words().0);
                if map == crate::app::ui_screens::ingame::SHARED_MAP {
                    words_in(ui, "Every level has its own copy. Open one to change the one it shows.");
                }
            }
        }
        let pieces = cx.app.ui_screens.edit_view().map_or(0, |v| v.widgets.len());
        fact(ui, "ui-pieces", "Pieces", "The texts, pictures and lists it is made of", &pieces.to_string());
    }

    /// The states of a screen of ours, the samples of one of the game's.
    fn states(&mut self, cx: &mut Cx<'_, '_>, pick: &Pick) {
        let ui = cx.ui;
        let (all, on) = cx.app.ui_screens.states();
        if all.len() < 2 {
            return;
        }
        let (words, does) = match pick {
            Pick::Native { .. } => ("States", "Shows it like this: which row is lit, what is open"),
            Pick::Retail { .. } => ("Samples", "Fills its lists with this"),
        };
        if !opens(ui, "ui-states-of", words, &all.len().to_string(), &mut self.bands.states) {
            return;
        }
        for (n, state) in all.iter().enumerate() {
            let words = state.as_deref().unwrap_or("As the disc has it");
            let hit = Row::new(&format!("ui-state-{n}"), words).list().does(does).selected(n == on, cx.focused).show(ui);
            let to = match pick {
                Pick::Native { screen, .. } => Pick::Native { screen: screen.clone(), state: state.clone().unwrap_or_default() },
                Pick::Retail { tag, .. } => Pick::Retail { tag: tag.clone(), sample: state.clone() },
            };
            if hit.opened {
                open(cx, &to);
            } else if hit.clicked && n != on {
                cx.actions.push(Action::UiPick(to));
            }
        }
    }

    /// What the checks found, each with the pieces it is about.
    fn checks(&mut self, cx: &mut Cx<'_, '_>, pick: &Pick) {
        let ui = cx.ui;
        let Some((found, skipped)) = cx.app.ui_screens.shot().map(|s| (s.findings.clone(), s.skipped.clone())) else { return };
        if !opens(ui, "ui-checks", "Checks", &found.len().to_string(), &mut self.bands.checks) {
            return;
        }
        if found.is_empty() {
            words_in(ui, "Every check passes");
        }
        let off = open_off(cx.app, pick);
        for (n, f) in found.iter().enumerate() {
            let place = f.pieces.join(", ");
            let id = format!("ui-found-{n}");
            let row = Finding::new(&id, Level::Error, &f.text, &place).does(off.unwrap_or("Opens the screen with the piece picked"));
            if row.show(ui).0.is_some() && off.is_none() {
                open(cx, pick);
                cx.actions.push(Action::UiEdit(EditAction::Select(f.pieces.first().cloned())));
            }
        }
        if !skipped.is_empty() {
            words_in(ui, &format!("Not looked at without the disc: {}", skipped.join(", ")));
        }
    }

    /// The menu's level and its characters behind one of the game's
    /// screens (docs/apps/studio/main-menu.md).
    fn scene(&mut self, cx: &mut Cx<'_, '_>, step: Step) {
        let ui = cx.ui;
        let Some(extras) = cx.app.ui_screens.menu_extras().filter(|e| !e.in_game).cloned() else { return };
        if !opens(ui, "ui-scene", "3D scene", "", &mut self.bands.scene) {
            return;
        }
        self.scene_rows(cx, step, &extras);
    }

    /// The browser build does not draw it.
    #[cfg(not(feature = "native"))]
    fn scene_rows(&mut self, cx: &mut Cx<'_, '_>, _step: Step, _extras: &Extras) {
        words_in(cx.ui, crate::app::ui_screens::SCENE_OFF);
    }

    /// Its switch, and once it is on its camera and its characters.
    #[cfg(feature = "native")]
    fn scene_rows(&mut self, cx: &mut Cx<'_, '_>, step: Step, extras: &Extras) {
        let ui = cx.ui;
        let mut on = cx.app.ui_screens.scene.on;
        if tick(cx, "ui-scene-on", Tip::new("Show it", "Draws the main menu's level behind the screen, and its characters"), &mut on) {
            cx.app.ui_screens.set_scene_on(on);
        }
        if !on {
            return;
        }
        let scene = &mut cx.app.ui_screens.scene;
        if let Some(end) = scene.ticks() {
            let does = format!("Where the menu's camera is on its flight, at {} of {}", clock(scene.tick()), clock(end));
            let (mut at, tip) = (scene.tick() as f32, Tip::new("Camera", &does));
            let mut to = None;
            Property { id: "ui-flight", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                to = Number::new("ui-flight", tip, w).step(1.0, 0).ends([0.0, end as f32]).unit("ticks").show(ui, &mut at).then_some(at);
            });
            if let Some(to) = to {
                scene.set_tick(to.round() as u32);
            }
        }
        let pane: Vec<_> = extras.shown_scenes().cloned().collect();
        for (n, s) in pane.iter().enumerate() {
            let words = if s.objects.is_empty() { format!("Scene {}", s.index + 1) } else { s.objects.join(", ") };
            let mut shown = cx.app.ui_screens.scene.shown(&extras.tag, &pane, n);
            if tick(cx, &format!("ui-scene-{}", s.index), Tip::new(&words, "Shows these characters"), &mut shown) {
                cx.app.ui_screens.show_scene(s.index, shown);
            }
            if let Some(why) = cx.app.ui_screens.scene.model_error(s).filter(|_| shown) {
                words_in(ui, why);
            }
        }
        match step {
            Step::Loading | Step::Drawing => {
                crate::perf::keep_drawing("ui-scene");
                words_in(ui, if step == Step::Loading { "Reading the menu's level" } else { "Drawing it" });
            }
            Step::Done => {
                let scene = &cx.app.ui_screens.scene;
                if let Some(why) = scene.error().or(scene.backdrop_error()) {
                    feedback::explain(ui, Level::Warning, why, ui.content_region_avail()[0]);
                } else if !pane.is_empty() {
                    words_in(ui, "They stand at rest. The game's own script moves and lights them.");
                }
            }
        }
    }

    /// The bitmaps it draws, each once.
    fn draws(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(rev) = cx.app.ui_screens.shot().map(|s| s.rev) else { return };
        if self.draws.as_ref().is_none_or(|(at, _)| *at != rev) {
            let elements = cx.app.ui_screens.menu_elements();
            // None while the disc's bytes for them are on their way.
            if elements.is_empty() {
                return;
            }
            let mut all: Vec<(String, i16)> = elements.into_iter().filter_map(|e| e.bitmap).collect();
            all.sort();
            all.dedup();
            self.draws = Some((rev, all));
        }
        let Some((_, all)) = &self.draws else { return };
        if all.is_empty() || !opens(ui, "ui-draws", "Pictures it draws", &all.len().to_string(), &mut self.bands.draws) {
            return;
        }
        for (path, image) in all {
            let Ok(image) = usize::try_from(*image) else { continue };
            let id = format!("ui-draws-{path}-{image}");
            let list = format!("##{id}-make");
            let does = format!("{path}, image {image}");
            let note = image.to_string();
            let hit = Row::new(&id, leaf(path)).list().icon(Icon::Picture).note(&note).does(&does)
                .trail_on_hover(Icon::Star, "Make", "Make a new one or update this one").show(ui);
            if hit.trail {
                menu::open_below(ui, &list, false);
            }
            let context = menu::context(ui, &id, &hit.at);
            let _list = context.or_else(|| menu::popup(ui, &list));
            if _list.is_some() || hit.clicked || hit.at.focused {
                let target = picture_actions::bitmap_for(cx.app, path, image);
                if _list.is_some() && let Some(update) = picture_actions::choices(ui, None) {
                    picture_actions::start(cx.actions, target.clone(), update);
                }
                picture_actions::remember(cx.app, target, hit.clicked || hit.at.focused);
            }
            drop(_list);
            if hit.opened {
                open_tag(cx.app, FourCC(*b"bitm"), path, cx.actions);
            }
        }
    }
}

/// Its name and what can be done with it.
fn head(cx: &mut Cx<'_, '_>, pick: &Pick) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let mut at = y + space::EDGE;
    icons::draw(ui, Icon::Picture, [x + space::EDGE, at]);
    ui.set_cursor_screen_pos([x + space::EDGE + size::ICON + space::ICON, at]);
    Words::Strong.show(ui, &cx.studio.fonts(), &name(pick));
    at += size::ROW + space::ICON;
    ui.set_cursor_screen_pos([x + space::EDGE, at]);
    let half = ((w - space::word()) * 0.5).floor();
    let off = open_off(cx.app, pick);
    bar::action_group_spaced(ui, space::word(), |row| {
        if row.show(Button::new("ui-about-open", "Open", "Shows its pieces, to move and change them").key(Bound::Own("Return")).tone(Tone::Primary).width(half).off(off)) {
            open(cx, pick);
        }
        row.item(half, |_| export(cx, half));
    });
    end_at(ui, [x, at + size::BUTTON + space::EDGE]);
}

#[cfg(feature = "native")]
fn export(cx: &mut Cx<'_, '_>, wide: f32) {
    let off = (!cx.studio.dialogs).then_some(NO_DIALOG);
    let does = "Writes its picture, its pieces as JSON and a sheet of every screen into a folder outside any Git checkout";
    if Button::new("ui-about-export", "Export\u{2026}", does).width(wide).off(off).show(cx.ui)
        && let Some(dir) = FileDialog::new().set_title("Export the screen into a folder").pick_folder()
    {
        cx.actions.push(Action::UiExport(dir));
    }
}

#[cfg(not(feature = "native"))]
fn export(cx: &mut Cx<'_, '_>, wide: f32) {
    let does = "Downloads its picture and its pieces as JSON, and its file once it is changed";
    if Button::new("ui-about-export", "Export", does).width(wide).show(cx.ui) {
        cx.actions.push(Action::UiExport);
    }
}
