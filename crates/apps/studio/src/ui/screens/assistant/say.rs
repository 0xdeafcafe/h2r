//! The foot of the pane: what waits to be sent, the labels of what goes
//! along, the box, and Send or Stop (docs/apps/studio/assistant.md, "What
//! goes along").

use std::path::PathBuf;

use dear_imgui_rs::Key;

use crate::app::assistants::WorksIn;
use crate::assistant::conversation::Choice;
use crate::assistant::labels::Label as Seen;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::talk::{self, Label, Say};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill};
use crate::ui::shell::Cx;
use crate::theme;

use super::Assistant;

const HINT: &str = "Ask, or say what to change";
const LIVE: &str = "Edit this draft only";
const PROVIDER_W: f32 = 88.0;
const SCOPE_W: f32 = 180.0;
const NO_DIALOGS: &str = "File pickers open in the window only";

#[derive(Default)]
pub(super) struct Foot {
    /// The box takes the keyboard at the next frame.
    takes: bool,
    /// The caret goes to the end when it next has it.
    end: bool,
    /// How tall all of it but the box was at the last frame.
    rest: f32,
}

impl Foot {
    pub(super) fn take(&mut self) {
        (self.takes, self.end) = (true, true);
    }

    fn say(width: f32, take: bool) -> Say<'static> {
        let tip = Tip::new("Your message", "Goes to the assistant, with what the labels above it say").key(Bound::Panel("Send what is written"));
        Say { id: "assistant-say", tip, hint: HINT, width: width - 2.0 * space::EDGE, take }
    }

    /// How tall it is, `width` wide.
    pub(super) fn height(&self, cx: &Cx<'_, '_>, width: f32) -> f32 {
        let rest = if self.rest > 0.0 { self.rest } else { 2.0 * size::BUTTON + 4.0 * space::WORD };
        rest + Self::say(width, false).height(cx.ui, &cx.app.assistant.draft.text)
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
        Cargo::Colour(_) | Cargo::Gradient(_) | Cargo::Value { .. } | Cargo::Entry { .. } => None,
    }
}

impl Assistant {
    /// All of it at the cursor, `width` wide, under conversation `id`.
    pub(super) fn foot(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, width: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        fill(&theme::paint(), [x, y], [x + width, y + 1.0], t::LINE);
        let left = x + space::EDGE;
        let wide = width - 2.0 * space::EDGE;
        ui.set_cursor_screen_pos([left, y + space::EDGE]);
        if !self.wrong.is_empty() {
            feedback::explain(ui, Level::Error, &self.wrong, wide);
            ui.set_cursor_screen_pos([left, ui.item_rect_max()[1]]);
        }
        self.waiting(cx, id, left);
        self.along(cx, left, wide);
        let at = ui.cursor_screen_pos()[1] + space::EDGE;
        ui.set_cursor_screen_pos([left, at]);
        let say = Foot::say(width, std::mem::take(&mut self.say.takes));
        let tall = say.height(ui, &cx.app.assistant.draft.text);
        let was = cx.app.assistant.draft.text.len();
        let hit = say.show(ui, &mut cx.app.assistant.draft.text, &mut self.say.end);
        if cx.app.assistant.draft.text.len() != was {
            self.wrong.clear();
        }
        let under = at + tall + space::EDGE;
        ui.set_cursor_screen_pos([left, under]);
        let send = self.acts(cx, id, wide);
        if send || (hit.sent && !cx.app.assistant.draft.is_empty()) {
            self.wrong = cx.app.assistant_send_draft().err().unwrap_or_default();
            self.said.to_end();
            self.say.take();
        }
        let foot = ui.item_rect_max()[1] + space::EDGE;
        if (self.say.rest - (foot - y - tall)).abs() > 0.5 {
            crate::perf::keep_drawing("assistant");
        }
        self.say.rest = foot - y - tall;
        end_at(ui, [x, foot]);
        let [from, to] = [ui.window_pos(), ui.window_size()];
        let to = [from[0] + to[0], from[1] + to[1]];
        if let Some(c) = drag::land(ui, from, to, |c| dropped(&c.what, &c.name))
            && let Some(line) = line(&c.what, &c.name)
        {
            cx.app.assistant_point_at(line);
            self.say.take();
        }
    }

    /// The messages sent while it works, each to be taken back.
    fn waiting(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, left: f32) {
        let ui = cx.ui;
        let Some(id) = id else { return };
        let queue: Vec<String> = cx.app.assistant.talk(id).map(|t| t.queue.iter().map(|m| m.text.lines().next().unwrap_or("A picture").to_owned()).collect()).unwrap_or_default();
        let mut back = None;
        for (n, words) in queue.iter().enumerate() {
            let [_, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([left, y]);
            let key = format!("assistant-waits-{n}");
            let hit = Row::new(&key, words).list().icon(Icon::Clock).note("Waits").does("Is sent when the answer under way is done. Press it to change it").show(ui);
            if hit.clicked {
                back = Some(n);
            }
            ui.set_cursor_screen_pos([left, y + size::ROW]);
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

    /// The labels of what goes along, each of which goes when it is pressed.
    fn along(&mut self, cx: &mut Cx<'_, '_>, left: f32, wide: f32) {
        let ui = cx.ui;
        let a = &cx.app.assistant;
        let mut all: Vec<Goes> = a.labels_left(cx.app.assistant_labels()).into_iter().map(Goes::Seen).collect();
        all.extend(a.draft.about.iter().cloned().map(Goes::Pointed));
        all.extend(a.draft.pictures.iter().cloned().map(Goes::Picture));
        all.extend(a.draft.files.iter().cloned().map(Goes::File));
        let words: Vec<(String, String)> = all.iter().map(Goes::words).collect();
        let ids: Vec<String> = (0..all.len()).map(|n| format!("assistant-label-{n}")).collect();
        let labels: Vec<Label<'_>> = all
            .iter()
            .zip(&words)
            .zip(&ids)
            .map(|((goes, (short, long)), id)| Label { id, icon: goes.icon(), words: short, tip: Tip::new(goes.kind(), long).note("Press to leave it out") })
            .collect();
        let [_, y] = ui.cursor_screen_pos();
        let hit = talk::labels(ui, &labels, (wide - size::BUTTON - space::EDGE).max(1.0));
        drop(labels);
        let below = ui.cursor_screen_pos()[1].max(y + size::BUTTON);
        ui.set_cursor_screen_pos([left + wide - size::BUTTON, y]);
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_DIALOGS);
        let attach = Tool::new("assistant-attach", Icon::Upload, "Add a file or a picture", "Attach a file to this message, or drop it here");
        if attach.side(size::BUTTON).off(no_dialogs).show(ui)
            && let Some(path) = crate::ui::file_dialog::FileDialog::new().set_title("Add a file to your message").pick_file()
        {
            cx.app.assistant_attach(path);
            self.say.take();
        }
        ui.set_cursor_screen_pos([left, below]);
        if let Some(n) = hit {
            let draft = &mut cx.app.assistant.draft;
            match all.swap_remove(n) {
                Goes::Seen(l) => cx.app.assistant.leave_out(l),
                Goes::Pointed(line) => draft.about.retain(|l| *l != line),
                Goes::Picture(p) => draft.pictures.retain(|x| *x != p),
                Goes::File(p) => draft.files.retain(|x| *x != p),
            }
        }
        if cx.app.assistant.any_left_out() {
            let [_, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([left, y + space::ICON]);
            if Button::new("assistant-labels", "Put labels back", "Lets all of what is in front of you go along again").tone(Tone::Link).show(ui) {
                cx.app.assistant.labels_back();
            }
            ui.set_cursor_screen_pos([left, y + space::ICON + size::BUTTON]);
        }
    }

    /// Keep the scope beside the model, with the actions on a second row
    /// when there is too little space for their labels.
    fn acts(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, wide: f32) -> bool {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let working = id.is_some_and(|id| cx.app.assistant.working(id));
        let settings = cx.app.assistant.settings();
        let (choice, model) = match id.and_then(|id| cx.app.assistant.get(id)) {
            Some(c) => (c.choice, c.model.clone()),
            None => (settings.choice, settings.models.get(settings.choice.id()).cloned()),
        };
        let standing = cx.app.assistant_standing(choice);
        let ready = standing.ready() || standing == crate::assistant::connect::Standing::Looking;
        let words = Choice::ALL.map(Choice::label);
        let on = Choice::ALL.iter().position(|c| *c == choice).unwrap_or(0);
        let note = format!("{}{}", standing.words(), model.map(|m| format!(", {m}")).unwrap_or_default());
        let tip = Tip::new("Who answers", "Your own Claude or Codex, or Rush, which picks an account").note(&note);
        let off = working.then_some("It is still working: stop it first");
        let nothing = cx.app.assistant.draft.is_empty().then_some("Write something first");
        let does = if working { "Sends it when the answer under way is done" } else { "Sends it to the assistant" };
        let send = Button::new("assistant-send", "Send", does).tone(Tone::Primary).key(Bound::Panel("Send what is written")).off(nothing);
        let stop = Button::new("assistant-stop", "Stop", "Ends the answer. What it did so far stays").icon(Icon::Stop).key(Bound::Panel("Stop the answer"));
        let end = x + wide - send.natural(ui);
        let actions = if working { end - space::EDGE - stop.natural(ui) } else { end };
        let room = actions - space::EDGE - x;
        let wraps = room < PROVIDER_W + SCOPE_W + space::EDGE;
        let fields = if wraps { wide } else { room };
        let provider = PROVIDER_W.min((fields - space::EDGE).max(1.0) * 0.5);
        let combo = Combo::new("assistant-who", tip, choice.label(), provider).ink(if ready { t::TEXT } else { t::WARN }).off(off);
        if let Some(to) = combo.choose(ui, &words, on).map(|n| Choice::ALL[n]) {
            let model = settings.models.get(to.id()).cloned();
            match id {
                Some(id) => self.wrong = cx.app.assistant_choose(id, to, model).err().unwrap_or_default(),
                None => cx.app.assistant_settings(|s| s.choice = to),
            }
        }
        ui.same_line_with_spacing(0.0, space::EDGE);
        let choices = [LIVE, "Work in a copy"];
        let on = usize::from(cx.app.assistants.works_in() == WorksIn::Copy);
        let tip = Tip::new("May touch", "Edit the open level with Undo, or send edits to Review from a copy").note("Applies to all assistants");
        let (shown, off) = if cx.app.agent_edits.open().is_some() {
            ("Requested edit only", Some("Finish the open Agent request before changing the scope"))
        } else if cx.app.loaded_map().is_none() {
            (LIVE, Some("Open a level to work in a copy"))
        } else {
            (choices[on], off)
        };
        let scope_w = (fields - provider - space::EDGE).clamp(1.0, SCOPE_W);
        let scope = Combo::new("assistant-scope", tip, shown, scope_w).icon(Icon::Lock).off(off);
        if let Some(n) = scope.choose(ui, &choices, on)
            && cx.app.assistants.set_works_in([WorksIn::Live, WorksIn::Copy][n]).is_err()
        {
            self.wrong = "Could not save where assistants may edit".into();
        }
        let y = if wraps { y + size::BUTTON + space::EDGE } else { y };
        if let Some(id) = id.filter(|_| working) {
            ui.set_cursor_screen_pos([actions, y]);
            let io = ui.io();
            let key = cx.focused && (io.key_super() || io.key_ctrl()) && ui.is_key_pressed_with_repeat(Key::Period, false);
            if stop.show(ui) || key {
                cx.app.assistant_stop(id);
            }
        }
        ui.set_cursor_screen_pos([end, y]);
        send.show(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
