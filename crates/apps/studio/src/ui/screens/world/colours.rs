//! The level's colours and pictures changed together: the sheet under the
//! picture, what is done to the ticked ones at its right, and the level as
//! it was beside the level as it is to be
//! (docs/apps/studio/design/colour.md, "Change many").

#[cfg(feature = "native")]
use std::sync::Arc;

#[cfg(feature = "native")]
use bitmap_edit::Recolour;
#[cfg(feature = "native")]
use dear_imgui_rs::Ui;

#[cfg(feature = "native")]
use super::swatch::Made;
use crate::app::App;
#[cfg(feature = "native")]
use crate::app::colours::together::picture_of;
#[cfg(feature = "native")]
use crate::app::map_pack::Picture;
#[cfg(feature = "native")]
use crate::play::pane_size;
#[cfg(feature = "native")]
use crate::ui::kit::bar;
#[cfg(feature = "native")]
use crate::ui::kit::button::Tool;
#[cfg(feature = "native")]
use crate::ui::kit::colour::dropper;
use crate::ui::kit::colour::many::{self, Face};
#[cfg(feature = "native")]
use crate::ui::kit::colour::many::{Shows, in_corner};
use crate::ui::kit::icon::Icon;
#[cfg(feature = "native")]
use crate::ui::kit::icon;
#[cfg(feature = "native")]
use crate::ui::kit::split::split;
#[cfg(feature = "native")]
use crate::ui::kit::tabs::{switch, switch_width};
#[cfg(feature = "native")]
use crate::ui::kit::tips::Tip;
use crate::ui::kit::layout::Area;
#[cfg(feature = "native")]
use crate::ui::kit::{layout::{Pad, Stick}, marks::Over};
use crate::ui::kit::tokens::size;
#[cfg(feature = "native")]
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::{Cell, Cx, Pane, Place};

const SHEET: &str = "colours-sheet";
const CHANGES: &str = "colours-change";
/// Before the names of the pictures the window keeps for this.
#[cfg(feature = "native")]
const PREFIX: &str = "level-colours-";

#[cfg(feature = "native")]
const SHOWS: [(&str, &str); 3] = [
    ("Before", "The level as it was when the colours were opened"),
    ("Now", "The level as it is to be"),
    ("Both", "Before at the left of a line, now at its right. Drag the line"),
];

pub(super) struct Together {
    open: bool,
    /// The pictures of the sheet, each with the recipe it had in its corner
    /// and the one it is to have on the rest. All of it is the same twice.
    #[cfg(feature = "native")]
    faces: Made<[Recolour; 2]>,
    /// Where the line is, a share of the picture from its left.
    #[cfg(feature = "native")]
    line: f32,
}

impl Default for Together {
    fn default() -> Self {
        Self {
            open: false,
            #[cfg(feature = "native")]
            faces: Made::new(PREFIX),
            #[cfg(feature = "native")]
            line: 0.5,
        }
    }
}

/// The two panes, for as long as the level's colours are being changed.
pub(super) fn panes(app: &App) -> Vec<Pane> {
    if !app.level_colours_open() {
        return Vec::new();
    }
    let (sheet, changes, height) = if many::textures_open() {
        ("Textures", "Recolour", size::LEVEL_TEXTURES_FOOT)
    } else {
        ("Colours", "Change many", size::LEVEL_COLOURS_FOOT)
    };
    vec![
        Pane::new(SHEET, sheet, Icon::Colour, Place::Foot).size_when_front(height),
        Pane::new(CHANGES, changes, Icon::Colour, Place::Right).size(size::RIGHT.0),
    ]
}

/// Match the count on the picture and in the status bar, leaving the tab short.
pub(super) fn pane_title(app: &App, id: &str) -> Option<String> {
    (id == CHANGES && app.level_colours_open() && many::textures_open())
        .then(|| format!("Recolour {}", many::count()[0]))
}

/// What the status bar says meanwhile.
pub(super) fn status(app: &App) -> Option<(String, Cell)> {
    if !app.level_colours_open() {
        return None;
    }
    let [changed, all] = many::count();
    let does = "How many of the level's colours and pictures are changed. Other levels keep theirs";
    let kind = if many::textures_open() { "pictures" } else { "colours" };
    let cell = Cell { id: "world-colours", words: format!("{changed} of {all} {kind}, this level only"), does, acts: false };
    #[cfg(feature = "native")]
    let hint = "The level follows as you drag. Keep makes it one step of Undo.";
    #[cfg(not(feature = "native"))]
    let hint = "Keep makes it one step of Undo.";
    Some((hint.to_owned(), cell))
}

/// The comparison commands are the World's main tools while Change many is in front.
#[cfg(feature = "native")]
pub(super) fn in_front(app: &App) -> bool {
    app.level_colours_open() && !many::textures_open() && app.frame.panes.rect(CHANGES).is_some()
}

/// How wide [`Together::tools`] is, none while it is put away.
#[cfg(feature = "native")]
pub(super) fn width(ui: &Ui, app: &App) -> f32 {
    if !app.level_colours_open() {
        return 0.0;
    }
    let word = ui.calc_text_size("Shows")[0].ceil() + 2.0 * space::ICON;
    let pick = if many::textures_open() {
        bar::next_width() + ui.calc_text_size("Pick from the level")[0].ceil()
    } else {
        0.0
    };
    word + switch_width(ui, &SHOWS) + bar::gap_width() + size::TOOL + pick + bar::gap_width()
}

/// The eyedropper, and which level the picture shows.
#[cfg(feature = "native")]
pub(super) fn tools(ui: &Ui, app: &App) {
    if !app.level_colours_open() {
        return;
    }
    let textures = many::textures_open();
    if !textures {
        eyedropper(ui);
        bar::gap(ui);
    }
    bar::word(ui, "Shows");
    let on = Shows::ALL.iter().position(|s| *s == many::shows()).unwrap_or(1);
    let off = app.colours_no_picture();
    {
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        if let Some(n) = bar::centred(ui, size::field(), || switch(ui, "world-colours-shows", &SHOWS, on))
            .filter(|_| off.is_none())
        {
            many::show(Shows::ALL[n]);
        }
    }
    if textures {
        bar::gap(ui);
        eyedropper(ui);
        bar::next(ui);
        bar::said(ui, "Pick from the level");
    }
    bar::gap(ui);
}

#[cfg(feature = "native")]
fn eyedropper(ui: &Ui) {
    let does = "Takes a colour from anything in the window, the level's picture included";
    if Tool::new("world-dropper", Icon::Dropper, "Eyedropper", does).key(dropper::KEY).off(dropper::why_not()).show(ui) {
        dropper::start();
    }
}

impl Together {
    /// Once a frame, before the picture. The panes come with the first.
    pub(super) fn follow(&mut self, cx: &mut Cx<'_, '_>, showing_environment: bool) {
        let open = cx.app.level_colours_open();
        if open {
            many::hold(cx.ui);
            #[cfg(feature = "native")]
            many::copies(cx.app.pictures_copies());
        }
        if open == self.open {
            return;
        }
        if open {
            // Let an already requested Sky or Lighting section have its frame.
            if showing_environment {
                return;
            }
            // A picture of the window is drawn by another shell than the
            // window's own: the panes that were already there stay as they
            // are, behind one asked for since.
            if !cx.app.frame.panes.seen.iter().any(|p| p.id == SHEET) {
                cx.show_pane(SHEET);
                cx.show_pane(CHANGES);
            }
        }
        #[cfg(feature = "native")]
        if !open {
            cx.studio.map_list.forget(cx.gpu, PREFIX);
            self.faces = Made::new(PREFIX);
        }
        self.open = open;
    }

    /// Draws the pane `id`, when it is one of these.
    pub(super) fn draw(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> bool {
        let ui = cx.ui;
        let area = Area::here(ui, cx.room);
        match id {
            #[cfg(feature = "native")]
            SHEET => area.draw(ui, |sheet| many::sheet(ui, sheet.size(), &mut |key| self.faces_of(cx, key))),
            #[cfg(not(feature = "native"))]
            SHEET => area.draw(ui, |sheet| many::sheet(ui, sheet.size(), &mut |_| Face::default())),
            CHANGES => area.draw(ui, |changes| many::changes(ui, changes.size())),
            _ => return false,
        };
        true
    }

    /// The picture `key` as its card shows it.
    #[cfg(feature = "native")]
    fn faces_of(&mut self, cx: &mut Cx<'_, '_>, key: &str) -> Face {
        let Some(tag) = picture_of(key) else { return Face::default() };
        let all = cx.app.colours.pictures.all();
        let Some(worn) = all.iter().find(|w| w.tag == tag) else { return Face::default() };
        let elsewhere = cx.app.colours.pictures.elsewhere(tag);
        let before = cx.app.recolour_kept(tag).unwrap_or_default();
        let now = cx.app.pictures_recipe(tag);
        let same = now == before;
        let whole = self.faces.show(cx, &format!("{}-now", tag.0), &[now.clone(), now.clone()], |[_, how]| recoloured(&worn.small, how));
        let card = if same {
            whole
        } else {
            self.faces.show(cx, &format!("{}-card", tag.0), &[before.clone(), now], |[before, now]| cornered(&worn.small, before, now, worn.size))
        };
        let was = if same { whole } else { self.faces.show(cx, &format!("{}-was", tag.0), &[before.clone(), before.clone()], |[_, how]| recoloured(&worn.small, how)) };
        Face { card, now: whole, was, elsewhere }
    }

    /// The level as it was over the World's picture, whose room is `size`
    /// from `at`, and the line between the two. Whether it has the picture's
    /// foot.
    #[cfg(feature = "native")]
    pub(super) fn over(&mut self, cx: &mut Cx<'_, '_>, [x, y]: [f32; 2], room: [f32; 2]) -> bool {
        if !cx.app.level_colours_open() || cx.app.colours_no_picture().is_some() {
            return false;
        }
        let ui = cx.ui;
        let scale = ui.io().display_framebuffer_scale();
        // The picture leaves a line under it for what the game says.
        let drawn = cx.app.frame.world.drawn.map_or(room, |d| [0, 1].map(|i| (d.pane[i] as f32 / scale[i].max(0.1)).min(room[i])));
        let picture = Area::new([x, y], drawn);
        let overlay = Over::new(picture.corners().0, picture.size());
        let shows = many::shows();
        let over = cx.app.colours_over();
        // A still of now hides the level while it is as it was.
        if let Some(now) = &over.now {
            lay(cx, "now-still", now, [x, y], drawn, 1.0);
        }
        if shows == Shows::Now {
            return false;
        }
        let Some(before) = &over.before else {
            // With nothing changed the two are the same.
            let words = cx.app.colours_compare_why().filter(|_| many::changed());
            overlay.facts(ui, "Before", words.unwrap_or("Nothing is changed yet"));
            return true;
        };
        let to = if shows == Shows::Before { 1.0 } else { self.line };
        lay(cx, "before-still", before, [x, y], drawn, to);
        overlay.title(ui, "Before", "");
        if shows == Shows::Both {
            let wide = ui.calc_text_size("Now")[0].ceil() + 2.0 * space::WORD;
            let label = picture.inset(Stick::TopRight, [wide, size::CHIP], Pad::all(space::EDGE));
            overlay.chip(ui, label.corners().0, "Now", t::TEXT);
            let tip = Tip::new("Before and now", "Drag it over the picture. The arrows move it too");
            split(ui, "world-colours-line", &tip, [x, y], drawn, &mut self.line);
            if many::textures_open() {
                let [changed, _] = many::count();
                let noun = if changed == 1 { "picture" } else { "pictures" };
                overlay.facts(ui, &format!("{changed} {noun}"), "Drag the line");
            } else {
                overlay.facts(ui, "Before and now", "Drag the line");
            }
        }
        shows == Shows::Both
    }
}

#[cfg(feature = "native")]
fn recoloured(small: &Picture, how: &Recolour) -> Picture {
    let mut picture = small.clone();
    how.picture(&mut picture.rgba);
    picture
}

/// `small` as `now` makes it, but for the corner a card of a picture `size`
/// big has as it was.
#[cfg(feature = "native")]
fn cornered(small: &Picture, before: &Recolour, now: &Recolour, size: [u32; 2]) -> Picture {
    let (was, mut out) = (recoloured(small, before), recoloured(small, now));
    let [w, h] = [small.width.max(1), small.height.max(1)];
    for (n, (to, from)) in out.rgba.as_chunks_mut::<4>().0.iter_mut().zip(was.rgba.as_chunks::<4>().0).enumerate() {
        let (x, y) = (n as u32 % w, n as u32 / w);
        if in_corner([(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32], size) {
            *to = *from;
        }
    }
    out
}

/// `still` over the picture at `at`, `size` big, as far as `to` of its
/// width, cut to the pane's shape as the picture itself is.
#[cfg(feature = "native")]
fn lay(cx: &mut Cx<'_, '_>, name: &str, picture: &Arc<Picture>, at: [f32; 2], [w, h]: [f32; 2], to: f32) {
    let key = format!("{PREFIX}{name}#");
    let Some(texture) = cx.studio.map_list.picture(cx.gpu, &key, picture) else { return };
    let [u0, v0, u1, v1] = pane_size::cover([w, h], [picture.width, picture.height]);
    let right = (w * to).round();
    let u = if w > 0.0 { u0 + (u1 - u0) * right / w } else { u0 };
    icon::part(cx.ui, texture, at, [at[0] + right, at[1] + h], [u0, v0], [u, v1]);
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn textures_use_the_recolour_pane_and_the_wheel_opens_on_request() {
        use crate::app::shell_tests::{Temp, level_app};
        use crate::app::world_tool::WorldTool;
        use crate::script::{Button, Step};
        let _one = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("texture-pane");
        let mut app = level_app(&t.0);
        let mut h = super::super::tests::window(&mut app, WorldTool::Select);
        app.level_textures().unwrap();
        h.step(&mut app, &Step::Wait(4)).unwrap();
        assert_eq!(panes(&app)[1].words, "Recolour");
        assert_eq!(pane_title(&app, CHANGES), Some(format!("Recolour {}", many::count()[0])));
        assert_eq!(pane_title(&app, SHEET), None);
        let wheel = |h: &crate::headless::Headless| {
            h.scene.items.iter().any(|item| item.window.contains("pane-world-colours-change") && item.label == "##colour-many-wheel")
        };
        let ready = "pane-world-colours-change>###colour-many-ready";
        h.step(&mut app, &Step::Click(ready.into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        assert!(!wheel(&h));
        let fold = "pane-world-colours-change>###colour-many-wheel-fold";
        h.step(&mut app, &Step::Click(fold.into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Wait(2)).unwrap();
        assert!(wheel(&h));
        many::close();
    }

    #[test]
    fn with_no_level_there_is_nothing_of_it() {
        let app = App::new();
        assert!(panes(&app).is_empty() && status(&app).is_none());
    }

    #[test]
    fn a_card_s_corner_is_as_it_was() {
        let small = Picture { width: 16, height: 10, rgba: [200, 40, 40, 255].repeat(160) };
        let now = Recolour { hue: 120.0, ..Recolour::default() };
        let card = cornered(&small, &Recolour::default(), &now, [16, 10]);
        assert_eq!(card.rgba[..4], small.rgba[..4]);
        let end = card.rgba.len() - 4;
        assert_eq!(card.rgba[end..], recoloured(&small, &now).rgba[end..]);
        assert_ne!(card.rgba[end..], small.rgba[end..]);
    }

    #[test]
    fn the_switch_has_a_word_for_each_way() {
        assert_eq!(SHOWS.map(|s| s.0).len(), Shows::ALL.len());
        assert_eq!(SHOWS[Shows::ALL.iter().position(|s| *s == Shows::Both).unwrap()].0, "Both");
    }
}
