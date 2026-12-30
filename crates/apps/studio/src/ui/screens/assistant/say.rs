//! The foot of the pane: what waits to be sent, the labels of what goes
//! along, the box, and Send or Stop (docs/apps/studio/assistant.md, "What
//! goes along").

use std::path::PathBuf;

use dear_imgui_rs::{Key, MouseButton};

use crate::app::assistants::WorksIn;
use crate::assistant::Talk;
use crate::assistant::broke::Broke;
use crate::assistant::conversation::Choice;
use crate::assistant::labels::Label as Seen;
use crate::assistant::steps;
use crate::assistant::wire::Wants;
use crate::ui::kit::button::{Tool, ToolHit};
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::talk::states;
use crate::ui::kit::talk::{self, Go, Label, Say};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::usage;
use crate::ui::shell::Cx;

use super::Assistant;

const HINT: &str = "Ask, or say what to change";
/// While it works, what is typed waits for the answer. While it tries to
/// reach the program again, it goes with what waits already.
const MORE: &str = "Add something while it works";
const TRIES_AGAIN: &str = "Add something while it tries";
/// What is typed answers the question over the box.
const ANSWERS: &str = "Or say it in your own words";
const LIVE: &str = "This draft only";
/// Round the box and the line of usage under it, with the point the pane's
/// own edge has where it is drawn, and the room round the labels and the row
/// inside it.
const ROUND: Pad = Pad { left: 9.0, top: 8.0, right: 9.0, bottom: 0.0 };
const EDGE: f32 = 1.0;
const LABELS: Pad = Pad { left: 6.0, top: 6.0, right: 6.0, bottom: 0.0 };
const ROW: Pad = Pad { left: 4.0, top: 4.0, right: 4.0, bottom: 4.0 };
const ROW_GAP: f32 = 2.0;
/// Under each message that waits.
const WAITS_APART: f32 = 4.0;
/// Beside the seconds, as beside the words of a choice.
const SECS_PAD: f32 = 6.0;
const NO_DIALOGS: &str = "File pickers open in the window only";

#[derive(Default)]
pub(super) struct Foot {
    /// Frames left in which the box is still to take the keyboard. It is
    /// asked for again until it has it: a menu that closes gives the keyboard
    /// back to where it was, after the box asked.
    takes: u8,
    /// The caret goes to the end when it next has it.
    end: bool,
    /// How tall all of it but the box was at the last frame.
    rest: f32,
}

/// How long it goes on asking for the keyboard, in frames.
const TRIES: u8 = 8;

impl Foot {
    pub(super) fn take(&mut self) {
        (self.takes, self.end) = (TRIES, true);
    }

    /// Whether to ask for the keyboard this frame: every other one, as what
    /// was asked for comes a frame later.
    fn asks(&self) -> bool {
        self.takes > 0 && self.takes.is_multiple_of(2)
    }

    /// After the box: whether it has the keyboard, or the person went
    /// elsewhere meanwhile.
    fn took(&mut self, has: bool, elsewhere: bool) {
        self.takes = if has || elsewhere { 0 } else { self.takes.saturating_sub(1) };
        if self.takes > 0 {
            crate::perf::keep_drawing("assistant");
        }
    }

    fn say(width: f32, take: bool, hint: &'static str) -> Say<'static> {
        let tip = Tip::new("Your message", "Goes to the assistant, with what the labels above it say").key(Bound::Panel("Send what is written"));
        Say { id: "assistant-say", tip, hint, width, take }
    }

    /// How tall it is within the pane's area.
    pub(super) fn height(&self, cx: &Cx<'_, '_>, room: Area) -> f32 {
        let alone = ROUND.top + ROUND.bottom + 2.0 * EDGE + LABELS.top + size::BUTTON + ROW.top + size::QUIET_CHOICE + ROW.bottom + usage::TALL;
        let rest = if self.rest > 0.0 { self.rest } else { alone };
        let width = room.pad(ROUND).pad(Pad::all(EDGE)).width();
        rest + Self::say(width, false, HINT).height(cx.ui, &cx.app.assistant.draft.text)
    }
}

/// What the empty box says in a conversation that stands as `talk` does.
fn hint(talk: Option<&Talk>) -> &'static str {
    let Some(talk) = talk else { return HINT };
    if talk.asks.iter().any(|open| matches!(open.ask.wants, Wants::Answers(_))) {
        ANSWERS
    } else if talk.working() {
        MORE
    } else if matches!(talk.broke, Some(Broke::Lost { again: Some(_), .. })) {
        TRIES_AGAIN
    } else {
        HINT
    }
}

/// What a label over the box stands for.
enum Goes {
    Seen(Seen),
    Pointed(String),
    Picture(PathBuf),
    File(PathBuf),
}

impl Goes {
    fn in_menu(&self) -> bool {
        matches!(self, Self::Seen(label) if matches!(label.kind, "Package" | "Camera" | "Tab"))
    }

    fn icon(&self) -> Icon {
        match self {
            Goes::Seen(l) => match l.kind {
                "Package" => Icon::Package,
                "Map" => Icon::Level,
                "Tag" => Icon::Label,
                "Selection" => Icon::Select,
                "Camera" => Icon::Camera,
                _ => Icon::Open,
            },
            Goes::Pointed(_) => Icon::Target,
            Goes::Picture(_) => Icon::Picture,
            Goes::File(_) => Icon::Text,
        }
    }

    /// The words on it, and all it says to the program.
    fn words(&self) -> (String, String) {
        let name = |p: &PathBuf| (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), p.display().to_string());
        match self {
            Goes::Seen(l) => (l.short.clone(), l.long.clone()),
            Goes::Pointed(line) => (line.rsplit(['\\', '/', ':']).next().unwrap_or(line).trim().to_owned(), line.clone()),
            Goes::Picture(p) | Goes::File(p) => name(p),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Goes::Seen(l) => l.kind,
            Goes::Pointed(_) => "Dropped here",
            Goes::Picture(_) => "Picture",
            Goes::File(_) => "File",
        }
    }
}

/// What a drop here does.
fn dropped(what: &Cargo, name: &str) -> Option<Result<String, String>> {
    line(what, name).map(|_| Ok("Goes along with your message".to_owned()))
}

/// The line of a thing dropped on the pane.
fn line(what: &Cargo, name: &str) -> Option<String> {
    match what {
        Cargo::Tag { path, class } => Some(format!("Tag ({class}): {path}")),
        Cargo::Thing(at) => Some(format!("Thing in the level ({at}): {name}")),
        Cargo::Structure(key) => Some(format!("Structure ({key}): {name}")),
        Cargo::Colour(_) | Cargo::Gradient(_) | Cargo::Value { .. } | Cargo::Entry { .. } | Cargo::Link(_) => None,
    }
}

/// Who answers in conversation `id`, or in a new one, and with which model.
fn who(cx: &Cx<'_, '_>, id: Option<&str>) -> (Choice, Option<String>) {
    if let Some(c) = id.and_then(|id| cx.app.assistant.get(id)) {
        return (c.choice, c.model.clone());
    }
    let settings = cx.app.assistant.settings();
    (settings.choice, settings.models.get(settings.choice.id()).cloned())
}

impl Assistant {
    /// Composer under the conversation, with the pane as the drop target.
    pub(super) fn foot(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, area: Area, pane: Area) {
        let ui = cx.ui;
        area.paint(t::WINDOW);
        area.scroll(ui, "##assistant-composer", |column| {
            let mut field_height = 0.0;
            column.put(|width| {
                ui.group(|| {
                    layout::column_wide(ui, width, |body| {
                        body.inset(ROUND, |body| {
                            field_height = self.composer(cx, id, body);
                        });
                    });
                });
            });
            let rest = (ui.item_rect_size()[1] - field_height).max(0.0);
            if (self.say.rest - rest).abs() > 0.5 {
                crate::perf::keep_drawing("assistant");
            }
            self.say.rest = rest;
        });
        let (from, to) = pane.corners();
        if let Some(c) = drag::land(ui, from, to, |c| dropped(&c.what, &c.name))
            && let Some(line) = line(&c.what, &c.name)
        {
            cx.app.assistant_point_at(line);
            self.say.take();
        }
    }

    fn composer(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, body: &mut Column<'_>) -> f32 {
        let ui = cx.ui;
        if !self.wrong.is_empty() {
            body.put(|width| feedback::explain(ui, Level::Error, &self.wrong, width));
            body.space(space::EDGE);
        }
        self.waiting(cx, id, body);
        let works = id.is_some_and(|id| cx.app.assistant.working(id));
        let hint = hint(id.and_then(|id| cx.app.assistant.talk(id)));
        let (send, sent, height) = body.put(|width| talk::composer(ui, width, works, |width| layout::column_wide(ui, width, |inside| {
            inside.inset(LABELS, |labels| labels.put(|width| self.along(cx, width)));
            let (sent, height) = inside.put(|width| {
                let say = Foot::say(width, self.say.asks(), hint);
                let height = say.height(ui, &cx.app.assistant.draft.text);
                let was = cx.app.assistant.draft.text.len();
                let hit = say.show(ui, &mut cx.app.assistant.draft.text, &mut self.say.end);
                let clicked = ui.is_mouse_clicked(MouseButton::Left) || ui.is_mouse_clicked(MouseButton::Right);
                self.say.took(hit.typing, clicked || ui.is_key_pressed(Key::Escape));
                if cx.app.assistant.draft.text.len() != was {
                    self.wrong.clear();
                    // Its program starts at the first letter, and is there by
                    // the time the message is written.
                    if was == 0 && !cx.app.no_window && let Some(id) = id
                        && cx.app.assistant.get(id).is_some_and(|c| !c.spark)
                    {
                        cx.app.assistant_warm(id);
                    }
                }
                (hit.sent, height)
            });
            (inside.inset(ROW, |row| row.put(|width| self.acts(cx, id, width))), sent, height)
        })));
        let (choice, _) = who(cx, id);
        let cost = id.and_then(|id| cx.app.assistant.get(id)).and_then(|c| c.whole_cost().words());
        let cost = cost.map(|cost| format!("This chat: {cost}")).unwrap_or_default();
        if let Some(to) = body.put(|width| usage::under_box(cx, choice, &cost, works, width)) {
            self.choose(cx, id, to);
        }
        if send || (sent && !cx.app.assistant.draft.is_empty()) {
            let answered = id.and_then(|id| cx.app.assistant_answer_in_words(id));
            self.wrong = answered.unwrap_or_else(|| cx.app.assistant_send_draft()).err().unwrap_or_default();
            self.said.to_end();
            self.say.take();
        }
        height
    }

    /// The messages sent while it works, each to be taken back.
    fn waiting(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, body: &mut Column<'_>) {
        let ui = cx.ui;
        let Some(id) = id else { return };
        let queue: Vec<String> = cx.app.assistant.talk(id).map(|t| t.queue.iter().map(|m| m.text.lines().next().unwrap_or("A picture").to_owned()).collect()).unwrap_or_default();
        let mut back = None;
        for (n, words) in queue.iter().enumerate() {
            let key = format!("assistant-waits-{n}");
            let does = "Goes when what is under way is done. Press it to change it";
            let note = if n == 0 { "Next" } else { "Then" };
            if body.put(|width| states::waits(ui, &key, words, note, does, width)) {
                back = Some(n);
            }
            body.space(WAITS_APART);
        }
        if let Some(n) = back {
            if cx.app.assistant.draft.is_empty() {
                cx.app.assistant_unsend(id, n);
                self.say.take();
            } else {
                self.wrong = "Send or empty what is in the box first".to_owned();
            }
        }
    }

    /// What goes along, the immediate context beside the attachment tool.
    fn along(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let a = &cx.app.assistant;
        let mut all: Vec<Goes> = a.draft.pictures.iter().cloned().map(Goes::Picture).collect();
        all.extend(a.labels_left(cx.app.assistant_labels()).into_iter().map(Goes::Seen));
        all.extend(a.draft.about.iter().cloned().map(Goes::Pointed));
        all.extend(a.draft.files.iter().cloned().map(Goes::File));
        let words: Vec<(String, String)> = all.iter().map(Goes::words).collect();
        let ids: Vec<String> = (0..all.len()).map(|n| format!("assistant-label-{n}")).collect();
        let mut inline = Vec::new();
        let mut labels = Vec::new();
        let mut more = Vec::new();
        for (n, goes) in all.iter().enumerate() {
            let (short, long) = &words[n];
            let label = Label {
                id: &ids[n],
                icon: goes.icon(),
                words: short,
                tip: Tip::new(goes.kind(), long).note("Press to leave it out"),
                picture: match goes {
                    Goes::Picture(path) => Some(self.pictures.on(cx.studio, cx.gpu, path)),
                    _ => None,
                },
            };
            if goes.in_menu() {
                more.push((n, label));
            } else {
                inline.push(n);
                labels.push(label);
            }
        }
        let mut remove = None;
        layout::column_wide(ui, width, |column| {
            column.beside(&[Len::REST, Len::Is(size::BUTTON)], space::ICON, |side, column| {
                if side == 0 {
                    remove = column.put(|wide| talk::labels(ui, &labels, wide)).map(|n| inline[n]);
                } else if let Some(n) = column.put(|_| self.attach(cx, &more)) {
                    remove = Some(n);
                }
            });
        });
        if let Some(n) = remove {
            match all.swap_remove(n) {
                Goes::Seen(label) => cx.app.assistant.leave_out(label),
                Goes::Pointed(line) => cx.app.assistant.draft.about.retain(|l| *l != line),
                Goes::Picture(p) => cx.app.assistant.draft.pictures.retain(|x| *x != p),
                Goes::File(p) => cx.app.assistant.draft.files.retain(|x| *x != p),
            }
        }
    }

    fn attach(&mut self, cx: &mut Cx<'_, '_>, more: &[(usize, Label<'_>)]) -> Option<usize> {
        const CONTEXT: &str = "##assistant-context";
        let ui = cx.ui;
        let has_menu = !more.is_empty() || cx.app.assistant.any_left_out();
        let dialogs = cx.studio.dialogs;
        let does = match (has_menu, dialogs) {
            (true, true) => "Attach a file or drop it here. Open the menu for the rest of the message context",
            (true, false) => "Show the message context. File pickers open in the window only",
            (false, _) => "Attach a file to this message, or drop it here",
        };
        let off = (!dialogs && !has_menu).then_some(NO_DIALOGS);
        let attach = Tool::new("assistant-attach", Icon::Upload, "Add a file or a picture", does).side(size::BUTTON).off(off);
        let attach = if has_menu { attach.behind() } else { attach };
        let open = || menu::open_below(ui, CONTEXT, ui.is_mouse_down(dear_imgui_rs::MouseButton::Left));
        match attach.answer(ui) {
            Some(ToolHit::More) => open(),
            Some(ToolHit::Run) if !dialogs => open(),
            Some(ToolHit::Run) => {
                if let Some(path) = crate::ui::file_dialog::FileDialog::new().set_title("Add a file to your message").pick_file() {
                    cx.app.assistant_attach(path);
                    self.say.take();
                }
            }
            None => {}
        }
        let _menu = menu::popup(ui, CONTEXT)?;
        for (n, label) in more {
            let help = format!("{}. {}", label.tip.does, label.tip.note);
            if MenuRow::new(label.id, label.words).icon(label.icon).note(label.tip.name).does(&help).show(ui) {
                return Some(*n);
            }
        }
        if cx.app.assistant.any_left_out()
            && MenuRow::new("assistant-labels", "Put labels back").does("Lets all of what is in front of you go along again").show(ui)
        {
            cx.app.assistant.labels_back();
        }
        None
    }

    /// Who answers and what it may touch at the left, Send or Stop at the
    /// right. Where there is too little room the scope says it with its lock.
    fn acts(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, wide: f32) -> bool {
        let ui = cx.ui;
        let working = id.filter(|id| cx.app.assistant.working(id));
        let empty = cx.app.assistant.draft.is_empty();
        let since = working.and_then(|id| cx.app.assistant.talk(id)).and_then(|t| t.since);
        let secs = since.map(|since| steps::span(since.elapsed().as_millis() as u64)).unwrap_or_default();
        let secs_w = if secs.is_empty() { 0.0 } else { ui.calc_text_size(&secs)[0].ceil() + 2.0 * SECS_PAD };
        let [go_w, tall] = talk::GO_SIZE;
        // What is typed while it works can be sent too, beside Stop.
        let both = working.is_some() && !empty;
        let right = secs_w + go_w * if both { 2.0 } else { 1.0 } + ROW_GAP * 2.0;
        let mut sent = false;
        let mut stopped = cx.focused && (ui.io().key_super() || ui.io().key_ctrl()) && ui.is_key_pressed_with_repeat(Key::Period, false);
        layout::across(ui, [wide, tall], &[Len::REST, Len::Is(right.min(wide))], ROW_GAP, |side, cell| match side {
            0 => {
                let who = self.provider(cx, id, working.is_some(), None);
                layout::across(ui, cell.size(), &[Len::Is(who.min(cell.width())), Len::REST], ROW_GAP, |n, cell| match n {
                    0 => _ = self.provider(cx, id, working.is_some(), Some(cell.width())),
                    _ => self.scope(cx, cell.width()),
                });
            }
            _ => layout::across(ui, cell.size(), &[Len::REST, Len::Is(if both { go_w } else { 0.0 }), Len::Is(go_w)], ROW_GAP, |n, cell| {
                let sends = |does| talk::go(ui, Go::Send, "assistant-send", does, Bound::Panel("Send what is written"), empty.then_some("Write something first"));
                match (n, working.is_some()) {
                    (0, _) => talk::one_line(ui, &secs, t::DIM, cell.pad(Pad::sides(SECS_PAD, 0.0))),
                    (1, _) => sent |= sends("Sends it when the answer under way is done"),
                    (_, false) => sent |= sends("Sends it to the assistant"),
                    (_, true) => stopped |= talk::go(ui, Go::Stop, "assistant-stop", "Ends the answer. What it did so far stays", Bound::Panel("Stop the answer"), None),
                }
            }),
        });
        if working.is_some() && crate::theme::motion::reduced() {
            // Nothing else moves then, and the seconds still go on.
            crate::perf::keep_slow();
        }
        if let Some(id) = working.filter(|_| stopped) {
            cx.app.assistant_stop(id);
        }
        sent
    }

    /// Who answers, `width` wide. With none it is only measured: how wide it is
    /// with all of its words.
    fn provider(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, working: bool, width: Option<f32>) -> f32 {
        let ui = cx.ui;
        let (choice, model) = who(cx, id);
        let standing = cx.app.assistant_standing(choice);
        let ready = standing.ready() || standing == crate::assistant::connect::Standing::Looking;
        let words = Choice::ALL.map(Choice::label);
        let on = Choice::ALL.iter().position(|c| *c == choice).unwrap_or(0);
        let note = format!("{}{}", standing.words(), model.map(|m| format!(", {m}")).unwrap_or_default());
        let tip = Tip::new("Who answers", "Your own Claude, Codex or Ollama, or Rush, which picks an account").note(&note);
        let off = working.then_some("It is still working: stop it first");
        let label = choice.label();
        let combo = Combo::new("assistant-who", tip, label, width.unwrap_or(f32::MAX)).ink(if ready { t::LABEL } else { t::WARN }).off(off).quiet(ui);
        let whole = combo.natural(ui);
        if width.is_none() {
            return whole;
        }
        if let Some(to) = combo.choose(ui, &words, on).map(|n| Choice::ALL[n]) {
            self.choose(cx, id, to);
        }
        whole
    }

    /// Has `to` answer from now on.
    fn choose(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, to: Choice) {
        let Some(id) = id else { return cx.app.assistant_prefers(to) };
        let model = cx.app.assistant.settings().models.get(to.id()).cloned();
        self.wrong = cx.app.assistant_choose(id, to, model).err().unwrap_or_default();
    }

    fn scope(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let choices = [LIVE, "Work in a copy"];
        let on = usize::from(cx.app.assistants.works_in() == WorksIn::Copy);
        let tip = Tip::new("May touch", "Edit the open level with Undo, or send edits to Review from a copy").note("Applies to all assistants");
        let (shown, off) = if cx.app.agent_edits.open().is_some() {
            ("Requested edit only", Some("Finish the open Agent request before changing the scope"))
        } else if cx.app.loaded_map().is_none() {
            (LIVE, Some("Open a level to work in a copy"))
        } else {
            (choices[on], None)
        };
        let whole = Combo::new("assistant-scope", tip, shown, f32::MAX).icon(Icon::Bound).quiet(ui);
        // Half a word says less than the lock alone, with all of it in the tip.
        let all = shown;
        let shown = if whole.natural(ui) > width { "" } else { shown };
        let tip = if shown.is_empty() { tip.note(all) } else { tip };
        let scope = Combo::new("assistant-scope", tip, shown, width).icon(Icon::Bound).ink(t::LABEL).off(off).quiet(ui);
        if let Some(n) = scope.choose(ui, &choices, on)
            && cx.app.assistants.set_works_in([WorksIn::Live, WorksIn::Copy][n]).is_err()
        {
            self.wrong = "Could not save where assistants may edit".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_asks_for_the_keyboard_until_it_has_it_or_the_person_goes_elsewhere() {
        let mut foot = Foot::default();
        assert!(!foot.asks());
        foot.take();
        assert!(foot.asks());
        foot.took(false, false);
        assert!(!foot.asks(), "what was asked for comes a frame later");
        foot.took(false, false);
        assert!(foot.asks(), "a closing menu took it back");
        foot.took(true, false);
        assert_eq!(foot.takes, 0);
        foot.take();
        foot.took(false, true);
        assert_eq!(foot.takes, 0);
        foot.take();
        for _ in 0..TRIES {
            foot.took(false, false);
        }
        assert_eq!(foot.takes, 0, "it gives up");
    }

    #[test]
    fn a_tag_and_a_thing_go_along_and_a_colour_does_not() {
        let tag = Cargo::Tag { path: "objects\\vehicles\\warthog\\warthog".into(), class: "vehi".into() };
        let said = line(&tag, "warthog").unwrap();
        assert_eq!(said, "Tag (vehi): objects\\vehicles\\warthog\\warthog");
        assert_eq!(Goes::Pointed(said).words().0, "warthog");
        assert!(dropped(&Cargo::Thing("scenery/4".into()), "Rock").is_some_and(|r| r.is_ok()));
        assert!(dropped(&Cargo::Entry { of: "tabs".into(), key: "1".into() }, "Tab").is_none());
    }
}
