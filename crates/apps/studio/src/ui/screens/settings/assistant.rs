//! Settings > Assistant: the skills and the servers of tools the owner adds
//! (docs/apps/studio/assistant.md, "Skills" and "Servers of tools"). What a
//! new one can run and where it is from is shown before it is added.

use dear_imgui_rs::Ui;

use crate::assistant::extras::{Found, OWN, On, Runs, Server, Skill, Test, Turn};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::dialog::{Body, Dialog, Foot};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::{talk, words};
use crate::ui::shell::Cx;

const ADD_SKILL: &str = "Add a skill###settings-add-skill";
const ADD_SERVER: &str = "Add a server of tools###settings-add-server";
const NO_DIALOGS: &str = "File pickers open in the window only";
/// The most of a list that is written out.
const NAMED: usize = 12;

pub(super) struct Assistant {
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
        Self { open: [true; 3], link: None, added: Vec::new(), server: None, wrong: String::new() }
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
    Property { id, tip, ..Property::default() }.form(ui, |w, _| {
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
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        cx.app.assistant_open();
        let ui = cx.ui;
        let [mut who, mut skills, mut servers] = self.open;
        form::section(ui, "settings-assistant", "Assistant", "", &mut who, || Self::who(cx));
        form::section(ui, "settings-skills", "Skills", "", &mut skills, || self.skills(cx));
        form::section(ui, "settings-servers", "Tools from other programs", "MCP", &mut servers, || self.servers(cx));
        self.open = [who, skills, servers];
        self.skill_dialog(cx);
        self.server_dialog(cx);
    }

    fn who(cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let choice = cx.app.assistant.settings().choice;
        let tip = Tip::new("Who answers", "Your own Claude or Codex, signed in or with a key");
        Property { id: "settings-who", tip, note: choice.label(), ..Property::default() }.form(ui, |_, _| {
            if Button::new("settings-connections", "Connections", "Opens the connections in the assistant's panel").show(ui) {
                (cx.app.frame.assistant.out, cx.app.frame.assistant.front) = (true, true);
                cx.app.assistant.connect = true;
            }
        });
        super::in_a_copy(ui, cx.app);
    }

    fn skills(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        inset(ui, |w| {
            let about = "A skill is a page the assistant reads before a kind of work. ick's own are read when their editor is in front.";
            words::paragraph(ui, about, t::DIM, w);
        });
        let settings = cx.app.assistant.settings();
        let package = cx.app.assistant_package();
        let name = package.as_deref().map(|p| cx.app.package_name(p)).unwrap_or_default();
        for own in OWN {
            let id = format!("settings-skill-{}", own.id);
            let tip = Tip::new(own.name, own.about).note("Comes with ick");
            if let Some(on) = super::switch(ui, &id, tip, !settings.own_off.contains(own.id)) {
                cx.app.assistant_turn_own(own.id, on);
            }
        }
        for Skill { name: skill, about, from, on } in &settings.skills {
            let id = format!("settings-skill-{skill}");
            match row(ui, &id, skill, about, &format!("From {from}"), &places(on, package.as_deref(), &name), None) {
                Some(Asked::Turn(to)) => cx.app.assistant_turn_skill(skill, to),
                Some(Asked::Remove) => {
                    if let Err(why) = cx.app.assistant_remove_skill(skill) {
                        cx.app.error(why);
                    }
                }
                Some(Asked::Test) | None => {}
            }
        }
        let no_dialogs = (!cx.studio.dialogs).then_some(NO_DIALOGS);
        if self.link.is_none() && cx.app.assistant.extras.offer.is_some() {
            inset(ui, |_| {
                if Button::new("settings-skill-resume", "Review skills", "Returns to the skill lookup").show(ui) {
                    self.begin_skill();
                }
            });
        }
        inset(ui, |_| {
            crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
                if row.show(Button::new("settings-skill-folder", "Add from a folder", "Looks for skills in a folder of yours. Nothing is added before you say so").icon(Icon::Folder).off(no_dialogs))
                    && let Some(folder) = FileDialog::new().set_title("A folder with a skill").pick_folder()
                {
                    self.begin_skill();
                    cx.app.assistant_look_at(&folder.display().to_string());
                }
                if row.show(Button::new("settings-skill-link", "Add from a link", "Looks for skills behind a link. Nothing is added before you say so").icon(Icon::Link)) {
                    self.begin_skill();
                    cx.app.assistant.extras.offer = None;
                }
            });
        });
    }

    fn begin_skill(&mut self) {
        (self.link, self.added, self.wrong) = (Some(String::new()), Vec::new(), String::new());
    }

    fn servers(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        inset(ui, |w| {
            let about = "Programs and sites that give the assistant more tools. It asks you before it uses one.";
            words::paragraph(ui, about, t::DIM, w);
        });
        let settings = cx.app.assistant.settings();
        let package = cx.app.assistant_package();
        let name = package.as_deref().map(|p| cx.app.package_name(p)).unwrap_or_default();
        for server in &settings.servers {
            let id = format!("settings-server-{}", server.name);
            let test = cx.app.assistant.extras.tests.get(&server.name);
            let busy = matches!(test, Some(Test::Asking(_)));
            let (level, says) = match test {
                Some(Test::Asking(_)) => (Level::Info, "Asking it".to_owned()),
                Some(Test::Went(Err(why))) => (Level::Error, why.clone()),
                _ if server.tools.is_empty() => (Level::Info, "Not tested yet".to_owned()),
                _ => {
                    let names: Vec<String> = server.tools.iter().map(|tool| tool.name.clone()).collect();
                    (Level::Done, format!("Brings {}: {}", names.len(), some(&names)))
                }
            };
            let line = server.line();
            let about = if matches!(server.runs, Runs::Link { .. }) { "A server on the web" } else { "A program on this computer" };
            let asked = row(ui, &id, &server.name, about, &line, &places(&server.on, package.as_deref(), &name), Some(busy));
            inset(ui, |w| {
                feedback::explain(ui, level, &says, w);
                words::paragraph(ui, &line, t::DIM, w);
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
        inset(ui, |_| {
            if Button::new("settings-server-add", "Add a server", "By the command that starts it, or its link").icon(Icon::Add).show(ui) {
                (self.server, self.wrong) = (Some(Draft::default()), String::new());
            }
        });
    }

    fn skill_dialog(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if self.link.is_none() {
            return;
        }
        let mut want = true;
        let lead = if cx.app.assistant.extras.offer.is_some() {
            "Review what the assistant can read and run before adding a skill."
        } else {
            "Paste a link to a SKILL.md, a repository or a folder in it."
        };
        Dialog::new(ADD_SKILL).lead(lead).show(ui, &mut want, |d| {
            if cx.app.assistant.extras.offer.is_none() {
                return self.ask_link(cx, d);
            }
            self.offered(cx, d)
        });
        if !want {
            self.link = None;
            if cx.app.assistant.extras.offer.as_ref().is_some_and(|o| o.found.is_some()) {
                cx.app.assistant.extras.offer = None;
            }
            self.wrong.clear();
        }
    }

    /// Whether the dialog is done with.
    fn ask_link(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>) -> bool {
        let link = self.link.get_or_insert_default();
        d.body(|| {
            let tip = Tip::new("Link", "Where the skill is on the web. ick shows you what is there first");
            d.input("Link", "settings-link", tip, "https://", link, None);
        });
        let off = link.trim().is_empty().then_some("Type or paste a link first");
        match d.action("settings-link-look", "Look", false, off) {
            Some(true) => {
                cx.app.assistant_look_at(link);
                false
            }
            foot => foot.is_some(),
        }
    }

    fn offered(&mut self, cx: &mut Cx<'_, '_>, d: &Body<'_>) -> bool {
        let ui = cx.ui;
        let Some(offer) = &cx.app.assistant.extras.offer else { return true };
        if offer.found.is_none() {
            d.body(|| {
                words::paragraph(ui, &format!("Looking for skills in {}", offer.from), t::TEXT, d.width());
                d.progress(None, "Review skills in Settings to see the result.");
            });
            crate::perf::keep_drawing("assistant-skill");
            return d.background(None).is_some();
        }
        let (missed, add) = d.body_named("##settings-offered", || {
            let w = d.width();
            words::paragraph(ui, &format!("From {}", offer.from), t::DIM, w);
            let found: Vec<Found> = match &offer.found {
                None => Vec::new(),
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
            for (n, one) in found.iter().enumerate() {
                let again = had.iter().any(|s| s.name == one.name);
                if self.card(ui, n, one, again, w) {
                    add = Some(n);
                }
            }
            (missed, add.map(|n| (n, found[n].name.clone())))
        });
        if let Some((n, name)) = add {
            match cx.app.assistant_add_skill(n) {
                Ok(()) => {
                    self.added.push(name);
                    self.wrong.clear();
                }
                Err(why) => self.wrong = why,
            }
        }
        let back = Button::new("settings-offered-back", "Another link", "Goes back to the link").tone(Tone::Primary);
        let done = Button::new("settings-offered-done", "Close", "Closes it without adding any more skills");
        if missed {
            match d.buttons(&[(Foot::Does, back), (Foot::Leaves, done)]) {
                Some(Foot::Does) => { cx.app.assistant.extras.offer = None; false }
                hit => hit.is_some(),
            }
        } else {
            d.buttons(&[(Foot::Does, done)]).is_some()
        }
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
            add = Button::new(&format!("settings-offered-{n}"), words, does).tone(if again { Tone::Danger } else { Tone::Primary }).off(done).show(ui);
        });
        add
    }

    fn server_dialog(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(draft) = &mut self.server else { return };
        let wrong = &mut self.wrong;
        let mut want = true;
        Dialog::new(ADD_SERVER).lead("Connect the assistant to a tool server.").show(ui, &mut want, |d| {
            let made = d.body(|| {
                let w = d.width();
                let tip = Tip::new("Name", "Use small letters, numbers and dashes");
                let name_error = Server::checked_name(&draft.name).err().filter(|_| !draft.name.trim().is_empty());
                if d.input("Name", "settings-server-name", tip, "Name", &mut draft.name, name_error.as_deref()) {
                    wrong.clear();
                }
                let tip = Tip::new("Command or link", "The command that starts it on this computer, or the link of one on the web");
                let line_error = Server::of(&draft.name, &draft.line).err().filter(|_| {
                    !draft.line.trim().is_empty() && Server::checked_name(&draft.name).is_ok()
                });
                if d.input("Command or link", "settings-server-line", tip, "npx -y some-server, or https://", &mut draft.line, line_error.as_deref()) {
                    wrong.clear();
                }
                keys(ui, draft, w);
                let made = Server::of(&draft.name, &draft.line);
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
                Some(made)
            });
            let Some(made) = made else { return false };
            let off = made.as_ref().err().map(String::as_str);
            match d.action("settings-server", "Add it", false, off) {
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
fn keys(ui: &Ui, draft: &mut Draft, w: f32) {
    let link = draft.line.contains("://");
    let off = host_shell::can(host_shell::Offer::Vault).err();
    let mut gone = None;
    let half = ((w - size::dialog_control() - 2.0 * space::icon()) * 0.5).max(60.0);
    for (n, (name, value)) in draft.keys.iter_mut().enumerate() {
        let [x, y] = ui.cursor_screen_pos();
        let tip = match link {
            true => Tip::new("Header", "The header the key goes in, often Authorization"),
            false => Tip::new("Variable", "The variable the program reads the key from"),
        };
        TextField::new(&format!("settings-key-{n}"), tip, if link { "Authorization" } else { "NAME" }, half).off(off).show(ui, name);
        ui.set_cursor_screen_pos([x + half + space::icon(), y]);
        let tip = Tip::new("Key", "It goes in the Keychain and nowhere else");
        TextField::new(&format!("settings-key-{n}-value"), tip, if link { "Bearer and the key" } else { "The key" }, half).secret().off(off).show(ui, value);
        ui.set_cursor_screen_pos([x + 2.0 * (half + space::icon()), y]);
        if Tool::new(&format!("settings-key-{n}-out"), Icon::Close, "Leave it out", "Takes this key off the list").side(size::dialog_control()).show(ui) {
            gone = Some(n);
        }
        end_at(ui, [x, y + size::dialog_control() + space::icon()]);
    }
    if let Some(n) = gone {
        draft.keys.remove(n);
    }
    let words = if draft.keys.is_empty() { "It needs a key" } else { "Another key" };
    if Button::new("settings-key-more", words, "For a server that wants a key of yours").tone(Tone::Link).off(off).show(ui) {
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
