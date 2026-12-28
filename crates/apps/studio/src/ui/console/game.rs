//! A local game has its own evaluator, vocabulary and history. No line from
//! here can be passed to the terminal, even while the game reconnects.
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use agent_proto::{CallError, Client, Endpoint};
use dear_imgui_rs::{HistoryDirection, InputTextCallback as Callback, InputTextCallbackHandler, Key, MouseButton, TextCallbackData, Ui};
use serde_json::{Value, json};

use crate::app::App;
use crate::theme;
use crate::ui::kit::{bar, feedback, keys, lines::{self, Pick}, pane, touch, words};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};

#[derive(Default)]
pub(super) struct Game {
    session: String,
    level: String,
    local: bool,
    stand_in: bool,
    off: Option<&'static str>,
    pending: Option<Receiver<Result<Value, String>>>,
    loading: bool,
    unavailable: Option<String>,
    prompt: Prompt,
    text: String,
    lines: Vec<Line>,
    pick: Pick,
    focus: bool,
    grown: bool,
}

struct Line {
    command: String,
    words: String,
    reply: Option<String>,
    ink: [f32;4],
}

#[derive(Default)]
struct Prompt {
    names: Vec<Value>,
    history: Vec<String>,
    draft: String,
    recall: Option<usize>,
    matches: Vec<usize>,
    selected: usize,
    start: usize,
    end: usize,
    replace: Option<String>,
    dismissed: bool,
    wrap_call: bool,
    /// The call enclosing the caret, while entering its arguments.
    signature: Option<usize>,
}

impl Prompt {
    fn find(&mut self, text: &str, pos: usize) {
        self.matches.clear();
        self.signature = None;
        let Some(before) = text.get(..pos) else { return };
        // A quoted parenthesis belongs to the argument, not the call.
        let mut stack = Vec::new();
        let mut quoted = false;
        let mut escape = false;
        for (i, ch) in before.char_indices() {
            if escape {
                escape = false;
            } else if quoted && ch == '\\' {
                escape = true;
            } else if ch == '"' {
                quoted = !quoted;
            } else if !quoted && ch == '(' {
                stack.push(i + 1);
            } else if !quoted && ch == ')' {
                stack.pop();
            }
        }
        if self.dismissed || self.recall.is_some() { return; }
        if let Some(start) = stack.pop() {
            let call = before[start..].trim_start();
            if let Some(end) = call.find(char::is_whitespace) {
                self.signature = self.names.iter().position(|f| f["call"].is_string()
                    && f["name"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(&call[..end])));
            }
        }
        if quoted { return; }
        let boundary = |c: char| c.is_whitespace() || c == '(' || c == ')';
        let word = before.rsplit(boundary).next().unwrap_or_default();
        self.start = pos - word.len();
        self.end = text[pos..].find(boundary).map_or(text.len(), |n| pos+n);
        let function = text[..self.start].trim_end().ends_with('(');
        self.wrap_call = !function && text[..self.start].trim().is_empty();
        if !function && word.is_empty() { return; }
        let prefix = word.to_lowercase();
        self.matches.extend(self.names.iter().enumerate().filter_map(|(i,f)| {
            let name = f["name"].as_str()?;
            ((self.wrap_call || function == f["call"].is_string()) && name.to_lowercase().starts_with(&prefix)).then_some(i)
        }));
        self.selected = self.selected.min(self.matches.len().saturating_sub(1));
    }

    fn complete(&self, n: usize, text: &str) -> Option<(String, usize)> {
        text.get(self.start..self.end)?;
        let f = &self.names[*self.matches.get(n)?];
        let mut name = f["name"].as_str()?.to_owned();
        if self.wrap_call && f["call"].is_string() { name.insert(0, '('); }
        if self.end == text.len() && f["call"].is_string() {
            if f["own_arguments"] == true || f["parameters"].as_array().is_some_and(|p| !p.is_empty()) {
                name.push(' ');
            } else {
                name.push(')');
            }
        }
        let mut next = text.to_owned();
        next.replace_range(self.start..self.end, &name);
        Some((next, self.start + name.len()))
    }

    fn previous(&mut self, up: bool, text: &str) -> Option<String> {
        if !self.matches.is_empty() {
            let len = self.matches.len();
            self.selected = (self.selected + if up { len-1 } else { 1 }) % len;
            return None;
        }
        let n = self.history.len();
        if n == 0 { return None; }
        if self.recall.is_none() {
            if !up { return None; }
            self.draft = text.to_owned();
        }
        let was = self.recall.unwrap_or(n);
        let to = if up { was.saturating_sub(1) } else { (was+1).min(n) };
        self.recall = (to < n).then_some(to);
        Some(self.history.get(to).unwrap_or(&self.draft).clone())
    }
}

struct Edit<'a>(&'a mut Prompt);

fn rewrite(mut data: TextCallbackData<'_>, text: &str, at: usize) {
    let len = data.str().len();
    data.remove_chars(0, len);
    data.insert_chars(0, text);
    let at = at.min(data.str().len());
    data.set_cursor_pos(at);
    data.clear_selection();
}

impl InputTextCallbackHandler for Edit<'_> {
    fn on_edit(&mut self, _: TextCallbackData<'_>) {
        self.0.dismissed = false;
        self.0.matches.clear();
        self.0.recall = None;
        self.0.selected = 0;
    }
    fn on_always(&mut self, data: TextCallbackData<'_>) {
        if let Some(text) = self.0.replace.take() {
            rewrite(data, &text, text.len());
        } else {
            self.0.find(data.str(), data.cursor_pos());
        }
    }
    fn on_completion(&mut self, data: TextCallbackData<'_>) {
        self.0.dismissed = false;
        self.0.find(data.str(), data.cursor_pos());
        if let Some((new, at)) = self.0.complete(self.0.selected, data.str()) {
            self.0.matches.clear();
            rewrite(data, &new, at);
        }
    }
    fn on_history(&mut self, dir: HistoryDirection, data: TextCallbackData<'_>) {
        if let Some(new) = self.0.previous(matches!(dir, HistoryDirection::Up), data.str()) {
            rewrite(data, &new, new.len());
        }
    }
}

fn request(endpoint: Endpoint, expression: Option<String>) -> Receiver<Result<Value, String>> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let call = || {
            let timeout = Some(Duration::from_secs(5));
            let mut client = Client::connect_with_timeout(&endpoint, timeout).map_err(|e| e.to_string())?;
            client.set_timeout(timeout).map_err(|e| e.to_string())?;
            let (method, params) = match expression {
                Some(text) => ("hs.eval", json!({"expression":text})),
                None => ("hs.builtins", json!({})),
            };
            client.call(method, params).map_err(|e| match e {
                CallError::Rpc(e) => e.message,
                other => other.to_string(),
            })
        };
        let _ = send.send(call());
        crate::api::server::wake();
    });
    receive
}

impl Game {
    pub(super) fn draft(&mut self, text: String) {
        self.prompt.dismissed = false;
        self.prompt.recall = None;
        self.prompt.selected = 0;
        self.prompt.find(&text, text.len());
        self.prompt.replace = Some(text.clone());
        self.text = text;
        self.focus = true;
    }

    pub(super) fn level(&self) -> &str {
        if self.level.is_empty() { "No game running" } else { &self.level }
    }

    pub(super) fn connected(&self) -> bool {
        !self.stand_in && !self.level.is_empty() && self.off.is_none()
    }

    pub(super) fn sync(&mut self, app: &App) {
        if app.dialogs.game_stand_in {
            if !self.stand_in {
                self.use_stand_in();
            }
            return;
        }
        if self.stand_in {
            *self = Self::default();
        }
        let Ok((endpoint, paused)) = crate::api::preview::paired(app) else {
            self.off = Some("No game is running. Start a game or connect to one to use Game commands.");
            self.level.clear();
            return;
        };
        let Some(state) = app.pairing.published.as_ref() else { return };
        let level = state["map"].as_str().unwrap_or("Local game");
        let session = format!("{}:{}:{level}", endpoint, state["session"]["instance"]);
        if session != self.session {
            // Dropping the receiver also discards a late reply from an old game.
            *self = Self { session, focus: true, ..Self::default() };
        }
        self.level = level.to_owned();
        self.local = matches!(&endpoint, Endpoint::Unix(_));
        self.off = paused.then_some("The game is paused. Resume it to send a command.");
        if let Some(rx) = &self.pending {
            let answer = match rx.try_recv() {
                Ok(value) => value,
                Err(TryRecvError::Disconnected) => Err("The connection closed".into()),
                Err(TryRecvError::Empty) => return,
            };
            self.pending = None;
            if self.loading {
                match answer {
                    Ok(v) => {
                        for key in ["builtins", "globals"] {
                            if let Some(rows) = v[key].as_array() {
                                self.prompt.names.extend(rows.iter().cloned());
                            }
                        }
                        self.prompt.names.sort_by(|a,b| a["name"].as_str().cmp(&b["name"].as_str()));
                        self.prompt.find(&self.text, self.text.len());
                        if self.prompt.names.is_empty() { self.unavailable = Some("This level supplied no command names".into()); }
                    }
                    Err(why) => self.unavailable = Some(why),
                }
                self.loading = false;
            } else {
                let command = self.prompt.history.last().cloned().unwrap_or_default();
                let (words, reply, ink) = match answer {
                    Ok(v) => {
                        let value = v["value"].to_string();
                        (format!("{value}    {}", v["type"].as_str().unwrap_or_default()), Some(value), t::OK)
                    }
                    Err(why) if why.contains("snapshot") => ("This command needs game objects. The console can read scripts and globals only.".into(), None, t::WARN),
                    Err(why) => (crate::plain::shown(&why).to_string(), None, t::ERROR),
                };
                self.lines.push(Line { command, words, reply, ink });
                self.grown = true;
            }
        }
        if !paused && self.prompt.names.is_empty() && self.unavailable.is_none() {
            self.loading = true;
            self.pending = Some(request(endpoint, None));
        }
    }

    fn use_stand_in(&mut self) {
        *self = Self {
            level: "Coagulation (stand-in)".into(),
            stand_in: true,
            ..Self::default()
        };
        for (command, answer) in [
            ("(list_count (players))", "1"),
            ("(object_get_health (list_get (players) 0))", "1.00"),
            ("(object_get_shield (list_get (players) 0))", "0.74"),
        ] {
            self.prompt.history.push(command.into());
            self.lines.push(Line { command: command.into(), words: format!("> {command}"), reply: None, ink: t::TEXT });
            self.lines.push(Line { command: command.into(), words: answer.into(), reply: Some(answer.into()), ink: t::OK });
        }
        for (name, returns, usage) in [
            ("object_get_health", "real", "Health left, from 0 to 1"),
            ("object_get_shield", "real", "Shield left, from 0 to 1"),
            ("object_get_parent", "object", "The object this one is attached to"),
        ] {
            self.prompt.names.push(json!({
                "name": name, "returns": returns, "usage": usage,
                "call": format!("({name} <object>)"), "parameters": ["object"]
            }));
        }
    }

    fn copy(&self, ui: &Ui) {
        let rows = self.pick.of(&self.lines).unwrap_or(&self.lines);
        super::copy_text(ui, &rows.iter().map(|l| l.words.as_str()).collect::<Vec<_>>().join("\n"));
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.pick.clear();
    }

    pub(super) fn tools(&mut self, ui: &Ui) {
        let off = self.lines.is_empty().then_some("There are no replies yet");
        if Tool::new("game-copy", Icon::Copy, "Copy", "Copies the selection or the whole conversation").off(off).show(ui) { self.copy(ui); }
        bar::next(ui);
        if Tool::new("game-clear", Icon::Delete, "Clear", "Clears the replies and keeps command history").off(off).show(ui) { self.clear(); }
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &App, room: [f32; 2], focused: bool) {
        pane::ground(ui, room, true);
        let mut page = Dock::new(ui, Area::here(ui, room));
        let reason = self.off.or(if self.loading { Some("Reading commands from the game…") }
            else if self.pending.is_some() { Some("Waiting for the game…") } else { None });
        let prompt_height = size::PANE_TOOLS.max(crate::ui::kit::tokens::density::control_h() + 2.0 * space::FIELD);
        let typing = page.bottom(prompt_height, |area| self.draw_prompt(ui, app, reason, area)).unwrap_or_default();
        if let Some(why) = self.off {
            page.fill(|body| feedback::empty(ui, "game-off", Icon::Console, "Game commands are unavailable", why, None, body.size()));
            return;
        }
        page.top_column(|head| {
            if let Some(why) = &self.unavailable {
                let retry = Button::new("retry-game-names", "Read commands again", "Asks the game for the names of its commands");
                let said = format!("The names of this level's commands could not be read, so Tab has none to offer. {}", crate::plain::shown(why));
                let mut again = false;
                head.inset(Pad::all(space::edge()), |head| {
                    head.put(|w| feedback::message(ui, feedback::Level::Warning, &said, w));
                    again = head.put(|_| retry.show(ui));
                });
                if again { self.unavailable = None; }
            }
            // Wide enough, the box in the bar above already names the game.
            if room[0] > super::NAMES_GAME { return; }
            let connection = if self.local { "  ·  local game" } else { "" };
            let heading = format!("Halo 2  ·  {}{connection}", self.level());
            head.inset(Pad { bottom: lines::LINE, ..Pad::all(space::edge()) }, |head| {
                head.band(lines::LINE, |area| {
                    let _mono = words::push_code(ui);
                    let ([x, y], _) = area.corners();
                    touch::text(ui, &theme::paint(), x, y, area.height(), area.width(), t::DIM, &heading);
                });
            });
        });
        let body = page.rest();
        if !typing && self.pick.keys(ui, focused) { self.copy(ui); }
        let mut clear = false;
        let grown = std::mem::take(&mut self.grown);
        page.fill(|body| lines::list(ui, "##game-replies", body.size(), self.lines.len(), grown, None, |n| {
            let line = &self.lines[n];
            let (prompt, text) = if line.words.starts_with("> ") {
                (">", line.command.as_str())
            } else {
                ("", line.reply.as_deref().unwrap_or(&line.words))
            };
            let hit = lines::line(ui, "game-reply", n, &mut self.pick, prompt, text, line.ink, false);
            if let Some(_menu) = menu::context(ui, &format!("game-line-{n}"), &hit) {
                if MenuRow::new("copy", "Copy").does("Copies this line").show(ui) { super::copy_text(ui, &line.words); }
                if MenuRow::new("command", "Copy command").does("Copies the expression without the prompt").show(ui) { super::copy_text(ui, &line.command); }
                clear = MenuRow::new("clear", "Clear").does("Clears the conversation").show(ui);
            }
        }));
        if clear { self.clear(); }
        if reason.is_none() { self.completions(ui, body); }
    }

    fn draw_prompt(&mut self, ui: &Ui, app: &App, reason: Option<&str>, area: Area) -> bool {
        let previous = self.text.clone();
        let hint = reason.is_none() && !self.prompt.matches.is_empty();
        let badge = if hint { feedback::badge::key_hint_width(ui, "Tab", "") } else { 0.0 };
        let height = t::density::control_h();
        let area = area.inset(Stick::Centre, [area.width(), height], Pad::all(space::FIELD));
        let mut row = Dock::new(ui, area);
        row.left(Len::Is(size::INDENT), |mark| {
            let _mono = words::push_code(ui);
            let ([x, y], _) = mark.corners();
            touch::text(ui, &theme::paint(), x + space::FIELD, y, height, mark.width() - space::FIELD, t::LINK, ">");
        });
        let hint_area = row.cut(Edge::Right, Len::Is(badge));
        let typing = row.fill(|field| self.prompt_field(ui, app, reason, field.width(), previous)).unwrap_or_default();
        hint_area.draw(ui, |_| feedback::badge::key_hint(ui, "Tab", ""));
        typing
    }

    fn prompt_field(&mut self, ui: &Ui, app: &App, reason: Option<&str>, width: f32, previous: String) -> bool {
        if reason.is_none() && std::mem::take(&mut self.focus) { ui.set_keyboard_focus_here(); }
        let tip = Tip::new("Game command", "Tab completes a name. Up and Down choose a match or recall a command").key(Bound::Own("Enter"));
        let _mono = words::push_code(ui);
        let field = TextField::new("game-prompt", tip, reason.unwrap_or("Type a HaloScript expression"), width).on_return().off(reason);
        let mut send = field.with_callback(ui, &mut self.text, Edit(&mut self.prompt), Callback::ALWAYS | Callback::COMPLETION | Callback::HISTORY | Callback::EDIT);
        drop(_mono);
        let typing = ui.is_item_active();
        let from = Rect { min: ui.item_rect_min(), max: ui.item_rect_max() };
        let menu = ui.is_item_hovered() && ui.is_mouse_clicked(MouseButton::Right)
            || ui.is_item_focused() && (ui.is_key_pressed(Key::Menu) || ui.io().key_shift() && ui.is_key_pressed(Key::F10));
        let off = reason.or(self.stand_in.then_some("The isolated Console only shows examples"))
            .or(self.text.trim().is_empty().then_some("Type an expression first"));
        if let Some(_menu) = menu::context_at(ui, "game-prompt", from, menu) {
            send |= MenuRow::new("game-send", "Run").icon(Icon::Play).does("Reads this expression from the game").off(off).show(ui);
        }
        if typing && !self.prompt.matches.is_empty() { keys::hold_tab(); }
        if ui.is_key_pressed(Key::Escape) && (!self.prompt.matches.is_empty() || self.prompt.signature.is_some()) {
            self.prompt.signature = None;
            self.prompt.dismissed = true;
            self.prompt.matches.clear();
            self.text = previous;
            self.focus = true;
        }
        if send && off.is_none() && let Ok((endpoint, false)) = crate::api::preview::paired(app) {
            let text = std::mem::take(&mut self.text);
            self.lines.push(Line { command: text.clone(), words: format!("> {text}"), reply: None, ink: t::TEXT });
            self.prompt.history.push(text.clone());
            self.prompt.recall = None;
            self.prompt.signature = None;
            self.prompt.matches.clear();
            self.pending = Some(request(endpoint, Some(text)));
            self.focus = true;
            self.grown = true;
        }
        typing
    }

    fn completions(&mut self, ui: &Ui, body: Area) {
        if let Some(signature) = self.prompt.matches.get(self.prompt.selected).copied().or(self.prompt.signature) {
            let p = &mut self.prompt;
            let start = p.selected.saturating_sub(2);
            let count = p.matches.len().saturating_sub(start).min(3);
            let detail = lines::LINE + size::BODY_LINE + 2.0 * space::edge();
            let body = body.pad(Pad { bottom: space::FIELD, ..Pad::default() });
            let height = (size::TABLE_ROW * count as f32 + detail).min(body.height());
            let width = body.width().min(size::LEVEL_DETAILS[0]);
            let slot = body.stick(Stick::BottomLeft, [size::EMPTY_WIDTH + size::TOOL + width, height]);
            let popup = slot.stick(Stick::BottomRight, [width, height]).paint(t::POPUP);
            let (a, b) = popup.corners();
            popup.scroll(ui, "##game-matches", |column| {
                column.put(|_| {
                    let _mono = words::push_code(ui);
                    for n in start..start+count {
                        let f = &p.names[p.matches[n]];
                        let hit = Row::new(&format!("game-match-{n}"), f["name"].as_str().unwrap_or_default())
                            .pitch(size::TABLE_ROW).note(f["returns"].as_str().unwrap_or_default())
                            .does("Completes this name").selected(n == p.selected, true).show(ui);
                        if hit.clicked && let Some((new,_)) = p.complete(n, &self.text) {
                            self.text = new.clone();
                            p.replace = Some(new);
                            self.focus = true;
                        }
                    }
                });
                let f = &p.names[signature];
                let signature = f["call"].as_str().or_else(|| f["name"].as_str()).unwrap_or_default();
                column.inset(Pad::all(space::edge()), |detail| {
                    detail.put(|width| {
                        let _code = words::push_code(ui);
                        words::paragraph(ui, signature, t::TEXT, width);
                    });
                    if let Some(usage) = f["usage"].as_str()
                        .or_else(|| (f["own_arguments"] == true).then_some("This function reads its own arguments"))
                    {
                        detail.put(|width| words::paragraph(ui, usage, t::DIM, width));
                    }
                });
            });
            touch::line(&theme::paint(), a, b, t::LINE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completing_a_nested_call_preserves_the_arguments_and_history_draft() {
        let mut p = Prompt::default();
        p.names.push(json!({"name":"measure","call":"(measure <real>)","parameters":["real"]}));
        p.find("me", 2);
        assert_eq!(p.complete(0, "me").unwrap().0, "(measure ");
        let nested = "(measure (x \"(\") ";
        p.find(nested, nested.len());
        assert_eq!(p.signature, Some(0));
        p.find("(me (x))",3);
        assert_eq!(p.complete(0,"(me (x))").unwrap().0,"(measure (x))");
        p.matches.clear();
        p.history.push("count".into());
        assert_eq!(p.previous(true, "ratio").as_deref(),Some("count"));
        assert_eq!(p.previous(false, "count").as_deref(),Some("ratio"));
    }

    #[test]
    fn switching_back_from_log_exposes_an_inactive_game_prompt_without_starting_a_shell() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button, Step};
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0,900.0],1.0).unwrap();
        let mut app = App::new();
        app.leave_home();
        app.frame.drawer = Some(crate::app::frame::Drawer::Console);
        h.frames(&mut app,3).unwrap();
        for n in [2,0] {
            h.step(&mut app,&Step::Click(format!("###console-view-{n}"),Button::Left)).unwrap();
            h.frames(&mut app,2).unwrap();
            assert_eq!(h.scene.find("##game-prompt").is_ok(),n==0);
        }
        let state = app.pairing.published.as_ref().expect("the frame publishes pairing status");
        assert_eq!(state["state"], "off");
        assert!(state["socket"].is_null() && state["session"].is_null());
        assert!(h.scene.find("win:##studio-pty").is_err());
    }
}
