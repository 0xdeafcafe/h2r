//! Make: words or pictures of your own in, four pictures to choose from,
//! and the one that is chosen a new layer
//! (docs/apps/studio/design/picture.md). The jobs are
//! `App::imagegen`'s, the ones `image.*` runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bitmap_edit::LayerId;
use dear_imgui_rs::Ui;


use super::{Front, bring};
use crate::app::App;
use crate::app::image_gen::{GenInput, RefInput};
use crate::app::map_pack::Picture;
use crate::app::picture_files;
use crate::app::texture_editor::Clip;
use crate::imagegen::{Alpha, GenError};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, area};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::screens::usage;
use crate::ui::shell::Cx;

const KEY: &str = "picture-make";
/// The most pictures that go with the words.
const FROM: usize = 4;
pub(super) const HINT: &str = "Say what the picture is, or bring in one of your own. The one you press becomes a layer.";

/// Pictures that were asked for together.
#[derive(Clone, Debug, PartialEq)]
struct Batch {
    of: (Front, LayerId),
    jobs: Vec<u64>,
}

#[derive(Default)]
pub(super) struct Make {
    words: String,
    from: Vec<PathBuf>,
    batch: Option<Batch>,
    /// What came, by its job.
    came: HashMap<u64, Result<(Arc<Picture>, Clip), String>>,
    why: Option<String>,
    /// What makes them, when it is not the one that is set.
    by: Option<&'static str>,
    /// The art brief they hold to, by its sha256.
    brief: Option<String>,
    /// The briefs there are, and when they were read.
    briefs: Option<(Instant, Vec<(String, String)>)>,
}

/// How many pictures a press of Make asks for.
const FOUR: usize = 4;

/// How often the briefs are read again.
const BRIEFS_EVERY: Duration = Duration::from_secs(5);

/// What was pressed under one of the four.
enum Press {
    Take,
    Stop,
    Again,
}

fn own(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// `file` as a PNG in the job's own directory, whatever it came as.
fn as_png(app: &App, n: usize, file: &Path) -> Result<PathBuf, String> {
    if crate::api::reference::is_reference_data(app, file) {
        return Err(format!("{} is a picture of the game. Give one of your own", own(file)));
    }
    let (_, clip) = picture_files::open(file)?;
    let png = bitmap_edit::encode_png(clip.width, clip.height, &clip.rgba).map_err(|e| e.to_string())?;
    let dir = app.imagegen.next_dir().1.join("own");
    let to = dir.join(format!("{n}.png"));
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&to, png)).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(to)
}

impl Make {
    /// The view, over all of `room`. The one that was chosen, with a name
    /// for its layer.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], of: (Front, LayerId), off: Option<&str>) -> Option<(String, Clip)> {
        if let Some(from) = cx.app.pixels.make_from.take() {
            (self.words, self.brief) = (from.words, from.brief);
            self.from.clear();
            self.why = None;
        }
        cx.app.imagegen.poll();
        if cx.app.imagegen.busy() {
            crate::perf::keep_drawing(KEY);
        }
        let ui = cx.ui;
        for path in std::mem::take(&mut cx.app.pixels.dropped) {
            self.add(path);
        }
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let has_results = self.batch.as_ref().is_some_and(|b| b.of == of);
        let results = has_results.then(|| dock.cut(Edge::Bottom, Len::Part {
            share: 0.38, least: size::SCREEN_THUMB[1], most: size::SCREEN_STRIP[1],
        }));
        dock.fill(|request| {
            request.stick(Stick::Top, [size::DIALOG_CREATION, request.height()])
                .pad(Pad::all(space::EDGE))
                .scroll(ui, "##picture-make", |column| self.ask(cx, column, of, off));
        });
        let chosen = results.and_then(|results| {
            let mut choice = None;
            results.pad(Pad::all(space::EDGE)).scroll(ui, "##picture-make-results", |column| {
                choice = column.put(|width| self.four(cx, width, of, off));
            });
            choice
        });
        chosen
    }

    fn add(&mut self, path: PathBuf) {
        if self.from.len() >= FROM {
            self.why = Some(format!("{FROM} pictures at most go with the words"));
        } else if !self.from.contains(&path) {
            self.from.push(path);
        }
    }

    /// What it is made from.
    fn ask(&mut self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>, of: (Front, LayerId), off: Option<&str>) {
        let ui = cx.ui;
        column.gap(space::WORD);
        column.put(|_| words::section(ui, "What do you want?"));
        column.put(|w| {
            let tip = Tip::new("What do you want?", "In your own words: what it is of, its colours, how worn it is");
            area(ui, "make-words", tip, &mut self.words, [w, size::AI_PROMPT]);
        });
        let mut gone = None;
        for (n, path) in self.from.iter().enumerate() {
            column.put(|w| layout::across(ui, [w, size::ROW], &[Len::REST, Len::Is(size::FIELD)], space::ICON, |i, cell| {
                if i == 0 {
                    let name = own(path);
                    Row::new(&format!("make-from-{n}"), &name).icon(Icon::Picture).does("Reference picture").show_width(ui, cell.width());
                } else if Tool::new(&format!("make-from-{n}-off"), Icon::Close, "Take it off", "Makes them without this picture").key(Bound::None).side(size::FIELD).show(ui) {
                    gone = Some(n);
                }
            }));
        }
        if let Some(n) = gone {
            self.from.remove(n);
        }
        let maker = self.by.unwrap_or(cx.app.imagegen.source_name());
        let each = match cx.app.image_source(maker) {
            Ok(Some(source)) => source.picture_cost(),
            _ => cx.app.imagegen.picture_cost(),
        };
        column.put(|w| usage::of_make(cx, maker, FOUR, each, w));
        let why_not = self.why_not(cx.app, off);
        column.put(|_| bar::action_group(ui, |row| {
            if row.show(Button::new("make-four", "Make", "Makes four pictures of the size of this one, to choose from").tone(Tone::Primary).off(why_not.as_deref())) {
                self.why = self.start(cx.app, of).err();
            }
            let full = (self.from.len() >= FROM).then_some("Four pictures at most go with the words");
            if row.show(Button::new("make-from", "From a picture\u{2026}", "A picture of your own for them to look like. Or drop one here").off(full))
                && cx.studio.dialogs
                && let Some(path) = bring::ask(cx.app, bring::For::Make)
            {
                self.add(path);
            }
        }));
        self.how(cx, column);
        if let Some(why) = &self.why {
            column.put(|w| feedback::explain(ui, Level::Error, why, w));
        }
    }

    /// Who makes them, and the look they hold to.
    fn how(&mut self, cx: &mut Cx<'_, '_>, column: &mut Column<'_>) {
        let ui = cx.ui;
        let set = cx.app.imagegen.source_name();
        let mut makers = vec![("codex", "Codex"), ("claude", "Claude, as shapes")];
        if !makers.iter().any(|(id, _)| *id == set) {
            makers.push((set, set));
        }
        let now = self.by.unwrap_or(set);
        let at = makers.iter().position(|(id, _)| *id == now).unwrap_or(0);
        column.put(|w| layout::across(ui, [w, size::FIELD], &[Len::REST, Len::REST], space::WORD, |n, cell| {
            let w = cell.width();
            if n == 1 {
                self.brief_field(ui, cx.app, w);
                return;
            }
            let names: Vec<&str> = makers.iter().map(|(_, name)| *name).collect();
            let tip = Tip::new("Made by", "What makes these pictures. Others go on being made as they were");
            if let Some(n) = Combo::new("make-by", tip, names[at], w).choose(ui, &names, at) {
                self.by = Some(makers[n].0).filter(|id| *id != set);
            }
        }));
        let goes = match now {
            "codex" => "The words, the brief and your pictures go to Codex",
            "claude" => "The words and the brief go to Claude, which draws them as shapes. It takes no pictures",
            "openai" => "The words, the brief and your pictures go to OpenAI",
            _ => host_shell::words::fixed("Made on this Mac"),
        };
        column.put(|w| words::paragraph(ui, goes, crate::theme::DIM, w));
        if now == "codex"
            && let Some(why) = column.put(|w| sign_in(cx, w))
        {
            self.why = Some(why);
        }
    }

    fn brief_field(&mut self, ui: &Ui, app: &App, w: f32) {
        if self.briefs.as_ref().is_none_or(|(at, _)| at.elapsed() > BRIEFS_EVERY) {
            self.briefs = Some((Instant::now(), app.new_asset_briefs()));
        }
        let briefs = self.briefs.as_ref().map_or(&[][..], |(_, b)| b.as_slice());
        let names: Vec<&str> = std::iter::once("None").chain(briefs.iter().map(|(_, name)| name.as_str())).collect();
        let at = self.brief.as_ref().and_then(|sha| briefs.iter().position(|(s, _)| s == sha)).map_or(0, |n| n + 1);
        let tip = Tip::new("Art brief", "The look they hold to: cards of the art bible, put before your words");
        if let Some(n) = Combo::new("make-brief", tip, names[at], w).choose(ui, &names, at) {
            self.brief = n.checked_sub(1).map(|n| briefs[n].0.clone());
        }
    }

    fn why_not(&self, app: &App, off: Option<&str>) -> Option<String> {
        if let Some(why) = off {
            return Some(why.to_owned());
        }
        if app.imagegen.busy() {
            return Some("Pictures are being made. Stop them or wait".to_owned());
        }
        if self.by.unwrap_or(app.imagegen.source_name()) == "claude" && !self.from.is_empty() {
            return Some("Claude draws from words alone. Take the pictures off, or have another make them".to_owned());
        }
        self.words.trim().is_empty().then(|| "Say what the picture is first".to_owned())
    }

    fn start(&mut self, app: &mut App, of: (Front, LayerId)) -> Result<(), String> {
        let d = app.pixels.doc.as_ref().ok_or("No picture is open")?;
        let size = Some((d.width(), d.height()));
        let files = self.from.iter().enumerate().map(|(n, f)| as_png(app, n, f));
        let references = files.collect::<Result<Vec<_>, _>>()?.into_iter().map(RefInput::File).collect();
        let by = self.by.map_or(Ok(None), |id| app.image_source(id))?;
        let brief = self.brief.as_deref().map(|sha| app.new_asset_brief(sha)).transpose()?;
        let words = self.words.trim();
        let prompt = match &brief {
            Some((text, _)) if !text.is_empty() => format!("{text}\n\nThe picture: {words}"),
            _ => words.to_owned(),
        };
        let input = GenInput { prompt, references, slot: None, size, alpha: Alpha::Auto, out: None, from: None };
        let jobs = app.image_generate_set_by(input, FOUR, brief.map(|(_, stamp)| stamp), by)?;
        self.came.clear();
        self.batch = Some(Batch { of, jobs });
        Ok(())
    }

    /// Reads what job `id` made, once.
    fn read(&mut self, app: &App, id: u64) {
        if self.came.contains_key(&id) {
            return;
        }
        let Some(made) = app.imagegen.job(id).and_then(|j| j.outcome()) else { return };
        let read = picture_files::open(&made.fitted).map(|(_, clip)| {
            let picture = Picture { width: clip.width, height: clip.height, rgba: clip.rgba.clone() };
            (Arc::new(picture), clip)
        });
        self.came.insert(id, read);
    }

    /// The four that were asked for last for this picture.
    fn four(&mut self, cx: &mut Cx<'_, '_>, w: f32, of: (Front, LayerId), off: Option<&str>) -> Option<(String, Clip)> {
        let batch = self.batch.clone().filter(|b| b.of == of)?;
        let ui = cx.ui;
        let mut press = None;
        for id in &batch.jobs {
            self.read(cx.app, *id);
        }
        layout::tiles(ui, w, [size::COMBO_MIN, size::SCREEN_STRIP[0]], space::WORD, batch.jobs.len(), |n, cell| {
            let id = batch.jobs[n];
            if let Some(what) = self.one(cx, n, id, cell, off) {
                press = Some((n, id, what));
            }
        });
        let (n, id, what) = press?;
        match what {
            Press::Stop => {
                cx.app.imagegen.stop(id);
            }
            Press::Again => match cx.app.imagegen.again(id) {
                Ok(new) => {
                    if let Some(slot) = self.batch.as_mut().and_then(|b| b.jobs.get_mut(n)) {
                        *slot = new;
                    }
                    self.why = None;
                }
                Err(why) => self.why = Some(why),
            },
            Press::Take => {
                if let Err(why) = cx.app.image_accept(id, None) {
                    cx.app.info(why);
                }
                let (_, clip) = self.came.get(&id)?.as_ref().ok()?;
                return Some(("Made".to_owned(), clip.clone()));
            }
        }
        None
    }

    /// One of them: its picture, and under it how far it is or what went
    /// wrong.
    fn one(&self, cx: &mut Cx<'_, '_>, n: usize, id: u64, cell: Area, off: Option<&str>) -> Option<Press> {
        let ui = cx.ui;
        let job = cx.app.imagegen.job(id);
        let running = job.is_some_and(|j| j.state_name() == "running");
        let secs = job.map_or(0, |j| j.report()["elapsed_ms"].as_u64().unwrap_or(0) / 1000);
        let known = job.is_some();
        let stopped = job.is_some_and(|j| j.error() == Some(&GenError::Stopped));
        let why = match (job, self.came.get(&id)) {
            (None, _) => Some("It is gone: too many were made since".to_owned()),
            (_, Some(Err(why))) => Some(why.clone()),
            (Some(j), _) => j.error().map(|e| if stopped { "Stopped".to_owned() } else { e.message().to_owned() }),
        };
        let made = self.came.get(&id).and_then(|c| c.as_ref().ok());
        let picture = made.and_then(|(p, _)| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{n}"), p));
        let does = match (&why, running) {
            (Some(why), _) => why.as_str(),
            (_, true) => "It is being made",
            _ => "Press it to have it as a new layer",
        };
        let size_of = made.map_or([1, 1], |(p, _)| [p.width, p.height]);
        let name = format!("Picture {}", n + 1);
        let mut tile = Dock::new(ui, cell);
        tile.gap(space::ICON);
        let hit = tile.top(size::LEVEL_PICTURE, |picture_room| {
            Small { id: &format!("make-{n}"), tip: Tip::new(&name, does), picture, size: size_of, on: false }.show_in(ui, picture_room.size())
        })?;
        let mut press = (hit.clicked && picture.is_some()).then_some(Press::Take);
        if press.is_some()
            && let Some(why) = off
        {
            cx.app.info(why);
            press = None;
        }
        tile.fill(|details| {
            layout::column_wide(ui, details.width(), |column| {
                column.gap(space::ICON);
                let id = format!("make-{n}-act");
                if running {
                    column.put(|w| feedback::progress(ui, w, None));
                    column.put(|_| words::muted(ui, format!("{secs} s")));
                    if column.put(|_| Button::new(&id, "Stop", "Leaves this one unmade").show(ui)) {
                        press = Some(Press::Stop);
                    }
                } else if let Some(why) = why {
                    let level = if stopped { Level::Info } else { Level::Error };
                    column.put(|w| feedback::message(ui, level, &why, w));
                    if known && column.put(|_| Button::new(&id, "Try again", "Asks for this one once more").show(ui)) {
                        press = Some(Press::Again);
                    }
                }
            });
        });
        press
    }
}

/// Codex is not ready, and what to do about that.
/// Why the sign-in failed, if it did. Nothing is asked by an editor with no
/// window.
pub(in crate::ui::screens) fn sign_in(cx: &mut Cx<'_, '_>, w: f32) -> Option<String> {
    if !cx.studio.dialogs {
        return None;
    }
    let ui = cx.ui;
    cx.app.codex_settings();
    cx.app.codex.refresh_if_stale();
    let (st, _) = cx.app.codex.status_cached().filter(|(st, _)| !st.ready())?;
    let going = cx.app.codex.signing_in();
    let (words, does) = if going { ("Cancel", "Gives the sign-in up") } else { ("Sign in", "Opens your browser for ChatGPT's sign-in") };
    let button = Button::new("make-sign-in", words, does);
    let why = match going {
        true => "Finish signing in, in your browser".to_owned(),
        false => st.fix().unwrap_or_else(|| "Codex is signed out".to_owned()),
    };
    let mut failed = None;
    let mut dock = Dock::new(ui, Area::here(ui, [w, size::ROW]));
    dock.gap(space::WORD);
    if st.installed {
        dock.right(Len::Is(button.natural(ui)), |_| {
            if !button.show(ui) {
                return;
            }
            if going {
                cx.app.codex.cancel_sign_in();
            } else if let Err(e) = cx.app.codex.sign_in() {
                failed = Some(e.message);
            }
        });
    }
    dock.fill(|left| feedback::message(ui, if going { Level::Info } else { Level::Warning }, &why, left.width()));
    failed
}
