//! The level's picture as the game lists it
//! (docs/apps/studio/design/level-picture.md): the frame over the World it
//! is taken in, how the game's screens show it, and the level's name and
//! description. The state is `app::map_picture`'s.

#[cfg(any(feature = "native", feature = "web-screens"))]
use crate::app::screen_kit::ui_kit::preview::level_preview::{Screen, Shape};
use content::map_list::{PREVIEW_H, PREVIEW_W};
use dear_imgui_rs::{Key, TextureId, Ui};

use super::land;
use crate::app::map_picture::{Facts, shape_words, units, words_off};
use crate::app::App;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::picture;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Change, TextField, area};
use crate::ui::kit::form::{Property, band};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::works::Works;
use crate::ui::screens::model::free;
use crate::ui::screens::parts::{inset, thumbnail};
use crate::ui::shell::Cx;
use crate::viewport::framing::{Framing, SHAPE};

pub(super) const ID: &str = "picture";

#[cfg(any(feature = "native", feature = "web-screens"))]
const SHAPES: [(&str, &str); 2] = [("4:3", "The screens as an old television has them"), ("Wide", "The screens in a window of 16 by 9")];
const DESCRIPTION_ROWS: usize = 4;

/// Whether its pane is in front.
pub(super) fn holds(app: &App) -> bool {
    app.map_picture.open() && app.session.is_open()
}

/// What a press does with the frame up, for the status bar.
pub(super) fn hint(app: &App) -> Option<String> {
    app.map_picture.framing().then(|| {
        if app.world_tool() == crate::app::world_tool::WorldTool::Camera {
            "Drag the frame or a corner. Return sets the level picture. The level saves the camera position and turn only.".to_owned()
        } else {
            "Drag or use the arrows to move the frame. Hold Shift to move further. Drag a corner or scroll to resize. Enter takes the picture. Esc leaves framing.".to_owned()
        }
    })
}

/// Lends the World the frame before it is drawn, as `left` has it.
pub(super) fn lend(cx: &mut Cx<'_, '_>, left: Option<Framing>) {
    cx.studio.viewport.crop_source = None;
    let p = &cx.app.map_picture;
    let keys = cx.focused && free(cx.ui);
    cx.studio.viewport.framing = p.framing().then(|| {
        let mut frame = left.unwrap_or_else(|| Framing::new(p.crop));
        // The agent API moves it too.
        frame.crop = p.crop;
        frame.hide_thirds = p.hide_thirds;
        frame.keys = keys;
        frame
    });
}

/// Takes it back into `left`, so that no other page has it, and does what
/// its keys ask.
pub(super) fn take_back(cx: &mut Cx<'_, '_>, left: &mut Option<Framing>) {
    *left = cx.studio.viewport.framing.take();
    let Some(frame) = left else { return };
    cx.app.map_picture.crop = frame.crop;
    let ui = cx.ui;
    if !(cx.focused && free(ui)) {
        return;
    }
    keys::here(|| vec![Works {
        place: "Level picture",
        rows: [
            ("Arrow keys", "Nudge the frame"),
            ("Shift + arrows", "Move it further"),
            ("Enter", "Take the level's picture"),
            ("Esc", "Leave framing"),
        ].into_iter().map(|(key, does)| (key.to_owned(), does.to_owned())).collect(),
    }]);
    // Escape is the World's own (`App::step_out`).
    if ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false) {
        let done = cx.app.picture_from_view();
        say(cx, done);
    }
}

/// Framing actions for either the Picture pane or the Camera tool's pane.
pub(super) fn framing_controls(cx: &mut Cx<'_, '_>, fixed: Option<&str>, id: &str) {
    if !cx.app.map_picture.framing() {
        return;
    }
    crop_preview(cx.ui, crop_source(cx));
    let ui = cx.ui;
    let off = fixed.or_else(|| cx.app.picture_wait());
    let [cancel, take] = camera_actions(ui, [
        Button::new("picture-cancel", "Cancel", "Puts the frame away and keeps the level's picture").key(Bound::Own("Esc")),
        Button::new(id, "Use this view", "What is in the frame becomes the level's picture. Undo puts the old one back")
            .icon(Icon::Picture).tone(Tone::Primary).key(Bound::Own("Enter")).off(off),
    ]);
    if take {
        let done = cx.app.picture_from_view();
        say(cx, done);
    }
    if cancel {
        let done = cx.app.frame_picture(false);
        say(cx, done);
    }
}

/// The camera and crop actions share the same right edge. Each button
/// gets a line of its own if the pair would be too wide.
pub(super) fn camera_actions(ui: &Ui, buttons: [Button<'_>; 2]) -> [bool; 2] {
    let widths = buttons.map(|button| button.natural(ui));
    let mut hit = [false; 2];
    let pad = Pad::sides(space::LEVEL_CARD_INSET, space::GROUP);
    layout::column(ui, |col| col.inset(pad, |body| {
        if widths.iter().sum::<f32>() + 2.0 * space::WORD <= body.width() {
            body.band(size::button(), |line| {
                let cells = [Len::REST, Len::Is(widths[0]), Len::Is(widths[1])];
                layout::across(ui, line.size(), &cells, space::WORD, |n, cell| {
                    if n > 0 {
                        hit[n - 1] = buttons[n - 1].width(cell.width()).show(ui);
                    }
                });
            });
        } else {
            body.gap(space::GROUP);
            for (n, button) in buttons.iter().enumerate() {
                body.band(size::button(), |line| {
                    line.stick(Stick::Right, [widths[n], line.height()]).draw(ui, |cell| {
                        hit[n] = button.width(cell.width()).show(ui);
                    });
                });
            }
        }
    }));
    hit
}

type CropSource = (TextureId, [[f32; 2]; 2]);

fn crop_source(cx: &Cx<'_, '_>) -> Option<CropSource> {
    if !cx.studio.viewport.picture_surface_drawn() || cx.app.picture_wait().is_some() {
        return None;
    }
    let (texture, frame, shown) = cx.studio.viewport.crop_source?;
    Some((texture, cx.app.map_picture.crop.texture_uv(frame, shown)?))
}

fn crop_preview(ui: &Ui, source: Option<CropSource>) {
    layout::column(ui, |column| {
        let pad = Pad { top: space::GROUP, ..Pad::all(space::EDGE) };
        column.inset(pad, |inside| {
            let width = inside.width().min(2.0 * size::VALUE_ROW_NUMBER);
            inside.band((width / SHAPE).ceil(), |line| {
                let (a, b) = line.stick(Stick::Centre, [width, line.height()]).corners();
                if let Some((texture, uv)) = source {
                    picture::part(ui, texture, [a, b], uv, crate::theme::IMAGE);
                } else {
                    let size = format!("{PREVIEW_W} × {PREVIEW_H}");
                    picture::unavailable_at(ui, [a, b], 1.0, &size, "Waiting for the level view");
                }
            });
        });
    });
}

fn say(cx: &mut Cx<'_, '_>, done: Result<(), String>) {
    if let Err(why) = done {
        cx.app.info(why);
    }
}

pub(super) struct LevelPicture {
    picture: bool,
    game: bool,
    words: bool,
    name: Option<Draft<u64>>,
}

impl Default for LevelPicture {
    fn default() -> Self {
        Self { picture: true, game: true, words: true, name: None }
    }
}

impl LevelPicture {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let facts = match cx.app.picture_facts_held() {
            Ok(facts) => facts,
            Err(why) => {
                land::say(ui, Level::Info, &why);
                return;
            }
        };
        #[cfg(not(feature = "native"))]
        if let Some(file) = cx.app.picked_picture(&Self::picker(cx.app)) {
            let done = cx.app.picture_from_file(&file);
            say(cx, done);
        }
        #[cfg(any(feature = "native", feature = "web-screens"))]
        cx.app.sync_picture_previews();
        Area::here(ui, room).scroll(ui, "##level-picture", |col| {
            col.put(|_| band(ui, "picture-set", "Picture", "", &mut self.picture));
            if self.picture {
                col.put(|_| Self::set(cx, &facts));
            }
            col.put(|_| self.details(cx, Some(&facts)));
        });
    }

    pub(super) fn folded() -> Self {
        Self { game: false, words: false, ..Default::default() }
    }

    pub(super) fn details(&mut self, cx: &mut Cx<'_, '_>, facts: Option<&Facts>) {
        let ui = cx.ui;
        #[cfg(any(feature = "native", feature = "web-screens"))]
        let note = SHAPES[Self::shape(cx.app)].0;
        #[cfg(not(any(feature = "native", feature = "web-screens")))]
        let note = "";
        band(ui, "picture-game", "In the game", note, &mut self.game);
        if self.game {
            #[cfg(any(feature = "native", feature = "web-screens"))]
            if facts.is_none() {
                cx.app.sync_picture_previews();
            }
            #[cfg(not(feature = "native"))]
            Self::thumbnail(cx);
            #[cfg(any(feature = "native", feature = "web-screens"))]
            Self::shown(cx);
            #[cfg(not(any(feature = "native", feature = "web-screens")))]
            land::say(ui, Level::Info, "Game menu previews are unavailable in this browser build");
        }
        band(ui, "picture-words", "Name and description", "", &mut self.words);
        if self.words {
            if let Some(facts) = facts {
                self.words(cx, facts);
            } else {
                match cx.app.picture_facts_held() {
                    Ok(facts) => self.words(cx, &facts),
                    Err(why) => land::say(ui, Level::Info, &why),
                }
            }
        } else if self.name.take().is_some() {
            cx.app.map_picture.typed = None;
        }
    }

    /// The ways to set it.
    fn set(cx: &mut Cx<'_, '_>, facts: &Facts) {
        let ui = cx.ui;
        let fixed = facts.fixed.as_deref();
        let up = cx.app.map_picture.framing();
        if up {
            framing_controls(cx, fixed, "picture-use");
        }
        row(ui, |w, buttons| {
            if !up && buttons.show(Button::new("picture-frame", "Frame the view", "Puts a frame of the picture's shape over the level").width(w).off(fixed)) {
                let done = cx.app.frame_picture(true);
                say(cx, done);
            }
            let off = fixed.or((!cx.studio.dialogs).then_some("File pickers open in the window only"));
            if buttons.show(Button::new("picture-file", "From a file…", "The middle of a PNG or JPEG becomes the level's picture").width(w).off(off)) {
                Self::from_file(cx);
            }
        });
        row(ui, |w, buttons| {
            let off = (!facts.older).then_some("It has the picture it was opened with");
            if buttons.show(Button::new("picture-back", "Put it back", "The picture the level had before you changed it here").width(w).off(off)) {
                let done = cx.app.picture_put_back();
                say(cx, done);
            }
            let (word, does, none) = if facts.disc {
                ("The disc's own", "Drops your picture, and the game shows the disc's", "It is the disc's own")
            } else {
                ("No picture", "Takes the picture off", "It has no picture")
            };
            if buttons.show(Button::new("picture-none", word, does).width(w).off((!facts.own).then_some(none))) {
                let done = cx.app.picture_clear();
                say(cx, done);
            }
        });
        if let Some(why) = fixed {
            land::say(ui, Level::Info, why);
        }
        land::say(ui, Level::Info, &kept_words(facts));
    }

    #[cfg(feature = "native")]
    fn from_file(cx: &mut Cx<'_, '_>) {
        if let Some(file) = FileDialog::new().set_title("A picture for the level").add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file() {
            let done = cx.app.picture_from_file(&file);
            say(cx, done);
        }
    }

    #[cfg(not(feature = "native"))]
    fn picker(app: &App) -> String {
        format!("level-picture:{}", app.level)
    }

    #[cfg(not(feature = "native"))]
    fn from_file(cx: &mut Cx<'_, '_>) {
        cx.app.ask_picture(&Self::picker(cx.app));
    }

    #[cfg(not(feature = "native"))]
    fn thumbnail(cx: &mut Cx<'_, '_>) {
        if let Some(picture) = cx.app.picture_thumbnail() {
            Self::preview(cx, "picture-kept", "Level picture", "The picture kept for this level", &picture);
        }
    }

    #[cfg(any(feature = "native", feature = "web-screens"))]
    fn shape(app: &App) -> usize {
        Shape::ALL.iter().position(|s| *s == app.map_picture.shape).unwrap_or(0)
    }

    /// The game's screens with the level on them.
    #[cfg(any(feature = "native", feature = "web-screens"))]
    fn shown(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        inset(ui, Pad::sides(space::EDGE, space::ICON), |_| {
            if let Some(n) = tabs::switch(ui, "picture-shape", &SHAPES, Self::shape(cx.app)) {
                cx.app.map_picture.shape = Shape::ALL[n];
            }
        });
        let shots = match &cx.app.map_picture.previews {
            Some(Ok(shots)) => shots.clone(),
            Some(Err(why)) => {
                let why = why.clone();
                land::say(ui, Level::Info, &why);
                return;
            }
            None => return,
        };
        for (screen, picture) in shots {
            let (id, name, does) = match screen {
                Screen::Select => ("picture-select", "The list", "Where the level is chosen, with it picked"),
                Screen::Lobby => ("picture-lobby", "The lobby", "The lobby once the level is chosen"),
            };
            Self::preview(cx, id, name, does, &picture);
        }
        land::say(ui, Level::Info, "The loading screen shows no level's picture");
    }

    fn preview(cx: &mut Cx<'_, '_>, id: &str, name: &str, does: &str, picture: &std::sync::Arc<crate::app::map_pack::Picture>) {
        let ui = cx.ui;
        let texture = cx.studio.map_list.picture(cx.gpu, id, picture);
        let pad = Pad { top: 0.0, ..Pad::all(space::EDGE) };
        inset(ui, pad, |w| {
            let h = (w * picture.height as f32 / picture.width.max(1) as f32).round();
            let tip = Tip::new(name, does).picture(texture);
            thumbnail(ui, id, &tip, texture, [picture.width, picture.height], [w, h]);
        });
    }

    /// The name and the description.
    fn words(&mut self, cx: &mut Cx<'_, '_>, facts: &Facts) {
        typing(cx, facts, true, |ui, app, typed| {
            let mut changed = false;
            let naming = name_field(ui, app, facts, "picture-name", "picture-name", false, &mut self.name, &mut typed[0]);
            let tip = Tip::new("Description", "What stands under its picture, in 127 characters or fewer");
            Property { id: "picture-description", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                changed |= area(ui, "picture-description", tip, &mut typed[1], [w, DESCRIPTION_ROWS as f32 * size::ROW]);
            });
            (changed, naming)
        });
    }
}

/// Edit the same menu name in the Level Picture and Properties panes.
#[allow(clippy::too_many_arguments)]
pub(super) fn name_field(
    ui: &Ui,
    app: &mut App,
    facts: &Facts,
    row: &str,
    id: &str,
    reset: bool,
    slot: &mut Option<Draft<u64>>,
    preview: &mut String,
) -> bool {
    let of = app.session.world_rev();
    let existing = slot.take().filter(|draft| draft.of == of);
    let editing = existing.is_some();
    let mut draft = existing.unwrap_or_else(|| Draft::new(of, &facts.name).unfocused());
    let tip = Tip::new("Name", "What the game's lists call the level, in 31 characters or fewer")
        .note(goes_words(facts)).key(Bound::Own("F2"));
    let was = facts.was[0].as_deref().filter(|_| reset);
    let change = if was.is_some() { Change::Everywhere } else { Change::None };
    let field = Property { id: row, tip, change, was: was.unwrap_or_default(), fixed: was.is_none(), ..Property::default() };
    let hit = field.show(ui, |w, label| {
        let input = TextField::new(id, tip, "", w);
        match draft.show_checked(ui, input, |name| app.picture_words(Some(name), None)) {
            Some(Some(name)) => *preview = name,
            Some(None) => preview.clone_from(&facts.name),
            None => {
                let f2 = rename::focused(ui) || rename::requested(ui, label);
                if f2 && !ui.is_item_active() {
                    draft.focus();
                }
                if editing || f2 || ui.is_item_active() {
                    draft.text().clone_into(preview);
                    *slot = Some(draft);
                }
            }
        }
    });
    if let Some(was) = was.filter(|_| hit.reset) {
        match app.picture_words(Some(was), None) {
            Ok(()) => {
                *slot = None;
                was.clone_into(preview);
            }
            Err(why) => app.info(why),
        }
    }
    slot.is_some()
}

/// Keeps the previews in step with the words underway. The name field
/// commits on Return. The description is kept when its field is left.
pub(super) fn typing(
    cx: &mut Cx<'_, '_>,
    facts: &Facts,
    counted: bool,
    draw: impl FnOnce(&Ui, &mut App, &mut [String; 2]) -> (bool, bool),
) {
    let ui = cx.ui;
    let mut typed = [facts.name.clone(), cx.app.map_picture.typed.as_ref().map_or_else(|| facts.description.clone(), |typed| typed[1].clone())];
    let (changed, naming) = draw(ui, cx.app, &mut typed);
    if ui.is_key_pressed_with_repeat(Key::Escape, false) {
        cx.app.map_picture.typed = None;
        return;
    }
    let [name, description] = &typed;
    let describing = changed || description != &facts.description;
    if !naming && !describing {
        cx.app.map_picture.typed = None;
        return;
    }
    let off = words_off(&facts.name, description);
    match &off {
        Some(why) => land::say(ui, Level::Warning, why),
        None if counted => land::say(ui, Level::Info, &format!("{} of 31 and {} of 127 characters", units(name), units(description))),
        None => {}
    }
    if describing && !naming && off.is_none() && !ui.is_any_item_active() {
        let done = cx.app.picture_words(None, Some(description));
        cx.app.map_picture.typed = None;
        say(cx, done);
    } else {
        cx.app.map_picture.typed = Some(typed);
    }
}

/// Two buttons side by side across the pane.
fn row(ui: &Ui, draw: impl FnOnce(f32, &mut crate::ui::kit::bar::ActionGroup<'_>)) {
    let pad = Pad { top: space::icon(), ..Pad::all(space::edge()) };
    inset(ui, pad, |w| {
        ui.group(|| crate::ui::kit::bar::action_group_spaced(ui, space::word(), |buttons| draw(land::half(w), buttons)));
    });
}

/// What the picture is, and where a change of it goes.
fn kept_words(facts: &Facts) -> String {
    let is = match (facts.own, facts.disc, facts.size) {
        (true, _, Some([w, h])) => format!("Yours, {w} by {h}"),
        (true, _, None) => "Yours".to_owned(),
        (false, true, _) => "The disc's own".to_owned(),
        (false, false, _) => "None yet".to_owned(),
    };
    format!("{is}. The game's own is {}. {}", shape_words(), goes_words(facts))
}

/// Where a change of the name, the description or the picture goes.
fn goes_words(facts: &Facts) -> &'static str {
    if facts.at_once { "Changes go in the level's package at once" } else { "Changes go in the package you save to, for the main menu" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_whose_the_picture_is_and_where_it_goes() {
        let mut facts = Facts {
            name: "Yard".into(),
            description: String::new(),
            own: false,
            disc: true,
            size: Some([220, 207]),
            package: "mine".into(),
            at_once: false,
            older: false,
            fixed: None,
            was: [None, None],
        };
        assert!(kept_words(&facts).starts_with("The disc's own. The game's own is 220 by 207"));
        facts = Facts { own: true, disc: false, at_once: true, size: Some([880, 828]), ..facts };
        let words = kept_words(&facts);
        assert!(words.starts_with("Yours, 880 by 828.") && words.ends_with("package at once"));
        facts.own = false;
        assert!(kept_words(&facts).starts_with("None yet."));
    }

    #[test]
    fn it_is_in_front_only_with_a_level() {
        let app = App::new();
        assert!(!holds(&app) && hint(&app).is_none());
    }

    #[cfg(feature = "native")]
    #[test]
    fn cancel_puts_the_frame_away_and_keeps_the_picture_pane() {
        use crate::app::Action;
        use crate::app::world_tool::WorldTool;
        use crate::headless::ONE_CONTEXT;
        use crate::play::testing::Temp;
        use crate::script::{Button as Press, Step};

        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let dir = Temp::new("picture-cancel");
        let mut app = App::new();
        app.set_data_root(dir.0.join("data"));
        app.dispatch(Action::OpenSource(dir.map("example")));
        let form = app.session.form_defaults();
        app.save_map_package(&form);
        let mut h = super::super::tests::window(&mut app, WorldTool::Select);
        app.dispatch(Action::LevelPicture);
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(app.map_picture.framing());
        assert!(h.scene.find("pane-world-picture>###picture-use").is_ok());
        let before = app.picture_facts_held().unwrap().size;
        h.step(&mut app, &Step::Click("pane-world-picture>###picture-cancel".into(), Press::Left)).unwrap();
        h.frame(&mut app, 1.0 / 60.0).unwrap();
        assert!(!app.map_picture.framing());
        assert!(app.map_picture.open());
        assert_eq!(app.picture_facts_held().unwrap().size, before);
        assert!(h.scene.find("pane-world-picture>###picture-frame").is_ok());
        assert!(h.scene.find("pane-world-picture>###picture-cancel").is_err());
    }
}
