//! The new line, over the voice's own: its words and what is going on, how
//! it is said, and its takes in a row of tiles.
//! docs/apps/studio/design/voice.md, "The new line", "The takes".

use std::collections::HashMap;

use dear_imgui_rs::Ui;

use super::lines::Lines;
use super::{Ears, Sound, draft, draft_mut, keep, no_say, say_it, secs, tell, wave};
use crate::app::announcer::Said;
use crate::app::new_line::Take;
use crate::app::voice_batch::RowState;
use crate::app::voice_cast::pronouns;
use crate::app::voice_takes::{MAX_TAKES, STOPPED, engine_of};
use crate::app::voices::{Pane as Shows, envelope};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Change, Number, Slider, TagField, TagHit};
use crate::ui::kit::form::layout::{field_column, field_row};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::row::Row;
use crate::ui::kit::touch::{line, scroll, touch};
use crate::ui::kit::words;
use crate::ui::shell::Cx;
use crate::voice::{Engine, SPEED_RANGE, readable};

const WORDS_H: f32 = size::VALUE_ROW_NUMBER;
/// Under this what is going on goes under the words, not beside them.
const BESIDE: f32 = size::DIALOG_CREATION;
const LIKE_W: f32 = size::FORM_LABEL_W;
const TAKES_W: f32 = size::VALUE_ROW_INLINE;
const SPEED_W: f32 = size::FORM_INLINE_MIN;
const GAP: f32 = space::WORD;
const TILE_MIN: f32 = size::FORM_LABEL_W;
const TILE_H: f32 = size::SCREEN_THUMB[1];
const LIKE: &str = "##voice-like-list";
/// Bars of a take's waveform, and how many takes are kept drawn.
const BARS: usize = 64;
const WAVES: usize = 64;
/// How many lines the assistant writes at once.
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
fn over(ui: &Ui, label: &str, w: f32) {
    words::coloured(ui, t::LABEL, words::fit(ui, label, w));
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
        layout::column_wide(ui, w, |column| {
            column.gap(GAP);
            column.put(|w| self.words(cx, voice, w));
            let why = no_say(cx.app, voice);
            column.put(|_| self.how(cx, voice, why.as_deref()));
            if let Some(why) = why {
                column.band(size::ROW, |area| {
                    let go = Button::new("voice-to-setup", "Set up", "Shows what the voice needs");
                    let mut row = Dock::new(ui, area);
                    row.gap(GAP);
                    row.right(Len::Is(go.natural(ui)), |_| {
                        if go.show(ui) {
                            cx.app.voices.pane = Shows::Setup;
                        }
                    });
                    row.fill(|line| feedback::message(ui, Level::Warning, &why, line.width()));
                });
            }
            column.put(|w| written(cx, voice, w));
            column.put(|w| self.takes(cx, voice, w, ears, lines));
            column.put(|w| kept(cx, voice, w));
        });
    }

    fn words(&mut self, cx: &mut Cx<'_, '_>, voice: &str, w: f32) {
        let ui = cx.ui;
        let of = pronouns(voice);
        let mut they = of.they.to_owned();
        they[..1].make_ascii_uppercase();
        let head = format!("{they} {}", of.says);
        let (mut words, mut scene) = draft(cx.app, voice).map(|d| (d.text.clone(), d.context.clone())).unwrap_or_default();

        let mut field = |n: usize, width| {
            layout::column_wide(ui, width, |column| {
                column.gap(space::ICON);
                if n == 0 {
                    column.put(|w| over(ui, &head, w));
                    let tip = Tip::new(&head, "The line, as it is to be said. A comma waits a little, a full stop longer").key(Bound::Panel("Say the line"));
                    column.put(|w| {
                        if std::mem::take(&mut self.focus) {
                            ui.set_keyboard_focus_here();
                        }
                        if field::area(ui, "voice-words", tip, &mut words, [w, WORDS_H])
                            && let Some(d) = draft_mut(cx.app, voice)
                        {
                            d.text = one_line(&words);
                        }
                    });
                } else {
                    column.put(|w| over(ui, "What is happening, for the assistant to write from", w));
                    let tip = Tip::new("What is happening", "Where they are and what just went on. The assistant writes lines that fit it; the voice does not read it");
                    if column.put(|w| field::area(ui, "voice-scene", tip, &mut scene, [w, WORDS_H]))
                        && let Some(d) = draft_mut(cx.app, voice)
                    {
                        d.context = scene.clone();
                    }
                }
            });
        };
        if w >= BESIDE {
            let side = Len::Part { share: 0.4, least: size::COMBO_MIN, most: w };
            layout::across(ui, [w, size::ROW + space::ICON + WORDS_H], &[Len::REST, side], GAP, |n, cell| field(n, cell.width()));
        } else {
            layout::column_wide(ui, w, |column| {
                column.gap(GAP);
                column.put(|w| field(0, w));
                column.put(|w| field(1, w));
            });
        }
    }

    /// Say it, and how.
    fn how(&mut self, cx: &mut Cx<'_, '_>, voice: &str, why: Option<&str>) {
        let ui = cx.ui;
        let (empty, busy, how) = match draft(cx.app, voice) {
            Some(d) => (d.text.trim().is_empty(), d.busy(), d.how.clone()),
            None => (true, false, Default::default()),
        };
        let off = why.or(busy.then_some("Its takes are being said")).or(empty.then_some("Type the line first"));
        let does = "Makes the takes. The same words again make new ones, and those before stay in the list";
        bar::action_group_spaced(ui, space::word(), |row| {
            if row.show(Button::new("voice-say", "Say it", does).icon(Icon::Play).tone(Tone::Primary).key(Bound::Panel("Say the line")).off(off)) {
                say_it(cx.app, voice);
            }
            self.write(cx, voice, row);

            let like_col = field_column(ui, &[("Sounds like", "")]);
            row.item(like_col + LIKE_W, |ui| {
                field_row(ui, "Sounds like", "", like_col, |w| {
                    self.like(cx, voice, how.like.as_deref(), busy, w.min(LIKE_W));
                });
            });
            let takes_col = field_column(ui, &[("Takes", "")]);
            let mut takes = how.takes as f32;
            row.item(takes_col + size::FORM_INLINE_MIN.max(TAKES_W), |ui| {
                field_row(ui, "Takes", "", takes_col, |w| {
                    let tip = Tip::new("Takes", "How many ways it is said, to pick the best from");
                    let field = Number::new("voice-takes", tip, w.min(TAKES_W)).ends([1.0, MAX_TAKES as f32]).step(0.05, 0);
                    if field.show(ui, &mut takes)
                        && let Some(d) = draft_mut(cx.app, voice)
                    {
                        d.how.takes = (takes.round() as usize).clamp(1, MAX_TAKES);
                    }
                });
            });
            let speed_col = field_column(ui, &[("Speed", "")]);
            let mut speed = how.speed;
            row.item(speed_col + size::FORM_INLINE_MIN.max(SPEED_W), |ui| {
                field_row(ui, "Speed", "", speed_col, |w| {
                    let does = if how.like.is_some() { "How fast it is said" } else { "How fast it is said. Each take goes a little about it" };
                    let slider = Slider {
                        id: "voice-speed",
                        tip: Tip::new("Speed", does),
                        width: w.min(SPEED_W),
                        ends: [SPEED_RANGE.0, SPEED_RANGE.1],
                        decimals: 2,
                        unit: "×",
                        usual: 1.0,
                        off: None,
                    };
                    if slider.show(ui, &mut speed)
                        && let Some(d) = draft_mut(cx.app, voice)
                    {
                        d.how.speed = speed;
                    }
                });
            });
        });
    }

    /// Ask the assistant for lines.
    fn write(&self, cx: &mut Cx<'_, '_>, voice: &str, row: &mut bar::ActionGroup<'_>) {
        let d = draft(cx.app, voice).map(|d| (d.id, d.context.trim().is_empty()));
        let off = match &d {
            None | Some((_, true)) => Some("Say what is happening first"),
            _ => None,
        };
        let does = "Asks the assistant for a few lines that fit what is happening. They come up here to pick from";
        if row.show(Button::new("voice-write", "Write me some", does).icon(Icon::Chat).off(off))
            && let Some((id, ..)) = d
        {
            let done = cx.app.new_line_write(id, WRITES, None);
            tell(cx.app, done);
        }
    }

    /// The real line whose way of saying it is copied.
    fn like(&mut self, cx: &mut Cx<'_, '_>, voice: &str, now: Option<&str>, busy: bool, width: f32) {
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
            width,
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
            const W: f32 = size::FORM_W;
            if ui.is_window_appearing() {
                ui.set_keyboard_focus_here();
            }
            field::search(ui, "voice-like-find", Tip::new("Find a line", "Shows only the lines with these words, or this name"), "Find a line", &mut self.typed, W);
            let find = self.typed.to_lowercase();
            let rows = cx.app.voice_real_lines(voice);
            let hits: Vec<_> = rows.iter().filter(|l| l.tag.to_lowercase().contains(&find) || l.words.as_ref().is_some_and(|w| w.to_lowercase().contains(&find))).collect();
            scroll(ui, "##voice-like-rows", [W, hits.len().clamp(1, 12) as f32 * size::dialog_row()], || {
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
        let mut act = None;
        layout::tiles(ui, w, [TILE_MIN, TILE_H], GAP, takes.len(), |i, card| {
            let take = &takes[i];
            let picked = front == Some(take.n) && lines.front(cx.app).is_none();
            let loud = take.said.as_ref().map(|s| self.loud(s));
            if let Some(what) = tile(ui, cx.app, id, take, loud.as_deref(), card, picked, ears) {
                act = Some((take.n, what));
            }
        });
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
fn tile(ui: &Ui, app: &App, draft: u64, take: &Take, loud: Option<&[u8]>, card: Area, picked: bool, ears: &Ears) -> Option<Pressed> {
    let (a, b) = card.paint(if picked { t::SELECTED_CARD } else { t::LIST }).corners();
    line(&theme::paint(), a, b, if picked { t::ACCENT } else { t::LINE });
    let content = card.pad(Pad::all(space::EDGE));
    let n = take.n;
    let mut hit = None;
    let name = format!("Take {n}");
    let play = Sound::Take(draft, n);
    let said = take.said.as_ref().filter(|_| take.state == RowState::Done);
    let length = said.map(|s| secs(s.levels.duration_ms)).unwrap_or_default();
    let off = said.is_none().then_some("It has not been said yet");
    let wait = matches!(take.state, RowState::Queued | RowState::Running).then_some("It is being said");
    let mut tile = Dock::new(ui, content);
    tile.gap(space::ICON);
    tile.top(size::TOOL, |head| {
        let on = ears.on(&play);
        let (icon, words) = if on { (Icon::Stop, "Stop") } else { (Icon::Play, "Play") };
        layout::across(ui, head.size(), &[Len::Is(size::TOOL), Len::REST], space::ICON, |i, cell| {
            if i == 0 {
                if Tool::new(&format!("voice-take-{n}-play"), icon, words, "Plays this take")
                    .key(Bound::Panel("Play what is picked, or stop")).off(off).show(ui)
                {
                    hit = Some(Pressed::Play);
                }
            } else {
                cell.stick(Stick::Left, [cell.width(), size::ROW]).draw(ui, |row| {
                    let tip = "Picks this take. The left and right arrows go from one to the next";
                    if Row::new(&format!("voice-take-{n}"), &name).note(&length).does(tip).show_width(ui, row.width()).clicked {
                        hit = Some(Pressed::Pick);
                    }
                });
            }
        });
    });
    let actions = tile.cut(layout::Edge::Bottom, Len::Is(size::TOOL));
    tile.fill(|waveform| match (&take.state, said, loud) {
        (_, Some(s), Some(loud)) => {
            let (a, b) = waveform.corners();
            wave(&theme::paint(), a, b, loud, ears.along(app, &play, s.levels.duration_ms));
        }
        (RowState::Running, ..) => layout::column_wide(ui, waveform.width(), |column| {
            column.put(|_| words::body(ui, "Being said"));
            column.put(|w| feedback::progress(ui, w, None));
        }),
        (RowState::Failed(why), ..) => {
            let words = if why == STOPPED { "Stopped".to_owned() } else { readable(why) };
            let tip = Tip::new("Why it was not said", &words);
            waveform.stick(Stick::TopLeft, [waveform.width(), size::ROW]).draw(ui, |row| {
                feedback::message(ui, if why == STOPPED { Level::Info } else { Level::Warning }, &words, row.width());
            });
            waveform.stick(Stick::TopLeft, [waveform.width(), size::ROW]).draw(ui, |row| {
                touch(ui, &format!("##voice-take-{n}-why"), row.size(), &tip);
            });
        }
        _ => words::muted(ui, "Waits its turn"),
    });
    actions.draw(ui, |actions| {
        let widths = [Len::REST, Len::REST, Len::Is(size::TOOL)];
        layout::across(ui, actions.size(), &widths, space::ICON, |i, cell| {
            let action = match i {
                0 => Button::new(&format!("voice-take-{n}-keep"), "Keep", "Puts it in the package as a sound, with its words and its lip movement")
                    .icon(Icon::Done).key(Bound::Panel("Keep the take, open the line, or tick it")).off(off)
                    .width(cell.width()).show(ui).then_some(Pressed::Keep),
                1 => Button::new(&format!("voice-take-{n}-again"), "Again", "Says the same words another way. This one stays in the list")
                    .icon(Icon::Refresh).key(Bound::Panel("Say the take again")).off(wait)
                    .width(cell.width()).show(ui).then_some(Pressed::Again),
                _ => Tool::new(&format!("voice-take-{n}-beside"), Icon::Headset, "Hear it beside a real line", "Plays one of the voice's real lines, then this take")
                    .key(Bound::Panel("Hear it beside a real line")).on(ears.on(&Sound::Beside(draft, n))).off(off)
                    .show(ui).then_some(Pressed::Beside),
            };
            hit = action.or(hit.take());
        });
    });
    hit
}

/// What the assistant wrote, to pick from.
fn written(cx: &mut Cx<'_, '_>, voice: &str, w: f32) {
    let ui = cx.ui;
    let Some((id, asked, text, variants)) = draft(cx.app, voice).map(|d| (d.id, d.asked, d.text.clone(), d.variants.clone())) else { return };
    if variants.is_empty() {
        if asked {
            feedback::message(ui, Level::Info, "The assistant is writing. Its lines come up here", w);
        }
        return;
    }
    layout::column_wide(ui, w, |column| {
        for (i, v) in variants.iter().enumerate() {
            if column.put(|w| Row::new(&format!("voice-written-{i}"), v).selected(*v == text, cx.focused)
                .does("Takes it as the line").show_width(ui, w).clicked)
            {
                let done = cx.app.new_line_pick(id, i + 1);
                tell(cx.app, done);
            }
        }
    });
}

/// Where its takes were kept.
fn kept(cx: &mut Cx<'_, '_>, voice: &str, w: f32) {
    let ui = cx.ui;
    let Some(kept) = draft(cx.app, voice).map(|d| d.kept.clone()) else { return };
    layout::column_wide(ui, w, |column| {
        for (i, k) in kept.iter().enumerate() {
            column.band(size::ROW, |area| {
                let words = format!("Take {} is in {} as {}", k.take, k.package, crate::voice::dataset::leaf(&k.tag));
                let id = format!("voice-kept-{i}");
                let show = Button::new(&id, host_shell::words::show_in_manager(), "Shows its file in the Finder").tone(Tone::Link);
                let mut row = Dock::new(ui, area);
                row.gap(GAP);
                row.right(Len::Is(show.natural(ui)), |_| {
                    if show.show(ui) {
                        cx.actions.push(Action::RevealPath(k.file.clone()));
                    }
                });
                row.fill(|line| feedback::message(ui, Level::Done, &words, line.width()));
            });
        }
    });
}
