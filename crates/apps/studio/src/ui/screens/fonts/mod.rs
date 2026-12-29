//! Fonts (docs/apps/studio/fonts.md): the game's packed fonts, each listed
//! by a line drawn in it. The document is the open font three ways: the
//! sheet of its characters, the one picked, large, to paint and to place,
//! and a line of one's own on a screen of 640 by 480. Properties has the
//! picked one's numbers and its kerning. Your line, under the page, is the
//! same line on its own.
//!
//! What a font is and every edit of one is `app::font_edit`'s, which the
//! `font.*` calls use as well.

mod glyph;
mod line;
mod list;
mod sheet;
mod side;

use dear_imgui_rs::{Key, Ui};

use crate::app::font_edit::{self, FontEdit, GlyphRow, Origin, label, search_units};
#[cfg(feature = "native")]
use crate::app::panel_state::Fix;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};
use crate::theme;
#[cfg(feature = "native")]
use crate::ui::file_dialog::FileDialog;
use crate::ui::interact;
use crate::ui::kit::button::{Button, ButtonKind, Tool};
use crate::ui::kit::feedback::{self, Level, ToastHit};
use crate::ui::kit::field::{Combo, Number, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, pane, tabs, touch};
use crate::ui::screens::model::free;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const FONTS: &str = "fonts";
const LINE: &str = "line";
const ABOUT: &str = "about";
const IMPORT: &str = "import";
/// What the document shows, in the order of [`Lens`].
const LENSES: [(&str, &str); 3] = [
    ("Sheet", "Every character the font draws"),
    ("Glyph", "The character picked, large, to paint and to place"),
    ("On screen", "Your line as the game draws it, on a screen of 640 by 480"),
];
const FIND: &str = "Find A-Z, U+0041";
const FIND_W: f32 = size::SCREEN_STRIP[1];
/// The brush, across.
const BRUSH: [f32; 2] = [0.5, 32.0];
/// The strip over the page that says why something did not go through.
const TROUBLE_H: f32 = size::BIG_BUTTON;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Lens {
    #[default]
    Sheet,
    Glyph,
    Screen,
}

impl Lens {
    const ALL: [Lens; 3] = [Lens::Sheet, Lens::Glyph, Lens::Screen];
}

/// What a part of the page asks of the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// The character picked, large.
    Paint,
    /// The sheet again.
    Sheet,
    /// The character this many further on in the sheet.
    Beside(isize),
    /// The picked one at the end of the line that is typed.
    Add,
}

#[derive(Default)]
pub(in crate::ui) struct Fonts {
    /// The frame it was last made ready in.
    frame: Option<usize>,
    /// The font the rest is of.
    of: Option<(String, Origin)>,
    /// Where a font was last opened from by itself.
    tried: Option<Origin>,
    /// What was picked, and how it was looked at, in the frame before.
    was: (Option<u16>, Lens),
    lens: Lens,
    find: String,
    /// What the search found, and the edit and the words it is of.
    found: Vec<u16>,
    asked: Option<(u64, String)>,
    list: list::List,
    sheet: sheet::Sheet,
    /// Full sheet and inset share one atlas and selection but keep their own scale.
    inset_zoom: Option<usize>,
    sheet_hidden: bool,
    glyph: glyph::Desk,
    line: line::Line,
    side: side::Side,
}

/// Whether the keyboard is the Fonts page's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::Fonts) && interact::focused() != Some(interact::Panel::Library)
}

/// The character that is picked until another is: the A, or the first one
/// with anything to see.
fn first(rows: &[GlyphRow]) -> Option<u16> {
    let a = rows.iter().find(|r| r.unit == u16::from(b'A'));
    a.or_else(|| rows.iter().find(|r| r.width > 0)).or_else(|| rows.first()).map(|r| r.unit)
}

/// Whether the font `name` listed from `origin` is the open one: the same
/// file of the same source. One of the same name from another source is
/// another font, and a press opens it.
fn is_open(open: Option<(&str, &Origin)>, origin: Option<&Origin>, name: &str) -> bool {
    open.is_some_and(|(n, o)| n.eq_ignore_ascii_case(name) && origin == Some(o))
}

/// A character's name for the page: itself, then its code.
fn named(unit: u16) -> String {
    match char::from_u32(u32::from(unit)).filter(|c| !c.is_control() && !c.is_whitespace() && !crate::app::glyph_set::is_icon(*c)) {
        Some(c) => format!("{c}  U+{unit:04X}"),
        None => crate::app::glyph_set::name_of(unit).map_or_else(|| label(unit), |name| format!("{name}  U+{unit:04X}")),
    }
}

/// Whether the bare keys are the page's, in a part that is `focused`.
fn bare(ui: &Ui, focused: bool) -> bool {
    let io = ui.io();
    focused && free(ui) && !io.key_super() && !io.key_ctrl() && !io.key_alt()
}

fn once(ui: &Ui, key: Key) -> bool {
    ui.is_key_pressed_with_repeat(key, false)
}

/// The way to fonts, where there are none: what to press, and what it does.
#[cfg(feature = "native")]
const OPEN_ONE: (&str, &str) = ("Open a disc or a level\u{2026}", "Opens a file dialog");
#[cfg(feature = "native")]
const NONE_HERE: &str = "Halo 2's fonts are files beside its levels. A font file or a folder of them opens from the bar";
#[cfg(not(feature = "native"))]
const NONE_HERE: &str = "Halo 2's fonts are files beside its levels. A font file opens from the bar";
#[cfg(not(feature = "native"))]
const OPEN_ONE: (&str, &str) = ("Open a disc or a level", "The fonts are read beside a level of the disc");

#[cfg(feature = "native")]
fn open_one(_cx: &mut Cx<'_, '_>) {
    crate::ui::states::press_fix(Fix::OpenSource);
}

/// The levels of the disc are on Home.
#[cfg(not(feature = "native"))]
fn open_one(cx: &mut Cx<'_, '_>) {
    if cx.app.start.disc.is_some() {
        cx.app.open_tool_page(LinkPage::Home);
    } else {
        cx.app.start.ask(crate::web::start::Ask::Disc);
    }
}

/// Starts at `path`: a font file, or a folder of them, which the page then
/// stays on.
#[cfg(feature = "native")]
fn open_from(cx: &mut Cx<'_, '_>, path: &std::path::Path) {
    let fe = &mut cx.app.font_edit;
    fe.set_origin(Some(Origin::of(path)));
    fe.pinned = true;
    match &fe.list {
        // Through the list of what is not saved, as any other pick.
        Ok(list) => cx.actions.extend(font_edit::front(list).map(|name| Action::OpenFont(name.to_owned()))),
        Err(why) => fe.status = Some(Err(why.clone())),
    }
}

/// Which file the font called `name` is to be saved to, asked beside `now`.
#[cfg(feature = "native")]
fn ask_where(name: &str, now: &str) -> Option<std::path::PathBuf> {
    let mut dialog = FileDialog::new().set_title(format!("Save {name} as")).set_file_name(name.to_owned());
    if let Some(folder) = std::path::Path::new(now.trim()).parent().filter(|dir| dir.is_dir()) {
        dialog = dialog.set_directory(folder);
    }
    dialog.save_file()
}

/// Where **Save font as…** writes the open font.
#[cfg(feature = "native")]
fn save_as(app: &mut App) {
    let fe = &app.font_edit;
    let Some(open) = &fe.open else { return };
    if let Some(out) = ask_where(&open.name, &fe.save_path) {
        let done = app.save_font_draft_as(&out);
        app.font_edit.status = Some(done.map(|()| format!("Saved to {}", out.display())));
    }
}

impl Fonts {
    /// The page brought up to what is open, once a frame by whichever part
    /// draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.frame.replace(ui.frame_count()) == Some(ui.frame_count()) {
            return;
        }
        cx.app.sync_fonts();
        self.side.settle(ui);
        let fe = &mut cx.app.font_edit;
        self.open_first(fe);
        if let Some((unit, text, scale)) = fe.show_glyph.take() {
            fe.unit = Some(unit);
            self.find.clear();
            self.lens = Lens::Glyph;
            self.sheet_hidden = false;
            self.sheet.go();
            if let Some(text) = text {
                self.line.text = text;
            }
            self.line.scale = scale - 1;
            self.glyph.view.fit();
        }
        // The field starts at where it was last saved.
        if fe.save_path.is_empty()
            && let Some(saved) = fe.open.as_ref().and_then(|o| o.saved.as_ref())
        {
            fe.save_path = saved.display().to_string();
        }
        let Some(open) = &fe.open else {
            (self.of, self.asked) = (None, None);
            self.found.clear();
            return;
        };
        let of = (open.name.clone(), open.origin.clone());
        if self.of.as_ref() != Some(&of) {
            self.of = Some(of);
            self.find.clear();
            self.asked = None;
            self.glyph.another();
            self.line.another();
            self.side.another();
        }
        let asked = (open.rev, self.find.clone());
        if self.asked.as_ref() != Some(&asked) {
            self.found = search_units(&open.rows, &self.find);
            self.sheet.another(self.asked.as_ref().is_none_or(|was| was.1 != asked.1));
            self.asked = Some(asked);
        }
        if fe.unit.is_none() {
            fe.unit = first(&open.rows);
        }
        // What was done is said until something else is looked at.
        let at = (fe.unit, self.lens);
        if self.was != at {
            self.sheet.go();
        }
        if std::mem::replace(&mut self.was, at) != at && matches!(fe.status, Some(Ok(_))) {
            fe.status = None;
        }
    }

    /// Opens a font of a source the page has not been on, so that it never
    /// stands empty beside a list. One with unsaved edits stays.
    fn open_first(&mut self, fe: &mut FontEdit) {
        let Some(origin) = &fe.origin else { return };
        if self.tried.as_ref() == Some(origin) {
            return;
        }
        let stays = fe.open.as_ref().is_some_and(|o| fe.pinned || o.unsaved() || o.origin == *origin);
        let name = fe.list.as_ref().ok().filter(|_| !stays).and_then(|list| {
            let same = fe.open.as_ref().and_then(|o| list.iter().find(|f| f.name.eq_ignore_ascii_case(&o.name)));
            same.map(|f| f.name.as_str()).or_else(|| font_edit::front(list)).map(str::to_owned)
        });
        // The browser has to read it first.
        if let Some(name) = name.as_ref().filter(|name| !fe.has(name)) {
            return fe.want(name);
        }
        self.tried = Some(origin.clone());
        if let Some(name) = name
            && let Err(why) = fe.open_font(&name, false)
        {
            fe.status = Some(Err(why));
        }
    }

    fn answer(&mut self, app: &mut App, ask: Ask) {
        let fe = &mut app.font_edit;
        match ask {
            Ask::Paint => self.lens = Lens::Glyph,
            Ask::Sheet => {
                self.lens = Lens::Sheet;
                self.sheet.go();
            }
            Ask::Beside(by) => {
                let at = self.found.iter().position(|u| Some(*u) == fe.unit);
                if let Some(to) = sheet::beside(at, by, self.found.len()) {
                    fe.unit = Some(self.found[to]);
                    self.sheet.go();
                }
            }
            Ask::Add => {
                if let Some(c) = fe.unit.and_then(|u| char::from_u32(u32::from(u))) {
                    self.line.text.push(c);
                }
            }
        }
    }

    /// Why there is no font to show, and the way on. False when there is.
    fn nothing(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        let (ui, room) = (cx.ui, cx.room);
        let fe = &mut cx.app.font_edit;
        if fe.open.is_some() {
            return false;
        }
        if fe.origin.is_none() {
            if feedback::empty(ui, "fonts-closed", Icon::Text, "No fonts to read", NONE_HERE, Some(OPEN_ONE), room) {
                open_one(cx);
            }
            return true;
        }
        match &fe.list {
            Err(why) => {
                let why = why.clone();
                if feedback::empty(ui, "fonts-again", Icon::Warning, "The fonts can't be read", &why, Some(("Try again", "Reads them once more")), room) {
                    crate::ui::kit::touch::acted("read_again");
                    self.tried = None;
                    fe.set_origin(fe.origin.clone());
                }
            }
            #[cfg(feature = "native")]
            Ok(list) if list.is_empty() => {
                let hint = "They stand in maps/fonts, beside font_table.txt";
                if feedback::empty(ui, "fonts-none", Icon::Text, "This folder has no fonts", hint, Some(("Open another\u{2026}", "Opens a folder dialog")), room)
                    && let Some(folder) = FileDialog::new().set_title("Open a folder of fonts").pick_folder()
                {
                    open_from(cx, &folder);
                }
            }
            Ok(_) if self.tried != fe.origin => _ = feedback::empty(ui, "fonts-read", Icon::Text, "Reading the fonts\u{2026}", "They come from the disc, one after the other", None, room),
            Ok(_) => _ = feedback::empty(ui, "fonts-pick", Icon::Text, "No font is open", "Pick one in the list", None, room),
        }
        true
    }

    /// Why the last command did not go through, over the page.
    fn trouble(cx: &mut Cx<'_, '_>, dock: &mut Dock<'_>) {
        let Some(Err(why)) = &cx.app.font_edit.status else { return };
        let ui = cx.ui;
        let hit = dock.top(TROUBLE_H, |slot| {
            slot.pad(Pad::sides(space::ICON, size::FORM_FIELD)).draw(ui, |area| {
                let shown = crate::ui::kit::words::fit(ui, why, (area.width() - size::LIST_SIDE_MIN).max(size::DIALOG_BUTTON[0]));
                let act = if shown == *why { "" } else { "Read all" };
                feedback::toast(ui, "fonts-trouble", Level::Error, &shown, act, why, area.width())
            }).flatten()
        }).flatten();
        if hit == Some(ToastHit::Act) {
            let why = why.clone();
            cx.app.info(why);
        }
        if hit.is_some() {
            cx.app.font_edit.status = None;
        }
    }

    /// The keys of the page that every lens has.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !bare(ui, cx.focused) || ui.is_any_item_active() {
            return;
        }
        for (key, lens) in [Key::Key1, Key::Key2, Key::Key3].into_iter().zip(Lens::ALL) {
            if once(ui, key) {
                self.lens = lens;
                self.sheet.go();
            }
        }
        if self.lens == Lens::Glyph && once(ui, Key::S) {
            self.toggle_sheet();
        }
    }

    fn toggle_sheet(&mut self) {
        self.sheet_hidden = !self.sheet_hidden;
        self.sheet.go();
    }

    fn paint_desk(&mut self, cx: &mut Cx<'_, '_>) -> Option<Ask> {
        let (ui, room, focused) = (cx.ui, cx.room, cx.focused);
        if self.sheet_hidden || room[0] < size::DIALOG_WIDTH || room[1] < size::SCREEN_THUMB[1] {
            return self.glyph.draw(cx);
        }
        let mut dock = Dock::new(ui, Area::here(ui, room));
        dock.gap(size::PANE_GAP);
        let width = Len::Part { share: 0.4, least: size::LIST_SIDE_MIN, most: size::FONT_SHEET };
        let picked = dock.left(width, |slot| {
            let mut ask = None;
            touch::still(ui, "fonts-sheet-pane", slot.size(), || ask = self.sheet_pane(cx, slot.size()));
            ask
        }).flatten();
        let painted = dock.fill(|area| {
            cx.room = area.size();
            cx.focused = focused && !self.sheet.has_keys;
            if picked == Some(Ask::Paint) {
                ui.set_keyboard_focus_here();
            }
            self.glyph.draw(cx)
        }).flatten();
        cx.focused = focused;
        cx.room = room;
        picked.or(painted)
    }

    fn sheet_pane(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) -> Option<Ask> {
        let ui = cx.ui;
        let area = Area::here(ui, room);
        area.paint(crate::ui::kit::tokens::PANE);
        let mut dock = Dock::new(ui, area);
        dock.top(size::PANE_TITLE, |area| {
            let title = pane::Title {
                id: "fonts-sheet-title", words: "Sheet", focused: self.sheet.has_keys,
                pin: pane::Pin::None, menu: false, closes: true, moves: false, fills: false,
                key: Bound::Panel("Show or hide the sheet"),
            };
            if title.show(ui, area.width()) == Some(pane::PaneHit::Close) {
                self.toggle_sheet();
            }
        });
        let zoom = self.inset_zoom.unwrap_or(1);
        let mut inset = None;
        dock.top(size::PANE_TOOLS, |area| {
            let cells = [Len::Rest { weight: 1.0, least: 0.0 }, Len::Is(size::FONT_ZOOM)];
            let placements = area.pad(Pad::sides(space::ICON, 0.0)).columns(&cells, space::ICON);
            placements[0].stick(Stick::Left, [FIND_W, size::SEARCH]).draw(ui, |area| {
                let tip = Tip::new("Find a character", "Type a letter, a code such as U+0041 or a range such as A-Z");
                search(ui, "fonts-find", tip, FIND, &mut self.find, area.width());
            });
            placements[1].stick(Stick::Right, [size::FONT_ZOOM, size::FIELD]).draw(ui, |area| {
                let tip = Tip::new("Sheet zoom", "Changes only the sheet beside the character").key(Bound::Focused("+ -"));
                inset = Combo::new("fonts-inset-zoom", tip, sheet::ZOOMS[zoom], area.width()).choose(ui, &sheet::ZOOMS, zoom);
            });
        });
        if inset.is_some() {
            self.sheet.go();
        }
        let old_room = cx.room;
        let full = std::mem::replace(&mut self.sheet.zoom, inset.unwrap_or(zoom));
        self.sheet.has_keys = false;
        let ask = dock.fill(|area| {
            cx.room = area.size();
            if self.found.is_empty() {
                self.no_match(cx);
                None
            } else {
                self.sheet.draw(cx, &self.found, true)
            }
        }).flatten();
        cx.room = old_room;
        self.inset_zoom = Some(std::mem::replace(&mut self.sheet.zoom, full));
        ask
    }

    /// The dialogs a font file and a folder of them open from.
    #[cfg(feature = "native")]
    fn openers(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if Tool::new("fonts-file", Icon::Open, "Open a font file\u{2026}", "Opens one of Halo 2's packed fonts from anywhere on this Mac").show(ui)
            && let Some(file) = FileDialog::new().set_title("Open a font").pick_file()
        {
            open_from(cx, &file);
        }
        bar::next(ui);
        if Tool::new("fonts-folder", Icon::FolderOpen, "Open a folder of fonts\u{2026}", "Lists every font in it").show(ui)
            && let Some(folder) = FileDialog::new().set_title("Open a folder of fonts").pick_folder()
        {
            open_from(cx, &folder);
        }
    }

    /// The page's picker of a font file: a disc's folder of them is read with
    /// the disc.
    #[cfg(not(feature = "native"))]
    fn openers(cx: &mut Cx<'_, '_>) {
        if Tool::new("fonts-file", Icon::Open, "Open a font file\u{2026}", "Opens one of Halo 2's packed fonts from your computer").show(cx.ui) {
            cx.app.pick_font();
        }
    }

    /// Where fonts are read from and saved to, then the tools of the lens.
    fn verbs(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        Self::openers(cx);
        bar::next(ui);
        let off = (!cx.app.font_edit.pinned).then_some("These are the fonts of the disc that is open");
        if Tool::new("fonts-back", Icon::Disc, "The game's fonts", "Lists the fonts of the disc or the levels that are open again").off(off).show(ui) {
            cx.app.font_edit.pinned = false;
            self.tried = None;
        }
        bar::gap(ui);
        let off = cx.app.font_edit.open.is_none().then_some("No font is open");
        #[cfg(feature = "native")]
        if bar::centred(ui, size::FIELD, || Button::from_label("Save font as…##fonts-save-as", ButtonKind::Secondary)
            .beside_field().icon(Icon::Save).does("Writes the font with your changes to a file. Save writes there from then on").off(off).show(ui))
        {
            save_as(cx.app);
        }
        #[cfg(not(feature = "native"))]
        if bar::centred(ui, size::FIELD, || Button::from_label("Download the font##fonts-save", ButtonKind::Secondary)
            .beside_field().does("Gives you the font with your changes, under its own name").off(off).show(ui))
        {
            cx.actions.push(Action::SaveFont);
        }
        if off.is_some() {
            return;
        }
        match self.lens {
            Lens::Sheet => {
                bar::gap(ui);
                bar::centred(ui, size::FIELD, || {
                    let tip = Tip::new("Zoom", "How large a pixel of the font is").key(Bound::Own("+ -"));
                    let at = self.sheet.zoom;
                    if let Some(n) = Combo::new("fonts-zoom", tip, sheet::ZOOMS[at], size::FONT_ZOOM).bar().choose(ui, &sheet::ZOOMS, at) {
                        self.sheet.zoom_to(n);
                    }
                });
            }
            Lens::Glyph => {
                bar::gap(ui);
                self.glyph_tools(cx);
            }
            Lens::Screen => {
                bar::gap(ui);
                self.line.tools(ui);
            }
        }
    }

    fn glyph_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let narrow = (cx.room[0] < size::DIALOG_WIDTH).then_some("Widen the page to see the sheet beside the character");
        if Tool::new("fonts-pin", Icon::Grid, "Sheet", "Show or hide the character sheet beside the brush")
            .key(Bound::Panel("Show or hide the sheet")).off(narrow).on(!self.sheet_hidden && narrow.is_none()).show(ui)
        {
            self.toggle_sheet();
        }
        bar::next(ui);
        for (id, icon, name, does, key, rubs) in [
            ("fonts-brush", Icon::Paint, "Brush", "Paints the character's pixels. The right button rubs out", "Paint with the brush", false),
            ("fonts-rubber", Icon::Eraser, "Rub out", "Clears the character's pixels", "Rub out", true),
        ] {
            if Tool::new(id, icon, name, does).key(Bound::Panel(key)).on(self.glyph.rubs == rubs).show(ui) {
                self.glyph.rubs = rubs;
            }
            bar::next(ui);
        }
        bar::centred(ui, size::FIELD, || {
            let across = &mut cx.app.font_edit.brush.size;
            let tip = Tip::new("Brush size", "How wide it paints, in pixels of the character").key(Bound::Own("[ ]"));
            Number::new("fonts-brush-size", tip, size::FONT_BRUSH).step(0.05, 1).ends(BRUSH).unit("px").show(ui, across);
        });
        bar::gap(ui);
        let mut ask = None;
        for (id, icon, name, does, key, by) in [
            ("fonts-before", Icon::Back, "The one before", "Goes to the character before it in the sheet", "The character before", -1),
            ("fonts-after", Icon::Forward, "The one after", "Goes to the character after it in the sheet", "The character after", 1),
        ] {
            if Tool::new(id, icon, name, does).key(Bound::Panel(key)).show(ui) {
                ask = Some(Ask::Beside(by));
            }
            bar::next(ui);
        }
        if Tool::new("fonts-fit", Icon::Fit, "Fit", "All of the character in sight").key(Bound::Panel("All of it in sight")).show(ui) {
            crate::ui::kit::touch::acted("fit");
            self.glyph.view.fit();
        }
        if let Some(ask) = ask {
            self.answer(cx.app, ask);
        }
    }
}

impl Screen for Fonts {
    fn id(&self) -> &'static str {
        "fonts"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Fonts)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.ready(cx);
        let room = cx.room;
        let mut dock = Dock::new(cx.ui, Area::here(cx.ui, room));
        Self::trouble(cx, &mut dock);
        let ask = dock.fill(|area| {
            cx.room = area.size();
            if self.nothing(cx) {
                return None;
            }
            self.keys(cx);
            match self.lens {
                Lens::Sheet if self.found.is_empty() => {
                    self.no_match(cx);
                    None
                }
                Lens::Sheet => self.sheet.draw(cx, &self.found, false),
                Lens::Glyph => self.paint_desk(cx),
                Lens::Screen => {
                    self.line.screen(cx);
                    None
                }
            }
        }).flatten();
        cx.room = room;
        if let Some(ask) = ask {
            self.answer(cx.app, ask);
        }
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = vec![Pane::new(FONTS, "Fonts", Icon::List, Place::Left)];
        if app.font_edit.open.is_some() {
            panes.push(Pane::new(LINE, "Your line", Icon::Text, Place::Foot).size(size::FONT_LINE));
            panes.push(Pane::new(ABOUT, "Properties", Icon::Info, Place::Right));
            panes.push(Pane::new(IMPORT, "Import", Icon::Insert, Place::Right));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(FONTS),
            Place::Right => Some(ABOUT),
            Place::Foot => Some(LINE),
            _ => None,
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        let count = app.font_edit.list.as_ref().map_or(0, Vec::len);
        (id == FONTS && count > 0).then(|| count.to_string())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        match id {
            FONTS => self.list.draw(cx),
            LINE => self.line.pane(cx),
            ABOUT => {
                if let Some(ask) = self.side.about(cx) {
                    self.answer(cx.app, ask);
                }
            }
            IMPORT => self.side.import(cx),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let ui = cx.ui;
        let open = cx.app.font_edit.open.is_some();
        let finds = open && self.lens == Lens::Sheet;
        let right = if open { tabs::switch_width(ui, &LENSES) + if finds { FIND_W + bar::gap_width() } else { 0.0 } } else { 0.0 };
        bar::tools(ui, "fonts-more", cx.room[0], right, |end, _| match end {
            bar::End::Left => self.verbs(cx),
            bar::End::Right if !open => {}
            bar::End::Right => {
                if finds {
                    bar::centred(ui, size::SEARCH, || {
                        let tip = Tip::new("Find a character", "By itself, its code, or a run of them: A-Z, 0-9, U+E000");
                        search(ui, "fonts-find", tip, FIND, &mut self.find, FIND_W);
                    });
                    bar::gap(ui);
                }
                if let Some(n) = tabs::switch(ui, "fonts-lens", &LENSES, self.lens as usize) {
                    self.lens = Lens::ALL[n];
                    self.sheet.go();
                }
            }
        });
    }

    fn status(&self, app: &App) -> Status {
        let fe = &app.font_edit;
        let Some(open) = &fe.open else { return Status::default() };
        let mut cells = Vec::new();
        if self.lens == Lens::Glyph {
            if let Some([x, y]) = self.glyph.pixel {
                let words = format!("Column {}, row {}", x + 1, y + 1);
                cells.push(Cell { id: "pixel", words, does: "Pixel under the brush, counted from the top left", acts: false });
            }
            let words = format!("{} px {}", fe.brush.size, if self.glyph.rubs { "rubber" } else { "brush" });
            cells.push(Cell { id: "brush", words, does: "Width on the character", acts: false });
        }
        if open.changes > 0 {
            let words = if open.changes == 1 { "1 change not saved".to_owned() } else { format!("{} changes not saved", open.changes) };
            cells.push(Cell { id: "unsaved", words, does: "Characters that differ from the file, and the kerning as one", acts: false });
        }
        let all = open.rows.len();
        let count = if self.found.len() == all { format!("{all} characters") } else { format!("{} of {all} characters", self.found.len()) };
        cells.push(Cell { id: "count", words: count, does: "How many the font draws", acts: false });
        if cfg!(feature = "native") {
            let to = if fe.save_path.trim().is_empty() { "Saves to no file yet".to_owned() } else { format!("Saves to {}", file_name(&fe.save_path)) };
            cells.push(Cell { id: "to", words: to, does: "Where Save writes the font. It is under Properties", acts: true });
        }
        let hint = match (&fe.status, self.lens) {
            (Some(Ok(done)), _) => done.clone(),
            (_, Lens::Sheet) => "Press a character for its numbers. A double press or Return paints it".to_owned(),
            (_, Lens::Glyph) => glyph::HINT.to_owned(),
            (_, Lens::Screen) => "Type the line under the page".to_owned(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "to" {
            self.side.show_font();
            cx.show_pane(ABOUT);
        }
    }
}

impl Fonts {
    /// The sheet with nothing on it.
    fn no_match(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        if self.find.trim().is_empty() {
            if feedback::empty(ui, "fonts-blank", Icon::Text, "This font draws nothing", "Import some characters into it", Some(("Import\u{2026}", "Shows what they are made from")), room) {
                cx.show_pane(IMPORT);
            }
            return;
        }
        let words = format!("No character is \u{201c}{}\u{201d}", self.find.trim());
        let hint = "It takes a character, a code such as U+0041, or a run such as A-Z";
        if feedback::empty(ui, "fonts-no-match", Icon::Search, &words, hint, Some(("Show them all", "Empties the search")), room) {
            self.find.clear();
        }
    }
}

/// The last part of a path that is typed.
fn file_name(path: &str) -> String {
    std::path::Path::new(path.trim()).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// The runs a character can be named by, for a field: one unit of the 255
/// that can be kerned.
fn kernable(typed: &str) -> Result<u8, String> {
    let units = font_edit::parse_units(typed, &[]).map_err(|_| "Type one character, or its code".to_owned())?;
    match units[..] {
        [unit] => u8::try_from(unit).ok().filter(|u| *u != 0).ok_or_else(|| "The game kerns the first 255 characters alone".to_owned()),
        _ => Err("Type one character, or its code".to_owned()),
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;
