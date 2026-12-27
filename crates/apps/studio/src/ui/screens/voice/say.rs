//! The new line, over the voice's own: its words and what is going on, how
//! it is said, and its takes in a row of tiles.
//! docs/apps/studio/design/voice.md, "The new line", "The takes".

use std::collections::HashMap;

use dear_imgui_rs::Ui;

use super::lines::Lines;
use super::{Ears, Sound, draft, draft_mut, keep, no_say, say_it, secs, tell, wave};
use crate::app::announcer::Said;
use crate::app::new_line::{Asked, Take};
use crate::app::voice_batch::RowState;
use crate::app::voice_cast::pronouns;
use crate::app::voice_takes::{MAX_TAKES, STOPPED, engine_of};
use crate::app::voices::{Pane as Shows, envelope};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Change, Number, Slider, TagField, TagHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, label, line, scroll, text, touch};
use crate::ui::shell::Cx;
use crate::voice::{Engine, SPEED_RANGE, readable};

const WORDS_H: f32 = 72.0;
/// Under this what is going on goes under the words, not beside them.
const BESIDE: f32 = 620.0;
/// Under this how it is said goes under the buttons.
const ONE_ROW: f32 = 860.0;
const LIKE_W: f32 = 216.0;
const TAKES_W: f32 = 48.0;
const SPEED_W: f32 = 120.0;
const GAP: f32 = space::WORD;
const TILE_MIN: f32 = 208.0;
const TILE_H: f32 = 2.0 * space::EDGE + size::TOOL + 2.0 * space::ICON + size::WAVE_TRACK + space::ICON + size::BUTTON;
const LIKE: &str = "##voice-like-list";
/// Bars of a take's waveform, and how many takes are kept drawn.
const BARS: usize = 64;
const WAVES: usize = 64;
/// How many lines the Chat writes at once.
const WRITES: usize = 4;

#[derive(Default)]
pub(super) struct Say {
    /// The keyboard goes to the words in the next frame.
    focus: bool,
    /// What is looked for in the list of lines to sound like.
    typed: String,
    waves: HashMap<String, Vec<u8>>,
}

/// Words over a field.
fn over(ui: &Ui, words: &str, w: f32) {
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &theme::paint(), x, y, size::ROW, w, t::LABEL, words);
    // The field is the next item, so the cursor stays at the words' own left.
    ui.set_cursor_screen_pos([x, y + size::ROW]);
}

/// A line of text has no line of its own inside.
fn one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\n', '\r'], " ")
}

impl Say {
    /// The keyboard goes to the words.
    pub(super) fn type_in(&mut self) {
        self.focus = true;
    }

    /// Draws it `w` wide at the cursor, which is left under it.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, voice: &str, w: f32, ears: &mut Ears, lines: &mut Lines) {
        let ui = cx.ui;
        let [x, _] = ui.cursor_screen_pos();
        self.words(cx, voice, w);
        let why = no_say(cx.app, voice);
        self.how(cx, voice, w, why.as_deref());
        if let Some(why) = why {
            let y = ui.cursor_screen_pos()[1];
            let go = Button::new("voice-to-setup", "Set up", "Shows what the voice needs").width(72.0);
            feedback::message(ui, Level::Warning, &why, w - 72.0 - GAP);
            ui.set_cursor_screen_pos([x + w - 72.0, y]);
            if go.show(ui) {
                cx.app.voices.pane = Shows::Setup;
            }
            end_at(ui, [x, y + size::ROW + GAP]);
        }
        written(cx, voice, w);
        self.takes(cx, voice, w, ears, lines);
        kept(cx, voice, w);
    }

    fn words(&mut self, cx: &mut Cx<'_, '_>, voice: &str, w: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let beside = w >= BESIDE;
        let (left, right) = if beside { ((w * 0.6).floor() - GAP, (w * 0.4).floor()) } else { (w, w) };
        let of = pronouns(voice);
        let mut they = of.they.to_owned();
        they[..1].make_ascii_uppercase();
        let head = format!("{they} {}", of.says);
        let (mut words, mut scene) = draft(cx.app, voice).map(|d| (d.text.clone(), d.context.clone())).unwrap_or_default();

        over(ui, &head, left);
        let tip = Tip::new(&head, "The line, as it is to be said. A comma waits a little, a full stop longer").key(Bound::Panel("Say the line"));
        if std::mem::take(&mut self.focus) {
            ui.set_keyboard_focus_here();
        }
        if field::area(ui, "voice-words", tip, &mut words, [left, WORDS_H])
            && let Some(d) = draft_mut(cx.app, voice)
        {
            d.text = one_line(&words);
        }

        let at = if beside { [x + w - right, y] } else { [x, y + size::ROW + WORDS_H + GAP] };
        ui.set_cursor_screen_pos(at);
        over(ui, "What is happening, for the Chat to write from", right);
        let tip = Tip::new("What is happening", "Where they are and what just went on. The Chat writes lines that fit it; the voice does not read it");
        if field::area(ui, "voice-scene", tip, &mut scene, [right, WORDS_H])
            && let Some(d) = draft_mut(cx.app, voice)
        {
            d.context = scene;
        }
        end_at(ui, [x, at[1] + size::ROW + WORDS_H + GAP]);
    }

    /// Say it, and how.
    fn how(&mut self, cx: &mut Cx<'_, '_>, voice: &str, w: f32, why: Option<&str>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let (empty, busy, how) = match draft(cx.app, voice) {
            Some(d) => (d.text.trim().is_empty(), d.busy(), d.how.clone()),
            None => (true, false, Default::default()),
        };
        let off = why.or(busy.then_some("Its takes are being said")).or(empty.then_some("Type the line first"));
        let does = "Makes the takes. The same words again make new ones, and those before stay in the list";
        if Button::new("voice-say", "Say it", does).icon(Icon::Play).tone(Tone::Primary).key(Bound::Panel("Say the line")).off(off).show(ui) {
            say_it(cx.app, voice);
        }
        ui.same_line_with_spacing(0.0, GAP);
        self.write(cx, voice);

        let fixed = "Takes".len() as f32 * 7.0 + TAKES_W + "Speed".len() as f32 * 7.0 + SPEED_W + 3.0 * GAP;
        let mut at = if w >= ONE_ROW {
            let named = ui.calc_text_size("Sounds like")[0].ceil() + space::ICON + LIKE_W;
            [x + w - named - 2.0 * GAP - fixed, y]
        } else {
            [x, y + size::BUTTON + GAP]
        };
        let mut named = |words: &str, w: f32, draw: &mut dyn FnMut()| {
            let said = ui.calc_text_size(words)[0].ceil();
            text(ui, &theme::paint(), at[0], at[1], size::FIELD, said + 1.0, t::LABEL, words);
            ui.set_cursor_screen_pos([at[0] + said + space::ICON, at[1]]);
            draw();
            at[0] += said + space::ICON + w + 2.0 * GAP;
        };
        named("Sounds like", LIKE_W, &mut || self.like(cx, voice, how.like.as_deref(), busy));
        let mut takes = how.takes as f32;
        named("Takes", TAKES_W, &mut || {
            let tip = Tip::new("Takes", "How many ways it is said, to pick the best from");
            let field = Number::new("voice-takes", tip, TAKES_W).ends([1.0, MAX_TAKES as f32]).step(0.05, 0);
            if field.show(ui, &mut takes)
                && let Some(d) = draft_mut(cx.app, voice)
            {
                d.how.takes = (takes.round() as usize).clamp(1, MAX_TAKES);
            }
        });
        let mut speed = how.speed;
        named("Speed", SPEED_W, &mut || {
            let does = if how.like.is_some() { "How fast it is said" } else { "How fast it is said. Each take goes a little about it" };
            let slider = Slider {
                id: "voice-speed",
                tip: Tip::new("Speed", does),
                width: SPEED_W,
                ends: [SPEED_RANGE.0, SPEED_RANGE.1],
                decimals: 2,
                unit: "\u{d7}",
                usual: 1.0,
                off: None,
            };
            if slider.show(ui, &mut speed)
                && let Some(d) = draft_mut(cx.app, voice)
            {
                d.how.speed = speed;
            }
        });
        let under = if w >= ONE_ROW { y } else { y + size::BUTTON + GAP };
        end_at(ui, [x, under + size::BUTTON + GAP]);
    }

    /// Ask the Chat for lines.
    fn write(&self, cx: &mut Cx<'_, '_>, voice: &str) {
        let ui = cx.ui;
        let d = draft(cx.app, voice).map(|d| (d.id, d.context.trim().is_empty(), d.asked()));
        let off = match &d {
            None | Some((_, true, _)) => Some("Say what is happening first"),
            Some((_, _, Some(Asked::Sending))) => Some("The Chat is being asked"),
            _ => None,
        };
        let does = "Asks the Chat for a few lines that fit what is happening. They come up here to pick from";
        if Button::new("voice-write", "Write me some", does).icon(Icon::Chat).off(off).show(ui)
            && let Some((id, ..)) = d
        {
            let done = cx.app.new_line_write(id, WRITES, None);
            tell(cx.app, done);
        }
    }

    /// The real line whose way of saying it is copied.
    fn like(&mut self, cx: &mut Cx<'_, '_>, voice: &str, now: Option<&str>, busy: bool) {
        let ui = cx.ui;
        let their = pronouns(voice).their;
        let fish = engine_of(voice) == Engine::Fish;
        let off = if fish {
            Some("Fish Audio has one way of saying it")
        } else {
            busy.then_some("Its takes are being said")
        };
        let does = format!("One of {their} own lines, to say it the way {} said there. With none, each take follows another line", pronouns(voice).they);
        let path = now.unwrap_or("");
        let id = (!path.is_empty()).then(|| crate::app::tag_api::find_tag(cx.app.shown_tags(), &format!("snd!:{path}"))).flatten();
        let field = TagField {
            id: "voice-like",
            tip: Tip::new("Sounds like", &does),
            icon: Icon::Sound,
            path,
            class: "snd!",
            missing: !path.is_empty() && id.is_none(),
            takes: &["snd!"],
            width: LIKE_W,
            change: Change::None,
            off,
        };
        let mut hit = None;
        ui.group(|| hit = field.show(ui));
        let mut to = None;
        match hit {
            Some(TagHit::Pick) => {
                self.typed.clear();
                menu::open_below(ui, LIKE, false);
            }
            Some(TagHit::Open) => cx.actions.extend(id.map(Action::OpenTagBeside)),
            Some(TagHit::Clear) => to = Some(None),
            Some(TagHit::Drop(path)) => to = Some(Some(path)),
            None => {}
        }
        if let Some(_list) = menu::popup(ui, LIKE) {
            const W: f32 = 420.0;
            if ui.is_window_appearing() {
                ui.set_keyboard_focus_here();
            }
            field::search(ui, "voice-like-find", Tip::new("Find a line", "Shows only the lines with these words, or this name"), "Find a line", &mut self.typed, W);
            let find = self.typed.to_lowercase();
            let rows = cx.app.voice_real_lines(voice);
            let hits: Vec<_> = rows.iter().filter(|l| l.tag.to_lowercase().contains(&find) || l.words.as_ref().is_some_and(|w| w.to_lowercase().contains(&find))).collect();
            scroll(ui, "##voice-like-rows", [W, hits.len().clamp(1, 12) as f32 * size::MENU_ROW], || {
                if hits.is_empty() {
                    menu::group(ui, "No line of this voice on this level has them");
                }
                for l in hits {
                    let name = crate::voice::dataset::leaf(&l.tag);
                    let does = l.words.as_deref().unwrap_or("Its words are not written down yet");
                    if MenuRow::new(&format!("voice-like-{name}"), name).does(does).icon(Icon::Sound).check(now == Some(l.tag.as_str())).show(ui) {
                        to = Some(Some(l.tag.clone()));
                    }
                }
            });
            if to.is_some() {
                ui.close_current_popup();
            }
        }
        if let Some(to) = to
            && let Some(d) = draft_mut(cx.app, voice)
        {
            d.how.like = to;
        }
    }

    fn takes(&mut self, cx: &mut Cx<'_, '_>, voice: &str, w: f32, ears: &mut Ears, lines: &mut Lines) {
        let ui = cx.ui;
        let Some((id, takes, front)) = draft(cx.app, voice).map(|d| (d.id, d.takes.clone(), d.front().map(|t| t.n))) else { return };
        if takes.is_empty() {
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        let across = (((w + GAP) / (TILE_MIN + GAP)) as usize).clamp(1, 3).min(takes.len());
        let wide = ((w - GAP * (across - 1) as f32) / across as f32).floor();
        let mut act = None;
        for (i, take) in takes.iter().enumerate() {
            let at = [x + (wide + GAP) * (i % across) as f32, y + (TILE_H + GAP) * (i / across) as f32];
            let picked = front == Some(take.n) && lines.front(cx.app).is_none();
            let loud = take.said.as_ref().map(|s| self.loud(s));
            if let Some(what) = tile(ui, cx.app, id, take, loud.as_deref(), at, wide, picked, ears) {
                act = Some((take.n, what));
            }
        }
        let rows = takes.len().div_ceil(across) as f32;
        end_at(ui, [x, y + (TILE_H + GAP) * rows]);
        let Some((n, what)) = act else { return };
        if let Some(d) = cx.app.voices.new_lines.draft_mut(id) {
            d.picked = Some(n);
        }
        lines.leave(cx.app);
        match what {
            Pressed::Pick => {}
            Pressed::Play => ears.press(cx.app, voice, Sound::Take(id, n)),
            Pressed::Beside => ears.press(cx.app, voice, Sound::Beside(id, n)),
            Pressed::Keep => keep(cx, id, n),
            Pressed::Again => {
                let done = cx.app.new_line_retake(id, n);
                tell(cx.app, done);
            }
        }
    }

    /// The loudness of a take, read once.
    fn loud(&mut self, said: &Said) -> Vec<u8> {
        if self.waves.len() > WAVES {
            self.waves.clear();
        }
        self.waves.entry(said.key.clone()).or_insert_with(|| envelope(&said.pcm, BARS)).clone()
    }
}

/// What was pressed on a take.
enum Pressed {
    Pick,
    Play,
    Beside,
    Keep,
    Again,
}

#[allow(clippy::too_many_arguments)]
fn tile(ui: &Ui, app: &App, draft: u64, take: &Take, loud: Option<&[u8]>, at: [f32; 2], w: f32, picked: bool, ears: &Ears) -> Option<Pressed> {
    let [x, y] = at;
    let max = [x + w, y + TILE_H];
    let dl = theme::paint();
    fill(&dl, at, max, if picked { t::SELECTED_CARD } else { t::LIST });
    line(&dl, at, max, if picked { t::ACCENT } else { t::LINE });
    let n = take.n;
    let mut hit = None;
    let name = format!("Take {n}");
    let (left, right) = (x + space::EDGE, max[0] - space::EDGE);
    let mut top = y + space::EDGE;
    let play = Sound::Take(draft, n);
    let said = take.said.as_ref().filter(|_| take.state == RowState::Done);

    // The head: play, which one it is, how long.
    ui.set_cursor_screen_pos([left, top]);
    let on = ears.on(&play);
    let (icon, words) = if on { (Icon::Stop, "Stop") } else { (Icon::Play, "Play") };
    let off = said.is_none().then_some("It has not been said yet");
    if Tool::new(&format!("voice-take-{n}-play"), icon, words, "Plays this take").key(Bound::Panel("Play what is picked, or stop")).off(off).show(ui) {
        hit = Some(Pressed::Play);
    }
    let head = [left + size::TOOL + space::ICON, top];
    ui.set_cursor_screen_pos(head);
    let tip = Tip::new(&name, "Picks this take. The left and right arrows go from one to the next").key(Bound::Own("Left, Right"));
    let head_w = right - head[0];
    let pick = touch(ui, &label(&name, &format!("voice-take-{n}")), [head_w, size::TOOL], &tip);
    if pick.clicked {
        hit = Some(Pressed::Pick);
    }
    text(ui, &dl, head[0], head[1], size::TOOL, head_w, t::TEXT, &name);
    if let Some(s) = said {
        let long = secs(s.levels.duration_ms);
        let lw = ui.calc_text_size(&long)[0].ceil();
        text(ui, &dl, right - lw, head[1], size::TOOL, lw + 1.0, t::DIM, &long);
    }
    pick.ring(ui, &dl, false);
    top += size::TOOL + space::ICON;

    // The middle: what it sounds like, or how far it is.
    let well = [[left, top], [right, top + size::WAVE_TRACK]];
    match (&take.state, said, loud) {
        (_, Some(s), Some(loud)) => {
            wave(&dl, well[0], well[1], loud, ears.along(app, &play, s.levels.duration_ms));
        }
        (RowState::Running, ..) => {
            text(ui, &dl, left, top, size::ROW, right - left, t::TEXT, "Being said");
            ui.set_cursor_screen_pos([left, top + size::ROW + space::ICON]);
            feedback::progress(ui, right - left, None);
        }
        (RowState::Failed(why), ..) => {
            ui.set_cursor_screen_pos([left, top]);
            let words = if why == STOPPED { "Stopped".to_owned() } else { readable(why) };
            feedback::message(ui, if why == STOPPED { Level::Info } else { Level::Warning }, &words, right - left);
            // All of it, where a tile has room for its start only.
            ui.set_cursor_screen_pos([left, top]);
            touch(ui, &format!("##voice-take-{n}-why"), [right - left, size::ROW], &Tip::new("Why it was not said", &words));
        }
        _ => {
            text(ui, &dl, left, top, size::ROW, right - left, t::DIM, "Waits its turn");
        }
    }
    top += size::WAVE_TRACK + 2.0 * space::ICON;

    // The foot: what can be done with it.
    ui.set_cursor_screen_pos([left, top]);
    let wait = matches!(take.state, RowState::Queued | RowState::Running).then_some("It is being said");
    let does = "Puts it in the package as a sound, with its words and its lip movement";
    if Button::new(&format!("voice-take-{n}-keep"), "Keep", does).icon(Icon::Done).key(Bound::Panel("Keep the take, or open the line")).off(off).show(ui) {
        hit = Some(Pressed::Keep);
    }
    ui.same_line_with_spacing(0.0, space::ICON);
    let does = "Says the same words another way. This one stays in the list";
    if Button::new(&format!("voice-take-{n}-again"), "Again", does).icon(Icon::Refresh).key(Bound::Panel("Say the take again")).off(wait).show(ui) {
        hit = Some(Pressed::Again);
    }
    ui.set_cursor_screen_pos([right - size::TOOL, top - 2.0]);
    let does = "Plays one of the voice's real lines, then this take";
    let beside = Sound::Beside(draft, n);
    if Tool::new(&format!("voice-take-{n}-beside"), Icon::Headset, "Hear it beside a real line", does).key(Bound::Panel("Hear it beside a real line")).on(ears.on(&beside)).off(off).show(ui) {
        hit = Some(Pressed::Beside);
    }
    hit
}

/// What the Chat wrote, to pick from.
fn written(cx: &mut Cx<'_, '_>, voice: &str, w: f32) {
    let ui = cx.ui;
    let Some((id, asked, text, variants)) = draft(cx.app, voice).map(|d| (d.id, d.asked(), d.text.clone(), d.variants.clone())) else { return };
    let [x, _] = ui.cursor_screen_pos();
    match asked {
        Some(Asked::Failed(why)) => feedback::message(ui, Level::Warning, &readable(&why), w),
        Some(_) if variants.is_empty() => feedback::message(ui, Level::Info, "The Chat is writing. Its lines come up here", w),
        _ if variants.is_empty() => return,
        _ => {}
    }
    for (i, v) in variants.iter().enumerate() {
        let [_, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, y]);
        let on = *v == text;
        let at = touch(ui, &label(v, &format!("voice-written-{i}")), [w, size::ROW], &Tip::new(v, "Takes it as the line"));
        let dl = theme::paint();
        fill(&dl, at.min, at.max, if on { t::SELECTED_IDLE } else { at.ease(theme::FLAT_BUTTON, t::BAND, t::BUTTON_PRESS) });
        crate::ui::kit::touch::text(ui, &dl, at.min[0] + space::FIELD, y, size::ROW, w - 2.0 * space::FIELD, t::TEXT, v);
        at.ring(ui, &dl, false);
        if at.clicked {
            let done = cx.app.new_line_pick(id, i + 1);
            tell(cx.app, done);
        }
        end_at(ui, [x, y + size::ROW]);
    }
    let y = ui.cursor_screen_pos()[1];
    end_at(ui, [x, y + GAP]);
}

/// Where its takes were kept.
fn kept(cx: &mut Cx<'_, '_>, voice: &str, w: f32) {
    let ui = cx.ui;
    let Some(kept) = draft(cx.app, voice).map(|d| d.kept.clone()) else { return };
    let [x, _] = ui.cursor_screen_pos();
    for (i, k) in kept.iter().enumerate() {
        let y = ui.cursor_screen_pos()[1];
        let words = format!("Take {} is in {} as {}", k.take, k.package, crate::voice::dataset::leaf(&k.tag));
        let id = format!("voice-kept-{i}");
        let show = Button::new(&id, host_shell::words::show_in_manager(), "Shows its file in the Finder").tone(Tone::Link);
        let show_w = show.natural(ui);
        feedback::message(ui, Level::Done, &words, w - show_w - GAP);
        ui.set_cursor_screen_pos([x + w - show_w, y]);
        if show.width(show_w).show(ui) {
            cx.actions.push(Action::RevealPath(k.file.clone()));
        }
        end_at(ui, [x, y + size::ROW]);
    }
}
