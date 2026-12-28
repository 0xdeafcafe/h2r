//! Settings > Assistant: the skills and the servers of tools the owner adds
//! (docs/apps/studio/assistant.md, "Skills" and "Servers of tools"). What a
//! new one can run and where it is from is shown before it is added.

use dear_imgui_rs::Ui;

use super::{Part, Sections};
use crate::assistant::conversation::Choice;
use crate::assistant::extras::{Found, OWN, On, Runs, Server, Skill, Test, Turn};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Combo, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{talk, words};
use crate::ui::shell::Cx;

#[path = "pictures.rs"]
mod pictures;

const ADD_SKILL: &str = "Add a skill###settings-add-skill";
const ADD_SERVER: &str = "Add a server of tools###settings-add-server";
const DIALOG: [f32; 2] = [440.0, 620.0];
const NO_DIALOGS: &str = "File pickers open in the window only";
/// The most of a list that is written out.
const NAMED: usize = 12;

pub(super) struct Assistant {
    sample: pictures::Sample,
    open: [bool; 3],
    /// The link typed for a skill, while its dialog is up.
    link: Option<String>,
    /// The skills added in the dialog that is up.
    added: Vec<String>,
    server: Option<Draft>,
    wrong: String,
}

impl Default for Assistant {
    fn default() -> Self {
        Self { sample: Default::default(), open: [true; 3], link: None, added: Vec::new(), server: None, wrong: String::new() }
    }
}

/// A server as it is typed. Its keys go with it.
#[derive(Default)]
struct Draft {
    name: String,
    line: String,
    keys: Vec<(String, String)>,
}

/// What a row was asked.
enum Asked {
    Turn(Turn),
    Remove,
    Test,
}

/// The first of `all`, and how many more there are.
fn some(all: &[String]) -> String {
    let more = all.len().saturating_sub(NAMED);
    let first = all[..all.len().min(NAMED)].join(", ");
    if more == 0 { first } else { format!("{first} and {more} more") }
}

/// `body` with the page's edge at its left, as wide as a row of the form.
fn inset(ui: &Ui, body: impl FnOnce(f32)) {
    let [x, y] = ui.cursor_screen_pos();
    let w = (ui.content_region_avail()[0] - 2.0 * space::EDGE).min(size::FORM_LABEL_W + size::FORM_W).max(40.0);
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    ui.group(|| body(w));
    end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
}

/// The choices of where a thing is on, and which is in effect.
fn places(on: &On, package: Option<&str>, name: &str) -> (Vec<(String, Turn)>, usize) {
    let off = match on.elsewhere(package) {
        0 => "Off".to_owned(),
        1 => "Off here, on with another package".to_owned(),
        n => format!("Off here, on with {n} other packages"),
    };
    let mut all = vec![(off, Turn::Off)];
    if package.is_some() {
        all.push((format!("On with {name}"), Turn::Here));
    }
    all.push(("On everywhere".to_owned(), Turn::Everywhere));
    let now = on.state(package);
    let at = all.iter().position(|(_, turn)| *turn == now).unwrap_or(0);
    (all, at)
}

/// The row of something added: where it is on, and the ways to be rid of it
/// or to try it.
fn row(ui: &Ui, id: &str, name: &str, about: &str, from: &str, places: &(Vec<(String, Turn)>, usize), tests: Option<bool>) -> Option<Asked> {
    let (all, at) = places;
    let options: Vec<&str> = all.iter().map(|(words, _)| words.as_str()).collect();
    let mut asked = None;
    let tip = Tip::new(name, about).note(from);
    let note = match (tests.is_some(), from.contains("://")) {
        (true, true) => "Web server",
        (true, false) => "Local server",
        (false, true) => "Web link",
        (false, false) => "Local folder",
    };
    Property { id, tip, note, ..Property::default() }.form(ui, |w, name_hit| {
        if let Some(_popup) = menu::context(ui, &format!("{id}-actions"), name_hit) {
            menu::group(ui, "Where it is on");
            for (i, (words, token)) in all.iter().enumerate() {
                if menu::MenuRow::new(&format!("{id}-scope-{i}"), words).radio(i == *at)
                    .does("Applies to the next message").show(ui)
                {
                    asked = Some(Asked::Turn(*token));
                }
            }
            menu::rule(ui);
            if menu::MenuRow::new(&format!("{id}-source"), "Copy source").does(from).show(ui) {
                crate::ui::console::copy_text(ui, from);
            }
            if menu::MenuRow::new(&format!("{id}-forget"), "Remove").danger().does("Removes it and its keys from ick").show(ui) {
                asked = Some(Asked::Remove);
            }
        }
        let [x, y] = ui.cursor_screen_pos();
        let tools = size::FIELD + space::ICON;
        let room = w - tools * if tests.is_some() { 2.0 } else { 1.0 };
        let tip = Tip::new("Where it is on", "The conversations that have it. A new choice counts from the next message");
        let on = format!("{id}-on");
        if let Some(to) = Combo::new(&on, tip, options[*at], room.max(60.0)).choose(ui, &options, *at) {
            asked = Some(Asked::Turn(all[to].1));
        }
        let mut next = x + room.max(60.0) + space::ICON;
        if let Some(busy) = tests {
            ui.set_cursor_screen_pos([next, y]);
            let off = busy.then_some("It is being asked");
            let test = format!("{id}-test");
            if Tool::new(&test, Icon::Refresh, "Test", "Starts it, asks which tools it brings, and ends it").side(size::FIELD).off(off).show(ui) {
                asked = Some(Asked::Test);
            }
            next += tools;
        }
        ui.set_cursor_screen_pos([next, y]);
        let remove = format!("{id}-remove");
        if Tool::new(&remove, Icon::Delete, "Remove", "Takes it out of ick, with its copy and its keys").side(size::FIELD).show(ui) {
            asked = Some(Asked::Remove);
        }
    });
    asked
}

impl Assistant {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, sections: &mut Sections, pictures: &mut bool) {
        cx.app.assistant_open();
        let ui = cx.ui;
        if std::mem::take(&mut cx.app.upscale.open_settings) {
            sections.go(Part::Pictures);
        }
        let [mut who, mut skills, mut servers] = self.open;
        who |= sections.mark(ui, Part::Assistant);
        form::section(ui, "settings-assistant", "Assistant", "", &mut who, || {
            sections.mark(ui, Part::Connections);
            Self::who(cx);
        });
        skills |= sections.mark(ui, Part::Skills);
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_DIALOGS);
        let add = Button::new("settings-skill-add", "Add a skill", "Choose a folder or a link and review the skill").icon(Icon::Add);
        let (mut add_folder, mut add_link) = (false, false);
        let count = OWN.len() + cx.app.assistant.settings().skills.len();
        form::Head {
            id: "settings-skills", words: "Skills", note: &count.to_string(),
            tools_w: add.natural(ui) + space::icon(),
            ..Default::default()
        }.show(ui, &mut skills, |_| (), || {
            let popup = "##settings-skill-source";
            if add.show(ui) {
                menu::open_below(ui, popup, false);
            }
            if let Some(_popup) = menu::popup(ui, popup) {
                add_folder = menu::MenuRow::new("settings-skill-folder", "Add from a folder")
                    .does("Shows the skills in the folder before you add one").icon(Icon::Folder).off(no_dialogs).show(ui);
                add_link = menu::MenuRow::new("settings-skill-link", "Add from a link")
                    .does("Shows the skills at the link before you add one").icon(Icon::Link).show(ui);
            }
        }, || self.skills(cx));
        if add_folder && let Some(folder) = FileDialog::new().set_title("A folder with a skill").pick_folder() {
            self.begin_skill();
            cx.app.assistant_look_at(&folder.display().to_string());
        } else if add_link {
            self.begin_skill();
            cx.app.assistant.extras.offer = None;
        }
        servers |= sections.mark(ui, Part::Tools);
        let add = Button::new("settings-server-add", "Add a server", "By the command that starts it, or its link").icon(Icon::Add);
        let mut add_server = false;
        form::Head {
            id: "settings-servers", words: "Tools from other programs",
            note: &cx.app.assistant.settings().servers.len().to_string(), tools_w: add.natural(ui) + space::icon(),
            ..Default::default()
        }.show(ui, &mut servers, |_| (), || add_server = add.show(ui), || self.servers(cx));
        if add_server {
            (self.server, self.wrong) = (Some(Draft::default()), String::new());
        }
        self.open = [who, skills, servers];
        *pictures |= sections.mark(ui, Part::Pictures);
        form::section(ui, "settings-pictures", "Pictures", "", pictures, || self.sample.draw(cx, sections));
        self.skill_dialog(cx);
        self.server_dialog(cx);
    }

    fn who(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let choice = cx.app.assistant.settings().choice;
        let tip = Tip::new("Who answers", "The program that starts new conversations");
        let status = cx.app.assistant_standing(choice).words();
        let labels = Choice::ALL.map(Choice::label);
        let at = Choice::ALL.iter().position(|v| *v == choice).unwrap_or_default();
        Property { id: "settings-who", tip, ..Property::default() }.form(ui, |w, _| {
            let [x, y] = ui.cursor_screen_pos();
            let link = Button::new("settings-connections", "Connections", "Opens Connections in the Assistant pane");
            let reserved = link.natural(ui) + space::word();
            let status_width = ui.calc_text_size(status)[0] + 2.0 * space::word();
            let full = w - reserved > status_width + 108.0;
            let room = if full { w - reserved - status_width } else { w };
            if let Some(next) = Combo::new("settings-provider", tip, choice.label(), room).choose(ui, &labels, at)
                && let Err(why) = cx.app.pick_default_assistant(Choice::ALL[next])
            {
                cx.app.error(why);
            }
            if full {
                ui.set_cursor_screen_pos([x + room + space::word(), y]);
            }
            let [left, top] = ui.cursor_screen_pos();
            field::Shown::new("settings-standing", Tip::new(status, "Reported by the program itself"), status, status_width.min(w)).show(ui);
            if full || w >= status_width + reserved {
                ui.set_cursor_screen_pos([left + status_width, top]);
            }
            if link.show(ui) {
                (cx.app.frame.assistant.out, cx.app.frame.assistant.front) = (true, true);
                cx.app.assistant.connect = true;
            }
        });
        super::in_a_copy(ui, cx.app);
        let tip = Tip::new("May touch", "Where level changes go under the current request");
        let scope = if cx.app.agent_edits.open().is_some() {
            "Requested edit only"
        } else if cx.app.loaded_map().is_none() {
            "Edit this draft. A copy needs an open level."
        } else if cx.app.assistants.works_in() == crate::app::assistants::WorksIn::Copy {
            "A copy of the level, sent to Review"
        } else {
            "The open draft, with Undo"
        };
        Property { id: "settings-scope", tip, fixed: true, ..Property::default() }.form(ui, |w, _| {
            field::Shown::new("settings-scope-value", tip, scope, w).show(ui);
        });
    }

    fn skills(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let settings = cx.app.assistant.settings();
        let package = cx.app.assistant_package();
        let name = package.as_deref().map(|p| cx.app.package_name(p)).unwrap_or_default();
        for own in OWN {
            let id = format!("settings-skill-{}", own.id);
            let tip = Tip::new(own.name, own.about).note("Comes with ick");
            let mut on = !settings.own_off.contains(own.id);
            let was = on;
            Property { id: &id, tip, note: "Comes with ick", ..Property::default() }.form(ui, |_, name| {
                if let Some(_popup) = menu::context(ui, &id, name) {
                    menu::group(ui, "Comes with ick");
                    if menu::MenuRow::new(&format!("{id}-turn"), "Use this skill").does(own.about).check(on).show(ui) {
                        on = !on;
                    }
                }
                let words = Tip { name: if on { "On" } else { "Off" }, ..tip };
                crate::ui::kit::button::toggle(ui, &format!("{id}-on"), &words, &mut on, false, None);
            });
            if on != was {
                cx.app.assistant_turn_own(own.id, on);
            }
        }
        for Skill { name: skill, about, from, on } in &settings.skills {
            let id = format!("settings-skill-{skill}");
            match row(ui, &id, skill, about, from, &places(on, package.as_deref(), &name), None) {
                Some(Asked::Turn(to)) => cx.app.assistant_turn_skill(skill, to),
                Some(Asked::Remove) => {
                    if let Err(why) = cx.app.assistant_remove_skill(skill) {
                        cx.app.error(why);
                    }
                }
                Some(Asked::Test) | None => {}
            }
        }
    }

    fn begin_skill(&mut self) {
        (self.link, self.added, self.wrong) = (Some(String::new()), Vec::new(), String::new());
    }

    fn servers(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let settings = cx.app.assistant.settings();
        if settings.servers.is_empty() {
            inset(ui, |w| words::paragraph(ui, "Add a server to give the assistant tools from a program or site.", t::DIM, w));
        }
        let package = cx.app.assistant_package();
        let name = package.as_deref().map(|p| cx.app.package_name(p)).unwrap_or_default();
        for server in &settings.servers {
            let id = format!("settings-server-{}", server.name);
            let test = cx.app.assistant.extras.tests.get(&server.name);
            let busy = matches!(test, Some(Test::Asking(_)));
            let (level, says) = match test {
                Some(Test::Asking(_)) => (Level::Info, "Asking it".to_owned()),
                Some(Test::Went(Err(_))) => (Level::Error, "The test failed. Check this server and try again.".to_owned()),
                _ if server.tools.is_empty() => (Level::Info, "Not tested yet".to_owned()),
                _ => {
                    let names: Vec<String> = server.tools.iter().map(|tool| tool.name.clone()).collect();
                    (Level::Done, format!("Brings {}: {}", names.len(), some(&names)))
                }
            };
            let line = server.line();
            let about = if matches!(server.runs, Runs::Link { .. }) { "A server on the web" } else { "A program on this computer" };
            let detail = match test {
                Some(Test::Went(Err(why))) => why.as_str(),
                _ => about,
            };
            let asked = row(ui, &id, &server.name, detail, &line, &places(&server.on, package.as_deref(), &name), Some(busy));
            inset(ui, |w| {
                feedback::explain(ui, level, &says, w);
            });
            match asked {
                Some(Asked::Turn(to)) => cx.app.assistant_turn_server(&server.name, to),
                Some(Asked::Remove) => {
                    if let Err(why) = cx.app.assistant_remove_server(&server.name) {
                        cx.app.error(why);
                    }
                }
                Some(Asked::Test) => cx.app.assistant_test_server(&server.name),
                None => {}
            }
        }
    }

    fn skill_dialog(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.link.is_none() {
            return;
        }
        let mut want = true;
        crate::ui::kit::dialog::fitted_dialog(ui, ADD_SKILL, &mut want, DIALOG[0], DIALOG[1], || {
            let w = ui.content_region_avail()[0];
            if cx.app.assistant.extras.offer.is_none() {
                return self.ask_link(cx, w);
            }
            self.offered(cx, w)
        });
        if !want {
            (self.link, cx.app.assistant.extras.offer) = (None, None);
            self.wrong.clear();
        }
    }

    /// Whether the dialog is done with.
    fn ask_link(&mut self, cx: &mut Cx<'_, '_>, w: f32) -> bool {
        let ui = cx.ui;
        let link = self.link.get_or_insert_default();
        words::paragraph(ui, "The link of a SKILL.md, of a repository or of a folder in it.", t::DIM, w);
        let tip = Tip::new("Link", "Where the skill is on the web. ick shows you what is there first");
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        TextField::new("settings-link", tip, "https://", w).show(ui, link);
        let returned = field::returned(ui);
        ui.dummy([0.0, space::EDGE]);
        let off = link.trim().is_empty().then_some("Type or paste a link first");
        match menu::dialog_foot_typed(ui, "settings-link-look", "Look", off, returned) {
            Some(true) => {
                cx.app.assistant_look_at(link);
                false
            }
            foot => foot.is_some(),
        }
    }

    fn offered(&mut self, cx: &mut Cx<'_, '_>, w: f32) -> bool {
        let ui = cx.ui;
        let Some(offer) = &cx.app.assistant.extras.offer else { return true };
        words::paragraph(ui, &format!("From {}", offer.from), t::DIM, w);
        let found: Vec<Found> = match &offer.found {
            None => {
                feedback::message(ui, Level::Info, "Looking at it", w);
                feedback::progress(ui, w, None);
                crate::perf::keep_drawing("assistant-skill");
                Vec::new()
            }
            Some(Err(why)) => {
                feedback::explain(ui, Level::Error, why, w);
                Vec::new()
            }
            Some(Ok(found)) => found.clone(),
        };
        let missed = matches!(&offer.found, Some(Err(_)));
        if !found.is_empty() {
            let about = "The assistant reads a skill and does as it says. Add only what you trust. What it wants to run is still asked about.";
            words::paragraph(ui, about, t::TEXT, w);
        }
        if !self.wrong.is_empty() {
            feedback::explain(ui, Level::Error, &self.wrong, w);
        }
        let mut add = None;
        let had = cx.app.assistant.settings().skills;
        let mut cards = || {
            for (n, one) in found.iter().enumerate() {
                let again = had.iter().any(|s| s.name == one.name);
                if self.card(ui, n, one, again, w - 14.0) {
                    add = Some(n);
                }
                ui.dummy([0.0, space::ICON]);
            }
        };
        match found.len() {
            0 => {}
            1 => cards(),
            _ => scroll(ui, "##settings-offered", [w, 360.0], cards),
        }
        if let Some(n) = add {
            match cx.app.assistant_add_skill(n) {
                Ok(()) => {
                    self.added.push(found[n].name.clone());
                    self.wrong.clear();
                }
                Err(why) => self.wrong = why,
            }
        }
        ui.dummy([0.0, space::EDGE]);
        crate::ui::kit::bar::action_group_spaced(ui, space::edge(), |row| {
            if missed && row.show(Button::new("settings-offered-back", "Another link", "Goes back to the link").dialog(ui)) {
                cx.app.assistant.extras.offer = None;
            }
            row.show(Button::new("settings-offered-done", "Close", "Closes it. What you did not add is not kept").dialog(ui))
        })
    }

    /// One skill that can be added. Whether it is.
    fn card(&self, ui: &Ui, n: usize, one: &Found, again: bool, w: f32) -> bool {
        let mut add = false;
        let runs = !one.runs.is_empty();
        talk::card(ui, w, if runs { t::WARN } else { t::LINE }, |w| {
            words::paragraph(ui, &one.name, t::TEXT, w);
            words::paragraph(ui, &one.about, t::DIM, w);
            words::paragraph(ui, &format!("{} files: {}", one.files.len(), some(&one.files)), t::DIM, w);
            if runs {
                feedback::explain(ui, Level::Warning, &format!("It has scripts and programs the assistant can want to run: {}", some(&one.runs)), w);
            } else {
                feedback::explain(ui, Level::Info, "It has no scripts. It can still tell the assistant to run commands", w);
            }
            if !one.uses.is_empty() {
                words::paragraph(ui, &format!("It says it uses: {}", one.uses), t::DIM, w);
            }
            if !one.left.is_empty() {
                words::paragraph(ui, &format!("Left out, for they lead out of its folder: {}", some(&one.left)), t::DIM, w);
            }
            let done = self.added.contains(&one.name).then_some("It is added");
            let (words, does) = match again {
                true => ("Replace yours", "Puts it in place of the skill of this name you have"),
                false => ("Add", "Copies it into ick and turns it on everywhere"),
            };
            add = Button::new(&format!("settings-offered-{n}"), words, does).tone(Tone::Primary).off(done).show(ui);
        });
        add
    }

    fn server_dialog(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(draft) = &mut self.server else { return };
        let wrong = &mut self.wrong;
        let mut want = true;
        crate::ui::kit::dialog::fitted_dialog(ui, ADD_SERVER, &mut want, DIALOG[0], DIALOG[1], || {
            let w = ui.content_region_avail()[0];
            let rows = form::Settings::new(ui, &["Name", "Command or link", "Variable", "Header", "Key"]);
            rows.show(ui, "Name", |room| {
                if ui.is_window_appearing() {
                    ui.set_keyboard_focus_here();
                }
                let tip = Tip::new("Name", "Use small letters, numbers and dashes");
                if TextField::new("settings-server-name", tip, "Server name", room).show(ui, &mut draft.name) {
                    wrong.clear();
                }
            });
            rows.show(ui, "Command or link", |room| {
                let tip = Tip::new("Command or link", "Enter the command or web address without API keys. Add keys separately below");
                if TextField::new("settings-server-line", tip, "npx -y some-server, or https://", room).show(ui, &mut draft.line) {
                    wrong.clear();
                }
            });
            let made = Server::of(&draft.name, &draft.line);
            let started = !draft.name.trim().is_empty() && !draft.line.trim().is_empty();
            if let Err(why) = &made && started {
                feedback::explain(ui, Level::Error, why, w);
            }
            keys(ui, draft, rows);
            match &made {
                Ok(server) => {
                    let says = match &server.runs {
                        Runs::Link { url } => format!("The assistant sends what a tool is given to {url}, with the keys above."),
                        Runs::Command { .. } => format!("This program runs on your computer, and can do what you can, each time a conversation begins:\n{}", server.line()),
                    };
                    feedback::explain(ui, Level::Warning, &says, w);
                }
                Err(_) => {}
            }
            if !wrong.is_empty() {
                feedback::explain(ui, Level::Error, wrong, w);
            }
            ui.dummy([0.0, space::EDGE]);
            let off = made.as_ref().err().map(String::as_str);
            match menu::dialog_foot(ui, "settings-server", "Add it", false, off) {
                Some(true) => {
                    let Ok(server) = made else { return false };
                    let name = server.name.clone();
                    let keys = draft.keys.iter().filter(|(k, v)| !k.is_empty() || !v.is_empty()).map(|(k, v)| (k.trim().to_owned(), v.clone())).collect();
                    match cx.app.assistant_add_server(server, keys) {
                        Ok(()) => {
                            wrong.clear();
                            cx.app.assistant_test_server(&name);
                            true
                        }
                        Err(why) => {
                            *wrong = why;
                            false
                        }
                    }
                }
                foot => foot.is_some(),
            }
        });
        if !want {
            self.server = None;
            self.wrong.clear();
        }
    }
}

/// The keys of a server that is being added, and one more.
fn keys(ui: &Ui, draft: &mut Draft, rows: form::Settings) {
    let link = draft.line.contains("://");
    let off = host_shell::can(host_shell::Offer::Vault).err();
    let mut gone = None;
    for (n, (name, value)) in draft.keys.iter_mut().enumerate() {
        let tip = match link {
            true => Tip::new("Header", "The header the key goes in, often Authorization"),
            false => Tip::new("Variable", "The variable the program reads the key from"),
        };
        rows.with_tools().show_with(ui, tip.name, |room| {
            TextField::new(&format!("settings-key-{n}"), tip, if link { "Authorization" } else { "NAME" }, room).off(off).show(ui, name);
        }, || {
            if Tool::new(&format!("settings-key-{n}-out"), Icon::Close, "Leave it out", "Takes this key off the list").side(size::FIELD).show(ui) {
                gone = Some(n);
            }
        });
        let tip = Tip::new("Key", "It goes in the Keychain and nowhere else");
        rows.with_tools().show(ui, "Key", |room| {
            TextField::new(&format!("settings-key-{n}-value"), tip, if link { "Bearer and the key" } else { "The key" }, room).secret().off(off).show(ui, value);
        });
    }
    if let Some(n) = gone {
        draft.keys.remove(n);
    }
    let words = if draft.keys.is_empty() { "It needs a key" } else { "Another key" };
    if rows.show(ui, "", |_| Button::new("settings-key-more", words, "For a server that wants a key of yours").tone(Tone::Link).off(off).show(ui)) {
        draft.keys.push(Default::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::assistant::extras::folder;
    use crate::assistant::tests::Bench;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Press, Step};

    fn frames(h: &mut Headless, app: &mut App) {
        (0..4).for_each(|_| h.frame(app, 1.0 / 60.0).unwrap());
    }

    fn click(h: &mut Headless, app: &mut App, id: &str) {
        h.step(app, &Step::Click(format!("##{id}"), Press::Left)).unwrap();
        frames(h, app);
    }

    fn shot(h: &mut Headless, app: &mut App, name: &str) {
        let dir = std::env::temp_dir().join("studio-assistant-shots");
        std::fs::create_dir_all(&dir).unwrap();
        h.screenshot(app, 6, &dir.join(format!("settings-{name}.png"))).unwrap();
    }

    #[test]
    fn finding_a_picture_setting_edits_the_proposal_without_starting_a_job() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Bench::new();
        let app = &mut b.app;
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        app.open_page("settings").unwrap();
        frames(&mut h, app);
        click(&mut h, app, "settings-find");
        h.step(app, &Step::Type("sharpen".into())).unwrap();
        frames(&mut h, app);
        assert!(h.scene.find("##settings-section-skills").is_err());
        click(&mut h, app, "settings-section-larger");
        click(&mut h, app, "large-size-1");
        assert_eq!(app.upscale.settings.scale, 4);
        click(&mut h, app, "large-Normal");
        assert!(app.upscale.settings.kinds.contains(&texture_upscale::Kind::Normal));
        assert!(h.scene.find("##check-large").is_ok());
        assert!(h.scene.find("##make-large").is_err());
        assert!(!app.upscale.job().busy);
    }

    #[test]
    fn the_places_are_named_for_the_package_that_is_open() {
        let named = |on: &On, package: Option<&str>| {
            let (all, at) = places(on, package, "Rocks");
            (all.len(), all[at].0.clone())
        };
        assert_eq!(named(&On::Everywhere, None), (2, "On everywhere".to_owned()));
        assert_eq!(named(&On::Packages(["a".to_owned()].into()), Some("a")), (3, "On with Rocks".to_owned()));
        assert_eq!(named(&On::Packages(["a".to_owned()].into()), Some("b")), (3, "Off here, on with another package".to_owned()));
        assert_eq!(some(&(0..14).map(|n| n.to_string()).collect::<Vec<_>>()), "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11 and 2 more");
    }

    #[test]
    fn a_skill_is_shown_whole_before_it_is_added() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let from = tempfile::tempdir().unwrap();
        std::fs::write(from.path().join("SKILL.md"), "---\nname: rocks\ndescription: Places rocks along a cliff.\n---\n").unwrap();
        std::fs::write(from.path().join("place.sh"), "#!/bin/sh\n").unwrap();
        let mut b = Bench::new();
        let app = &mut b.app;
        let mut h = Headless::new([1280.0, 1300.0], 1.0).unwrap();
        app.open_page("settings").unwrap();
        frames(&mut h, app);
        shot(&mut h, app, "0-assistant");
        click(&mut h, app, "settings-skill-h2-rules-on");
        assert!(app.assistant.settings().own_off.contains("h2-rules"));
        click(&mut h, app, "settings-skill-add");
        click(&mut h, app, "settings-skill-link");
        // The dialog shows what a folder has as it does what a link has.
        app.assistant_look_at(&from.path().display().to_string());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while app.assistant.extras.offer.as_ref().is_some_and(|o| o.found.is_none()) {
            assert!(std::time::Instant::now() < until);
            app.poll_assistant();
        }
        frames(&mut h, app);
        shot(&mut h, app, "1-skill-offered");
        assert!(app.assistant.settings().skills.is_empty());
        click(&mut h, app, "settings-offered-0");
        assert_eq!(app.assistant.settings().skills[0].name, "rocks");
        assert!(folder(&app.data_root()).join("rocks/place.sh").is_file());
        click(&mut h, app, "settings-offered-done");
        shot(&mut h, app, "2-skill-added");
        click(&mut h, app, "settings-skill-rocks-remove");
        assert!(app.assistant.settings().skills.is_empty());
    }

    #[test]
    fn a_server_shows_its_command_and_is_tested_when_it_is_added() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut b = Bench::new();
        let app = &mut b.app;
        let mut h = Headless::new([1280.0, 1300.0], 1.0).unwrap();
        app.open_page("settings").unwrap();
        frames(&mut h, app);
        click(&mut h, app, "settings-server-add");
        h.step(app, &Step::Type("notes".into())).unwrap();
        frames(&mut h, app);
        click(&mut h, app, "settings-server-line");
        h.step(app, &Step::Type("npx -y notes".into())).unwrap();
        frames(&mut h, app);
        shot(&mut h, app, "3-server");
        click(&mut h, app, "settings-server-ok");
        assert_eq!(app.assistant.settings().servers[0].line(), "npx -y notes");
        assert!(app.assistant.extras.tests.contains_key("notes"));
        shot(&mut h, app, "4-server-added");
    }
}
