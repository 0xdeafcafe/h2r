//! Pictures in the style of one of the game's: it, and the three made like
//! it beside it. Its size, colours and strokes are measured and put in
//! words; its pixels go nowhere (docs/apps/studio/asset-makers.md).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use map::FourCC;

use super::{AGAIN_KEY, GO_KEY, KEEP_KEY, OPEN_KEY, keep, open};
use crate::app::map_pack::Picture;
use crate::app::new_asset::{Made, keep_words};
use crate::app::{App, picture_files, tag_api};
use crate::asset_maker::LikeSet;
use crate::imagegen::{GenError, Job};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, TagField, TagHit, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::screens::parts::{leaf, open_tag};
use crate::ui::screens::pick::Pick;
use crate::ui::screens::picture::sign_in;
use crate::ui::shell::Cx;

const KEY: &str = "maker-like";
const BITM: FourCC = FourCC(*b"bitm");
const NO_LEVEL: &str = "Open a level first, to pick one of its pictures";

/// The picture of the game's that others are made like, by its name and
/// which of its images.
type Of = (String, usize);

#[derive(Default)]
pub(super) struct Like {
    pick: Pick,
    /// The one of the three that is picked.
    on: usize,
    /// What came, by its job.
    came: HashMap<u64, Option<Arc<Picture>>>,
    own: Option<(Of, Option<Arc<Picture>>)>,
    /// The set whose comparison was asked for.
    compared: Option<u64>,
}

/// The newest three made like the picture the page is on.
fn set(app: &App) -> Option<&LikeSet> {
    let (bitmap, image) = app.make_like_of()?;
    app.maker.set(app.make_like_latest(&bitmap, image)?)
}

/// The comparison of the last three with the game's own.
pub(super) fn sheet(app: &App) -> Option<PathBuf> {
    set(app)?.sheet.clone()
}

/// How the last three are doing, for the status bar.
pub(super) fn state(app: &App) -> String {
    let Some(set) = set(app) else { return "None made yet".to_owned() };
    let count = |f: &dyn Fn(&Job) -> bool| set.jobs.iter().filter_map(|id| app.imagegen.job(*id)).filter(|j| f(j)).count();
    match count(&|j| j.state_name() == "running") {
        0 => format!("{} made", count(&|j| j.outcome().is_some())),
        n => format!("{n} being made"),
    }
}

/// Why Codex can't be asked, when it is what makes them.
fn codex_off(app: &App) -> Option<String> {
    if app.imagegen.source_name() != "codex" {
        return None;
    }
    match app.codex.status_cached() {
        None => Some("Asking Codex who is signed in".to_owned()),
        Some((st, _)) => (!st.ready()).then(|| st.fix().unwrap_or_else(|| "Codex is signed out".to_owned())),
    }
}

/// Why no three can be made now.
fn off(app: &App) -> Option<String> {
    if app.make_like_of().is_none() {
        return Some("Pick the picture they are to be like first".to_owned());
    }
    if app.imagegen.busy() {
        return Some("Pictures are being made. Stop them or wait".to_owned());
    }
    codex_off(app)
}

/// The tag path that is offered: beside the one it is like.
fn usual(app: &App) -> String {
    app.make_like_of().map_or_else(String::new, |(bitmap, _)| format!("{bitmap}_like"))
}

impl Like {
    pub(super) fn go(&mut self, app: &mut App) {
        let Some((bitmap, image)) = app.make_like_of().filter(|_| off(app).is_none()) else { return };
        let notes = Some(app.maker.ui.notes.trim().to_owned()).filter(|n| !n.is_empty());
        app.maker.ui.said = app.make_like_quick(&bitmap, image, notes).err().map(Err);
        self.on = 0;
    }

    pub(super) fn step(&mut self, app: &App, by: isize) {
        let many = set(app).map_or(0, |s| s.jobs.len());
        self.on = self.on.saturating_add_signed(by).min(many.saturating_sub(1));
    }

    /// Why the one that is picked can't be kept.
    fn keep_off(&self, app: &mut App) -> Option<String> {
        let Some(set) = set(app) else { return Some("Make three first, and pick one".to_owned()) };
        let made = set.jobs.get(self.on).is_some_and(|id| app.imagegen.job(*id).is_some_and(|j| j.outcome().is_some()));
        if !made {
            return Some("The one that is picked is not made".to_owned());
        }
        if set.sheet_error.is_some() {
            return Some("The comparison with the game's own failed. Try it again first".to_owned());
        }
        if set.sheet.is_none() {
            return Some("Wait for all three: they are put beside the game's own first".to_owned());
        }
        let usual = usual(app);
        keep::target(app, Made::Bitmap, &usual).err()
    }

    pub(super) fn keep(&mut self, app: &mut App) {
        if self.keep_off(app).is_some() {
            return;
        }
        let (Some((bitmap, image)), Some(id)) = (app.make_like_of(), set(app).map(|s| s.id)) else { return };
        let tag = keep::tag(app, &usual(app));
        let done = keep::into(app).and_then(|package| {
            let kept = app.make_like_keep_for((&bitmap, image), id, self.on, &package, &tag);
            kept.map_err(|e| keep_words(&e))
        });
        app.maker.ui.said = done.err().map(Err);
        app.maker.ui.check.clear();
    }

    /// Puts the three beside the game's own once all have come, or failed.
    fn compare(&mut self, app: &mut App) {
        app.imagegen.poll();
        let Some(set) = set(app) else { return };
        let id = set.id;
        let jobs: Vec<&Job> = set.jobs.iter().filter_map(|id| app.imagegen.job(*id)).collect();
        let running = jobs.iter().any(|j| j.state_name() == "running");
        let some = jobs.iter().any(|j| j.outcome().is_some());
        if running {
            crate::perf::keep_drawing(KEY);
        }
        let waits = set.sheet.is_none() && set.sheet_error.is_none() && self.compared != Some(id);
        if waits && !running && some {
            self.compared = Some(id);
            if let Err(why) = app.make_like_report(Some(id), 1) {
                app.maker.ui.said = Some(Err(why));
            }
        }
    }

    pub(super) fn compare_again(&mut self, app: &mut App) {
        if let Some(id) = set(app).filter(|s| s.sheet_error.is_some()).map(|s| s.id) {
            app.make_like_retry_sheet(id);
            self.compared = None;
        }
    }

    /// The list of the level's pictures `list` is open under, if it is: the
    /// one that is picked is the one to be like.
    fn picking(&mut self, cx: &mut Cx<'_, '_>, list: &str) {
        let now = cx.app.make_like_of().map(|(b, _)| b).unwrap_or_default();
        if let Some(path) = self.pick.show(cx.ui, cx.app.shown_tags(), list, &[BITM], &now) {
            be_like(cx.app, &path);
        }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let why = off(cx.app);
        let make = Tool::new("maker-three", Icon::Star, "Make three", "Three new pictures in the style of the one that is picked");
        if make.key(Bound::Panel(GO_KEY)).off(why.as_deref()).show(ui) {
            self.go(cx.app);
        }
        bar::next(ui);
        let at = sheet(cx.app);
        let compare = Tool::new("maker-compare", Icon::Show, "Open the comparison", "The game's own beside the three, at the size the game has them");
        if compare.key(Bound::Panel(OPEN_KEY)).off(at.is_none().then_some("There is none until all three have come")).show(ui)
            && let Some(at) = at
        {
            open(&at);
        }
        bar::next(ui);
        let failed = set(cx.app).is_some_and(|s| s.sheet_error.is_some());
        let again = Tool::new("maker-compare-again", Icon::Refresh, "Compare again", "Puts the three beside the game's own once more");
        if again.key(Bound::Panel(AGAIN_KEY)).off((!failed).then_some("The comparison has not failed")).show(ui) {
            self.compare_again(cx.app);
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        self.compare(cx.app);
        let ui = cx.ui;
        let area = Area::here(ui, room).paint(theme::VIEWPORT_BG);
        let Some(of) = cx.app.make_like_of() else {
            area.draw(ui, |area| self.empty(cx, area));
            return;
        };
        area.draw(ui, |area| {
            area.stick(Stick::Top, [size::DIALOG_CREATION, area.height()])
                .scroll(ui, "##maker-like", |column| {
                    column.inset(Pad::all(space::edge()), |column| {
                        if cx.app.imagegen.source_name() == "codex" {
                            column.put(|width| {
                                let area = Area::here(ui, [width, size::button()]);
                                if let Some(why) = sign_in(cx, area.corners().0[0], area.width()) {
                                    cx.app.maker.ui.said = Some(Err(why));
                                }
                            });
                        }
                        column.put(|width| self.four(cx, width, &of));
                    });
                });
        });
    }

    fn empty(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let open = cx.app.session.is_open();
        let hint = if open { "Its size, colours and strokes are measured and put in words. The picture itself is never sent" } else { NO_LEVEL };
        let act = open.then_some(("Pick a picture", "Lists the pictures of this level"));
        if feedback::empty(ui, "maker-like-none", Icon::Picture, "Pick a picture of the game's, for others in its style", hint, act, area.size()) {
            self.pick.open(ui, "maker-like-here");
        }
        self.picking(cx, "maker-like-here");
    }

    /// The game's own, then the three. They stack when two no longer fit.
    fn four(&mut self, cx: &mut Cx<'_, '_>, width: f32, of: &Of) {
        let ui = cx.ui;
        let gap = space::edge();
        let pair = Area::here(ui, [width, size::DIALOG_CAP]);
        let cells = pair.columns(&[Len::REST; 2], gap);
        let least = cells[0].width().min(cells[1].width()).max(size::SCREEN_THUMB[0]);
        let side = width.min(least).min(pair.height());
        let tall = side + size::row() + size::button() + 2.0 * space::icon();
        let jobs = set(cx.app).map(|s| s.jobs.clone());

        layout::tiles(ui, width, [least, tall], gap, 1 + jobs.as_ref().map_or(3, Vec::len), |n, tile| {
            tile.stick(Stick::Top, [side, tile.height()]).draw(ui, |tile| {
                if n == 0 {
                    self.original(cx, tile, of);
                } else {
                    let job = jobs.as_ref().and_then(|jobs| jobs.get(n - 1)).copied();
                    self.one(cx, tile, n - 1, job);
                }
            });
        });
    }

    fn original(&mut self, cx: &mut Cx<'_, '_>, tile: Area, of: &Of) {
        let ui = cx.ui;
        if self.own.as_ref().is_none_or(|(o, _)| o != of) {
            let tag = tag_api::find_tag(cx.app.shown_tags(), &format!("{BITM}:{}", of.0));
            let own = tag.and_then(|tag| cx.app.bitmap_picture(tag, of.1).ok());
            self.own = Some((of.clone(), own.map(Arc::new)));
        }
        let own = self.own.as_ref().and_then(|(_, p)| p.clone());
        let picture = own.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-own"), p));
        let tip = Tip::new(leaf(&of.0), "The game's own. Press it to pick another").note(&of.0);
        let small = Small { id: "maker-own", tip, picture, size: own.as_ref().map_or([1, 1], |p| [p.width, p.height]), on: false };
        layout::column_wide(ui, tile.width(), |column| {
            column.gap(space::icon());
            column.band(tile.width(), |picture| {
                if small.show_in(ui, picture.size()).clicked {
                    self.pick.open(ui, "maker-like-there");
                }
                self.picking(cx, "maker-like-there");
            });
            caption(ui, column, "The game's own");
        });
    }

    /// One of the three, and under it how far it is or what went wrong.
    fn one(&mut self, cx: &mut Cx<'_, '_>, tile: Area, n: usize, id: Option<u64>) {
        let ui = cx.ui;
        let job = id.and_then(|id| cx.app.imagegen.job(id));
        if let (Some(id), Some(made)) = (id, job.and_then(|j| j.outcome())) {
            self.came.entry(id).or_insert_with(|| {
                let (_, clip) = picture_files::open(&made.fitted).ok()?;
                Some(Arc::new(Picture { width: clip.width, height: clip.height, rgba: clip.rgba }))
            });
        }
        let running = job.is_some_and(|j| j.state_name() == "running");
        let secs = job.map_or(0, |j| j.report()["elapsed_ms"].as_u64().unwrap_or(0) / 1000);
        let stopped = job.is_some_and(|j| j.error() == Some(&GenError::Stopped));
        let why = match (id, job) {
            (Some(_), None) => Some("It is gone: too many were made since".to_owned()),
            (_, Some(j)) => j.error().map(|e| if stopped { "Stopped".to_owned() } else { e.message().to_owned() }),
            (None, _) => None,
        };
        let known = job.is_some();
        let made = id.and_then(|id| self.came.get(&id)).and_then(Option::as_ref);
        let picture = made.and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{n}"), p));
        let does = match (&why, running, made) {
            (Some(why), ..) => why.as_str(),
            (_, true, _) => "It is being made",
            (_, _, Some(_)) => "Press it to pick it, then Keep",
            _ => "Not made yet: Make three asks for it",
        };
        let name = format!("Picture {}", n + 1);
        let available = made.is_some();
        let small = Small { id: &format!("maker-one-{n}"), tip: Tip::new(&name, does), picture, size: made.map_or([1, 1], |p| [p.width, p.height]), on: available && self.on == n };
        let act = format!("maker-one-{n}-act");
        layout::column_wide(ui, tile.width(), |column| {
            column.gap(space::icon());
            column.band(tile.width(), |picture| {
                if small.show_in(ui, picture.size()).clicked && available {
                    self.on = n;
                }
            });
            if running {
                caption(ui, column, &format!("{name}, {secs} s"));
                let button = Button::new(&act, "Stop", "Leaves this one unmade");
                if tile_action(ui, column, button)
                    && let Some(id) = id
                {
                    cx.app.imagegen.stop(id);
                }
            } else if let Some(why) = &why {
                column.band(size::row(), |area| {
                    feedback::message(ui, if stopped { Level::Info } else { Level::Error }, why, area.width());
                });
                let button = Button::new(&act, "Try again", "Asks for this one once more");
                if known && tile_action(ui, column, button)
                    && let Some(id) = id
                {
                    self.again(cx.app, n, id);
                }
            } else {
                caption(ui, column, &name);
            }
        });
    }

    /// Asks for one of the three once more. They are compared again when it
    /// has come.
    fn again(&mut self, app: &mut App, n: usize, job: u64) {
        let new = match app.imagegen.again(job) {
            Ok(new) => new,
            Err(why) => {
                app.maker.ui.said = Some(Err(why));
                return;
            }
        };
        let Some(id) = set(app).map(|s| s.id) else { return };
        if let Some(set) = app.maker.set_mut(id) {
            (set.sheet, set.sheet_error) = (None, None);
            if let Some(slot) = set.jobs.get_mut(n) {
                *slot = new;
            }
        }
        self.compared = None;
    }

    pub(super) fn rows(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let of = cx.app.make_like_of();
        let path = of.as_ref().map_or("", |(b, _)| b.as_str());
        let off = (!cx.app.session.is_open()).then_some(NO_LEVEL);
        let tip = Tip::new("Like", "The picture of the game's that they are in the style of").note(path);
        let mut hit = None;
        Property { id: "maker-of-row", tip, value: path, off, ..Property::default() }.show(ui, |w, _| {
            let field = TagField { id: "maker-of", tip, icon: Icon::Picture, path, class: "bitm", missing: false, takes: &["bitm"], width: w, change: Change::None, off };
            ui.group(|| hit = field.show(ui));
            if hit == Some(TagHit::Pick) {
                self.pick.open(ui, "maker-of-list");
            }
            self.picking(cx, "maker-of-list");
        });
        match hit {
            Some(TagHit::Open) => open_tag(cx.app, BITM, path, cx.actions),
            Some(TagHit::Clear) => {
                cx.app.maker.ui.like = None;
                cx.app.maker.ui.said = None;
            }
            Some(TagHit::Drop(path)) => be_like(cx.app, &path),
            _ => {}
        }
        let tip = Tip::new("What it shows", "In your own words. They go with what was measured, and may be left empty");
        Property { id: "maker-notes-row", tip, ..Property::default() }.show(ui, |w, _| {
            TextField::new("maker-notes", tip, "a warning sign", w).show(ui, &mut cx.app.maker.ui.notes);
        });
        let usual = usual(cx.app);
        keep::rows(cx, &usual);
        if let Some(why) = set(cx.app).and_then(|s| s.sheet_error.clone()) {
            keep::words(cx, Level::Error, &format!("They could not be put beside the game's own: {why}"));
        }
        keep::kept(cx, set(cx.app).and_then(|s| s.kept.as_ref()));
        let off = self.keep_off(cx.app);
        if off.is_none()
            && let Ok(Some(to)) = keep::target(cx.app, Made::Bitmap, &usual)
        {
            keep::words(cx, Level::Info, &format!("Keep adds {} and {}", to.tag, to.file));
        }
        if keep_button(ui, "Puts the one that is picked in the package, as a tag of its own", off.as_deref()) {
            self.keep(cx.app);
        }
    }
}

/// The level's picture at `path` is the one to be like.
fn be_like(app: &mut App, path: &str) {
    let ui = &mut app.maker.ui;
    ui.like = Some((path.to_owned(), 0));
    ui.said = None;
    ui.check.clear();
}

/// Words under one of the four.
fn caption(ui: &Ui, column: &mut Column<'_>, caption: &str) {
    column.band(size::row(), |row| {
        let words = words::fit(ui, caption, row.width());
        row.stick(Stick::Left, [row.width(), ui.text_line_height()]).draw(ui, |_| words::muted(ui, words));
    });
}

fn tile_action(ui: &Ui, column: &mut Column<'_>, button: Button<'_>) -> bool {
    column.band(size::button(), |row| {
        row.stick(Stick::Right, [button.natural(ui), size::button()])
            .draw(ui, |area| button.width(area.width()).show(ui))
            .unwrap_or(false)
    }).unwrap_or(false)
}

pub(super) fn keep_button(ui: &Ui, does: &str, off: Option<&str>) -> bool {
    let button = Button::new("maker-keep", "Keep it", does)
        .icon(Icon::Save).tone(Tone::Primary).big().key(Bound::Panel(KEEP_KEY)).off(off);
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::edge(), space::GROUP), |column| {
            column.put(|width| button.width(button.natural(ui).min(width)).show(ui))
        })
    })
}
