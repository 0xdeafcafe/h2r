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
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::talk::{self, Label, Say};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;

use super::Assistant;

const HINT: &str = "Ask, or say what to change";
const LIVE: &str = "Edit this draft only";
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
        Say { id: "assistant-say", tip, hint: HINT, width, take }
    }

    /// How tall it is within the pane's area.
    pub(super) fn height(&self, cx: &Cx<'_, '_>, room: Area) -> f32 {
        let rest = if self.rest > 0.0 { self.rest } else { 2.0 * size::BUTTON + 4.0 * space::WORD };
        let width = room.pad(Pad::all(space::EDGE)).width();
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
    /// Composer under the conversation, with the pane as the drop target.
    pub(super) fn foot(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, area: Area, pane: Area) {
        let ui = cx.ui;
        area.paint(t::WINDOW).stick(Stick::Top, [area.width(), size::DIALOG_BORDER]).paint(t::LINE);
        area.scroll(ui, "##assistant-composer", |column| {
            let mut field_height = 0.0;
            column.put(|width| {
                ui.group(|| {
                    layout::column_wide(ui, width, |body| {
                        body.inset(Pad::all(space::EDGE), |body| {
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
        body.gap(space::EDGE);
        if !self.wrong.is_empty() {
            body.put(|width| feedback::explain(ui, Level::Error, &self.wrong, width));
        }
        self.waiting(cx, id, body);
        body.put(|width| self.along(cx, width));
        let (sent, height) = body.put(|width| {
            let say = Foot::say(width, std::mem::take(&mut self.say.takes));
            let height = say.height(ui, &cx.app.assistant.draft.text);
            let was = cx.app.assistant.draft.text.len();
            let hit = say.show(ui, &mut cx.app.assistant.draft.text, &mut self.say.end);
            if cx.app.assistant.draft.text.len() != was {
                self.wrong.clear();
            }
            (hit.sent, height)
        });
        let send = body.put(|width| self.acts(cx, id, width));
        if send || (sent && !cx.app.assistant.draft.is_empty()) {
            self.wrong = cx.app.assistant_send_draft().err().unwrap_or_default();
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
        if !queue.is_empty() {
            body.put(|width| layout::column_wide(ui, width, |rows| {
                for (n, words) in queue.iter().enumerate() {
                    let key = format!("assistant-waits-{n}");
                    let hit = rows.put(|width| Row::new(&key, words).list().icon(Icon::Clock).note("Waits")
                        .does("Is sent when the answer under way is done. Press it to change it").show_width(ui, width));
                    if hit.clicked {
                        back = Some(n);
                    }
                }
            }));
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
    fn along(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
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
        let tool = size::button();
        let room = Area::here(ui, [width, tool]);
        layout::column_wide(ui, width, |column| {
            column.gap(space::ICON);
            let attach = room.stick(Stick::TopRight, [tool, tool]);
            column.inset(Pad { right: tool + space::EDGE, ..Pad::default() }, |labels_col| {
                if labels.is_empty() {
                    labels_col.space(tool);
                } else if let Some(n) = labels_col.put(|wide| talk::labels(ui, &labels, wide)) {
                    match all.swap_remove(n) {
                        Goes::Seen(l) => cx.app.assistant.leave_out(l),
                        Goes::Pointed(line) => cx.app.assistant.draft.about.retain(|l| *l != line),
                        Goes::Picture(p) => cx.app.assistant.draft.pictures.retain(|x| *x != p),
                        Goes::File(p) => cx.app.assistant.draft.files.retain(|x| *x != p),
                    }
                }
            });
            attach.draw(ui, |area| self.attach(cx, area.width()));
            if cx.app.assistant.any_left_out() {
                column.put(|_| {
                    if Button::new("assistant-labels", "Put labels back", "Lets all of what is in front of you go along again").tone(Tone::Link).show(ui) {
                        cx.app.assistant.labels_back();
                    }
                });
            }
        });
    }

    fn attach(&mut self, cx: &mut Cx<'_, '_>, side: f32) {
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_DIALOGS);
        let attach = Tool::new("assistant-attach", Icon::Upload, "Add a file or a picture", "Attach a file to this message, or drop it here");
        if attach.side(side).off(no_dialogs).show(cx.ui)
            && let Some(path) = crate::ui::file_dialog::FileDialog::new().set_title("Add a file to your message").pick_file()
        {
            cx.app.assistant_attach(path);
            self.say.take();
        }
    }

    /// Keep the scope beside the model, with the actions on a second row
    /// when there is too little space for their labels.
    fn acts(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, wide: f32) -> bool {
        #[derive(Clone, Copy)]
        enum Part { Provider, Scope, Space, Stop, Send }

        let ui = cx.ui;
        let working = id.filter(|id| cx.app.assistant.working(id));
        let nothing = cx.app.assistant.draft.is_empty().then_some("Write something first");
        let does = if working.is_some() { "Sends it when the answer under way is done" } else { "Sends it to the assistant" };
        let send = Button::new("assistant-send", "Send", does).tone(Tone::Primary).key(Bound::Panel("Send what is written")).off(nothing);
        let stop = Button::new("assistant-stop", "Stop", "Ends the answer. What it did so far stays").icon(Icon::Stop).key(Bound::Panel("Stop the answer"));
        let provider_w = size::dialog_min_button();
        let scope_w = size::LEVEL_CARD;
        let send_w = send.natural(ui);
        let stop_w = working.map_or(0.0, |_| stop.natural(ui));
        let buttons = [(Len::Is(stop_w), Part::Stop), (Len::Is(send_w), Part::Send)];
        let buttons = if working.is_some() { &buttons[..] } else { &buttons[1..] };
        let gap = space::EDGE;
        let wraps = wide < provider_w + scope_w + send_w + stop_w + gap * (buttons.len() + 2) as f32;
        let fields = if wraps {
            [(Len::Part { share: 0.5, least: 0.0, most: provider_w }, Part::Provider), (Len::REST, Part::Scope)]
        } else {
            [(Len::Is(provider_w), Part::Provider), (Len::Is(scope_w), Part::Scope)]
        };
        let mut rows = Vec::new();
        let button_row = std::iter::once((Len::REST, Part::Space)).chain(buttons.iter().copied());
        if wraps {
            rows.push(fields.to_vec());
            rows.push(button_row.collect());
        } else {
            rows.push(fields.into_iter().chain(button_row).collect());
        }
        let mut sent = false;
        let mut stopped = cx.focused && (ui.io().key_super() || ui.io().key_ctrl()) && ui.is_key_pressed_with_repeat(Key::Period, false);
        let height = size::field().max(size::button());
        layout::column_wide(ui, wide, |column| {
            column.gap(gap);
            for row in &rows {
                let cells: Vec<_> = row.iter().map(|(len, _)| *len).collect();
                column.put(|width| layout::across(ui, [width, height], &cells, gap, |n, cell| match row[n].1 {
                    Part::Provider => self.provider(cx, id, working.is_some(), cell.width()),
                    Part::Scope => self.scope(cx, cell.width()),
                    Part::Space => (),
                    Part::Stop => stopped |= stop.width(cell.width()).show(ui),
                    Part::Send => sent |= send.width(cell.width()).show(ui),
                }));
            }
        });
        if let Some(id) = working.filter(|_| stopped) {
            cx.app.assistant_stop(id);
        }
        sent
    }

    fn provider(&mut self, cx: &mut Cx<'_, '_>, id: Option<&str>, working: bool, width: f32) {
        let ui = cx.ui;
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
        let combo = Combo::new("assistant-who", tip, choice.label(), width).ink(if ready { t::TEXT } else { t::WARN }).off(off);
        if let Some(to) = combo.choose(ui, &words, on).map(|n| Choice::ALL[n]) {
            let model = settings.models.get(to.id()).cloned();
            match id {
                Some(id) => self.wrong = cx.app.assistant_choose(id, to, model).err().unwrap_or_default(),
                None => cx.app.assistant_settings(|s| s.choice = to),
            }
        }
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
        let scope = Combo::new("assistant-scope", tip, shown, width).icon(Icon::Lock).off(off);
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
    fn a_tag_and_a_thing_go_along_and_a_colour_does_not() {
        let tag = Cargo::Tag { path: "objects\\vehicles\\warthog\\warthog".into(), class: "vehi".into() };
        let said = line(&tag, "warthog").unwrap();
        assert_eq!(said, "Tag (vehi): objects\\vehicles\\warthog\\warthog");
        assert_eq!(Goes::Pointed(said).words().0, "warthog");
        assert!(dropped(&Cargo::Thing("scenery/4".into()), "Rock").is_some_and(|r| r.is_ok()));
        assert!(dropped(&Cargo::Entry { of: "tabs".into(), key: "1".into() }, "Tab").is_none());
    }
}
