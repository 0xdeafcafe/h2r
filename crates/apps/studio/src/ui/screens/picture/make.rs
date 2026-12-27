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
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, area};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::screens::parts::named;
use crate::ui::shell::Cx;

const KEY: &str = "picture-make";
/// How wide what is asked for and what comes of it are at most.
const WIDE: f32 = 640.0;
const WORDS_H: f32 = 64.0;
/// The most pictures that go with the words.
const FROM: usize = 4;
/// The least a picture to choose from is across.
const LEAST: f32 = 96.0;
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
        let mut chosen = None;
        scroll(ui, "##picture-make", room, || {
            let [x, y] = ui.cursor_screen_pos();
            let w = (room[0] - 4.0 * space::EDGE).clamp(LEAST, WIDE);
            let left = x + ((room[0] - w) * 0.5).max(0.0).floor();
            ui.set_cursor_screen_pos([left, y + 2.0 * space::EDGE]);
            self.ask(cx, left, w, of, off);
            // The page ends here until four were asked for.
            end_at(ui, ui.cursor_screen_pos());
            chosen = self.four(cx, left, w, room[1], of, off);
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
    fn ask(&mut self, cx: &mut Cx<'_, '_>, left: f32, w: f32, of: (Front, LayerId), off: Option<&str>) {
        let ui = cx.ui;
        let next = |gap: f32| {
            let [_, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([left, y + gap]);
        };
        text_row(ui, w, t::LABEL, "What it is");
        next(0.0);
        area(ui, "make-words", Tip::new("What it is", "In your own words: what it is of, its colours, how worn it is"), &mut self.words, [w, WORDS_H]);
        next(space::WORD);
        let mut gone = None;
        for (n, path) in self.from.iter().enumerate() {
            let [x, y] = ui.cursor_screen_pos();
            text_row(ui, w - size::FIELD - space::ICON, t::TEXT, &format!("From {}", own(path)));
            ui.set_cursor_screen_pos([x + w - size::FIELD, y]);
            if Tool::new(&format!("make-from-{n}-off"), Icon::Close, "Take it off", "Makes them without this picture").key(Bound::None).side(size::FIELD).show(ui) {
                gone = Some(n);
            }
            ui.set_cursor_screen_pos([left, y + size::ROW]);
        }
        if let Some(n) = gone {
            self.from.remove(n);
        }
        next(space::ICON);
        let why_not = self.why_not(cx.app, off);
        if Button::new("make-four", "Make four", "Makes four pictures of the size of this one, to choose from").tone(Tone::Primary).off(why_not.as_deref()).show(ui) {
            self.why = self.start(cx.app, of).err();
        }
        bar::next(ui);
        let full = (self.from.len() >= FROM).then_some("Four pictures at most go with the words");
        let add = Button::new("make-from", "From a picture\u{2026}", "A picture of your own for them to look like. Or drop one here").off(full);
        if add.show(ui) && cx.studio.dialogs
            && let Some(path) = bring::ask(cx.app, bring::For::Make)
        {
            self.add(path);
        }
        next(space::WORD);
        self.how(cx, left, w);
        next(space::ICON);
        if let Some(why) = &self.why {
            feedback::explain(ui, Level::Error, why, w);
            next(space::ICON);
        }
        next(space::WORD);
    }

    /// Who makes them, and the look they hold to.
    fn how(&mut self, cx: &mut Cx<'_, '_>, left: f32, w: f32) {
        let ui = cx.ui;
        let [_, y] = ui.cursor_screen_pos();
        let set = cx.app.imagegen.source_name();
        let mut makers = vec![("codex", "Codex"), ("claude", "Claude, as shapes")];
        if !makers.iter().any(|(id, _)| *id == set) {
            makers.push((set, set));
        }
        let now = self.by.unwrap_or(set);
        let at = makers.iter().position(|(id, _)| *id == now).unwrap_or(0);
        let half = ((w - space::WORD) * 0.5).floor();
        named(ui, "Made by", half, |w| {
            let names: Vec<&str> = makers.iter().map(|(_, name)| *name).collect();
            let tip = Tip::new("Made by", "What makes these pictures. Others go on being made as they were");
            if let Some(n) = Combo::new("make-by", tip, names[at], w).choose(ui, &names, at) {
                self.by = Some(makers[n].0).filter(|id| *id != set);
            }
        });
        ui.set_cursor_screen_pos([left + half + space::WORD, y]);
        named(ui, "Art brief", half, |w| self.brief_field(ui, cx.app, w));
        ui.set_cursor_screen_pos([left, y + size::FIELD + space::ICON]);
        let goes = match now {
            "codex" => "The words, the brief and your pictures go to Codex",
            "claude" => "The words and the brief go to Claude, which draws them as shapes. It takes no pictures",
            "openai" => "The words, the brief and your pictures go to OpenAI",
            _ => host_shell::words::fixed("Made on this Mac"),
        };
        text_row(ui, w, t::DIM, goes);
        if now == "codex"
            && let Some(why) = sign_in(cx, left, w)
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
        let jobs = app.image_generate_set_by(input, 4, brief.map(|(_, stamp)| stamp), by)?;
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

    /// The four that were asked for last for this picture, two by two.
    fn four(&mut self, cx: &mut Cx<'_, '_>, left: f32, w: f32, tall: f32, of: (Front, LayerId), off: Option<&str>) -> Option<(String, Clip)> {
        let batch = self.batch.clone().filter(|b| b.of == of)?;
        let ui = cx.ui;
        let top = ui.cursor_screen_pos()[1];
        let under = size::BUTTON + size::ROW + 2.0 * space::ICON;
        // Both rows are in sight when there is room for them.
        let high = (tall * 0.5 - under).min((w - space::WORD) * 0.5);
        let side = high.max(LEAST).floor();
        let mut press = None;
        for (n, id) in batch.jobs.iter().enumerate() {
            self.read(cx.app, *id);
            let at = [left + (n % 2) as f32 * (side + space::WORD), top + (n / 2) as f32 * (side + under)];
            ui.set_cursor_screen_pos(at);
            if let Some(what) = self.one(cx, n, *id, at, side, off) {
                press = Some((n, *id, what));
            }
        }
        ui.set_cursor_screen_pos([left, top + 2.0 * (side + under)]);
        ui.dummy([1.0, 1.0]);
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
    fn one(&self, cx: &mut Cx<'_, '_>, n: usize, id: u64, at: [f32; 2], side: f32, off: Option<&str>) -> Option<Press> {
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
        let hit = Small { id: &format!("make-{n}"), tip: Tip::new(&name, does), picture, size: size_of, on: false }.show(ui, side);
        let mut press = (hit.clicked && picture.is_some()).then_some(Press::Take);
        if press.is_some()
            && let Some(why) = off
        {
            cx.app.info(why);
            press = None;
        }
        let y = at[1] + side + space::ICON;
        ui.set_cursor_screen_pos([at[0], y]);
        if running {
            feedback::progress(ui, side, None);
            ui.set_cursor_screen_pos([at[0], y + space::ICON]);
            text_row(ui, side, t::DIM, &format!("{secs} s"));
            if under(ui, at[0] + side, y + space::ICON, n, "Stop", "Leaves this one unmade") {
                press = Some(Press::Stop);
            }
        } else if let Some(why) = why {
            let level = if stopped { Level::Info } else { Level::Error };
            feedback::message(ui, level, &why, side);
            if known && under(ui, at[0] + side, y + size::ROW, n, "Try again", "Asks for this one once more") {
                press = Some(Press::Again);
            }
        }
        press
    }
}

/// Codex is not ready, and what to do about that, from `left` and `w` wide.
/// Why the sign-in failed, if it did. Nothing is asked by an editor with no
/// window.
pub(in crate::ui::screens) fn sign_in(cx: &mut Cx<'_, '_>, left: f32, w: f32) -> Option<String> {
    if !cx.studio.dialogs {
        return None;
    }
    let ui = cx.ui;
    cx.app.codex_settings();
    cx.app.codex.refresh_if_stale();
    let (st, _) = cx.app.codex.status_cached().filter(|(st, _)| !st.ready())?;
    let [_, y] = ui.cursor_screen_pos();
    let going = cx.app.codex.signing_in();
    let (words, does) = if going { ("Cancel", "Gives the sign-in up") } else { ("Sign in", "Opens your browser for ChatGPT's sign-in") };
    let button = Button::new("make-sign-in", words, does);
    let room = if st.installed { button.natural(ui) + space::WORD } else { 0.0 };
    let why = match going {
        true => "Finish signing in, in your browser".to_owned(),
        false => st.fix().unwrap_or_else(|| "Codex is signed out".to_owned()),
    };
    feedback::message(ui, if going { Level::Info } else { Level::Warning }, &why, w - room);
    let mut failed = None;
    if st.installed {
        ui.set_cursor_screen_pos([left + w - room + space::WORD, y]);
        if button.show(ui) {
            if going {
                cx.app.codex.cancel_sign_in();
            } else if let Err(e) = cx.app.codex.sign_in() {
                failed = Some(e.message);
            }
        }
    }
    ui.set_cursor_screen_pos([left, y + size::BUTTON + space::ICON]);
    failed
}

/// The button under one of the four, its right side at `right`.
fn under(ui: &Ui, right: f32, y: f32, n: usize, words: &str, does: &str) -> bool {
    let id = format!("make-{n}-act");
    let button = Button::new(&id, words, does);
    ui.set_cursor_screen_pos([right - button.natural(ui), y]);
    button.show(ui)
}

fn text_row(ui: &Ui, w: f32, ink: [f32; 4], words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &theme::paint(), x, y, size::ROW, w, ink, words);
    ui.set_cursor_screen_pos([x, y + size::ROW]);
}
