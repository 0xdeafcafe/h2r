//! The New picture page (docs/apps/studio/design/picture.md, "A picture of
//! a package"): four ways to begin, and what the picture is to be. The
//! picture goes into a package as an item of its own and opens on the Picture
//! screen, with no level (`app::own_picture`). `asset.new.open` shows this
//! page with its fields filled; what `asset.new` made waits here to be kept.

#[cfg(feature = "native")]
use std::collections::HashMap;
use std::path::Path;
#[cfg(feature = "native")]
use std::sync::Arc;

use ::workspace::stored_picture::Stored;
use bitmap_edit::MAX_SIZE;
use dear_imgui_rs::Key;
use map::TagId;

use super::hand::Hand;
use super::bring::{self, For};
use super::{BITM, VIEWS, side, tools};
#[cfg(feature = "native")]
use crate::app::map_pack::Picture;
use crate::app::new_asset::{AssetKind, KINDS, Made, TargetCheck, keep_tag, name_from, scaled};
#[cfg(feature = "native")]
use crate::app::new_asset::keep_words;
use crate::app::pixels::{MakeFrom, tag_text};
use crate::app::shell::{LinkPage, Page};
use crate::app::{App, tag_api};
use crate::ui::interact;
use crate::ui::kit::card::{CHOICE, Card};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Pad, Stick};
#[cfg(feature = "native")]
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words::Words;
use crate::ui::kit::{bar, tabs};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::{leaf, opens};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const KEY: &str = "new-picture";
const FROM_GAME: &str = "new-picture-from";
const WIDE: f32 = size::EMPTY_WIDTH;
const GAP: f32 = space::EDGE;
/// Why none is made here.
const NO_MAKER: Option<&str> = if cfg!(feature = "native") { None } else { Some("Not in the browser: a page cannot start the program that makes pictures") };
const NOT_YET: &str = "Make the picture first";
/// The pictures that wait to be kept: how many are shown, and how large.
const WAITING: usize = 4;
const SMALL: f32 = size::SCREEN_THUMB[0];

/// A way to begin.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Paint,
    FromGame,
    BringIn,
    Make,
}

#[derive(Default)]
pub(in crate::ui) struct NewPicture {
    /// The size, once it is not the usual one of what it is for.
    size: Option<[u32; 2]>,
    /// How it is to be kept, once that is not the usual way.
    stored: Option<Stored>,
    import: super::import::Import,
    importing: bool,
    /// The name nobody typed: what it is called follows where it is from.
    given: String,
    pick: Pick,
    check: TargetCheck,
    /// What `asset.new` made, by its job.
    #[cfg(feature = "native")]
    came: HashMap<u64, Option<Arc<Picture>>>,
    why: Option<String>,
    folded: bool,
    /// Greyed: there is nothing to use them on.
    hand: Hand,
    ready: Option<usize>,
}

fn kind(app: &App) -> &'static AssetKind {
    &KINDS[app.new_asset.form.kind.min(KINDS.len() - 1)]
}

/// What a bitmap of the game is for, by where it is.
pub(in crate::ui::screens) fn kind_of(path: &str) -> usize {
    let path = content::package::short_path(path).to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| path.contains(w));
    let id = if has(&["ui\\", "hud", "font"]) {
        "icon"
    } else if has(&["decal"]) {
        "decal"
    } else if has(&["effects\\", "particle"]) {
        "sprite"
    } else {
        "texture"
    };
    KINDS.iter().position(|k| k.id == id).unwrap_or(0)
}

/// The package it goes to: the one picked, else where saves go.
fn package(app: &App) -> String {
    let picked = &app.new_asset.form.package;
    if picked.is_empty() { app.write_target_name() } else { picked.clone() }
}

fn exists(app: &App, tag: &str) -> bool {
    tag_api::find_tag(app.shown_tags(), &tag_text(tag)).is_some()
}

/// Shared by the blank canvas and the file preview. Only a blank follows
/// the suggested dimensions when the use changes.
pub(super) fn fields(ui: &dear_imgui_rs::Ui, app: &mut App) -> bool {
    let mut changed = false;
    let tip = Tip::new("Name", "What it is called. It can be changed later");
    Property { id: "new-picture-name-row", tip, ..Property::default() }.show(ui, |w, _| {
        TextField::new("new-picture-name", tip, "A name", w).show(ui, &mut app.new_asset.form.name);
    });
    let now = app.new_asset.form.kind.min(KINDS.len() - 1);
    let tip = Tip::new("Used as", KINDS[now].about);
    Property { id: "new-picture-use-row", tip, value: KINDS[now].label, ..Property::default() }.show(ui, |w, _| {
        let names = KINDS.iter().map(|k| k.label).collect::<Vec<_>>();
        if let Some(n) = Combo::new("new-picture-use", tip, names[now], w).choose(ui, &names, now) {
            app.new_asset.form.kind = n;
            changed = true;
        }
    });
    let locals = app.local_packages();
    let to = package(app);
    let fallback = crate::app::patch_store::package_label(&to);
    let tip = Tip::new("Kept in", "The package it goes into");
    let shown = locals.iter().find(|(id, _)| *id == to).map_or(fallback, |(_, name)| name.as_str());
    Property { id: "new-picture-package-row", tip, value: shown, ..Property::default() }.show(ui, |w, _| {
        let names: Vec<&str> = locals.iter().map(|(_, name)| name.as_str()).collect();
        let at = locals.iter().position(|(id, _)| *id == to).unwrap_or(usize::MAX);
        if let Some(n) = Combo::new("new-picture-package", tip, shown, w).choose(ui, &names, at) {
            app.new_asset.form.package.clone_from(&locals[n].0);
        }
    });
    changed
}

impl NewPicture {
    fn size(&self, app: &App) -> [u32; 2] {
        self.size.unwrap_or_else(|| {
            let (w, h) = scaled(kind(app).size, app.new_asset.form.scale);
            [w, h]
        })
    }

    /// The path its tag is to have, or why it cannot have that.
    fn path(&mut self, app: &App) -> Result<String, String> {
        let form = &app.new_asset.form;
        if form.name.trim().is_empty() {
            return Err("Give it a name first".to_owned());
        }
        let path = keep_tag(&format!("{}\\picture", kind(app).folder), &form.name)?;
        if exists(app, &path) {
            return Err(format!("This level has a picture called {} already", leaf(&path)));
        }
        let package = package(app);
        // The one that saves go to is made when it is first needed.
        if form.package.is_empty() && !app.local_packages().iter().any(|(id, _)| *id == package) {
            return Ok(path);
        }
        self.check.get(&app.data_root(), &package, Made::Bitmap, &path)?;
        Ok(path)
    }

    /// Gives it a name when it has none, or only one nobody typed.
    fn call_it(&mut self, app: &mut App, words: &str) {
        let name = &app.new_asset.form.name;
        if !name.is_empty() && *name != self.given {
            return;
        }
        let base = name_from(words);
        let mut n = 1;
        loop {
            self.given = if n == 1 { base.clone() } else { format!("{base}_{n}") };
            app.new_asset.form.name.clone_from(&self.given);
            self.check.clear();
            if self.path(app).is_ok() || n == 50 {
                return;
            }
            n += 1;
        }
    }

    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let frame = cx.ui.frame_count();
        if self.ready.replace(frame) == Some(frame) {
            return;
        }
        #[cfg(feature = "native")]
        cx.app.imagegen.poll();
        if !self.importing && cx.app.new_asset.form.name.is_empty() && !cx.ui.is_any_item_active() {
            self.call_it(cx.app, "new picture");
        }
    }

    /// Puts the picture in its package and opens it.
    fn begin(&mut self, app: &mut App, [w, h]: [u32; 2], rgba: &[u8]) -> Result<(), String> {
        self.check.clear();
        let path = self.path(app)?;
        if let Some(stored) = self.stored {
            stored.suits([w, h])?;
        }
        let form = &app.new_asset.form;
        let named = Some(form.package.clone()).filter(|p| !p.is_empty());
        let package = app.save_package(named.as_deref())?;
        let path = app.own_path(Some(&package), &path)?;
        app.own_picture_new(&package, &path, (w, h), rgba)?;
        // The picture is there whatever comes of this.
        if let Some(stored) = self.stored
            && let Err(why) = app.own_picture_keep(&tag_text(&path), Some(stored))
        {
            app.error(format!("The picture is kept the usual way: {why}"));
        }
        self.done(app);
        Ok(())
    }

    /// The page has done its work: the next picture begins afresh.
    fn done(&mut self, app: &mut App) {
        let form = &mut app.new_asset.form;
        (form.name, form.prompt) = Default::default();
        (self.size, self.stored, self.why) = (None, None, None);
        self.check.clear();
        app.close_tool_page(LinkPage::NewPicture);
    }

    fn begin_empty(&mut self, app: &mut App) -> Result<(), String> {
        let [w, h] = self.size(app);
        self.begin(app, [w, h], &vec![0; w as usize * h as usize * 4])
    }

    /// Brings in the file at `path`.
    fn begin_with(&mut self, app: &mut App, path: &Path) -> Result<(), String> {
        if app.new_asset.form.name == self.given {
            app.new_asset.form.name.clear();
        }
        app.stage_picture(path)?;
        self.importing = true;
        Ok(())
    }

    /// An empty one of the size of bitmap `tag`, for the same use. Its
    /// pixels are the disc's, which no package holds.
    fn begin_like(&mut self, app: &mut App, tag: TagId) -> Result<(), String> {
        let path = app.shown_tags().tag(tag).map(|t| t.name.clone()).ok_or("That picture is gone")?;
        let size = app.bitmap_size(tag)?;
        app.new_asset.form.kind = kind_of(&path);
        self.call_it(app, leaf(&path));
        self.size = Some(size.map(|n| n.clamp(1, MAX_SIZE)));
        self.begin_empty(app)
    }

    fn go(&mut self, cx: &mut Cx<'_, '_>, way: Way) {
        let done = match way {
            Way::Paint => self.begin_empty(cx.app),
            Way::Make => {
                let form = &cx.app.new_asset.form;
                let from = MakeFrom { words: form.prompt.clone(), brief: form.brief.clone(), at: None };
                let begun = self.begin_empty(cx.app);
                if begun.is_ok() {
                    cx.app.pixels.make_from = Some(from);
                }
                begun
            }
            Way::BringIn => match bring::ask(cx.app, For::New) {
                Some(path) => self.begin_with(cx.app, &path),
                None => Ok(()),
            },
            // Its list has opened under it.
            Way::FromGame => return,
        };
        self.why = done.err();
    }

    /// The four ways, one under another. The one that was pressed.
    fn ways(&mut self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>) -> Option<Way> {
        let ui = cx.ui;
        let not = self.path(cx.app).err();
        let [across, down] = self.size(cx.app);
        let empty = format!("An empty {across} \u{d7} {down}");
        let any = cx.app.shown_tags().tags().iter().any(|t| t.group == BITM);
        let level = (!any).then_some("Open a level first, to pick one of its pictures");
        let ways = [
            (Way::Paint, Icon::Paint, "Paint it", empty.as_str(), None),
            (Way::FromGame, Icon::Picture, "Start from one in the game", "Copies its size and kind", level),
            (Way::BringIn, Icon::Download, "Bring one in", "PNG, JPG, TGA, PSD or DDS, or drop it here", None),
            (Way::Make, Icon::Star, "Have one made", "From words, or from a picture of your own", NO_MAKER),
        ];
        let mut to = None;
        for (n, (way, icon, name, note, off)) in ways.into_iter().enumerate() {
            // What is brought in, or like one of the game's, has that one's name.
            let own_name = matches!(way, Way::Paint | Way::Make) || cx.app.new_asset.form.name != self.given;
            let off = off.or(not.as_deref().filter(|_| own_name));
            let card = Card { id: &format!("{KEY}-way-{n}"), tip: Tip::new(name, note), note, picture: None, icon, selected: way == Way::Paint, off };
            column.put(|w| {
                if card.choice(ui, w).clicked {
                    to = Some(way);
                    if way == Way::FromGame {
                        self.pick.open(ui, FROM_GAME);
                    }
                }
                if way == Way::FromGame {
                    let picked = self.pick.show(ui, cx.app.shown_tags(), FROM_GAME, &[BITM], "");
                    let tag = picked.and_then(|path| tag_api::find_tag(cx.app.shown_tags(), &tag_text(&path)));
                    if let Some(tag) = tag {
                        self.why = self.begin_like(cx.app, tag).err();
                    }
                }
            });
        }
        to
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, app) = (cx.ui, &mut *cx.app);
        let wrong = self.path(app).err();
        if fields(ui, app) {
            self.size = None;
        }
        if let Some(why) = wrong {
            layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |inner| {
                inner.put(|w| feedback::explain(ui, Level::Error, &why, w));
            }));
        }
        let mut open = !self.folded;
        if opens(ui, "new-picture-about", "Picture", "", &mut open) {
            let (w, h) = kind(app).size;
            let size = self.size(app);
            if let Some(size) = side::new_size(ui, size, [w, h]) {
                self.size = Some(size);
            }
            let path = format!("{}\\{}", kind(app).folder, app.new_asset.form.name);
            side::own_facts(ui, app, &path, size, &mut self.stored);
        }
        self.folded = !open;
    }
}

/// What `asset.new` made. Nothing is made on a page.
#[cfg(not(feature = "native"))]
impl NewPicture {
    fn waiting(&self, _app: &App) -> Vec<u64> {
        Vec::new()
    }

    fn made(&mut self, _cx: &mut Cx<'_, '_>, _jobs: &[u64], _column: &mut Column<'_>) {}
}

#[cfg(feature = "native")]
impl NewPicture {
    /// The pictures `asset.new` made, or is making, that nobody has kept.
    fn waiting(&self, app: &App) -> Vec<u64> {
        app.new_asset.made.iter().rev().filter(|m| m.kept.is_none() && app.imagegen.job(m.job).is_some()).take(WAITING).map(|m| m.job).collect()
    }

    /// They stand under the ways. A press keeps one and opens it.
    fn made(&mut self, cx: &mut Cx<'_, '_>, jobs: &[u64], column: &mut Column<'_>) {
        let ui = cx.ui;
        column.put(|_| Words::Strong.show(ui, &cx.studio.fonts(), "Made for you"));
        let mut keep = None;
        column.band(SMALL, |band| {
        let cells = vec![layout::Len::REST; jobs.len()];
        layout::across(ui, band.size(), &cells, GAP, |n, cell| {
            let id = &jobs[n];
            let Some(asset) = cx.app.new_asset.find(Some(*id)).cloned() else { return };
            let job = cx.app.imagegen.job(*id);
            if let Some(made) = job.and_then(|j| j.outcome()) {
                self.came.entry(*id).or_insert_with(|| {
                    let (_, clip) = crate::app::picture_files::open(&made.fitted).ok()?;
                    Some(Arc::new(Picture { width: clip.width, height: clip.height, rgba: clip.rgba }))
                });
            } else if job.is_some_and(|j| j.error().is_none()) {
                crate::perf::keep_drawing(KEY);
            }
            let made = self.came.get(id).and_then(Option::as_ref);
            let picture = made.and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{id}"), p));
            let does = match (made, cx.app.imagegen.job(*id).and_then(|j| j.error())) {
                (_, Some(e)) => format!("It was not made. {}", e.message()),
                (Some(_), _) => format!("{}. Press it to keep it in {}", asset.prompt, asset.package.clone().unwrap_or_else(|| package(cx.app))),
                (None, _) => format!("{}. It is being made", asset.prompt),
            };
            let size_of = made.map_or([1, 1], |p| [p.width, p.height]);
            let small = Small { id: &format!("{KEY}-made-{n}"), tip: Tip::new(&asset.name, &does), picture, size: size_of, on: false };
            if small.show_in(ui, cell.size()).clicked && made.is_some() {
                keep = Some(asset);
            }
        });
        });
        if let Some(asset) = keep {
            self.why = self.keep(cx.app, asset.job, asset.package).err();
        }
    }

    fn keep(&mut self, app: &mut App, job: u64, package: Option<String>) -> Result<(), String> {
        let package = app.save_package(package.as_deref())?;
        let kept = app.new_asset_keep(Some(job), &package, None).map_err(|e| keep_words(&e))?;
        let item = kept["item"].as_u64().ok_or("it was kept and did not say where")?;
        app.own_picture_go(&package, item)?;
        self.done(app);
        Ok(())
    }
}

impl Screen for NewPicture {
    fn id(&self) -> &'static str {
        KEY
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::NewPicture)
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("about", "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        if self.importing && cx.app.new_asset.staged.is_some() {
            if self.import.rows(cx) {
                self.importing = false;
                self.done(cx.app);
            }
            return;
        }
        self.ready(cx);
        self.rows(cx);
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: !self.importing }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.importing {
            let back = crate::ui::kit::button::Button::new("staged-back", "Back", "Leave this preview without keeping it");
            if back.show(ui) {
                self.importing = false;
                cx.app.new_asset.staged = None;
                self.why = None;
            } else {
                bar::gap(ui);
                self.import.tools(cx);
            }
            return;
        }
        let views = super::View::ALL.map(|view| VIEWS[view as usize]);
        let mut to = None;
        let right = tabs::switch_width(ui, &views);
        let room = cx.room[0] - right - 2.0 * bar::GAP;
        bar::ends(ui, cx.room[0], right, |end| match end {
            bar::End::Left => tools::new_options(ui, &mut self.hand, NOT_YET, room),
            bar::End::Right => {
                let labels = views.map(|(label, _)| label);
                let tips = views.map(|(_, tip)| tip);
                let off = [None, Some(NOT_YET), NO_MAKER];
                to = tabs::segmented_all(ui, &labels, &tips, &off, "new-picture-view", 0);
            }
        });
        if to == Some(super::View::Make as usize) && NO_MAKER.is_none() {
            self.go(cx, Way::Make);
        }
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        tools::strip(cx.ui, cx.app, &mut self.hand, None, Some(NOT_YET));
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        interact::panel(cx.ui, interact::Panel::Page);
        let ui = cx.ui;
        cx.app.pixels.take_files();
        let picked = bring::came(cx.app, For::New);
        if let Some(path) = std::mem::take(&mut cx.app.pixels.dropped).into_iter().next().or(picked) {
            self.why = self.begin_with(cx.app, &path).err();
            return;
        }
        self.importing &= cx.app.new_asset.staged.is_some();
        if self.importing {
            if let Some(why) = &self.why {
                crate::ui::screens::parts::says(ui, Level::Error, why);
            }
            if self.import.draw(cx) {
                self.importing = false;
                self.done(cx.app);
            }
            return;
        }
        let jobs = self.waiting(cx.app);
        let height = size::ROW + 4.0 * (CHOICE + GAP)
            + if jobs.is_empty() { 0.0 } else { size::ROW + SMALL + 2.0 * GAP }
            + self.why.as_ref().map_or(0.0, |_| size::ROW + GAP);
        let mut to = None;
        Area::here(ui, cx.room).pad(Pad::all(GAP)).stick(Stick::Centre, [WIDE, height])
            .scroll(ui, "##new-picture-start", |column| {
                column.gap(GAP);
                column.put(|_| Words::Strong.show(ui, &cx.studio.fonts(), "A new picture"));
                to = self.ways(cx, column);
                if !jobs.is_empty() {
                    self.made(cx, &jobs, column);
                }
                if let Some(why) = &self.why {
                    column.put(|w| feedback::explain(ui, Level::Error, why, w));
                }
            });
        if to.is_none() && cx.focused && free(ui) && !ui.is_any_item_active() && ui.is_key_pressed(Key::Enter) {
            to = Some(Way::Paint);
        }
        if let Some(way) = to {
            self.go(cx, way);
        }
    }

    fn status(&self, _app: &App) -> Status {
        if self.importing {
            return Status { hint: "K keeps this picture and opens it for painting.".into(), cells: Vec::new() };
        }
        let hint = "Return paints an empty one. Everything here can be changed later.".to_owned();
        Status { hint, cells: vec![Cell { id: "made", words: "Nothing made yet".to_owned(), does: "The picture is in no package until you begin", acts: false }] }
    }
}
